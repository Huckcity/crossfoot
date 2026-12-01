#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(doc) = crossfoot_xml::parse("file:///f.xml", data, &Default::default()) {
        if let Some(root) = doc.document_element() {
            let _ = root.to_xml();
            for n in root.descendant_elements().take(200) {
                let _ = n.base_uri();
                let _ = n.lang();
                let _ = n.in_scope_namespaces();
                let _ = n.resolve_qname(&n.string_value(), true);
            }
        }
    }
});
