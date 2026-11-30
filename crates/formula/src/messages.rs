//! Generic messages (XBRL Generic Messages 1.0): text with `{XPath}` substitutions.

use crossfoot_core::xml::Node;
use crossfoot_xpath::xpath::eval::atomize;
use crossfoot_xpath::{XError, XResult};

use crate::eval::{EvalState, Proc};

/// Split message text into literal and expression parts; `Err(code)` for unbalanced braces.
pub fn parse(text: &str) -> Result<Vec<(bool, String)>, &'static str> {
    let mut parts = Vec::new();
    let mut lit = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '{' {
            if chars.get(i + 1) == Some(&'{') {
                lit.push('{');
                i += 2;
                continue;
            }
            // expression up to matching '}' (outside string literals)
            let mut j = i + 1;
            let mut expr = String::new();
            let mut quote: Option<char> = None;
            let mut closed = false;
            while j < chars.len() {
                let d = chars[j];
                if let Some(q) = quote {
                    if d == q {
                        quote = None;
                    }
                    expr.push(d);
                } else if d == '"' || d == '\'' {
                    quote = Some(d);
                    expr.push(d);
                } else if d == '}' {
                    closed = true;
                    break;
                } else if d == '{' {
                    return Err("xbrlmsge:missingRightCurlyBracketInMessage");
                } else {
                    expr.push(d);
                }
                j += 1;
            }
            if !closed {
                return Err("xbrlmsge:missingRightCurlyBracketInMessage");
            }
            if !lit.is_empty() {
                parts.push((false, std::mem::take(&mut lit)));
            }
            parts.push((true, expr));
            i = j + 1;
            continue;
        }
        if c == '}' {
            if chars.get(i + 1) == Some(&'}') {
                lit.push('}');
                i += 2;
                continue;
            }
            return Err("xbrlmsge:missingLeftCurlyBracketInMessage");
        }
        lit.push(c);
        i += 1;
    }
    if !lit.is_empty() {
        parts.push((false, lit));
    }
    Ok(parts)
}

pub fn evaluate(p: &Proc<'_>, st: &EvalState, n: Node<'_>) -> XResult<String> {
    let text = n.string_value();
    let parts = parse(&text).map_err(|c| XError::new(c.split(':').nth(1).unwrap_or(c), c))?;
    let mut out = String::new();
    for (is_expr, s) in parts {
        if is_expr {
            let v = p.eval_expr(Some(st), n, &s, None)?;
            let a = atomize(&v)?;
            out.push_str(
                &a.iter()
                    .map(|x| x.to_string_owned())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        } else {
            out.push_str(&s);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn parses_message_expressions() {
        let p = parse("Value {$a} is {{literal}} and {concat('}', $b)}").unwrap();
        assert_eq!(p.len(), 4);
        assert!(p[1].0 && p[1].1 == "$a");
        assert_eq!(p[2].1, " is {literal} and ");
        assert!(p[3].0);
        assert_eq!(
            parse("bad } here"),
            Err("xbrlmsge:missingLeftCurlyBracketInMessage")
        );
        assert_eq!(
            parse("bad { here"),
            Err("xbrlmsge:missingRightCurlyBracketInMessage")
        );
    }
}
