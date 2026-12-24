//! Tipografía y dibujo de filas. Cada fila es un nodo de GSK que se reutiliza mientras no cambie.
use crate::boxes;
use antterm_core::cell::*;
use antterm_core::{ColorScheme, CursorShape};
use gtk::{gdk, graphene, gsk, pango, prelude::*};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub fn rgba(c: u32, a: f32) -> gdk::RGBA {
    gdk::RGBA::new((c >> 16 & 0xFF) as f32 / 255.0, (c >> 8 & 0xFF) as f32 / 255.0, (c & 0xFF) as f32 / 255.0, a)
}
pub fn rect(x: f64, y: f64, w: f64, h: f64) -> graphene::Rect {
    graphene::Rect::new(x as f32, y as f32, w as f32, h as f32)
}

struct Shaped {
    font: pango::Font,
    /// Glifo, con sus atributos, y su x en unidades Pango desde el borde izquierdo de la celda.
    glyphs: Vec<(pango::GlyphInfo, i32)>,
}

pub struct FontSet {
    ctx: pango::Context,
    styles: [pango::FontDescription; 4],
    pub scale: f64,
    /// Celda en píxeles físicos.
    pub cw: i32,
    pub ch: i32,
    ascent: f64,
    line: i32,
    underline_y: i32,
    strike_y: i32,
    cache: RefCell<HashMap<(u32, u8, bool), Option<Rc<Shaped>>>>,
}
/// Si todas las letras miden lo mismo con esa descripción.
fn is_fixed(ctx: &pango::Context, d: &pango::FontDescription) -> bool {
    let width = |s: &str| {
        let l = pango::Layout::new(ctx);
        l.set_font_description(Some(d));
        l.set_text(s);
        l.size().0
    };
    (width("iiiiiiiiii") - width("MMMMMMMMMM")).abs() <= pango::SCALE
}
/// Una fuente monoespaciada instalada, para sistemas donde «Monospace» no lleva a ninguna.
fn installed_fixed(ctx: &pango::Context) -> Option<String> {
    const KNOWN: [&str; 6] = ["JetBrains Mono", "DejaVu Sans Mono", "Noto Sans Mono", "Liberation Mono", "Adwaita Mono", "Cascadia Mono"];
    let mut names: Vec<String> = ctx.list_families().iter().filter(|f| f.is_monospace()).map(|f| f.name().to_string()).collect();
    names.sort_by_key(|n| (KNOWN.iter().position(|k| k == n).unwrap_or(KNOWN.len()), n.clone()));
    names.into_iter().next()
}
impl FontSet {
    pub fn new(ctx: pango::Context, family: &str, points: f64, scale: f64, adjust: f64) -> Self {
        ctx.set_round_glyph_positions(false);
        let mut d = pango::FontDescription::new();
        d.set_family(&if family.eq_ignore_ascii_case("monospace") { family.to_string() } else { format!("{family},Monospace") });
        d.set_size((points * pango::SCALE as f64).round() as i32);
        if !is_fixed(&ctx, &d) {
            if let Some(f) = installed_fixed(&ctx) {
                d.set_family(&f)
            }
        }
        let style = |bold, italic| {
            let mut d = d.clone();
            d.set_weight(if bold { pango::Weight::Bold } else { pango::Weight::Normal });
            d.set_style(if italic { pango::Style::Italic } else { pango::Style::Normal });
            d
        };
        let l = pango::Layout::new(&ctx);
        l.set_font_description(Some(&d));
        l.set_text("MMMMMMMMMM");
        let k = pango::SCALE as f64;
        let advance = l.size().0 as f64 / 10.0 / k;
        let m = ctx.metrics(Some(&d), None);
        let (asc, desc) = (m.ascent() as f64 / k * scale, m.descent() as f64 / k * scale);
        let ch = ((asc + desc + adjust * scale).round() as i32).max(2);
        let base = (asc + adjust * scale / 2.0).round();
        let line = ((m.underline_thickness() as f64 / k * scale).round() as i32).max(1);
        let under = (base - m.underline_position() as f64 / k * scale).round() as i32;
        let strike = (base - m.strikethrough_position() as f64 / k * scale).round() as i32;
        FontSet {
            styles: [style(false, false), style(true, false), style(false, true), style(true, true)],
            ctx, scale, cw: ((advance * scale).round() as i32).max(1), ch, ascent: base / scale, line,
            underline_y: under.max(base as i32 + 1).min(ch - line), strike_y: strike, cache: RefCell::default(),
        }
    }
    pub fn is_fixed(&self) -> bool {
        is_fixed(&self.ctx, &self.styles[0])
    }
    pub fn cell(&self) -> (f64, f64) {
        (self.cw as f64 / self.scale, self.ch as f64 / self.scale)
    }

    fn glyph(&self, c: &Cell) -> Option<Rc<Shaped>> {
        let style = (c.flags & BOLD != 0) as u8 | ((c.flags & ITALIC != 0) as u8) << 1;
        let key = (c.cp, style, c.has(WIDE_HEAD));
        if let Some(g) = self.cache.borrow().get(&key) {
            return g.clone();
        }
        let g = self.shape(&c.text(), style as usize, if key.2 { 2 } else { 1 }).map(Rc::new);
        let mut cache = self.cache.borrow_mut();
        if cache.len() > 20_000 {
            cache.clear()
        }
        cache.insert(key, g.clone());
        g
    }
    fn shape(&self, text: &str, style: usize, span: i32) -> Option<Shaped> {
        let room = (self.cw * span) as f64 / self.scale * pango::SCALE as f64;
        let mut desc = self.styles[style].clone();
        for attempt in 0..2 {
            let l = pango::Layout::new(&self.ctx);
            l.set_font_description(Some(&desc));
            l.set_text(text);
            let run = l.iter().run_readonly()?;
            let (font, glyphs) = (run.item().analysis().font(), run.glyph_string());
            let width = glyphs.width() as f64;
            // Un glifo de otra fuente puede no caber: se reduce hasta que quepa.
            if attempt == 0 && width > room * 1.15 {
                desc.set_size((desc.size() as f64 * room / width) as i32);
                continue;
            }
            let slack = room - width;
            let mut x = if slack.abs() < pango::SCALE as f64 { 0 } else { (slack / 2.0) as i32 };
            let mut out = Vec::new();
            for g in glyphs.glyph_info() {
                let geo = g.geometry();
                out.push((*g, x + geo.x_offset()));
                x += geo.width()
            }
            return Some(Shaped { font, glyphs: out });
        }
        None
    }
}

#[derive(Clone, PartialEq)]
pub struct Style {
    pub colors: ColorScheme,
    pub fg: u32,
    pub bg: u32,
    pub selection: (u32, Option<u32>),
    pub bold_is_bright: bool,
    pub hover: u16,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CursorKind {
    Shape(CursorShape),
    Hollow,
}
/// Todo lo que determina el aspecto de una fila. Las columnas se cuentan desde la primera que se ve.
#[derive(Clone, Default, PartialEq)]
pub struct RowKey {
    pub cells: Vec<Cell>,
    pub cols: usize,
    pub selection: Option<(usize, usize)>,
    pub hit: Option<(usize, usize)>,
    pub cursor: Option<(usize, CursorKind)>,
}

/// Acumula glifos contiguos con la misma fuente y color en un solo nodo de texto.
struct Run {
    font: pango::Font,
    color: gdk::RGBA,
    start: f64,
    /// Glifo y x en unidades Pango respecto a `start`.
    glyphs: Vec<(pango::GlyphInfo, i32)>,
}
impl Run {
    fn flush(self, snap: &gtk::Snapshot, baseline: f64) {
        let mut s = pango::GlyphString::new();
        s.set_size(self.glyphs.len() as i32);
        let mut pen = 0;
        for (i, info) in s.glyph_info_mut().iter_mut().enumerate() {
            let (glyph, x) = self.glyphs[i];
            let next = self.glyphs.get(i + 1).map_or(x, |g| g.1);
            // Se copia entero: `set_size` no inicializa los atributos (p. ej. si el glifo es de color).
            *info = glyph;
            let geo = info.geometry_mut();
            geo.set_x_offset(x - pen);
            geo.set_width(next - pen);
            pen = next
        }
        if let Some(n) = gsk::TextNode::new(&self.font, &s, &self.color, &graphene::Point::new(self.start as f32, baseline as f32)) {
            snap.append_node(n)
        }
    }
}

pub fn row(f: &FontSet, k: &RowKey, st: &Style) -> Option<gsk::RenderNode> {
    let (snap, cols) = (gtk::Snapshot::new(), k.cols);
    let (s, (cw, ch)) = (f.scale, f.cell());
    let resolve = |c: u32, d: u32| match c >> 24 {
        0 => d,
        1 => st.colors.palette[(c & 0xFF) as usize],
        _ => c & 0xFF_FFFF,
    };
    let within = |r: Option<(usize, usize)>, x: usize| r.is_some_and(|(a, b)| x >= a && x <= b);
    let cursor_color = st.colors.cursor.unwrap_or(st.fg);
    let block = k.cursor.filter(|c| c.1 == CursorKind::Shape(CursorShape::Block)).map(|c| c.0);

    // Colores finales por celda.
    let paint = |x: usize, c: &Cell| -> (u32, Option<u32>) {
        let mut fg = c.fg;
        if st.bold_is_bright && c.has(BOLD) && fg >> 24 == 1 && fg & 0xFF < 8 {
            fg += 8
        }
        let (mut fg, mut bg) = (resolve(fg, st.fg), (c.bg != 0).then(|| resolve(c.bg, st.bg)));
        if c.has(INVERSE) {
            (fg, bg) = (bg.unwrap_or(st.bg), Some(fg))
        }
        if within(k.selection, x) {
            bg = Some(st.selection.0);
            fg = st.selection.1.unwrap_or(fg)
        }
        if within(k.hit, x) {
            (fg, bg) = (0x1A1A1A, Some(0xF2C14E))
        }
        (fg, bg)
    };
    let empty = Cell::default();
    let cell = |x: usize| k.cells.get(x).unwrap_or(&empty);
    let mut run: Option<(usize, u32)> = None;
    for x in 0..=cols {
        let bg = if x < cols { paint(x, cell(x)).1 } else { None };
        if run.map(|r| r.1) != bg {
            if let Some((from, c)) = run {
                snap.append_color(&rgba(c, 1.0), &rect(from as f64 * cw, 0.0, (x - from) as f64 * cw, ch))
            }
            run = bg.map(|b| (x, b))
        }
    }

    let fill = |x: f64, y: i32, w: f64, h: i32, c: &gdk::RGBA| snap.append_color(c, &rect(x, y as f64 / s, w, h as f64 / s));
    let (cur_x, cur_w) = match k.cursor {
        Some((x, _)) if cell(x).has(SPACER) && x > 0 => (x - 1, 2.0 * cw),
        Some((x, _)) => (x, if cell(x).has(WIDE_HEAD) { 2.0 * cw } else { cw }),
        None => (usize::MAX, 0.0),
    };
    if block.is_some() {
        fill(cur_x as f64 * cw, 0, cur_w, f.ch, &rgba(cursor_color, 1.0))
    }

    let mut text: Option<Run> = None;
    for x in 0..cols.min(k.cells.len()) {
        let c = &k.cells[x];
        if c.has(SPACER) || c.cp == 0 && c.link == 0 && c.underline() == 0 && !c.has(STRIKE | OVERLINE) {
            continue;
        }
        let (mut fg, bg) = paint(x, c);
        if block.is_some() && x == cur_x {
            let under = bg.unwrap_or(st.bg);
            fg = if under == cursor_color { st.fg } else { under }
        }
        let ink = rgba(fg, if c.has(FAINT) { 0.55 } else { 1.0 });
        let (px, w) = (x as f64 * cw, if c.has(WIDE_HEAD) { 2.0 * cw } else { cw });
        if c.cp > 32 && !c.has(INVISIBLE) {
            if boxes::handles(c.cp) {
                boxes::Pen { snap: &snap, at: (px, 0.0), w: f.cw, h: f.ch, t: f.line, scale: s, color: ink }.draw(c.cp)
            } else if let Some(g) = f.glyph(c) {
                if text.as_ref().is_some_and(|r| r.color != ink || r.font != g.font) {
                    text.take().unwrap().flush(&snap, f.ascent)
                }
                let r = text.get_or_insert_with(|| Run { font: g.font.clone(), color: ink, start: px, glyphs: Vec::new() });
                let dx = ((px - r.start) * pango::SCALE as f64).round() as i32;
                r.glyphs.extend(g.glyphs.iter().map(|(id, gx)| (*id, dx + gx)))
            }
        }
        let line = if c.underline() == 0 && c.link != 0 && c.link == st.hover { 1 } else { c.underline() };
        if line != 0 {
            let color = if c.ul == 0 { ink } else { rgba(resolve(c.ul, fg), 1.0) };
            let (y, t) = (f.underline_y, f.line);
            match line {
                2 => {
                    let y = y.min(f.ch - t * 3);
                    fill(px, y, w, t, &color);
                    fill(px, y + 2 * t, w, t, &color)
                }
                3 => {
                    let h = (t * 4).max(4).min(f.ch) as f64 / s;
                    let top = (y as f64 / s).min(ch - h);
                    let cr = snap.append_cairo(&rect(px, top, w, h));
                    cr.set_source_rgba(color.red() as f64, color.green() as f64, color.blue() as f64, 1.0);
                    cr.set_line_width(t as f64 / s);
                    let (mid, amp, n) = (top + h / 2.0, h / 2.0 - t as f64 / s, 12);
                    for i in 0..=n {
                        let u = i as f64 / n as f64;
                        cr.line_to(px + w * u, mid - amp * (u * std::f64::consts::TAU * w / cw).sin())
                    }
                    let _ = cr.stroke();
                }
                4 | 5 => {
                    let n = if line == 4 { (cw * s / (2 * t) as f64).floor().max(1.0) } else { 2.0 } * (w / cw);
                    let step = w / n;
                    for i in 0..n as i32 {
                        fill(px + i as f64 * step, y, step * if line == 4 { 0.5 } else { 0.6 }, t, &color)
                    }
                }
                _ => fill(px, y, w, t, &color),
            }
        }
        if c.has(STRIKE) {
            fill(px, f.strike_y, w, f.line, &ink)
        }
        if c.has(OVERLINE) {
            fill(px, 0, w, f.line, &ink)
        }
    }
    if let Some(r) = text {
        r.flush(&snap, f.ascent)
    }

    if let Some((_, kind)) = k.cursor {
        let (x, t, c) = (cur_x as f64 * cw, f.line, rgba(cursor_color, 1.0));
        match kind {
            CursorKind::Hollow => {
                let tw = t as f64 / s;
                fill(x, 0, cur_w, t, &c);
                fill(x, f.ch - t, cur_w, t, &c);
                fill(x, 0, tw, f.ch, &c);
                fill(x + cur_w - tw, 0, tw, f.ch, &c)
            }
            CursorKind::Shape(CursorShape::Bar) => fill(x, 0, (t.max(2)) as f64 / s, f.ch, &c),
            CursorKind::Shape(CursorShape::Underline) => fill(x, f.ch - 2 * t, cur_w, 2 * t, &c),
            CursorKind::Shape(CursorShape::Block) => {}
        }
    }
    snap.to_node()
}
