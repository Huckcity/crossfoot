#![no_main]
//! Schema compilation and content-model validation of the same document against itself.
use std::sync::Arc;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(doc) = crossfoot_xml::parse("file:///s.xsd", data, &Default::default()) else { return };
    let doc = Arc::new(doc);
    let mut set = crossfoot_core::xsd::SchemaSet::new();
    let _ = set.add_schema(doc.clone());
    let _ = set.compile();
    if let Some(root) = doc.document_element() {
        let _ = set.validate_element(root, None);
        for n in root.descendant_elements().take(50) {
            let _ = set.validate_element(n, None);
        }
    }
});
