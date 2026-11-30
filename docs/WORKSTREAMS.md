# Workstreams

Rules for every workstream:

- You own only the directories listed for your stream. Do not edit any other crate.
- **Frozen contracts** — orchestrator-owned, never edit: `crates/xml`, `crates/core`,
  `crates/engine`, `crates/cli`, `bench/runner/src/conformance.rs`, `bench/runner/src/corpus.rs`,
  `bench/scripts/*`, `bench/scoreboard`, `Cargo.toml` (root), and the *public signatures* of
  your own crate's `lib.rs` contract (listed in its header comment). The `crates/xsd` public
  API is frozen too; its implementation belongs to the XSD stream.
- Need a contract change? Write it under "Proposals" at the bottom of this file, with the exact
  signature, and carry on with a local workaround. The orchestrator applies it.
- Each stream may add dependencies to **its own** crate's `Cargo.toml`.
- Judge commands below use absolute paths because worktrees do not contain the gitignored
  suites and corpus. Build with your own target dir: `CARGO_TARGET_DIR=/home/adam/switchboard/streams/sriety/cf-targets/<stream> CARGO_BUILD_JOBS=4`.
- Finish by updating your row below (status + last judged number) and committing in your
  worktree with a clear message.

Common paths:

- Suites: `/home/adam/switchboard/streams/sriety/repos/crossfoot/bench/conformance/x`
- Taxonomy cache (Arelle layout): `~/.config/arelle/cache`
- Corpus: `/home/adam/switchboard/streams/sriety/repos/crossfoot/bench/corpus/ch/all` (20,580 Companies House iXBRL filings); Arelle dumps in `.../bench/out/arelle-ch`

Conformance command (from your worktree root):

```
cargo run --release -p crossfoot-bench --bin conformance -- <suite> \
  --root /home/adam/switchboard/streams/sriety/repos/crossfoot/bench/conformance/x \
  --cache ~/.config/arelle/cache --threads 4 --fails 40 [--filter <substr>]
```

| Stream | Owns | Judge | Status | Last judged |
|---|---|---|---|---|
| orchestrator | contracts, engine, cli, bench, docs | scoreboard | spine done | see SCOREBOARD.md |
| xbrl21 | `crates/dts`, `crates/instance`, `crates/calc` | `conformance xbrl21` | wave 1 | baseline 60.56% |
| xsd | `crates/xsd` (implementation) | `conformance xsd` (10,085 XSTS value/facet variations) | wave 1 | baseline 53.90% |
| dimensions | `crates/dimensions` | `conformance dimensions` | wave 1 done: full XDT taxonomy + instance validation, DRS cached per primary item; no false xbrldie on CH sample | 100.00% strict (347/347), baseline 52.45% |
| inline | `crates/inline` | `conformance inline` + corpus compare | wave 1 | baseline 22.67% |
| formula | `crates/xpath`, `crates/formula`, `bench/runner/src/formula_check.rs` | `conformance formula` | wave 1 | baseline 80.32% (counts not yet checked) |
| table | `crates/table` | `conformance table` | wave 2 | baseline 72.80% |
| rules | `crates/rules` | `conformance esef`, `conformance utr` | wave 2 | — |
| oim / render / tagger | `crates/oim`, `crates/render`, `crates/tagger` | see CHARTER | wave 2–3 | — |
| web app | `app/web`, `crates/wasm` | Playwright, screenshots | wave 2 | — |
| site + licence | `crates/licence`; private repo `crossfoot-site` (Worker, pages, licence service) | `cargo test -p crossfoot-licence`; site `node --test test/*.test.mjs`; Stripe sandbox purchase | wave 2: done, not wired into the CLI | 10 crate tests, 13 site tests; sandbox paid → key → renewal → cancel/refund → revoked (30 Nov 2026) |

## Proposals

### CLI licence integration (from site + licence, 30 Nov 2026)

`crates/licence` (`crossfoot-licence`) is ready and unwired. Proposed changes to `crates/cli` (orchestrator-owned):

1. `crates/cli/Cargo.toml`: `crossfoot-licence = { path = "../licence" }` (or a `[workspace.dependencies]` entry
   `crossfoot-licence = { path = "crates/licence" }` in the root `Cargo.toml` and `.workspace = true`).
2. A `Licence` subcommand group:

```rust
#[derive(Subcommand)]
enum LicenceCmd {
    /// Check a key and save it to ~/.config/crossfoot/licence.key (0600).
    Activate { key: String },
    /// Tier, seats, paid through, grace days left, source (env or file), revoked?
    Status { #[arg(long)] json: bool },
    /// POST the current key to crossfoot_licence::refresh_url(); save the returned key.
    Refresh,
}
// Cmd::Licence { #[command(subcommand)] cmd: LicenceCmd }
```

   - `activate`: `crossfoot_licence::save_key(&key)` → print `"{tier}, {seats} {unit}(s), paid through {ymd(pt)}. Saved to {path}."`;
     on `Err(e)` print `e` (user-facing sentences) and exit 2. If `CROSSFOOT_LICENCE` is set, warn that it wins over the file.
   - `status`: `load_from_env_or_file()`, `RevocationList::load_cache()`, `licence.status(now(), cache.as_ref())`;
     `Ok(None)` → "No licence key: free tier." Exit 0 when usable, 1 otherwise.
   - `refresh` (skipped with `--offline`): `ureq::post(&refresh_url()).send_string(licence.key())`; 200 → JSON
     `{key, renewed, licence}` → `verify(&key)` then `save_key_to(&lic, &path)` (only when the source is the file;
     with `CROSSFOOT_LICENCE` print the new key for the CI secret); 402/403/404 → print the body's `error`, exit 1.
3. Background upkeep in `main()` before running a Pro feature (never for free commands, never with `--offline`,
   5 s timeout, failures silent): if `RevocationList::load_cache()` is missing or `is_stale(now)`, GET
   `revoked_url()` → `RevocationList::from_service_json(body, now)` → `save_cache()`. If the key came from the file
   and `needs_refresh(&lic, now)`, try the refresh above quietly and save a renewed key.
4. Gating: build `Entitlements::evaluate(loaded.map(|l| l.licence), now(), cache.as_ref())` once, and call
   `entitlements.require(Feature::Formula)` (for `--formula`), `Feature::RulePacks` (filing rules), `Feature::Batch`
   (more than one filing per run, or a folder), `Feature::Tables`, `Render`, `Oim`, `Tagger`; on `Err(msg)` print
   `msg` and exit 3. A configured key that fails `verify` is an error message, not a silent fall back to free.
   `Status::Grace { days_left }` → one stderr line: "Licence paid through {date}; {n} days of grace left. Run
   `crossfoot licence refresh` after renewing."
5. `crossfoot --version` could append the licence line (`Pro, 1 seat, paid through …`) when one is loaded.

Service contract (crossfoot-site): `GET /api/licence/revoked` → `{"revoked": [id…]}`; `POST /api/licence/refresh`
(body: key) → 200 `{"key","renewed","licence"}`, 402 lapsed, 403 revoked, 404 unknown, each with `{"error"}`.
Base URL `https://crossfoot.dev` (override `CROSSFOOT_LICENCE_SERVICE`; preview:
`https://crossfoot-preview.adam-p-gibbons.workers.dev`, which signs with the sandbox key, so its keys are refused by
the embedded production key).
