//! A small, strict JSON value type with parser and writer.
//!
//! The engine speaks JSON at every boundary (commands in, digests out, save
//! headers, LLM payloads), so it carries its own implementation — no
//! third-party crate, exact control over number formatting and error
//! messages. Objects keep insertion order, which keeps digests byte-stable
//! for the same world state.

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JErr {
    pub at: usize,
    pub msg: &'static str,
}

impl JErr {
    fn new(at: usize, msg: &'static str) -> JErr {
        JErr { at, msg }
    }
}

const MAX_DEPTH: u32 = 64;

// ------------------------------------------------------------------ parse ---

pub fn parse(bytes: &[u8]) -> Result<J, JErr> {
    let mut p = Parser { b: bytes, i: 0 };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.b.len() {
        return Err(JErr::new(p.i, "trailing characters"));
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() {
            match self.b[self.i] {
                b' ' | b'\t' | b'\n' | b'\r' => self.i += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> Result<(), JErr> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(JErr::new(self.i, "unexpected character"))
        }
    }

    fn lit(&mut self, word: &str, val: J) -> Result<J, JErr> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(val)
        } else {
            Err(JErr::new(self.i, "bad literal"))
        }
    }

    fn value(&mut self, depth: u32) -> Result<J, JErr> {
        if depth > MAX_DEPTH {
            return Err(JErr::new(self.i, "nesting too deep"));
        }
        match self.peek() {
            None => Err(JErr::new(self.i, "unexpected end")),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(J::Str(self.string()?)),
            Some(b't') => self.lit("true", J::Bool(true)),
            Some(b'f') => self.lit("false", J::Bool(false)),
            Some(b'n') => self.lit("null", J::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            Some(_) => Err(JErr::new(self.i, "unexpected character")),
        }
    }

    fn object(&mut self, depth: u32) -> Result<J, JErr> {
        self.eat(b'{')?;
        let mut out = Vec::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(J::Obj(out));
        }
        loop {
            self.ws();
            let key = self.string()?;
            self.ws();
            self.eat(b':')?;
            self.ws();
            let val = self.value(depth + 1)?;
            out.push((key, val));
            self.ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                }
                Some(b'}') => {
                    self.i += 1;
                    return Ok(J::Obj(out));
                }
                _ => return Err(JErr::new(self.i, "expected , or }")),
            }
        }
    }

    fn array(&mut self, depth: u32) -> Result<J, JErr> {
        self.eat(b'[')?;
        let mut out = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(J::Arr(out));
        }
        loop {
            self.ws();
            let val = self.value(depth + 1)?;
            out.push(val);
            self.ws();
            match self.peek() {
                Some(b',') => {
                    self.i += 1;
                }
                Some(b']') => {
                    self.i += 1;
                    return Ok(J::Arr(out));
                }
                _ => return Err(JErr::new(self.i, "expected , or ]")),
            }
        }
    }

    fn string(&mut self) -> Result<String, JErr> {
        self.eat(b'"')?;
        let mut out = String::new();
        loop {
            let c = self
                .peek()
                .ok_or_else(|| JErr::new(self.i, "unterminated string"))?;
            self.i += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = self
                        .peek()
                        .ok_or_else(|| JErr::new(self.i, "unterminated escape"))?;
                    self.i += 1;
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
                            let hi = self.hex4()?;
                            let cp = if (0xD800..0xDC00).contains(&hi) {
                                // surrogate pair: expect a following \uXXXX
                                if self.peek() != Some(b'\\') {
                                    return Err(JErr::new(self.i, "lone surrogate"));
                                }
                                self.i += 1;
                                if self.peek() != Some(b'u') {
                                    return Err(JErr::new(self.i, "lone surrogate"));
                                }
                                self.i += 1;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err(JErr::new(self.i, "bad surrogate pair"));
                                }
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            } else if (0xDC00..0xE000).contains(&hi) {
                                return Err(JErr::new(self.i, "lone surrogate"));
                            } else {
                                hi
                            };
                            out.push(
                                char::from_u32(cp)
                                    .ok_or_else(|| JErr::new(self.i, "bad codepoint"))?,
                            );
                        }
                        _ => return Err(JErr::new(self.i, "bad escape")),
                    }
                }
                0x00..=0x1F => return Err(JErr::new(self.i, "control character in string")),
                _ => {
                    // Collect the raw UTF-8 sequence starting at c.
                    let start = self.i - 1;
                    let len = utf8_len(c);
                    if len == 0 || start + len > self.b.len() {
                        return Err(JErr::new(start, "invalid UTF-8"));
                    }
                    let s = std::str::from_utf8(&self.b[start..start + len])
                        .map_err(|_| JErr::new(start, "invalid UTF-8"))?;
                    out.push_str(s);
                    self.i = start + len;
                }
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, JErr> {
        if self.i + 4 > self.b.len() {
            return Err(JErr::new(self.i, "short \\u escape"));
        }
        let mut v = 0u32;
        for k in 0..4 {
            let c = self.b[self.i + k];
            let d = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => return Err(JErr::new(self.i + k, "bad hex digit")),
            };
            v = v * 16 + d as u32;
        }
        self.i += 4;
        Ok(v)
    }

    fn number(&mut self) -> Result<J, JErr> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        // integer part
        match self.peek() {
            Some(b'0') => self.i += 1,
            Some(c) if c.is_ascii_digit() => {
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    self.i += 1;
                }
            }
            _ => return Err(JErr::new(start, "bad number")),
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            if !matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                return Err(JErr::new(self.i, "bad fraction"));
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.i += 1;
            }
            if !matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                return Err(JErr::new(self.i, "bad exponent"));
            }
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i])
            .map_err(|_| JErr::new(start, "bad number"))?;
        text.parse::<f64>()
            .map(J::Num)
            .map_err(|_| JErr::new(start, "bad number"))
    }
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 0,
    }
}

// ------------------------------------------------------------------ write ---

pub fn write(v: &J) -> String {
    let mut s = String::new();
    v.write_into(&mut s);
    s
}

fn write_num(s: &mut String, n: f64) {
    if !n.is_finite() {
        // JSON has no NaN/Inf; emit null and let validators complain upstream.
        s.push_str("null");
        return;
    }
    if n.fract() == 0.0 && n.abs() <= 9.0e15 {
        let _ = write!(s, "{}", n as i64);
    } else {
        let _ = write!(s, "{}", n);
    }
}

fn escape_into(s: &mut String, text: &str) {
    s.push('"');
    for c in text.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(s, "\\u{:04x}", c as u32);
            }
            c => s.push(c),
        }
    }
    s.push('"');
}

impl J {
    pub fn write_into(&self, s: &mut String) {
        match self {
            J::Null => s.push_str("null"),
            J::Bool(b) => s.push_str(if *b { "true" } else { "false" }),
            J::Num(n) => write_num(s, *n),
            J::Str(t) => escape_into(s, t),
            J::Arr(items) => {
                s.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    item.write_into(s);
                }
                s.push(']');
            }
            J::Obj(pairs) => {
                s.push('{');
                for (i, (k, v)) in pairs.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    escape_into(s, k);
                    s.push(':');
                    v.write_into(s);
                }
                s.push('}');
            }
        }
    }

    // -------------------------------------------------------- accessors ---

    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            J::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            J::Num(n) if n.fract() == 0.0 && n.abs() <= 9.0e15 => Some(*n as i64),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            J::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[J]> {
        match self {
            J::Arr(items) => Some(items),
            _ => None,
        }
    }
    pub fn as_obj(&self) -> Option<&[(String, J)]> {
        match self {
            J::Obj(pairs) => Some(pairs),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, J::Null)
    }

    // --------------------------------------------------------- builders ---

    pub fn num(n: impl Into<f64>) -> J {
        J::Num(n.into())
    }
    pub fn int(n: impl Into<i64>) -> J {
        J::Num(n.into() as f64)
    }
    pub fn str(s: impl Into<String>) -> J {
        J::Str(s.into())
    }
    pub fn arr(items: Vec<J>) -> J {
        J::Arr(items)
    }
    pub fn obj(pairs: Vec<(&str, J)>) -> J {
        J::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    /// `obj` entry helper: a string array.
    pub fn strs(items: &[&str]) -> J {
        J::Arr(items.iter().map(|s| J::Str(s.to_string())).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(v: &J) -> J {
        parse(write(v).as_bytes()).unwrap()
    }

    #[test]
    fn scalars_roundtrip() {
        let v = J::obj(vec![
            ("i", J::int(3)),
            ("f", J::num(2.5)),
            ("s", J::str("a\"b\\c\n\t")),
            ("t", J::Bool(true)),
            ("n", J::Null),
        ]);
        assert_eq!(round(&v), v);
    }

    #[test]
    fn unicode_escapes() {
        let v = parse(b"\"\\u4e2d\\ud83d\\ude00\\u00e9\"").unwrap();
        assert_eq!(v.as_str().unwrap(), "中😀é");
    }

    #[test]
    fn object_order_preserved() {
        let v = J::obj(vec![("z", J::int(1)), ("a", J::int(2))]);
        assert_eq!(write(&v), r#"{"z":1,"a":2}"#);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse(b"{").is_err());
        assert!(parse(b"[1,]").is_err());
        assert!(parse(b"{'a':1}").is_err());
        assert!(parse(b"01").is_err());
        assert!(parse(b"1 2").is_err());
        assert!(parse(b"nul").is_err());
        assert!(parse(b"\"\\u12\"").is_err());
        assert!(parse(b"[1] trailing").is_err());
        assert!(parse(b"NaN").is_err());
    }

    #[test]
    fn numbers_keep_precision() {
        let v = J::obj(vec![("x", J::num(0.1 + 0.2))]);
        let r = round(&v);
        assert_eq!(r.get("x").unwrap().as_f64(), Some(0.1 + 0.2));
    }

    #[test]
    fn big_integers_survive() {
        let v = J::obj(vec![("x", J::int(9_007_199_254_740_993i64))]);
        assert_eq!(round(&v), v);
    }

    #[test]
    fn deep_nesting_bounded() {
        let mut s = String::new();
        for _ in 0..200 {
            s.push('[');
        }
        for _ in 0..200 {
            s.push(']');
        }
        assert!(parse(s.as_bytes()).is_err());
    }
}
