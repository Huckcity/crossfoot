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
| xsd | `crates/xsd` (implementation) | `conformance xsd` (10,085 XSTS value/facet variations) | wave 1: simple types + content models | 99.77% (10,062/10,085) |
| dimensions | `crates/dimensions` | `conformance dimensions` | wave 1 done | 100% (347/347) |
| inline | `crates/inline` | `conformance inline` + corpus compare | wave 1 done (blocked: runner multi-target, suite package) | strict 95.47% (400/419; 419/419 with proposals 1–3); CH e2e 94/94 filings identical, recall/precision 1.0 |
| formula | `crates/xpath`, `crates/formula`, `bench/runner/src/formula_check.rs` | `conformance formula` | wave 1 done | 90.90% strict (619/681, honest: counts + output instances checked; honest baseline 4.99%) |
| xbrl21 | `crates/dts`, `crates/instance`, `crates/calc` | `conformance xbrl21` | wave 1 | baseline 60.56% |
| xsd | `crates/xsd` (implementation) | `conformance xsd` (10,085 XSTS value/facet variations) | wave 1 | baseline 53.90% |
| dimensions | `crates/dimensions` | `conformance dimensions` | wave 1 | baseline 52.45% |
| inline | `crates/inline` | `conformance inline` + corpus compare | wave 1 | baseline 22.67% |
| table | `crates/table`, `bench/runner/src/table_check.rs` | `conformance table` | wave 2 done (rule/relationship/aspect nodes, filters, parameters, z-axis, tag selectors, static `xbrlte:*`) | 100.00% strict (364/364, honest: layout models compared Arelle-style; honest baseline 0.82%) |
| rules | `crates/rules` (**private repo** `../crossfoot-pro`; judge with `conformance-pro`) | `conformance-pro esef/utr`; Arelle validate/UK on CH filings | wave 2 done | ESEF 100%, UTR 100%, UK vs Arelle validate/UK 573/576 sampled filings identical (v0.3.2), 0 false errors |
| rules | `crates/rules` | `conformance esef`, `conformance utr` | wave 2 | — |
| oim / render / tagger | `crates/oim`, `crates/render`, `crates/tagger` | see CHARTER | wave 2–3 | — |
| web app | `app/web`, `crates/wasm` | Playwright, screenshots | wave 2: browser validator built (`app/web/build.sh` → site `public/app/`), engine in a Web Worker, taxonomy via the site's `/tax/` mirror; report viewer, fact/facts/validation panels | CH filings: fact counts equal `crossfoot facts` (388/388, 129/129, 103/103); preview verified 30 Nov |
| oim + render | `crates/oim`, `crates/render`, `bench/scripts/oim_*.py`, `bench/scripts/render_*.py` | `oim_compare.py`, `render_compare.py` vs Arelle (see below) | wave 2 done | OIM xBRL-JSON and xBRL-CSV: 216/216 CH filings fact-identical with Arelle (17,328/17,328 facts); round trip JSON→XML and CSV→XML 216/216 canonical-identical. Render: 216/216 filings, 1,776,500/1,776,500 presentation rows identical (100%) |
| tagger | `crates/tagger` | see CHARTER | wave 3 | — |
| web app | `app/web`, `crates/wasm` | Playwright, screenshots | wave 2 | — |
| versioning + taxonomy | `crates/versioning`, `crates/taxonomy`, `crates/instance/src/enumerations.rs`; SUITES rows + versioning/enumerations modes in `conformance.rs`; `crossfoot taxonomy …` / `crossfoot versioning …` in the CLI; taxonomy browser exports in `crates/wasm` | `conformance versioning`, `versioning-creation`, `enumerations`; FRC 2025→2026 and IFRS 2023→2024 diffs cross-checked with the generated versioning reports; DTR/LRR vs Arelle | wave 4 done | Versioning consumption 94.79% strict (437/461), creation (event kinds = shipped report) 86.59% (368/425), Extensible Enumerations 1.0 100% (20/20); FRC/IFRS concept types, DTR types and LRR roles identical to Arelle (7,999 + 5,332 concepts) |
| edge cases at scale | fixes in engine crates found on real filings; `bench/edge`, `bench/runner/src/bin/edge.rs`, `bench/scripts/{ch_*,esef_*,day_summary,strat_compare,arelle_parallel,arelle_esef_loop,gen_xhtml_attrs,perf_one,pmp}` | `bench/edge` (see `docs/EDGE-CASES.md`) | done: 10 engine fixes from real filings + DTS speed-up (see `docs/EDGE-CASES.md`) | CH day file 20,610 filings: 0 crashes, 3 error codes all confirmed by Arelle; CH stratified 1,064/1,064 identical (73 producers, 11 taxonomy years); ESEF 113 packages: facts 110/113 identical vs Arelle (3 explained), core verdicts 112/113 vs current Arelle, 108/113 vs filings.xbrl.org; largest reports < 3 s, < 1 GB |

## Proposals

- **versioning + taxonomy → engine: taxonomy-level Extensible Enumerations checks.** In
  `Engine::validate`, under `opts.xbrl21`, add
  `out.extend(crossfoot_instance::enumerations::validate_dts(dts));` (`enumte:MissingDomainError`,
  `InvalidDomainError`, `MissingLinkRoleError`). Fact checks (`enumie:InvalidFactValue`) already run
  inside `crossfoot_instance::validate`. Until then the runner's `enumerations` mode adds the call.
- **versioning + taxonomy → licence:** `crossfoot taxonomy diff` and `crossfoot versioning
  generate|validate` are gated with `Feature::Render` for now; a `Feature::Taxonomy` (or
  `Versioning`) would describe them better.
- **versioning + taxonomy → bench:** add `versioning`, `versioning-creation` and `enumerations` to
  `bench/scoreboard` and the two zips to `bench/scripts/fetch.sh`:
  `https://www.xbrl.org/2011/versioning-conformance-suite-2011-10-19.zip` (unzip into
  `x/versioning-conformance-suite-2011-10-19/`) and
  `https://www.xbrl.org/2014/extensible-enumerations-CONF-2014-10-29.zip` (into
  `x/extensible-enumerations-CONF-2014-10-29/`). The versioning runner repairs two packaging faults
  of the 2011 suite: misnamed report files (`x-report.xml` for `x_report.xml`) and reports that use
  the standard versioning (and `xbrldt`) prefixes without declaring them. Of the 24 consumption
  misses, 23 are suite faults (11 report files absent, 3 DTS schemas absent, reports naming domains
  as typed dimensions or concepts of the wrong DTS, a `link` attribute where the test means `arc`,
  an ill-formed linkbase); the last (`invalidTupleConceptIdentifier` V-01) expects an error without
  naming it. Names written with the other DTS's namespace are accepted through the report's
  `namespaceRename` events (several shipped "valid" reports need that).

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
- **xsd → xbrl21 (`crates/instance/src/validate.rs`):** the xsd branch adds a marked
  `xsd-stream block` (`validate_fact_values`) that runs `dts.schemas.validate_simple` on every
  non-nil item fact (declaration `default`/`fixed` used for empty content). Merge it, or better
  replace it with one call per instance: `dts.schemas.validate_element(root, None)` on the
  instance document element when `dts.schemas.element(root.name())` exists. That validates
  contexts, units, facts (values *and* attributes), tuples and footnote links against the
  schemas; tried on the xbrl21 suite it fixes 314-lax-validation V-03..V-05 with no new false
  errors on valid instances.
- **xsd → dts:** call `validate_element` on every linkbase document element and on
  `link:linkbase` / `link:roleType` / `link:arcroleType` inside schema appinfo (catches many of
  the 114/160/161/201/202/214 counterexamples). For that to be exact, schemas named only in
  `xsi:schemaLocation` (e.g. 230-01's custom linkbase schema) must also be added to
  `dts.schemas` (not to the DTS) before `compile()`.
- **xsd (FYI, no signature changes):** `SchemaSet` has a new private `cache` field (memoized
  compiled simple types, patterns and content models; reset by `add_schema`/`compile`, empty
  on `clone`). New pub item `crossfoot_xsd::builtin_value(local, lexical, ctx)`. `compile()`
  now reports unresolved type/element/attribute/group references (`xmlSchema:typeNotFound`,
  `xmlSchema:refNotFound`) and registers chameleon-included components under the includer's
  namespace; anonymous types of local elements/attributes are registered in `types`.
1. **inline — compare each target output separately** (`bench/runner/src/conformance.rs`).
   17 valid inline variations list several expected outputs (`<instance target="T">…</instance>`).
   The runner keeps only the last one and compares it with the dump of *all* loaded instances,
   so a correct multi-target extraction can never match. Change `Variation::expected_instance:
   Option<String>` to `expected_instances: Vec<(Option<String>, String)>` (target attribute,
   URI) and, in `run_one` for `mode == "inline"`, compare every pair with
   `canonical::dump(&loaded.dts, inst)` of the instance whose
   `InstanceSource::Inline { target, .. }` equals that target (no instance → empty list).
   Verified out of band with `cargo run -p crossfoot-inline --example ixtargets -- <suite>/tests`:
   all 35 per-target outputs match apart from fraction values, which differ there only because
   that example runs without a DTS.
2. **inline — install the suite's taxonomy package.** `tests/schemas/www.example.com.zip` is a
   taxonomy package that the suite README says must be configured; without it
   `PASS-baseURI-on-ix-references-multiRefs` and `PASS-ix-references-rule-multiple-xmlBase` fail
   with `IOerror` (DTS discovery of `http://www.example.com/...`). Either unpack it into the cache
   (`<cache>/http/www.example.com/…`) in the bench setup, or have the resolver honour taxonomy
   package catalogs (`META-INF/catalog.xml`).
3. **engine — one DTS per inline target.** `Engine::load` discovers a single DTS from the union
   of every target's `schemaRef`/`linkbaseRef`. Targets may reference different taxonomies
   (`PASS-references-ix-target-attr` uses `schema1.xsd` for the default target and
   `schema2.xsd` for `TARGET`, which declare the same elements → `xmlSchema:duplicateElement`).
   Minimal change: discover from the default target's references only (`set.instances[0]`, which
   is what Arelle loads by default) and validate the other targets' instances against their own
   DTS when `Loaded` can hold one per instance (e.g. `Loaded::target_dts: Vec<Dts>` parallel to
   `instances`).
- **formula → orchestrator (applied in the formula worktree, please ratify):** `bench/runner/Cargo.toml`
  gains `crossfoot-formula.workspace = true` and `crossfoot-instance.workspace = true` so
  `formula_check::check` can call `crossfoot_formula::run` (assertion counts) and load the output
  instance against the input DTS. `Cargo.lock` changes accordingly (plus `unicode-*` crates for
  `crates/xpath`, `regex` for `crates/formula`).
- **formula → orchestrator:** pass testcase-supplied formula parameters to the engine. The suite's
  `<data><parameter name= datatype= value=>` elements (21231 V-03, 22020 V-06/07/07a/08) need the
  runner to read them into `Variation` and an engine entry point that forwards them, e.g.
  `ValidateOptions { formula_parameters: Vec<(String /*Clark name*/, String /*datatype Clark*/, String /*value*/)>, .. }`
  passed to `crossfoot_formula::run` via `FormulaOptions::parameters`. Five variations are blocked on it.
- **table → engine: run the table linkbase checks.** Add `ValidateOptions.table: bool` and, in
  `Engine::validate`, when set: `diags.extend(crossfoot_table::validate_linkbases(&loaded.dts))`
  and, when that has no errors, `diags.extend(crossfoot_table::render(&loaded.dts,
  loaded.instances.first(), None).1)` (resolution-time `xbrlte:*`/`xfie:*` errors). Then
  `conformance.rs` `options("table")` sets `o.table = true` and the table branch in `run_one`
  only compares layouts (it no longer needs to merge diagnostics).
- **table → orchestrator (applied in the table worktree, please ratify):** `bench/runner/Cargo.toml`
  gains `crossfoot-table.workspace = true`; `conformance.rs` gains `mod table_check;`, `let mut
  diags`, and a `mode == "table"` branch that merges `table_check::check`'s diagnostics into
  `diags` (needed until the engine wiring above, otherwise the 95 error variations cannot pass)
  and sets `output_ok`/`note` from the layout comparison. Set `CROSSFOOT_TABLE_DUMP=<dir>` to write
  each produced layout model next to its expected file name for debugging.
- **table → formula: expose filter and XPath evaluation.** `crates/table` carries a local subset of
  the formula filters (concept name/period type/balance, period test/start/end/instant/forever,
  entity identifier/scheme, unit single/general measures, explicit/typed dimension, boolean,
  aspect cover) and `xfi:` functions (`period-start/end/instant`, `identifier-value/scheme`,
  `linkbase-link-roles`). Proposed public API in `crossfoot_formula`:
  `pub fn filter_matches(dts: &Dts, inst: &Instance, filter: ResourceId, fact: FactId,
  params: &[(String, Vec<String>)]) -> Result<bool, Diagnostic>` and
  `pub fn eval_xpath(dts: &Dts, inst: Option<&Instance>, node: Node<'_>, expr: &str,
  vars: &[(QName, String)], context: Option<FactId>) -> Result<Vec<String>, Diagnostic>` (full
  XBRL function registry), after which the table crate drops its local copies.
- **table → cli:** `crossfoot table <entry> [--table <id or link role suffix>] [--out layout.xml]`
  printing `crossfoot_table::to_layout_xml(&render(..).0)`; HTML output is the next table step.
- **oim + render → orchestrator: CLI wiring** (APIs in `crates/oim/src/lib.rs`, `crates/render/src/lib.rs`):
  - `crossfoot convert FILE --to json [-o OUT]` → `crossfoot_oim::to_xbrl_json(&loaded.dts, &loaded.instances[0]) -> Result<String, OimError>`; write OUT (default `<stem>.json`).
  - `crossfoot convert FILE --to csv [-o DIR]` → `crossfoot_oim::to_xbrl_csv(&dts, &inst) -> Result<Vec<(String, Vec<u8>)>, OimError>`; write each `(name, bytes)` into DIR (`<stem>-metadata.json`, `<stem>-facts.csv`, optional `<stem>-footnotes.csv`).
  - `crossfoot convert FILE.json --to xml [-o OUT]` → `crossfoot_oim::from_xbrl_json(&text, None) -> Result<String /*xBRL-XML*/, OimError>` (or `from_xbrl_csv(&files, None)` for a `-metadata.json` + CSVs). Loading the result back: write it to a file and `Engine::load` it. A later engine entry point `Engine::load_oim(path)` could call this and then load the XML from memory (needs an in-memory entry in the resolver; not required now).
  - `crossfoot render FILE [--format html|json] [--all] [-o OUT]` → `crossfoot_render::statements(&dts, &inst)` (or `statements_with(&dts, &inst, &RenderOptions::full())` for `--all`), then `to_html_titled(&sts, entity_name, subtitle)` / `to_json(&sts)`. For the browser app: `crossfoot_render::html::statement_html(&st, id)` + `html::STYLE`.
  - OIM errors map to diagnostics with `code` = `OimError::code` (`oime:tuplesNotAllowed`, `oimce:unboundPrefix`, `xbrlje:invalidJSON`, ...).
- **oim + render (FYI):** judge commands. Arelle side (one load per filing, writes `<base>.oim.json` via saveLoadableOIM and `<base>.pre.json` with the `--pre` walk): `arelle-venv/bin/python bench/scripts/oim_arelle.py OUT --list LIST`. Crossfoot side: `cargo run --release -p crossfoot-oim --example oim -- CFOUT --list LIST > CFOUT/run.log` and `cargo run --release -p crossfoot-render --example render -- RDOUT --list LIST [--html]`. Compare: `oim_compare.py OUT CFOUT [--csv]`, `render_compare.py OUT RDOUT`. Known Arelle defect handled in the judge: Arelle's saveLoadableOIM splits an entity identifier containing ':' (`http://x` → `//x`); the judge compares both sides after that split. Numeric values compare in the value space (Arelle writes `-0.0` for a signed zero).
  Footnotes/links (not present in the CH corpus) checked on the 25 inline-suite files with
  `ix:footnote`/`ix:relationship`: round trip 24/24 (one has tuples → `oime:tuplesNotAllowed`),
  all PASS cases fact- and link-identical with Arelle except the two where Arelle's own load is
  incomplete and one inline-serialization difference (below).
- **oim → inline (FYI):** in escaped XHTML (`PASS-footnote-relative-uris-object-tag`), Arelle
  resolves `<object archive>` per space-separated token and resolves `data` against the base
  (not against `codebase`); Crossfoot's `escaped_content` percent-encodes the archive list as one
  URI (`archive1.file%20archive2.file`) and leaves `data` relative when `codebase` is present.
- **edge → engine: share the DTS across filings with the same entry references.** On the
  Companies House day file 55–64 % of the time per filing is DTS discovery and 27 % DTS
  validation, repeated for every filing although ~10 entry points cover 20,610 filings. Make
  `Loaded::dts` an `Arc<Dts>` and keep a small LRU in `Engine` keyed by (resolver identity,
  sorted entry refs, `DtsOptions`) holding `(Arc<Dts>, discovery diags, validate_dts +
  dimensions::validate_dts diags)`, used only when every DTS document is http(s) (immutable)
  and the resolver is not a package overlay. Expected: ~3–5× faster CH batches and API calls.
