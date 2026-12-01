#![no_main]
//! Whole pipeline on one hostile document (XML instance, Inline XBRL or schema), resolved
//! from memory only: load, validate (every validator), canonical dump.
use std::sync::Arc;

use crossfoot::{Engine, ValidateOptions};
use crossfoot_core::resolve::MemResolver;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut r = MemResolver::default();
    r.docs.insert("file:///in.xhtml".into(), Arc::from(data.to_vec()));
    let engine = Engine::new(Arc::new(r));
    let loaded = engine.load(&["file:///in.xhtml".to_string()]);
    let opts = ValidateOptions { formula: true, table: true, ..Default::default() };
    let diags = engine.validate(&loaded, &opts);
    let _ = engine.dump(&loaded, &diags);
});
