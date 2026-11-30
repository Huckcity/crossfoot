//! Diagnostics: every validation result in Crossfoot is a `Diagnostic` with a spec error code.
//!
//! Codes follow the conventions the conformance suites and Arelle use, so results can be
//! compared directly: `xbrl.4.9` / `xbrl.5.2.5.2` style section codes for XBRL 2.1,
//! QName codes such as `xbrldte:HypercubeElementIsNotAbstractError`, `xbrldie:...`,
//! `ix11.10.1.2:...` / `ixe:...` for Inline XBRL, `xbrlfe:...`, `xbrlve:...`, `xbrlcae:...`
//! for formula, `xbrlte:...` for table linkbase, `xmlSchema:...` for schema validity,
//! `xmlSyntax` for well-formedness, and filing-rule codes (`ESEF.2.2.1...`, `UK.JFCVC...`).

use crate::Atom;
use serde::Serialize;
use std::fmt;

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    /// Inconsistency reported by an assertion or calculation (does not make a document invalid
    /// under its spec but is reported as an error by filing systems).
    Inconsistency,
    Error,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq, Hash)]
pub struct Location {
    pub uri: Atom,
    pub line: u32,
    pub col: u32,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.uri, self.line, self.col)
    }
}

impl Location {
    pub fn of(node: crate::Node<'_>) -> Location {
        let (line, col) = node.line_col();
        Location {
            uri: node.doc.uri.clone(),
            line,
            col,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Diagnostic {
    pub code: Atom,
    pub severity: Severity,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<Location>,
}

impl Diagnostic {
    pub fn error(code: &str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            code: code.into(),
            severity: Severity::Error,
            message: message.into(),
            location: None,
            related: vec![],
        }
    }
    pub fn warning(code: &str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(code, message)
        }
    }
    pub fn inconsistency(code: &str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Inconsistency,
            ..Diagnostic::error(code, message)
        }
    }
    pub fn info(code: &str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Info,
            ..Diagnostic::error(code, message)
        }
    }
    pub fn at(mut self, node: crate::Node<'_>) -> Diagnostic {
        self.location = Some(Location::of(node));
        self
    }
    pub fn at_loc(mut self, loc: Option<Location>) -> Diagnostic {
        self.location = loc;
        self
    }
    pub fn with_related(mut self, node: crate::Node<'_>) -> Diagnostic {
        self.related.push(Location::of(node));
        self
    }
    pub fn is_error(&self) -> bool {
        matches!(self.severity, Severity::Error | Severity::Inconsistency)
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sev = match self.severity {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Inconsistency => "inconsistency",
            Severity::Error => "error",
        };
        match &self.location {
            Some(l) => write!(f, "[{}] {} {}: {}", self.code, sev, l, self.message),
            None => write!(f, "[{}] {}: {}", self.code, sev, self.message),
        }
    }
}

/// A growable list of diagnostics with helpers.
#[derive(Default, Clone, Debug, Serialize)]
pub struct Diagnostics(pub Vec<Diagnostic>);

impl Diagnostics {
    pub fn new() -> Self {
        Diagnostics(Vec::new())
    }
    pub fn push(&mut self, d: Diagnostic) {
        self.0.push(d);
    }
    pub fn extend(&mut self, it: impl IntoIterator<Item = Diagnostic>) {
        self.0.extend(it);
    }
    pub fn has_errors(&self) -> bool {
        self.0.iter().any(|d| d.is_error())
    }
    pub fn codes(&self) -> Vec<&str> {
        self.0.iter().map(|d| &*d.code).collect()
    }
    pub fn into_vec(self) -> Vec<Diagnostic> {
        self.0
    }
}

impl IntoIterator for Diagnostics {
    type Item = Diagnostic;
    type IntoIter = std::vec::IntoIter<Diagnostic>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
