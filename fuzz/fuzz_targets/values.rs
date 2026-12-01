#![no_main]
//! Simple-type validation of built-in types, decimals, period dates and iXBRL transforms.
use crossfoot_core::xml::QName;
use libfuzzer_sys::fuzz_target;

const TYPES: &[&str] = &[
    "decimal", "integer", "float", "double", "boolean", "date", "dateTime", "time", "duration", "gYear", "gYearMonth",
    "gMonthDay", "gDay", "gMonth", "hexBinary", "base64Binary", "anyURI", "QName", "language", "NCName", "token",
    "NMTOKENS", "IDREFS", "positiveInteger", "unsignedByte",
];
const FORMATS: &[&str] = &[
    "num-dot-decimal", "num-comma-decimal", "fixed-zero", "date-day-monthname-year-en", "date-monthname-day-year-en",
    "num-word-en", "date-year-month-day", "numdotdecimal", "datelonguk", "dateslasheu", "durwordsen",
];
const NS: &[&str] = &[
    "http://www.xbrl.org/inlineXBRL/transformation/2020-02-12",
    "http://www.xbrl.org/inlineXBRL/transformation/2011-07-31",
    "http://www.sec.gov/inlineXBRL/transformation/2015-08-31",
];

fuzz_target!(|data: &[u8]| {
    if data.len() < 2 {
        return;
    }
    let text = String::from_utf8_lossy(&data[2..]);
    let set = crossfoot_core::xsd::SchemaSet::new();
    let ty = QName::new(crossfoot_core::xsd::XS, TYPES[data[0] as usize % TYPES.len()]);
    let _ = set.validate_simple(&ty, &text, None);
    if let Some(d) = crossfoot_core::Decimal::parse(&text) {
        let _ = d.round_half_even((data[1] as i64) - 128);
        let _ = d.canonical();
        let _ = d.div(&crossfoot_core::Decimal::from_i64(7), 20);
    }
    let _ = crossfoot_core::datetime::XDateTime::parse(&text, data[1] & 1 == 0);
    let f = QName::new(NS[data[1] as usize % NS.len()], FORMATS[data[0] as usize % FORMATS.len()]);
    let _ = crossfoot_inline::transform::apply(&f, &text);
});
