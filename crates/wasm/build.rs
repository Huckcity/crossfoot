// Embed the standard XBRL schemas (resources/standard) so the browser needs no network for them.
use std::io::Write;
use std::path::Path;

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            let s = p.to_string_lossy();
            if s.contains("inlineXBRL") || s.ends_with("/utr") {
                continue;
            }
            walk(&p, out);
        } else if p
            .extension()
            .map(|x| x == "xsd" || x == "xml")
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/standard");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("standard.rs");
    let mut f = std::fs::File::create(out).unwrap();
    writeln!(f, "pub static STANDARD: &[(&str, &[u8])] = &[").unwrap();
    for p in files {
        let rel = p
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let (scheme, rest) = rel.split_once('/').unwrap();
        writeln!(
            f,
            "    (\"{}://{}\", include_bytes!(r\"{}\")),",
            scheme,
            rest,
            p.canonicalize().unwrap().display()
        )
        .unwrap();
    }
    writeln!(f, "];").unwrap();
}
