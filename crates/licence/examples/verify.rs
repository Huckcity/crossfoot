//! Check a licence key offline and print what it grants.
//!
//!   cargo run -p crossfoot-licence --example verify -- <key | -> [--public-key <base64url>] [--revoked <revoked.json>]
//!
//! Without --public-key the production key built into the crate is used; pass the sandbox public key to check a
//! key from a Stripe test purchase. --revoked takes a saved `GET /api/licence/revoked` response.
use base64::Engine as _;
use crossfoot_licence::{now, verify_with_key, Feature, RevocationList, Status, PUBLIC_KEY};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut key = None;
    let mut pk = PUBLIC_KEY;
    let mut revoked = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--public-key" => {
                i += 1;
                let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(&args[i])
                    .expect("public key is base64url");
                pk = bytes.try_into().expect("public key is 32 bytes");
            }
            "--revoked" => {
                i += 1;
                let body = std::fs::read_to_string(&args[i]).expect("read revoked list");
                revoked =
                    Some(RevocationList::from_service_json(&body, now()).expect("revoked list"));
            }
            "-" => key = Some(std::io::read_to_string(std::io::stdin()).expect("stdin")),
            k => key = Some(k.to_string()),
        }
        i += 1;
    }
    let Some(key) = key else {
        eprintln!("usage: verify <key | -> [--public-key <base64url>] [--revoked <file>]");
        std::process::exit(2);
    };
    match verify_with_key(&key, &pk) {
        Err(e) => {
            println!("invalid: {e}");
            std::process::exit(1);
        }
        Ok(l) => {
            let status = l.status(now(), revoked.as_ref());
            let features: Vec<&str> = Feature::ALL
                .iter()
                .filter(|f| l.allows(**f, now(), revoked.as_ref()))
                .map(|f| f.name())
                .collect();
            println!(
                "licence {} | {} | {} {}(s)",
                l.id,
                l.tier,
                l.seats,
                l.tier.unit()
            );
            println!(
                "paid through {} | works until {} | status {:?}",
                crossfoot_licence::ymd(l.paid_through),
                crossfoot_licence::ymd(l.expires),
                status
            );
            println!(
                "features: {}",
                if features.is_empty() {
                    "none".to_string()
                } else {
                    features.join(", ")
                }
            );
            if !matches!(status, Status::Active | Status::Grace { .. }) {
                std::process::exit(1);
            }
        }
    }
}
