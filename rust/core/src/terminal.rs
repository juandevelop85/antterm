use crate::cards::Cards;
use crate::cell::*;
use crate::parser::ParserState;
use crate::selection::{GridPoint, Selection};
use crate::unicode_tables::{EMOJI, EMOJI_MODIFIER_BASE};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Title(String),
    Bell,
    Clipboard(String),
    WorkingDirectory(String),
    ColorsChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Bar,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseMode {
    Off,
    X10,
    Normal,
    Button,
    Any,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseFormat {
    Legacy,
    Utf8,
    Sgr,
    Urxvt,
    SgrPixels,
}

#[derive(Clone, Debug)]
pub struct Modes {
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub reverse_video: bool,
    pub origin: bool,
    pub autowrap: bool,
    pub cursor_visible: bool,
    pub reverse_wrap: bool,
    pub lr_margins: bool,
    pub insert: bool,
    pub newline: bool,
    pub bracketed_paste: bool,
    pub focus_events: bool,
    pub alt_scroll: bool,
    pub sync_output: bool,
    pub in_band_resize: bool,
    pub color_scheme_reports: bool,
    pub mouse: MouseMode,
    pub mouse_format: MouseFormat,
}
impl Default for Modes {
    fn default() -> Self {
        Modes {
            app_cursor: false, app_keypad: false, reverse_video: false, origin: false, autowrap: true, cursor_visible: true,
            reverse_wrap: false, lr_margins: false, insert: false, newline: false, bracketed_paste: false, focus_events: false,
            alt_scroll: true, sync_output: false, in_band_resize: false, color_scheme_reports: false,
            mouse: MouseMode::Off, mouse_format: MouseFormat::Legacy,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorScheme {
    pub foreground: u32,
    pub background: u32,
    pub cursor: Option<u32>,
    pub palette: Vec<u32>,
}
impl Default for ColorScheme {
    fn default() -> Self {
        let mut p = vec![
            0x000000, 0xCD0000, 0x00CD00, 0xCDCD00, 0x0000EE, 0xCD00CD, 0x00CDCD, 0xE5E5E5, 0x7F7F7F, 0xFF0000, 0x00FF00,
            0xFFFF00, 0x5C5CFF, 0xFF00FF, 0x00FFFF, 0xFFFFFF,
        ];
        let s = [0u32, 95, 135, 175, 215, 255];
        for r in s {
            for g in s {
                for b in s {
                    p.push(r << 16 | g << 8 | b)
                }
            }
        }
        p.extend((0..24).map(|i| (8 + i * 10) * 0x010101));
        ColorScheme { foreground: 0xFFFFFF, background: 0, cursor: None, palette: p }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Cursor {
    pub x: usize,
    pub y: usize,
    pub pending_wrap: bool,
}
#[derive(Clone, Copy, Default)]
pub(crate) struct SavedCursor {
    pub cursor: Cursor,
    pub pen: Cell,
    pub origin: bool,
    pub g0: bool,
    pub g1: bool,
    pub shift_out: bool,
}

/// Emulador VT. `Session` lo comparte entre hilos con un cerrojo.
pub struct Terminal {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) modes: Modes,
    pub(crate) title: String,
    // Pantalla activa e inactiva (se intercambian al entrar en la alternativa).
    pub(crate) lines: Vec<Line>,
    other_lines: Vec<Line>,
    pub(crate) history: Scrollback,
    pub(crate) is_alt: bool,
    pub(crate) cards: Cards,

    pub(crate) cur: Cursor,
    pub(crate) pen: Cell,
    pub(crate) saved: SavedCursor,
    other_saved: SavedCursor,
    pub(crate) top: usize,
    pub(crate) bottom: usize,
    pub(crate) left: usize,
    pub(crate) right: usize,
    pub(crate) tabs: Vec<bool>,
    pub(crate) g0_special: bool,
    pub(crate) g1_special: bool,
    pub(crate) shift_out: bool,
    pub(crate) last_printed: u32,

    pub(crate) cursor_shape: CursorShape,
    pub(crate) cursor_blink: bool,
    pub(crate) default_shape: CursorShape,
    pub(crate) default_blink: bool,
    /// Colores configurados y colores efectivos (los programas pueden cambiarlos con OSC).
    pub(crate) base_colors: ColorScheme,
    pub(crate) colors: ColorScheme,

    // Protocolo de teclado Kitty: pila por pantalla.
    pub(crate) kitty_stack: Vec<u32>,
    other_kitty_stack: Vec<u32>,
    pub(crate) links: Vec<String>,
    pub(crate) link_index: HashMap<String, u16>,
    pub(crate) title_stack: Vec<String>,

    /// Líneas que la vista está desplazada hacia arriba en el historial.
    view_offset: usize,
    pub selection: Option<Selection>,
    sync_started: Option<Instant>,
    events: Vec<Event>,
    responses: Vec<u8>,
    /// Tamaño de celda en píxeles para informes; lo fija la vista.
    pub cell_pixels: (usize, usize),

    // Estado del analizador (parser.rs).
    pub(crate) state: ParserState,
    pub(crate) params: [i32; 32],
    pub(crate) param_count: usize,
    pub(crate) param_is_sub: u32,
    pub(crate) prefix: u8,
    pub(crate) intermediate: u8,
    pub(crate) string: Vec<u8>,
    pub(crate) string_overflow: bool,
    /// Se descartó algún control dentro de la cadena.
    pub(crate) string_dropped: bool,
    pub(crate) utf8_need: u8,
    pub(crate) utf8_acc: u32,
    pub(crate) utf8_low: u8,
    pub(crate) utf8_high: u8,
    widths: &'static [u8],
}

fn default_tabs(from: usize, to: usize) -> impl Iterator<Item = bool> {
    (from..to).map(|i| i % 8 == 0)
}
fn blank_lines(cols: usize, rows: usize) -> Vec<Line> {
    (0..rows).map(|_| Line::new(cols)).collect()
}

const DEC_SPECIAL: [u32; 31] = [
    0x25C6, 0x2592, 0x2409, 0x240C, 0x240D, 0x240A, 0xB0, 0xB1, 0x2424, 0x240B, 0x2518, 0x2510, 0x250C, 0x2514, 0x253C, 0x23BA,
    0x23BB, 0x2500, 0x23BC, 0x23BD, 0x251C, 0x2524, 0x2534, 0x252C, 0x2502, 0x2264, 0x2265, 0x3C0, 0x2260, 0xA3, 0xB7,
];

impl Terminal {
    pub fn new(cols: usize, rows: usize, scrollback: usize) -> Terminal {
        let (c, r) = (cols.max(1), rows.max(1));
        Terminal {
            cols: c, rows: r, modes: Modes::default(), title: String::new(),
            lines: blank_lines(c, r), other_lines: blank_lines(c, r), history: Scrollback::new(scrollback, 0), is_alt: false,
            cards: Cards::default(),
            cur: Cursor::default(), pen: Cell::default(), saved: SavedCursor::default(), other_saved: SavedCursor::default(),
            top: 0, bottom: r - 1, left: 0, right: c - 1, tabs: default_tabs(0, c).collect(),
            g0_special: false, g1_special: false, shift_out: false, last_printed: 0,
            cursor_shape: CursorShape::Block, cursor_blink: true, default_shape: CursorShape::Block, default_blink: true,
            base_colors: ColorScheme::default(), colors: ColorScheme::default(),
            kitty_stack: vec![0], other_kitty_stack: vec![0], links: vec![String::new()], link_index: HashMap::new(),
            title_stack: Vec::new(), view_offset: 0, selection: None, sync_started: None, events: Vec::new(), responses: Vec::new(),
            cell_pixels: (8, 16), state: ParserState::Ground, params: [0; 32], param_count: 0, param_is_sub: 0, prefix: 0,
            intermediate: 0, string: Vec::new(), string_overflow: false, string_dropped: false, utf8_need: 0, utf8_acc: 0, utf8_low: 0x80, utf8_high: 0xBF,
            widths: widths(),
        }
    }

    pub(crate) fn emit(&mut self, e: Event) {
        if self.events.len() < 256 {
            self.events.push(e)
        }
    }
    pub(crate) fn respond(&mut self, s: &str) {
        if self.responses.len() < 1 << 20 {
            self.responses.extend_from_slice(s.as_bytes())
        }
    }
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
    pub fn take_responses(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.responses)
    }

    // --- Lectura para dibujar

    pub fn cols(&self) -> usize { self.cols }
    pub fn rows(&self) -> usize { self.rows }
    pub fn modes(&self) -> &Modes { &self.modes }
    pub fn title(&self) -> &str { &self.title }
    pub fn is_alt(&self) -> bool { self.is_alt }
    pub fn cursor_x(&self) -> usize { self.cur.x }
    pub fn cursor_y(&self) -> usize { self.cur.y }
    pub fn cursor_style(&self) -> (CursorShape, bool) { (self.cursor_shape, self.cursor_blink) }
    pub fn colors(&self) -> &ColorScheme { &self.colors }
    pub fn base_colors(&self) -> &ColorScheme { &self.base_colors }
    pub fn default_cursor(&self) -> (CursorShape, bool) { (self.default_shape, self.default_blink) }
    pub fn kitty_flags(&self) -> u32 { *self.kitty_stack.last().unwrap_or(&0) }
    pub fn view_offset(&self) -> usize { self.view_offset }
    pub fn sync_started(&self) -> Option<Instant> { self.sync_started }

    pub fn set_base_colors(&mut self, c: ColorScheme) {
        self.colors = c.clone();
        self.base_colors = c;
    }
    pub fn set_default_cursor(&mut self, shape: CursorShape, blink: bool) {
        self.default_shape = shape;
        self.default_blink = blink;
        self.cursor_shape = shape;
        self.cursor_blink = blink;
    }

    pub fn scrollback_count(&self) -> usize {
        if self.is_alt { 0 } else { self.history.len() }
    }
    /// Número absoluto de la primera línea conservada.
    pub fn first_abs(&self) -> usize {
        self.history.dropped + if self.is_alt { self.history.len() } else { 0 }
    }
    pub fn total_lines(&self) -> usize {
        self.scrollback_count() + self.rows
    }
    /// Línea absoluta de la primera fila visible.
    pub fn view_top(&self) -> usize {
        self.first_abs() + self.scrollback_count() - self.view_offset
    }
    pub fn line(&self, abs: usize) -> Option<&Line> {
        let i = abs.checked_sub(self.first_abs())?;
        let sb = self.scrollback_count();
        if i < sb { Some(self.history.get(i)) } else { self.lines.get(i - sb) }
    }
    pub fn scroll_view(&mut self, delta: isize) {
        self.view_offset = self.view_offset.saturating_add_signed(delta).min(self.scrollback_count())
    }
    pub fn scroll_to_bottom(&mut self) {
        self.view_offset = 0
    }
    pub fn reveal(&mut self, abs: usize) {
        let top = self.view_top();
        if abs < top || abs >= top + self.rows {
            self.view_offset =
                (self.first_abs() + self.scrollback_count() + self.rows / 2).saturating_sub(abs).min(self.scrollback_count())
        }
    }
    pub fn link(&self, id: u16) -> Option<&str> {
        if id == 0 { None } else { self.links.get(id as usize).map(|s| s.as_str()) }
    }
    /// Texto de la pantalla activa (sin espacios finales): pruebas y accesibilidad.
    pub fn screen_text(&self) -> String {
        self.lines.iter().map(|l| l.text()).collect::<Vec<_>>().join("\n")
    }
    pub fn row_text(&self, y: usize) -> String {
        self.lines[y].text()
    }

    // --- Escritura de caracteres

    #[inline]
    fn row_right(&self) -> usize {
        if self.cur.x <= self.right { self.right } else { self.cols - 1 }
    }
    /// Deshace un carácter ancho partido por una escritura en [a, b).
    #[inline]
    fn split_wide(&mut self, y: usize, a: usize, b: usize) {
        let cells = &mut self.lines[y].cells;
        for (edge, half) in [(a, a.wrapping_sub(1)), (b, b)] {
            if edge > 0 && edge < cells.len() && cells[edge].has(SPACER) {
                cells[half].cp = 0;
                cells[half].flags &= !(WIDE_HEAD | SPACER);
            }
        }
    }
    fn wrap_line(&mut self) {
        self.touch(self.cur.y);
        self.lines[self.cur.y].wrapped = true;
        self.cur.x = if self.cur.x >= self.left { self.left } else { 0 };
        self.cur.pending_wrap = false;
        self.index();
    }
    fn special_charset(&self) -> bool {
        if self.shift_out { self.g1_special } else { self.g0_special }
    }

    /// Camino rápido: una tira de ASCII imprimible.
    pub(crate) fn print_ascii(&mut self, mut bytes: &[u8]) {
        if self.modes.insert || self.special_charset() {
            for &b in bytes {
                self.print_scalar(b as u32)
            }
            return;
        }
        self.last_printed = bytes[bytes.len() - 1] as u32;
        let pen = self.pen;
        while !bytes.is_empty() {
            if self.cur.pending_wrap && self.modes.autowrap {
                self.wrap_line()
            }
            let r = self.row_right();
            let (x, y) = (self.cur.x, self.cur.y);
            let n = bytes.len().min(r - x + 1);
            self.touch(y);
            self.split_wide(y, x, x + n);
            for (cell, &b) in self.lines[y].cells[x..x + n].iter_mut().zip(bytes) {
                *cell = Cell { cp: b as u32, ..pen }
            }
            bytes = &bytes[n..];
            if x + n > r {
                self.cur.x = r;
                self.cur.pending_wrap = true
            } else {
                self.cur.x = x + n
            }
        }
    }

    pub(crate) fn print_scalar(&mut self, input: u32) {
        let mut cp = input;
        if cp < 0x80 && self.special_charset() {
            match cp {
                0x5F => cp = 0x20,
                0x60..=0x7E => cp = DEC_SPECIAL[(cp - 0x60) as usize],
                _ => {}
            }
        }
        let mut width = self.widths[cp as usize] as usize;
        if cp >= 0x300 && self.join_previous(cp, width) {
            return;
        }
        if width == 0 {
            return;
        }
        self.last_printed = cp;
        if width == 2 && self.cols < 2 {
            width = 1;
            cp = 0xFFFD
        }
        if self.cur.pending_wrap && self.modes.autowrap {
            self.wrap_line()
        }
        if width == 2 && self.cur.x >= self.row_right() {
            if !self.modes.autowrap {
                return;
            }
            let (x, y) = (self.cur.x, self.cur.y);
            self.split_wide(y, x, x + 1);
            self.lines[y].cells[x] = Cell { bg: self.pen.bg, flags: SPACER_HEAD, ..Cell::default() };
            self.wrap_line();
            if self.cur.x >= self.row_right() {
                return; // margen de una sola columna
            }
        }
        let r = self.row_right();
        if self.modes.insert {
            self.insert_cells(width)
        }
        let (x, y) = (self.cur.x, self.cur.y);
        self.touch(y);
        self.split_wide(y, x, x + width);
        let cells = &mut self.lines[y].cells;
        if width == 2 {
            cells[x] = Cell { cp, flags: self.pen.flags | WIDE_HEAD, ..self.pen };
            cells[x + 1] = Cell { cp: 0, flags: self.pen.flags | SPACER, ..self.pen };
        } else {
            cells[x] = Cell { cp, ..self.pen };
        }
        self.cur.pending_wrap = x + width > r;
        self.cur.x = if x + width > r { r } else { x + width };
    }

    /// Une marcas combinantes, ZWJ, modificadores y banderas al grafema anterior.
    fn join_previous(&mut self, cp: u32, width: usize) -> bool {
        let regional = |c: u32| (0x1F1E6..=0x1F1FF).contains(&c);
        let modifier = (0x1F3FB..=0x1F3FF).contains(&cp);
        let y = self.cur.y;
        let Some(mut x) = (if self.cur.pending_wrap { Some(self.cur.x) } else { self.cur.x.checked_sub(1) }) else {
            return width == 0;
        };
        if self.lines[y].cells[x].has(SPACER) && x > 0 {
            x -= 1
        }
        let prev = self.lines[y].cells[x];
        if prev.cp == 0 {
            return width == 0;
        }
        // Lo más común es que no se una: se descarta sin reservar memoria.
        if width != 0 && !regional(cp) && !modifier && !prev.is_cluster() {
            return false;
        }
        let mut text = prev.text();
        let last = text.chars().last().map_or(0, |c| c as u32);
        if width != 0 {
            let joins = if regional(cp) {
                !prev.is_cluster() && regional(prev.cp)
            } else if modifier {
                in_ranges(EMOJI_MODIFIER_BASE, last)
            } else {
                last == 0x200D && in_ranges(EMOJI, cp)
            };
            if !joins {
                return false;
            }
        }
        let Some(ch) = char::from_u32(cp) else { return true };
        if text.chars().count() >= 32 {
            return true; // evita grafemas patológicos
        }
        let first = text.chars().next().map_or(0, |c| c as u32);
        text.push(ch);
        let Some(id) = intern(&text) else { return true };
        self.touch(y);
        self.lines[y].cells[x].cp = id;

        // VS16 pide presentación emoji; una bandera necesita dos columnas.
        let widen = regional(cp) || (cp == 0xFE0F && in_ranges(EMOJI, first));
        let r = self.row_right();
        if widen && !prev.has(WIDE_HEAD) && !self.cur.pending_wrap && x + 1 == self.cur.x && self.cur.x <= r {
            self.split_wide(y, x + 1, x + 2);
            let cells = &mut self.lines[y].cells;
            cells[x].flags |= WIDE_HEAD;
            cells[x + 1] = Cell { cp: 0, flags: prev.flags | SPACER, ..prev };
            if self.cur.x == r { self.cur.pending_wrap = true } else { self.cur.x += 1 }
        }
        true
    }

    // --- Movimiento y desplazamiento

    fn in_columns(&self) -> bool {
        self.cur.x >= self.left && self.cur.x <= self.right
    }
    pub(crate) fn index(&mut self) {
        if self.cur.y == self.bottom {
            if self.in_columns() {
                self.scroll_up(1)
            }
        } else if self.cur.y < self.rows - 1 {
            self.cur.y += 1
        }
    }
    pub(crate) fn reverse_index(&mut self) {
        if self.cur.y == self.top {
            if self.in_columns() {
                self.scroll_down(1, self.top)
            }
        } else if self.cur.y > 0 {
            self.cur.y -= 1
        }
    }
    pub(crate) fn line_feed(&mut self) {
        self.cur.pending_wrap = false;
        self.index();
        if self.modes.newline {
            self.cur.x = 0
        }
    }
    pub(crate) fn carriage_return(&mut self) {
        self.cur.pending_wrap = false;
        self.cur.x = if self.cur.x >= self.left { self.left } else { 0 }
    }
    pub(crate) fn backspace(&mut self) {
        if self.cur.pending_wrap && self.modes.reverse_wrap {
            self.cur.pending_wrap = false;
            return;
        }
        self.cur.pending_wrap = false;
        if self.cur.x > (if self.cur.x >= self.left { self.left } else { 0 }) {
            self.cur.x -= 1
        } else if self.modes.reverse_wrap && self.modes.autowrap && self.cur.y > self.top {
            self.cur.y -= 1;
            self.cur.x = self.right
        }
    }
    pub(crate) fn tab(&mut self, n: usize) {
        self.cur.pending_wrap = false;
        for _ in 0..n.min(self.cols) {
            let r = self.row_right();
            let mut x = self.cur.x + 1;
            while x < r && !self.tabs[x] {
                x += 1
            }
            self.cur.x = x.min(r)
        }
    }
    pub(crate) fn back_tab(&mut self, n: usize) {
        self.cur.pending_wrap = false;
        for _ in 0..n.min(self.cols) {
            if self.cur.x == 0 {
                break;
            }
            self.cur.x = (0..self.cur.x).rev().find(|&x| self.tabs[x]).unwrap_or(0)
        }
    }
    /// Coordenadas base 0, relativas a la región si DECOM está activo.
    pub(crate) fn move_to(&mut self, x: Option<usize>, y: Option<usize>) {
        self.cur.pending_wrap = false;
        let o = self.modes.origin;
        if let Some(x) = x {
            self.cur.x = if o { (self.left + x).min(self.right) } else { x.min(self.cols - 1) }
        }
        if let Some(y) = y {
            self.cur.y = if o { (self.top + y).min(self.bottom) } else { y.min(self.rows - 1) }
        }
    }
    pub(crate) fn move_up(&mut self, n: usize) {
        self.cur.pending_wrap = false;
        let lim = if self.cur.y >= self.top { self.top } else { 0 };
        self.cur.y = self.cur.y.saturating_sub(n).max(lim)
    }
    pub(crate) fn move_down(&mut self, n: usize) {
        self.cur.pending_wrap = false;
        let lim = if self.cur.y <= self.bottom { self.bottom } else { self.rows - 1 };
        self.cur.y = (self.cur.y + n).min(lim)
    }
    pub(crate) fn move_left(&mut self, n: usize) {
        self.cur.pending_wrap = false;
        let lim = if self.cur.x >= self.left { self.left } else { 0 };
        self.cur.x = self.cur.x.saturating_sub(n).max(lim)
    }
    pub(crate) fn move_right(&mut self, n: usize) {
        self.cur.pending_wrap = false;
        self.cur.x = (self.cur.x + n).min(self.row_right())
    }

    fn blank(&self) -> Cell {
        Cell { bg: self.pen.bg, ..Cell::default() }
    }
    fn full_width(&self) -> bool {
        self.left == 0 && self.right == self.cols - 1
    }

    pub(crate) fn scroll_up(&mut self, count: usize) {
        let n = count.min(self.bottom - self.top + 1);
        if n == 0 {
            return;
        }
        if !self.full_width() {
            self.selection = None;
            self.displace(self.top);
            self.shift_region(self.top, n as isize);
            return;
        }
        let to_history = self.top == 0 && !self.is_alt;
        if !to_history || self.bottom != self.rows - 1 {
            self.selection = None
        }
        if !to_history {
            self.displace(self.top)
        }
        let b = self.blank();
        for y in self.top..self.top + n {
            let l = &mut self.lines[y];
            if to_history {
                let m = if l.wrapped { l.cells.len() } else { l.content_count() };
                self.history.push(&l.cells[..m], l.wrapped);
                if self.view_offset > 0 {
                    self.view_offset = (self.view_offset + 1).min(self.history.len())
                }
            }
            l.wrapped = false;
            l.cells.fill(b);
        }
        self.lines[self.top..=self.bottom].rotate_left(n);
        if to_history {
            if self.bottom < self.rows - 1 {
                self.rows_inserted(self.history.dropped + self.history.len() + self.bottom + 1 - n, n)
            }
            self.trim_cards()
        }
    }
    pub(crate) fn scroll_down(&mut self, count: usize, start: usize) {
        let n = count.min(self.bottom - start + 1);
        if n == 0 {
            return;
        }
        self.selection = None;
        self.displace(start);
        if self.full_width() {
            let b = self.blank();
            self.lines[start..=self.bottom].rotate_right(n);
            self.reset_lines(start, n, b)
        } else {
            self.shift_region(start, -(n as isize))
        }
    }
    fn reset_lines(&mut self, from: usize, n: usize, b: Cell) {
        for l in &mut self.lines[from..from + n] {
            l.wrapped = false;
            l.cells.fill(b)
        }
    }
    /// Desplaza solo las columnas entre márgenes. n > 0 sube, n < 0 baja.
    fn shift_region(&mut self, start: usize, n: isize) {
        let (l, r) = (self.left, self.right);
        let mut ys: Vec<usize> = (start..=self.bottom).collect();
        if n < 0 {
            ys.reverse()
        }
        for y in ys {
            self.split_wide(y, l, r + 1);
            match y.checked_add_signed(n).filter(|s| *s >= start && *s <= self.bottom) {
                Some(src) => {
                    self.split_wide(src, l, r + 1);
                    let part = self.lines[src].cells[l..=r].to_vec();
                    self.lines[y].cells[l..=r].copy_from_slice(&part)
                }
                None => self.fill(y, l, r + 1),
            }
        }
    }
    fn in_region(&self) -> bool {
        self.cur.y >= self.top && self.cur.y <= self.bottom && self.in_columns()
    }
    pub(crate) fn delete_lines(&mut self, count: usize) {
        if !self.in_region() {
            return;
        }
        self.cur.pending_wrap = false;
        let y = self.cur.y;
        let n = count.min(self.bottom - y + 1);
        self.selection = None;
        self.displace(y);
        if self.full_width() {
            let b = self.blank();
            self.lines[y..=self.bottom].rotate_left(n);
            self.reset_lines(self.bottom + 1 - n, n, b)
        } else {
            self.shift_region(y, n as isize)
        }
        self.cur.x = self.left
    }
    pub(crate) fn insert_lines(&mut self, n: usize) {
        if !self.in_region() {
            return;
        }
        self.cur.pending_wrap = false;
        self.scroll_down(n, self.cur.y);
        self.cur.x = self.left
    }

    // --- Borrado y edición

    pub(crate) fn fill(&mut self, y: usize, a: usize, b: usize) {
        if a >= b {
            return;
        }
        self.touch(y);
        self.split_wide(y, a, b);
        let c = self.blank();
        self.lines[y].cells[a..b].fill(c);
        if b == self.cols {
            self.lines[y].wrapped = false
        }
    }
    pub(crate) fn erase_display(&mut self, mode: usize) {
        self.cur.pending_wrap = false;
        let (x, y, cols) = (self.cur.x, self.cur.y, self.cols);
        if mode == 2 || (mode == 0 && (x, y) == (0, 0)) {
            self.screen_cleared()
        }
        match mode {
            0 => {
                self.fill(y, x, cols);
                for y in y + 1..self.rows {
                    self.fill(y, 0, cols)
                }
            }
            1 => {
                for y in 0..y {
                    self.fill(y, 0, cols)
                }
                self.fill(y, 0, x + 1)
            }
            2 => {
                self.selection = None;
                for y in 0..self.rows {
                    self.fill(y, 0, cols)
                }
            }
            3 if !self.is_alt => self.clear_scrollback(),
            _ => {}
        }
    }
    pub(crate) fn erase_line(&mut self, mode: usize) {
        self.cur.pending_wrap = false;
        let (x, y) = (self.cur.x, self.cur.y);
        match mode {
            0 => self.fill(y, x, self.cols),
            1 => self.fill(y, 0, x + 1),
            2 => self.fill(y, 0, self.cols),
            _ => {}
        }
    }
    pub(crate) fn erase_chars(&mut self, n: usize) {
        self.cur.pending_wrap = false;
        self.fill(self.cur.y, self.cur.x, (self.cur.x + n).min(self.cols))
    }
    pub(crate) fn insert_cells(&mut self, count: usize) {
        if !self.in_columns() {
            return;
        }
        self.cur.pending_wrap = false;
        let (x, y, r) = (self.cur.x, self.cur.y, self.right);
        let n = count.min(r - x + 1);
        self.touch(y);
        self.split_wide(y, x, r + 1);
        self.split_wide(y, r + 1 - n, r + 1);
        let b = self.blank();
        let cells = &mut self.lines[y].cells[x..=r];
        cells.rotate_right(n);
        cells[..n].fill(b)
    }
    pub(crate) fn delete_cells(&mut self, count: usize) {
        if !self.in_columns() {
            return;
        }
        self.cur.pending_wrap = false;
        let (x, y, r) = (self.cur.x, self.cur.y, self.right);
        let n = count.min(r - x + 1);
        self.touch(y);
        self.split_wide(y, x, r + 1);
        self.split_wide(y, x, x + n);
        let b = self.blank();
        let cells = &mut self.lines[y].cells[x..=r];
        cells.rotate_left(n);
        let k = cells.len() - n;
        cells[k..].fill(b);
        self.lines[y].wrapped = false
    }
    pub fn clear_scrollback(&mut self) {
        self.selection = None;
        self.history.clear();
        self.trim_cards();
        self.view_offset = 0
    }
    /// Borra historial y pantalla, conservando la línea del cursor.
    pub fn clear_all(&mut self) {
        if self.is_alt {
            return;
        }
        self.clear_scrollback();
        // Una línea de entrada puede ocupar varias filas.
        let mut first = self.cur.y;
        while first > 0 && self.lines[first - 1].wrapped {
            first -= 1
        }
        self.lines.rotate_left(first);
        let from = self.rows - first;
        self.reset_lines(from, first, Cell::default());
        self.cur.y -= first;
        self.keep_current_card(Some(first))
    }

    // --- Estado

    pub(crate) fn save_cursor(&mut self) {
        self.saved = SavedCursor {
            cursor: self.cur, pen: self.pen, origin: self.modes.origin, g0: self.g0_special, g1: self.g1_special, shift_out: self.shift_out,
        }
    }
    pub(crate) fn restore_cursor(&mut self) {
        let s = self.saved;
        self.cur = s.cursor;
        self.pen = s.pen;
        self.modes.origin = s.origin;
        (self.g0_special, self.g1_special, self.shift_out) = (s.g0, s.g1, s.shift_out);
        self.cur.x = self.cur.x.min(self.cols - 1);
        self.cur.y = self.cur.y.min(self.rows - 1);
        if self.cur.x < self.right {
            self.cur.pending_wrap = false
        }
    }
    pub(crate) fn switch_screen(&mut self, alt: bool, clear: bool) {
        if alt != self.is_alt {
            std::mem::swap(&mut self.lines, &mut self.other_lines);
            std::mem::swap(&mut self.saved, &mut self.other_saved);
            std::mem::swap(&mut self.kitty_stack, &mut self.other_kitty_stack);
            self.is_alt = alt;
            self.selection = None;
            self.view_offset = 0
        }
        if clear {
            for y in 0..self.rows {
                self.fill(y, 0, self.cols)
            }
        }
    }
    pub(crate) fn set_sync(&mut self, on: bool) {
        self.modes.sync_output = on;
        self.sync_started = on.then(Instant::now)
    }
    pub(crate) fn soft_reset(&mut self) {
        let m = std::mem::take(&mut self.modes);
        self.modes.mouse = m.mouse;
        self.modes.mouse_format = m.mouse_format;
        self.modes.bracketed_paste = m.bracketed_paste;
        self.modes.focus_events = m.focus_events;
        self.modes.reverse_video = m.reverse_video;
        self.pen = Cell::default();
        (self.top, self.bottom, self.left, self.right) = (0, self.rows - 1, 0, self.cols - 1);
        (self.g0_special, self.g1_special, self.shift_out) = (false, false, false);
        self.saved = SavedCursor::default();
        self.kitty_stack = vec![0];
        self.sync_started = None;
        self.cur.pending_wrap = false;
        self.cursor_shape = self.default_shape;
        self.cursor_blink = self.default_blink
    }
    pub fn full_reset(&mut self) {
        self.switch_screen(false, false);
        self.soft_reset();
        self.modes = Modes::default();
        self.cur = Cursor::default();
        self.other_saved = SavedCursor::default();
        self.other_kitty_stack = vec![0];
        self.tabs = default_tabs(0, self.cols).collect();
        self.colors = self.base_colors.clone();
        self.selection = None;
        self.title_stack.clear();
        self.lines = blank_lines(self.cols, self.rows);
        self.other_lines = blank_lines(self.cols, self.rows);
        self.clear_scrollback();
        self.screen_cleared();
        self.keep_current_card(None);
        self.emit(Event::ColorsChanged)
    }

    // --- Redimensionar

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let (nc, nr) = (cols.max(1), rows.max(1));
        if nc == self.cols && nr == self.rows {
            return;
        }
        self.selection = None;
        let points = self.card_points();
        let moved;
        if self.is_alt {
            // El cursor de la principal vive en su cursor guardado (1049).
            let screen = std::mem::take(&mut self.other_lines);
            let (l, c, p) = self.reflow(screen, self.other_saved.cursor, &points, nc, nr);
            self.other_lines = l;
            self.other_saved.cursor = c;
            moved = p;
            self.crop(nc, nr)
        } else {
            let screen = std::mem::take(&mut self.lines);
            let (l, c, p) = self.reflow(screen, self.cur, &points, nc, nr);
            self.lines = l;
            self.cur = c;
            moved = p;
            self.other_lines = blank_lines(nc, nr)
        }
        let old = self.tabs.len();
        self.tabs.truncate(nc);
        self.tabs.extend(default_tabs(old.min(nc), nc));
        self.cols = nc;
        self.rows = nr;
        self.set_card_points(moved);
        (self.top, self.bottom, self.left, self.right) = (0, nr - 1, 0, nc - 1);
        self.saved.cursor.x = self.saved.cursor.x.min(nc - 1);
        self.saved.cursor.y = self.saved.cursor.y.min(nr - 1);
        self.view_offset = self.view_offset.min(self.scrollback_count());
        if self.modes.in_band_resize {
            self.report_size()
        }
    }
    pub(crate) fn report_size(&mut self) {
        let (w, h) = self.cell_pixels;
        self.respond(&format!("\x1b[48;{};{};{};{}t", self.rows, self.cols, self.rows * h, self.cols * w))
    }
    fn crop(&mut self, nc: usize, nr: usize) {
        if self.cur.y >= nr {
            let cut = self.cur.y - nr + 1;
            self.lines.drain(..cut);
            self.cur.y -= cut
        }
        self.lines.truncate(nr);
        for l in &mut self.lines {
            l.pad(nc);
            if l.cells.len() > nc {
                l.cells.truncate(nc);
                if l.cells[nc - 1].has(WIDE_HEAD) {
                    l.cells[nc - 1] = Cell::default()
                }
            }
            l.wrapped = false
        }
        self.lines.resize_with(nr, || Line::new(nc));
        self.cur.x = self.cur.x.min(nc - 1);
        self.cur.pending_wrap = false
    }

    /// Recompone historial + pantalla al nuevo ancho uniendo las líneas con salto automático.
    /// Devuelve también dónde queda cada uno de `points`, que llegan ordenados.
    fn reflow(
        &mut self, screen: Vec<Line>, cursor: Cursor, points: &[GridPoint], nc: usize, nr: usize,
    ) -> (Vec<Line>, Cursor, Vec<GridPoint>) {
        let hist = self.history.len();
        let cursor_row = hist + cursor.y.min(screen.len() - 1);
        let mut last = screen.len() - 1;
        while last > cursor.y && screen[last].content_count() == 0 {
            last -= 1
        }
        let total = hist + last + 1;
        let mut out: Vec<Line> = Vec::with_capacity(total);
        let (mut new_x, mut new_row, mut i) = (0, 0, 0);
        let mut logical: Vec<Cell> = Vec::new();
        let first = self.history.dropped;
        let mut moved: Vec<GridPoint> = Vec::with_capacity(points.len());
        let mut offsets: Vec<usize> = Vec::new(); // de los puntos de esta línea lógica
        while i < total {
            // Une una línea lógica.
            logical.clear();
            offsets.clear();
            let mut cursor_at = None;
            let mut wrapped = true;
            while wrapped && i < total {
                let l = if i < hist { self.history.get(i) } else { &screen[i - hist] };
                wrapped = l.wrapped;
                let mut n = if wrapped { l.cells.len() } else { l.content_count() };
                if wrapped && n > 0 && l.cells[n - 1].has(SPACER_HEAD) {
                    n -= 1
                }
                if i == cursor_row {
                    cursor_at = Some(logical.len() + cursor.x + cursor.pending_wrap as usize)
                }
                while let Some(p) = points.get(moved.len() + offsets.len()).filter(|p| p.line <= first + i) {
                    // Un punto no puede quedar antes que el anterior.
                    offsets.push((logical.len() + p.col).max(offsets.last().copied().unwrap_or(0)))
                }
                logical.extend_from_slice(&l.cells[..n]);
                i += 1
            }
            if let Some(c) = cursor_at.max(offsets.iter().copied().max()).filter(|c| logical.len() < *c) {
                logical.resize(c, Cell::default())
            }
            // Reparte al nuevo ancho.
            let (mut p, mut placed) = (0, 0);
            loop {
                let mut end = (p + nc).min(logical.len());
                let mut row = logical[p..end].to_vec();
                let n = row.len();
                if (end < logical.len() || n == nc) && row.last().is_some_and(|c| c.has(WIDE_HEAD)) {
                    row[n - 1] = Cell::default();
                    if nc >= 2 {
                        end -= 1;
                        row[n - 1].flags = SPACER_HEAD
                    }
                }
                if let Some(c) = cursor_at.filter(|c| *c >= p && (*c < end || end == logical.len())) {
                    new_x = c - p;
                    new_row = out.len()
                }
                while let Some(c) = offsets.get(placed).filter(|c| **c < end || end == logical.len()) {
                    moved.push(GridPoint::new(first + out.len(), c - p));
                    placed += 1
                }
                p = end;
                out.push(Line { cells: row, wrapped: p < logical.len() });
                if p >= logical.len() {
                    break;
                }
            }
        }
        // Las filas vacías del final no se copian, pero pueden tener puntos.
        let below = first + out.len();
        moved.extend(points[moved.len()..].iter().map(|p| GridPoint::new(below + p.line - first - total, p.col.min(nc))));
        let pending_wrap = new_x >= nc;
        new_x = new_x.min(nc - 1);

        // Mantiene el cursor dentro de la pantalla.
        let start = out.len().saturating_sub(nr).min(new_row);
        let mut rebuilt = Scrollback::new(self.history.limit, self.history.dropped);
        for l in &out[..start] {
            rebuilt.push(&l.cells, l.wrapped)
        }
        self.history = rebuilt;
        let mut result: Vec<Line> = out.drain(start..(start + nr).min(out.len())).collect();
        for l in &mut result {
            l.pad(nc)
        }
        result.resize_with(nr, || Line::new(nc));
        (result, Cursor { x: new_x, y: new_row - start, pending_wrap }, moved)
    }
}
