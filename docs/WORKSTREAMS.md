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
| xbrl21 | `crates/dts`, `crates/instance`, `crates/calc` | `conformance xbrl21` | wave 1: DTS/instance/calc rules, Calc 1.1, lax validation | 99.50% (baseline 60.56%); left: 2 UPA (xsd stream), 1 needs xsi:schemaLocation schemas (proposal below) |
| xsd | `crates/xsd` (implementation) | `conformance xsd` (10,085 XSTS value/facet variations) | wave 1 | baseline 53.90% |
| dimensions | `crates/dimensions` | `conformance dimensions` | wave 1 | baseline 52.45% |
| inline | `crates/inline` | `conformance inline` + corpus compare | wave 1 | baseline 22.67% |
| formula | `crates/xpath`, `crates/formula`, `bench/runner/src/formula_check.rs` | `conformance formula` | wave 1 | baseline 80.32% (counts not yet checked) |
| table | `crates/table` | `conformance table` | wave 2 | baseline 72.80% |
| rules | `crates/rules` | `conformance esef`, `conformance utr` | wave 2 | — |
| oim / render / tagger | `crates/oim`, `crates/render`, `crates/tagger` | see CHARTER | wave 2–3 | — |
| web app | `app/web`, `crates/wasm` | Playwright, screenshots | wave 2 | — |

## Proposals

- **xbrl21 → engine: load `xsi:schemaLocation` schemas of an XML instance for validation.**
  XBRL 2.1 instances may bring extra schemas through `xsi:schemaLocation` (not DTS
  discovery, but used for schema validation of segment/scenario content and foreign
  attributes; conformance 314-06, Arelle does this). Proposed change in
  `crates/engine/src/lib.rs` `Engine::load`, `InputKind::Instance` branch: after collecting
  the link refs, also collect `xsi:schemaLocation` pairs of the root element and pass them
  to discovery as validation-only schemas, e.g. extend the frozen `DtsOptions` with
  `pub extra_schemas: Vec<String>` (absolute URIs, added to `dts.schemas` but not to the
  DTS document list / discovery graph). `crossfoot_dts::discover` would honour it; no other
  signature changes.
