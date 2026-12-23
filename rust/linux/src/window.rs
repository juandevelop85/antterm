//! Ventanas, pestañas y acciones.
use crate::panel::GitPanel;
use crate::split::SplitContainer;
use crate::ui;
use crate::view::{TerminalView, ViewEvent};
use crate::App;
use antterm_core::session::home;
use antterm_core::split::{Direction, SplitTree};
use antterm_core::Config;
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

pub struct Tab {
    pub root: gtk::Paned,
    pub splits: SplitContainer,
    pub panel: Rc<GitPanel>,
    panes: RefCell<Vec<TerminalView>>,
    active: RefCell<TerminalView>,
    label: gtk::Label,
    /// None: según la configuración; si el usuario usa el atajo, manda su elección.
    panel_choice: Cell<Option<bool>>,
    panel_placed: Cell<bool>,
    window: Weak<Window>,
}
pub struct Window {
    pub win: gtk::ApplicationWindow,
    book: gtk::Notebook,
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
        let v = TerminalView::new(config.clone(), l.directory, l.font_size, l.command)?;
        let splits = SplitContainer::new();
        let panel = GitPanel::new(config.git_pull_requests);
        let root = gtk::Paned::builder().orientation(gtk::Orientation::Horizontal).start_child(&splits).end_child(&panel.root).build();
        root.set_resize_end_child(false);
        root.set_shrink_start_child(false);
        root.set_shrink_end_child(false);
        panel.root.set_visible(false);
        let label = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::Middle).width_chars(14).max_width_chars(28).hexpand(true).build();
        let t = Rc::new(Tab {
            root, splits, panel, panes: RefCell::default(), active: RefCell::new(v.clone()), label, panel_choice: Cell::new(None),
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
                ViewEvent::Exited => t.close(v),
            }
        });
        self.update_siblings()
    }
    fn update_siblings(&self) {
        let p = self.panes();
        p.iter().for_each(|v| v.set_siblings(p.len() > 1))
    }
    pub fn title(&self) -> String {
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
        let title = self.title();
        self.label.set_text(&title);
        if let Some(w) = self.window.upgrade() {
            if w.current().is_some_and(|t| std::ptr::eq(&*t, self)) {
                w.win.set_title(Some(&title))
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
        win.set_child(Some(&book));
        let w = Rc::new(Window { win, book, menu, tabs: RefCell::default(), closing: Cell::new(false), app: Rc::downgrade(app) });
        w.add_tab(l)?;
        let (cw, ch) = w.current()?.active().content_size(config.window_cols, config.window_rows);
        w.win.set_default_size(cw, ch + 48);

        let me = Rc::downgrade(&w);
        w.win.connect_close_request(move |_| {
            let Some(w) = me.upgrade() else { return glib::Propagation::Proceed };
            let busy = w.busy();
            if !w.closing.get() && !busy.is_empty() {
                let me = Rc::downgrade(&w);
                w.confirm(busy, move || me.upgrade().iter().for_each(|w| w.force_close()));
                return glib::Propagation::Stop;
            }
            w.tabs.borrow().iter().for_each(|t| t.shutdown());
            if let Some(a) = w.app.upgrade() {
                a.windows.borrow_mut().retain(|x| !Rc::ptr_eq(x, &w))
            }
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
            let Some(t) = me.upgrade().and_then(|w| w.tab_at(n)) else { return };
            let v = t.active();
            glib::idle_add_local_once(move || {
                if t.panes().contains(&v) {
                    t.focus(&v)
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
        let close = gtk::Button::builder().icon_name("window-close-symbolic").has_frame(false).focus_on_click(false).tooltip_text("Cerrar pestaña").build();
        close.update_property(&[gtk::accessible::Property::Label("Cerrar pestaña")]);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        head.append(&t.label);
        head.append(&close);
        let (me, tab) = (Rc::downgrade(self), Rc::downgrade(&t));
        close.connect_clicked(move |_| {
            if let (Some(w), Some(t)) = (me.upgrade(), tab.upgrade()) {
                w.close_tab(&t)
            }
        });
        self.tabs.borrow_mut().push(t.clone());
        let n = self.book.insert_page(&t.root, Some(&head), self.book.current_page().map(|n| n + 1));
        self.book.set_tab_reorderable(&t.root, true);
        self.book.set_show_tabs(self.book.n_pages() > 1);
        self.book.set_current_page(Some(n));
        t.active().grab_focus();
        t.follow();
        Some(())
    }
    fn close_tab(self: &Rc<Self>, t: &Rc<Tab>) {
        let (me, tab) = (Rc::downgrade(self), t.clone());
        self.confirm(t.busy(), move || me.upgrade().iter().for_each(|w| w.remove(&tab)))
    }
    fn remove(self: &Rc<Self>, t: &Rc<Tab>) {
        if self.tabs.borrow().len() <= 1 {
            return self.force_close();
        }
        t.shutdown();
        self.tabs.borrow_mut().retain(|x| !Rc::ptr_eq(x, t));
        self.book.remove_page(self.book.page_num(&t.root));
        self.book.set_show_tabs(self.book.n_pages() > 1);
        if let Some(t) = self.current() {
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
        let name = v.session().foreground_name().unwrap_or_else(|| "Un proceso".into());
        let at = self.current().map(|t| t.active()).unwrap_or_else(|| v.clone());
        ui::confirm(&at, "¿Cerrar?", &format!("«{name}» sigue en ejecución y se terminará."), "Cerrar", go)
    }
    pub fn apply(&self, c: &Rc<Config>) {
        self.menu.set_menu_model(Some(&ui::main_menu(c)));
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
            "close_surface" => {
                let (tab, view) = (t.clone(), v.clone());
                self.confirm(if is_busy(&v) { vec![v] } else { vec![] }, move || tab.close(&view))
            }
            "close_tab" => self.close_tab(&t),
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
