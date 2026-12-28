use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn null() -> Self {
        Self::Null
    }
    pub fn num(n: f64) -> Self {
        Self::Num(n)
    }
    pub fn str(s: impl Into<String>) -> Self {
        Self::Str(s.into())
    }
    pub fn arr(v: Vec<Value>) -> Self {
        Self::Arr(v)
    }
    pub fn obj(pairs: Vec<(String, Value)>) -> Self {
        Self::Obj(pairs)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Self::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn get_str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Self::Str(s)) => Some(s),
            _ => None,
        }
    }
    pub fn get_num(&self, key: &str) -> Option<f64> {
        match self.get(key) {
            Some(Self::Num(n)) => Some(*n),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Value]> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }

    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out
    }
    fn write_json(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Num(n) => {
                if !n.is_finite() {
                    out.push_str("null");
                    return;
                }
                if n.fract() == 0.0 && n.abs() < 9.0e15 {
                    let _ = write!(out, "{}", *n as i64);
                } else {
                    let _ = write!(out, "{}", n);
                }
            }
            Self::Str(s) => write_escaped(out, s),
            Self::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_json(out);
                }
                out.push(']');
            }
            Self::Obj(pairs) => {
                out.push('{');
                for (i, (k, v)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_escaped(out, k);
                    out.push(':');
                    v.write_json(out);
                }
                out.push('}');
            }
        }
    }
}

fn write_escaped(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn max_nesting(bytes: &[u8]) -> usize {
    let mut depth = 0usize;
    let mut max = 0usize;
    let mut in_str = false;
    let mut esc = false;
    for &b in bytes {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => {
                depth += 1;
                max = max.max(depth);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    max
}

pub fn parse(input: &str) -> Result<Value, String> {
    if max_nesting(input.as_bytes()) > 128 {
        return Err("json nesting too deep".to_string());
    }
    let mut p = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    let v = p.value()?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(format!("trailing data at byte {}", p.pos));
    }
    Ok(v)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\n' | b'\r' | b'\t')
        {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }
    fn eat(&mut self, b: u8) -> Result<(), String> {
        if self.peek() == Some(b) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at {}", b as char, self.pos))
        }
    }
    fn value(&mut self) -> Result<Value, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'-') | Some(b'0'..=b'9') => self.number(),
            Some(b) => Err(format!("unexpected char '{}' at {}", b as char, self.pos)),
            None => Err("unexpected EOF".into()),
        }
    }
    fn literal(&mut self, lit: &str, v: Value) -> Result<Value, String> {
        if self.bytes[self.pos..].starts_with(lit.as_bytes()) {
            self.pos += lit.len();
            Ok(v)
        } else {
            Err(format!("invalid literal at {}", self.pos))
        }
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = self.peek().ok_or("unterminated escape")?;
                    self.pos += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let cp = self.read_hex4()?;
                            if (0xD800..0xDC00).contains(&cp) {
                                // High surrogate: combine with a following \uDC00..\uDFFF.
                                if self.peek() == Some(b'\\')
                                    && self.bytes.get(self.pos + 1) == Some(&b'u')
                                {
                                    let save = self.pos;
                                    self.pos += 2;
                                    match self.read_hex4() {
                                        Ok(low) if (0xDC00..0xE000).contains(&low) => {
                                            let combined =
                                                0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                                            out.push(
                                                char::from_u32(combined).unwrap_or('\u{FFFD}'),
                                            );
                                        }
                                        _ => {
                                            self.pos = save;
                                            out.push('\u{FFFD}');
                                        }
                                    }
                                } else {
                                    out.push('\u{FFFD}');
                                }
                            } else {
                                out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                            }
                        }
                        _ => return Err("invalid escape".into()),
                    }
                }
                _ => {
                    // Rewind one byte and decode the UTF-8 sequence properly.
                    self.pos -= 1;
                    match std::str::from_utf8(&self.bytes[self.pos..]) {
                        Ok(rest) => {
                            let ch = rest.chars().next().unwrap_or('\u{FFFD}');
                            out.push(ch);
                            self.pos += ch.len_utf8();
                        }
                        Err(e) => {
                            let valid = e.valid_up_to();
                            if valid > 0 {
                                let rest = std::str::from_utf8(&self.bytes[self.pos..self.pos + valid]).unwrap();
                                let ch = rest.chars().next().unwrap();
                                out.push(ch);
                                self.pos += ch.len_utf8();
                            } else {
                                out.push('\u{FFFD}');
                                let skip = e.error_len().unwrap_or(1).max(1);
                                self.pos = (self.pos + skip).min(self.bytes.len());
                            }
                        }
                    }
                }
            }
        }
        Err("unterminated string".into())
    }
    fn read_hex4(&mut self) -> Result<u32, String> {
        let mut hex = String::new();
        for _ in 0..4 {
            let b = self.peek().ok_or("bad \\u")?;
            if !b.is_ascii_hexdigit() {
                return Err("bad \\u".to_string());
            }
            hex.push(b as char);
            self.pos += 1;
        }
        u32::from_str_radix(&hex, 16).map_err(|_| "bad \\u".to_string())
    }
    fn number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(format!("bad number at {}", start));
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("bad number at {}", start)),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("bad number at {}", start));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("bad number at {}", start));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("");
        let n = s.parse::<f64>().map_err(|_| format!("bad number '{}'", s))?;
        if !n.is_finite() {
            return Err(format!("number out of range '{}'", s));
        }
        Ok(Value::Num(n))
    }
    fn array(&mut self) -> Result<Value, String> {
        self.eat(b'[')?;
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b']') {
                self.pos += 1;
                break;
            }
            items.push(self.value()?);
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
                continue;
            }
            if self.peek() == Some(b']') {
                self.pos += 1;
                break;
            }
            return Err("expected ',' or ']' in array".into());
        }
        Ok(Value::Arr(items))
    }
    fn object(&mut self) -> Result<Value, String> {
        self.eat(b'{')?;
        let mut pairs = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                break;
            }
            let key = self.string()?;
            self.skip_ws();
            self.eat(b':')?;
            let val = self.value()?;
            pairs.push((key, val));
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
                continue;
            }
            if self.peek() == Some(b'}') {
                self.pos += 1;
                break;
            }
            return Err("expected ',' or '}' in object".into());
        }
        Ok(Value::Obj(pairs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_surrogate_pair() {
        let v = parse(r#"{"emoji":"\ud83d\ude00","n":42}"#).unwrap();
        assert_eq!(v.get_str("emoji"), Some("\u{1F600}"));
        assert_eq!(v.get_num("n"), Some(42.0));
        assert_eq!(parse(&v.to_json()).unwrap(), v);
    }

    #[test]
    fn lone_surrogate_becomes_replacement() {
        let v = parse(r#""\ud83d""#).unwrap();
        assert_eq!(v.as_str(), Some("\u{FFFD}"));
    }

    #[test]
    fn escapes_and_unicode_roundtrip() {
        let v = Value::str("a\"b\\c\n\u{1F600}");
        assert_eq!(parse(&v.to_json()).unwrap(), v);
    }

    #[test]
    fn rejects_trailing_and_deep_nesting() {
        assert!(parse("{} x").is_err());
        assert!(parse(&"[".repeat(200)).is_err());
    }

    #[test]
    fn rejects_bad_unicode_escape_digits() {
        assert!(parse(r#""\u+041""#).is_err());
        assert!(parse(r#""\u-041""#).is_err());
        assert!(parse(r#""\u00g0""#).is_err());
        assert!(parse(r#""\u0041""#).is_ok());
    }

    #[test]
    fn rejects_malformed_numbers() {
        for bad in ["01", "1.", "+1", "1e", "1e+", "-", ".5", "-.5", "00"] {
            assert!(parse(bad).is_err(), "expected error for {}", bad);
        }
    }

    #[test]
    fn rejects_non_finite_numbers() {
        assert!(parse("1e999").is_err());
        assert!(parse("-1e999").is_err());
        let v = parse("[0, -0.5, 1e3, -2.5E-2]").unwrap();
        assert_eq!(v, Value::Arr(vec![
            Value::Num(0.0),
            Value::Num(-0.5),
            Value::Num(1000.0),
            Value::Num(-0.025),
        ]));
    }

    #[test]
    fn invalid_utf8_in_string_advances_cleanly() {
        let mut p = Parser {
            bytes: b"\"a\xffb\"",
            pos: 0,
        };
        let v = p.string().unwrap();
        assert_eq!(v, "a\u{FFFD}b");
    }
}
