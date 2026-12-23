//! Lector JSON mínimo para la salida de `gh`.
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}
impl Json {
    pub fn parse(s: &str) -> Option<Json> {
        let mut p = Parser { b: s.as_bytes(), i: 0 };
        let v = p.value(0)?;
        p.space();
        (p.i == p.b.len()).then_some(v)
    }
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(o) => o.iter().find(|e| e.0 == key).map(|e| &e.1),
            _ => None,
        }
    }
    pub fn text(&self, key: &str) -> &str {
        match self.get(key) {
            Some(Json::Text(s)) => s,
            _ => "",
        }
    }
}
struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}
impl Parser<'_> {
    fn space(&mut self) {
        while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1
        }
    }
    fn eat(&mut self, t: &str) -> bool {
        self.space();
        let hit = self.b[self.i..].starts_with(t.as_bytes());
        self.i += if hit { t.len() } else { 0 };
        hit
    }
    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > 64 {
            return None;
        }
        self.space();
        Some(match *self.b.get(self.i)? {
            b'"' => Json::Text(self.string()?),
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                while !self.eat("]") {
                    if !v.is_empty() && !self.eat(",") {
                        return None;
                    }
                    v.push(self.value(depth + 1)?)
                }
                Json::List(v)
            }
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                while !self.eat("}") {
                    if !v.is_empty() && !self.eat(",") {
                        return None;
                    }
                    self.space();
                    let k = self.string()?;
                    if !self.eat(":") {
                        return None;
                    }
                    v.push((k, self.value(depth + 1)?))
                }
                Json::Object(v)
            }
            b't' if self.eat("true") => Json::Bool(true),
            b'f' if self.eat("false") => Json::Bool(false),
            b'n' if self.eat("null") => Json::Null,
            _ => {
                let n = self.b[self.i..].iter().take_while(|c| b"+-.eE0123456789".contains(c)).count();
                let s = std::str::from_utf8(&self.b[self.i..self.i + n]).ok()?;
                self.i += n;
                Json::Number(s.parse().ok()?)
            }
        })
    }
    fn hex4(&mut self) -> Option<u32> {
        let s = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(s, 16).ok()
    }
    fn string(&mut self) -> Option<String> {
        if *self.b.get(self.i)? != b'"' {
            return None;
        }
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'u' => {
                            let mut v = self.hex4()?;
                            if (0xD800..0xDC00).contains(&v) && self.b[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                v = 0x10000 + ((v - 0xD800) << 10) + self.hex4()?.wrapping_sub(0xDC00) % 0x400
                            }
                            let ch = char::from_u32(v).unwrap_or('\u{FFFD}');
                            out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes())
                        }
                        _ => out.push(e),
                    }
                }
                _ => out.push(c),
            }
        }
    }
}
