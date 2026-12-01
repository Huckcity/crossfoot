//! crossfoot-licence: offline checks of Crossfoot Pro, Team and Server/SDK licence keys.
//!
//! A key is `CFP1.<base64url(JSON payload)>.<base64url(Ed25519 signature over "CFP1.<payload>")>`, issued by the
//! licence service (the private `crossfoot-site` Worker) when a yearly subscription is paid, and re-issued by
//! `POST /api/licence/refresh` after each renewal. The payload (v1):
//!
//! ```json
//! {"v":1,"p":"crossfoot","id":"<licence id>","tier":"pro|team|server","seats":1,
//!  "h":"<email hash>","e":"<masked email>","iat":<period start>,"pt":<paid through>,"exp":<pt + 14 days>}
//! ```
//!
//! Everything here is offline: the signature is checked against [`PUBLIC_KEY`], expiry against the clock, and
//! revocation against a cached copy of `GET /api/licence/revoked` ([`RevocationList`]). Fetching that list and
//! the refreshed key is the caller's job (the CLI already has an HTTP client); [`revoked_url`] and
//! [`refresh_url`] say where.
//!
//! Contract (stable for the CLI): [`verify`], [`verify_with_key`], [`Licence`], [`Status`], [`Tier`],
//! [`Feature`], [`Entitlements`], [`RevocationList`], [`load_from_env_or_file`], [`save_key`],
//! [`licence_file_path`], [`revocation_cache_path`], [`revoked_url`], [`refresh_url`], [`needs_refresh`].

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

/// Key prefix (format version 1).
pub const PREFIX: &str = "CFP1";
/// Product name inside the payload.
pub const PRODUCT: &str = "crossfoot";
/// Days a key keeps working after its paid period ends. Already folded into the key's `exp`.
pub const GRACE_DAYS: i64 = 14;
pub const GRACE_SECONDS: i64 = GRACE_DAYS * 86_400;
/// Production public key (raw Ed25519). The private half is `CROSSFOOT_LICENCE_SIGNING_KEY` in the operator's
/// secrets store; base64url `VfvtYh31NGH8hNxrvLrFaQALHYzmePSyLLolizPTeNI`, also in the site's wrangler.live.jsonc.
pub const PUBLIC_KEY: [u8; 32] = [
    0x55, 0xfb, 0xed, 0x62, 0x1d, 0xf5, 0x34, 0x61, 0xfc, 0x84, 0xdc, 0x6b, 0xbc, 0xba, 0xc5, 0x69,
    0x00, 0x0b, 0x1d, 0x8c, 0xe6, 0x78, 0xf4, 0xb2, 0x2c, 0xba, 0x25, 0x8b, 0x33, 0xd3, 0x78, 0xd2,
];
/// Environment variable holding a key (CI). Wins over the key file.
pub const ENV_VAR: &str = "CROSSFOOT_LICENCE";
/// Environment variable overriding the licence service base URL (tests, a self-hosted mirror).
pub const SERVICE_ENV_VAR: &str = "CROSSFOOT_LICENCE_SERVICE";
/// The licence service.
pub const DEFAULT_SERVICE: &str = "https://crossfoot.dev";
/// How old a cached revocation list may get before the caller should fetch a new one.
pub const REVOCATION_MAX_AGE: i64 = 86_400;
/// Start offering a refresh this long before the paid period ends.
pub const REFRESH_WINDOW: i64 = 30 * 86_400;

// ---------------------------------------------------------------------------------------------------------------
// Tiers and features

/// What was bought.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Pro,
    Team,
    Server,
}

/// A licensed capability. The CLI asks [`Entitlements::require`] before running one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    /// ESEF, UK (FRC/HMRC/Companies House) and SEC EFM filing rule packs.
    RulePacks,
    /// XPath 2.0 / Formula 1.0 assertions.
    Formula,
    /// Table Linkbase rendering.
    Tables,
    /// Statement rendering and export.
    Render,
    /// xBRL-JSON / xBRL-CSV conversion.
    Oim,
    /// Accounts → iXBRL tagger.
    Tagger,
    /// Batch mode (folders, many filings per run).
    Batch,
    /// Taxonomy diff and XBRL Versioning reports.
    Versioning,
    /// The desktop app.
    Desktop,
    /// Commercial (non-AGPL) use: embedding the engine or running it as a service.
    ServerUse,
}

const SEAT_FEATURES: &[Feature] = &[
    Feature::RulePacks,
    Feature::Formula,
    Feature::Tables,
    Feature::Render,
    Feature::Oim,
    Feature::Tagger,
    Feature::Batch,
    Feature::Versioning,
    Feature::Desktop,
];

impl Feature {
    pub const ALL: [Feature; 10] = [
        Feature::RulePacks,
        Feature::Formula,
        Feature::Tables,
        Feature::Render,
        Feature::Oim,
        Feature::Tagger,
        Feature::Batch,
        Feature::Versioning,
        Feature::Desktop,
        Feature::ServerUse,
    ];

    /// Words for messages: "Formula needs Crossfoot Pro".
    pub fn name(self) -> &'static str {
        match self {
            Feature::RulePacks => "Filing rule packs",
            Feature::Formula => "Formula",
            Feature::Tables => "Table rendering",
            Feature::Render => "Statement rendering",
            Feature::Oim => "xBRL-JSON and xBRL-CSV conversion",
            Feature::Tagger => "The tagger",
            Feature::Batch => "Batch mode",
            Feature::Versioning => "Taxonomy diff and versioning reports",
            Feature::Desktop => "The desktop app",
            Feature::ServerUse => "Commercial (non-AGPL) use",
        }
    }

    /// The cheapest tier that includes this feature.
    pub fn minimum_tier(self) -> Tier {
        if self == Feature::ServerUse {
            Tier::Server
        } else {
            Tier::Pro
        }
    }
}

impl Tier {
    pub fn name(self) -> &'static str {
        match self {
            Tier::Pro => "Crossfoot Pro",
            Tier::Team => "Crossfoot Team",
            Tier::Server => "Crossfoot Server/SDK",
        }
    }

    /// What a seat (or server) is called in this tier.
    pub fn unit(self) -> &'static str {
        match self {
            Tier::Server => "server",
            _ => "seat",
        }
    }

    pub fn features(self) -> &'static [Feature] {
        match self {
            Tier::Pro | Tier::Team => SEAT_FEATURES,
            Tier::Server => &Feature::ALL,
        }
    }

    pub fn allows(self, feature: Feature) -> bool {
        self.features().contains(&feature)
    }
}

impl FromStr for Tier {
    type Err = LicenceError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pro" => Ok(Tier::Pro),
            "team" => Ok(Tier::Team),
            "server" => Ok(Tier::Server),
            _ => Err(LicenceError::WrongProduct),
        }
    }
}

impl fmt::Display for Tier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Errors

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenceError {
    /// Not shaped like a Crossfoot key at all.
    NotAKey,
    /// Shaped like one, but the base64, JSON or signature length is broken (usually a partial paste).
    Damaged,
    /// Well formed, but not signed by the Crossfoot licence service.
    BadSignature,
    /// Signed, but for another product or an unknown tier.
    WrongProduct,
    /// A newer key format than this build understands.
    UnsupportedVersion(u64),
    /// Reading or writing the key or cache file failed.
    Io(String),
}

impl fmt::Display for LicenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LicenceError::NotAKey => write!(
                f,
                "this is not a Crossfoot licence key; keys start with {PREFIX}."
            ),
            LicenceError::Damaged => write!(f, "the licence key is damaged; copy it again in full"),
            LicenceError::BadSignature => write!(
                f,
                "the licence key does not check out; copy it again in full"
            ),
            LicenceError::WrongProduct => write!(f, "this licence key is for a different product"),
            LicenceError::UnsupportedVersion(v) => write!(
                f,
                "this licence key uses format {v}; update crossfoot to use it"
            ),
            LicenceError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LicenceError {}

// ---------------------------------------------------------------------------------------------------------------
// The licence

/// A key whose signature has been checked. Expiry and revocation are judged by [`Licence::status`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Licence {
    /// Stable for the life of the subscription (every renewal keeps it); what revocation lists name.
    pub id: String,
    pub tier: Tier,
    /// Seats (servers, for Server/SDK).
    pub seats: u32,
    /// One-way hash of the buyer's email address.
    pub email_hash: String,
    /// The buyer's email, masked (`a***@e***.com`), for display.
    pub email_masked: String,
    /// Start of the paid period this key was issued for (unix seconds).
    pub issued: i64,
    /// End of the paid period (unix seconds).
    pub paid_through: i64,
    /// When the key stops working: `paid_through` + 14 days' grace (unix seconds).
    pub expires: i64,
    key: String,
}

/// Where a licence stands at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Inside the paid period.
    Active,
    /// Past the paid period, inside the grace days. Still usable; the CLI should nudge a refresh.
    Grace { days_left: i64 },
    /// Past the grace days.
    Expired,
    /// Cancelled or refunded (named in the revocation list).
    Revoked,
}

impl Status {
    /// Active or in grace.
    pub fn is_usable(self) -> bool {
        matches!(self, Status::Active | Status::Grace { .. })
    }
}

impl Licence {
    /// The key text, cleaned (what to save or send to the refresh endpoint).
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn status(&self, now: i64, revoked: Option<&RevocationList>) -> Status {
        if revoked.is_some_and(|r| r.contains(&self.id)) {
            Status::Revoked
        } else if now <= self.paid_through {
            Status::Active
        } else if now <= self.expires {
            Status::Grace {
                days_left: (self.expires - now + 86_399) / 86_400,
            }
        } else {
            Status::Expired
        }
    }

    pub fn allows(&self, feature: Feature, now: i64, revoked: Option<&RevocationList>) -> bool {
        self.status(now, revoked).is_usable() && self.tier.allows(feature)
    }
}

#[derive(Deserialize)]
struct Payload {
    v: u64,
    p: String,
    id: String,
    tier: String,
    seats: u32,
    #[serde(default)]
    h: String,
    #[serde(default)]
    e: String,
    iat: i64,
    pt: i64,
    exp: i64,
}

const B64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::URL_SAFE,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Strip what email clients and terminals add around a pasted key (whitespace, quotes, angle brackets).
pub fn clean_key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>'))
        .collect()
}

/// Check a key against the built-in production public key.
pub fn verify(key: &str) -> Result<Licence, LicenceError> {
    verify_with_key(key, &PUBLIC_KEY)
}

/// Check a key against a given public key (tests; the sandbox key on the preview site).
pub fn verify_with_key(key: &str, public_key: &[u8; 32]) -> Result<Licence, LicenceError> {
    let key = clean_key(key);
    let mut parts = key.split('.');
    let (Some(prefix), Some(body), Some(sig), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(LicenceError::NotAKey);
    };
    if prefix != PREFIX {
        return Err(LicenceError::NotAKey);
    }
    let sig = B64.decode(sig).map_err(|_| LicenceError::Damaged)?;
    let sig: [u8; 64] = sig.try_into().map_err(|_| LicenceError::Damaged)?;
    let vk = VerifyingKey::from_bytes(public_key).map_err(|_| LicenceError::BadSignature)?;
    vk.verify_strict(
        format!("{prefix}.{body}").as_bytes(),
        &Signature::from_bytes(&sig),
    )
    .map_err(|_| LicenceError::BadSignature)?;
    let payload = B64.decode(body).map_err(|_| LicenceError::Damaged)?;
    let p: Payload = serde_json::from_slice(&payload).map_err(|_| LicenceError::Damaged)?;
    if p.p != PRODUCT {
        return Err(LicenceError::WrongProduct);
    }
    if p.v != 1 {
        return Err(LicenceError::UnsupportedVersion(p.v));
    }
    Ok(Licence {
        id: p.id,
        tier: p.tier.parse()?,
        seats: p.seats,
        email_hash: p.h,
        email_masked: p.e,
        issued: p.iat,
        paid_through: p.pt,
        expires: p.exp,
        key,
    })
}

/// Seconds since the Unix epoch.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// True when the CLI should try `POST /api/licence/refresh`: within 30 days of the paid period's end, or past it.
pub fn needs_refresh(licence: &Licence, now: i64) -> bool {
    now >= licence.paid_through - REFRESH_WINDOW
}

// ---------------------------------------------------------------------------------------------------------------
// Where keys live

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

fn xdg(var: &str, fallback: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(fallback)))
}

/// `$XDG_CONFIG_HOME/crossfoot/licence.key`, by default `~/.config/crossfoot/licence.key`.
pub fn licence_file_path() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config").map(|d| d.join("crossfoot").join("licence.key"))
}

/// `$XDG_CACHE_HOME/crossfoot/revoked.json`, by default `~/.cache/crossfoot/revoked.json`.
pub fn revocation_cache_path() -> Option<PathBuf> {
    xdg("XDG_CACHE_HOME", ".cache").map(|d| d.join("crossfoot").join("revoked.json"))
}

fn service() -> String {
    std::env::var(SERVICE_ENV_VAR)
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_SERVICE.to_string())
        .trim_end_matches('/')
        .to_string()
}

/// `GET` → `{"revoked": ["<licence id>", …]}`; feed the body to [`RevocationList::from_service_json`].
pub fn revoked_url() -> String {
    format!("{}/api/licence/revoked", service())
}

/// `POST` the current key (text body) → 200 `{"key","renewed","licence"}`; 402 unpaid, 403 revoked, 404 unknown,
/// each with `{"error": "<sentence for the user>"}`.
pub fn refresh_url() -> String {
    format!("{}/api/licence/refresh", service())
}

/// Where a loaded key came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Env,
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub licence: Licence,
    pub source: Source,
}

/// The configured key: `CROSSFOOT_LICENCE` if set, else `~/.config/crossfoot/licence.key`. `Ok(None)` when neither
/// exists (the free tier); `Err` when a key is configured but does not verify, so the user hears about it.
pub fn load_from_env_or_file() -> Result<Option<Loaded>, LicenceError> {
    load_with(
        std::env::var(ENV_VAR).ok(),
        licence_file_path().as_deref(),
        &PUBLIC_KEY,
    )
}

/// [`load_from_env_or_file`] with its inputs spelled out.
pub fn load_with(
    env_value: Option<String>,
    file: Option<&Path>,
    public_key: &[u8; 32],
) -> Result<Option<Loaded>, LicenceError> {
    if let Some(v) = env_value.filter(|v| !v.trim().is_empty()) {
        return verify_with_key(&v, public_key).map(|licence| {
            Some(Loaded {
                licence,
                source: Source::Env,
            })
        });
    }
    let Some(path) = file else { return Ok(None) };
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(None),
        Ok(text) => verify_with_key(&text, public_key).map(|licence| {
            Some(Loaded {
                licence,
                source: Source::File(path.to_path_buf()),
            })
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(LicenceError::Io(format!(
            "cannot read {}: {e}",
            path.display()
        ))),
    }
}

/// Verify a key and save it to [`licence_file_path`] (mode 0600 on Unix). Returns the licence and the path.
pub fn save_key(key: &str) -> Result<(Licence, PathBuf), LicenceError> {
    let path = licence_file_path()
        .ok_or_else(|| LicenceError::Io("no home directory to save the licence key in".into()))?;
    let licence = verify(key)?;
    save_key_to(&licence, &path)?;
    Ok((licence, path))
}

/// Save an already verified licence's key to a path (creating folders; mode 0600 on Unix).
pub fn save_key_to(licence: &Licence, path: &Path) -> Result<(), LicenceError> {
    write_private(path, format!("{}\n", licence.key()).as_bytes())
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), LicenceError> {
    let io = |e: std::io::Error| LicenceError::Io(format!("cannot write {}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp).map_err(io)?;
        std::io::Write::write_all(&mut f, bytes).map_err(io)?;
    }
    std::fs::rename(&tmp, path).map_err(io)
}

// ---------------------------------------------------------------------------------------------------------------
// Revocation

/// Cancelled and refunded licence ids, as last fetched from [`revoked_url`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevocationList {
    pub revoked: Vec<String>,
    /// When it was fetched (unix seconds); 0 if never.
    #[serde(default)]
    pub fetched_at: i64,
}

impl RevocationList {
    /// Parse the service's response body (`{"revoked": [...]}`), stamping it with `now`.
    pub fn from_service_json(body: &str, now: i64) -> Result<Self, LicenceError> {
        #[derive(Deserialize)]
        struct Body {
            revoked: Vec<String>,
        }
        let b: Body = serde_json::from_str(body)
            .map_err(|e| LicenceError::Io(format!("revocation list unreadable: {e}")))?;
        Ok(RevocationList {
            revoked: b.revoked,
            fetched_at: now,
        })
    }

    pub fn contains(&self, id: &str) -> bool {
        self.revoked.iter().any(|r| r == id)
    }

    /// Older than a day (or never fetched): fetch again when online.
    pub fn is_stale(&self, now: i64) -> bool {
        now - self.fetched_at > REVOCATION_MAX_AGE
    }

    /// The cached list, if any and readable.
    pub fn load_cache() -> Option<Self> {
        Self::load_cache_from(&revocation_cache_path()?)
    }

    pub fn load_cache_from(path: &Path) -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
    }

    pub fn save_cache(&self) -> Result<PathBuf, LicenceError> {
        let path = revocation_cache_path()
            .ok_or_else(|| LicenceError::Io("no home directory for the revocation cache".into()))?;
        self.save_cache_to(&path)?;
        Ok(path)
    }

    pub fn save_cache_to(&self, path: &Path) -> Result<(), LicenceError> {
        write_private(
            path,
            serde_json::to_string(self)
                .expect("serialisable")
                .as_bytes(),
        )
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Entitlements: what this run may do

/// The outcome of loading and judging the configured key, for gating features.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entitlements {
    pub licence: Option<Licence>,
    pub status: Option<Status>,
}

impl Entitlements {
    /// No key: the free tier.
    pub fn free() -> Self {
        Entitlements {
            licence: None,
            status: None,
        }
    }

    pub fn evaluate(licence: Option<Licence>, now: i64, revoked: Option<&RevocationList>) -> Self {
        let status = licence.as_ref().map(|l| l.status(now, revoked));
        Entitlements { licence, status }
    }

    /// Load the configured key and judge it now against the cached revocation list. A configured key that does
    /// not verify is returned as the error, so the caller can say so instead of silently running free.
    pub fn current() -> Result<Self, LicenceError> {
        let loaded = load_from_env_or_file()?;
        let cache = RevocationList::load_cache();
        Ok(Self::evaluate(
            loaded.map(|l| l.licence),
            now(),
            cache.as_ref(),
        ))
    }

    pub fn tier(&self) -> Option<Tier> {
        match (&self.licence, self.status) {
            (Some(l), Some(s)) if s.is_usable() => Some(l.tier),
            _ => None,
        }
    }

    pub fn allows(&self, feature: Feature) -> bool {
        self.tier().is_some_and(|t| t.allows(feature))
    }

    /// `Ok(())` or the sentence to show the user.
    pub fn require(&self, feature: Feature) -> Result<(), String> {
        if self.allows(feature) {
            return Ok(());
        }
        let needs = feature.minimum_tier().name();
        Err(match (&self.licence, self.status) {
            (Some(_), Some(Status::Revoked)) => format!("{} needs {needs}. This licence was cancelled or refunded.", feature.name()),
            (Some(l), Some(Status::Expired)) => format!(
                "{} needs {needs}. The licence expired on {}; renew the subscription, then run `crossfoot licence refresh`.",
                feature.name(),
                ymd(l.expires)
            ),
            (Some(l), _) => format!("{} needs {needs}; this licence is {}.", feature.name(), l.tier.name()),
            _ => format!("{} needs {needs}. See https://crossfoot.dev/pricing/ or run `crossfoot licence activate <key>`.", feature.name()),
        })
    }
}

/// `YYYY-MM-DD` (UTC) for a unix time, for messages.
pub fn ymd(unix: i64) -> String {
    // Civil-from-days (Howard Hinnant), no time crate needed.
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    const T0: i64 = 1_764_500_000;
    const YEAR: i64 = 365 * 86_400;

    fn test_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn sign(sk: &SigningKey, payload: &str) -> String {
        let body = format!("{PREFIX}.{}", B64.encode(payload));
        let sig = sk.sign(body.as_bytes());
        format!(
            "{body}.{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sig.to_bytes())
        )
    }

    fn payload(tier: &str, seats: u32, pt: i64) -> String {
        format!(
            r#"{{"v":1,"p":"crossfoot","id":"lic123","tier":"{tier}","seats":{seats},"h":"hh","e":"a***@b***.com","iat":{},"pt":{pt},"exp":{}}}"#,
            pt - YEAR,
            pt + GRACE_SECONDS
        )
    }

    fn pk() -> [u8; 32] {
        test_key().verifying_key().to_bytes()
    }

    /// Signed by the site's JavaScript (crossfoot-site `node tools/fixture.mjs`) with the same seed-7 test key.
    const JS_FIXTURE: &str = "CFP1.eyJ2IjoxLCJwIjoiY3Jvc3Nmb290IiwiaWQiOiJmaXh0dXJlMDAwMDAwMDAxIiwidGllciI6InRlYW0iLCJzZWF0cyI6NSwiaCI6Imhhc2hoYXNoaGFzaGhhc2hoYXNoaGEiLCJlIjoiYioqKkBlKioqLmNvbSIsImlhdCI6MTc2NDUwMDAwMCwicHQiOjE3OTYwMzYwMDAsImV4cCI6MTc5NzI0NTYwMH0.RJDVWazDYR6-NeTGwII1rCWm8D5zxfqVKISubQYoJ4D8iufipoi0A0a6_gY1pSPsCLJojOpKx2IcJDxCO387AQ";

    #[test]
    fn verifies_a_key_signed_by_the_site() {
        let l = verify_with_key(JS_FIXTURE, &pk()).unwrap();
        assert_eq!(l.tier, Tier::Team);
        assert_eq!(l.seats, 5);
        assert_eq!(l.id, "fixture000000001");
        assert_eq!(l.email_masked, "b***@e***.com");
        assert_eq!(
            (l.issued, l.paid_through, l.expires),
            (1_764_500_000, 1_796_036_000, 1_796_036_000 + GRACE_SECONDS)
        );
        // and the production key does not accept a test-signed key
        assert_eq!(verify(JS_FIXTURE), Err(LicenceError::BadSignature));
    }

    #[test]
    fn round_trip_and_cleaning() {
        let key = sign(&test_key(), &payload("pro", 3, T0 + YEAR));
        let pasted = format!("  \"{}\n{}\" ", &key[..40], &key[40..]);
        let l = verify_with_key(&pasted, &pk()).unwrap();
        assert_eq!((l.tier, l.seats), (Tier::Pro, 3));
        assert_eq!(l.key(), key);
    }

    #[test]
    fn rejects_bad_keys() {
        let key = sign(&test_key(), &payload("pro", 1, T0));
        assert_eq!(verify_with_key("hello", &pk()), Err(LicenceError::NotAKey));
        assert_eq!(
            verify_with_key(&key.replacen("CFP1", "TNP1", 1), &pk()),
            Err(LicenceError::NotAKey)
        );
        assert_eq!(
            verify_with_key(&key[..key.len() - 10], &pk()),
            Err(LicenceError::Damaged)
        );
        // tamper with the payload: signature no longer matches
        let parts: Vec<&str> = key.split('.').collect();
        let forged = format!(
            "{}.{}.{}",
            parts[0],
            B64.encode(payload("server", 99, T0)),
            parts[2]
        );
        assert_eq!(
            verify_with_key(&forged, &pk()),
            Err(LicenceError::BadSignature)
        );
        // another signer
        let other = SigningKey::from_bytes(&[9u8; 32]);
        assert_eq!(
            verify_with_key(&sign(&other, &payload("pro", 1, T0)), &pk()),
            Err(LicenceError::BadSignature)
        );
        // signed, but wrong product / tier / version
        let p = payload("pro", 1, T0).replace("\"crossfoot\"", "\"tightnest\"");
        assert_eq!(
            verify_with_key(&sign(&test_key(), &p), &pk()),
            Err(LicenceError::WrongProduct)
        );
        assert_eq!(
            verify_with_key(&sign(&test_key(), &payload("gold", 1, T0)), &pk()),
            Err(LicenceError::WrongProduct)
        );
        let v2 = payload("pro", 1, T0).replace("\"v\":1", "\"v\":2");
        assert_eq!(
            verify_with_key(&sign(&test_key(), &v2), &pk()),
            Err(LicenceError::UnsupportedVersion(2))
        );
        assert_eq!(
            verify_with_key(&sign(&test_key(), "not json"), &pk()),
            Err(LicenceError::Damaged)
        );
    }

    #[test]
    fn expiry_grace_and_revocation() {
        let l = verify_with_key(&sign(&test_key(), &payload("pro", 1, T0 + YEAR)), &pk()).unwrap();
        assert_eq!(l.status(T0, None), Status::Active);
        assert_eq!(l.status(T0 + YEAR, None), Status::Active);
        assert_eq!(
            l.status(T0 + YEAR + 1, None),
            Status::Grace { days_left: 14 }
        );
        assert_eq!(
            l.status(T0 + YEAR + 13 * 86_400 + 5, None),
            Status::Grace { days_left: 1 }
        );
        assert_eq!(
            l.status(T0 + YEAR + GRACE_SECONDS + 1, None),
            Status::Expired
        );
        assert!(l.allows(Feature::Formula, T0 + YEAR + 86_400, None));
        assert!(!l.allows(Feature::Formula, T0 + YEAR + GRACE_SECONDS + 1, None));
        let rl = RevocationList::from_service_json(r#"{"revoked":["x","lic123"]}"#, T0).unwrap();
        assert_eq!(l.status(T0, Some(&rl)), Status::Revoked);
        assert!(!l.allows(Feature::Formula, T0, Some(&rl)));
        assert!(!rl.is_stale(T0 + 3600));
        assert!(rl.is_stale(T0 + REVOCATION_MAX_AGE + 1));
        assert!(!needs_refresh(&l, T0));
        assert!(needs_refresh(&l, T0 + YEAR - 10 * 86_400));
    }

    #[test]
    fn features_by_tier() {
        for f in [
            Feature::RulePacks,
            Feature::Formula,
            Feature::Tables,
            Feature::Render,
            Feature::Oim,
            Feature::Tagger,
            Feature::Batch,
            Feature::Versioning,
            Feature::Versioning,
            Feature::Desktop,
        ] {
            assert!(
                Tier::Pro.allows(f) && Tier::Team.allows(f) && Tier::Server.allows(f),
                "{f:?}"
            );
        }
        assert!(!Tier::Pro.allows(Feature::ServerUse));
        assert!(!Tier::Team.allows(Feature::ServerUse));
        assert!(Tier::Server.allows(Feature::ServerUse));
        assert_eq!(Feature::ServerUse.minimum_tier(), Tier::Server);
    }

    #[test]
    fn entitlements_messages() {
        let free = Entitlements::free();
        assert!(!free.allows(Feature::Formula));
        assert!(free
            .require(Feature::Formula)
            .unwrap_err()
            .contains("needs Crossfoot Pro"));
        let pro =
            verify_with_key(&sign(&test_key(), &payload("pro", 1, T0 + YEAR)), &pk()).unwrap();
        let e = Entitlements::evaluate(Some(pro.clone()), T0, None);
        assert_eq!(e.tier(), Some(Tier::Pro));
        assert!(e.require(Feature::Tables).is_ok());
        assert!(e
            .require(Feature::ServerUse)
            .unwrap_err()
            .contains("Crossfoot Server/SDK"));
        let expired = Entitlements::evaluate(Some(pro), T0 + 3 * YEAR, None);
        assert_eq!(expired.tier(), None);
        let msg = expired.require(Feature::Batch).unwrap_err();
        assert!(
            msg.contains("expired on 2026-12-14") && msg.contains("licence refresh"),
            "{msg}"
        );
    }

    #[test]
    fn load_env_wins_then_file_then_none() {
        let dir = std::env::temp_dir().join(format!("cf-licence-test-{}", std::process::id()));
        let file = dir.join("crossfoot").join("licence.key");
        let k_file = sign(&test_key(), &payload("team", 5, T0 + YEAR));
        let k_env = sign(&test_key(), &payload("server", 2, T0 + YEAR));
        assert_eq!(load_with(None, Some(&file), &pk()), Ok(None));
        let lic = verify_with_key(&k_file, &pk()).unwrap();
        save_key_to(&lic, &file).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let got = load_with(None, Some(&file), &pk()).unwrap().unwrap();
        assert_eq!(
            (got.licence.tier, got.source),
            (Tier::Team, Source::File(file.clone()))
        );
        let got = load_with(Some(k_env), Some(&file), &pk()).unwrap().unwrap();
        assert_eq!((got.licence.tier, got.source), (Tier::Server, Source::Env));
        assert_eq!(
            load_with(Some("garbage".into()), Some(&file), &pk()),
            Err(LicenceError::NotAKey)
        );
        assert_eq!(load_with(Some("   ".into()), None, &pk()), Ok(None));
        std::fs::write(&file, "CFP1.broken").unwrap();
        assert!(load_with(None, Some(&file), &pk()).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn revocation_cache_round_trip() {
        let path = std::env::temp_dir().join(format!("cf-revoked-{}.json", std::process::id()));
        let rl = RevocationList::from_service_json(r#"{"revoked":["a","b"]}"#, 42).unwrap();
        rl.save_cache_to(&path).unwrap();
        assert_eq!(RevocationList::load_cache_from(&path), Some(rl));
        std::fs::remove_file(&path).ok();
        assert!(RevocationList::from_service_json("<html>", 0).is_err());
    }

    #[test]
    fn production_key_matches_the_published_base64url() {
        assert_eq!(
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(PUBLIC_KEY),
            "VfvtYh31NGH8hNxrvLrFaQALHYzmePSyLLolizPTeNI"
        );
        assert!(VerifyingKey::from_bytes(&PUBLIC_KEY).is_ok());
    }

    #[test]
    fn dates() {
        assert_eq!(ymd(0), "1970-01-01");
        assert_eq!(ymd(1_796_036_000), "2026-11-30");
        assert_eq!(ymd(951_782_400), "2000-02-29");
    }
}
