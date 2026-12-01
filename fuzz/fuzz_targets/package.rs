#![no_main]
//! Zip / report package reading (including the local-header fallback) and loading.
use std::sync::Arc;

use crossfoot::Engine;
use crossfoot_core::resolve::MemResolver;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = crossfoot_core::resolve::read_zip_entries(data);
    let mut r = MemResolver::default();
    r.docs.insert("file:///in.zip".into(), Arc::from(data.to_vec()));
    let engine = Engine::new(Arc::new(r));
    let _ = engine.load(&["file:///in.zip".to_string()]);
});
