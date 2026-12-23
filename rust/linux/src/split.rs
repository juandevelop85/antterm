//! Contenedor que coloca los paneles según el `SplitTree` y permite arrastrar divisores.
use crate::draw::rgba;
use antterm_core::split::{Axis, Divider, PaneId, Rect, SplitTree};
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

#[derive(Default)]
pub struct Imp {
    tree: RefCell<Option<SplitTree>>,
    zoomed: Cell<Option<PaneId>>,
    children: RefCell<HashMap<PaneId, gtk::Widget>>,
    color: Cell<u32>,
    dragging: Cell<Option<(u64, Axis, Rect)>>,
    /// El puntero está sobre un divisor.
    resizing: Cell<bool>,
}
#[glib::object_subclass]
impl ObjectSubclass for Imp {
    const NAME: &'static str = "AntSplitContainer";
    type Type = SplitContainer;
    type ParentType = gtk::Widget;
}
impl ObjectImpl for Imp {
    fn dispose(&self) {
        self.children.borrow_mut().clear();
        while let Some(c) = self.obj().first_child() {
            c.unparent()
        }
    }
}
impl WidgetImpl for Imp {
    fn measure(&self, o: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
        // GTK exige medir a los hijos antes de colocarlos.
        self.children.borrow().values().for_each(|c| {
            c.measure(o, -1);
        });
        (60, 60, -1, -1)
    }
    fn size_allocate(&self, w: i32, h: i32, _: i32) {
        let tree = self.tree.borrow();
        let Some(tree) = tree.as_ref() else { return };
        let (panes, children) = (tree.layout(Rect::new(0.0, 0.0, w as f64, h as f64)).0, self.children.borrow());
        for (id, r) in panes {
            let Some(c) = children.get(&id) else { continue };
            let r = match self.zoomed.get() {
                Some(z) if z != id => {
                    c.set_child_visible(false);
                    continue;
                }
                Some(_) => Rect::new(0.0, 0.0, w as f64, h as f64),
                None => r,
            };
            c.set_child_visible(true);
            let (x, y) = (r.x.round(), r.y.round());
            let min = |o| c.measure(o, -1).0;
            let size = |a: f64, b: f64, o| ((b.round() - a) as i32).max(min(o));
            let at = gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32));
            c.allocate(size(x, r.right(), gtk::Orientation::Horizontal), size(y, r.bottom(), gtk::Orientation::Vertical), -1, Some(at))
        }
    }
    fn snapshot(&self, s: &gtk::Snapshot) {
        self.parent_snapshot(s);
        for d in self.obj().dividers() {
            let r = d.rect;
            s.append_color(&rgba(self.color.get(), 1.0), &crate::draw::rect(r.x.round(), r.y.round(), r.w, r.h))
        }
    }
}
glib::wrapper! {
    pub struct SplitContainer(ObjectSubclass<Imp>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
impl SplitContainer {
    pub fn new() -> Self {
        let s: Self = glib::Object::builder().property("hexpand", true).property("vexpand", true).build();
        s.set_overflow(gtk::Overflow::Hidden);
        let d = gtk::GestureDrag::new();
        d.set_propagation_phase(gtk::PropagationPhase::Capture);
        d.connect_drag_begin(glib::clone!(#[weak] s, move |g, x, y| {
            let hit = s.divider_at(x, y).map(|d| (d.key, d.axis, d.parent));
            s.imp().dragging.set(hit);
            g.set_state(if hit.is_some() { gtk::EventSequenceState::Claimed } else { gtk::EventSequenceState::Denied });
        }));
        d.connect_drag_update(glib::clone!(#[weak] s, move |g, dx, dy| {
            let (Some((key, axis, p)), Some((x, y))) = (s.imp().dragging.get(), g.start_point()) else { return };
            let ratio = if axis == Axis::Horizontal { (x + dx - p.x) / p.w } else { (y + dy - p.y) / p.h };
            s.edit(|t| t.set_ratio(key, ratio))
        }));
        d.connect_drag_end(glib::clone!(#[weak] s, move |_, _, _| s.imp().dragging.set(None)));
        s.add_controller(d);
        let m = gtk::EventControllerMotion::new();
        // En la fase de burbuja: se ejecuta después de que el panel ponga su propio cursor.
        m.connect_motion(glib::clone!(#[weak] s, move |_, x, y| {
            let name = s.divider_at(x, y).map(|d| if d.axis == Axis::Horizontal { "col-resize" } else { "row-resize" });
            s.set_cursor_from_name(name);
            // El cursor del hijo tiene prioridad: cerca del divisor se le quita. No se desactiva el
            // hijo (`can_target`) porque un clic inmediatamente posterior no le llegaría.
            if s.imp().resizing.replace(name.is_some()) || name.is_some() {
                for c in s.imp().children.borrow().values() {
                    c.set_cursor_from_name(if name.is_some() { None } else { Some("text") })
                }
            }
        }));
        s.add_controller(m);
        s
    }
    pub fn add(&self, id: PaneId, w: &impl IsA<gtk::Widget>) {
        w.as_ref().set_parent(self);
        self.imp().children.borrow_mut().insert(id, w.as_ref().clone());
    }
    pub fn remove(&self, id: PaneId) {
        let w = self.imp().children.borrow_mut().remove(&id);
        if let Some(w) = w {
            w.unparent()
        }
        let t = self.imp().tree.take().and_then(|t| t.removing(id));
        self.imp().tree.replace(t);
        self.set_zoomed(None)
    }
    pub fn set_tree(&self, t: SplitTree) {
        self.imp().tree.replace(Some(t));
        self.queue_allocate()
    }
    pub fn edit(&self, f: impl FnOnce(&mut SplitTree)) {
        if let Some(t) = self.imp().tree.borrow_mut().as_mut() {
            f(t)
        }
        self.queue_allocate();
        self.queue_draw()
    }
    pub fn tree(&self) -> Option<SplitTree> {
        self.imp().tree.borrow().clone()
    }
    pub fn bounds(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width() as f64, self.height() as f64)
    }
    pub fn zoomed(&self) -> Option<PaneId> {
        self.imp().zoomed.get()
    }
    pub fn set_zoomed(&self, z: Option<PaneId>) {
        self.imp().zoomed.set(z);
        self.queue_allocate();
        self.queue_draw()
    }
    pub fn set_color(&self, c: u32) {
        self.imp().color.set(c);
        self.queue_draw()
    }
    fn dividers(&self) -> Vec<Divider> {
        if self.zoomed().is_some() {
            return Vec::new();
        }
        self.imp().tree.borrow().as_ref().map_or(Vec::new(), |t| t.layout(self.bounds()).1)
    }
    fn divider_at(&self, x: f64, y: f64) -> Option<Divider> {
        self.dividers().into_iter().find(|d| {
            let (mx, my) = if d.axis == Axis::Horizontal { (3.0, 0.0) } else { (0.0, 3.0) };
            x >= d.rect.x - mx && x <= d.rect.right() + mx && y >= d.rect.y - my && y <= d.rect.bottom() + my
        })
    }
}
