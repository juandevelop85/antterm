//! Tarjetas de comandos en un panel: marcos y cabeceras, la seleccionada, la que está bajo el ratón y sus acciones.
use super::*;

/// Medidas en píxeles lógicos.
const HEADER: f64 = 6.0;
const GAP: f64 = 10.0;
const RADIUS: f64 = 6.0;
const LINE: f64 = 1.0;
const SELECTED_LINE: f64 = 2.0;
/// Lo que el marco sale de la tarjeta por arriba y por abajo: entre dos marcos quedan siempre 4.
const REACH: f64 = 3.0;
/// Del borde de la cabecera a su texto. Queda más cerca del marco que del comando.
const HEADER_TEXT: f64 = 2.0;
/// Con menos margen no cabe el marco.
const MIN_PADDING: f64 = 4.0;

/// Lo que se dibuja de una tarjeta, en píxeles físicos desde el borde de la rejilla.
pub(super) struct Spot {
    card: u32,
    top: i32,
    bottom: i32,
    color: gdk::RGBA,
    selected: bool,
    /// Dónde empieza el texto de la cabecera, si se ve.
    pub text: Option<i32>,
}
#[derive(Clone, Copy, PartialEq)]
pub(super) struct CardButton {
    card: u32,
    action: CardAction,
    enabled: bool,
}
#[derive(Default)]
pub(super) struct Cards {
    pub selected: Cell<Option<u32>>,
    /// Posición del ratón; `None` fuera de la vista. No cambia mientras se selecciona texto.
    mouse: Cell<Option<(f64, f64)>>,
    /// Se está escribiendo: los botones no se ven hasta que el ratón se mueva.
    typing: Cell<bool>,
    ctrl: Cell<bool>,
    hover: Cell<Option<u32>>,
    hover_button: Cell<Option<CardAction>>,
    /// El puntero está sobre un enlace que se puede abrir.
    on_link: Cell<bool>,
    pub pressed: Cell<Option<CardButton>>,
    /// El último cursor puesto es la mano.
    hand: Cell<bool>,
    /// La tecla que se quedó la vista: el programa tampoco debe saber que se soltó.
    pub kept_key: Cell<Option<u32>>,
    headers: RefCell<HashMap<u32, Row>>,
    /// Solo mientras hay un comando en marcha: su tiempo cambia aunque no escriba nada.
    tick: RefCell<Option<glib::SourceId>>,
    /// Último comando terminado que se describió a los lectores de pantalla.
    described: RefCell<Option<(u32, String)>>,
}

pub(super) fn metrics(f: &FontSet) -> Metrics {
    Metrics { cell: f.ch, header: f.ch + px(f, HEADER), gap: px(f, GAP) }
}
fn px(f: &FontSet, v: f64) -> i32 {
    (v * f.scale).round() as i32
}
/// Celdas de la cabecera con su color final.
fn paint(h: Header, hover: Option<CardAction>, st: &Style, accent: u32) -> Vec<antterm_core::Cell> {
    let ink = |f| 0x0200_0000 | ui::mix(st.bg, st.fg, f);
    let mut cells = h.cells;
    for (x, c) in cells.iter_mut().enumerate() {
        c.flags &= !antterm_core::cell::FAINT;
        c.fg = match h.buttons.iter().find(|b| (b.from..b.to).contains(&x)) {
            Some(b) if !b.enabled => ink(0.35),
            Some(b) if hover == Some(b.action) => 0x0200_0000 | accent,
            Some(_) => ink(1.0),
            None if c.fg == 0 => ink(0.7),
            None => c.fg,
        }
    }
    cells
}

impl TerminalView {
    fn cards(&self) -> &Cards {
        &self.imp().cards
    }
    pub fn selected_card(&self) -> Option<u32> {
        self.cards().selected.get()
    }
    pub fn has_hand(&self) -> bool {
        self.cards().hand.get()
    }
    pub fn is_ticking(&self) -> bool {
        self.cards().tick.borrow().is_some()
    }
    pub fn description(&self) -> String {
        self.cards().described.borrow().as_ref().map(|d| d.1.clone()).unwrap_or_default()
    }
    pub(super) fn forget_headers(&self) {
        self.cards().headers.borrow_mut().clear()
    }

    // --- Dibujo

    /// Marcos y cabeceras de lo que se ve. Con el cerrojo del terminal.
    pub(super) fn card_spots(&self, t: &Terminal, view: &Layout, st: &Style, now: Instant) -> Vec<Spot> {
        let (s, font, accent) = (self.cards(), self.font(), st.colors.cursor.unwrap_or(st.fg));
        let mut headers = s.headers.borrow_mut();
        headers.retain(|id, _| view.frames.iter().any(|f| f.card == *id));
        view.frames.iter().map(|f| {
            let selected = s.selected.get() == Some(f.card);
            let color = if selected || f.state == CardState::Writing && s.selected.get().is_none() {
                rgba(accent, 1.0)
            } else if t.card(f.card).is_some_and(|c| c.failed()) {
                rgba(st.colors.palette[1], 1.0)
            } else {
                rgba(st.fg, 0.25)
            };
            let under = s.hover.get() == Some(f.card);
            let header = f.header.and_then(|y| Some((y, t.card_header(f.card, selected || under, now)?)));
            let text = header.map(|(y, h)| {
                let cells = paint(h, s.hover_button.get().filter(|_| under), st, accent);
                let row = headers.entry(f.card).or_insert_with(|| Row { key: RowKey::default(), node: None, dirty: true });
                if row.key.cells != cells {
                    row.key = RowKey { cols: cells.len(), cells, ..Default::default() };
                    row.dirty = true
                }
                y + px(&font, HEADER_TEXT)
            });
            Spot { card: f.card, top: f.top, bottom: f.bottom, color, selected, text }
        }).collect()
    }
    /// Si caben los lados del marco.
    fn has_sides(&self) -> bool {
        self.pad().0 >= px(&self.font(), MIN_PADDING)
    }
    /// Los marcos ocupan también los márgenes de la vista, pero no salen de ella.
    pub(super) fn draw_frames(&self, snap: &gtk::Snapshot, spots: &[Spot], area: i32) {
        let (f, (pad_x, pad_y)) = (self.font(), self.pad());
        let (reach, thin, width) = (px(&f, REACH), px(&f, LINE).max(1), pad_x * 2 + self.grid().0 as i32 * f.cw);
        let unit = |v: i32| v as f64 / f.scale;
        // Lo que queda fuera de la vista no importa, pero su esquina no puede verse.
        let (above, below) = (-px(&f, 20.0), pad_y * 2 + area + f.ch + px(&f, 20.0));
        for c in spots {
            let line = if c.selected { px(&f, SELECTED_LINE).max(2) } else { thin };
            let grow = line - thin;
            let (mut top, mut bottom) = (c.top - reach - grow, c.bottom + reach + grow);
            // Sin margen, los bordes de la primera y la última quedan fuera.
            if pad_y < px(&f, MIN_PADDING) {
                top = if top < 0 { above } else { top };
                bottom = if bottom > area { below } else { bottom }
            }
            let (top, bottom) = ((top + pad_y).max(above), (bottom + pad_y).min(below));
            if self.has_sides() {
                let x = pad_x * 3 / 8 - grow;
                let shape = gsk::RoundedRect::from_rect(rect(unit(x), unit(top), unit(width - 2 * x), unit(bottom - top)), unit(px(&f, RADIUS) + grow) as f32);
                snap.append_border(&shape, &[unit(line) as f32; 4], &[c.color; 4])
            } else {
                for y in [top, bottom - line] {
                    snap.append_color(&c.color, &rect(0.0, unit(y), self.width() as f64, unit(line)))
                }
            }
        }
    }
    pub(super) fn draw_headers(&self, snap: &gtk::Snapshot, spots: &[Spot], st: &Style) {
        let (f, (pad_x, pad_y)) = (self.font(), self.pad());
        let mut headers = self.cards().headers.borrow_mut();
        for c in spots {
            let (Some(y), Some(r)) = (c.text, headers.get_mut(&c.card)) else { continue };
            if std::mem::take(&mut r.dirty) {
                r.node = draw::row(&f, &r.key, st)
            }
            append(snap, &r.node, pad_x as f64 / f.scale, (pad_y + y) as f64 / f.scale)
        }
    }
    /// Izquierda de la marca de posición: con marcos, va centrada sobre su lado derecho.
    pub(super) fn mark_x(&self, spots: &[Spot], width: f64) -> f64 {
        if spots.is_empty() || !self.has_sides() {
            return width - 7.0;
        }
        let (f, pad) = (self.font(), self.pad().0);
        (pad * 2 + self.grid().0 as i32 * f.cw - pad * 3 / 8) as f64 / f.scale - LINE / 2.0 - 2.5
    }
    /// Lo que cambia fuera del dibujo: el cursor, el próximo cambio del tiempo y la descripción accesible.
    pub(super) fn after_draw(&self, tick: Option<Duration>, done: Option<(u32, String)>) {
        let s = self.cards();
        self.stop_tick();
        // Tras `shutdown` nadie atiende la vista.
        if let Some(d) = tick.filter(|_| self.imp().hook.borrow().is_some()) {
            let v = self.downgrade();
            let id = glib::timeout_add_local_once(d + Duration::from_millis(5), move || {
                if let Some(v) = v.upgrade() {
                    v.cards().tick.take();
                    v.queue_draw()
                }
            });
            s.tick.replace(Some(id));
        }
        let news = done.is_some();
        if news {
            s.described.replace(done);
        }
        if news || self.wants_hand() != s.hand.get() {
            let v = self.downgrade();
            glib::idle_add_local_once(move || {
                let Some(v) = v.upgrade() else { return };
                // Al desplazarse o llegar texto, un botón puede irse de debajo del ratón sin que este se mueva.
                v.update_cursor();
                if news {
                    v.update_property(&[gtk::accessible::Property::Description(&v.description())])
                }
            });
        }
    }
    /// El último comando terminado, si es posterior al que ya se describió: al borrar la pantalla, el último es uno anterior.
    pub(super) fn last_done(&self, t: &Terminal) -> Option<(u32, String)> {
        let id = t.cards().rev().find(|c| c.state == CardState::Done)?.id;
        if self.cards().described.borrow().as_ref().is_some_and(|d| d.0 >= id) {
            return None;
        }
        Some((id, t.card_summary(id)?))
    }
    /// Sin tarjetas no hay nada que describir. El número se guarda: si vuelven, ese comando ya no es una noticia.
    pub(super) fn forget_description(&self) {
        if let Some(d) = self.cards().described.borrow_mut().as_mut() {
            d.1.clear()
        }
        self.reset_property(gtk::AccessibleProperty::Description)
    }
    pub(super) fn stop_tick(&self) {
        if let Some(s) = self.cards().tick.take() {
            s.remove()
        }
    }

    // --- Ratón

    /// Pone al día la tarjeta seleccionada y lo que hay bajo el ratón: pueden irse, o moverse sin que se mueva él.
    pub(super) fn update_cards(&self, t: &Terminal) {
        let (i, s) = (self.imp(), self.cards());
        s.selected.set(s.selected.get().filter(|id| t.step_card(Some(*id), 0).is_some()));
        let at = s.mouse.get();
        let shown = at.filter(|_| !s.typing.get());
        s.hover.set(shown.and_then(|p| self.card_near(t, p)));
        s.hover_button.set(shown.and_then(|p| self.button_at(t, p)).filter(|b| b.enabled).map(|b| b.action));
        let link = at.filter(|_| s.ctrl.get()).and_then(|p| self.cell_at(t, p));
        i.hover.set(link.and_then(|p| t.line(p.line)?.cells.get(p.col).map(|c| c.link)).unwrap_or(0));
        s.on_link.set(link.is_some_and(|p| t.url_at(p).is_some()))
    }
    fn wants_hand(&self) -> bool {
        self.cards().hover_button.get().is_some() || self.cards().on_link.get()
    }
    fn update_cursor(&self) {
        let hand = self.wants_hand();
        if self.cards().hand.replace(hand) != hand {
            self.set_cursor_from_name(Some(if hand { "pointer" } else { "text" }))
        }
    }
    /// `None`: el ratón salió de la vista.
    pub fn pointer_moved(&self, p: Option<(f64, f64)>, state: gdk::ModifierType) {
        let (i, s) = (self.imp(), self.cards());
        s.ctrl.set(state.contains(gdk::ModifierType::CONTROL_MASK));
        // Al arrastrar una selección, los botones no aparecen por donde pasa.
        if i.drag.get().is_none() && i.button.get().is_none() {
            // GTK repite la posición cuando cambia algo debajo: eso no es moverlo.
            if s.mouse.replace(p) != p {
                s.typing.set(false)
            }
        }
        let now = || (s.hover.get(), s.hover_button.get(), i.hover.get());
        let old = now();
        self.session().with(|t| self.update_cards(t));
        self.update_cursor();
        if now() != old {
            self.queue_draw()
        }
    }
    /// Lo mismo donde ya estaba: cambió un modificador o acabó un arrastre.
    pub(super) fn pointer_stays(&self, state: gdk::ModifierType) {
        self.pointer_moved(self.cards().mouse.get(), state)
    }
    /// Se pulsó una tecla.
    pub(super) fn hide_buttons(&self) {
        if !self.cards().typing.replace(true) {
            self.queue_draw()
        }
    }
    /// Lo mismo al soltar un botón, donde esté el ratón: mientras estaba pulsado no se miraba.
    pub(super) fn pointer_released(&self, state: gdk::ModifierType) {
        let at = self.imp().pointer.get();
        let inside = (0.0..self.width() as f64).contains(&at.0) && (0.0..self.height() as f64).contains(&at.1);
        self.pointer_moved(inside.then_some(at), state)
    }
    /// Tarjeta con cabecera en un punto de la vista, contando su marco.
    fn card_near(&self, t: &Terminal, p: (f64, f64)) -> Option<u32> {
        let (y, reach) = (self.place(p).2, px(&self.font(), REACH));
        t.layout().frames.iter().find(|f| f.state != CardState::Writing && (f.top - reach..f.bottom + reach).contains(&y)).map(|f| f.card)
    }
    /// Botón que hay en un punto, aunque no se pueda usar ni se vea: solo se ven en la seleccionada y bajo el ratón.
    fn button_at(&self, t: &Terminal, p: (f64, f64)) -> Option<CardButton> {
        let (f, (cols, rows), (col, x, y)) = (self.font(), self.grid(), self.place(p));
        if !(0..cols as i32 * f.cw).contains(&x) || !(0..rows as i32 * f.ch).contains(&y) {
            return None;
        }
        let Hit::Header { card, col } = t.hit(col, y) else { return None };
        let b = t.card_header(card, true, Instant::now())?.buttons.into_iter().find(|b| (b.from..b.to).contains(&col))?;
        Some(CardButton { card, action: b.action, enabled: b.enabled })
    }
    /// Si el clic es para un botón a la vista. `again`: puede ser el segundo de un doble clic, que no repite la acción.
    pub(super) fn press_button(&self, p: (f64, f64), again: bool) -> bool {
        let s = self.cards();
        let seen = |b: &CardButton| [s.hover.get(), s.selected.get()].contains(&Some(b.card));
        let Some(b) = self.session().with(|t| self.button_at(t, p)).filter(seen) else { return false };
        s.pressed.set(Some(CardButton { enabled: b.enabled && !again, ..b }));
        true
    }
    /// Actúa si se suelta en el mismo botón en el que se pulsó.
    pub(super) fn release_button(&self, b: CardButton) {
        let at = self.imp().pointer.get();
        if b.enabled && self.session().with(|t| self.button_at(t, at)) == Some(b) {
            self.act(b.action, b.card)
        }
    }

    // --- Acciones

    pub(super) fn deselect(&self) {
        self.cards().selected.set(None)
    }
    pub(super) fn select_card(&self, delta: isize) {
        self.stop_glide();
        let s = self.cards();
        s.selected.set(self.session().with(|t| {
            let next = t.step_card(s.selected.get(), delta);
            match next {
                Some(id) => {
                    t.selection = None;
                    t.reveal_card(id)
                }
                None if s.selected.get().is_some() => t.scroll_to_bottom(),
                None => {}
            }
            next
        }))
    }
    pub(super) fn act(&self, action: CardAction, card: u32) {
        if action != CardAction::Repeat {
            match self.session().with(|t| t.card_text(card, action)) {
                Some(s) => self.clipboard().set_text(&s),
                None => self.display().beep(),
            }
            return;
        }
        // Se comprueba y se prepara con el mismo cerrojo: si el programa cambia de modo entre medias, un salto de línea ejecutaría.
        let bytes = self.session().with(|t| {
            let s = t.card_text(card, action).filter(|_| !self.imp().exited.get() && t.can_repeat(card))?;
            t.scroll_to_bottom();
            t.selection = None;
            Some(t.encode_paste(&s))
        });
        let Some(bytes) = bytes else { return self.display().beep() };
        self.deselect();
        self.session().write(bytes);
        self.queue_draw()
    }
    /// Acciones del menú contextual en un punto: título, nombre de la acción y, si no se puede, por qué.
    pub(super) fn card_items(&self, p: (f64, f64)) -> Vec<(&'static str, &'static str, Option<&'static str>)> {
        use CardAction::*;
        const ITEMS: [(&str, &str, CardAction); 4] =
            [("Copiar comando", "copy-command", CopyCommand), ("Copiar salida", "copy-output", CopyOutput), ("Copiar todo", "copy-all", CopyAll), ("Repetir", "repeat", Repeat)];
        let group = gio::SimpleActionGroup::new();
        let items = self.session().with(|t| {
            let id = self.card_near(t, p)?;
            let cut = t.card(id).is_some_and(|c| c.incomplete);
            Some(ITEMS.map(|(title, name, action)| {
                let command = t.card_text(id, CopyCommand);
                let ok = if action == Repeat { t.can_repeat(id) } else { t.card_text(id, action).is_some() };
                let reason = match (action, command) {
                    (CopyOutput | CopyAll, _) => if cut { "Falta parte de la salida" } else { "No hay salida" },
                    (_, None) => "No se conoce el comando exacto",
                    (Repeat, Some(s)) if s.contains('\n') && !t.modes().bracketed_paste => "Este shell ejecutaría cada línea al escribirla",
                    _ => "Hace falta un prompt vacío",
                };
                let a = gio::SimpleAction::new(name, None);
                a.set_enabled(ok);
                a.connect_activate(glib::clone!(#[weak(rename_to = v)] self, move |_, _| v.act(action, id)));
                group.add_action(&a);
                (title, name, (!ok).then_some(reason))
            }))
        });
        self.insert_action_group("card", Some(&group));
        items.map_or(Vec::new(), |i| i.to_vec())
    }
}

/// Dibuja un nodo con su esquina en un punto.
pub(super) fn append(snap: &gtk::Snapshot, node: &Option<gsk::RenderNode>, x: f64, y: f64) {
    if let Some(n) = node {
        snap.save();
        snap.translate(&graphene::Point::new(x as f32, y as f32));
        snap.append_node(n);
        snap.restore()
    }
}
