use crate::unicode_tables::{WIDE, ZERO_WIDTH};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub const BOLD: u16 = 1 << 0;
pub const FAINT: u16 = 1 << 1;
pub const ITALIC: u16 = 1 << 2;
pub const BLINK: u16 = 1 << 3;
pub const INVERSE: u16 = 1 << 4;
pub const INVISIBLE: u16 = 1 << 5;
pub const STRIKE: u16 = 1 << 6;
pub const OVERLINE: u16 = 1 << 7;
/// Primera mitad de un carácter ancho.
pub const WIDE_HEAD: u16 = 1 << 8;
/// Segunda mitad de un carácter ancho.
pub const SPACER: u16 = 1 << 9;
/// Hueco al final de línea porque el carácter ancho no cabía.
pub const SPACER_HEAD: u16 = 1 << 13;
/// Lo añadió zsh a una salida sin salto final: no se copia con ella.
pub(crate) const EOL_MARK: u16 = 1 << 14;
const UL_SHIFT: u16 = 10;
const UL_MASK: u16 = 7 << UL_SHIFT;

/// Color compacto: 0 = por defecto, 0x01_0000NN = paleta, 0x02_RRGGBB = directo.
pub const fn indexed(i: u32) -> u32 {
    0x0100_0000 | (i & 0xFF)
}
pub const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    0x0200_0000 | (r & 0xFF) << 16 | (g & 0xFF) << 8 | (b & 0xFF)
}

const CLUSTER: u32 = 0x8000_0000;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct Cell {
    /// Escalar Unicode, 0 si está vacía, o `CLUSTER | índice` en la tabla de grafemas.
    pub cp: u32,
    pub fg: u32,
    pub bg: u32,
    pub ul: u32,
    pub flags: u16,
    pub link: u16,
}

impl Cell {
    #[inline]
    pub fn has(&self, f: u16) -> bool {
        self.flags & f != 0
    }
    #[inline]
    pub fn is_cluster(&self) -> bool {
        self.cp & CLUSTER != 0
    }
    /// 0 nada, 1 simple, 2 doble, 3 ondulado, 4 punteado, 5 discontinuo.
    pub fn underline(&self) -> u16 {
        (self.flags & UL_MASK) >> UL_SHIFT
    }
    pub fn set_underline(&mut self, style: u16) {
        self.flags = self.flags & !UL_MASK | (style & 7) << UL_SHIFT;
    }
    pub fn push_text(&self, out: &mut String) {
        if self.cp == 0 {
            out.push(' ')
        } else if self.is_cluster() {
            let t = graphemes().lock().unwrap();
            out.push_str(t.strings.get((self.cp & !CLUSTER) as usize).map_or("\u{FFFD}", |s| s))
        } else {
            out.push(char::from_u32(self.cp).unwrap_or('\u{FFFD}'))
        }
    }
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.push_text(&mut s);
        s
    }
    pub fn first_char(&self) -> char {
        if self.is_cluster() {
            self.text().chars().next().unwrap_or(' ')
        } else if self.cp == 0 {
            ' '
        } else {
            char::from_u32(self.cp).unwrap_or('\u{FFFD}')
        }
    }
    /// Vacía y sin estilo visible: se puede recortar del final de línea.
    #[inline]
    pub(crate) fn is_blank(&self) -> bool {
        (self.cp == 0 || self.cp == 32) && self.bg == 0 && self.flags & !SPACER_HEAD == 0 && self.link == 0
    }
}

/// Grupos de varios escalares (acentos combinados, emoji ZWJ…) internados globalmente.
#[derive(Default)]
struct Graphemes {
    strings: Vec<Box<str>>,
    index: HashMap<Box<str>, u32>,
}
fn graphemes() -> &'static Mutex<Graphemes> {
    static T: OnceLock<Mutex<Graphemes>> = OnceLock::new();
    T.get_or_init(Default::default)
}
pub(crate) fn intern(s: &str) -> Option<u32> {
    let mut t = graphemes().lock().unwrap();
    if let Some(i) = t.index.get(s) {
        return Some(i | CLUSTER);
    }
    if t.strings.len() >= 1 << 20 {
        return None;
    }
    let i = t.strings.len() as u32;
    t.strings.push(s.into());
    t.index.insert(s.into(), i);
    Some(i | CLUSTER)
}

#[derive(Clone, Default, Debug)]
pub struct Line {
    pub cells: Vec<Cell>,
    /// La línea continúa en la siguiente (salto automático, no un LF).
    pub wrapped: bool,
}

impl Line {
    pub(crate) fn new(cols: usize) -> Line {
        Line { cells: vec![Cell::default(); cols], wrapped: false }
    }
    pub(crate) fn content_count(&self) -> usize {
        self.cells.iter().rposition(|c| !c.is_blank()).map_or(0, |i| i + 1)
    }
    pub(crate) fn pad(&mut self, cols: usize) {
        if self.cells.len() < cols {
            self.cells.resize(cols, Cell::default())
        }
    }
    pub fn text(&self) -> String {
        let mut s = String::new();
        for c in &self.cells[..self.content_count()] {
            if !c.has(SPACER | SPACER_HEAD) {
                c.push_text(&mut s)
            }
        }
        s.truncate(s.trim_end_matches(' ').len());
        s
    }
}

/// Historial con límite: búfer circular que reutiliza la memoria de las líneas descartadas.
pub(crate) struct Scrollback {
    storage: Vec<Line>,
    head: usize,
    pub limit: usize,
    /// Líneas descartadas desde el inicio; da números de línea absolutos estables.
    pub dropped: usize,
}

impl Scrollback {
    pub fn new(limit: usize, dropped: usize) -> Self {
        Scrollback { storage: Vec::new(), head: 0, limit, dropped }
    }
    pub fn len(&self) -> usize {
        self.storage.len()
    }
    /// Copia una línea; la reutilización evita una reserva por línea cuando está lleno.
    pub fn push(&mut self, cells: &[Cell], wrapped: bool) {
        if self.limit == 0 {
            self.dropped += 1;
            return;
        }
        if self.storage.len() < self.limit {
            self.storage.push(Line { cells: cells.to_vec(), wrapped });
            return;
        }
        let l = &mut self.storage[self.head];
        l.cells.clear();
        // Sin esto, una línea muy ancha retendría su memoria para siempre.
        if l.cells.capacity() > 4 * cells.len() + 64 {
            l.cells = Vec::with_capacity(cells.len());
        }
        l.cells.extend_from_slice(cells);
        l.wrapped = wrapped;
        self.head = if self.head + 1 == self.limit { 0 } else { self.head + 1 };
        self.dropped += 1;
    }
    pub fn get(&self, i: usize) -> &Line {
        let j = self.head + i;
        &self.storage[if j >= self.storage.len() { j - self.storage.len() } else { j }]
    }
    pub fn get_mut(&mut self, i: usize) -> &mut Line {
        let (j, n) = (self.head + i, self.storage.len());
        &mut self.storage[if j >= n { j - n } else { j }]
    }
    pub fn clear(&mut self) {
        self.dropped += self.storage.len();
        self.storage = Vec::new();
        self.head = 0;
    }
}

/// Anchura de todos los escalares (0, 1, 2), expandida una vez.
pub fn widths() -> &'static [u8] {
    static T: OnceLock<Vec<u8>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = vec![1u8; 0x110000];
        for (ranges, w) in [(WIDE, 2), (ZERO_WIDTH, 0)] {
            for r in ranges {
                t[r.0 as usize..=r.1 as usize].fill(w)
            }
        }
        t
    })
}
pub(crate) fn in_ranges(table: &[(u32, u32)], cp: u32) -> bool {
    let i = table.partition_point(|r| r.1 < cp);
    i < table.len() && table[i].0 <= cp
}
