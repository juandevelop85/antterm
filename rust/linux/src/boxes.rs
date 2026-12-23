//! Dibuja a medida los caracteres que deben encajar entre celdas: marcos, bloques, braille y Powerline.
use crate::draw::rect;
use gtk::{gdk, prelude::*};

pub fn handles(cp: u32) -> bool {
    matches!(cp, 0x2500..=0x259F | 0x2800..=0x28FF | 0xE0B0..=0xE0B3)
}

/// Medidas en píxeles físicos; `y` crece hacia arriba dentro de la celda, como en la versión de macOS.
pub struct Pen<'a> {
    pub snap: &'a gtk::Snapshot,
    /// Esquina superior izquierda de la celda, en unidades lógicas.
    pub at: (f64, f64),
    pub w: i32,
    pub h: i32,
    pub t: i32,
    pub scale: f64,
    pub color: gdk::RGBA,
}
impl Pen<'_> {
    fn fill(&self, x: i32, y: i32, w: i32, h: i32) {
        if w > 0 && h > 0 {
            let s = self.scale;
            let top = self.h - y - h;
            self.snap.append_color(&self.color, &rect(self.at.0 + x as f64 / s, self.at.1 + top as f64 / s, w as f64 / s, h as f64 / s))
        }
    }
    fn cairo(&self) -> gtk::cairo::Context {
        let (w, h, s) = (self.w as f64, self.h as f64, self.scale);
        let c = self.snap.append_cairo(&rect(self.at.0, self.at.1, w / s, h / s));
        c.translate(self.at.0, self.at.1 + h / s);
        c.scale(1.0 / s, -1.0 / s);
        c.set_source_rgba(self.color.red() as f64, self.color.green() as f64, self.color.blue() as f64, self.color.alpha() as f64);
        c.set_line_width(self.t as f64);
        c
    }

    pub fn draw(&self, cp: u32) {
        let (w, h, t) = (self.w, self.h, self.t);
        let (fw, fh) = (w as f64, h as f64);
        let part = |total: i32, n: u32, of: i32| (total as f64 * n as f64 / of as f64).round() as i32;
        let (mx, my) = (part(w, 1, 2), part(h, 1, 2));
        // Centro alineado a píxeles para que rectas, arcos y celdas vecinas coincidan.
        let (cx, cy) = (((w - t) / 2) as f64 + t as f64 / 2.0, ((h - t) / 2) as f64 + t as f64 / 2.0);
        match cp {
            0x256D..=0x2570 => {
                let c = self.cairo();
                let r = fw.min(fh) / 2.0;
                let (sx, down) = (if cp == 0x256D || cp == 0x2570 { 1.0 } else { -1.0 }, cp <= 0x256E);
                let (ex, ey, sy) = (if sx > 0.0 { fw } else { 0.0 }, if down { 0.0 } else { fh }, if down { -1.0 } else { 1.0 });
                c.move_to(cx, ey);
                c.line_to(cx, cy + sy * r);
                c.curve_to(cx, cy + sy * r / 3.0, cx + sx * r / 3.0, cy, cx + sx * r, cy);
                c.line_to(ex, cy);
                let _ = c.stroke();
            }
            0x2571..=0x2573 => {
                let c = self.cairo();
                if cp != 0x2572 {
                    c.move_to(0.0, 0.0);
                    c.line_to(fw, fh)
                }
                if cp != 0x2571 {
                    c.move_to(0.0, fh);
                    c.line_to(fw, 0.0)
                }
                let _ = c.stroke();
            }
            0x2504..=0x250B | 0x254C..=0x254F => {
                let n = if cp >= 0x254C { 2 } else if cp >= 0x2508 { 4 } else { 3 };
                let thick = if cp & 1 == 1 { 2 * t } else { t };
                let horizontal = cp & 2 == 0;
                let (len, across) = if horizontal { (w, h) } else { (h, w) };
                let (gap, a) = ((len / (n * 3)).max(1), (across - t) / 2 - (thick - t) / 2);
                for i in 0..n {
                    let (from, to) = (len * i / n, len * (i + 1) / n - gap);
                    if horizontal { self.fill(from, a, to - from, thick) } else { self.fill(a, from, thick, to - from) }
                }
            }
            0x2500..=0x257F => self.lines(ARMS[(cp - 0x2500) as usize]),
            0x2580 => self.fill(0, my, w, h - my),
            0x2581..=0x2588 => self.fill(0, 0, w, part(h, cp - 0x2580, 8)),
            0x2589..=0x258F => self.fill(0, 0, part(w, 0x2590 - cp, 8), h),
            0x2590 => self.fill(mx, 0, w - mx, h),
            0x2591..=0x2593 => {
                let mut color = self.color;
                color.set_alpha(color.alpha() * (cp - 0x2590) as f32 * 0.25);
                Pen { color, ..*self }.fill(0, 0, w, h)
            }
            0x2594 => self.fill(0, h - part(h, 1, 8), w, part(h, 1, 8)),
            0x2595 => self.fill(w - part(w, 1, 8), 0, part(w, 1, 8), h),
            0x2596..=0x259F => {
                // Bits: 1 sup. izq., 2 sup. der., 4 inf. izq., 8 inf. der.
                let q = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][(cp - 0x2596) as usize];
                for (bit, x, y, qw, qh) in [(1, 0, my, mx, h - my), (2, mx, my, w - mx, h - my), (4, 0, 0, mx, my), (8, mx, 0, w - mx, my)] {
                    if q & bit != 0 {
                        self.fill(x, y, qw, qh)
                    }
                }
            }
            0x2800..=0x28FF => {
                let d = ((fw / 4.0).min(fh / 8.0) * 1.2).round().max(1.0) as i32;
                for (bit, (x, y)) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)].into_iter().enumerate() {
                    if cp & 1 << bit != 0 {
                        let (px, py) = (fw * if x == 0 { 0.27 } else { 0.73 }, fh * (1.0 - (y as f64 + 0.5) / 4.0));
                        self.fill((px - d as f64 / 2.0).round() as i32, (py - d as f64 / 2.0).round() as i32, d, d)
                    }
                }
            }
            0xE0B0..=0xE0B3 => {
                let c = self.cairo();
                let (a, b) = if cp >= 0xE0B2 { (fw, 0.0) } else { (0.0, fw) };
                c.move_to(a, fh);
                c.line_to(b, fh / 2.0);
                c.line_to(a, 0.0);
                let _ = if cp % 2 == 0 { c.fill() } else { c.stroke() };
            }
            _ => {}
        }
    }

    /// Brazos hacia arriba, derecha, abajo e izquierda; 1 fino, 2 grueso, 3 doble.
    fn lines(&self, bits: u8) {
        let t = self.t;
        let arm = [bits & 3, bits >> 2 & 3, bits >> 4 & 3, bits >> 6 & 3];
        for d in (0..4).filter(|d| arm[*d] != 0) {
            let (vertical, positive) = (d % 2 == 0, d < 2);
            let (len, across) = if vertical { (self.h, self.w) } else { (self.w, self.h) };
            let (mid, amid) = ((len - t) / 2, (across - t) / 2);
            // Rellena desde `from` (relativo al centro, en el sentido del brazo) hasta el borde.
            let bar = |from: i32, offset: i32, thick: i32| {
                let (lo, hi) = (if positive { mid + from } else { 0 }, if positive { len } else { mid + t - from });
                let a = amid + offset - (thick - t) / 2;
                if vertical { self.fill(a, lo, thick, hi - lo) } else { self.fill(lo, a, hi - lo, thick) }
            };
            let (a, b) = (arm[if vertical { 1 } else { 0 }], arm[if vertical { 3 } else { 2 }]);
            if arm[d] == 3 {
                for (side, other, off) in [(a, b, t), (b, a, -t)] {
                    bar(if side == 3 { t } else if side != 0 { 0 } else if other == 3 { -t } else { 0 }, off, t)
                }
            } else {
                let from = if a == 3 && b == 3 {
                    if arm[(d + 2) % 4] != 0 { 0 } else { t }
                } else if a == 3 || b == 3 {
                    -t
                } else if a.max(b) == 2 {
                    -(t / 2)
                } else {
                    0
                };
                bar(from, 0, if arm[d] == 2 { 2 * t } else { t })
            }
        }
    }
}

/// Generado por Tools/gen_unicode.py. Brazos de U+2500…U+257F, 2 bits cada uno.
#[rustfmt::skip]
const ARMS: [u8; 128] = [
    0x44, 0x88, 0x11, 0x22, 0x44, 0x88, 0x11, 0x22, 0x44, 0x88, 0x11, 0x22,
    0x14, 0x18, 0x24, 0x28, 0x50, 0x90, 0x60, 0xA0, 0x5, 0x9, 0x6, 0xA,
    0x41, 0x81, 0x42, 0x82, 0x15, 0x19, 0x16, 0x25, 0x26, 0x1A, 0x29, 0x2A,
    0x51, 0x91, 0x52, 0x61, 0x62, 0x92, 0xA1, 0xA2, 0x54, 0x94, 0x58, 0x98,
    0x64, 0xA4, 0x68, 0xA8, 0x45, 0x85, 0x49, 0x89, 0x46, 0x86, 0x4A, 0x8A,
    0x55, 0x95, 0x59, 0x99, 0x56, 0x65, 0x66, 0x96, 0x5A, 0xA5, 0x69, 0x9A,
    0xA9, 0xA6, 0x6A, 0xAA, 0x44, 0x88, 0x11, 0x22, 0xCC, 0x33, 0x1C, 0x34,
    0x3C, 0xD0, 0x70, 0xF0, 0xD, 0x7, 0xF, 0xC1, 0x43, 0xC3, 0x1D, 0x37,
    0x3F, 0xD1, 0x73, 0xF3, 0xDC, 0x74, 0xFC, 0xCD, 0x47, 0xCF, 0xDD, 0x77,
    0xFF, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x40, 0x1, 0x4, 0x10,
    0x80, 0x2, 0x8, 0x20, 0x48, 0x21, 0x84, 0x12
];
