//! Un panel: sesión, dibujo y entrada.
use crate::draw::{self, rect, rgba, CursorKind, FontSet, RowKey, Style};
use crate::ui;
use antterm_core::config::unescape;
use antterm_core::input::{ALT, CMD, CTRL, SHIFT};
use antterm_core::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, prelude::*};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod cards;

pub enum ViewEvent {
    Action(String),
    Changed,
    Focused,
    Exited,
}
type Hook = Rc<dyn Fn(&TerminalView, ViewEvent)>;

thread_local! {
    /// Los avisos llegan de otros hilos, que solo conocen el identificador del panel.
    static VIEWS: RefCell<HashMap<u64, glib::WeakRef<TerminalView>>> = RefCell::default();
}
fn on_main(id: u64, f: impl FnOnce(&TerminalView) + Send + 'static) {
    glib::MainContext::default().invoke(move || {
        if let Some(v) = VIEWS.with_borrow(|m| m.get(&id).and_then(|w| w.upgrade())) {
            f(&v)
        }
    })
}
struct Handler {
    id: u64,
    queued: Arc<AtomicBool>,
}
impl SessionHandler for Handler {
    fn output(&self) {
        if !self.queued.swap(true, Ordering::AcqRel) {
            on_main(self.id, |v| {
                v.imp().queued.store(false, Ordering::Release);
                v.queue_draw();
                v.note_change()
            })
        }
    }
    fn event(&self, e: Event) {
        on_main(self.id, move |v| v.handle(e))
    }
    fn exit(&self, code: i32) {
        on_main(self.id, move |v| v.exited(code))
    }
}

/// Fila ya dibujada. Se guarda por su línea absoluta: al desplazarse, solo cambia de sitio.
struct Row {
    key: RowKey,
    node: Option<gsk::RenderNode>,
    dirty: bool,
}
/// Lo que enseña el último fotograma.
struct Shown {
    view: Layout,
    cards: Vec<cards::Spot>,
    /// Alto de la rejilla en píxeles físicos.
    area: i32,
}
/// Espera tras el último movimiento: puede venir la inercia, u otro paso de un ratón que no avisa de que termina.
pub const SETTLE: Duration = Duration::from_millis(200);
/// Dos clics más separados no cuentan como doble clic.
pub const CLICKS: Duration = Duration::from_millis(400);

#[derive(Clone, Copy)]
struct Drag {
    anchor: GridPoint,
    origin: (f64, f64),
    unit: u32,
}

pub struct SearchBar {
    root: gtk::Box,
    pub entry: gtk::SearchEntry,
    label: gtk::Label,
}

#[derive(Default)]
pub struct ViewImp {
    id: Cell<u64>,
    session: OnceCell<Arc<Session>>,
    queued: Arc<AtomicBool>,
    hook: RefCell<Option<Hook>>,
    config: RefCell<Rc<Config>>,
    theme: RefCell<Option<Theme>>,
    font: RefCell<Option<Rc<FontSet>>>,
    font_size: Cell<f64>,
    rows: RefCell<HashMap<usize, Row>>,
    shown: RefCell<Option<Shown>>,
    style: RefCell<Option<Style>>,
    grid: Cell<(usize, usize)>,
    pub title: RefCell<String>,
    pub exited: Cell<bool>,
    pub failed_to_start: Cell<bool>,
    started: Cell<Option<Instant>>,
    siblings: Cell<bool>,
    changing: Cell<bool>,
    blink: RefCell<Option<glib::SourceId>>,
    blink_on: Cell<bool>,
    focus_reported: Cell<bool>,
    last_bell: Cell<Option<Instant>>,
    // Entrada
    im: OnceCell<gtk::IMMulticontext>,
    /// Compone lo que `im` deja pasar: el de Wayland de algunas versiones de GTK no resuelve las teclas muertas.
    compose: OnceCell<gtk::IMContextSimple>,
    preedit: RefCell<String>,
    im_area: Cell<Option<(i32, i32)>>,
    in_key: Cell<bool>,
    typed: RefCell<String>,
    pressed: RefCell<HashSet<u32>>,
    button: Cell<Option<u32>>,
    last_cell: Cell<Option<(usize, usize)>>,
    pointer: Cell<(f64, f64)>,
    drag: Cell<Option<Drag>>,
    last_click: Cell<Option<(Instant, (f64, f64), u32)>>,
    autoscroll: RefCell<Option<glib::SourceId>>,
    line_rest: Cell<f64>,
    pixel_rest: Cell<f64>,
    settle: RefCell<Option<glib::SourceId>>,
    glide: RefCell<Option<gtk::TickCallbackId>>,
    hover: Cell<u16>,
    cards: cards::Cards,
    // Búsqueda
    overlay: glib::WeakRef<gtk::Overlay>,
    search: RefCell<Option<SearchBar>>,
    matches: RefCell<Vec<SearchMatch>>,
    match_index: Cell<usize>,
}

#[glib::object_subclass]
impl ObjectSubclass for ViewImp {
    const NAME: &'static str = "AntTerminalView";
    type Type = TerminalView;
    type ParentType = gtk::Widget;
}
impl ObjectImpl for ViewImp {
    fn dispose(&self) {
        self.obj().shutdown();
        while let Some(c) = self.obj().first_child() {
            c.unparent()
        }
    }
}
impl WidgetImpl for ViewImp {
    fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
        let min = if o == gtk::Orientation::Horizontal { 60 } else { 30 };
        (min, min, -1, -1)
    }
    fn size_allocate(&self, w: i32, h: i32, _: i32) {
        self.obj().relayout(w, h);
        let mut c = self.obj().first_child();
        while let Some(p) = c {
            if let Some(p) = p.downcast_ref::<gtk::Popover>() {
                p.present()
            }
            c = p.next_sibling()
        }
    }
    fn snapshot(&self, snap: &gtk::Snapshot) {
        self.obj().draw(snap, self.obj().pixel_shift())
    }
}

glib::wrapper! {
    pub struct TerminalView(ObjectSubclass<ViewImp>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn mods_of(s: gdk::ModifierType) -> u8 {
    let bit = |m, b| if s.contains(m) { b } else { 0 };
    bit(gdk::ModifierType::SHIFT_MASK, SHIFT) | bit(gdk::ModifierType::ALT_MASK, ALT) | bit(gdk::ModifierType::CONTROL_MASK, CTRL) | bit(gdk::ModifierType::SUPER_MASK, CMD)
}
fn special(k: gdk::Key) -> Option<Key> {
    use gdk::Key as G;
    Some(match k {
        G::Return | G::KP_Enter | G::ISO_Enter => Key::Enter,
        G::Tab | G::ISO_Left_Tab | G::KP_Tab => Key::Tab,
        G::BackSpace => Key::Backspace,
        G::Escape => Key::Escape,
        G::Up | G::KP_Up => Key::Up,
        G::Down | G::KP_Down => Key::Down,
        G::Left | G::KP_Left => Key::Left,
        G::Right | G::KP_Right => Key::Right,
        G::Home | G::KP_Home => Key::Home,
        G::End | G::KP_End => Key::End,
        G::Page_Up | G::KP_Page_Up => Key::PageUp,
        G::Page_Down | G::KP_Page_Down => Key::PageDown,
        G::Insert | G::KP_Insert => Key::Insert,
        G::Delete | G::KP_Delete => Key::Delete,
        _ => return k.name().and_then(|n| n.strip_prefix('F')?.parse().ok()).filter(|n| (1..=20).contains(n)).map(Key::F),
    })
}
fn key_name(k: Key) -> String {
    match k {
        Key::F(n) => format!("f{n}"),
        Key::Char(' ') => "space".into(),
        Key::Char(c) => c.to_lowercase().collect(),
        k => format!("{k:?}").to_lowercase(),
    }
}
/// Busca el atajo por la tecla base o por el carácter que produce Mayús («+» en muchos teclados).
pub fn shortcut(c: &Config, key: Key, mods: u8, shifted: Option<char>) -> Option<String> {
    let find = |m, k: &str| c.keybinds.get(&KeyTrigger::new(m, k)).cloned();
    find(mods, &key_name(key)).or_else(|| {
        let s = shifted.filter(|s| matches!(key, Key::Char(_)) && mods & SHIFT != 0 && mods != SHIFT && !s.is_alphabetic())?;
        find(mods & !SHIFT, &s.to_string())
    })
}

impl TerminalView {
    pub fn new(config: Rc<Config>, directory: Option<String>, font_size: Option<f64>, command: Option<Vec<String>>) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let v: Self = glib::Object::builder().property("focusable", true).property("hexpand", true).property("vexpand", true).build();
        let i = v.imp();
        i.id.set(NEXT.fetch_add(1, Ordering::Relaxed));
        VIEWS.with_borrow_mut(|m| m.insert(i.id.get(), v.downgrade()));
        i.font_size.set(font_size.unwrap_or(config.font_size));
        i.grid.set((config.window_cols, config.window_rows));
        i.started.set(Some(Instant::now()));
        i.blink_on.set(true);
        let theme = config.theme(ui::is_dark());
        let command = command.or_else(|| config.command.as_ref().map(|c| vec!["/bin/sh".into(), "-c".into(), format!("exec {c}")]));
        let o = SessionOptions {
            command, directory: directory.or_else(|| config.working_directory.clone()), cols: config.window_cols, rows: config.window_rows,
            scrollback: config.scrollback_lines, cards: config.command_cards, ..Default::default()
        };
        let (colors, shape, blink, cards) = (theme.colors.clone(), config.cursor_style, config.cursor_blink, config.command_cards);
        let session = Session::start(o, Handler { id: i.id.get(), queued: i.queued.clone() }, move |t| {
            t.set_base_colors(colors);
            t.set_default_cursor(shape, blink);
            t.set_cards_visible(cards)
        })?;
        let _ = i.session.set(session);
        i.theme.replace(Some(theme));
        i.config.replace(config);
        v.update_font();
        v.set_cursor_from_name(Some("text"));
        v.update_property(&[gtk::accessible::Property::Label("Terminal")]);
        v.connect_input();
        Ok(v)
    }
    pub fn id(&self) -> u64 {
        self.imp().id.get()
    }
    pub fn session(&self) -> &Arc<Session> {
        self.imp().session.get().unwrap()
    }
    pub fn config(&self) -> Rc<Config> {
        self.imp().config.borrow().clone()
    }
    pub fn font_size(&self) -> f64 {
        self.imp().font_size.get()
    }
    pub fn background(&self) -> u32 {
        self.session().with(|t| t.colors().background)
    }
    pub fn grid(&self) -> (usize, usize) {
        self.imp().grid.get()
    }
    pub fn set_hook(&self, f: impl Fn(&TerminalView, ViewEvent) + 'static) {
        self.imp().hook.replace(Some(Rc::new(f)));
    }
    fn emit(&self, e: ViewEvent) {
        let h = self.imp().hook.borrow().clone();
        if let Some(h) = h {
            h(self, e)
        }
    }
    pub fn set_overlay(&self, o: &gtk::Overlay) {
        self.imp().overlay.set(Some(o))
    }
    /// Con varios paneles, los que no tienen el foco se atenúan.
    pub fn set_siblings(&self, s: bool) {
        self.imp().siblings.set(s);
        self.queue_draw()
    }
    /// Deja de usar la vista: cierra el proceso.
    pub fn shutdown(&self) {
        let i = self.imp();
        i.hook.replace(None);
        for s in [i.blink.take(), i.autoscroll.take()].into_iter().flatten() {
            s.remove()
        }
        self.stop_glide();
        self.stop_settle();
        self.stop_tick();
        // Entre los dos se retienen, y con la vista, todo su historial.
        if let Some(im) = i.im.get() {
            im.set_client_widget(gtk::Widget::NONE)
        }
        VIEWS.with_borrow_mut(|m| m.remove(&i.id.get()));
        if let Some(s) = i.session.get() {
            if !i.exited.get() {
                s.terminate()
            }
        }
    }

    // --- Geometría

    fn device_scale(&self) -> f64 {
        self.native().and_then(|n| n.surface()).map_or(self.scale_factor() as f64, |s| s.scale())
    }
    pub fn font(&self) -> Rc<FontSet> {
        self.imp().font.borrow().clone().unwrap()
    }
    pub fn font_is_fixed(&self) -> bool {
        self.font().is_fixed()
    }
    fn update_font(&self) {
        let (i, c) = (self.imp(), self.config());
        let f = FontSet::new(self.create_pango_context(), &c.font_family, i.font_size.get(), self.device_scale(), c.cell_height_adjust);
        self.session().with(|t| t.set_metrics(cards::metrics(&f)));
        i.font.replace(Some(Rc::new(f)));
        i.rows.borrow_mut().clear();
        self.forget_headers();
        i.shown.replace(None);
    }
    /// Márgenes en píxeles físicos.
    fn pad(&self) -> (i32, i32) {
        let (c, s) = (self.config(), self.font().scale);
        ((c.padding_x * s).round() as i32, (c.padding_y * s).round() as i32)
    }
    /// Tamaño necesario para una rejilla, en unidades lógicas.
    pub fn content_size(&self, cols: usize, rows: usize) -> (i32, i32) {
        let ((w, h), c) = (self.font().cell(), self.config());
        ((cols as f64 * w + 2.0 * c.padding_x).ceil() as i32, (rows as f64 * h + 2.0 * c.padding_y).ceil() as i32)
    }
    fn relayout(&self, w: i32, h: i32) {
        if w < 2 || h < 2 {
            return;
        }
        if (self.device_scale() - self.font().scale).abs() > 0.001 {
            self.update_font()
        }
        let (f, c, i) = (self.font(), self.config(), self.imp());
        let fit = |total: i32, pad: f64, cell: f64| ((total as f64 - 2.0 * pad) / cell + 1e-6).max(0.0) as usize;
        let (cw, ch) = f.cell();
        let grid = (fit(w, c.padding_x, cw).max(2), fit(h, c.padding_y, ch).max(1));
        if grid != i.grid.get() {
            i.grid.set(grid);
            i.matches.borrow_mut().clear()
        }
        let px = (f.cw as usize, f.ch as usize);
        if self.session().with(|t| (t.cols(), t.rows()) != grid || t.cell_pixels != px) {
            self.session().resize(grid.0, grid.1, px)
        }
        self.queue_draw()
    }

    pub fn apply(&self, c: Rc<Config>) {
        let i = self.imp();
        if c.font_size != i.config.borrow().font_size {
            i.font_size.set(c.font_size)
        }
        let theme = c.theme(ui::is_dark());
        self.session().with(|t| {
            t.set_base_colors(theme.colors.clone());
            t.set_default_cursor(c.cursor_style, c.cursor_blink);
            t.set_cards_visible(c.command_cards)
        });
        if !c.command_cards {
            self.forget_description()
        }
        i.theme.replace(Some(theme));
        i.config.replace(c);
        self.update_font();
        self.relayout(self.width(), self.height());
        self.restart_blink();
        self.emit(ViewEvent::Changed)
    }
    /// Cambio claro/oscuro del escritorio.
    pub fn appearance_changed(&self) {
        self.apply(self.config());
        let r = self.session().with(|t| {
            if t.modes().color_scheme_reports {
                t.report_color_scheme()
            }
            t.take_responses()
        });
        self.session().write(r)
    }

    // --- Dibujo

    /// Lo que hay que correr un dibujo, menos de un píxel físico, para que empiece en uno: con escalas fraccionarias, el panel
    /// puede empezar entre dos y una línea fina saldría borrosa.
    fn pixel_shift(&self) -> (f64, f64) {
        let Some(n) = self.native() else { return (0.0, 0.0) };
        let Some(p) = self.compute_point(&n, &graphene::Point::zero()) else { return (0.0, 0.0) };
        let (s, (x, y)) = (self.font().scale, n.surface_transform());
        let shift = |v: f64| ((v * s).round() - v * s) / s;
        (shift(p.x() as f64 + x), shift(p.y() as f64 + y))
    }
    /// `shift`: lo que se corren los marcos de las tarjetas.
    pub fn draw(&self, snap: &gtk::Snapshot, shift: (f64, f64)) {
        let i = self.imp();
        if (self.device_scale() - self.font().scale).abs() > 0.001 {
            let v = self.clone();
            glib::idle_add_local_once(move || v.relayout(v.width(), v.height()));
        }
        let (font, config) = (self.font(), self.config());
        let theme = i.theme.borrow().clone().unwrap();
        let focused = self.is_active();
        let (mut rows, mut style, mut shown) = (i.rows.borrow_mut(), i.style.borrow_mut(), i.shown.borrow_mut());
        let preedit = i.preedit.borrow().clone();
        let (mut hold, mut tick, mut done) = (false, None, None);
        // Con el cerrojo solo se calcula la disposición y se copian las filas que cambiaron.
        self.session().with(|t| {
            // Salida sincronizada (modo 2026): se mantiene el fotograma anterior, como máximo un segundo.
            if t.modes().sync_output && t.sync_started().is_some_and(|s| s.elapsed().as_secs() < 1) && shown.as_ref().is_some_and(|s| s.area == t.rows() as i32 * font.ch) {
                hold = true;
                return;
            }
            self.update_cards(t);
            let c = t.colors();
            let (fg, bg) = if t.modes().reverse_video { (c.background, c.foreground) } else { (c.foreground, c.background) };
            let new = Style {
                colors: c.clone(), fg, bg, selection: (theme.selection_background, theme.selection_foreground),
                bold_is_bright: config.bold_is_bright, hover: i.hover.get(),
            };
            if style.as_ref() != Some(&new) {
                *style = Some(new);
                rows.clear();
                self.forget_headers()
            }
            let (view, screen) = (t.layout(), t.first_abs() + t.scrollback_count());
            let hit = i.matches.borrow().get(i.match_index.get()).map(|m| Selection::new(m.start, m.end));
            let cursor = view.cursor.filter(|_| t.modes().cursor_visible && preedit.is_empty() && (i.blink_on.get() || !focused))
                .map(|c| (c.0 as usize, if focused { CursorKind::Shape(t.cursor_style().0) } else { CursorKind::Hollow }));
            for r in &view.rows {
                let Some(line) = t.line(r.line) else { continue };
                let columns = |s: Option<Selection>| {
                    let (a, b) = t.selected_columns(&s?, r.line)?;
                    Some((a.saturating_sub(r.from), b.checked_sub(r.from)?))
                };
                let (selection, hit, cols) = (columns(t.selection), columns(hit), r.to.saturating_sub(r.from));
                let cursor = cursor.filter(|_| r.line == screen + t.cursor_y());
                let cells = &line.cells[r.from.min(line.cells.len())..];
                let cells = &cells[..cols.min(cells.len())];
                let row = rows.entry(r.line).or_insert_with(|| Row { key: RowKey::default(), node: None, dirty: true });
                let k = &mut row.key;
                if k.cells != cells || (k.cols, k.selection, k.hit, k.cursor) != (cols, selection, hit, cursor) {
                    k.cells.clear();
                    k.cells.extend_from_slice(cells);
                    (k.cols, k.selection, k.hit, k.cursor) = (cols, selection, hit, cursor);
                    row.dirty = true
                }
            }
            // Se guarda como mucho una pantalla de más por cada lado.
            if let (Some(a), Some(b)) = (view.rows.first(), view.rows.last()) {
                let near = a.line.saturating_sub(t.rows()).max(t.first_abs())..=b.line + t.rows();
                rows.retain(|l, _| near.contains(l))
            }
            // Si se está leyendo el historial, donde quedará el cursor al volver abajo.
            i.im_area.set(Some(view.cursor.unwrap_or_else(|| t.cursor_at_end())));
            let now = Instant::now();
            let cards = self.card_spots(t, &view, style.as_ref().unwrap(), now);
            (tick, done) = (t.next_tick(now), self.last_done(t));
            *shown = Some(Shown { view, cards, area: t.rows() as i32 * font.ch })
        });
        if hold {
            let v = self.downgrade();
            glib::timeout_add_local_once(Duration::from_millis(20), move || v.upgrade().iter().for_each(|v| v.queue_draw()));
        } else {
            self.after_draw(tick, done)
        }
        let (Some(style), Some(Shown { view, cards, area })) = (style.as_ref(), shown.as_ref()) else { return };
        let (w, h) = (self.width() as f64, self.height() as f64);
        let (cw, ch) = font.cell();
        let cols = i.grid.get().0;
        let unit = |v: i32| v as f64 / font.scale;
        let (px, py) = (unit(self.pad().0), unit(self.pad().1));
        // Dónde deben salir las sugerencias del método de entrada.
        if let (true, Some((x, y)), Some(im)) = (focused, i.im_area.take(), i.im.get()) {
            im.set_cursor_location(&gdk::Rectangle::new((px + x as f64 * cw) as i32, (py + unit(y)) as i32, cw as i32, ch as i32))
        }
        snap.push_clip(&rect(0.0, 0.0, w, h));
        snap.append_color(&rgba(style.bg, config.background_opacity as f32), &rect(0.0, 0.0, w, h));
        snap.save();
        snap.translate(&graphene::Point::new(shift.0 as f32, shift.1 as f32));
        self.draw_frames(snap, cards, *area);
        snap.restore();
        // Solo se recorta el borde que corta una fila o una cabecera: en los demás, un glifo puede sobresalir un poco de su celda.
        let texts = || view.rows.iter().map(|r| r.y).chain(cards.iter().filter_map(|c| c.text));
        let (cut_top, cut_bottom) = (texts().any(|y| y < 0), texts().any(|y| y + font.ch > *area));
        let (top, bottom) = (if cut_top { py } else { 0.0 }, if cut_bottom { py + unit(*area) } else { h });
        if cut_top || cut_bottom {
            snap.push_clip(&rect(0.0, top, w, bottom - top))
        }
        for spot in &view.rows {
            let Some(r) = rows.get_mut(&spot.line) else { continue };
            if std::mem::take(&mut r.dirty) {
                r.node = draw::row(&font, &r.key, style)
            }
            cards::append(snap, &r.node, px, py + unit(spot.y))
        }
        self.draw_headers(snap, cards, style);
        if cut_top || cut_bottom {
            snap.pop()
        }
        // Texto en composición (teclas muertas, métodos de entrada).
        if let (false, Some((x, y))) = (preedit.is_empty(), view.cursor) {
            let mut t = Terminal::new(cols.max(2), 1, 0);
            t.feed(preedit.as_bytes());
            let n = t.cursor_x().max(1);
            let mut cells = t.line(0).unwrap().cells[..n].to_vec();
            cells.iter_mut().for_each(|c| c.set_underline(1));
            snap.save();
            snap.translate(&graphene::Point::new((px + (x as usize).min(cols - n.min(cols)) as f64 * cw) as f32, (py + unit(y)) as f32));
            snap.append_color(&rgba(style.bg, 1.0), &rect(0.0, 0.0, n as f64 * cw, ch));
            if let Some(node) = draw::row(&font, &RowKey { cells, cols: n, ..Default::default() }, style) {
                snap.append_node(node)
            }
            snap.restore()
        }
        // Posición en el historial.
        if let Some((above, total)) = view.scroll {
            let (visible, area) = (*area as f64, unit(*area));
            let len = (area * visible / total as f64).max(ch);
            let y = py + (area - len) * above as f64 / (total as f64 - visible).max(1.0);
            snap.append_color(&rgba(style.fg, 0.45), &rect(self.mark_x(cards, w), y, 5.0, len))
        }
        if i.siblings.get() && !self.is_focus() && i.search.borrow().is_none() {
            snap.append_color(&rgba(style.bg, (1.0 - config.unfocused_split_opacity) as f32), &rect(0.0, 0.0, w, h))
        }
        snap.pop();
    }

    /// Olvida las filas dibujadas y dice cuántas había (prueba interna).
    pub fn forget_rows(&self) -> usize {
        self.forget_headers();
        std::mem::take(&mut *self.imp().rows.borrow_mut()).len()
    }

    /// Avisa (con freno) de que el título, el directorio o los archivos pueden haber cambiado.
    fn note_change(&self) {
        if self.imp().changing.replace(true) {
            return;
        }
        let v = self.downgrade();
        glib::timeout_add_local_once(Duration::from_millis(400), move || {
            if let Some(v) = v.upgrade() {
                v.imp().changing.set(false);
                v.emit(ViewEvent::Changed)
            }
        });
    }

    // --- Foco y parpadeo

    fn is_active(&self) -> bool {
        self.is_focus() && self.root().and_downcast::<gtk::Window>().is_some_and(|w| w.is_active())
    }
    pub fn focus_changed(&self) {
        let (i, f) = (self.imp(), self.is_active());
        self.restart_blink();
        self.queue_draw();
        if i.focus_reported.replace(f) == f {
            return;
        }
        if let Some(im) = i.im.get() {
            if f {
                im.focus_in()
            } else {
                im.focus_out();
                i.pressed.borrow_mut().clear();
                i.cards.kept_key.set(None)
            }
        }
        if self.session().with(|t| t.modes().focus_events) {
            self.session().write(if f { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() })
        }
    }
    fn restart_blink(&self) {
        let i = self.imp();
        i.blink_on.set(true);
        if let Some(s) = i.blink.take() {
            s.remove()
        }
        if !self.is_active() {
            return;
        }
        let v = self.downgrade();
        let id = glib::timeout_add_local(Duration::from_millis(600), move || {
            let Some(v) = v.upgrade() else { return glib::ControlFlow::Break };
            let blinks = v.session().with(|t| t.cursor_style().1 && t.modes().cursor_visible);
            let i = v.imp();
            if blinks || !i.blink_on.get() {
                i.blink_on.set(!i.blink_on.get());
                v.queue_draw()
            }
            glib::ControlFlow::Continue
        });
        i.blink.replace(Some(id));
    }

    // --- Avisos de la sesión

    fn handle(&self, e: Event) {
        let i = self.imp();
        match e {
            Event::Title(t) => {
                i.title.replace(t);
                self.emit(ViewEvent::Changed)
            }
            Event::Bell => {
                if i.last_bell.get().is_none_or(|t| t.elapsed() > Duration::from_millis(200)) {
                    i.last_bell.set(Some(Instant::now()));
                    self.display().beep()
                }
            }
            Event::Clipboard(s) => self.clipboard().set_text(&s),
            Event::ColorsChanged => {
                self.emit(ViewEvent::Changed);
                self.queue_draw()
            }
            Event::WorkingDirectory(_) => {} // se consulta al sistema, sin depender del shell
        }
    }
    fn exited(&self, code: i32) {
        let i = self.imp();
        i.exited.set(true);
        // Un fallo inmediato (p. ej. un comando inexistente) se deja a la vista.
        if code != 0 && i.started.get().is_some_and(|t| t.elapsed() < Duration::from_millis(1500)) {
            i.failed_to_start.set(true);
            let m = format!("\r\n\x1b[0;33m[El proceso terminó con código {code}. Pulsa una tecla para cerrar.]\x1b[0m");
            self.session().with(|t| t.feed(m.as_bytes()));
            self.queue_draw()
        } else {
            self.emit(ViewEvent::Exited)
        }
    }

    // --- Teclado

    fn connect_input(&self) {
        let i = self.imp();
        // `compose` va sin `set_client_widget`: no lo necesita.
        let (im, compose) = (gtk::IMMulticontext::new(), gtk::IMContextSimple::new());
        im.set_client_widget(Some(self));
        for im in [im.upcast_ref::<gtk::IMContext>(), compose.upcast_ref()] {
            im.connect_commit(glib::clone!(#[weak(rename_to = v)] self, move |_, s| {
                let i = v.imp();
                i.preedit.borrow_mut().clear();
                if i.in_key.get() { i.typed.borrow_mut().push_str(s) } else { v.send_text(s) }
            }));
            im.connect_preedit_changed(glib::clone!(#[weak(rename_to = v)] self, move |im| {
                let text: String = im.preedit_string().0.into();
                // Solo se ve al final, donde se escribe.
                if !text.is_empty() {
                    v.deselect();
                    v.session().with(|t| t.scroll_to_bottom())
                }
                v.imp().preedit.replace(text);
                v.queue_draw()
            }));
            im.connect_preedit_end(glib::clone!(#[weak(rename_to = v)] self, move |_| {
                v.imp().preedit.borrow_mut().clear();
                v.queue_draw()
            }));
        }
        let _ = i.im.set(im);
        let _ = i.compose.set(compose);

        let k = gtk::EventControllerKey::new();
        k.connect_key_pressed(glib::clone!(#[weak(rename_to = v)] self, #[upgrade_or] glib::Propagation::Proceed, move |c, key, _, _| {
            match c.current_event().and_then(|e| e.downcast::<gdk::KeyEvent>().ok()) {
                Some(e) if !e.is_modifier() => v.key_down(key, &e),
                _ => glib::Propagation::Proceed,
            }
        }));
        k.connect_key_released(glib::clone!(#[weak(rename_to = v)] self, move |c, key, code, state| {
            v.imp().pressed.borrow_mut().remove(&code);
            if v.imp().cards.kept_key.get() == Some(code) {
                return v.imp().cards.kept_key.set(None);
            }
            let Some(e) = c.current_event().and_then(|e| e.downcast::<gdk::KeyEvent>().ok()) else { return };
            if e.is_modifier() || v.imp().exited.get() || v.session().with(|t| t.kitty_flags() & 2 == 0) {
                return;
            }
            if let Some((key, shifted)) = v.translate(key, code, e.layout()) {
                v.session().send(&KeyInput { key, mods: mods_of(state), text: String::new(), shifted, action: KeyAction::Release })
            }
        }));
        k.connect_modifiers(glib::clone!(#[weak(rename_to = v)] self, #[upgrade_or] glib::Propagation::Proceed, move |_, s| {
            v.pointer_stays(s);
            glib::Propagation::Proceed
        }));
        self.add_controller(k);

        let f = gtk::EventControllerFocus::new();
        f.connect_enter(glib::clone!(#[weak(rename_to = v)] self, move |_| {
            v.focus_changed();
            // Si el foco viene de otro campo de la ventana, como el buscador, `is_focus` aún dice que no.
            glib::idle_add_local_full(glib::Priority::DEFAULT, glib::clone!(#[weak] v, #[upgrade_or] glib::ControlFlow::Break, move || {
                v.focus_changed();
                glib::ControlFlow::Break
            }));
            v.emit(ViewEvent::Focused)
        }));
        f.connect_leave(glib::clone!(#[weak(rename_to = v)] self, move |_| v.focus_changed()));
        self.add_controller(f);

        let d = gtk::GestureDrag::builder().button(0).build();
        d.connect_drag_begin(glib::clone!(#[weak(rename_to = v)] self, move |g, x, y| v.mouse_down(g.current_button(), (x, y), g.current_event_state())));
        d.connect_drag_update(glib::clone!(#[weak(rename_to = v)] self, move |g, dx, dy| {
            let (x, y) = g.start_point().unwrap_or_default();
            v.mouse_dragged((x + dx, y + dy), g.current_event_state())
        }));
        d.connect_drag_end(glib::clone!(#[weak(rename_to = v)] self, move |g, _, _| v.mouse_up(g.current_event_state())));
        self.add_controller(d);

        let m = gtk::EventControllerMotion::new();
        // Al abrir una ventana o cerrar un menú, el ratón puede estar ya encima.
        m.connect_enter(glib::clone!(#[weak(rename_to = v)] self, move |c, x, y| v.pointer_moved(Some((x, y)), c.current_event_state())));
        m.connect_motion(glib::clone!(#[weak(rename_to = v)] self, move |c, x, y| {
            let s = c.current_event_state();
            v.imp().pointer.set((x, y));
            v.pointer_moved(Some((x, y)), s);
            if v.imp().button.get().is_none() && v.imp().drag.get().is_none() && !s.contains(gdk::ModifierType::CONTROL_MASK) {
                v.report(MouseKind::Motion, 3, (x, y), s);
            }
        }));
        m.connect_leave(glib::clone!(#[weak(rename_to = v)] self, move |c| v.pointer_moved(None, c.current_event_state())));
        self.add_controller(m);

        let s = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::KINETIC);
        s.connect_scroll(glib::clone!(#[weak(rename_to = v)] self, #[upgrade_or] glib::Propagation::Proceed, move |c, _, dy| {
            v.scroll(dy, c.unit(), c.current_event_state());
            if c.unit() == gdk::ScrollUnit::Surface && !tells_end(source(c)) {
                v.follow_soon(SETTLE)
            }
            glib::Propagation::Stop
        }));
        s.connect_scroll_begin(glib::clone!(#[weak(rename_to = v)] self, move |c| {
            v.stop_glide();
            // Con los dedos apoyados no vuelve: se mira al levantarlos.
            if tells_end(source(c)) {
                v.stop_settle()
            }
        }));
        s.connect_scroll_end(glib::clone!(#[weak(rename_to = v)] self, move |_| v.follow_soon(SETTLE)));
        s.connect_decelerate(glib::clone!(#[weak(rename_to = v)] self, move |_, _, speed| v.glide(speed)));
        self.add_controller(s);

        let drop = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
        drop.set_types(&[gdk::FileList::static_type(), String::static_type()]);
        drop.connect_drop(glib::clone!(#[weak(rename_to = v)] self, #[upgrade_or] false, move |_, value, _, _| {
            if let Ok(l) = value.get::<gdk::FileList>() { v.paste(&(quote_files(&l) + " ")) } else if let Ok(s) = value.get::<String>() { v.paste(&s) } else { return false }
            v.grab_focus();
            true
        }));
        self.add_controller(drop);
    }

    /// Tecla sin modificadores y el carácter que daría con Mayús, según la distribución activa.
    fn translate(&self, keyval: gdk::Key, code: u32, layout: u32) -> Option<(Key, Option<char>)> {
        if let Some(k) = special(keyval) {
            return Some((k, None));
        }
        let map = self.display().map_keycode(code).unwrap_or_default();
        let at = |group: Option<i32>, level| {
            map.iter().find(|(k, _)| group.is_none_or(|g| k.group() == g) && k.level() == level).and_then(|(_, v)| v.to_unicode())
        };
        let group = Some(layout as i32);
        let mut base = at(group, 0).or_else(|| at(None, 0));
        // En distribuciones no latinas, los atajos usan la letra latina de la misma tecla.
        if base.is_some_and(|c| c.is_alphabetic() && !c.is_ascii()) {
            base = map.iter().filter(|(k, _)| k.level() == 0).filter_map(|(_, v)| v.to_unicode()).find(|c| c.is_ascii_alphabetic()).or(base)
        }
        // El teclado numérico depende de Bloq Num, no de Mayús.
        if keyval.name().is_some_and(|n| n.starts_with("KP_")) {
            base = keyval.to_unicode()
        }
        let base = base.or_else(|| keyval.to_unicode()).filter(|c| !c.is_control())?;
        Some((Key::Char(base), at(group, 1)))
    }

    fn key_down(&self, keyval: gdk::Key, e: &gdk::KeyEvent) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        let i = self.imp();
        if i.exited.get() {
            self.emit(ViewEvent::Exited);
            return Stop;
        }
        let (code, m) = (e.keycode(), mods_of(e.modifier_state()));
        let translated = self.translate(keyval, code, e.layout());
        // Los atajos de las tarjetas solo lo son donde las hay: en la vista clásica o con vim, la tecla es del programa.
        let ours = |a: &String| !matches!(a.as_str(), "previous_command" | "next_command") || self.session().with(|t| t.cards_active());
        if let Some(a) = translated.and_then(|(k, s)| shortcut(&self.config(), k, m, s)).filter(ours) {
            self.emit(ViewEvent::Action(a));
            return Stop;
        }
        if i.cards.kept_key.get() == Some(code) {
            return Stop;
        }
        self.restart_blink();
        self.hide_buttons();
        let had_preedit = !i.preedit.borrow().is_empty();
        if let (Some((Key::Escape, _)), 0, false, Some(id)) = (translated, m, had_preedit, self.selected_card()) {
            self.deselect();
            self.queue_draw();
            // La tarjeta puede haberse ido sin que se haya dibujado aún.
            if self.session().with(|t| t.step_card(Some(id), 0).is_some()) {
                i.cards.kept_key.set(Some(code));
                return Stop;
            }
        }
        let mut typed = String::new();
        if had_preedit || m & (CTRL | ALT | CMD) == 0 {
            // El método de entrada resuelve teclas muertas y composición.
            i.in_key.set(true);
            let compose = i.compose.get().unwrap();
            // Cada tecla la resuelve uno solo: `compose`, si ya está componiendo o si `im` no hizo nada con ella.
            let handled = compose.preedit_string().0.is_empty() && (i.im.get().unwrap().filter_keypress(e) || !i.typed.borrow().is_empty())
                || compose.filter_keypress(e);
            i.in_key.set(false);
            typed = i.typed.take();
            if !i.preedit.borrow().is_empty() || handled && typed.is_empty() {
                self.queue_draw();
                return Stop;
            }
            if had_preedit {
                self.send_text(&typed);
                return Stop;
            }
        }
        if typed.is_empty() && m & (CTRL | CMD) == 0 {
            typed.extend(keyval.to_unicode().filter(|c| !c.is_control()))
        }
        let Some((key, shifted)) = translated.or((!typed.is_empty()).then_some((Key::Char('\0'), None))) else { return Proceed };
        let action = if i.pressed.borrow_mut().insert(code) { KeyAction::Press } else { KeyAction::Repeat };
        let input = KeyInput { key, mods: m, text: typed, shifted, action };
        let out = self.session().with(|t| {
            let out = t.encode(&input);
            if !out.is_empty() {
                t.scroll_to_bottom();
                t.selection = None
            }
            out
        });
        if !out.is_empty() {
            self.deselect()
        }
        self.session().write(out);
        self.queue_draw();
        Stop
    }
    pub fn send_text(&self, s: &str) {
        if s.is_empty() || self.imp().exited.get() {
            return;
        }
        self.deselect();
        self.session().with(|t| t.scroll_to_bottom());
        self.session().write(s.as_bytes().to_vec());
        self.queue_draw()
    }

    // --- Ratón

    /// Columna dibujada y píxeles físicos desde la esquina de la rejilla; puede quedar fuera de ella.
    fn place(&self, p: (f64, f64)) -> (usize, i32, i32) {
        let (f, pad) = (self.font(), self.pad());
        let (x, y) = ((p.0 * f.scale).floor() as i32 - pad.0, (p.1 * f.scale).floor() as i32 - pad.1);
        ((x.max(0) / f.cw) as usize, x, y)
    }
    /// Celda más cercana, para seleccionar.
    fn point(&self, t: &Terminal, p: (f64, f64), rectangular: bool) -> GridPoint {
        let (col, _, y) = self.place(p);
        match t.hit(col, y) {
            // Un rectángulo sigue al ratón aunque la fila acabe antes, como la del comando.
            Hit::Cell(p) | Hit::Gap(p) if rectangular => {
                let from = t.layout().rows.iter().find(|r| r.line == p.line).map_or(0, |r| r.from);
                GridPoint::new(p.line, (col + from).min(t.cols() - 1))
            }
            Hit::Cell(p) | Hit::Gap(p) => p,
            // La primera fila bajo la cabecera o, si no se ve, la última de encima.
            Hit::Header { card, col } => {
                let l = t.layout();
                let y = l.frames.iter().find(|f| f.card == card).and_then(|f| f.header).unwrap_or(0);
                let row = l.rows.iter().find(|r| r.y > y).or(l.rows.last());
                row.map_or(GridPoint::new(t.view_top(), 0), |r| GridPoint::new(r.line, (r.from + col).min(t.cols() - 1)))
            }
        }
    }
    /// Celda con texto bajo el puntero, para los enlaces.
    fn cell_at(&self, t: &Terminal, p: (f64, f64)) -> Option<GridPoint> {
        let (col, _, y) = self.place(p);
        if let Hit::Cell(p) = t.hit(col, y) { Some(p) } else { None }
    }
    /// Celda y píxel de la pantalla del programa bajo el puntero. Las filas pueden estar dibujadas en otra altura.
    fn screen_place(&self, t: &Terminal, p: (f64, f64)) -> ((usize, usize), (usize, usize)) {
        let (f, (col, x, y)) = (self.font(), self.place(p));
        let cell = t.screen_cell(col, y);
        let (line, own) = (t.first_abs() + t.scrollback_count() + cell.1, cell.1 as i32 * f.ch);
        let (from, top) = t.layout().rows.iter().find(|r| r.line == line).map_or((0, own), |r| (r.from as i32, r.y));
        (cell, ((x + from * f.cw).max(0) as usize, (y + own - top).max(0) as usize))
    }
    /// Envía el evento al programa si pidió el ratón. Mayús lo reserva para seleccionar.
    fn report(&self, kind: MouseKind, button: u32, p: (f64, f64), s: gdk::ModifierType) -> bool {
        let i = self.imp();
        let reserved = if kind == MouseKind::Release { i.button.get().is_none() } else { s.contains(gdk::ModifierType::SHIFT_MASK) };
        if i.exited.get() || reserved {
            return false;
        }
        let sent = self.session().with(|t| {
            if t.modes().mouse == MouseMode::Off || !t.at_bottom() {
                return None;
            }
            let (cell, px) = self.screen_place(t, p);
            Some((cell, t.encode_mouse(kind, button, mods_of(s), cell, px)))
        });
        let Some((cell, bytes)) = sent else { return false };
        if kind == MouseKind::Motion && i.last_cell.replace(Some(cell)) == Some(cell) {
            return true;
        }
        self.session().write(bytes);
        true
    }
    pub fn mouse_down(&self, button: u32, p: (f64, f64), s: gdk::ModifierType) {
        let i = self.imp();
        self.grab_focus();
        self.stop_glide();
        i.pointer.set(p);
        if button == 1 && s.contains(gdk::ModifierType::CONTROL_MASK) {
            if let Some(u) = self.session().with(|t| t.url_at(self.cell_at(t, p)?)) {
                return self.open_url(&u);
            }
        }
        let near = |o: (f64, f64)| (o.0 - p.0).abs() < 5.0 && (o.1 - p.1).abs() < 5.0;
        let n = i.last_click.get().filter(|(t, o, _)| button == 1 && t.elapsed() < CLICKS && near(*o)).map_or(1, |c| c.2 % 3 + 1);
        if button == 1 && self.press_button(p, n > 1) {
            return i.last_click.set(Some((Instant::now(), p, n)));
        }
        let code = match button {
            1 => 0,
            2 => 1,
            3 => 2,
            _ => return,
        };
        if self.report(MouseKind::Press, code, p, s) {
            return i.button.set(Some(code));
        }
        match button {
            2 => self.paste_from(&self.primary_clipboard()),
            3 => self.context_menu(p),
            _ => {
                self.deselect();
                i.last_click.set(Some((Instant::now(), p, n)));
                let drag = self.session().with(|t| {
                    let point = self.point(t, p, s.contains(gdk::ModifierType::ALT_MASK));
                    let mut drag = Drag { anchor: point, origin: p, unit: n };
                    if let (true, Some(sel)) = (s.contains(gdk::ModifierType::SHIFT_MASK), t.selection) {
                        drag.anchor = sel.anchor;
                        t.selection = Some(Selection::new(sel.anchor, point));
                        return drag;
                    }
                    t.selection = match n {
                        2 => Some(t.word_selection(point)),
                        3 => Some(t.line_selection(point)),
                        _ => None,
                    };
                    drag
                });
                i.drag.set(Some(drag));
                self.queue_draw()
            }
        }
    }
    pub fn mouse_dragged(&self, p: (f64, f64), s: gdk::ModifierType) {
        let i = self.imp();
        i.pointer.set(p);
        if let Some(b) = i.button.get() {
            self.report(MouseKind::Motion, b, p, s);
            return;
        }
        if i.drag.get().is_none() {
            return;
        }
        let rectangular = s.contains(gdk::ModifierType::ALT_MASK);
        self.extend_selection(rectangular);
        let outside = |v: &Self| v.imp().pointer.get().1 < 0.0 || v.imp().pointer.get().1 > v.height() as f64;
        if outside(self) && i.autoscroll.borrow().is_none() {
            let v = self.downgrade();
            let id = glib::timeout_add_local(Duration::from_millis(40), move || {
                let Some(v) = v.upgrade() else { return glib::ControlFlow::Break };
                if !outside(&v) || v.imp().drag.get().is_none() {
                    v.imp().autoscroll.replace(None);
                    return glib::ControlFlow::Break;
                }
                let up = v.imp().pointer.get().1 < 0.0;
                v.session().with(|t| t.scroll_view(if up { 1 } else { -1 }));
                v.extend_selection(rectangular);
                glib::ControlFlow::Continue
            });
            i.autoscroll.replace(Some(id));
        }
    }
    fn extend_selection(&self, rectangular: bool) {
        let i = self.imp();
        let Some(d) = i.drag.get() else { return };
        let at = i.pointer.get();
        self.session().with(|t| {
            let p = self.point(t, at, rectangular);
            if d.unit == 1 && p == d.anchor && (at.0 - d.origin.0).abs() < self.font().cell().0 / 2.0 {
                return;
            }
            t.selection = Some(if d.unit == 1 {
                Selection { rectangular, ..Selection::new(d.anchor, p) }
            } else {
                let grow = |q| if d.unit == 2 { t.word_selection(q) } else { t.line_selection(q) };
                let (a, b) = (grow(d.anchor), grow(p));
                if p < d.anchor { Selection::new(a.end(), b.start()) } else { Selection::new(a.start(), b.end()) }
            })
        });
        self.queue_draw()
    }
    pub fn mouse_up(&self, s: gdk::ModifierType) {
        let i = self.imp();
        // Puede venir otro clic: hasta entonces, el botón tampoco se mueve.
        let clicks = || CLICKS.max(Duration::from_millis(self.settings().gtk_double_click_time().max(0) as u64));
        if let Some(b) = i.cards.pressed.take() {
            self.release_button(b);
            return self.follow_soon(clicks());
        }
        let drag = i.drag.take();
        if let Some(a) = i.autoscroll.take() {
            a.remove()
        }
        let selected = drag.filter(|_| {
            self.session().with(|t| {
                if t.selection.is_some() {
                    t.keep_view()
                }
                t.selection.is_some()
            })
        });
        if drag.is_some() {
            // Tras un clic puede venir otro en el mismo sitio: hasta entonces, el texto no se mueve.
            self.follow_soon(if selected.is_some_and(|d| d.unit == 1) { SETTLE } else { clicks() });
            self.pointer_released(s)
        }
        if let Some(b) = i.button.get() {
            self.report(MouseKind::Release, b, i.pointer.get(), s);
            i.button.set(None);
            return self.pointer_released(s);
        }
        if selected.is_some() {
            if let Some(text) = self.session().with(|t| t.selected_text()) {
                // Como es habitual en Linux, lo seleccionado queda para el botón central.
                self.primary_clipboard().set_text(&text);
                if self.config().copy_on_select {
                    self.clipboard().set_text(&text)
                }
            }
        }
    }
    fn open_url(&self, u: &str) {
        let w = self.root().and_downcast::<gtk::Window>();
        // Un enlace OSC 8 puede apuntar a cualquier esquema; solo se abren los habituales.
        match u.split(':').next().unwrap_or("").to_lowercase().as_str() {
            "http" | "https" | "mailto" => gtk::UriLauncher::new(u).launch(w.as_ref(), gio::Cancellable::NONE, |_| {}),
            "file" => gtk::FileLauncher::new(Some(&gio::File::for_uri(u))).open_containing_folder(w.as_ref(), gio::Cancellable::NONE, |_| {}),
            _ => self.display().beep(),
        }
    }
    /// Un trackpad da píxeles y mueve la vista píxel a píxel; una rueda da pasos de tres filas. `dy > 0`, hacia abajo.
    pub fn scroll(&self, dy: f64, unit: gdk::ScrollUnit, s: gdk::ModifierType) {
        let (i, f, touch) = (self.imp(), self.font(), unit == gdk::ScrollUnit::Surface);
        self.stop_glide();
        let bytes = self.session().with(|t| {
            let m = t.modes().clone();
            let reports = !matches!(m.mouse, MouseMode::Off | MouseMode::X10) && !s.contains(gdk::ModifierType::SHIFT_MASK) && t.at_bottom();
            if touch && !reports && !t.is_alt() {
                let n = whole(&i.pixel_rest, -dy * f.scale);
                t.scroll_px(n);
                return (n != 0).then(Vec::new);
            }
            let n = whole(&i.line_rest, if touch { -dy / f.cell().1 } else { -dy * 3.0 });
            if n == 0 {
                return None; // aún no llega a moverse
            }
            if reports {
                let (cell, px) = self.screen_place(t, i.pointer.get());
                let one = t.encode_mouse(MouseKind::Press, if n > 0 { 64 } else { 65 }, mods_of(s), cell, px);
                return Some(one.repeat(n.unsigned_abs().min(20) as usize));
            }
            if t.is_alt() {
                let one = t.encode(&KeyInput::new(if n > 0 { Key::Up } else { Key::Down }, 0));
                return Some(if m.alt_scroll { one.repeat(n.unsigned_abs().min(50) as usize) } else { Vec::new() });
            }
            t.scroll_view(n as isize);
            Some(Vec::new())
        });
        if touch || bytes.is_some() {
            self.stop_settle()
        }
        if let Some(b) = bytes {
            self.session().write(b);
            self.queue_draw()
        }
    }
    fn stop_settle(&self) {
        if let Some(s) = self.imp().settle.take() {
            s.remove()
        }
    }
    /// Un roce no puede dejar la vista a unos píxeles del final, sin cursor y sin seguir la salida.
    pub fn follow_soon(&self, wait: Duration) {
        self.stop_settle();
        let v = self.downgrade();
        let id = glib::timeout_add_local_once(wait, move || {
            if let Some(v) = v.upgrade() {
                v.imp().settle.take();
                v.follow_if_close()
            }
        });
        self.imp().settle.replace(Some(id));
    }
    fn follow_if_close(&self) {
        // Con el botón pulsado, la vista no se mueve bajo el puntero: se vuelve a mirar al soltarlo.
        if self.imp().drag.get().is_some() || self.imp().cards.pressed.get().is_some() {
            return;
        }
        let follow = self.session().with(|t| {
            let follow = !t.at_bottom() && t.should_follow();
            if follow {
                t.scroll_to_bottom()
            }
            follow
        });
        if follow {
            self.imp().pixel_rest.set(0.0);
            self.queue_draw()
        }
    }
    /// Quien corta la inercia puede dejar la vista a unos píxeles del final: siempre se vuelve a mirar.
    fn stop_glide(&self) {
        if let Some(g) = self.imp().glide.take() {
            g.remove();
            self.follow_soon(SETTLE)
        }
    }
    /// Inercia. GTK da la velocidad al levantar los dedos (píxeles lógicos por segundo) y cada vista frena por su cuenta; se usa
    /// la misma curva que en sus listas.
    pub fn glide(&self, speed: f64) {
        const FRICTION: f64 = 4.0;
        const STILL: f64 = 10.0;
        /// Filas que debe mover el propio gesto desde el final: GTK da velocidades muy altas a roces de 1 o 2 píxeles.
        const MIN_FLICK: f64 = 0.5;
        self.stop_glide();
        // Un roce, o un gesto que ni con la inercia se alejaría una fila, no la lleva: vuelve al final.
        let (up, row) = ((-speed / FRICTION * self.font().scale) as i64, self.font().ch as i64);
        let still = self.session().with(|t| t.at_bottom() || t.touch_distance().is_some_and(|d| {
            (d.abs() as f64) < MIN_FLICK * row as f64 || (d + up).abs() < row
        }));
        if still || speed.abs() < STILL {
            return;
        }
        self.stop_settle();
        let (start, done, left) = (Cell::new(None), Cell::new(0.0), Cell::new(None));
        let id = self.add_tick_callback(move |v, clock| {
            let i = v.imp();
            let t0 = start.get().unwrap_or(clock.frame_time());
            start.set(Some(t0));
            let slow = (-FRICTION * (clock.frame_time() - t0) as f64 / 1e6).exp();
            let to = speed / FRICTION * (1.0 - slow);
            let n = whole(&i.pixel_rest, -(to - done.replace(to)) * v.font().scale);
            let (moved, ended) = v.session().with(|t| {
                let top = |t: &Terminal| t.layout().rows.first().map(|r| (r.line, r.y));
                let from = top(t);
                // Si otra cosa movió la vista (una tecla, una búsqueda), manda ella.
                if left.get().is_some_and(|l| l != from) {
                    return (true, false);
                }
                t.scroll_px(n);
                left.set(Some(top(t)));
                (false, t.at_bottom() || n != 0 && top(t) == from || speed.abs() * slow < STILL)
            });
            v.queue_draw();
            if !moved && !ended {
                return glib::ControlFlow::Continue;
            }
            i.glide.take();
            if ended { v.follow_if_close() } else { v.follow_soon(SETTLE) }
            glib::ControlFlow::Break
        });
        self.imp().glide.replace(Some(id));
    }
    fn context_menu(&self, p: (f64, f64)) {
        let items = self.card_items(p);
        let m = gtk::PopoverMenu::from_model(Some(&ui::context_menu(&self.config(), &items)));
        for (title, _, reason) in items {
            ui::explain(m.upcast_ref(), title, reason)
        }
        m.set_parent(self);
        m.set_has_arrow(false);
        m.set_halign(gtk::Align::Start);
        m.set_pointing_to(Some(&gdk::Rectangle::new(p.0 as i32, p.1 as i32, 1, 1)));
        // La acción elegida se ejecuta después de cerrarse.
        m.connect_closed(|m| {
            let m = m.clone();
            glib::idle_add_local_once(move || m.unparent());
        });
        m.popup()
    }

    // --- Portapapeles

    fn paste_from(&self, c: &gdk::Clipboard) {
        let files = c.formats().contains_type(gdk::FileList::static_type());
        let v = self.downgrade();
        if files {
            c.read_value_async(gdk::FileList::static_type(), glib::Priority::DEFAULT, gio::Cancellable::NONE, move |r| {
                if let (Some(v), Some(l)) = (v.upgrade(), r.ok().and_then(|x| x.get::<gdk::FileList>().ok())) {
                    v.paste(&quote_files(&l))
                }
            })
        } else {
            c.read_text_async(gio::Cancellable::NONE, move |r| {
                if let (Some(v), Ok(Some(s))) = (v.upgrade(), r) {
                    v.paste(&s)
                }
            })
        }
    }
    pub fn paste(&self, s: &str) {
        if s.is_empty() || self.imp().exited.get() {
            return;
        }
        let (v, text) = (self.clone(), s.to_string());
        let go = move || {
            v.deselect();
            v.session().with(|t| t.scroll_to_bottom());
            v.session().paste(&text);
            v.queue_draw()
        };
        let risky = self.config().paste_protection && s.contains(['\n', '\r']) && !self.session().with(|t| t.modes().bracketed_paste);
        if !risky {
            return go();
        }
        let detail = "El programa actual no admite pegado delimitado: cada línea podría ejecutarse al pegarla.\n\n".to_string();
        ui::confirm(self, "¿Pegar varias líneas?", &(detail + &s.chars().take(300).collect::<String>()), "Pegar", go)
    }

    // --- Acciones

    pub fn perform(&self, name: &str, arg: &str) -> bool {
        let with = |f: &dyn Fn(&mut Terminal)| self.session().with(|t| f(t));
        let page = self.grid().1.saturating_sub(1).max(1) as isize;
        let step = arg.parse().unwrap_or(1.0);
        if name.starts_with("scroll_") {
            self.stop_glide()
        }
        match name {
            "copy_to_clipboard" => {
                if let Some(s) = self.session().with(|t| t.selected_text()) {
                    self.clipboard().set_text(&s)
                } else if let Some(id) = self.selected_card() {
                    self.act(CardAction::CopyOutput, id)
                }
            }
            "paste_from_clipboard" => self.paste_from(&self.clipboard()),
            "select_all" => with(&|t| t.select_all()),
            "increase_font_size" => self.set_font_size(self.font_size() + step),
            "decrease_font_size" => self.set_font_size(self.font_size() - step),
            "reset_font_size" => self.set_font_size(self.config().font_size),
            "clear_screen" => with(&|t| t.clear_all()),
            "reset" => with(&|t| t.full_reset()),
            "scroll_to_top" => with(&|t| t.scroll_view(isize::MAX / 2)),
            "scroll_to_bottom" => with(&|t| t.scroll_to_bottom()),
            "scroll_page_up" => with(&|t| t.scroll_view(page)),
            "scroll_page_down" => with(&|t| t.scroll_view(-page)),
            "text" => self.send_text(&unescape(arg)),
            "previous_command" => self.select_card(-1),
            "next_command" => self.select_card(1),
            "start_search" => self.start_search(),
            "navigate_search" => self.navigate(if arg == "previous" { 1 } else { -1 }),
            _ => return false,
        }
        self.queue_draw();
        true
    }
    fn set_font_size(&self, s: f64) {
        self.imp().font_size.set(s.clamp(4.0, 200.0));
        self.update_font();
        self.relayout(self.width(), self.height())
    }

    // --- Búsqueda

    fn start_search(&self) {
        let i = self.imp();
        if i.search.borrow().is_none() {
            let Some(o) = i.overlay.upgrade() else { return };
            let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            root.add_css_class("ant-search");
            root.set_halign(gtk::Align::End);
            root.set_valign(gtk::Align::Start);
            let entry = gtk::SearchEntry::builder().placeholder_text("Buscar").width_chars(18).build();
            entry.update_property(&[gtk::accessible::Property::Label("Buscar en el terminal")]);
            ui::compose(&entry);
            let label = gtk::Label::builder().width_chars(9).xalign(1.0).css_classes(["dim-label", "numeric"]).build();
            root.append(&entry);
            root.append(&label);
            o.add_overlay(&root);
            entry.connect_search_changed(glib::clone!(#[weak(rename_to = v)] self, move |_| v.search()));
            entry.connect_stop_search(glib::clone!(#[weak(rename_to = v)] self, move |_| v.end_search()));
            entry.connect_next_match(glib::clone!(#[weak(rename_to = v)] self, move |_| v.navigate(-1)));
            entry.connect_previous_match(glib::clone!(#[weak(rename_to = v)] self, move |_| v.navigate(1)));
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            keys.connect_key_pressed(glib::clone!(#[weak(rename_to = v)] self, #[upgrade_or] glib::Propagation::Proceed, move |_, k, _, s| {
                if !matches!(k, gdk::Key::Return | gdk::Key::KP_Enter) {
                    return glib::Propagation::Proceed;
                }
                v.navigate(if s.contains(gdk::ModifierType::SHIFT_MASK) { 1 } else { -1 });
                glib::Propagation::Stop
            }));
            entry.add_controller(keys);
            i.search.replace(Some(SearchBar { root, entry, label }));
        }
        let entry = i.search.borrow().as_ref().map(|s| s.entry.clone());
        entry.iter().for_each(|e| {
            e.grab_focus();
        })
    }
    pub fn end_search(&self) {
        let i = self.imp();
        let Some(s) = i.search.take() else { return };
        i.matches.borrow_mut().clear();
        i.match_index.set(0);
        self.grab_focus();
        if let Some(o) = i.overlay.upgrade() {
            o.remove_overlay(&s.root)
        }
        self.queue_draw()
    }
    pub fn search_entry(&self) -> Option<gtk::SearchEntry> {
        self.imp().search.borrow().as_ref().map(|s| s.entry.clone())
    }
    pub fn match_count(&self) -> usize {
        self.imp().matches.borrow().len()
    }
    fn query(&self) -> String {
        self.search_entry().map(|e| e.text().into()).unwrap_or_default()
    }
    fn search(&self) {
        let m = self.session().with(|t| t.search(&self.query()));
        self.imp().match_index.set(m.len().saturating_sub(1)); // empieza por lo más reciente
        self.imp().matches.replace(m);
        self.show_match()
    }
    /// -1: hacia lo más antiguo; +1: hacia lo más reciente.
    fn navigate(&self, d: isize) {
        let i = self.imp();
        if i.search.borrow().is_none() {
            return;
        }
        let current = i.matches.borrow().get(i.match_index.get()).copied();
        let m = self.session().with(|t| t.search(&self.query()));
        if !m.is_empty() {
            // La primera vez se muestra lo más reciente; después se avanza.
            let at = current.and_then(|c| m.iter().position(|x| *x == c));
            i.match_index.set(at.map_or(m.len() - 1, |a| (a as isize + d).rem_euclid(m.len() as isize) as usize))
        }
        i.matches.replace(m);
        self.show_match()
    }
    fn show_match(&self) {
        let i = self.imp();
        let (n, at) = (i.matches.borrow().len(), i.match_index.get());
        let text = if n > 0 { format!("{}/{n}", n - at) } else if self.query().is_empty() { String::new() } else { "0".into() };
        if let Some(s) = &*i.search.borrow() {
            s.label.set_text(&text)
        }
        if let Some(m) = i.matches.borrow().get(at) {
            self.stop_glide();
            self.session().with(|t| t.reveal(m.start.line))
        }
        self.queue_draw()
    }
}

/// Suma un movimiento y devuelve su parte entera; el resto queda para el siguiente.
fn whole(rest: &Cell<f64>, delta: f64) -> i64 {
    let total = rest.get() + delta;
    rest.set(total.fract());
    total as i64
}
/// Si el dispositivo avisa de que se levantan los dedos: solo entonces se puede esperar a ese aviso.
pub fn tells_end(source: Option<gdk::InputSource>) -> bool {
    source == Some(gdk::InputSource::Touchpad)
}
fn source(c: &gtk::EventControllerScroll) -> Option<gdk::InputSource> {
    c.current_event_device().map(|d| d.source())
}
fn quote_files(l: &gdk::FileList) -> String {
    l.files().iter().filter_map(|f| f.path()).map(|p| quote(&p.to_string_lossy())).collect::<Vec<_>>().join(" ")
}
pub fn quote(p: &str) -> String {
    if p.chars().all(|c| c.is_alphanumeric() || "/._-+@%".contains(c)) { p.into() } else { format!("'{}'", p.replace('\'', "'\\''")) }
}
