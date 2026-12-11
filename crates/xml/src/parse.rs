//! The XML 1.0 tokenizer and tree builder.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{
    is_name_char, is_name_start, Atom, Attribute, Document, NodeData, NodeId, NodeKind, QName,
    XmlError, NONE, XMLNS_NS, XML_NS,
};

#[derive(Clone, Debug)]
pub struct ParseOptions {
    /// Drop text nodes that are whitespace only and sit between elements.
    pub strip_whitespace_text: bool,
    /// Index `id` attributes (unqualified) in addition to `xml:id`.
    pub index_ids: bool,
    /// Recover from a repeated attribute the way libxml2 (and so Arelle) does: keep the first
    /// value, record the error in `Document::recovered` and go on parsing. The document is
    /// still not well-formed; the caller reports the recorded errors.
    pub recover: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        ParseOptions {
            strip_whitespace_text: false,
            index_ids: true,
            recover: false,
        }
    }
}

/// Parse bytes (encoding detected from BOM / declaration).
pub fn parse(uri: &str, bytes: &[u8], opts: &ParseOptions) -> Result<Document, XmlError> {
    let (text, enc) = decode(bytes)?;
    parse_inner(uri, &text, opts, enc)
}

pub fn parse_str(uri: &str, text: &str) -> Result<Document, XmlError> {
    parse_inner(uri, text, &ParseOptions::default(), "UTF-8")
}

fn err_at(src: &str, pos: usize, msg: impl Into<String>) -> XmlError {
    let pos = pos.min(src.len());
    let before = &src[..pos];
    let line = before.matches('\n').count() as u32 + 1;
    let col = (pos - before.rfind('\n').map(|i| i + 1).unwrap_or(0)) as u32 + 1;
    XmlError {
        message: msg.into(),
        line,
        col,
    }
}

fn decode(bytes: &[u8]) -> Result<(String, &'static str), XmlError> {
    let e = |m: &str| XmlError {
        message: m.to_string(),
        line: 1,
        col: 1,
    };
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(bytes[3..].to_vec())
            .map(|s| (s, "UTF-8"))
            .map_err(|_| e("invalid UTF-8"));
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes(*c)
                } else {
                    u16::from_be_bytes(*c)
                }
            })
            .collect();
        return String::from_utf16(&units)
            .map(|s| (s, "UTF-16"))
            .map_err(|_| e("invalid UTF-16"));
    }
    if bytes.starts_with(&[0x3C, 0x00, 0x3F, 0x00]) || bytes.starts_with(&[0x00, 0x3C, 0x00, 0x3F])
    {
        let le = bytes[0] == 0x3C;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes(*c)
                } else {
                    u16::from_be_bytes(*c)
                }
            })
            .collect();
        return String::from_utf16(&units)
            .map(|s| (s, "UTF-16"))
            .map_err(|_| e("invalid UTF-16"));
    }
    // look at declared encoding
    let head = &bytes[..bytes.len().min(200)];
    let head_s: String = head
        .iter()
        .map(|&b| if b < 128 { b as char } else { '?' })
        .collect();
    let mut enc = "UTF-8";
    if head_s.starts_with("<?xml") {
        if let Some(i) = head_s.find("encoding") {
            let rest = &head_s[i + 8..];
            let rest = rest.trim_start().trim_start_matches('=').trim_start();
            let mut chars = rest.chars();
            let q = chars.next().unwrap_or('"');
            let rest = chars.as_str();
            let val = rest.split(q).next().unwrap_or("").to_ascii_lowercase();
            enc = match val.as_str() {
                "utf-8" | "utf8" | "us-ascii" | "ascii" => "UTF-8",
                "iso-8859-1" | "latin1" | "latin-1" | "iso8859-1" | "iso_8859-1" => "ISO-8859-1",
                "windows-1252" | "cp1252" => "windows-1252",
                "utf-16" => "UTF-16",
                _ => "UTF-8",
            };
        }
    }
    match enc {
        "ISO-8859-1" => Ok((bytes.iter().map(|&b| b as char).collect(), "ISO-8859-1")),
        "windows-1252" => Ok((bytes.iter().map(|&b| cp1252(b)).collect(), "windows-1252")),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => Ok((s.to_string(), "UTF-8")),
            Err(err) => {
                let pos = err.valid_up_to();
                let s = String::from_utf8_lossy(&bytes[..pos]);
                let line = s.matches('\n').count() as u32 + 1;
                Err(XmlError {
                    message: "invalid UTF-8 byte sequence".into(),
                    line,
                    col: 1,
                })
            }
        },
    }
}

fn cp1252(b: u8) -> char {
    const HI: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}',
        '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}',
        '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}',
        '\u{178}',
    ];
    if (0x80..0xA0).contains(&b) {
        HI[(b - 0x80) as usize]
    } else {
        b as char
    }
}

struct RawAttr {
    prefix: String,
    local: String,
    value: String,
    offset: u32,
}

struct Builder<'s> {
    src: &'s str,
    pos: usize,
    nodes: Vec<NodeData>,
    attrs: Vec<Attribute>,
    nsdecls: Vec<(Atom, Atom)>,
    stack: Vec<u32>,
    // namespace scopes: (prefix, uri) with scope marks
    ns_stack: Vec<(Atom, Atom)>,
    ns_marks: Vec<usize>,
    atoms: HashMap<String, Atom>,
    entities: HashMap<String, String>,
    /// Bytes produced by general-entity expansion so far (guards against "billion laughs").
    entity_bytes: std::cell::Cell<usize>,
    ids: HashMap<Atom, NodeId>,
    opts: ParseOptions,
    text_buf: String,
    text_start: u32,
    recovered: Vec<XmlError>,
}

impl<'s> Builder<'s> {
    fn atom(&mut self, s: &str) -> Atom {
        if let Some(a) = self.atoms.get(s) {
            return a.clone();
        }
        let a: Atom = Arc::from(s);
        self.atoms.insert(s.to_string(), a.clone());
        a
    }
    fn err(&self, msg: impl Into<String>) -> XmlError {
        err_at(self.src, self.pos, msg)
    }
    fn rest(&self) -> &'s str {
        &self.src[self.pos..]
    }
    fn starts(&self, s: &str) -> bool {
        self.src[self.pos..].starts_with(s)
    }
    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }
    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        let b = self.src.as_bytes();
        while self.pos < b.len() && matches!(b[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
            self.pos += 1;
        }
        self.pos > start
    }
    fn expect(&mut self, s: &str) -> Result<(), XmlError> {
        if self.starts(s) {
            self.pos += s.len();
            Ok(())
        } else {
            Err(self.err(format!("expected '{}'", s)))
        }
    }
    fn name(&mut self) -> Result<&'s str, XmlError> {
        let start = self.pos;
        let mut it = self.rest().char_indices();
        match it.next() {
            Some((_, c)) if is_name_start(c) => {}
            _ => return Err(self.err("expected a name")),
        }
        let mut end = self.src.len();
        for (i, c) in it {
            if !is_name_char(c) {
                end = start + i;
                break;
            }
        }
        if end == self.src.len() {
            // consumed to end
        }
        self.pos = end;
        Ok(&self.src[start..end])
    }

    fn push_node(
        &mut self,
        kind: NodeKind,
        name: Option<QName>,
        text: Option<Atom>,
        offset: u32,
    ) -> u32 {
        let id = self.nodes.len() as u32;
        let parent = *self.stack.last().unwrap_or(&NONE);
        let mut prev = NONE;
        if parent != NONE {
            let p = &mut self.nodes[parent as usize];
            prev = p.last_child;
            if p.first_child == NONE {
                p.first_child = id;
            }
            p.last_child = id;
            if prev != NONE {
                self.nodes[prev as usize].next_sibling = id;
            }
        }
        self.nodes.push(NodeData {
            kind,
            name,
            text,
            parent,
            first_child: NONE,
            last_child: NONE,
            next_sibling: NONE,
            prev_sibling: prev,
            attr_start: 0,
            attr_end: 0,
            ns_start: 0,
            ns_end: 0,
            offset,
            subtree_end: id,
        });
        id
    }

    fn flush_text(&mut self) {
        if self.text_buf.is_empty() {
            return;
        }
        let t = std::mem::take(&mut self.text_buf);
        if self.opts.strip_whitespace_text
            && t.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
        {
            return;
        }
        if self.stack.len() <= 1 {
            // text outside the document element: only whitespace is allowed (checked by caller)
            return;
        }
        let a: Atom = Arc::from(t.as_str());
        let off = self.text_start;
        self.push_node(NodeKind::Text, None, Some(a), off);
    }

    fn add_text(&mut self, s: &str, at: usize) {
        if self.text_buf.is_empty() {
            self.text_start = at as u32;
        }
        self.text_buf.push_str(s);
    }

    fn lookup_ns(&self, prefix: &str) -> Option<Atom> {
        if prefix == "xml" {
            return Some(Arc::from(XML_NS));
        }
        for (p, u) in self.ns_stack.iter().rev() {
            if &**p == prefix {
                return if u.is_empty() { None } else { Some(u.clone()) };
            }
        }
        None
    }

    /// Expand entity and character references in `raw`. `attr` applies attribute-value normalization.
    fn expand(&self, raw: &str, attr: bool, at: usize, depth: usize) -> Result<String, XmlError> {
        if depth > 16 {
            return Err(err_at(self.src, at, "entity expansion too deep"));
        }
        let mut out = String::with_capacity(raw.len());
        let mut chars = raw.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            match c {
                '&' => {
                    let rest = &raw[i + 1..];
                    let end = rest
                        .find(';')
                        .ok_or_else(|| err_at(self.src, at, "unterminated reference"))?;
                    let r = &rest[..end];
                    if let Some(num) = r.strip_prefix('#') {
                        let v = if let Some(h) = num.strip_prefix('x') {
                            u32::from_str_radix(h, 16)
                        } else {
                            num.parse::<u32>()
                        }
                        .map_err(|_| {
                            err_at(self.src, at, format!("bad character reference &{};", r))
                        })?;
                        let ch =
                            char::from_u32(v)
                                .filter(|&c| is_xml_char(c))
                                .ok_or_else(|| {
                                    err_at(
                                        self.src,
                                        at,
                                        format!("invalid character reference &{};", r),
                                    )
                                })?;
                        out.push(ch);
                    } else {
                        match r {
                            "amp" => out.push('&'),
                            "lt" => out.push('<'),
                            "gt" => out.push('>'),
                            "quot" => out.push('"'),
                            "apos" => out.push('\''),
                            _ => {
                                let v = self.entities.get(r).ok_or_else(|| {
                                    err_at(self.src, at, format!("undeclared entity &{};", r))
                                })?;
                                let exp = self.expand(v, attr, at, depth + 1)?;
                                let total = self.entity_bytes.get() + exp.len();
                                if total > ENTITY_BUDGET.max(self.src.len() * 4) {
                                    return Err(err_at(
                                        self.src,
                                        at,
                                        "entity expansion limit exceeded",
                                    ));
                                }
                                self.entity_bytes.set(total);
                                if attr && exp.contains('<') {
                                    return Err(err_at(
                                        self.src,
                                        at,
                                        "'<' in attribute value via entity",
                                    ));
                                }
                                out.push_str(&exp);
                            }
                        }
                    }
                    for _ in 0..end + 1 {
                        chars.next();
                    }
                }
                '\t' | '\n' | '\r' if attr => out.push(' '),
                '<' if attr => return Err(err_at(self.src, at, "'<' in attribute value")),
                _ => out.push(c),
            }
        }
        Ok(out)
    }

    fn parse_doctype(&mut self) -> Result<(), XmlError> {
        self.expect("<!DOCTYPE")?;
        // scan to matching '>' accounting for internal subset and quotes
        let mut depth = 0i32;
        let bytes = self.src.as_bytes();
        let mut i = self.pos;
        let mut quote: u8 = 0;
        let mut subset_start = None;
        let mut subset_end = None;
        while i < bytes.len() {
            let b = bytes[i];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'[' {
                depth += 1;
                if depth == 1 {
                    subset_start = Some(i + 1);
                }
            } else if b == b']' {
                depth -= 1;
                if depth == 0 {
                    subset_end = Some(i);
                }
            } else if b == b'<' && self.src[i..].starts_with("<!--") {
                match self.src[i..].find("-->") {
                    Some(e) => {
                        i += e + 3;
                        continue;
                    }
                    None => return Err(self.err("unterminated comment in DOCTYPE")),
                }
            } else if b == b'>' && depth == 0 {
                break;
            }
            i += 1;
        }
        if i >= bytes.len() {
            return Err(self.err("unterminated DOCTYPE"));
        }
        if let (Some(s), Some(e)) = (subset_start, subset_end) {
            let subset = &self.src[s..e];
            self.parse_entity_decls(subset);
        }
        self.pos = i + 1;
        Ok(())
    }

    fn parse_entity_decls(&mut self, subset: &str) {
        let mut rest = subset;
        while let Some(i) = rest.find("<!ENTITY") {
            rest = &rest[i + 8..];
            let t = rest.trim_start();
            if t.starts_with('%') {
                continue;
            }
            let name_end = t.find(|c: char| c.is_whitespace()).unwrap_or(t.len());
            let name = &t[..name_end];
            let after = t[name_end..].trim_start();
            let q = after.chars().next().unwrap_or(' ');
            if q == '"' || q == '\'' {
                if let Some(end) = after[1..].find(q) {
                    let val = &after[1..1 + end];
                    self.entities
                        .entry(name.to_string())
                        .or_insert_with(|| val.to_string());
                }
            }
        }
    }

    fn run(&mut self) -> Result<(bool, String), XmlError> {
        let mut has_doctype = false;
        let mut version = "1.0".to_string();
        // root document node
        self.push_node(NodeKind::Document, None, None, 0);
        self.stack.push(0);
        if self.starts("<?xml") && self.src[5..].starts_with(|c: char| c.is_whitespace()) {
            let end = self
                .rest()
                .find("?>")
                .ok_or_else(|| self.err("unterminated XML declaration"))?;
            let decl = &self.rest()[5..end];
            if let Some(i) = decl.find("version") {
                let r = decl[i + 7..]
                    .trim_start()
                    .trim_start_matches('=')
                    .trim_start();
                let mut chars = r.chars();
                if let Some(q) = chars.next() {
                    version = chars.as_str().split(q).next().unwrap_or("1.0").to_string();
                }
            } else {
                return Err(self.err("XML declaration without version"));
            }
            self.pos += end + 2;
        }
        let mut seen_root = false;
        loop {
            if self.pos >= self.src.len() {
                break;
            }
            if self.stack.len() == 1 {
                // prolog / epilog
                self.skip_ws();
                if self.pos >= self.src.len() {
                    break;
                }
                if self.starts("<!--") {
                    self.comment()?;
                } else if self.starts("<?") {
                    self.pi()?;
                } else if self.starts("<!DOCTYPE") {
                    if seen_root || has_doctype {
                        return Err(self.err("misplaced DOCTYPE"));
                    }
                    self.parse_doctype()?;
                    has_doctype = true;
                } else if self.starts("<") {
                    if seen_root {
                        return Err(self.err("content after the document element"));
                    }
                    seen_root = true;
                    self.start_tag()?;
                } else {
                    return Err(self.err("text outside the document element"));
                }
                continue;
            }
            // inside an element
            let b = self.src.as_bytes()[self.pos];
            if b == b'<' {
                if self.starts("</") {
                    self.flush_text();
                    self.end_tag()?;
                } else if self.starts("<!--") {
                    self.flush_text();
                    self.comment()?;
                } else if self.starts("<![CDATA[") {
                    let start = self.pos;
                    self.pos += 9;
                    let end = self
                        .rest()
                        .find("]]>")
                        .ok_or_else(|| self.err("unterminated CDATA"))?;
                    let s = &self.src[self.pos..self.pos + end];
                    self.add_text(s, start);
                    self.pos += end + 3;
                } else if self.starts("<?") {
                    self.flush_text();
                    self.pi()?;
                } else {
                    self.flush_text();
                    self.start_tag()?;
                }
            } else {
                let start = self.pos;
                let end = self
                    .rest()
                    .find('<')
                    .map(|i| self.pos + i)
                    .unwrap_or(self.src.len());
                let raw = &self.src[start..end];
                if raw.contains("]]>") {
                    return Err(err_at(self.src, start, "']]>' in content"));
                }
                if let Some(bad) = raw.chars().find(|&c| !is_xml_char(c)) {
                    return Err(err_at(
                        self.src,
                        start,
                        format!("invalid character U+{:04X}", bad as u32),
                    ));
                }
                let text = if raw.contains('&') {
                    self.expand(raw, false, start, 0)?
                } else {
                    raw.to_string()
                };
                if raw.contains('&') && text.contains('<') {
                    // markup from entity: re-parse is out of scope; keep as text
                }
                self.add_text(&text, start);
                self.pos = end;
            }
        }
        if self.stack.len() > 1 {
            return Err(self.err("unexpected end of input (unclosed element)"));
        }
        if !seen_root {
            return Err(self.err("no document element"));
        }
        self.stack.pop();
        Ok((has_doctype, version))
    }

    fn comment(&mut self) -> Result<(), XmlError> {
        let start = self.pos;
        self.pos += 4;
        let end = self
            .rest()
            .find("-->")
            .ok_or_else(|| self.err("unterminated comment"))?;
        let body = &self.src[self.pos..self.pos + end];
        if body.contains("--") || body.ends_with('-') {
            return Err(self.err("'--' inside comment"));
        }
        self.pos += end + 3;
        let a: Atom = Arc::from(body);
        self.push_node(NodeKind::Comment, None, Some(a), start as u32);
        Ok(())
    }

    fn pi(&mut self) -> Result<(), XmlError> {
        let start = self.pos;
        self.pos += 2;
        let target = self.name()?.to_string();
        if target.eq_ignore_ascii_case("xml") {
            return Err(self.err("reserved PI target 'xml'"));
        }
        let end = self
            .rest()
            .find("?>")
            .ok_or_else(|| self.err("unterminated processing instruction"))?;
        let data = self.src[self.pos..self.pos + end].trim_start().to_string();
        self.pos += end + 2;
        let name = QName::new("", &target);
        let a: Atom = Arc::from(data.as_str());
        self.push_node(
            NodeKind::ProcessingInstruction,
            Some(name),
            Some(a),
            start as u32,
        );
        Ok(())
    }

    fn start_tag(&mut self) -> Result<(), XmlError> {
        let start = self.pos;
        self.pos += 1;
        let qname = self.name()?;
        let mut raw_attrs: Vec<RawAttr> = Vec::new();
        let mut decls: Vec<(Atom, Atom)> = Vec::new();
        let self_closing;
        loop {
            let had_ws = self.skip_ws();
            if self.starts("/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if self.starts(">") {
                self.pos += 1;
                self_closing = false;
                break;
            }
            if self.pos >= self.src.len() {
                return Err(self.err("unterminated start tag"));
            }
            if !had_ws {
                return Err(self.err("whitespace required between attributes"));
            }
            let aoff = self.pos as u32;
            let an = self.name()?;
            self.skip_ws();
            self.expect("=")?;
            self.skip_ws();
            let q = self
                .peek()
                .ok_or_else(|| self.err("expected attribute value"))?;
            if q != '"' && q != '\'' {
                return Err(self.err("attribute value must be quoted"));
            }
            self.pos += 1;
            let vend = self
                .rest()
                .find(q)
                .ok_or_else(|| self.err("unterminated attribute value"))?;
            let raw = &self.src[self.pos..self.pos + vend];
            let vat = self.pos;
            self.pos += vend + 1;
            if let Some(bad) = raw.chars().find(|&c| !is_xml_char(c)) {
                return Err(err_at(
                    self.src,
                    vat,
                    format!("invalid character U+{:04X}", bad as u32),
                ));
            }
            let value = self.expand(raw, true, vat, 0)?;
            if an == "xmlns" {
                if value == XML_NS || value == XMLNS_NS {
                    return Err(self.err("reserved namespace bound as default"));
                }
                let u = self.atom(&value);
                decls.push((Arc::from(""), u));
            } else if let Some(p) = an.strip_prefix("xmlns:") {
                if value.is_empty() {
                    return Err(self.err(format!("empty namespace for prefix '{}'", p)));
                }
                if p == "xmlns"
                    || (p == "xml" && value != XML_NS)
                    || (p != "xml" && (value == XML_NS || value == XMLNS_NS))
                {
                    return Err(self.err("reserved namespace prefix misuse"));
                }
                if p.contains(':') {
                    return Err(self.err("colon in namespace prefix"));
                }
                let pa = self.atom(p);
                let u = self.atom(&value);
                decls.push((pa, u));
            } else {
                let (prefix, local) = match an.split_once(':') {
                    Some((p, l)) => {
                        if p.is_empty() || l.is_empty() || l.contains(':') {
                            return Err(self.err(format!("malformed attribute name '{}'", an)));
                        }
                        (p.to_string(), l.to_string())
                    }
                    None => (String::new(), an.to_string()),
                };
                raw_attrs.push(RawAttr {
                    prefix,
                    local,
                    value,
                    offset: aoff,
                });
            }
        }
        // namespace scope
        self.ns_marks.push(self.ns_stack.len());
        for d in &decls {
            if decls.iter().filter(|x| x.0 == d.0).count() > 1 {
                return Err(err_at(self.src, start, "duplicate namespace declaration"));
            }
            self.ns_stack.push(d.clone());
        }
        let (prefix, local) = match qname.split_once(':') {
            Some((p, l)) => {
                if p.is_empty() || l.is_empty() || l.contains(':') {
                    return Err(err_at(
                        self.src,
                        start,
                        format!("malformed element name '{}'", qname),
                    ));
                }
                (p, l)
            }
            None => ("", qname),
        };
        let ns = match self.lookup_ns(prefix) {
            Some(u) => u,
            None if prefix.is_empty() => Arc::from(""),
            None => {
                return Err(err_at(
                    self.src,
                    start,
                    format!("undeclared namespace prefix '{}'", prefix),
                ))
            }
        };
        let lname = self.atom(local);
        let pname = self.atom(prefix);
        let name = QName {
            ns,
            local: lname,
            prefix: pname,
        };
        let id = self.push_node(NodeKind::Element, Some(name), None, start as u32);
        // attributes
        let attr_start = self.attrs.len() as u32;
        for ra in raw_attrs {
            let ns = if ra.prefix.is_empty() {
                Arc::from("")
            } else {
                match self.lookup_ns(&ra.prefix) {
                    Some(u) => u,
                    None => {
                        return Err(err_at(
                            self.src,
                            ra.offset as usize,
                            format!("undeclared namespace prefix '{}'", ra.prefix),
                        ))
                    }
                }
            };
            let local = self.atom(&ra.local);
            let prefix = self.atom(&ra.prefix);
            let an = QName { ns, local, prefix };
            if self.attrs[attr_start as usize..]
                .iter()
                .any(|a| a.name == an)
            {
                let e = err_at(
                    self.src,
                    ra.offset as usize,
                    format!("duplicate attribute '{}'", an.lexical()),
                );
                if self.opts.recover {
                    self.recovered.push(e);
                    continue;
                }
                return Err(e);
            }
            let value: Atom = Arc::from(ra.value.as_str());
            if self.opts.index_ids
                && ((an.ns.is_empty() && &*an.local == "id") || an.is(XML_NS, "id"))
            {
                let key = value.trim().to_string();
                let key: Atom = Arc::from(key.as_str());
                self.ids.entry(key).or_insert(NodeId(id));
            }
            self.attrs.push(Attribute {
                name: an,
                value,
                offset: ra.offset,
            });
        }
        let attr_end = self.attrs.len() as u32;
        let ns_start = self.nsdecls.len() as u32;
        self.nsdecls.extend(decls);
        let ns_end = self.nsdecls.len() as u32;
        {
            let n = &mut self.nodes[id as usize];
            n.attr_start = attr_start;
            n.attr_end = attr_end;
            n.ns_start = ns_start;
            n.ns_end = ns_end;
        }
        if self_closing {
            self.ns_stack.truncate(self.ns_marks.pop().unwrap());
            let end = self.nodes.len() as u32 - 1;
            self.nodes[id as usize].subtree_end = end;
        } else {
            self.stack.push(id);
        }
        Ok(())
    }

    fn end_tag(&mut self) -> Result<(), XmlError> {
        let start = self.pos;
        self.pos += 2;
        let name = self.name()?;
        self.skip_ws();
        self.expect(">")?;
        let id = self
            .stack
            .pop()
            .ok_or_else(|| err_at(self.src, start, "unexpected end tag"))?;
        if id == 0 {
            return Err(err_at(self.src, start, "unexpected end tag"));
        }
        let open = self.nodes[id as usize].name.as_ref().unwrap();
        let open_lex = if open.prefix.is_empty() {
            open.local.to_string()
        } else {
            format!("{}:{}", open.prefix, open.local)
        };
        if open_lex != name {
            return Err(err_at(
                self.src,
                start,
                format!("end tag '{}' does not match '{}'", name, open_lex),
            ));
        }
        self.ns_stack.truncate(self.ns_marks.pop().unwrap());
        let end = self.nodes.len() as u32 - 1;
        self.nodes[id as usize].subtree_end = end;
        Ok(())
    }
}

/// Maximum bytes general entities may expand to (or 4× the document, whichever is larger).
const ENTITY_BUDGET: usize = 1 << 20;

pub fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

fn parse_inner(
    uri: &str,
    text: &str,
    opts: &ParseOptions,
    enc: &str,
) -> Result<Document, XmlError> {
    // normalize line endings
    let norm;
    let src: &str = if text.contains('\r') {
        norm = text.replace("\r\n", "\n").replace('\r', "\n");
        &norm
    } else {
        text
    };
    let mut b = Builder {
        src,
        pos: 0,
        nodes: Vec::with_capacity(src.len() / 40 + 4),
        attrs: Vec::new(),
        nsdecls: Vec::new(),
        stack: Vec::new(),
        ns_stack: Vec::new(),
        ns_marks: Vec::new(),
        atoms: HashMap::new(),
        entities: HashMap::new(),
        entity_bytes: std::cell::Cell::new(0),
        ids: HashMap::new(),
        opts: opts.clone(),
        text_buf: String::new(),
        text_start: 0,
        recovered: Vec::new(),
    };
    let (has_doctype, version) = b.run()?;
    let mut line_starts = vec![0u32];
    for (i, c) in src.bytes().enumerate() {
        if c == b'\n' {
            line_starts.push(i as u32 + 1);
        }
    }
    // document node subtree end
    let n = b.nodes.len() as u32;
    b.nodes[0].subtree_end = n - 1;
    Ok(Document {
        uri: Arc::from(uri),
        nodes: b.nodes,
        attrs: b.attrs,
        nsdecls: b.nsdecls,
        line_starts,
        ids: b.ids,
        has_doctype,
        xml_version: Arc::from(version.as_str()),
        encoding: Arc::from(enc),
        recovered: b.recovered,
    })
}
