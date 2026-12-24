//! Formato con el que viajan los datos estructurados: campos seguidos, sin etiquetas, en el orden
//! que ambos lados conocen. Su pareja en Swift es Sources/AntBridge/Bridge.swift.

#[derive(Default)]
pub struct Writer(pub Vec<u8>);
impl Writer {
    pub fn int(&mut self, v: impl TryInto<i64>) {
        self.0.extend(v.try_into().unwrap_or(i64::MAX).to_le_bytes())
    }
    pub fn real(&mut self, v: f64) {
        self.0.extend(v.to_le_bytes())
    }
    pub fn bool(&mut self, v: bool) {
        self.0.push(v as u8)
    }
    pub fn bytes(&mut self, v: &[u8]) {
        self.int(v.len());
        self.0.extend(v)
    }
    pub fn str(&mut self, v: &str) {
        self.bytes(v.as_bytes())
    }
    pub fn opt<T>(&mut self, v: Option<T>, f: impl FnOnce(&mut Self, T)) {
        self.bool(v.is_some());
        if let Some(v) = v {
            f(self, v)
        }
    }
    pub fn list<T>(&mut self, v: impl ExactSizeIterator<Item = T>, mut f: impl FnMut(&mut Self, T)) {
        self.int(v.len());
        v.for_each(|x| f(self, x))
    }
}

pub struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    pub fn int(&mut self) -> i64 {
        i64::from_le_bytes(self.take(8).try_into().unwrap())
    }
    pub fn size(&mut self) -> usize {
        self.int().max(0) as usize
    }
    pub fn real(&mut self) -> f64 {
        f64::from_le_bytes(self.take(8).try_into().unwrap())
    }
    pub fn bool(&mut self) -> bool {
        self.take(1)[0] != 0
    }
    pub fn str(&mut self) -> String {
        let n = self.size();
        String::from_utf8_lossy(self.take(n)).into_owned()
    }
    pub fn opt<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.bool() { Some(f(self)) } else { None }
    }
    pub fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.size()).map(|_| f(self)).collect()
    }
}
