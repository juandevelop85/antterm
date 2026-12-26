//! ABI C del motor. La cabecera es Sources/CAnt/ant.h: ambas deben cambiar a la vez.
//! Los punteros los crea y los usa solo el módulo Swift TerminalCore, que garantiza su validez.
#![allow(clippy::missing_safety_doc)]
mod git;
mod wire;

use antterm_core::cell::Cell;
use antterm_core::config::{self, Config, Theme};
use antterm_core::*;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::{Arc, MutexGuard};
use std::time::Instant;
use wire::{Reader, Writer};

// --- Memoria

/// Bytes creados en Rust; `ptr` nulo significa «sin valor». Se liberan con `ant_buf_free`.
#[repr(C)]
pub struct AntBuf {
    ptr: *mut u8,
    len: usize,
    cap: usize,
}
impl From<Vec<u8>> for AntBuf {
    fn from(v: Vec<u8>) -> Self {
        let mut v = ManuallyDrop::new(v);
        AntBuf { ptr: v.as_mut_ptr(), len: v.len(), cap: v.capacity() }
    }
}
impl From<Option<String>> for AntBuf {
    fn from(s: Option<String>) -> Self {
        s.map_or(AntBuf { ptr: std::ptr::null_mut(), len: 0, cap: 0 }, |s| s.into_bytes().into())
    }
}
#[no_mangle]
pub unsafe extern "C" fn ant_buf_free(b: AntBuf) {
    if !b.ptr.is_null() {
        drop(Vec::from_raw_parts(b.ptr, b.len, b.cap))
    }
}
pub(crate) unsafe fn input<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if n == 0 { &[] } else { std::slice::from_raw_parts(p, n) }
}
unsafe fn text(p: *const u8, n: usize) -> String {
    String::from_utf8_lossy(input(p, n)).into_owned()
}

// --- Terminal

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AntSelection {
    anchor_line: i64,
    anchor_col: i64,
    head_line: i64,
    head_col: i64,
    rectangular: bool,
}
fn point(line: i64, col: i64) -> GridPoint {
    GridPoint::new(line.max(0) as usize, col.max(0) as usize)
}
impl From<AntSelection> for Selection {
    fn from(s: AntSelection) -> Self {
        Selection { anchor: point(s.anchor_line, s.anchor_col), head: point(s.head_line, s.head_col), rectangular: s.rectangular }
    }
}
impl From<Selection> for AntSelection {
    fn from(s: Selection) -> Self {
        AntSelection {
            anchor_line: s.anchor.line as i64, anchor_col: s.anchor.col as i64, head_line: s.head.line as i64, head_col: s.head.col as i64,
            rectangular: s.rectangular,
        }
    }
}

#[repr(C)]
pub struct AntState {
    cols: i64,
    rows: i64,
    cursor_x: i64,
    cursor_y: i64,
    scrollback: i64,
    first_abs: i64,
    view_offset: i64,
    cell_w: i64,
    cell_h: i64,
    /// Milisegundos desde que empezó la actualización sincronizada; -1 si no hay.
    sync_ms: i64,
    kitty_flags: u32,
    /// Un bit por modo, en el orden de `modes`.
    modes: u32,
    mouse: u16,
    mouse_format: u8,
    cursor_shape: u8,
    default_shape: u8,
    cursor_blink: bool,
    default_blink: bool,
    is_alt: bool,
    has_selection: bool,
    selection: AntSelection,
}

fn modes(m: &terminal::Modes) -> u32 {
    [
        m.app_cursor, m.app_keypad, m.reverse_video, m.origin, m.autowrap, m.cursor_visible, m.reverse_wrap, m.lr_margins, m.insert,
        m.newline, m.bracketed_paste, m.focus_events, m.alt_scroll, m.sync_output, m.in_band_resize, m.color_scheme_reports,
    ]
    .iter()
    .enumerate()
    .fold(0, |v, (i, on)| v | (*on as u32) << i)
}
const SHAPES: [CursorShape; 3] = [CursorShape::Block, CursorShape::Underline, CursorShape::Bar];

#[no_mangle]
pub extern "C" fn ant_term_new(cols: usize, rows: usize, scrollback: usize) -> *mut Terminal {
    Box::into_raw(Box::new(Terminal::new(cols, rows, scrollback)))
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_free(t: *mut Terminal) {
    drop(Box::from_raw(t))
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_feed(t: &mut Terminal, p: *const u8, n: usize) {
    t.feed(input(p, n))
}
#[no_mangle]
pub extern "C" fn ant_term_state(t: &Terminal) -> AntState {
    let ((shape, blink), (default_shape, default_blink)) = (t.cursor_style(), t.default_cursor());
    AntState {
        cols: t.cols() as i64, rows: t.rows() as i64, cursor_x: t.cursor_x() as i64, cursor_y: t.cursor_y() as i64,
        scrollback: t.scrollback_count() as i64, first_abs: t.first_abs() as i64, view_offset: t.view_offset() as i64,
        cell_w: t.cell_pixels.0 as i64, cell_h: t.cell_pixels.1 as i64,
        sync_ms: t.sync_started().map_or(-1, |s| s.elapsed().as_millis() as i64),
        kitty_flags: t.kitty_flags(), modes: modes(t.modes()),
        mouse: match t.modes().mouse {
            MouseMode::Off => 0,
            MouseMode::X10 => 9,
            MouseMode::Normal => 1000,
            MouseMode::Button => 1002,
            MouseMode::Any => 1003,
        },
        mouse_format: t.modes().mouse_format as u8, cursor_shape: shape as u8, default_shape: default_shape as u8,
        cursor_blink: blink, default_blink, is_alt: t.is_alt(), has_selection: t.selection.is_some(),
        selection: t.selection.unwrap_or(Selection::new(GridPoint::new(0, 0), GridPoint::new(0, 0))).into(),
    }
}

#[repr(C)]
pub struct AntColors {
    foreground: u32,
    background: u32,
    cursor: u32,
    has_cursor: bool,
    palette: [u32; 256],
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_colors(t: &Terminal, base: bool, out: *mut AntColors) {
    let c = if base { t.base_colors() } else { t.colors() };
    let mut palette = [0; 256];
    palette.copy_from_slice(&c.palette);
    out.write(AntColors {
        foreground: c.foreground, background: c.background, cursor: c.cursor.unwrap_or(0), has_cursor: c.cursor.is_some(), palette,
    })
}
#[no_mangle]
pub extern "C" fn ant_term_set_colors(t: &mut Terminal, c: &AntColors) {
    t.set_base_colors(ColorScheme {
        foreground: c.foreground, background: c.background, cursor: c.has_cursor.then_some(c.cursor), palette: c.palette.to_vec(),
    })
}
#[no_mangle]
pub extern "C" fn ant_term_set_cursor(t: &mut Terminal, shape: u8, blink: bool) {
    t.set_default_cursor(SHAPES[shape as usize], blink)
}
#[no_mangle]
pub extern "C" fn ant_term_set_cell(t: &mut Terminal, w: usize, h: usize) {
    t.cell_pixels = (w, h)
}
#[no_mangle]
pub extern "C" fn ant_term_set_selection(t: &mut Terminal, s: Option<&AntSelection>) {
    t.selection = s.map(|s| (*s).into())
}
/// Celdas de una línea; el puntero vale hasta el siguiente cambio del terminal.
#[no_mangle]
pub unsafe extern "C" fn ant_term_line(t: &Terminal, abs: i64, count: *mut usize, wrapped: *mut bool) -> *const Cell {
    let Some(l) = usize::try_from(abs).ok().and_then(|n| t.line(n)) else { return std::ptr::null() };
    *count = l.cells.len();
    *wrapped = l.wrapped;
    l.cells.as_ptr()
}
#[no_mangle]
pub extern "C" fn ant_cell_text(cp: u32) -> AntBuf {
    Cell { cp, ..Default::default() }.text().into_bytes().into()
}
#[no_mangle]
pub extern "C" fn ant_term_scroll(t: &mut Terminal, delta: isize) {
    t.scroll_view(delta)
}
#[no_mangle]
pub extern "C" fn ant_term_scroll_bottom(t: &mut Terminal) {
    t.scroll_to_bottom()
}
#[no_mangle]
pub extern "C" fn ant_term_reveal(t: &mut Terminal, abs: i64) {
    t.reveal(abs.max(0) as usize)
}
#[no_mangle]
pub extern "C" fn ant_term_resize(t: &mut Terminal, cols: usize, rows: usize) {
    t.resize(cols, rows)
}
#[no_mangle]
pub extern "C" fn ant_term_clear(t: &mut Terminal) {
    t.clear_all()
}
#[no_mangle]
pub extern "C" fn ant_term_reset(t: &mut Terminal) {
    t.full_reset()
}
#[no_mangle]
pub extern "C" fn ant_term_report_color_scheme(t: &mut Terminal) {
    t.report_color_scheme()
}
#[no_mangle]
pub extern "C" fn ant_term_title(t: &Terminal) -> AntBuf {
    t.title().as_bytes().to_vec().into()
}
#[no_mangle]
pub extern "C" fn ant_term_screen_text(t: &Terminal) -> AntBuf {
    t.screen_text().into_bytes().into()
}
#[no_mangle]
pub extern "C" fn ant_term_row_text(t: &Terminal, y: usize) -> AntBuf {
    t.row_text(y).into_bytes().into()
}
#[no_mangle]
pub extern "C" fn ant_term_link(t: &Terminal, id: u16) -> AntBuf {
    t.link(id).map(String::from).into()
}
#[no_mangle]
pub extern "C" fn ant_term_url(t: &Terminal, line: i64, col: i64) -> AntBuf {
    t.url_at(point(line, col)).into()
}
#[no_mangle]
pub extern "C" fn ant_term_text_in(t: &Terminal, s: &AntSelection) -> AntBuf {
    t.text_in(&(*s).into()).into_bytes().into()
}
#[no_mangle]
pub extern "C" fn ant_term_selected_text(t: &Terminal) -> AntBuf {
    t.selected_text().into()
}
#[no_mangle]
pub extern "C" fn ant_term_word(t: &Terminal, line: i64, col: i64) -> AntSelection {
    t.word_selection(point(line, col)).into()
}
#[no_mangle]
pub extern "C" fn ant_term_logical_line(t: &Terminal, line: i64, col: i64) -> AntSelection {
    t.line_selection(point(line, col)).into()
}
/// Columnas seleccionadas de una línea, ambas incluidas. `false` si no tiene ninguna.
#[no_mangle]
pub unsafe extern "C" fn ant_term_selected_columns(t: &Terminal, s: &AntSelection, line: i64, from: *mut usize, to: *mut usize) -> bool {
    let Some(c) = t.selected_columns(&(*s).into(), line.max(0) as usize) else { return false };
    (*from, *to) = c;
    true
}
#[no_mangle]
pub extern "C" fn ant_term_select_all(t: &mut Terminal) {
    t.select_all()
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_search(t: &Terminal, p: *const u8, n: usize) -> AntBuf {
    let mut w = Writer::default();
    w.list(t.search(&text(p, n)).iter(), |w, m| {
        for v in [m.start.line, m.start.col, m.end.line, m.end.col] {
            w.int(v)
        }
    });
    w.0.into()
}
#[no_mangle]
pub extern "C" fn ant_term_responses(t: &mut Terminal) -> AntBuf {
    t.take_responses().into()
}

// --- Disposición y tarjetas

#[no_mangle]
pub extern "C" fn ant_term_set_metrics(t: &mut Terminal, cell: i32, header: i32, gap: i32) {
    t.set_metrics(Metrics { cell, header, gap })
}
/// Toda la disposición en un bloque: se pide una vez por fotograma.
#[no_mangle]
pub extern "C" fn ant_term_layout(t: &Terminal) -> AntBuf {
    let l = t.layout();
    let mut w = Writer::default();
    w.list(l.rows.iter(), |w, r| {
        w.int(r.line);
        w.int(r.y);
        w.int(r.from);
        w.int(r.to)
    });
    w.list(l.frames.iter(), |w, f| {
        w.int(f.card);
        w.int(f.top);
        w.int(f.bottom);
        w.opt(f.header, Writer::int);
        w.int(f.state as u8);
        w.opt(f.status, Writer::int);
        let c = t.card(f.card);
        w.bool(c.is_some_and(|c| c.failed()));
        w.bool(c.is_some_and(|c| c.incomplete))
    });
    w.opt(l.cursor, |w, (x, y)| {
        w.int(x);
        w.int(y)
    });
    w.opt(l.scroll, |w, (above, total)| {
        w.int(above);
        w.int(total)
    });
    w.0.into()
}
#[repr(C)]
pub struct AntHit {
    /// 0 celda, 1 cabecera (`card` y `col`), 2 separación (la celda más cercana).
    kind: u8,
    card: u32,
    line: i64,
    col: i64,
}
#[no_mangle]
pub extern "C" fn ant_term_hit(t: &Terminal, col: usize, y: i32) -> AntHit {
    let at = |kind, p: GridPoint| AntHit { kind, card: 0, line: p.line as i64, col: p.col as i64 };
    match t.hit(col, y) {
        Hit::Cell(p) => at(0, p),
        Hit::Header { card, col } => AntHit { kind: 1, card, line: 0, col: col as i64 },
        Hit::Gap(p) => at(2, p),
    }
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_screen_cell(t: &Terminal, col: usize, y: i32, x: *mut usize, row: *mut usize) {
    (*x, *row) = t.screen_cell(col, y)
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_cursor_at_end(t: &Terminal, x: *mut i32, y: *mut i32) {
    (*x, *y) = t.cursor_at_end()
}
#[no_mangle]
pub extern "C" fn ant_term_scroll_px(t: &mut Terminal, delta: i64) {
    t.scroll_px(delta)
}
#[no_mangle]
pub extern "C" fn ant_term_at_bottom(t: &Terminal) -> bool {
    t.at_bottom()
}
#[no_mangle]
pub extern "C" fn ant_term_should_follow(t: &Terminal) -> bool {
    t.should_follow()
}
#[no_mangle]
pub extern "C" fn ant_term_keep_view(t: &mut Terminal) {
    t.keep_view()
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_enable_cards(t: &mut Terminal, p: *const u8, n: usize) {
    t.enable_cards(text(p, n))
}
#[no_mangle]
pub extern "C" fn ant_term_set_cards_visible(t: &mut Terminal, on: bool) {
    t.set_cards_visible(on)
}
/// Sin valor si la tarjeta no lleva cabecera. Las celdas van como un bloque de `AntCell`.
#[no_mangle]
pub extern "C" fn ant_term_card_header(t: &Terminal, id: u32, buttons: bool) -> AntBuf {
    let Some(h) = t.card_header(id, buttons, Instant::now()) else { return None.into() };
    let mut w = Writer::default();
    // `Cell` es repr(C) y no tiene relleno.
    w.bytes(unsafe { std::slice::from_raw_parts(h.cells.as_ptr().cast(), std::mem::size_of_val(&h.cells[..])) });
    w.list(h.buttons.iter(), |w, b| {
        w.int(b.action as u8);
        w.int(b.from);
        w.int(b.to);
        w.bool(b.enabled)
    });
    w.0.into()
}
#[no_mangle]
pub extern "C" fn ant_term_card_text(t: &Terminal, id: u32, action: u8) -> AntBuf {
    const ACTIONS: [CardAction; 4] = [CardAction::CopyCommand, CardAction::CopyOutput, CardAction::Repeat, CardAction::CopyAll];
    t.card_text(id, ACTIONS[action as usize]).into()
}
#[no_mangle]
pub extern "C" fn ant_term_can_repeat(t: &Terminal, id: u32) -> bool {
    t.can_repeat(id)
}
#[no_mangle]
pub extern "C" fn ant_term_cards_active(t: &Terminal) -> bool {
    t.cards_active()
}
/// `from` y el resultado: -1 es «ninguna».
#[no_mangle]
pub extern "C" fn ant_term_step_card(t: &Terminal, from: i64, delta: isize) -> i64 {
    t.step_card(u32::try_from(from).ok(), delta).map_or(-1, i64::from)
}
#[no_mangle]
pub extern "C" fn ant_term_reveal_card(t: &mut Terminal, id: u32) {
    t.reveal_card(id)
}
/// Segundos hasta que cambie el tiempo de la tarjeta en marcha; -1 si no hay.
#[no_mangle]
pub extern "C" fn ant_term_next_tick(t: &Terminal) -> f64 {
    t.next_tick(Instant::now()).map_or(-1.0, |d| d.as_secs_f64())
}
#[no_mangle]
pub extern "C" fn ant_term_accessible_text(t: &Terminal) -> AntBuf {
    t.accessible_text().into_bytes().into()
}

type OnEvent = extern "C" fn(*mut c_void, u8, *const u8, usize);
fn deliver(e: Event, ctx: *mut c_void, f: OnEvent) {
    let (kind, s) = match e {
        Event::Title(s) => (0, s),
        Event::Bell => (1, String::new()),
        Event::Clipboard(s) => (2, s),
        Event::WorkingDirectory(s) => (3, s),
        Event::ColorsChanged => (4, String::new()),
    };
    f(ctx, kind, s.as_ptr(), s.len())
}
#[no_mangle]
pub extern "C" fn ant_term_events(t: &mut Terminal, ctx: *mut c_void, f: OnEvent) {
    t.take_events().into_iter().for_each(|e| deliver(e, ctx, f))
}

// --- Entrada

#[repr(C)]
pub struct AntKey {
    /// 0–13: teclas con nombre; 14: F`value`; 15: el escalar `value`.
    kind: u8,
    mods: u8,
    action: u8,
    value: u32,
    /// 0 si no hay.
    shifted: u32,
}
unsafe fn key_input(k: &AntKey, p: *const u8, n: usize) -> KeyInput {
    const NAMED: [Key; 14] = [
        Key::Enter, Key::Tab, Key::Backspace, Key::Escape, Key::Up, Key::Down, Key::Left, Key::Right, Key::Home, Key::End, Key::PageUp,
        Key::PageDown, Key::Insert, Key::Delete,
    ];
    let key = match k.kind {
        14 => Key::F(k.value as u8),
        15 => Key::Char(char::from_u32(k.value).unwrap_or('\u{FFFD}')),
        i => NAMED[i as usize],
    };
    KeyInput {
        key, mods: k.mods, text: text(p, n), shifted: char::from_u32(k.shifted).filter(|c| *c != '\0'),
        action: [KeyAction::Press, KeyAction::Repeat, KeyAction::Release][k.action as usize - 1],
    }
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_encode(t: &Terminal, k: &AntKey, p: *const u8, n: usize) -> AntBuf {
    t.encode(&key_input(k, p, n)).into()
}
#[no_mangle]
pub extern "C" fn ant_term_encode_mouse(t: &Terminal, kind: u8, button: u32, mods: u8, x: i64, y: i64, px: i64, py: i64) -> AntBuf {
    let u = |v: i64| v.max(0) as usize;
    let kind = [MouseKind::Press, MouseKind::Release, MouseKind::Motion][kind as usize];
    t.encode_mouse(kind, button, mods, (u(x), u(y)), (u(px), u(py))).into()
}
#[no_mangle]
pub unsafe extern "C" fn ant_term_encode_paste(t: &Terminal, p: *const u8, n: usize) -> AntBuf {
    t.encode_paste(&text(p, n)).into()
}

// --- Sesión: un proceso en un PTY

#[repr(C)]
pub struct AntHandler {
    ctx: *mut c_void,
    /// Llegan desde el hilo lector.
    output: extern "C" fn(*mut c_void),
    event: OnEvent,
    exit: extern "C" fn(*mut c_void, i32),
    /// Última llamada: suelta `ctx`.
    release: extern "C" fn(*mut c_void),
}
unsafe impl Send for AntHandler {}
impl SessionHandler for AntHandler {
    fn output(&self) {
        (self.output)(self.ctx)
    }
    fn event(&self, e: Event) {
        deliver(e, self.ctx, self.event)
    }
    fn exit(&self, code: i32) {
        (self.exit)(self.ctx, code)
    }
}
impl Drop for AntHandler {
    fn drop(&mut self) {
        (self.release)(self.ctx)
    }
}

/// Devuelve nulo y el `errno` si no se pudo crear el proceso.
#[no_mangle]
pub unsafe extern "C" fn ant_session_open(p: *const u8, n: usize, error: *mut i32) -> *const Session {
    let mut r = Reader(input(p, n));
    let o = SessionOptions {
        command: r.opt(|r| r.list(Reader::str)), directory: r.opt(Reader::str), environment: r.list(|r| (r.str(), r.str())).into_iter().collect(),
        cols: r.size(), rows: r.size(), scrollback: r.size(), cards: r.bool(),
    };
    match Session::open(o, |_| {}) {
        Ok(s) => Arc::into_raw(s),
        Err(e) => {
            *error = e.raw_os_error().unwrap_or(22); // EINVAL
            std::ptr::null()
        }
    }
}
unsafe fn arc(s: *const Session) -> ManuallyDrop<Arc<Session>> {
    ManuallyDrop::new(Arc::from_raw(s))
}
#[no_mangle]
pub unsafe extern "C" fn ant_session_run(s: *const Session, h: AntHandler) -> bool {
    arc(s).run(h).is_ok()
}
#[no_mangle]
pub unsafe extern "C" fn ant_session_free(s: *const Session) {
    drop(Arc::from_raw(s))
}
#[no_mangle]
pub extern "C" fn ant_session_pid(s: &Session) -> i32 {
    s.pid()
}

pub struct AntLock {
    _guard: MutexGuard<'static, Terminal>,
}
/// Reserva el terminal; hay que devolverlo con `ant_session_unlock` desde el mismo hilo.
#[no_mangle]
pub unsafe extern "C" fn ant_session_lock(s: *const Session, terminal: *mut *mut Terminal) -> *mut AntLock {
    let mut guard = (*s).lock();
    *terminal = &mut *guard;
    Box::into_raw(Box::new(AntLock { _guard: guard }))
}
#[no_mangle]
pub unsafe extern "C" fn ant_session_unlock(l: *mut AntLock) {
    drop(Box::from_raw(l))
}
#[no_mangle]
pub unsafe extern "C" fn ant_session_write(s: &Session, p: *const u8, n: usize) {
    s.write(input(p, n).to_vec())
}
#[no_mangle]
pub extern "C" fn ant_session_resize(s: &Session, cols: usize, rows: usize, cell_w: usize, cell_h: usize) {
    s.resize(cols, rows, (cell_w, cell_h))
}
#[no_mangle]
pub extern "C" fn ant_session_busy(s: &Session) -> bool {
    s.is_busy()
}
#[no_mangle]
pub extern "C" fn ant_session_directory(s: &Session) -> AntBuf {
    s.working_directory().into()
}
#[no_mangle]
pub extern "C" fn ant_session_foreground(s: &Session) -> AntBuf {
    s.foreground_name().into()
}
#[no_mangle]
pub unsafe extern "C" fn ant_session_terminate(s: *const Session) {
    arc(s).terminate()
}

// --- Configuración

fn write_theme(w: &mut Writer, t: &Theme) {
    w.int(t.colors.foreground);
    w.int(t.colors.background);
    w.opt(t.colors.cursor, Writer::int);
    w.list(t.colors.palette.iter(), |w, c| w.int(*c));
    w.int(t.selection_background);
    w.opt(t.selection_foreground, Writer::int);
    w.list(TabColor::ALL.iter(), |w, c| w.int(c.rgb(t)));
}
fn write_trigger(w: &mut Writer, k: &KeyTrigger) {
    w.int(k.mods);
    w.str(&k.key)
}
fn write_config(c: &Config) -> AntBuf {
    let mut w = Writer::default();
    w.str(&c.font_family);
    for v in [c.font_size, c.padding_x, c.padding_y, c.cell_height_adjust, c.background_opacity, c.unfocused_split_opacity, c.git_panel_width, c.tab_bar_width] {
        w.real(v)
    }
    for v in [c.cursor_style as usize, c.scrollback_lines, c.window_cols, c.window_rows] {
        w.int(v)
    }
    for v in [c.cursor_blink, c.copy_on_select, c.confirm_close, c.paste_protection, c.bold_is_bright, c.git_pull_requests, c.command_cards] {
        w.bool(v)
    }
    w.str(&c.option_as_alt);
    w.str(&c.git_panel);
    w.str(&c.tab_position);
    w.opt(c.command.as_ref(), |w, s| w.str(s));
    w.opt(c.working_directory.as_ref(), |w, s| w.str(s));
    w.list(c.keybinds.iter(), |w, (k, a)| {
        write_trigger(w, k);
        w.str(a)
    });
    w.list(c.errors.iter(), |w, e| w.str(e));
    write_theme(&mut w, &c.theme(false));
    write_theme(&mut w, &c.theme(true));
    w.0.into()
}
#[no_mangle]
pub extern "C" fn ant_config_load() -> AntBuf {
    write_config(&Config::load())
}
#[no_mangle]
pub unsafe extern "C" fn ant_config_parse(p: *const u8, n: usize) -> AntBuf {
    write_config(&Config::parse(&text(p, n)))
}
#[no_mangle]
pub extern "C" fn ant_config_path() -> AntBuf {
    Config::default_path().to_string_lossy().into_owned().into_bytes().into()
}
#[no_mangle]
pub unsafe extern "C" fn ant_config_unescape(p: *const u8, n: usize) -> AntBuf {
    config::unescape(&text(p, n)).into_bytes().into()
}
/// Clave, valor, plantilla y ruta. Devuelve el error, si lo hay.
#[no_mangle]
pub unsafe extern "C" fn ant_config_save(p: *const u8, n: usize) -> AntBuf {
    let mut r = Reader(input(p, n));
    let (key, value, template, path) = (r.str(), r.str(), r.str(), r.str());
    Config::save_value(path.as_ref(), &key, &value, &template).err().into()
}

// --- Pestañas

#[no_mangle]
pub unsafe extern "C" fn ant_tab_place(pinned: *const u8, n: usize, from: usize, to: usize) -> usize {
    let pinned: Vec<bool> = input(pinned, n).iter().map(|b| *b != 0).collect();
    tabs::place(&pinned, from, to)
}
#[no_mangle]
pub unsafe extern "C" fn ant_tab_name(p: *const u8, n: usize) -> AntBuf {
    tabs::clean_name(&text(p, n)).into()
}
/// `configured` vacío: sin carpeta configurada.
#[no_mangle]
pub unsafe extern "C" fn ant_tab_moved(p: *const u8, n: usize, configured: *const u8, m: usize) -> bool {
    tabs::moved(&text(p, n), Some(text(configured, m).as_ref()).filter(|d: &&str| !d.is_empty()))
}
#[no_mangle]
pub extern "C" fn ant_tab_colors() -> AntBuf {
    let mut w = Writer::default();
    w.list(TabColor::ALL.iter(), |w, c| {
        w.str(c.id());
        w.str(c.label())
    });
    w.0.into()
}
#[no_mangle]
pub extern "C" fn ant_tabs_load() -> AntBuf {
    let mut w = Writer::default();
    w.list(tabs::load(&tabs::state_path()).iter(), |w, t| {
        w.opt(t.name.as_ref(), |w, s| w.str(s));
        w.opt(t.color, |w, c| w.str(c.id()));
        w.opt(t.directory.as_ref(), |w, s| w.str(s))
    });
    w.0.into()
}
/// Devuelve el error, si lo hay.
#[no_mangle]
pub unsafe extern "C" fn ant_tabs_save(p: *const u8, n: usize) -> AntBuf {
    let list = Reader(input(p, n)).list(|r| SavedTab {
        name: r.opt(|r| r.str()),
        color: r.opt(|r| r.str()).and_then(|c| TabColor::parse(&c)),
        directory: r.opt(|r| r.str()),
    });
    tabs::save(&tabs::state_path(), &list).err().into()
}

#[no_mangle]
pub unsafe extern "C" fn ant_key_trigger(p: *const u8, n: usize) -> AntBuf {
    let mut w = Writer::default();
    w.opt(KeyTrigger::parse(&text(p, n)), |w, k| write_trigger(w, &k));
    w.0.into()
}
#[no_mangle]
pub extern "C" fn ant_luminance(c: u32) -> f64 {
    luminance(c)
}
#[no_mangle]
pub extern "C" fn ant_version() -> AntBuf {
    VERSION.as_bytes().to_vec().into()
}
