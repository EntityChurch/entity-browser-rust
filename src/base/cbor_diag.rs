//! ⭐ **CBOR diagnostic notation** (RFC 8949 §8, the extended form of RFC 8610 Appendix G) — the text a person reads
//! and writes for a record that is CBOR underneath (operator 12-20: *"we use CBOR, so we show diagnostic CBOR, not
//! JSON"*).
//!
//! [`to_diag`] prints a value; [`parse`] reads one back; `entity_ecf::to_ecf` over it gives the deterministic CBOR (ECF)
//! a record is kept in.
//! The subset is what records carry: maps, arrays, text, byte strings (`h'…'`),
//! integers, floats, `true` / `false` / `null`, and `/ comments /` between items. Tags and indefinite lengths are
//! refused with a reason, never read as something else.
//!
//! ⚠ **Ours, not the SDK's yet**: `bindings/sdk` has no text form, and `cbor-diag` (what `bindings/ffi` uses)
//! carries a dependency tree we do not take into the page. A second client wanting this is the trigger to move it.

use ciborium::Value;

/// `value` as diagnostic notation, indented two spaces a level. A map or array whose items are all scalars and fit
/// on one line is kept on one line.
pub fn to_diag(value: &Value) -> String {
    let mut out = String::new();
    write(value, 0, &mut out);
    out
}

fn write(v: &Value, depth: usize, out: &mut String) {
    let flat = flat_of(v);
    if flat.len() + depth * 2 <= 100 {
        out.push_str(&flat);
        return;
    }
    let pad = "  ".repeat(depth + 1);
    match v {
        Value::Array(items) => {
            out.push_str("[\n");
            for (i, x) in items.iter().enumerate() {
                out.push_str(&pad);
                write(x, depth + 1, out);
                out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&"  ".repeat(depth));
            out.push(']');
        }
        Value::Map(pairs) => {
            out.push_str("{\n");
            for (i, (k, x)) in pairs.iter().enumerate() {
                out.push_str(&pad);
                out.push_str(&flat_of(k));
                out.push_str(": ");
                write(x, depth + 1, out);
                out.push_str(if i + 1 < pairs.len() { ",\n" } else { "\n" });
            }
            out.push_str(&"  ".repeat(depth));
            out.push('}');
        }
        _ => out.push_str(&flat),
    }
}

fn flat_of(v: &Value) -> String {
    match v {
        Value::Integer(i) => i128::from(*i).to_string(),
        Value::Float(f) => float(*f),
        Value::Text(s) => text(s),
        Value::Bytes(b) => {
            let mut s = String::from("h'");
            for byte in b {
                s.push_str(&format!("{byte:02x}"));
            }
            s.push('\'');
            s
        }
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
        Value::Array(a) => format!("[{}]", a.iter().map(flat_of).collect::<Vec<_>>().join(", ")),
        Value::Map(m) => {
            format!("{{{}}}", m.iter().map(|(k, x)| format!("{}: {}", flat_of(k), flat_of(x))).collect::<Vec<_>>().join(", "))
        }
        Value::Tag(t, inner) => format!("{t}({})", flat_of(inner)),
        _ => "undefined".into(),
    }
}

/// A float as diagnostic notation always reads as one: `1.0`, never `1` (which is an integer).
fn float(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else {
        let s = format!("{f:?}");
        if s.contains(['.', 'e', 'E']) { s } else { format!("{s}.0") }
    }
}

fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Read diagnostic notation. The error names the line and column and what was expected there.
pub fn parse(src: &str) -> Result<Value, String> {
    let mut p = Parser { s: src.as_bytes(), i: 0, src };
    let v = p.value()?;
    p.skip()?;
    if p.i < p.s.len() {
        return Err(p.err("end of text"));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    src: &'a str,
}

impl Parser<'_> {
    fn err(&self, expected: &str) -> String {
        let before = &self.src[..self.i.min(self.src.len())];
        let line = before.matches('\n').count() + 1;
        let col = before.rsplit('\n').next().map(|l| l.chars().count()).unwrap_or(0) + 1;
        let found = self.src[self.i.min(self.src.len())..].chars().next().map(|c| format!("{c:?}")).unwrap_or_else(|| "the end".into());
        crate::i18n::t("diag.parse_error", &[("line", &line.to_string()), ("col", &col.to_string()), ("expected", expected), ("found", &found)])
    }

    /// Whitespace and `/ comments /`.
    fn skip(&mut self) -> Result<(), String> {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.peek() == Some(b'/') {
                let start = self.i;
                self.i += 1;
                while self.i < self.s.len() && self.s[self.i] != b'/' {
                    self.i += 1;
                }
                if self.i >= self.s.len() {
                    self.i = start;
                    return Err(self.err("a comment closed by '/'"));
                }
                self.i += 1;
                continue;
            }
            return Ok(());
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn word(&mut self, w: &str) -> bool {
        if self.s[self.i..].starts_with(w.as_bytes()) {
            let after = self.s.get(self.i + w.len()).copied();
            if !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_') {
                self.i += w.len();
                return true;
            }
        }
        false
    }

    fn value(&mut self) -> Result<Value, String> {
        self.skip()?;
        match self.peek() {
            Some(b'{') => self.map(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Value::Text(self.string()?)),
            Some(b'h') if self.s.get(self.i + 1) == Some(&b'\'') => self.bytes(),
            Some(b'-' | b'+' | b'0'..=b'9') => self.number(),
            _ if self.word("true") => Ok(Value::Bool(true)),
            _ if self.word("false") => Ok(Value::Bool(false)),
            _ if self.word("null") => Ok(Value::Null),
            _ if self.word("NaN") => Ok(Value::Float(f64::NAN)),
            _ if self.word("Infinity") => Ok(Value::Float(f64::INFINITY)),
            _ => Err(self.err(&crate::i18n::t("diag.expected_value", &[]))),
        }
    }

    fn map(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut pairs = Vec::new();
        self.skip()?;
        if self.eat(b'}') {
            return Ok(Value::Map(pairs));
        }
        loop {
            let k = self.value()?;
            self.skip()?;
            if !self.eat(b':') {
                return Err(self.err("':'"));
            }
            let v = self.value()?;
            pairs.push((k, v));
            self.skip()?;
            if self.eat(b',') {
                self.skip()?;
                if self.eat(b'}') {
                    return Ok(Value::Map(pairs));
                }
                continue;
            }
            if self.eat(b'}') {
                return Ok(Value::Map(pairs));
            }
            return Err(self.err("',' or '}'"));
        }
    }

    fn array(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut items = Vec::new();
        self.skip()?;
        if self.eat(b']') {
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip()?;
            if self.eat(b',') {
                self.skip()?;
                if self.eat(b']') {
                    return Ok(Value::Array(items));
                }
                continue;
            }
            if self.eat(b']') {
                return Ok(Value::Array(items));
            }
            return Err(self.err("',' or ']'"));
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out = String::new();
        loop {
            let rest = &self.src[self.i..];
            let Some(c) = rest.chars().next() else { return Err(self.err("'\"'")) };
            self.i += c.len_utf8();
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let Some(e) = self.src[self.i..].chars().next() else { return Err(self.err("an escape")) };
                    self.i += e.len_utf8();
                    match e {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'u' => {
                            let hex = self.src.get(self.i..self.i + 4).ok_or_else(|| self.err("four hex digits"))?;
                            let n = u32::from_str_radix(hex, 16).map_err(|_| self.err("four hex digits"))?;
                            self.i += 4;
                            out.push(char::from_u32(n).ok_or_else(|| self.err("a character"))?);
                        }
                        _ => {
                            self.i -= e.len_utf8();
                            return Err(self.err("an escape: \\\" \\\\ \\n \\t \\uXXXX"));
                        }
                    }
                }
                c => out.push(c),
            }
        }
    }

    fn bytes(&mut self) -> Result<Value, String> {
        self.i += 2;
        let mut digits = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                b'\'' => {
                    if !digits.len().is_multiple_of(2) {
                        return Err(self.err("an even number of hex digits"));
                    }
                    let b = (0..digits.len()).step_by(2).map(|j| u8::from_str_radix(&digits[j..j + 2], 16)).collect::<Result<Vec<_>, _>>();
                    return b.map(Value::Bytes).map_err(|_| self.err("hex digits"));
                }
                c if c.is_ascii_hexdigit() => digits.push(c as char),
                c if c.is_ascii_whitespace() => {}
                _ => {
                    self.i -= 1;
                    return Err(self.err("hex digits"));
                }
            }
        }
        Err(self.err("'\\''"))
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.i;
        if matches!(self.peek(), Some(b'-' | b'+')) {
            self.i += 1;
            if self.word("Infinity") {
                return Ok(Value::Float(if self.s[start] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY }));
            }
        }
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-' | b'_')) {
            // `+`/`-` only straight after an exponent.
            if matches!(self.peek(), Some(b'+' | b'-')) && !matches!(self.s[self.i - 1], b'e' | b'E') {
                break;
            }
            self.i += 1;
        }
        let tok = &self.src[start..self.i];
        if tok.contains(['.', 'e', 'E']) && !tok.contains("0x") {
            return tok.parse::<f64>().map(Value::Float).map_err(|_| {
                self.i = start;
                self.err(&crate::i18n::t("diag.expected_number", &[]))
            });
        }
        let n: i128 = tok.trim_start_matches('+').parse().map_err(|_| {
            self.i = start;
            self.err(&crate::i18n::t("diag.expected_number", &[]))
        })?;
        let i = ciborium::value::Integer::try_from(n).map_err(|_| {
            self.i = start;
            self.err(&crate::i18n::t("diag.expected_number", &[]))
        })?;
        Ok(Value::Integer(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_prints_and_reads_back_the_same() {
        let src = r##"{"title": "My \"theme\"", "values": {"accent": "#c8251b", "type_scale": 1.5, "n": -3,
            "font_body": ["Futura", "sans-serif"]}, "on": true, "none": null, "raw": h'00ff'}"##;
        let v = parse(src).unwrap();
        let printed = to_diag(&v);
        assert_eq!(parse(&printed).unwrap(), v, "{printed}");
        assert!(printed.contains("1.5") && printed.contains("-3") && printed.contains("h'00ff'"), "{printed}");
    }

    #[test]
    fn a_whole_float_stays_a_float_and_comments_are_skipped() {
        assert_eq!(to_diag(&Value::Float(1.0)), "1.0");
        assert_eq!(parse("/ the scale / 2.0").unwrap(), Value::Float(2.0));
        assert_eq!(parse("[1, 2,]").unwrap(), Value::Array(vec![Value::Integer(1.into()), Value::Integer(2.into())]));
    }

    #[test]
    fn a_mistake_names_where_it_is() {
        let e = parse("{\n  \"a\": 1\n  \"b\": 2\n}").unwrap_err();
        assert!(e.contains("3") && e.contains("','"), "{e}");
        assert!(parse("{\"a\": }").is_err());
        assert!(parse("1 2").is_err(), "trailing items are refused");
    }

    /// Encoded, the text is deterministic CBOR: key order as written does not change the bytes.
    #[test]
    fn the_ecf_bytes_do_not_depend_on_the_order_written() {
        let a = entity_ecf::to_ecf(&parse(r#"{"b": 1, "a": "x"}"#).unwrap());
        let b = entity_ecf::to_ecf(&parse(r#"{"a": "x", "b": 1}"#).unwrap());
        assert_eq!(a, b);
    }
}
