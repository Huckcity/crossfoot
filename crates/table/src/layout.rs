//! The layout model (Table Linkbase 1.0 §8): header groups with spans, labels and
//! constraints per axis, and the body cells (z → y → x) with the facts they hold. Serialized
//! as the conformance suite's layout model XML (`http://xbrl.org/2014/table/model`).

use std::collections::BTreeMap;

use crossfoot_core::xml::{escape_attr, escape_text};
use crossfoot_core::QName;
use serde::Serialize;

pub const TABLE_MODEL_NS: &str = "http://xbrl.org/2014/table/model";

/// One table resource (a table set: one table per combination of parameter values).
#[derive(Clone, Debug, Default, Serialize)]
pub struct TableLayout {
    pub table_id: Option<String>,
    pub link_role: String,
    pub label: Option<String>,
    pub tables: Vec<LayoutTable>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LayoutTable {
    /// Table parameter values used for this table (name, value).
    pub parameters: Vec<(String, String)>,
    pub headers: Vec<AxisHeaders>,
    /// Body: z slices → rows → cells (one `cells axis="z"` element per table).
    pub body: Vec<Vec<Vec<BodyCell>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub fn as_str(self) -> &'static str {
        match self {
            Axis::X => "x",
            Axis::Y => "y",
            Axis::Z => "z",
        }
    }
    pub fn parse(s: &str) -> Option<Axis> {
        match s.trim() {
            "x" => Some(Axis::X),
            "y" => Some(Axis::Y),
            "z" => Some(Axis::Z),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AxisHeaders {
    pub axis: Axis,
    pub groups: Vec<HeaderGroup>,
}

/// The headers contributed by one breakdown.
#[derive(Clone, Debug, Default, Serialize)]
pub struct HeaderGroup {
    pub label: Option<String>,
    pub rows: Vec<HeaderRow>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct HeaderRow {
    pub cells: Vec<HeaderCell>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct HeaderCell {
    pub span: usize,
    pub rollup: bool,
    pub labels: Vec<String>,
    pub constraints: Vec<Constraint>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Constraint {
    pub tag: Option<String>,
    pub aspect: AspectName,
    pub value: ConstraintValue,
}

/// An aspect as written in the layout model: `concept`, `period`, `entity-identifier`,
/// `unit`, `segment`, `scenario` or a dimension QName.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum AspectName {
    Concept,
    EntityIdentifier,
    Period,
    Unit,
    Segment,
    Scenario,
    Dimension(QName),
}

impl AspectName {
    pub fn keyword(&self) -> Option<&'static str> {
        Some(match self {
            AspectName::Concept => "concept",
            AspectName::EntityIdentifier => "entity-identifier",
            AspectName::Period => "period",
            AspectName::Unit => "unit",
            AspectName::Segment => "segment",
            AspectName::Scenario => "scenario",
            AspectName::Dimension(_) => return None,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub enum ConstraintValue {
    /// No value (a defaulted dimension).
    Empty,
    QName(QName),
    Text(String),
    Instant(String),
    Duration(String, String),
    Forever,
    Identifier {
        scheme: String,
        value: String,
    },
    Unit {
        numerator: Vec<QName>,
        denominator: Vec<QName>,
    },
    /// Serialized XML content of the value element (typed dimension members, OCC content).
    Xml(String),
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct BodyCell {
    /// `document#fragment` for each fact in the cell.
    pub facts: Vec<String>,
}

struct Writer {
    out: String,
    prefixes: BTreeMap<String, String>,
}

impl Writer {
    fn prefix(&mut self, q: &QName) -> String {
        if q.ns.is_empty() {
            return q.local.to_string();
        }
        if let Some(p) = self.prefixes.get(&*q.ns) {
            return format!("{}:{}", p, q.local);
        }
        let mut p = if q.prefix.is_empty() {
            "ns".to_string()
        } else {
            q.prefix.to_string()
        };
        if p == "xml" || p == "xmlns" || self.prefixes.values().any(|v| *v == p) {
            let base = p.clone();
            let mut i = 1;
            while self.prefixes.values().any(|v| *v == p) || p == "xml" || p == "xmlns" {
                p = format!("{}{}", base, i);
                i += 1;
            }
        }
        self.prefixes.insert(q.ns.to_string(), p.clone());
        format!("{}:{}", p, q.local)
    }
    fn text(&mut self, s: &str) {
        escape_text(s, &mut self.out);
    }
    fn indent(&mut self, n: usize) {
        self.out.push('\n');
        for _ in 0..n {
            self.out.push_str("  ");
        }
    }
}

const XBRLI: &str = "http://www.xbrl.org/2003/instance";

/// Serialize table layouts as one `tableModel` document.
pub fn to_layout_xml(layouts: &[TableLayout]) -> String {
    let mut w = Writer {
        out: String::new(),
        prefixes: BTreeMap::new(),
    };
    w.prefixes.insert(XBRLI.to_string(), "xbrli".to_string());
    for ts in layouts {
        w.indent(1);
        w.out.push_str("<tableSet>");
        if let Some(l) = &ts.label {
            w.indent(2);
            w.out.push_str("<label>");
            w.text(l);
            w.out.push_str("</label>");
        }
        for t in &ts.tables {
            w.indent(2);
            w.out.push_str("<table>");
            for (n, v) in &t.parameters {
                w.out.push_str(&format!(
                    "<!-- ${} = {} -->",
                    n.replace("--", "- -"),
                    v.replace("--", "- -")
                ));
            }
            for h in &t.headers {
                w.indent(3);
                w.out
                    .push_str(&format!("<headers axis=\"{}\">", h.axis.as_str()));
                for g in &h.groups {
                    w.indent(4);
                    w.out.push_str("<group>");
                    if let Some(l) = &g.label {
                        w.indent(5);
                        w.out.push_str("<label>");
                        w.text(l);
                        w.out.push_str("</label>");
                    }
                    for r in &g.rows {
                        w.indent(5);
                        w.out.push_str("<header>");
                        for c in &r.cells {
                            write_header_cell(&mut w, c);
                        }
                        w.out.push_str("</header>");
                    }
                    w.out.push_str("</group>");
                }
                w.out.push_str("</headers>");
            }
            w.indent(3);
            w.out.push_str("<cells axis=\"z\">");
            for z in &t.body {
                w.indent(4);
                w.out.push_str("<cells axis=\"y\">");
                for row in z {
                    w.indent(5);
                    w.out.push_str("<cells axis=\"x\">");
                    for c in row {
                        w.indent(6);
                        if c.facts.is_empty() {
                            w.out.push_str("<cell/>");
                            continue;
                        }
                        w.out.push_str("<cell>");
                        for f in &c.facts {
                            w.out.push_str("<fact>");
                            w.text(f);
                            w.out.push_str("</fact>");
                        }
                        w.out.push_str("</cell>");
                    }
                    w.out.push_str("</cells>");
                }
                w.out.push_str("</cells>");
            }
            w.out.push_str("</cells>");
            w.out.push_str("</table>");
        }
        w.out.push_str("</tableSet>");
    }
    let body = std::mem::take(&mut w.out);
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<tableModel xmlns=\"");
    out.push_str(TABLE_MODEL_NS);
    out.push('"');
    for (ns, p) in &w.prefixes {
        out.push_str(&format!(" xmlns:{}=\"", p));
        escape_attr(ns, &mut out);
        out.push('"');
    }
    out.push('>');
    out.push_str(&body);
    out.push_str("\n</tableModel>\n");
    out
}

fn write_header_cell(w: &mut Writer, c: &HeaderCell) {
    w.indent(6);
    w.out.push_str("<cell");
    if c.span > 1 {
        w.out.push_str(&format!(" span=\"{}\"", c.span));
    }
    if c.rollup {
        w.out.push_str(" rollup=\"true\"");
    }
    if c.labels.is_empty() && c.constraints.is_empty() {
        w.out.push_str("/>");
        return;
    }
    w.out.push('>');
    for l in &c.labels {
        w.indent(7);
        w.out.push_str("<label>");
        w.text(l);
        w.out.push_str("</label>");
    }
    for k in &c.constraints {
        w.indent(7);
        match &k.tag {
            Some(t) => {
                w.out.push_str("<constraint tag=\"");
                escape_attr(t, &mut w.out);
                w.out.push_str("\">");
            }
            None => w.out.push_str("<constraint>"),
        }
        w.indent(8);
        w.out.push_str("<aspect>");
        match &k.aspect {
            AspectName::Dimension(q) => {
                let s = w.prefix(q);
                w.text(&s);
            }
            a => w.out.push_str(a.keyword().unwrap_or("")),
        }
        w.out.push_str("</aspect>");
        w.indent(8);
        write_value(w, &k.value);
        w.out.push_str("</constraint>");
    }
    w.out.push_str("</cell>");
}

fn write_value(w: &mut Writer, v: &ConstraintValue) {
    match v {
        ConstraintValue::Empty => w.out.push_str("<value/>"),
        ConstraintValue::QName(q) => {
            let s = w.prefix(q);
            w.out.push_str("<value>");
            w.text(&s);
            w.out.push_str("</value>");
        }
        ConstraintValue::Text(t) => {
            w.out.push_str("<value>");
            w.text(t);
            w.out.push_str("</value>");
        }
        ConstraintValue::Instant(i) => {
            w.out.push_str("<value><xbrli:instant>");
            w.text(i);
            w.out.push_str("</xbrli:instant></value>");
        }
        ConstraintValue::Duration(s, e) => {
            w.out.push_str("<value><xbrli:startDate>");
            w.text(s);
            w.out.push_str("</xbrli:startDate><xbrli:endDate>");
            w.text(e);
            w.out.push_str("</xbrli:endDate></value>");
        }
        ConstraintValue::Forever => w.out.push_str("<value><xbrli:forever/></value>"),
        ConstraintValue::Identifier { scheme, value } => {
            w.out.push_str("<value><xbrli:identifier scheme=\"");
            escape_attr(scheme, &mut w.out);
            w.out.push_str("\">");
            w.text(value);
            w.out.push_str("</xbrli:identifier></value>");
        }
        ConstraintValue::Unit {
            numerator,
            denominator,
        } => {
            w.out.push_str("<value><xbrli:unit>");
            let measures = |w: &mut Writer, ms: &[QName]| {
                for m in ms {
                    let s = w.prefix(m);
                    w.out.push_str("<xbrli:measure>");
                    w.text(&s);
                    w.out.push_str("</xbrli:measure>");
                }
            };
            if denominator.is_empty() {
                measures(w, numerator);
            } else {
                w.out.push_str("<xbrli:divide><xbrli:unitNumerator>");
                measures(w, numerator);
                w.out
                    .push_str("</xbrli:unitNumerator><xbrli:unitDenominator>");
                measures(w, denominator);
                w.out.push_str("</xbrli:unitDenominator></xbrli:divide>");
            }
            w.out.push_str("</xbrli:unit></value>");
        }
        ConstraintValue::Xml(x) => {
            w.out.push_str("<value>");
            w.out.push_str(x);
            w.out.push_str("</value>");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_xml_shape() {
        let cell = HeaderCell {
            span: 2,
            rollup: false,
            labels: vec!["Label & co".into()],
            constraints: vec![Constraint {
                tag: None,
                aspect: AspectName::Dimension(QName::with_prefix("urn:t", "D", "t")),
                value: ConstraintValue::QName(QName::with_prefix("urn:t", "d1", "t")),
            }],
        };
        let t = LayoutTable {
            parameters: vec![],
            headers: vec![AxisHeaders {
                axis: Axis::X,
                groups: vec![HeaderGroup {
                    label: Some("G".into()),
                    rows: vec![HeaderRow { cells: vec![cell] }],
                }],
            }],
            body: vec![vec![vec![
                BodyCell {
                    facts: vec!["file:///i.xml#f1".into()],
                },
                BodyCell::default(),
            ]]],
        };
        let xml = to_layout_xml(&[TableLayout {
            label: Some("T".into()),
            tables: vec![t],
            ..Default::default()
        }]);
        let doc = crossfoot_core::xml::parse_str("t.xml", &xml).expect("well-formed");
        let root = doc.document_element().unwrap();
        assert!(root.is(TABLE_MODEL_NS, "tableModel"));
        assert!(xml.contains("<cell span=\"2\">"));
        assert!(xml.contains("<label>Label &amp; co</label>"));
        assert!(xml.contains("<aspect>t:D</aspect>"));
        assert!(xml.contains("xmlns:t=\"urn:t\""));
        assert!(xml.contains("<fact>file:///i.xml#f1</fact>"));
        assert!(xml.contains("<cell/>"));
    }
}
