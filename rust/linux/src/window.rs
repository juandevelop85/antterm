//! Ventanas, pestañas y acciones.
use crate::panel::GitPanel;
use crate::split::SplitContainer;
use crate::tabbar::TabBar;
use crate::ui;
use crate::view::{TerminalView, ViewEvent};
use crate::App;
use antterm_core::session::home;
use antterm_core::split::{Direction, SplitTree};
use antterm_core::tabs::{clean_name, moved, place};
use antterm_core::{Config, SavedTab, TabColor};
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

pub struct Tab {
    pub root: gtk::Paned,
    pub splits: SplitContainer,
    pub panel: Rc<GitPanel>,
    panes: RefCell<Vec<TerminalView>>,
    active: RefCell<TerminalView>,
    /// None: título automático.
    pub name: RefCell<Option<String>>,
    pub color: Cell<Option<TabColor>>,
    pub pinned: Cell<bool>,
    last_directory: RefCell<Option<String>>,
    /// La carpeta de una fijada que ahora no existe (un disco sin montar): se conserva mientras el shell no vaya a otra.
    missing: RefCell<Option<String>>,
    /// None: según la configuración; si el usuario usa el atajo, manda su elección.
    panel_choice: Cell<Option<bool>>,
    panel_placed: Cell<bool>,
    window: Weak<Window>,
}
pub struct Window {
    pub win: gtk::ApplicationWindow,
    /// Las páginas, en el orden de `tabs`; la barra es aparte.
    book: gtk::Notebook,
    pub bar: Rc<TabBar>,
    /// La barra vertical y las páginas; arriba, solo las páginas.
    pub split: gtk::Paned,
    pub outer: gtk::Box,
    place: RefCell<(String, f64)>,
    menu: gtk::MenuButton,
    pub tabs: RefCell<Vec<Rc<Tab>>>,
    closing: Cell<bool>,
    app: Weak<App>,
}

/// Lo que se abre en un panel nuevo.
#[derive(Default, Clone)]
pub struct Launch {
    pub directory: Option<String>,
    pub font_size: Option<f64>,
    pub command: Option<Vec<String>>,
}

impl Tab {
    fn new(window: &Rc<Window>, config: Rc<Config>, l: Launch) -> std::io::Result<Rc<Tab>> {
        let last_directory = RefCell::new(l.directory.clone());
        let v = TerminalView::new(config.clone(), l.directory, l.font_size, l.command)?;
        let splits = SplitContainer::new();
        let panel = GitPanel::new(config.git_pull_requests);
        let root = gtk::Paned::builder().orientation(gtk::Orientation::Horizontal).start_child(&splits).end_child(&panel.root).build();
        root.set_resize_end_child(false);
        root.set_shrink_start_child(false);
        root.set_shrink_end_child(false);
        panel.root.set_visible(false);
        let t = Rc::new(Tab {
            root, splits, panel, panes: RefCell::default(), active: RefCell::new(v.clone()), name: RefCell::default(), color: Cell::default(),
            pinned: Cell::default(), last_directory, missing: RefCell::default(), panel_choice: Cell::new(None),
            panel_placed: Cell::new(false), window: Rc::downgrade(window),
        });
        t.splits.set_color(ui::divider(v.background()));
        t.add(&v);
        t.splits.set_tree(SplitTree::Leaf(v.id()));
        let w = Rc::downgrade(&t);
        t.panel.set_repository_changed(move || w.upgrade().iter().for_each(|t| t.update_panel()));
        let w = Rc::downgrade(&t);
        t.panel.set_focus_terminal(move || {
            w.upgrade().iter().for_each(|t| {
                t.active().grab_focus();
            })
        });
        Ok(t)
    }
    pub fn active(&self) -> TerminalView {
        self.active.borrow().clone()
    }
    /// Da el foco a un panel; las acciones siguientes ya se dirigen a él.
    fn focus(&self, v: &TerminalView) {
        self.active.replace(v.clone());
        v.grab_focus();
        self.panes().iter().for_each(|p| p.queue_draw());
        self.follow()
    }
    pub fn panes(&self) -> Vec<TerminalView> {
        self.panes.borrow().clone()
    }
    fn pane(&self, id: u64) -> Option<TerminalView> {
        self.panes.borrow().iter().find(|p| p.id() == id).cloned()
    }
    pub fn is_shown(&self) -> bool {
        self.panel.root.is_visible()
    }
    fn add(self: &Rc<Self>, v: &TerminalView) {
        let o = gtk::Overlay::builder().child(v).build();
        v.set_overlay(&o);
        self.panes.borrow_mut().push(v.clone());
        self.splits.add(v.id(), &o);
        let t = Rc::downgrade(self);
        v.set_hook(move |v, e| {
            let Some(t) = t.upgrade() else { return };
            match e {
                ViewEvent::Action(a) => {
                    t.active.replace(v.clone());
                    if let Some(app) = t.window.upgrade().and_then(|w| w.app.upgrade()) {
                        app.perform(&a)
                    }
                }
                ViewEvent::Focused => {
                    t.active.replace(v.clone());
                    t.panes().iter().for_each(|p| p.queue_draw());
                    t.follow()
                }
                ViewEvent::Changed if *t.active.borrow() == *v => t.follow(),
                ViewEvent::Changed => {}
                ViewEvent::Exited => {
                    // Si el shell falló al abrir, la fijada queda para la próxima vez.
                    let keep = gtk::subclass::prelude::ObjectSubclassIsExt::imp(v).failed_to_start.get();
                    if let Some(a) = t.window.upgrade().and_then(|w| w.app.upgrade()).filter(|_| keep && t.pinned.get() && t.panes.borrow().len() == 1) {
                        a.parked.borrow_mut().push(t.saved());
                        t.pinned.set(false)
                    }
                    t.close(v)
                }
            }
        });
        self.update_siblings()
    }
    fn update_siblings(&self) {
        let p = self.panes();
        p.iter().for_each(|v| v.set_siblings(p.len() > 1))
    }
    pub fn title(&self) -> String {
        self.name.borrow().clone().unwrap_or_else(|| self.automatic_title())
    }
    /// Con nombre, color o fijada: la barra dice algo de ella.
    pub fn is_marked(&self) -> bool {
        self.pinned.get() || self.color.get().is_some() || self.name.borrow().is_some()
    }
    /// Lo que hace falta para volver a abrirla otro día.
    pub fn saved(&self) -> SavedTab {
        if let Some(d) = self.active().session().working_directory() {
            if self.missing.borrow().is_some() && moved(&d, self.active().config().working_directory.as_deref()) {
                self.missing.take();
            }
            self.last_directory.replace(Some(d));
        }
        let directory = self.missing.borrow().clone().or_else(|| self.last_directory.borrow().clone());
        SavedTab { name: self.name.borrow().clone(), color: self.color.get(), directory }
    }
    pub fn automatic_title(&self) -> String {
        let v = self.active();
        let t = gtk::subclass::prelude::ObjectSubclassIsExt::imp(&v).title.borrow().clone();
        if !t.is_empty() {
            return t;
        }
        let dir = v.session().working_directory().map(|d| match d.strip_prefix(&home()) {
            Some(r) if r.is_empty() || r.starts_with('/') => format!("~{r}"),
            _ => d,
        });
        let parts: Vec<_> = [v.session().foreground_name(), dir].into_iter().flatten().collect();
        if parts.is_empty() { "antTerm".into() } else { parts.join(" — ") }
    }
    /// Actualiza título y panel Git según el panel activo.
    fn follow(&self) {
        if let Some(w) = self.window.upgrade() {
            w.titles_changed();
            if let Some(a) = w.app.upgrade().filter(|_| self.pinned.get()) {
                a.tabs_changed() // la carpeta se recuerda
            }
        }
        self.panel.follow(self.active().session().working_directory());
        self.panel.maybe_changed()
    }
    fn update_panel(&self) {
        let width = self.root.width();
        let auto = self.active().config().git_panel == "auto" && self.panel.has_repo() && width >= 700;
        let show = self.panel_choice.get().unwrap_or(auto);
        if show && !self.panel_placed.replace(true) && width > 0 {
            let w = self.active().config().git_panel_width as i32;
            self.root.set_position((width - w - 1).max(240))
        }
        if self.is_shown() == show {
            return;
        }
        let inside = self.root.root().and_then(|r| r.focus()).is_some_and(|f| f.is_ancestor(&self.panel.root));
        if !show && inside {
            self.active().grab_focus();
        }
        self.panel.root.set_visible(show);
        self.panel.set_visible(show)
    }
    fn split(self: &Rc<Self>, d: Direction) {
        let v = self.active();
        self.splits.set_zoomed(None);
        match TerminalView::new(v.config(), v.session().working_directory(), Some(v.font_size()), None) {
            Ok(n) => {
                self.add(&n);
                self.splits.edit(|t| t.split(v.id(), n.id(), d));
                self.focus(&n)
            }
            Err(e) => self.failed(&e),
        }
    }
    fn failed(&self, e: &std::io::Error) {
        ui::alert(self.window.upgrade().map(|w| w.win.clone().upcast()).as_ref(), "No se pudo abrir el terminal", &e.to_string())
    }
    fn close(self: &Rc<Self>, v: &TerminalView) {
        if self.panes.borrow().len() <= 1 {
            if let Some(w) = self.window.upgrade() {
                w.remove(self)
            }
            return;
        }
        let order = self.splits.tree().map(|t| t.leaves()).unwrap_or_default();
        let at = order.iter().position(|i| *i == v.id()).unwrap_or(0);
        let was_active = *self.active.borrow() == *v;
        self.panes.borrow_mut().retain(|p| p != v);
        if was_active {
            // El foco pasa a un vecino antes de retirar el panel.
            let next = order.iter().rev().skip(order.len() - at).chain(order.iter().skip(at + 1)).find_map(|i| self.pane(*i));
            if let Some(n) = next {
                self.splits.set_zoomed(None);
                self.focus(&n)
            }
        }
        v.shutdown();
        self.splits.remove(v.id());
        self.update_siblings();
        self.follow()
    }
    fn shutdown(&self) {
        self.panel.close();
        self.panes().iter().for_each(|p| p.shutdown())
    }
    fn busy(&self) -> Vec<TerminalView> {
        self.panes().into_iter().filter(is_busy).collect()
    }
}
fn is_busy(v: &TerminalView) -> bool {
    !gtk::subclass::prelude::ObjectSubclassIsExt::imp(v).exited.get() && v.session().is_busy()
}

fn running(v: &TerminalView) -> String {
    format!("«{}» sigue en ejecución y se terminará.", v.session().foreground_name().unwrap_or_else(|| "Un proceso".into()))
}

impl Window {
    pub fn new(app: &Rc<App>, l: Launch) -> Option<Rc<Window>> {
        let config = app.config();
        let win = gtk::ApplicationWindow::builder().application(&app.gtk).title("antTerm").css_classes(["antterm"]).icon_name("dev.antterm.app").build();
        let book = gtk::Notebook::builder().scrollable(true).show_border(false).show_tabs(false).build();
        let bar = gtk::HeaderBar::new();
        let button = |icon: &'static str, tip: &str, action: &str| {
            let b = gtk::Button::builder().child(&ui::icon(icon)).tooltip_text(tip).focus_on_click(false).build();
            b.update_property(&[gtk::accessible::Property::Label(tip)]);
            b.set_action_target_value(Some(&action.to_variant()));
            b.set_action_name(Some("app.do"));
            b
        };
        bar.pack_start(&button("add", "Nueva pestaña", "new_tab"));
        let menu = gtk::MenuButton::builder().icon_name("open-menu-symbolic").tooltip_text("Menú").focus_on_click(false).build();
        menu.update_property(&[gtk::accessible::Property::Label("Menú")]);
        menu.set_menu_model(Some(&ui::main_menu(&config)));
        bar.pack_end(&menu);
        bar.pack_end(&button("panel", "Panel Git", "toggle_git_panel"));
        win.set_titlebar(Some(&bar));
        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        book.set_hexpand(true);
        book.set_size_request(160, -1);
        split.set_vexpand(true);
        win.set_child(Some(&outer));
        let w = Rc::new_cyclic(|me| Window {
            win, book, bar: TabBar::new(me.clone()), split, outer, place: RefCell::default(), menu, tabs: RefCell::default(), closing: Cell::new(false), app: Rc::downgrade(app),
        });
        // Las fijadas que esperaban ventana; las que fallen siguen guardadas.
        if app.windows.borrow().is_empty() {
            let failed: Vec<_> = app.parked.take().into_iter().filter(|s| !w.restore(s)).collect();
            app.parked.replace(failed);
        }
        if w.add_tab(l).is_none() && w.tabs.borrow().is_empty() {
            return None;
        }
        let (cw, ch) = w.current()?.active().content_size(config.window_cols, config.window_rows);
        let side = if config.tab_position == "top" { 0 } else { config.tab_bar_width as i32 + 1 };
        w.win.set_default_size(cw + side, ch + 48);
        w.place_bar(&config);
        // Al cerrarse el menú, el foco vuelve al terminal o al nombre que se empezó a editar desde él.
        let me = Rc::downgrade(&w);
        w.menu.connect_active_notify(move |m| {
            if !m.is_active() {
                let me = me.clone();
                glib::idle_add_local_once(move || me.upgrade().iter().for_each(|w| w.focus_back()));
            }
        });
        // El borde de la barra se arrastra, hasta el ancho máximo.
        let me = Rc::downgrade(&w);
        w.split.connect_position_notify(move |p| {
            let Some(w) = me.upgrade().filter(|_| p.width() > 0) else { return };
            let side = w.place.borrow().0.clone();
            match side.as_str() {
                "left" if p.position() > 400 => p.set_position(400),
                "right" if p.position() < p.width() - 401 => p.set_position(p.width() - 401),
                _ => {}
            }
        });

        let me = Rc::downgrade(&w);
        w.win.connect_close_request(move |_| {
            let Some(w) = me.upgrade() else { return glib::Propagation::Proceed };
            let busy = w.busy();
            if !w.closing.get() && !busy.is_empty() {
                let me = Rc::downgrade(&w);
                w.confirm(busy, move || me.upgrade().iter().for_each(|w| w.force_close()));
                return glib::Propagation::Stop;
            }
            w.bar.end_rename(true);
            let tabs = w.tabs.borrow().clone();
            if let Some(a) = w.app.upgrade() {
                // Recuerda las fijadas antes de cerrar sus shells.
                a.parked.borrow_mut().extend(tabs.iter().filter(|t| t.pinned.get()).map(|t| t.saved()));
                a.windows.borrow_mut().retain(|x| !Rc::ptr_eq(x, &w));
                a.tabs_changed()
            }
            tabs.iter().for_each(|t| t.shutdown());
            glib::Propagation::Proceed
        });
        let me = Rc::downgrade(&w);
        w.win.connect_is_active_notify(move |_| {
            for t in me.upgrade().iter().flat_map(|w| w.tabs.borrow().clone()) {
                t.panes().iter().for_each(|p| p.focus_changed());
                t.panel.refresh()
            }
        });
        let me = Rc::downgrade(&w);
        w.book.connect_switch_page(move |_, _, n| {
            // La página cambia al terminar la señal, y GTK enfocaría entonces el primer panel:
            // se recuerda el que estaba en uso.
            let Some(w) = me.upgrade() else { return };
            let Some(t) = w.tab_at(n) else { return };
            let v = t.active();
            glib::idle_add_local_once(move || {
                w.bar.reload();
                if t.panes().contains(&v) && w.current().is_some_and(|c| Rc::ptr_eq(&c, &t)) && w.bar.entry().is_none() {
                    t.focus(&v);
                    t.update_panel();
                    w.bar.reveal(&t)
                }
            });
        });
        for p in ["default-width", "maximized", "fullscreened"] {
            let me = Rc::downgrade(&w);
            w.win.connect_notify_local(Some(p), move |_, _| {
                let me = me.clone();
                glib::idle_add_local_once(move || me.upgrade().and_then(|w| w.current()).iter().for_each(|t| t.update_panel()));
            });
        }
        app.windows.borrow_mut().push(w.clone());
        w.win.present();
        w.current()?.active().grab_focus();
        Some(w)
    }
    fn focus_back(&self) {
        match (self.bar.entry(), self.current()) {
            (Some(e), _) => drop(e.grab_focus()),
            (_, Some(t)) => drop(t.active().grab_focus()),
            _ => {}
        }
    }
    fn tab_at(&self, n: u32) -> Option<Rc<Tab>> {
        let page = self.book.nth_page(Some(n))?;
        self.tabs.borrow().iter().find(|t| *t.root.upcast_ref::<gtk::Widget>() == page).cloned()
    }
    pub fn current(&self) -> Option<Rc<Tab>> {
        self.tab_at(self.book.current_page()?)
    }
    pub fn add_tab(self: &Rc<Self>, l: Launch) -> Option<()> {
        let app = self.app.upgrade()?;
        let t = match Tab::new(self, app.config(), l) {
            Ok(t) => t,
            Err(e) => {
                ui::alert(Some(self.win.upcast_ref()), "No se pudo abrir el terminal", &e.to_string());
                return None;
            }
        };
        self.insert(&t);
        t.active().grab_focus();
        t.follow();
        Some(())
    }
    /// Detrás de la actual, y siempre después de las fijadas.
    fn insert(self: &Rc<Self>, t: &Rc<Tab>) {
        self.bar.end_rename(true);
        let mut pinned = self.pins();
        pinned.push(t.pinned.get());
        let at = place(&pinned, pinned.len() - 1, self.book.current_page().map_or(pinned.len(), |n| n as usize + 1));
        self.tabs.borrow_mut().insert(at, t.clone());
        let n = self.book.insert_page(&t.root, gtk::Widget::NONE, Some(at as u32));
        self.book.set_current_page(Some(n));
        self.bar.reload()
    }
    /// Abre una fijada guardada; si su carpeta ya no existe, en la personal.
    fn restore(self: &Rc<Self>, s: &SavedTab) -> bool {
        let Some(app) = self.app.upgrade() else { return false };
        let directory = s.directory.clone().filter(|d| std::path::Path::new(d).is_dir());
        let found = directory.is_some();
        match Tab::new(self, app.config(), Launch { directory, ..Default::default() }) {
            Ok(t) => {
                t.name.replace(s.name.clone());
                t.color.set(s.color);
                t.pinned.set(true);
                if !found {
                    t.missing.replace(s.directory.clone());
                }
                self.insert(&t);
                true
            }
            Err(e) => {
                ui::alert(None, "No se pudo abrir una pestaña fijada", &format!("{e}\nSigue guardada para la próxima vez."));
                false
            }
        }
    }
    fn pins(&self) -> Vec<bool> {
        self.tabs.borrow().iter().map(|t| t.pinned.get()).collect()
    }
    pub fn select(&self, t: &Rc<Tab>) {
        self.book.set_current_page(self.book.page_num(&t.root))
    }
    pub fn move_tab(&self, t: &Rc<Tab>, to: usize) {
        let Some(from) = self.tabs.borrow().iter().position(|x| Rc::ptr_eq(x, t)) else { return };
        let at = place(&self.pins(), from, to);
        if at != from {
            let mut tabs = self.tabs.borrow_mut();
            let x = tabs.remove(from);
            tabs.insert(at, x);
            drop(tabs);
            self.book.reorder_child(&t.root, Some(at as u32));
            self.changed()
        }
    }
    pub fn set_pinned(&self, t: &Rc<Tab>, on: bool) {
        t.pinned.set(on);
        let from = self.tabs.borrow().iter().position(|x| Rc::ptr_eq(x, t));
        if let Some(from) = from {
            self.move_tab(t, from)
        }
        self.changed()
    }
    pub fn set_color(&self, t: &Rc<Tab>, c: Option<TabColor>) {
        t.color.set(c);
        self.changed()
    }
    pub fn rename(&self, t: &Rc<Tab>, name: &str) {
        t.name.replace(clean_name(name));
        self.changed()
    }
    fn changed(&self) {
        self.bar.reload();
        self.titles_changed();
        if let Some(a) = self.app.upgrade() {
            a.tabs_changed()
        }
    }
    fn titles_changed(&self) {
        self.bar.update_titles();
        if let Some(t) = self.current() {
            self.win.set_title(Some(&t.title()))
        }
    }
    /// Coloca la barra según la configuración; el ancho arrastrado se respeta si esta no cambia.
    pub fn place_bar(&self, c: &Config) {
        let new = (c.tab_position.clone(), c.tab_bar_width);
        if *self.place.borrow() == new {
            return;
        }
        self.bar.end_rename(true);
        self.place.replace(new);
        if let Some(b) = self.bar.root.parent().and_downcast::<gtk::Box>() {
            b.remove(&self.bar.root)
        }
        self.split.set_start_child(gtk::Widget::NONE);
        self.split.set_end_child(gtk::Widget::NONE);
        if self.split.parent().is_none() {
            self.outer.append(&self.split)
        }
        let (bar, book) = (self.bar.root.upcast_ref::<gtk::Widget>(), self.book.upcast_ref::<gtk::Widget>());
        let (first, second) = match c.tab_position.as_str() {
            "left" => (Some(bar), Some(book)),
            "right" => (Some(book), Some(bar)),
            _ => {
                self.outer.prepend(bar);
                (Some(book), None)
            }
        };
        self.split.set_start_child(first);
        self.split.set_end_child(second);
        let left = c.tab_position == "left";
        self.split.set_resize_start_child(!left);
        self.split.set_resize_end_child(left);
        self.split.set_shrink_start_child(false);
        self.split.set_shrink_end_child(false);
        self.bar.set_vertical(c.tab_position != "top");
        let total = if self.split.width() > 0 { self.split.width() } else { self.win.default_width() };
        match c.tab_position.as_str() {
            "left" => self.split.set_position(c.tab_bar_width as i32),
            "right" => self.split.set_position(total - c.tab_bar_width as i32 - 1),
            _ => {}
        }
        if let Some(t) = self.current() {
            t.active().grab_focus();
        }
    }
    /// Una fijada pregunta siempre; las demás, si algo sigue en marcha.
    pub fn close_tab(self: &Rc<Self>, t: &Rc<Tab>) {
        let (me, tab) = (Rc::downgrade(self), t.clone());
        let go = move || me.upgrade().iter().for_each(|w| w.remove(&tab));
        if !t.pinned.get() {
            return self.confirm(t.busy(), go);
        }
        let busy = t.busy().into_iter().find(|v| v.config().confirm_close).map(|v| format!("\n{}", running(&v))).unwrap_or_default();
        let at = self.current().unwrap_or_else(|| t.clone()).active();
        ui::confirm(&at, &format!("¿Cerrar la pestaña fijada «{}»?", t.title()), &format!("Dejará de abrirse al iniciar antTerm.{busy}"), "Cerrar", go)
    }
    /// Cierra sin preguntar. Si estaba fijada, se olvida.
    pub fn remove(self: &Rc<Self>, t: &Rc<Tab>) {
        let Some(at) = self.tabs.borrow().iter().position(|x| Rc::ptr_eq(x, t)) else { return };
        // Si no, el foco se queda donde estaba: en el nombre que se edita, el panel Git o el buscador.
        let refocus = self.current().is_some_and(|c| Rc::ptr_eq(&c, t)) || self.bar.is_renaming(t);
        self.bar.forget(t);
        t.shutdown();
        self.tabs.borrow_mut().remove(at);
        if self.tabs.borrow().is_empty() {
            return self.force_close();
        }
        self.book.remove_page(self.book.page_num(&t.root));
        self.changed();
        if let Some(t) = self.current().filter(|_| refocus && self.bar.entry().is_none()) {
            t.active().grab_focus();
        }
    }
    pub fn force_close(&self) {
        self.closing.set(true);
        self.win.close()
    }
    pub fn busy(&self) -> Vec<TerminalView> {
        self.tabs.borrow().iter().flat_map(|t| t.busy()).collect()
    }
    pub fn confirm(&self, busy: Vec<TerminalView>, go: impl FnOnce() + 'static) {
        let Some(v) = busy.first().filter(|v| v.config().confirm_close) else { return go() };
        let at = self.current().map(|t| t.active()).unwrap_or_else(|| v.clone());
        ui::confirm(&at, "¿Cerrar?", &running(v), "Cerrar", go)
    }
    pub fn apply(&self, c: &Rc<Config>) {
        self.menu.set_menu_model(Some(&ui::main_menu(c)));
        self.place_bar(c);
        for t in self.tabs.borrow().iter() {
            t.panes().iter().for_each(|p| p.apply(c.clone()));
            t.splits.set_color(ui::divider(t.active().background()));
            t.update_panel()
        }
    }

    pub fn perform(self: &Rc<Self>, name: &str, arg: &str) {
        let Some(t) = self.current() else { return };
        let v = t.active();
        if v.perform(name, arg) {
            return;
        }
        let (n, at) = (self.book.n_pages().max(1), self.book.current_page().unwrap_or(0));
        let select = |i: u32| if i < self.book.n_pages() { self.book.set_current_page(Some(i)) };
        match name {
            "new_split" => t.split(Direction::parse(arg).unwrap_or(if v.width() > v.height() { Direction::Right } else { Direction::Down })),
            "goto_split" => {
                let Some(tree) = t.splits.tree().filter(|_| t.panes.borrow().len() > 1) else { return };
                t.splits.set_zoomed(None);
                let next = match Direction::parse(arg) {
                    Some(d) => tree.neighbor(v.id(), d, t.splits.bounds()),
                    None => {
                        let l = tree.leaves();
                        let i = l.iter().position(|x| *x == v.id()).unwrap_or(0);
                        Some(l[(i + if arg == "previous" { l.len() - 1 } else { 1 }) % l.len()])
                    }
                };
                if let Some(p) = next.and_then(|i| t.pane(i)) {
                    t.focus(&p)
                }
            }
            "resize_split" => {
                if let Some((d, px)) = arg.split_once(',').and_then(|(d, p)| Some((Direction::parse(d)?, p.trim().parse::<f64>().ok()?))) {
                    let b = t.splits.bounds();
                    t.splits.edit(|tree| tree.resize(v.id(), d, px, b))
                }
            }
            "equalize_splits" => t.splits.edit(|tree| tree.equalize()),
            "toggle_split_zoom" => {
                if t.panes.borrow().len() > 1 {
                    t.splits.set_zoomed(if t.splits.zoomed().is_none() { Some(v.id()) } else { None })
                }
            }
            "toggle_git_panel" => {
                t.panel_choice.set(Some(!t.is_shown()));
                t.follow();
                t.update_panel()
            }
            "close_surface" if t.panes.borrow().len() == 1 => self.close_tab(&t),
            "close_surface" => {
                let (tab, view) = (t.clone(), v.clone());
                self.confirm(if is_busy(&v) { vec![v] } else { vec![] }, move || tab.close(&view))
            }
            "close_tab" => self.close_tab(&t),
            "rename_tab" => self.bar.begin_rename(&t),
            "toggle_tab_pin" => self.set_pinned(&t, !t.pinned.get()),
            "tab_color" if arg == "none" => self.set_color(&t, None),
            "tab_color" => {
                if let Some(c) = TabColor::parse(arg) {
                    self.set_color(&t, Some(c))
                }
            }
            "close_window" => self.win.close(),
            "next_tab" => select((at + 1) % n),
            "previous_tab" => select((at + n - 1) % n),
            "last_tab" => select(n - 1),
            "goto_tab" => select(arg.parse::<u32>().unwrap_or(1).saturating_sub(1)),
            "toggle_fullscreen" => self.win.set_fullscreened(!self.win.is_fullscreen()),
            _ => {}
        }
    }
}
