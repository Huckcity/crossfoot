//! XML Schema 1.0 regular expressions (Part 2, Appendix F) translated to the Rust `regex`
//! dialect. The translation parses the XSD grammar fully and re-emits every literal as an
//! escaped code point, so no Rust metacharacter can leak through. Patterns are implicitly
//! anchored at both ends.

use regex::Regex;

/// Compile an XSD pattern facet value into an anchored Rust regex.
pub fn compile(pattern: &str) -> Result<Regex, String> {
    let rust = translate(pattern)?;
    regex::RegexBuilder::new(&rust)
        .size_limit(64 << 20)
        .dfa_size_limit(16 << 20)
        .build()
        .map_err(|e| e.to_string())
}

/// Translate an XSD regex into an anchored Rust regex source string.
pub fn translate(pattern: &str) -> Result<String, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut p = Parser {
        s: &chars,
        i: 0,
        out: String::new(),
    };
    p.out.push_str("\\A(?:");
    p.reg_exp()?;
    if p.i != chars.len() {
        return Err(format!("unexpected '{}' at {}", chars[p.i], p.i));
    }
    p.out.push_str(")\\z");
    Ok(p.out)
}

struct Parser<'a> {
    s: &'a [char],
    i: usize,
    out: String,
}

fn lit(c: char, out: &mut String) {
    if c.is_ascii_alphanumeric() {
        out.push(c);
    } else {
        out.push_str(&format!("\\x{{{:X}}}", c as u32));
    }
}

/// Name-start characters (XML 1.0 fifth edition, without ':' handled by caller).
const NAME_START: &[(u32, u32)] = &[
    (0x3A, 0x3A),
    (0x41, 0x5A),
    (0x5F, 0x5F),
    (0x61, 0x7A),
    (0xC0, 0xD6),
    (0xD8, 0xF6),
    (0xF8, 0x2FF),
    (0x370, 0x37D),
    (0x37F, 0x1FFF),
    (0x200C, 0x200D),
    (0x2070, 0x218F),
    (0x2C00, 0x2FEF),
    (0x3001, 0xD7FF),
    (0xF900, 0xFDCF),
    (0xFDF0, 0xFFFD),
    (0x10000, 0xEFFFF),
];
const NAME_EXTRA: &[(u32, u32)] = &[
    (0x2D, 0x2E),
    (0x30, 0x39),
    (0xB7, 0xB7),
    (0x300, 0x36F),
    (0x203F, 0x2040),
];

fn ranges(rs: &[(u32, u32)]) -> String {
    let mut s = String::new();
    for &(a, b) in rs {
        if a == b {
            s.push_str(&format!("\\x{{{:X}}}", a));
        } else {
            s.push_str(&format!("\\x{{{:X}}}-\\x{{{:X}}}", a, b));
        }
    }
    s
}

/// Unicode blocks as named by XML Schema 1.0 (Unicode 3.1).
const BLOCKS: &[(&str, u32, u32)] = &[
    ("BasicLatin", 0x0000, 0x007F),
    ("Latin-1Supplement", 0x0080, 0x00FF),
    ("LatinExtended-A", 0x0100, 0x017F),
    ("LatinExtended-B", 0x0180, 0x024F),
    ("IPAExtensions", 0x0250, 0x02AF),
    ("SpacingModifierLetters", 0x02B0, 0x02FF),
    ("CombiningDiacriticalMarks", 0x0300, 0x036F),
    ("Greek", 0x0370, 0x03FF),
    ("Cyrillic", 0x0400, 0x04FF),
    ("Armenian", 0x0530, 0x058F),
    ("Hebrew", 0x0590, 0x05FF),
    ("Arabic", 0x0600, 0x06FF),
    ("Syriac", 0x0700, 0x074F),
    ("Thaana", 0x0780, 0x07BF),
    ("Devanagari", 0x0900, 0x097F),
    ("Bengali", 0x0980, 0x09FF),
    ("Gurmukhi", 0x0A00, 0x0A7F),
    ("Gujarati", 0x0A80, 0x0AFF),
    ("Oriya", 0x0B00, 0x0B7F),
    ("Tamil", 0x0B80, 0x0BFF),
    ("Telugu", 0x0C00, 0x0C7F),
    ("Kannada", 0x0C80, 0x0CFF),
    ("Malayalam", 0x0D00, 0x0D7F),
    ("Sinhala", 0x0D80, 0x0DFF),
    ("Thai", 0x0E00, 0x0E7F),
    ("Lao", 0x0E80, 0x0EFF),
    ("Tibetan", 0x0F00, 0x0FFF),
    ("Myanmar", 0x1000, 0x109F),
    ("Georgian", 0x10A0, 0x10FF),
    ("HangulJamo", 0x1100, 0x11FF),
    ("Ethiopic", 0x1200, 0x137F),
    ("Cherokee", 0x13A0, 0x13FF),
    ("UnifiedCanadianAboriginalSyllabics", 0x1400, 0x167F),
    ("Ogham", 0x1680, 0x169F),
    ("Runic", 0x16A0, 0x16FF),
    ("Khmer", 0x1780, 0x17FF),
    ("Mongolian", 0x1800, 0x18AF),
    ("LatinExtendedAdditional", 0x1E00, 0x1EFF),
    ("GreekExtended", 0x1F00, 0x1FFF),
    ("GeneralPunctuation", 0x2000, 0x206F),
    ("SuperscriptsandSubscripts", 0x2070, 0x209F),
    ("CurrencySymbols", 0x20A0, 0x20CF),
    ("CombiningMarksforSymbols", 0x20D0, 0x20FF),
    ("LetterlikeSymbols", 0x2100, 0x214F),
    ("NumberForms", 0x2150, 0x218F),
    ("Arrows", 0x2190, 0x21FF),
    ("MathematicalOperators", 0x2200, 0x22FF),
    ("MiscellaneousTechnical", 0x2300, 0x23FF),
    ("ControlPictures", 0x2400, 0x243F),
    ("OpticalCharacterRecognition", 0x2440, 0x245F),
    ("EnclosedAlphanumerics", 0x2460, 0x24FF),
    ("BoxDrawing", 0x2500, 0x257F),
    ("BlockElements", 0x2580, 0x259F),
    ("GeometricShapes", 0x25A0, 0x25FF),
    ("MiscellaneousSymbols", 0x2600, 0x26FF),
    ("Dingbats", 0x2700, 0x27BF),
    ("BraillePatterns", 0x2800, 0x28FF),
    ("CJKRadicalsSupplement", 0x2E80, 0x2EFF),
    ("KangxiRadicals", 0x2F00, 0x2FDF),
    ("IdeographicDescriptionCharacters", 0x2FF0, 0x2FFF),
    ("CJKSymbolsandPunctuation", 0x3000, 0x303F),
    ("Hiragana", 0x3040, 0x309F),
    ("Katakana", 0x30A0, 0x30FF),
    ("Bopomofo", 0x3100, 0x312F),
    ("HangulCompatibilityJamo", 0x3130, 0x318F),
    ("Kanbun", 0x3190, 0x319F),
    ("BopomofoExtended", 0x31A0, 0x31BF),
    ("EnclosedCJKLettersandMonths", 0x3200, 0x32FF),
    ("CJKCompatibility", 0x3300, 0x33FF),
    ("CJKUnifiedIdeographsExtensionA", 0x3400, 0x4DB5),
    ("CJKUnifiedIdeographs", 0x4E00, 0x9FFF),
    ("YiSyllables", 0xA000, 0xA48F),
    ("YiRadicals", 0xA490, 0xA4CF),
    ("HangulSyllables", 0xAC00, 0xD7A3),
    ("HighSurrogates", 0xD800, 0xDB7F),
    ("HighPrivateUseSurrogates", 0xDB80, 0xDBFF),
    ("LowSurrogates", 0xDC00, 0xDFFF),
    ("PrivateUse", 0xE000, 0xF8FF),
    ("PrivateUse", 0xF0000, 0xFFFFD),
    ("PrivateUse", 0x100000, 0x10FFFD),
    ("CJKCompatibilityIdeographs", 0xF900, 0xFAFF),
    ("AlphabeticPresentationForms", 0xFB00, 0xFB4F),
    ("ArabicPresentationForms-A", 0xFB50, 0xFDFF),
    ("CombiningHalfMarks", 0xFE20, 0xFE2F),
    ("CJKCompatibilityForms", 0xFE30, 0xFE4F),
    ("SmallFormVariants", 0xFE50, 0xFE6F),
    ("ArabicPresentationForms-B", 0xFE70, 0xFEFE),
    ("Specials", 0xFEFF, 0xFEFF),
    ("HalfwidthandFullwidthForms", 0xFF00, 0xFFEF),
    ("Specials", 0xFFF0, 0xFFFD),
    ("OldItalic", 0x10300, 0x1032F),
    ("Gothic", 0x10330, 0x1034F),
    ("Deseret", 0x10400, 0x1044F),
    ("ByzantineMusicalSymbols", 0x1D000, 0x1D0FF),
    ("MusicalSymbols", 0x1D100, 0x1D1FF),
    ("MathematicalAlphanumericSymbols", 0x1D400, 0x1D7FF),
    ("CJKUnifiedIdeographsExtensionB", 0x20000, 0x2A6D6),
    ("CJKCompatibilityIdeographsSupplement", 0x2F800, 0x2FA1F),
    ("Tags", 0xE0000, 0xE007F),
];

const CATEGORIES: &[&str] = &[
    "L", "Lu", "Ll", "Lt", "Lm", "Lo", "M", "Mn", "Mc", "Me", "N", "Nd", "Nl", "No", "P", "Pc",
    "Pd", "Ps", "Pe", "Pi", "Pf", "Po", "Z", "Zs", "Zl", "Zp", "S", "Sm", "Sc", "Sk", "So", "C",
    "Cc", "Cf", "Co", "Cn",
];

/// `\d` content: Nd adjusted towards Unicode 3.1.
const DIGIT: &str = "[\\p{Nd}\\x{1369}-\\x{1371}]--[\\x{BE6}]";

/// A class item that never matches (for blocks made only of surrogates).
const NOTHING: &str = "[\\x{0}&&\\x{1}]";

/// The positive class content (usable inside `[...]`) for a `\p{name}` property.
fn property(name: &str) -> Result<String, String> {
    if let Some(block) = name.strip_prefix("Is") {
        let mut s = String::new();
        let mut found = false;
        for &(b, lo, hi) in BLOCKS {
            if b == block {
                found = true;
                // Rust chars exclude surrogates; clip them out.
                let mut push = |a: u32, z: u32| {
                    if a <= z {
                        s.push_str(&ranges(&[(a, z)]));
                    }
                };
                if hi < 0xD800 || lo > 0xDFFF {
                    push(lo, hi);
                } else {
                    push(lo, 0xD7FF.min(hi));
                    push(0xE000.max(lo), hi);
                }
            }
        }
        if !found {
            return Err(format!("unknown block {}", block));
        }
        if s.is_empty() {
            s.push_str(NOTHING);
        }
        return Ok(s);
    }
    if CATEGORIES.contains(&name) {
        return Ok(format!("\\p{{{}}}", name));
    }
    Err(format!("unknown category {}", name))
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn reg_exp(&mut self) -> Result<(), String> {
        self.branch()?;
        while self.peek() == Some('|') {
            self.i += 1;
            self.out.push('|');
            self.branch()?;
        }
        Ok(())
    }
    fn branch(&mut self) -> Result<(), String> {
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            self.piece()?;
        }
        Ok(())
    }
    fn piece(&mut self) -> Result<(), String> {
        let start = self.out.len();
        self.atom()?;
        // wrap the atom so a quantifier applies to all of it
        match self.peek() {
            Some('?') | Some('*') | Some('+') => {
                let c = self.peek().unwrap();
                self.i += 1;
                self.wrap(start);
                self.out.push(c);
            }
            Some('{') => {
                self.i += 1;
                let mut q = String::from("{");
                let min = self.number()?;
                q.push_str(&min.to_string());
                match self.peek() {
                    Some('}') => {
                        self.i += 1;
                    }
                    Some(',') => {
                        self.i += 1;
                        q.push(',');
                        if self.peek() == Some('}') {
                            self.i += 1;
                        } else {
                            let max = self.number()?;
                            if max < min {
                                return Err("quantifier max < min".into());
                            }
                            q.push_str(&max.to_string());
                            if self.peek() != Some('}') {
                                return Err("unterminated quantifier".into());
                            }
                            self.i += 1;
                        }
                    }
                    _ => return Err("bad quantifier".into()),
                }
                q.push('}');
                self.wrap(start);
                self.out.push_str(&q);
            }
            _ => {}
        }
        Ok(())
    }
    fn wrap(&mut self, start: usize) {
        let atom = self.out.split_off(start);
        self.out.push_str("(?:");
        self.out.push_str(&atom);
        self.out.push(')');
    }
    fn number(&mut self) -> Result<u32, String> {
        let st = self.i;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.i += 1;
        }
        if st == self.i {
            return Err("expected number in quantifier".into());
        }
        let s: String = self.s[st..self.i].iter().collect();
        s.parse().map_err(|_| "quantifier too large".to_string())
    }
    fn atom(&mut self) -> Result<(), String> {
        let c = self.peek().ok_or("unexpected end")?;
        match c {
            '(' => {
                self.i += 1;
                self.out.push_str("(?:");
                self.reg_exp()?;
                if self.peek() != Some(')') {
                    return Err("unbalanced (".into());
                }
                self.i += 1;
                self.out.push(')');
            }
            '[' => {
                let cls = self.char_class_expr()?;
                self.out.push_str(&cls);
            }
            '.' => {
                self.i += 1;
                self.out.push_str("[^\\n\\r]");
            }
            '\\' => {
                let item = self.escape(false)?;
                match item {
                    Esc::Char(ch) => lit(ch, &mut self.out),
                    Esc::Class(s) => {
                        self.out.push('[');
                        self.out.push_str(&s);
                        self.out.push(']');
                    }
                }
            }
            '?' | '*' | '+' | '{' | '}' | ')' | ']' | '|' => {
                return Err(format!("unexpected metacharacter '{}'", c))
            }
            _ => {
                self.i += 1;
                lit(c, &mut self.out);
            }
        }
        Ok(())
    }

    /// Parse an escape starting at `\`. Returns a single char or class content.
    fn escape(&mut self, in_class: bool) -> Result<Esc, String> {
        self.i += 1; // backslash
        let c = self.peek().ok_or("dangling backslash")?;
        self.i += 1;
        let _ = in_class;
        Ok(match c {
            'n' => Esc::Char('\n'),
            'r' => Esc::Char('\r'),
            't' => Esc::Char('\t'),
            '\\' | '|' | '.' | '?' | '*' | '+' | '(' | ')' | '{' | '}' | '-' | '[' | ']' | '^' => {
                Esc::Char(c)
            }
            's' => Esc::Class("\\x{20}\\x{9}\\x{A}\\x{D}".into()),
            'S' => Esc::Class("[^\\x{20}\\x{9}\\x{A}\\x{D}]".into()),
            'i' => Esc::Class(ranges(NAME_START)),
            'I' => Esc::Class(format!("[^{}]", ranges(NAME_START))),
            'c' => Esc::Class(format!("{}{}", ranges(NAME_START), ranges(NAME_EXTRA))),
            'C' => Esc::Class(format!("[^{}{}]", ranges(NAME_START), ranges(NAME_EXTRA))),
            // XSD 1.0 uses the Unicode 3.1 database: Ethiopic digits were Nd, Tamil zero
            // was unassigned.
            'd' => Esc::Class(format!("[{}]", DIGIT)),
            'D' => Esc::Class(format!("[^{}]", DIGIT)),
            'w' => Esc::Class("[^\\p{P}\\p{Z}\\p{C}]".into()),
            'W' => Esc::Class("\\p{P}\\p{Z}\\p{C}".into()),
            'p' | 'P' => {
                if self.peek() != Some('{') {
                    return Err("expected { after \\p".into());
                }
                self.i += 1;
                let st = self.i;
                while matches!(self.peek(), Some(ch) if ch != '}') {
                    self.i += 1;
                }
                if self.peek() != Some('}') {
                    return Err("unterminated \\p{".into());
                }
                let name: String = self.s[st..self.i].iter().collect();
                self.i += 1;
                let pos = property(&name)?;
                if c == 'p' {
                    Esc::Class(pos)
                } else {
                    Esc::Class(format!("[^{}]", pos))
                }
            }
            _ => return Err(format!("invalid escape \\{}", c)),
        })
    }

    /// `[` charGroup `]` → a complete Rust class `[...]`.
    fn char_class_expr(&mut self) -> Result<String, String> {
        self.i += 1; // [
        let neg = if self.peek() == Some('^') {
            self.i += 1;
            true
        } else {
            false
        };
        let mut items = String::new();
        let mut count = 0usize;
        let mut sub: Option<String> = None;
        loop {
            let c = self.peek().ok_or("unterminated character class")?;
            match c {
                ']' => {
                    if count == 0 {
                        return Err("empty character class".into());
                    }
                    self.i += 1;
                    break;
                }
                '[' => return Err("unescaped [ in character class".into()),
                '-' => {
                    // subtraction `-[`, or a literal hyphen at the start / end of the group
                    if self.s.get(self.i + 1) == Some(&'[') {
                        if count == 0 {
                            return Err("subtraction without a base group".into());
                        }
                        self.i += 1;
                        sub = Some(self.char_class_expr()?);
                        if self.peek() != Some(']') {
                            return Err("subtraction must end the class".into());
                        }
                        self.i += 1;
                        break;
                    }
                    // XSD 1.0 only allows a bare '-' at the start or end of a group; like
                    // Xerces, accept it elsewhere as a literal hyphen ("[a-a-x-x]").
                    self.i += 1;
                    lit('-', &mut items);
                    count += 1;
                }
                _ => {
                    let first = if c == '\\' {
                        self.escape(true)?
                    } else {
                        self.i += 1;
                        Esc::Char(c)
                    };
                    match first {
                        Esc::Class(s) => {
                            items.push_str(&s);
                        }
                        Esc::Char(lo) => {
                            // range?
                            if self.peek() == Some('-')
                                && self
                                    .s
                                    .get(self.i + 1)
                                    .is_some_and(|&n| n != '[' && n != ']')
                            {
                                self.i += 1;
                                let hc = self.peek().unwrap();
                                let hi = if hc == '\\' {
                                    match self.escape(true)? {
                                        Esc::Char(h) => h,
                                        Esc::Class(_) => {
                                            return Err("class escape as range end".into())
                                        }
                                    }
                                } else if hc == '[' {
                                    return Err("bad range end".into());
                                } else {
                                    self.i += 1;
                                    hc
                                };
                                if hi < lo {
                                    return Err("range out of order".into());
                                }
                                lit(lo, &mut items);
                                items.push('-');
                                lit(hi, &mut items);
                            } else {
                                lit(lo, &mut items);
                            }
                        }
                    }
                    count += 1;
                }
            }
        }
        let base = if neg {
            format!("[^{}]", items)
        } else {
            format!("[{}]", items)
        };
        Ok(match sub {
            Some(s) => format!("[{}--{}]", base, s),
            None => base,
        })
    }
}

enum Esc {
    Char(char),
    Class(String),
}

#[cfg(test)]
mod tests {
    use super::compile;

    fn m(p: &str, s: &str) -> bool {
        compile(p)
            .unwrap_or_else(|e| panic!("{p}: {e}"))
            .is_match(s)
    }

    #[test]
    fn basics() {
        assert!(m("abc", "abc"));
        assert!(!m("abc", "xabc"));
        assert!(m("a|b", "b"));
        assert!(m("[a-z]{2,3}", "ab"));
        assert!(!m("[a-z]{2,3}", "abcd"));
        assert!(m("\\d+", "123"));
        assert!(m("$^", "$^"));
        assert!(m(".", "x"));
        assert!(!m(".", "\n"));
        assert!(m("[a-z-[aeiou]]+", "bcd"));
        assert!(!m("[a-z-[aeiou]]+", "bad"));
        assert!(m("[^a-z-[0-9]]", "A"));
        assert!(!m("[^a-z-[0-9]]", "5"));
        assert!(m("\\p{IsBasicLatin}+", "hello"));
        assert!(!m("\\p{IsBasicLatin}", "é"));
        assert!(m("\\p{Lu}\\p{Ll}*", "Hello"));
        assert!(m("\\i\\c*", "_a1-b"));
        assert!(!m("\\i\\c*", "1a"));
        assert!(m("[\\-a]", "-"));
        assert!(m("[a-]", "-"));
        assert!(m("[-a]", "-"));
        assert!(m("\\w", "a"));
        assert!(!m("\\w", "!"));
        assert!(m("(ab)*", ""));
        assert!(m("a{0}", ""));
        assert!(m("[&&]", "&"));
        assert!(m("[\\p{IsHighSurrogates}a]", "a"));
        assert!(m("\\P{IsLowSurrogates}", "a"));
        assert!(compile("a{2,1}").is_err());
        assert!(compile("[a").is_err());
        assert!(compile("a**").is_err());
        assert!(compile("\\q").is_err());
    }
}
