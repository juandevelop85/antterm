//! La barra de pestañas, arriba o en vertical.
use crate::ui;
use crate::window::{Tab, Window};
use antterm_core::TabColor;
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

pub struct TabBar {
    pub root: gtk::ScrolledWindow,
    list: gtk::Box,
    items: RefCell<Vec<Item>>,
    window: Weak<Window>,
    vertical: Cell<bool>,
    renaming: RefCell<Option<(Weak<Tab>, gtk::Entry)>>,
    dragging: RefCell<Option<Weak<Tab>>>,
}
struct Item {
    tab: Weak<Tab>,
    root: gtk::Box,
    label: gtk::Label,
}
fn is(w: &Weak<Tab>, t: &Rc<Tab>) -> bool {
    std::ptr::eq(w.as_ptr(), Rc::as_ptr(t))
}

impl TabBar {
    pub fn new(window: Weak<Window>) -> Rc<TabBar> {
        let list = gtk::Box::builder().css_classes(["ant-tabs"]).accessible_role(gtk::AccessibleRole::TabList).build();
        list.update_property(&[gtk::accessible::Property::Label("Pestañas")]);
        let root = gtk::ScrolledWindow::builder().child(&list).build();
        let b = Rc::new(TabBar {
            root, list, items: RefCell::default(), window, vertical: Cell::new(false), renaming: RefCell::default(), dragging: RefCell::default(),
        });
        let click = gtk::GestureClick::builder().button(0).build();
        let me = Rc::downgrade(&b);
        click.connect_pressed(move |g, n, x, y| {
            let Some(b) = me.upgrade() else { return };
            let Some(t) = b.at(x, y).filter(|t| !b.is_renaming(t)) else { return };
            match g.current_button() {
                // La × es un botón: elegir aquí la pestaña lo quitaría antes de que llegue su clic.
                1 if !b.on_button(x, y) => b.pressed(&t, n),
                3 => b.menu(&t, x, y),
                _ => {}
            }
        });
        b.list.add_controller(click.clone());
        let drag = gtk::GestureDrag::new();
        let me = Rc::downgrade(&b);
        drag.connect_drag_begin(move |_, x, y| {
            if let Some(b) = me.upgrade() {
                b.dragging.replace(b.at(x, y).filter(|_| !b.on_button(x, y)).map(|t| Rc::downgrade(&t)));
            }
        });
        let me = Rc::downgrade(&b);
        drag.connect_drag_update(move |g, dx, dy| {
            let (Some(b), Some((x, y))) = (me.upgrade(), g.start_point()) else { return };
            let t = b.dragging.borrow().as_ref().and_then(|t| t.upgrade());
            if let Some(t) = t.filter(|_| dx.hypot(dy) >= 4.0 && b.renaming.borrow().is_none()) {
                b.drag(&t, x + dx, y + dy)
            }
        });
        b.list.add_controller(drag.clone());
        drag.group_with(&click);
        b
    }
    pub fn set_vertical(&self, on: bool) {
        self.vertical.set(on);
        self.list.set_orientation(if on { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal });
        if on { self.list.add_css_class("vertical") } else { self.list.remove_css_class("vertical") }
        let (h, v) = if on { (gtk::PolicyType::Never, gtk::PolicyType::Automatic) } else { (gtk::PolicyType::External, gtk::PolicyType::Never) };
        self.root.set_policy(h, v);
        self.root.set_size_request(if on { 120 } else { -1 }, -1);
        self.reload()
    }
    /// En vertical, siempre; arriba, solo si dice algo que el título de la ventana no diga.
    pub fn is_needed(&self) -> bool {
        let tabs = self.window.upgrade().map(|w| w.tabs.borrow().clone()).unwrap_or_default();
        self.vertical.get() || tabs.len() > 1 || self.renaming.borrow().is_some() || tabs.iter().any(|t| t.is_marked())
    }
    pub fn is_renaming(&self, t: &Rc<Tab>) -> bool {
        self.renaming.borrow().as_ref().is_some_and(|(r, _)| is(r, t))
    }

    // --- Contenido

    pub fn reload(&self) {
        let Some(w) = self.window.upgrade() else { return };
        // El campo del nombre se conserva: al rehacer la lista perdería el foco y lo escrito.
        let entry = self.renaming.borrow().as_ref().map(|r| r.1.clone());
        if entry.is_some() {
            self.items.borrow_mut().retain(|i| {
                let open = i.tab.upgrade().is_some_and(|t| w.tabs.borrow().iter().any(|x| Rc::ptr_eq(x, &t)));
                if !open {
                    self.list.remove(&i.root)
                }
                open
            });
            return self.update_titles();
        }
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c)
        }
        let (tabs, current, vertical) = (w.tabs.borrow().clone(), w.current(), self.vertical.get());
        let pinned = tabs.iter().filter(|t| t.pinned.get()).count();
        if vertical && pinned > 0 {
            self.list.append(&gtk::Label::builder().label("FIJADAS").xalign(0.0).css_classes(["heading"]).build())
        }
        let mut items = Vec::new();
        for (i, t) in tabs.iter().enumerate() {
            if i == pinned && i > 0 {
                self.list.append(&gtk::Separator::new(if vertical { gtk::Orientation::Horizontal } else { gtk::Orientation::Vertical }))
            }
            let item = self.item(t, current.as_ref().is_some_and(|c| Rc::ptr_eq(c, t)));
            self.list.append(&item.root);
            items.push(item)
        }
        self.items.replace(items);
        let add = gtk::Button::builder().has_frame(false).focus_on_click(false).tooltip_text("Nueva pestaña").build();
        add.update_property(&[gtk::accessible::Property::Label("Nueva pestaña")]);
        let inside = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        inside.append(&ui::icon("add"));
        if vertical {
            inside.append(&gtk::Label::new(Some("Nueva pestaña")))
        }
        add.set_child(Some(&inside));
        add.set_action_target_value(Some(&"new_tab".to_variant()));
        add.set_action_name(Some("app.do"));
        self.list.append(&add);
        self.root.set_visible(self.is_needed())
    }
    fn item(&self, t: &Rc<Tab>, selected: bool) -> Item {
        let title = t.title();
        let root = gtk::Box::builder().spacing(6).css_classes(["tab"]).accessible_role(gtk::AccessibleRole::Tab).build();
        root.update_state(&[gtk::accessible::State::Selected(Some(selected))]);
        if selected {
            root.add_css_class("selected")
        }
        if let Some(c) = t.color.get() {
            root.add_css_class(&format!("tab-{}", c.id()))
        }
        if t.pinned.get() {
            root.append(&ui::icon("pin"))
        }
        let label = gtk::Label::builder().label(&title).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
        if !self.vertical.get() {
            label.set_width_chars(10);
            label.set_max_width_chars(24);
            root.set_hexpand(false);
            root.set_size_request(130, -1)
        }
        root.append(&label);
        if !t.pinned.get() {
            let close = gtk::Button::builder().child(&ui::icon("close")).has_frame(false).focus_on_click(false).valign(gtk::Align::Center).tooltip_text("Cerrar pestaña").build();
            close.update_property(&[gtk::accessible::Property::Label("Cerrar pestaña")]);
            let (w, tab) = (self.window.clone(), Rc::downgrade(t));
            close.connect_clicked(move |_| {
                if let (Some(w), Some(t)) = (w.upgrade(), tab.upgrade()) {
                    w.close_tab(&t)
                }
            });
            root.append(&close)
        }
        let i = Item { tab: Rc::downgrade(t), root, label };
        describe(&i, t);
        i
    }
    pub fn update_titles(&self) {
        for i in self.items.borrow().iter() {
            if let Some(t) = i.tab.upgrade() {
                let title = t.title();
                if i.label.text() != title {
                    i.label.set_text(&title);
                    describe(i, &t)
                }
            }
        }
    }
    fn on_button(&self, x: f64, y: f64) -> bool {
        self.list.pick(x, y, gtk::PickFlags::DEFAULT).is_some_and(|w| w.is::<gtk::Button>() || w.ancestor(gtk::Button::static_type()).is_some())
    }
    fn at(&self, x: f64, y: f64) -> Option<Rc<Tab>> {
        let p = gtk::graphene::Point::new(x as f32, y as f32);
        self.items.borrow().iter().find(|i| i.root.compute_bounds(&self.list).is_some_and(|b| b.contains_point(&p))).and_then(|i| i.tab.upgrade())
    }
    /// Centro de una pestaña y de su franja de color, respecto a `to`. Para las pruebas.
    pub fn spot(&self, t: &Rc<Tab>, to: &impl IsA<gtk::Widget>) -> Option<(gtk::graphene::Rect, bool)> {
        let items = self.items.borrow();
        let i = items.iter().find(|i| is(&i.tab, t))?;
        Some((i.root.compute_bounds(to)?, self.vertical.get()))
    }
    /// Desplaza lo justo para que la pestaña elegida se vea entera.
    pub fn reveal(&self, t: &Rc<Tab>) {
        let Some((b, vertical)) = self.spot(t, &self.list) else { return };
        let (a, from, to) = if vertical { (self.root.vadjustment(), b.y(), b.y() + b.height()) } else { (self.root.hadjustment(), b.x(), b.x() + b.width()) };
        a.clamp_page(from as f64, to as f64)
    }

    // --- Ratón

    pub fn pressed(&self, t: &Rc<Tab>, clicks: i32) {
        if clicks == 2 {
            return self.begin_rename(t);
        }
        self.end_rename(true);
        if let Some(w) = self.window.upgrade() {
            w.select(t)
        }
    }
    pub fn drag(&self, t: &Rc<Tab>, x: f64, y: f64) {
        let before = |i: &&Item| {
            let Some(b) = i.root.compute_bounds(&self.list) else { return false };
            !is(&i.tab, t) && if self.vertical.get() { ((b.y() + b.height() / 2.0) as f64) < y } else { ((b.x() + b.width() / 2.0) as f64) < x }
        };
        let to = self.items.borrow().iter().filter(before).count();
        if let Some(w) = self.window.upgrade() {
            w.move_tab(t, to)
        }
    }
    fn menu(&self, t: &Rc<Tab>, x: f64, y: f64) {
        let (menu, m) = (gio::Menu::new(), gio::Menu::new());
        m.append(Some("Renombrar…"), Some("tab.rename"));
        let colors = gio::Menu::new();
        TabColor::ALL.iter().for_each(|c| colors.append(Some(c.label()), Some(&format!("tab.color::{}", c.id()))));
        let none = gio::Menu::new();
        none.append(Some("Ninguno"), Some("tab.color::none"));
        colors.append_section(None, &none);
        m.append_submenu(Some("Color"), &colors);
        m.append(Some(if t.pinned.get() { "Soltar pestaña" } else { "Fijar pestaña" }), Some("tab.pin"));
        let end = gio::Menu::new();
        end.append(Some("Cerrar pestaña"), Some("tab.close"));
        menu.append_section(None, &m);
        menu.append_section(None, &end);

        let group = gio::SimpleActionGroup::new();
        let color = gio::SimpleAction::new_stateful("color", Some(glib::VariantTy::STRING), &t.color.get().map_or("none", |c| c.id()).to_variant());
        for (name, a) in [("rename", gio::SimpleAction::new("rename", None)), ("pin", gio::SimpleAction::new("pin", None)), ("close", gio::SimpleAction::new("close", None)), ("color", color)] {
            let (w, tab) = (self.window.clone(), Rc::downgrade(t));
            a.connect_activate(move |_, v| {
                let (Some(w), Some(t)) = (w.upgrade(), tab.upgrade()) else { return };
                match name {
                    // Cuando el menú ya se ha cerrado: al hacerlo devuelve el foco y terminaría la edición.
                    "rename" => drop(glib::timeout_add_local_once(std::time::Duration::from_millis(60), move || w.bar.begin_rename(&t))),
                    "pin" => w.set_pinned(&t, !t.pinned.get()),
                    "close" => w.close_tab(&t),
                    _ => w.set_color(&t, v.and_then(|v| v.str()).and_then(TabColor::parse)),
                }
            });
            group.add_action(&a)
        }
        let p = gtk::PopoverMenu::from_model_full(&menu, gtk::PopoverMenuFlags::NESTED);
        p.insert_action_group("tab", Some(&group));
        // Fuera de la barra: su lista se rehace, y un `ScrolledWindow` no recoloca los menús que cuelgan de él.
        let Some(outer) = self.window.upgrade().map(|w| w.outer.clone()) else { return };
        p.set_parent(&outer);
        p.set_has_arrow(false);
        p.set_halign(gtk::Align::Start);
        let at = self.list.compute_point(&outer, &gtk::graphene::Point::new(x as f32, y as f32)).unwrap_or_else(gtk::graphene::Point::zero);
        p.set_pointing_to(Some(&gdk::Rectangle::new(at.x() as i32, at.y() as i32, 1, 1)));
        let w = self.window.clone();
        p.connect_closed(move |p| {
            let (p, w) = (p.clone(), w.clone());
            glib::idle_add_local_once(move || {
                p.unparent();
                // El foco estaba en el menú: vuelve al terminal.
                if let Some(t) = w.upgrade().filter(|w| w.bar.entry().is_none()).and_then(|w| w.current()) {
                    t.active().grab_focus();
                }
            });
        });
        p.popup()
    }

    // --- Nombre

    pub fn begin_rename(&self, t: &Rc<Tab>) {
        self.end_rename(true);
        let entry = gtk::Entry::builder().text(t.name.borrow().as_deref().unwrap_or("")).placeholder_text(t.automatic_title()).hexpand(true).has_frame(false).width_chars(8).build();
        entry.update_property(&[gtk::accessible::Property::Label("Nombre de la pestaña")]);
        {
            let items = self.items.borrow();
            let Some(i) = items.iter().find(|i| is(&i.tab, t)) else { return };
            i.root.insert_child_after(&entry, Some(&i.label));
            i.label.set_visible(false);
        }
        ui::compose(&entry);
        let (w, tab) = (self.window.clone(), Rc::downgrade(t));
        // Solo si sigue siendo este campo: puede haberse cerrado ya, o haber otro.
        let end = move |e: &gtk::Entry, save: bool| {
            if let Some(w) = w.upgrade().filter(|w| w.bar.renaming.borrow().as_ref().is_some_and(|(t, x)| t.ptr_eq(&tab) && x == e)) {
                w.bar.end_rename(save)
            }
        };
        let f = end.clone();
        entry.connect_activate(move |e| f(e, true));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let f = end.clone();
        keys.connect_key_pressed(glib::clone!(#[weak] entry, #[upgrade_or] glib::Propagation::Proceed, move |_, k, _, _| {
            if k != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            f(&entry, false);
            glib::Propagation::Stop
        }));
        entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(#[weak] entry, move |_| {
            // Cambiar de ventana no termina la edición; y se espera, porque aquí GTK aún está moviendo el foco.
            let f = end.clone();
            glib::idle_add_local_once(move || {
                let inside = entry.root().and_then(|r| r.focus()).is_some_and(|w| w == entry || w.is_ancestor(&entry));
                if !inside {
                    f(&entry, true)
                }
            });
        }));
        entry.add_controller(focus);
        self.renaming.replace(Some((Rc::downgrade(t), entry.clone())));
        self.root.set_visible(true);
        entry.grab_focus();
    }
    pub fn end_rename(&self, save: bool) {
        let Some((tab, entry)) = self.renaming.take() else { return };
        let text = entry.text();
        let focused = entry.root().and_then(|r| r.focus()).is_some_and(|w| w == entry || w.is_ancestor(&entry));
        let Some(w) = self.window.upgrade() else { return };
        if let Some(t) = w.current().filter(|_| focused) {
            t.active().grab_focus();
        }
        match tab.upgrade().filter(|_| save) {
            Some(t) => w.rename(&t, &text),
            None => self.reload(),
        }
    }
    /// El campo del nombre, si se está editando. Para las pruebas.
    pub fn entry(&self) -> Option<gtk::Entry> {
        self.renaming.borrow().as_ref().map(|r| r.1.clone())
    }
    /// Olvida la edición de una pestaña que se cierra.
    pub fn forget(&self, t: &Rc<Tab>) {
        if self.is_renaming(t) {
            self.end_rename(false)
        }
    }
}
fn describe(i: &Item, t: &Rc<Tab>) {
    let title = t.title();
    let color = t.color.get().map_or(String::new(), |c| format!(", {}", c.label().to_lowercase()));
    i.root.set_tooltip_text(Some(&title));
    i.root.update_property(&[gtk::accessible::Property::Label(&format!("{title}{}{color}", if t.pinned.get() { ", fijada" } else { "" }))])
}
