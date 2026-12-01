//! A tiny XML element tree for writing reports.

use crossfoot_core::xml::escape_attr;

#[derive(Clone, Debug)]
pub enum Item {
    El(El),
    Comment(String),
}

#[derive(Clone, Debug, Default)]
pub struct El {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Item>,
}

impl El {
    pub fn new(name: &str) -> El {
        El {
            name: name.to_string(),
            ..Default::default()
        }
    }
    pub fn attr(mut self, k: &str, v: impl Into<String>) -> El {
        self.attrs.push((k.to_string(), v.into()));
        self
    }
    pub fn push(&mut self, c: El) -> &mut El {
        self.children.push(Item::El(c));
        match self.children.last_mut() {
            Some(Item::El(e)) => e,
            _ => unreachable!(),
        }
    }
    pub fn comment(&mut self, c: impl Into<String>) {
        // "--" is not allowed inside comments
        self.children
            .push(Item::Comment(c.into().replace("--", "- -")));
    }
    pub fn last_el_mut(&mut self) -> Option<&mut El> {
        self.children.iter_mut().rev().find_map(|c| match c {
            Item::El(e) => Some(e),
            _ => None,
        })
    }
    pub fn write(&self, out: &mut String, depth: usize) {
        let pad = "  ".repeat(depth);
        out.push_str(&pad);
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            escape_attr(v, out);
            out.push('"');
        }
        if self.children.is_empty() {
            out.push_str("/>\n");
            return;
        }
        out.push_str(">\n");
        for c in &self.children {
            match c {
                Item::El(e) => e.write(out, depth + 1),
                Item::Comment(t) => {
                    out.push_str(&pad);
                    out.push_str("  <!--");
                    out.push_str(&t.replace("-->", "- ->"));
                    out.push_str("-->\n");
                }
            }
        }
        out.push_str(&pad);
        out.push_str("</");
        out.push_str(&self.name);
        out.push_str(">\n");
    }
}
