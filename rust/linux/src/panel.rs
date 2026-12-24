//! Panel Git: origen de la rama, grafo, cambios y pull request. Git corre siempre en otro hilo.
use crate::ui;
use antterm_core::git::{self, command::login_path, pr, *};
use gtk::{gdk, gio, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, PartialEq, Debug)]
pub enum PrState {
    Unknown,
    Loading,
    None,
    Found(PullRequest),
    Failed(String),
}
struct State {
    repo: Option<Repository>,
    snap: RepoSnapshot,
    rows: Vec<GraphRow>,
    busy: Option<String>,
    notice: Option<(String, bool)>,
    scope: GraphScope,
    pr: PrState,
    pr_key: String,
    directory: Option<String>,
    limit: usize,
    chosen_base: HashMap<String, String>,
    /// El borrador de commit pertenece a su repositorio.
    draft_root: String,
    before_amend: String,
}
struct Item {
    commit: Commit,
    row: GraphRow,
    own: bool,
    fork: bool,
    head: bool,
    plain: bool,
}
enum Entry {
    Header { title: &'static str, count: usize, staged: bool },
    File { file: FileChange, staged: bool },
    More(usize),
}

struct Widgets {
    pages: gtk::Stack,
    name: gtk::Label,
    spinner: gtk::Spinner,
    more: gtk::MenuButton,
    branch: gtk::MenuButton,
    branch_label: gtk::Label,
    fetch: gtk::Button,
    pull: gtk::Button,
    push: gtk::Button,
    origin: gtk::Box,
    lanes: gtk::DrawingArea,
    base: gtk::MenuButton,
    fork: gtk::Label,
    update: gtk::MenuButton,
    counts: gtk::Label,
    banner: gtk::Box,
    banner_text: gtk::Label,
    go_on: gtk::Button,
    skip: gtk::Button,
    tabs: gtk::Stack,
    tab_buttons: Vec<gtk::ToggleButton>,
    scope: gtk::MenuButton,
    selected: gtk::Label,
    commits: gio::ListStore,
    selection: gtk::MultiSelection,
    load_more: gtk::Button,
    empty: gtk::Label,
    actions: gtk::Box,
    pick: gtk::Button,
    one: Vec<gtk::Button>,
    files: gio::ListStore,
    clean: gtk::Label,
    message: gtk::TextView,
    hint: gtk::Label,
    amend: gtk::CheckButton,
    length: gtk::Label,
    commit: gtk::Button,
    commit_push: gtk::Button,
    pr_box: gtk::Box,
    form: gtk::Box,
    form_title: gtk::Label,
    form_note: gtk::Label,
    title: gtk::Entry,
    body: gtk::TextView,
    draft: gtk::CheckButton,
    create: gtk::Button,
    status: gtk::Box,
}
pub struct GitPanel {
    pub root: gtk::Box,
    w: Widgets,
    s: RefCell<State>,
    pull_requests: bool,
    visible: Cell<bool>,
    updating: Cell<bool>,
    refreshing: Cell<bool>,
    again: Cell<bool>,
    delayed: Cell<bool>,
    last: Cell<(Option<Instant>, Duration)>,
    /// Las órdenes de Git de un panel van de una en una.
    lock: Arc<Mutex<()>>,
    monitors: RefCell<Vec<gio::FileMonitor>>,
    poll: RefCell<Option<glib::SourceId>>,
    changed: RefCell<Option<Rc<dyn Fn()>>>,
    focus: RefCell<Option<Rc<dyn Fn()>>>,
}

const LANES: [(f64, f64, f64); 8] = [
    (0.21, 0.52, 0.89), (1.0, 0.47, 0.0), (0.2, 0.75, 0.42), (0.6, 0.35, 0.8), (0.93, 0.35, 0.6), (0.15, 0.65, 0.68), (0.85, 0.65, 0.05), (0.88, 0.2, 0.22),
];
const ROW: i32 = 38;
const STEP: f64 = 12.0;

fn vbox(gap: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, gap)
}
fn hbox(gap: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, gap)
}
fn margins(w: &impl IsA<gtk::Widget>, x: i32, y: i32) {
    let w = w.as_ref();
    w.set_margin_start(x);
    w.set_margin_end(x);
    w.set_margin_top(y);
    w.set_margin_bottom(y)
}
fn label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).ellipsize(pango::EllipsizeMode::End).css_classes(classes.to_vec()).build()
}
fn wrapped(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(pango::WrapMode::WordChar).css_classes(classes.to_vec()).build()
}
/// Botón que ejecuta una orden del panel.
fn button(text: &str, order: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    order_of(&b, order);
    b
}
fn order_of(b: &gtk::Button, order: &str) {
    // Sin `set_action_name`: GTK volvería a activar el botón por su cuenta.
    let v = order.to_variant();
    b.connect_clicked(move |b| drop(b.activate_action("git.do", Some(&v))));
}
fn named(b: &impl IsA<gtk::Accessible>, name: &str) {
    b.as_ref().update_property(&[gtk::accessible::Property::Label(name)])
}
fn menu_button(text: &str) -> gtk::MenuButton {
    let b = gtk::MenuButton::builder().has_frame(false).build();
    b.set_child(Some(&label(text, &[])));
    b
}
fn menu_text(b: &gtk::MenuButton, text: &str) {
    if let Some(l) = b.child().and_downcast::<gtk::Label>() {
        l.set_text(text)
    }
}
/// (título, orden); una orden vacía deja la opción desactivada.
fn section(items: &[(String, String)]) -> gio::Menu {
    let m = gio::Menu::new();
    for (title, order) in items {
        // «_» marcaría un acceso con teclado.
        let i = gio::MenuItem::new(Some(&title.replace('_', "__")), None);
        i.set_action_and_target_value(Some(if order.is_empty() { "git.none" } else { "git.do" }), Some(&order.to_variant()));
        m.append_item(&i)
    }
    m
}
fn when(on: bool, title: impl Into<String>, order: &str) -> (String, String) {
    (title.into(), if on { order.into() } else { String::new() })
}
fn text_of(v: &gtk::TextView) -> String {
    let b = v.buffer();
    b.text(&b.start_iter(), &b.end_iter(), true).into()
}
fn age(date: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let s = now - date;
    let (n, unit) = match s {
        ..60 => return "ahora".into(),
        60..3600 => (s / 60, "min"),
        3600..86400 => (s / 3600, "h"),
        86400..604800 => (s / 86400, "d"),
        604800..2592000 => (s / 604800, "sem"),
        2592000..31536000 => (s / 2592000, if s / 2592000 == 1 { "mes" } else { "meses" }),
        _ => (s / 31536000, if s / 31536000 == 1 { "año" } else { "años" }),
    };
    format!("hace {n} {unit}")
}
fn ink(c: &gtk::cairo::Context, i: usize) {
    let (r, g, b) = LANES[i % LANES.len()];
    c.set_source_rgb(r, g, b)
}

impl GitPanel {
    pub fn new(pull_requests: bool) -> Rc<Self> {
        let root = vbox(0);
        root.add_css_class("ant-git");
        root.set_size_request(280, -1);
        root.set_overflow(gtk::Overflow::Hidden);
        let p = Rc::new_cyclic(|me: &Weak<GitPanel>| GitPanel {
            w: build(&root, me), root, pull_requests, visible: Cell::default(), updating: Cell::default(), refreshing: Cell::default(), again: Cell::default(),
            delayed: Cell::default(), last: Cell::default(), lock: Arc::default(), monitors: RefCell::default(), poll: RefCell::default(),
            changed: RefCell::default(), focus: RefCell::default(),
            s: RefCell::new(State {
                repo: None, snap: RepoSnapshot::default(), rows: vec![], busy: None, notice: None, scope: GraphScope::Branch, pr: PrState::Unknown,
                pr_key: String::new(), directory: None, limit: 200, chosen_base: HashMap::new(), draft_root: String::new(), before_amend: String::new(),
            }),
        });
        let group = gio::SimpleActionGroup::new();
        let run = gio::SimpleAction::new("do", Some(glib::VariantTy::STRING));
        let me = Rc::downgrade(&p);
        run.connect_activate(move |_, v| {
            if let (Some(p), Some(s)) = (me.upgrade(), v.and_then(|v| v.str())) {
                p.perform(s)
            }
        });
        let none = gio::SimpleAction::new("none", Some(glib::VariantTy::STRING));
        none.set_enabled(false);
        group.add_action(&run);
        group.add_action(&none);
        p.root.insert_action_group("git", Some(&group));

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let me = Rc::downgrade(&p);
        keys.connect_key_pressed(move |_, k, _, s| {
            let Some(p) = me.upgrade() else { return glib::Propagation::Proceed };
            match k {
                gdk::Key::Escape => {
                    let f = p.focus.borrow().clone();
                    f.iter().for_each(|f| f())
                }
                gdk::Key::Return | gdk::Key::KP_Enter if s.contains(gdk::ModifierType::CONTROL_MASK) && p.tab() == "changes" => p.commit(false),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        p.root.add_controller(keys);
        p.update(true);
        p
    }
    pub fn set_repository_changed(&self, f: impl Fn() + 'static) {
        self.changed.replace(Some(Rc::new(f)));
    }
    pub fn set_focus_terminal(&self, f: impl Fn() + 'static) {
        self.focus.replace(Some(Rc::new(f)));
    }
    pub fn close(&self) {
        self.changed.replace(None);
        self.focus.replace(None);
        self.monitors.borrow_mut().clear();
        if let Some(p) = self.poll.take() {
            p.remove()
        }
    }
    pub fn has_repo(&self) -> bool {
        self.s.borrow().repo.is_some()
    }
    pub fn set_visible(self: &Rc<Self>, v: bool) {
        if self.visible.replace(v) != v && v {
            self.refresh();
            self.load_pr()
        }
    }
    pub fn snapshot(&self) -> RepoSnapshot {
        self.s.borrow().snap.clone()
    }
    pub fn notice(&self) -> Option<(String, bool)> {
        self.s.borrow().notice.clone()
    }
    pub fn pr_state(&self) -> PrState {
        self.s.borrow().pr.clone()
    }
    pub fn is_idle(&self) -> bool {
        self.s.borrow().busy.is_none() && !self.refreshing.get()
    }
    fn tab(&self) -> String {
        self.w.tabs.visible_child_name().map(|s| s.into()).unwrap_or_default()
    }
    fn is_window_active(&self) -> bool {
        self.root.root().and_downcast::<gtk::Window>().is_some_and(|w| w.is_active())
    }

    /// Ejecuta `job` en otro hilo y entrega el resultado en el de la interfaz.
    fn background<T: Send + 'static>(self: &Rc<Self>, exclusive: bool, job: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&Rc<Self>, T) + 'static) {
        let (me, lock) = (Rc::downgrade(self), self.lock.clone());
        glib::spawn_future_local(async move {
            let r = gio::spawn_blocking(move || {
                let _g = exclusive.then(|| lock.lock().unwrap_or_else(|e| e.into_inner()));
                job()
            })
            .await;
            if let (Some(p), Ok(r)) = (me.upgrade(), r) {
                then(&p, r)
            }
        });
    }

    // --- Seguimiento del directorio

    pub fn follow(self: &Rc<Self>, dir: Option<String>) {
        let Some(dir) = dir else { return };
        if self.s.borrow().directory.as_ref() == Some(&dir) {
            return;
        }
        self.s.borrow_mut().directory = Some(dir.clone());
        let d = dir.clone();
        self.background(true, move || Repository::discover(&d), move |p, r| {
            let same = |a: &Option<Repository>| a.as_ref().map(|r| (&r.root, &r.git_dir)) == r.as_ref().map(|r| (&r.root, &r.git_dir));
            if p.s.borrow().directory.as_ref() != Some(&dir) || same(&p.s.borrow().repo) {
                return;
            }
            p.open(r)
        })
    }
    fn open(self: &Rc<Self>, r: Option<Repository>) {
        let fresh = {
            let mut s = self.s.borrow_mut();
            (s.snap, s.rows, s.notice, s.pr, s.scope, s.limit) = (RepoSnapshot::default(), vec![], None, PrState::Unknown, GraphScope::Branch, 200);
            s.pr_key.clear();
            s.chosen_base.clear();
            s.repo = r.clone();
            let root = r.as_ref().map(|r| r.root.clone()).unwrap_or_default();
            r.is_some() && std::mem::replace(&mut s.draft_root, root.clone()) != root
        };
        if fresh {
            self.updating.set(true);
            self.w.amend.set_active(false);
            self.updating.set(false);
            self.w.message.buffer().set_text("");
            self.w.title.set_text("");
            self.w.body.buffer().set_text("")
        }
        self.watch(r);
        self.update(true);
        let f = self.changed.borrow().clone();
        f.iter().for_each(|f| f());
        self.refresh()
    }
    /// Vigila los metadatos de Git al momento. Los archivos de trabajo se consultan cada pocos segundos con la
    /// ventana activa y tras cada salida del terminal: vigilar árboles enteros agotaría los inotify del sistema.
    fn watch(self: &Rc<Self>, r: Option<Repository>) {
        self.monitors.borrow_mut().clear();
        if let Some(p) = self.poll.take() {
            p.remove()
        }
        let Some(r) = r else { return };
        let dirs: HashSet<String> = [r.root.clone(), r.git_dir.clone(), r.common_dir.clone(), r.common_dir + "/refs/heads"].into();
        for d in dirs {
            if let Ok(m) = gio::File::for_path(d).monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
                let me = Rc::downgrade(self);
                m.connect_changed(move |_, _, _, _| me.upgrade().iter().for_each(|p| p.maybe_changed()));
                self.monitors.borrow_mut().push(m)
            }
        }
        let me = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local(3, move || {
            let Some(p) = me.upgrade() else { return glib::ControlFlow::Break };
            if p.is_window_active() {
                p.maybe_changed()
            }
            glib::ControlFlow::Continue
        });
        self.poll.replace(Some(id));
    }
    /// Agrupa ráfagas (npm install, compilaciones) según lo que cueste leer el repositorio.
    pub fn maybe_changed(self: &Rc<Self>) {
        if !self.visible.get() || !self.has_repo() || self.delayed.replace(true) {
            return;
        }
        let (at, spent) = self.last.get();
        let pause = Duration::from_secs(1).max(spent * 4);
        let wait = at.map_or(Duration::ZERO, |t| pause.saturating_sub(t.elapsed())).max(Duration::from_millis(200));
        let me = Rc::downgrade(self);
        glib::timeout_add_local_once(wait, move || {
            if let Some(p) = me.upgrade() {
                p.delayed.set(false);
                p.refresh()
            }
        });
    }
    pub fn refresh(self: &Rc<Self>) {
        if !self.visible.get() {
            return;
        }
        let s = self.s.borrow();
        let Some(repo) = s.repo.clone() else { return };
        if self.refreshing.replace(true) {
            return self.again.set(true);
        }
        let (scope, limit) = (s.scope.clone(), s.limit);
        let base = s.snap.branch.as_ref().and_then(|b| s.chosen_base.get(b).cloned());
        drop(s);
        let root = repo.git_dir.clone();
        let job = move || {
            let t = Instant::now();
            let s = repo.snapshot(&scope, limit, base.as_deref());
            let rows = s.as_ref().map(|s| git::layout(&s.commits)).unwrap_or_default();
            (s, rows, t.elapsed())
        };
        self.background(true, job, move |p, (snap, rows, spent)| {
            p.refreshing.set(false);
            p.last.set((Some(Instant::now()), spent));
            let same = p.s.borrow().repo.as_ref().is_some_and(|r| r.git_dir == root);
            if same {
                match snap {
                    Some(n) if n != p.s.borrow().snap => {
                        let mut s = p.s.borrow_mut();
                        (s.snap, s.rows) = (n, rows);
                        drop(s);
                        p.update(true)
                    }
                    Some(_) => {}
                    None => {
                        p.s.borrow_mut().notice = Some(("No se pudo leer el repositorio.".into(), true));
                        p.update(false)
                    }
                }
                p.load_pr()
            }
            if p.again.replace(false) || !same {
                p.refresh()
            }
        })
    }

    // --- Ejecución

    fn run(self: &Rc<Self>, title: &str, done: &str, body: impl FnOnce(&Repository) -> CommandResult + Send + 'static, then: impl FnOnce(&Rc<Self>, &CommandResult) + 'static) {
        let Some(mut repo) = self.s.borrow().repo.clone() else { return };
        if self.s.borrow().busy.is_some() {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            (s.busy, s.notice) = (Some(title.into()), None)
        }
        self.update(false);
        let (root, done) = (repo.git_dir.clone(), done.to_string());
        let job = move || {
            repo.environment = vec![("PATH".into(), login_path().into())];
            body(&repo)
        };
        self.background(true, job, move |p, r| {
            p.s.borrow_mut().busy = None;
            if p.s.borrow().repo.as_ref().is_some_and(|r| r.git_dir == root) {
                p.s.borrow_mut().notice = if !r.ok() { Some((r.message(), true)) } else { (!done.is_empty()).then_some((done, false)) };
                then(p, &r)
            }
            p.update(false);
            p.refresh()
        })
    }
    /// Acción que puede acabar en conflicto: si falla, enseña los cambios.
    fn run_merge(self: &Rc<Self>, title: &str, done: &str, body: impl FnOnce(&Repository) -> CommandResult + Send + 'static) {
        self.run(title, done, body, |p, r| if !r.ok() { p.show_tab("changes") })
    }
    fn confirm(self: &Rc<Self>, title: &str, text: &str, button: &str, go: impl FnOnce(&Rc<Self>) + 'static) {
        let me = Rc::downgrade(self);
        ui::confirm(&self.root, title, text, button, move || {
            if let Some(p) = me.upgrade() {
                go(&p)
            }
        })
    }

    /// Selección en orden cronológico (el grafo va de reciente a antiguo).
    pub fn selected(&self) -> Vec<Commit> {
        let s = self.s.borrow();
        s.snap.commits.iter().enumerate().filter(|(i, _)| self.w.selection.is_selected(*i as u32)).map(|(_, c)| c.clone()).rev().collect()
    }
    pub fn select(&self, hashes: &[&str]) {
        self.w.selection.unselect_all();
        for (i, c) in self.s.borrow().snap.commits.iter().enumerate() {
            if hashes.contains(&c.id.as_str()) {
                self.w.selection.select_item(i as u32, false);
            }
        }
    }
    fn files(&self, staged: bool) -> Vec<FileChange> {
        let s = &self.s.borrow().snap;
        if staged { s.staged() } else { s.unstaged() }
    }
    fn can_commit(&self) -> bool {
        let s = self.s.borrow();
        s.busy.is_none() && !text_of(&self.w.message).trim().is_empty() && s.snap.conflicts() == 0
            && (self.w.amend.is_active() || !s.snap.staged().is_empty() || s.snap.operation == Some(Operation::Merge))
    }
    fn commit(self: &Rc<Self>, push: bool) {
        if !self.can_commit() {
            return;
        }
        let (m, a) = (text_of(&self.w.message), self.w.amend.is_active());
        self.run("Creando commit…", "Commit creado.", move |r| r.commit(&m, a), move |p, r| {
            if !r.ok() {
                return;
            }
            p.updating.set(true);
            p.w.amend.set_active(false);
            p.updating.set(false);
            p.w.message.buffer().set_text("");
            if push {
                p.perform("push")
            }
        })
    }
    fn amend_changed(self: &Rc<Self>) {
        if self.updating.get() {
            return;
        }
        let Some(repo) = self.s.borrow().repo.clone() else { return };
        if !self.w.amend.is_active() {
            let old = std::mem::take(&mut self.s.borrow_mut().before_amend);
            self.w.message.buffer().set_text(&old);
            return self.update(false);
        }
        self.s.borrow_mut().before_amend = text_of(&self.w.message);
        self.background(true, move || repo.last_message(), |p, m| {
            if p.w.amend.is_active() {
                p.w.message.buffer().set_text(&m)
            }
            p.update(false)
        })
    }
    fn show_text(self: &Rc<Self>, title: String, job: impl FnOnce(&Repository) -> String + Send + 'static) {
        let Some(repo) = self.s.borrow().repo.clone() else { return };
        self.background(true, move || job(&repo), move |p, t| {
            ui::show_diff(&p.root, &title, &t);
        })
    }
    fn show_tab(&self, name: &str) {
        self.w.tabs.set_visible_child_name(name);
        for (b, n) in self.w.tab_buttons.iter().zip(["graph", "changes", "pr"]) {
            b.set_active(n == name)
        }
    }

    /// Punto único de entrada de botones y menús: «verbo» o «verbo|dato».
    pub fn perform(self: &Rc<Self>, order: &str) {
        let (verb, arg) = order.split_once('|').unwrap_or((order, ""));
        let snap = self.snapshot();
        let commit = || snap.commits.iter().find(|c| c.id == arg).cloned();
        let nothing = |_: &Rc<Self>, _: &CommandResult| {};
        match verb {
            "tab" => self.show_tab(arg),
            "refresh" => {
                self.refresh();
                self.reload_pr()
            }
            "dismiss" => {
                self.s.borrow_mut().notice = None;
                self.update(false)
            }
            // Remoto
            "fetch" => self.run("Descargando…", "Actualizado con el remoto.", |r| r.fetch(), nothing),
            "pull" => {
                let m = match arg {
                    "rebase" => PullMode::Rebase,
                    "merge" => PullMode::Merge,
                    _ => PullMode::FfOnly,
                };
                self.run_merge("Integrando cambios…", "Rama actualizada.", move |r| r.pull(m))
            }
            "push" => self.run("Publicando…", "Rama publicada.", fresh_push, |p, _| p.reload_pr()),
            "force-push" => {
                let b = snap.branch.clone().unwrap_or_default();
                let text = "Reescribe la rama remota. Se usa --force-with-lease: se rechazará si alguien ha publicado cambios que no tienes.";
                self.confirm(&format!("¿Forzar el push de «{b}»?"), text, "Forzar push", move |p| p.run("Publicando…", "Rama publicada.", move |r| r.push(&snap, true), nothing))
            }
            // Historia
            "undo" => {
                let warn = if snap.is_published() && snap.ahead == 0 { "\n\nYa está publicado: después tendrás que forzar el push." } else { "" };
                let text = format!("Sus cambios quedarán preparados para volver a confirmarlos.{warn}");
                self.confirm("¿Deshacer el último commit?", &text, "Deshacer", move |p| p.run("Deshaciendo…", "Commit deshecho; los cambios siguen preparados.", |r| r.undo_commit(), nothing))
            }
            "stash" => self.run("Guardando en stash…", "Cambios guardados en el stash.", |r| r.stash(), nothing),
            "stash-pop" => self.run_merge("Recuperando stash…", "Stash recuperado.", |r| r.stash_pop()),
            "switch" => {
                let (kind, name) = arg.split_once('|').unwrap_or(("local", arg));
                let b = Branch { name: name.into(), is_remote: kind == "remote" };
                let locals: Vec<String> = snap.branches.iter().filter(|b| !b.is_remote).map(|b| b.name.clone()).collect();
                self.run("Cambiando de rama…", "", move |r| r.switch_to(&b, &locals), nothing)
            }
            "branch" => {
                let at = commit();
                let from = at.as_ref().map_or(snap.branch.clone().unwrap_or("HEAD".into()), |c| format!("{} — {}", c.short(), c.subject));
                let me = Rc::downgrade(self);
                ui::ask(&self.root, "Nueva rama", &format!("Desde {from}"), "Crear", move |n| {
                    let (at, done) = (at.as_ref().map(|c| c.id.clone()), format!("Estás en «{n}»."));
                    if let Some(p) = me.upgrade() {
                        p.run("Creando rama…", &done, move |r| r.create_branch(&n, at.as_deref()), |_, _| {})
                    }
                })
            }
            "detach" => {
                let Some(c) = commit() else { return };
                let text = "HEAD quedará fuera de cualquier rama. Crea una si vas a hacer commits.";
                self.confirm(&format!("¿Ir a {}?", c.short()), text, "Ir al commit", move |p| p.run("Cambiando…", "", move |r| r.detach(&c.id), nothing))
            }
            "pick" => {
                let c = if arg.is_empty() { self.selected() } else { commit().into_iter().collect() };
                if c.is_empty() {
                    return;
                }
                let done = if c.len() == 1 { format!("Aplicado {}.", c[0].short()) } else { format!("{} commits aplicados.", c.len()) };
                self.run("Cherry-pick…", &done, move |r| r.cherry_pick(&c), |p, r| {
                    if r.ok() { p.w.selection.unselect_all(); } else { p.show_tab("changes") }
                })
            }
            "revert" => {
                let c = if arg.is_empty() { self.selected() } else { commit().into_iter().collect() };
                if c.is_empty() {
                    return;
                }
                let title = if c.len() == 1 { format!("¿Revertir {}?", c[0].short()) } else { format!("¿Revertir {} commits?", c.len()) };
                self.confirm(&title, "Se crearán commits nuevos que deshacen los cambios.", "Revertir", move |p| p.run_merge("Revirtiendo…", "Cambios revertidos.", move |r| r.revert(&c)))
            }
            "show" => {
                let c = if arg.is_empty() { self.selected().pop() } else { commit() };
                if let Some(c) = c {
                    self.show_text(format!("{} — {}", c.short(), c.subject), move |r| r.show(&c.id))
                }
            }
            "branch-selected" => {
                if let Some(c) = self.selected().pop() {
                    self.perform(&format!("branch|{}", c.id))
                }
            }
            "copy" => self.root.clipboard().set_text(arg),
            // Origen
            "base" => {
                if let Some(b) = snap.branch {
                    let mut s = self.s.borrow_mut();
                    if arg.is_empty() { s.chosen_base.remove(&b); } else { s.chosen_base.insert(b, arg.into()); }
                }
                self.refresh()
            }
            "rebase" => {
                let Some(b) = snap.base.clone() else { return };
                let warn = if snap.is_published() { " Como ya está publicada, después tendrás que forzar el push." } else { "" };
                let text = format!("Reescribe los {} commits propios de la rama.{warn}", b.ahead);
                self.confirm(&format!("¿Rebase sobre {}?", b.name), &text, "Rebase", move |p| p.run_merge("Rebase…", &format!("Rama al día con {}.", b.name), move |r| r.rebase(&b.name)))
            }
            "merge" => {
                let Some(b) = snap.base else { return };
                self.run_merge(&format!("Fusionando {}…", b.name), &format!("{} fusionada.", b.name), move |r| r.merge(&b.name))
            }
            "resolve" => {
                let Some(op) = snap.operation else { return };
                let step = match arg {
                    "skip" => Step::Skip,
                    "abort" => Step::Abort,
                    _ => Step::Continue,
                };
                let title = format!("{} --{arg}…", op.verb());
                let go = move |p: &Rc<Self>| p.run(&title, "", move |r| r.resolve(op, step), nothing);
                if step == Step::Abort {
                    self.confirm(&format!("¿Abortar {}?", op.verb()), "Se perderán las resoluciones de conflictos hechas hasta ahora.", "Abortar", go)
                } else {
                    go(self)
                }
            }
            "scope" => {
                let s = match arg.split_once('|') {
                    Some((_, b)) => GraphScope::Compare(b.into()),
                    None if arg == "all" => GraphScope::All,
                    None => GraphScope::Branch,
                };
                {
                    let mut st = self.s.borrow_mut();
                    (st.scope, st.limit) = (s, 200)
                }
                self.w.selection.unselect_all();
                self.update(false);
                self.refresh()
            }
            "more" => {
                self.s.borrow_mut().limit += 300;
                self.refresh()
            }
            // Cambios
            "stage-all" => self.run("Preparando…", "", |r| r.stage_all(), nothing),
            "unstage-all" => {
                let (c, h) = (self.files(true), snap.head.is_some());
                self.run("Quitando…", "", move |r| r.unstage(&c, h), nothing)
            }
            "stage" | "unstage" | "discard" | "diff" | "diff-staged" => {
                let staged = matches!(verb, "unstage" | "diff-staged");
                let Some(c) = self.files(staged).into_iter().find(|c| c.path == arg) else { return };
                match verb {
                    "stage" => self.run("Preparando…", "", move |r| r.stage(&[c]), nothing),
                    "unstage" => {
                        let h = snap.head.is_some();
                        self.run("Quitando…", "", move |r| r.unstage(&[c], h), nothing)
                    }
                    "discard" => {
                        let (title, text) = if c.is_untracked {
                            (format!("¿Mover «{}» a la papelera?", c.path), "Git no guarda copia de este archivo.")
                        } else {
                            (format!("¿Descartar los cambios de «{}»?", c.path), "Se perderán los cambios sin preparar. No se puede deshacer.")
                        };
                        self.confirm(&title, text, "Descartar", move |p| p.run("Descartando…", "", move |r| r.discard(&c), nothing))
                    }
                    _ => self.show_text(c.path.clone(), move |r| r.diff(&c, staged)),
                }
            }
            "commit" => self.commit(false),
            "commit-push" => self.commit(true),
            // Pull request
            "pr-reload" => self.reload_pr(),
            "pr-create" => self.create_pr(),
            "web" => {
                if arg.starts_with("https://") {
                    let w = self.root.root().and_downcast::<gtk::Window>();
                    gtk::UriLauncher::new(arg).launch(w.as_ref(), gio::Cancellable::NONE, |_| {})
                }
            }
            _ => {}
        }
    }

    // --- Pull requests

    fn host(&self) -> Option<RemoteHost> {
        self.s.borrow().snap.remote_url.as_deref().and_then(RemoteHost::parse)
    }
    fn uses_gh(&self) -> bool {
        self.pull_requests && pr::gh_path().is_some() && self.host().is_some_and(|h| h.is_github())
    }
    /// Rama de destino, sin el prefijo del remoto.
    fn pr_base(&self) -> String {
        let s = &self.s.borrow().snap;
        let Some(b) = s.base.as_ref().map(|b| b.name.as_str()) else { return "main".into() };
        s.remote.as_ref().and_then(|r| b.strip_prefix(&format!("{r}/"))).unwrap_or(b).into()
    }
    fn reload_pr(self: &Rc<Self>) {
        self.s.borrow_mut().pr_key.clear();
        self.load_pr()
    }
    fn load_pr(self: &Rc<Self>) {
        let uses = self.uses_gh();
        let mut s = self.s.borrow_mut();
        let (true, true, Some(mut repo), Some(branch), true) = (self.visible.get(), uses, s.repo.clone(), s.snap.branch.clone(), s.snap.base.is_some()) else {
            s.pr_key.clear();
            if s.pr != PrState::Unknown {
                s.pr = PrState::Unknown;
                drop(s);
                self.update_pr()
            }
            return;
        };
        let key = format!("{}|{branch}", repo.root);
        if key == s.pr_key {
            return;
        }
        s.pr_key.clone_from(&key);
        s.pr = PrState::Loading;
        drop(s);
        self.update_pr();
        // Sin el cerrojo de Git: la red no debe retrasar el resto del panel.
        let job = move || {
            repo.environment = vec![("PATH".into(), login_path().into())];
            pr::current(&repo, &branch)
        };
        self.background(false, job, move |p, r| {
            if p.s.borrow().pr_key != key {
                return;
            }
            p.s.borrow_mut().pr = match r {
                Lookup::None => PrState::None,
                Lookup::Found(x) => PrState::Found(x),
                Lookup::Failed(m) => PrState::Failed(m),
            };
            p.update_pr()
        })
    }
    /// Propone título y descripción a partir de los commits propios.
    fn fill_pr(&self) {
        let s = &self.s.borrow().snap;
        let own: Vec<_> = s.commits.iter().filter(|c| s.own.contains(&c.id)).map(|c| c.subject.clone()).collect();
        if self.w.title.text().is_empty() {
            let from_branch = s.branch.as_deref().unwrap_or("").rsplit('/').next().unwrap_or("").replace('-', " ");
            self.w.title.set_text(if own.len() == 1 { &own[0] } else { &from_branch })
        }
        if text_of(&self.w.body).is_empty() && own.len() > 1 {
            self.w.body.buffer().set_text(&own.iter().rev().map(|c| format!("- {c}")).collect::<Vec<_>>().join("\n"))
        }
    }
    fn create_pr(self: &Rc<Self>) {
        let Some(b) = self.s.borrow().snap.branch.clone() else { return };
        let (title, body, draft, base) = (self.w.title.text().trim().to_string(), text_of(&self.w.body), self.w.draft.is_active(), self.pr_base());
        if title.is_empty() {
            return;
        }
        let place = self.host().map_or("GitHub".into(), |h| h.path);
        let text = format!("Se publicará «{b}» y se abrirá una PR{} hacia «{base}».", if draft { " en borrador" } else { "" });
        self.confirm(&format!("¿Crear la PR en {place}?"), &text, "Crear PR", move |p| {
            let job = move |r: &Repository| {
                let x = fresh_push(r);
                if x.ok() { pr::create(r, &b, &base, &title, &body, draft) } else { x }
            };
            p.run("Creando PR…", "PR creada.", job, |p, r| {
                if r.ok() {
                    p.w.title.set_text("");
                    p.w.body.buffer().set_text("")
                }
                p.reload_pr()
            })
        })
    }

    // --- Refresco de la vista

    /// `lists`: también las listas de commits y archivos, que solo cambian con el repositorio.
    fn update(&self, lists: bool) {
        let w = &self.w;
        let s = self.s.borrow();
        let n = &s.snap;
        w.pages.set_visible_child_name(if s.repo.is_some() { "repo" } else { "empty" });
        let idle = s.busy.is_none();
        w.name.set_text(s.repo.as_ref().and_then(|r| r.root.rsplit('/').next()).unwrap_or(""));
        w.spinner.set_visible(!idle);
        w.spinner.set_spinning(!idle);
        let head = n.head.as_deref().and_then(|h| h.get(..7)).unwrap_or("");
        w.branch_label.set_text(&n.branch.clone().unwrap_or(format!("HEAD suelto en {head}")));
        w.fetch.set_sensitive(idle && n.remote.is_some());
        w.pull.set_sensitive(idle && n.upstream.is_some());
        w.pull.set_label(&if n.behind > 0 { format!("Pull ↓{}", n.behind) } else { "Pull".into() });
        w.push.set_sensitive(idle && n.remote.is_some() && n.branch.is_some() && n.head.is_some());
        w.push.set_label(&if !n.is_published() { "Publicar rama".into() } else if n.ahead > 0 { format!("Push ↑{}", n.ahead) } else { "Push".into() });

        w.origin.set_visible(n.base.is_some());
        if let Some(b) = &n.base {
            menu_text(&w.base, &format!("{} ▾", b.name));
            w.fork.set_text(&format!("en {}", b.merge_base.get(..7).unwrap_or("")));
            w.update.set_visible(b.behind > 0);
            w.update.set_sensitive(idle && n.operation.is_none());
            let own = if b.ahead == 1 { "commit propio" } else { "commits propios" };
            w.counts.set_text(&format!("{} {own} · {} por detrás{}", b.ahead, b.behind, if b.source == BaseSource::DefaultBranch { " · origen supuesto" } else { "" }));
            w.lanes.queue_draw()
        }
        w.banner.set_visible(n.operation.is_some());
        if let Some(op) = n.operation {
            let c = n.conflicts();
            w.banner_text.set_text(&format!("{} en curso{}", op.verb(), if c > 0 { format!(" · {c} en conflicto") } else { String::new() }));
            w.go_on.set_sensitive(idle && c == 0);
            w.skip.set_visible(op != Operation::Merge)
        }
        w.tab_buttons[1].set_label(&if n.changes.is_empty() { "Cambios".into() } else { format!("Cambios ({})", n.changes.len()) });
        menu_text(&w.scope, &match &s.scope {
            GraphScope::Branch => "Rama actual y su origen ▾".into(),
            GraphScope::All => "Todas las ramas ▾".into(),
            GraphScope::Compare(b) => format!("Comparando con {b} ▾"),
        });
        w.load_more.set_visible(n.has_more);
        w.empty.set_visible(s.repo.is_some() && n.head.is_none());
        w.clean.set_visible(n.changes.is_empty());

        while let Some(c) = w.status.first_child() {
            w.status.remove(&c)
        }
        w.status.set_visible(!idle || s.notice.is_some());
        if let Some(b) = &s.busy {
            w.status.append(&label(b, &["dim-label"]))
        } else if let Some((text, bad)) = &s.notice {
            let mark = label(if *bad { "✕" } else { "✓" }, &[if *bad { "fg-red" } else { "fg-green" }]);
            mark.set_valign(gtk::Align::Start);
            let t = wrapped(text, &[]);
            t.set_selectable(true);
            t.set_can_focus(false);
            t.set_hexpand(true);
            t.set_valign(gtk::Align::Start);
            let sc = gtk::ScrolledWindow::builder().child(&t).hexpand(true).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(110).build();
            let x = gtk::Button::builder().icon_name("window-close-symbolic").has_frame(false).valign(gtk::Align::Start).build();
            named(&x, "Cerrar aviso");
            order_of(&x, "dismiss");
            w.status.append(&mark);
            if *bad { w.status.append(&sc) } else { sc.set_child(gtk::Widget::NONE); w.status.append(&t) }
            w.status.append(&x)
        }

        if lists {
            self.fill_menus(&s);
            let picked: HashSet<String> = (0..w.commits.n_items())
                .filter(|i| w.selection.is_selected(*i))
                .filter_map(|i| w.commits.item(i).and_downcast::<glib::BoxedAnyObject>())
                .map(|o| o.borrow::<Item>().commit.id.clone())
                .collect();
            let items: Vec<_> = n.commits.iter().zip(&s.rows).map(|(c, r)| {
                glib::BoxedAnyObject::new(Item {
                    own: n.own.contains(&c.id), fork: n.base.as_ref().is_some_and(|b| b.merge_base == c.id), head: n.head.as_ref() == Some(&c.id),
                    plain: n.base.is_none(), commit: c.clone(), row: r.clone(),
                })
            }).collect();
            let mut files = Vec::new();
            for (title, list, staged) in [("Preparados", n.staged(), true), ("Sin preparar", n.unstaged(), false)] {
                if list.is_empty() {
                    continue;
                }
                files.push(glib::BoxedAnyObject::new(Entry::Header { title, count: list.len(), staged }));
                let extra = list.len().saturating_sub(2000);
                files.extend(list.into_iter().take(2000).map(|file| glib::BoxedAnyObject::new(Entry::File { file, staged })));
                if extra > 0 {
                    files.push(glib::BoxedAnyObject::new(Entry::More(extra)))
                }
            }
            let again: Vec<u32> = n.commits.iter().enumerate().filter(|(_, c)| picked.contains(&c.id)).map(|(i, _)| i as u32).collect();
            drop(s);
            w.commits.splice(0, w.commits.n_items(), &items);
            w.files.splice(0, w.files.n_items(), &files);
            for i in again {
                w.selection.select_item(i, false);
            }
        } else {
            drop(s)
        }
        self.update_selection();
        self.update_message();
        self.update_pr()
    }
    fn update_selection(&self) {
        let c = self.selected();
        let s = self.s.borrow();
        self.w.actions.set_visible(!c.is_empty());
        self.w.actions.set_sensitive(s.busy.is_none() && s.snap.operation.is_none());
        self.w.selected.set_text(&if c.is_empty() { String::new() } else { format!("{} sel.", c.len()) });
        let here = c.iter().all(|c| s.snap.own.contains(&c.id) || s.snap.head.as_ref() == Some(&c.id));
        self.w.pick.set_label(&if c.len() > 1 { format!("Cherry-pick ({})", c.len()) } else { "Cherry-pick".into() });
        self.w.pick.set_sensitive(!here);
        self.w.pick.set_tooltip_text(Some(if here { "Ya está en tu rama" } else { "Aplicar en la rama actual, del más antiguo al más reciente" }));
        self.w.one.iter().for_each(|b| b.set_visible(c.len() == 1))
    }
    fn update_message(&self) {
        let (w, m) = (&self.w, text_of(&self.w.message));
        w.hint.set_visible(m.is_empty());
        let first = m.lines().next().unwrap_or("").chars().count();
        w.length.set_text(&if first > 50 { first.to_string() } else { String::new() });
        w.length.set_css_classes(if first > 72 { &["fg-orange"] } else { &["dim-label"] });
        let ok = self.can_commit();
        let s = &self.s.borrow().snap;
        w.amend.set_sensitive(s.head.is_some());
        w.commit.set_sensitive(ok);
        w.commit_push.set_sensitive(ok && s.remote.is_some() && s.branch.is_some() && !w.amend.is_active())
    }
    fn fill_menus(&self, s: &State) {
        let (w, n) = (&self.w, &s.snap);
        let up = n.upstream.is_some();
        let first = n.commits.iter().find(|c| Some(&c.id) == n.head.as_ref()).is_none_or(|c| c.parents.is_empty());
        let m = gio::Menu::new();
        m.append_section(None, &section(&[when(true, "Actualizar panel", "refresh")]));
        m.append_section(None, &section(&[
            when(up, "Pull con rebase", "pull|rebase"), when(up, "Pull con merge", "pull|merge"), when(n.is_published(), "Forzar push…", "force-push"),
        ]));
        m.append_section(None, &section(&[
            when(!n.changes.is_empty() && n.head.is_some(), "Guardar cambios en stash", "stash"),
            when(n.stashes > 0, format!("Recuperar último stash ({})", n.stashes), "stash-pop"),
            when(!first, "Deshacer último commit…", "undo"),
        ]));
        w.more.set_menu_model(Some(&m));

        let others: Vec<&Branch> = n.branches.iter().filter(|b| Some(&b.name) != n.branch.as_ref()).collect();
        let list = |remote: bool| -> Vec<_> {
            let kind = if remote { "remote" } else { "local" };
            others.iter().filter(|b| b.is_remote == remote).take(30).map(|b| (b.name.clone(), format!("switch|{kind}|{}", b.name))).collect()
        };
        let m = gio::Menu::new();
        m.append_section(None, &section(&[when(true, "Nueva rama…", "branch")]));
        for (title, l) in [("Locales", list(false)), ("Remotas", list(true))] {
            if !l.is_empty() {
                m.append_section(Some(title), &section(&l))
            }
        }
        w.branch.set_menu_model(Some(&m));

        let each = |f: &str| section(&others.iter().take(40).map(|b| (b.name.clone(), format!("{f}{}", b.name))).collect::<Vec<_>>());
        let m = gio::Menu::new();
        m.append_section(None, &section(&[when(true, "Detectar automáticamente", "base|")]));
        m.append_section(Some("Elegir origen"), &each("base|"));
        w.base.set_menu_model(Some(&m));
        let b = n.base.as_ref().map(|b| b.name.clone()).unwrap_or_default();
        w.update.set_menu_model(Some(&section(&[(format!("Rebase sobre {b}…"), "rebase".into()), (format!("Fusionar {b} aquí"), "merge".into())])));
        let m = gio::Menu::new();
        m.append_section(None, &section(&[when(true, "Rama actual y su origen", "scope|branch"), when(true, "Todas las ramas", "scope|all")]));
        m.append_section(Some("Comparar con"), &each("scope|compare|"));
        w.scope.set_menu_model(Some(&m))
    }
    fn update_pr(&self) {
        let (host, uses, base) = (self.host(), self.uses_gh(), self.pr_base());
        let b = &self.w.pr_box;
        while let Some(c) = b.first_child() {
            b.remove(&c)
        }
        let (state, n, busy) = { let s = self.s.borrow(); (s.pr.clone(), s.snap.clone(), s.busy.is_some()) };
        let info = |t: &str| b.append(&wrapped(t, &["dim-label"]));
        let web = n.branch.as_ref().and_then(|x| host.as_ref()?.new_request_url(x, &base));
        let in_browser = || web.as_ref().map(|u| button("Crear en el navegador", &format!("web|{u}")));
        let mut form = false;
        if host.is_none() {
            info("El remoto no es un servicio web reconocido, así que no hay PR que mostrar.")
        } else if n.branch.is_none() || n.base.is_none() {
            info("Cambia a una rama de trabajo para ver o crear su PR.")
        } else if !uses {
            info("Para gestionar la PR aquí hace falta GitHub y la herramienta «gh».");
            in_browser().iter().for_each(|x| b.append(x))
        } else {
            match state {
                PrState::Unknown | PrState::Loading => info("Consultando GitHub…"),
                PrState::None => form = true,
                PrState::Failed(e) => {
                    b.append(&label("No se pudo consultar GitHub", &["fg-orange"]));
                    info(&e);
                    let row = hbox(6);
                    row.append(&button("Reintentar", "pr-reload"));
                    in_browser().iter().for_each(|x| row.append(x));
                    b.append(&row)
                }
                PrState::Found(p) => {
                    b.append(&card(&p));
                    form = p.state != "OPEN"
                }
            }
        }
        let w = &self.w;
        w.form.set_visible(form);
        if form {
            self.fill_pr();
            let ahead = n.base.as_ref().map_or(0, |b| b.ahead);
            w.form_title.set_text(&format!("Nueva PR: {} → {base}", n.branch.unwrap_or_default()));
            w.form_note.set_visible(ahead == 0);
            w.create.set_sensitive(!busy && ahead > 0 && !w.title.text().trim().is_empty())
        }
    }

    // --- Filas

    fn commit_row(self: &Rc<Self>, i: &Item) -> gtk::Widget {
        let c = &i.commit;
        let row = hbox(6);
        row.set_height_request(ROW);
        let g = gtk::DrawingArea::builder().content_width((i.row.width.clamp(1, 9) as f64 * STEP) as i32 + 6).content_height(ROW).overflow(gtk::Overflow::Hidden).build();
        let (lanes, head, merge) = (i.row.clone(), i.head, c.parents.len() > 1);
        g.set_draw_func(move |a, c, _, h| {
            let (x, h) = (|i: usize| i as f64 * STEP + 9.0, h as f64);
            let mid = h / 2.0;
            c.set_line_width(2.0);
            for s in &lanes.segments {
                let (ax, ay, bx, by) = (x(s.from), if s.top { 0.0 } else { mid }, x(s.to), if s.top { mid } else { h });
                ink(c, s.color);
                c.move_to(ax, ay);
                c.curve_to(ax, (ay + by) / 2.0, bx, (ay + by) / 2.0, bx, by);
                let _ = c.stroke();
            }
            c.arc(x(lanes.column), mid, 5.0, 0.0, std::f64::consts::TAU);
            if head {
                c.set_source_rgb(1.0, 1.0, 1.0)
            } else if merge {
                let dark = a.color().red() > 0.5;
                let v = if dark { 0.12 } else { 0.97 };
                c.set_source_rgb(v, v, v)
            } else {
                ink(c, lanes.color)
            }
            let _ = c.fill_preserve();
            ink(c, lanes.color);
            let _ = c.stroke();
        });
        row.append(&g);
        let top = hbox(4);
        let chip = |t: &str, color: &str| top.append(&gtk::Label::builder().label(t).ellipsize(pango::EllipsizeMode::Middle).max_width_chars(16).css_classes(["chip", color]).build());
        if i.fork {
            chip("origen", "orange")
        }
        for r in c.refs.iter().take(2) {
            chip(&r.name, match r.kind {
                RefKind::Head => "blue",
                RefKind::Local => "green",
                RefKind::Tag => "yellow",
                RefKind::Remote => "gray",
            })
        }
        if c.refs.len() > 2 {
            top.append(&label(&format!("+{}", c.refs.len() - 2), &["meta"]))
        }
        let subject = label(&c.subject, if i.own { &["own"] } else if i.plain { &[] } else { &["dim-label"] });
        subject.set_hexpand(true);
        top.append(&subject);
        let text = vbox(1);
        text.set_valign(gtk::Align::Center);
        text.set_hexpand(true);
        text.append(&top);
        text.append(&label(&format!("{} · {} · {}", c.short(), c.author, age(c.date)), &["meta"]));
        row.append(&text);
        row.set_tooltip_text(Some("Clic: seleccionar · Ctrl+clic: varios · doble clic: ver cambios"));

        let click = gtk::GestureClick::builder().button(3).build();
        let id = c.id.clone();
        click.connect_pressed(glib::clone!(#[weak] row, move |_, _, x, y| {
            let o = |t: &str, v: &str| (t.to_string(), format!("{v}|{id}"));
            let m = gio::Menu::new();
            m.append_section(None, &section(&[o("Ver cambios", "show"), o("Copiar hash", "copy")]));
            m.append_section(None, &section(&[o("Cherry-pick aquí", "pick"), o("Revertir…", "revert"), o("Nueva rama desde aquí…", "branch"), o("Ir a este commit…", "detach")]));
            let p = gtk::PopoverMenu::from_model(Some(&m));
            p.set_parent(&row);
            p.set_has_arrow(false);
            p.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            p.connect_closed(|p| {
                let p = p.clone();
                glib::idle_add_local_once(move || p.unparent());
            });
            p.popup()
        }));
        row.add_controller(click);
        row.upcast()
    }
}

/// Relee antes de publicar: puede venir justo después de un commit.
fn fresh_push(r: &Repository) -> CommandResult {
    match r.snapshot(&GraphScope::Branch, 1, None) {
        Some(s) => r.push(&s, false),
        None => CommandResult::failure(1, "No se pudo leer el repositorio."),
    }
}

fn file_row(e: &Entry) -> gtk::Widget {
    let row = hbox(6);
    match e {
        Entry::Header { title, count, staged } => {
            row.set_margin_top(6);
            let t = label(&format!("{title} ({count})"), &["small", "own", "dim-label"]);
            t.set_hexpand(true);
            let b = button(if *staged { "Quitar todo" } else { "Preparar todo" }, if *staged { "unstage-all" } else { "stage-all" });
            b.set_has_frame(false);
            b.add_css_class("small");
            row.append(&t);
            row.append(&b)
        }
        Entry::More(n) => row.append(&label(&format!("… y {n} más"), &["dim-label"])),
        Entry::File { file: f, staged } => {
            let letter = if f.is_conflict { '!' } else if f.is_untracked { 'N' } else if *staged { f.index } else { f.worktree };
            let color = match letter {
                '!' => "fg-orange",
                'D' => "fg-red",
                'N' | 'A' => "fg-green",
                'R' => "fg-purple",
                _ => "fg-yellow",
            };
            // La marca la decide Git: el clic pide el cambio y la lista se rehace con el resultado.
            let check = gtk::Button::builder().child(&ui::icon(if *staged { "checked" } else { "unchecked" })).has_frame(false).build();
            order_of(&check, &format!("{}|{}", if *staged { "unstage" } else { "stage" }, f.path));
            let verb = if *staged { "Quitar" } else if f.is_conflict { "Marcar como resuelto" } else { "Preparar" };
            named(&check, &format!("{verb} {}", f.path));
            check.set_tooltip_text(Some(verb));
            row.append(&check);
            row.append(&label(&letter.to_string(), &["letter", color]));
            let path = f.path.trim_end_matches('/');
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
            let name = label(name, &[]);
            name.set_ellipsize(pango::EllipsizeMode::Middle);
            row.append(&name);
            let d = label(dir, &["small", "dim-label"]);
            d.set_ellipsize(pango::EllipsizeMode::Start);
            d.set_hexpand(true);
            row.append(&d);
            if !staged && !f.is_conflict {
                let b = gtk::Button::builder().child(&ui::icon("undo")).has_frame(false).tooltip_text("Descartar…").build();
                order_of(&b, &format!("discard|{}", f.path));
                named(&b, &format!("Descartar {}", f.path));
                row.append(&b)
            }
            row.set_tooltip_text(Some(&f.path))
        }
    }
    row.upcast()
}

fn card(p: &PullRequest) -> gtk::Box {
    let b = vbox(6);
    b.add_css_class("card");
    b.append(&wrapped(&format!("{} #{}", p.title, p.number), &["own"]));
    let state = match p.state.as_str() {
        "OPEN" if p.is_draft => "Borrador",
        "OPEN" => "Abierta",
        "MERGED" => "Fusionada",
        "CLOSED" => "Cerrada",
        s => s,
    };
    b.append(&label(&format!("{state} · hacia {}", p.base), &["dim-label"]));
    let review = match p.review.as_str() {
        "APPROVED" => "Aprobada",
        "CHANGES_REQUESTED" => "Cambios solicitados",
        "REVIEW_REQUIRED" => "Pendiente de revisión",
        _ => "",
    };
    if !review.is_empty() {
        b.append(&label(review, &[]))
    }
    let checks = hbox(10);
    for (n, text, color) in [(p.failed, "con fallo", "fg-red"), (p.pending, "en curso", "fg-yellow"), (p.passed, "bien", "fg-green")] {
        if n > 0 {
            checks.append(&label(&format!("{n} {text}"), &[color]))
        }
    }
    b.append(&checks);
    let row = hbox(6);
    row.append(&button("Abrir en GitHub", &format!("web|{}", p.url)));
    row.append(&button("Actualizar", "pr-reload"));
    b.append(&row);
    b
}

fn list(model: &impl IsA<gtk::SelectionModel>, bind: impl Fn(&glib::BoxedAnyObject) -> gtk::Widget + 'static) -> (gtk::ListView, gtk::ScrolledWindow) {
    let f = gtk::SignalListItemFactory::new();
    f.connect_bind(move |_, i| {
        let i = i.downcast_ref::<gtk::ListItem>().unwrap();
        if let Some(o) = i.item().and_downcast::<glib::BoxedAnyObject>() {
            i.set_child(Some(&bind(&o)))
        }
    });
    f.connect_unbind(|_, i| i.downcast_ref::<gtk::ListItem>().unwrap().set_child(gtk::Widget::NONE));
    let v = gtk::ListView::new(Some(model.clone()), Some(f));
    let s = gtk::ScrolledWindow::builder().child(&v).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build();
    (v, s)
}
fn editor(height: i32, name: &str) -> (gtk::TextView, gtk::Frame) {
    let t = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).left_margin(6).right_margin(6).top_margin(5).bottom_margin(5).accepts_tab(false).build();
    named(&t, name);
    let f = gtk::Frame::builder().child(&gtk::ScrolledWindow::builder().child(&t).height_request(height).build()).build();
    ui::compose(&t);
    (t, f)
}

fn build(root: &gtk::Box, me: &Weak<GitPanel>) -> Widgets {
    let later = |f: fn(&Rc<GitPanel>)| {
        let me = me.clone();
        move || {
            if let Some(p) = me.upgrade() {
                f(&p)
            }
        }
    };
    let pages = gtk::Stack::new();
    root.append(&pages);
    let none = vbox(8);
    none.set_valign(gtk::Align::Center);
    margins(&none, 24, 24);
    let t = gtk::Label::builder().label("Sin repositorio Git").css_classes(["title"]).build();
    let sub = gtk::Label::builder().label("Entra con «cd» en una carpeta con Git y aparecerá aquí.").wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label"]).build();
    none.append(&t);
    none.append(&sub);
    pages.add_named(&none, Some("empty"));
    let page = vbox(0);
    pages.add_named(&page, Some("repo"));

    // Cabecera
    let head = vbox(8);
    margins(&head, 12, 10);
    let line = hbox(6);
    let name = label("", &["title"]);
    name.set_ellipsize(pango::EllipsizeMode::Middle);
    name.set_hexpand(true);
    let spinner = gtk::Spinner::new();
    let more = gtk::MenuButton::builder().icon_name("view-more-symbolic").has_frame(false).tooltip_text("Más acciones de Git").build();
    named(&more, "Más acciones de Git");
    line.append(&name);
    line.append(&spinner);
    line.append(&more);
    head.append(&line);
    let branch_label = label("", &[]);
    branch_label.set_hexpand(true);
    let inner = hbox(6);
    inner.append(&ui::icon("branch"));
    inner.append(&branch_label);
    inner.append(&label("▾", &[]));
    let branch = gtk::MenuButton::builder().child(&inner).tooltip_text("Cambiar de rama").build();
    head.append(&branch);
    let (fetch, pull, push) = (button("Fetch", "fetch"), button("Pull", "pull"), button("Push", "push"));
    pull.set_tooltip_text(Some("Solo avance rápido; hay más opciones en el menú ⋮"));
    let remote = hbox(6);
    [&fetch, &pull, &push].iter().for_each(|b| remote.append(*b));
    head.append(&remote);
    page.append(&head);

    // Origen
    let origin = vbox(4);
    origin.add_css_class("card");
    origin.set_margin_start(12);
    origin.set_margin_end(12);
    origin.set_margin_bottom(10);
    let lanes = gtk::DrawingArea::builder().content_height(38).build();
    let m = me.clone();
    lanes.set_draw_func(move |_, c, w, h| {
        let Some(b) = m.upgrade().and_then(|p| p.s.borrow().snap.base.clone()) else { return };
        let (w, y0, y1) = (w as f64, 9.0, h as f64 - 9.0);
        let fork = w * 0.3;
        c.set_line_width(2.0);
        ink(c, 1);
        c.move_to(0.0, y1);
        c.line_to(w, y1);
        let _ = c.stroke();
        ink(c, 0);
        c.move_to(fork, y1);
        c.curve_to(fork + 18.0, y1, fork + 14.0, y0, fork + 34.0, y0);
        c.line_to(w, y0);
        let _ = c.stroke();
        for (n, y, color) in [(b.ahead, y0, 0), (b.behind, y1, 1)] {
            ink(c, color);
            let k = n.min(6);
            for i in 0..k {
                c.arc(fork + 34.0 + (w - 6.0 - fork - 34.0) * (i + 1) as f64 / k as f64, y, 4.0, 0.0, std::f64::consts::TAU);
                let _ = c.fill();
            }
        }
        c.arc(fork, y1, 5.0, 0.0, std::f64::consts::TAU);
        c.set_source_rgb(1.0, 1.0, 1.0);
        let _ = c.fill_preserve();
        ink(c, 1);
        let _ = c.stroke();
    });
    origin.append(&lanes);
    let line = hbox(2);
    let (base, update) = (menu_button(""), menu_button("Poner al día ▾"));
    base.add_css_class("fg-orange");
    named(&base, "Rama de origen");
    let fork = label("", &["mono", "small", "dim-label"]);
    fork.set_hexpand(true);
    line.append(&label("Sale de", &["dim-label"]));
    line.append(&base);
    line.append(&fork);
    line.append(&update);
    origin.append(&line);
    let counts = label("", &["small", "dim-label"]);
    counts.set_tooltip_text(Some("Git no guarda de qué rama nació otra. Se deduce del reflog o de la rama principal; puedes elegirla a mano."));
    origin.append(&counts);
    page.append(&origin);

    // Operación en curso
    let banner = vbox(6);
    banner.add_css_class("warn");
    banner.set_margin_start(12);
    banner.set_margin_end(12);
    banner.set_margin_bottom(10);
    let banner_text = label("", &["fg-orange"]);
    let line = hbox(6);
    let (go_on, skip) = (button("Continuar", "resolve|continue"), button("Omitir", "resolve|skip"));
    [&go_on, &skip, &button("Abortar", "resolve|abort")].iter().for_each(|b| line.append(*b));
    banner.append(&banner_text);
    banner.append(&line);
    page.append(&banner);

    // Secciones
    let tabs = gtk::Stack::builder().vexpand(true).vhomogeneous(false).build();
    let bar = hbox(0);
    bar.add_css_class("linked");
    bar.set_homogeneous(true);
    margins(&bar, 12, 0);
    bar.set_margin_bottom(8);
    let mut tab_buttons: Vec<gtk::ToggleButton> = Vec::new();
    for (title, id) in [("Grafo", "graph"), ("Cambios", "changes"), ("PR", "pr")] {
        let b = gtk::ToggleButton::with_label(title);
        b.set_group(tab_buttons.first());
        b.set_active(id == "graph");
        let t = tabs.clone();
        b.connect_toggled(move |b| if b.is_active() { t.set_visible_child_name(id) });
        bar.append(&b);
        tab_buttons.push(b)
    }
    page.append(&bar);
    page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    page.append(&tabs);

    // Grafo
    let graph = vbox(0);
    let line = hbox(6);
    margins(&line, 6, 2);
    let scope = menu_button("");
    named(&scope, "Commits que se muestran");
    let selected = label("", &["dim-label"]);
    selected.set_hexpand(true);
    selected.set_xalign(1.0);
    line.append(&scope);
    line.append(&selected);
    graph.append(&line);
    let empty = label("Aún no hay commits.", &["dim-label"]);
    margins(&empty, 24, 24);
    graph.append(&empty);
    let commits = gio::ListStore::new::<glib::BoxedAnyObject>();
    let selection = gtk::MultiSelection::new(Some(commits.clone()));
    let m = me.clone();
    let (view, scroll) = list(&selection, move |o| match m.upgrade() {
        Some(p) => p.commit_row(&o.borrow::<Item>()),
        None => vbox(0).upcast(),
    });
    named(&view, "Commits");
    let m = me.clone();
    view.connect_activate(move |v, i| {
        let id = v.model().and_then(|m| m.item(i)).and_downcast::<glib::BoxedAnyObject>().map(|o| o.borrow::<Item>().commit.id.clone());
        if let (Some(p), Some(id)) = (m.upgrade(), id) {
            p.perform(&format!("show|{id}"))
        }
    });
    let changed = later(|p| p.update_selection());
    selection.connect_selection_changed(move |_, _, _| changed());
    graph.append(&scroll);
    let load_more = button("Cargar más", "more");
    load_more.set_has_frame(false);
    graph.append(&load_more);
    let actions = hbox(6);
    margins(&actions, 8, 8);
    let pick = button("Cherry-pick", "pick");
    let one = vec![button("Rama…", "branch-selected"), button("Ver", "show")];
    actions.append(&pick);
    actions.append(&button("Revertir…", "revert"));
    one.iter().for_each(|b| actions.append(b));
    graph.append(&actions);
    tabs.add_named(&graph, Some("graph"));

    // Cambios
    let changes = vbox(0);
    let clean = gtk::Label::builder().label("✓ Nada que confirmar").css_classes(["dim-label"]).build();
    margins(&clean, 24, 24);
    changes.append(&clean);
    let files = gio::ListStore::new::<glib::BoxedAnyObject>();
    let (view, scroll) = list(&gtk::NoSelection::new(Some(files.clone())), |o| file_row(&o.borrow::<Entry>()));
    view.set_single_click_activate(true);
    named(&view, "Archivos con cambios");
    let m = me.clone();
    view.connect_activate(move |v, i| {
        let Some(o) = v.model().and_then(|m| m.item(i)).and_downcast::<glib::BoxedAnyObject>() else { return };
        let order = match &*o.borrow::<Entry>() {
            Entry::File { file, staged } => format!("{}|{}", if *staged { "diff-staged" } else { "diff" }, file.path),
            _ => return,
        };
        m.upgrade().iter().for_each(|p| p.perform(&order))
    });
    changes.append(&scroll);
    changes.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let write = vbox(8);
    margins(&write, 10, 10);
    let (message, frame) = editor(72, "Mensaje del commit");
    message.add_css_class("mono");
    let hint = label("Mensaje del commit", &["dim-label"]);
    hint.set_can_target(false);
    hint.set_valign(gtk::Align::Start);
    margins(&hint, 8, 6);
    let over = gtk::Overlay::builder().child(&frame).build();
    over.add_overlay(&hint);
    write.append(&over);
    let update_message = later(|p| p.update_message());
    message.buffer().connect_changed(move |_| update_message());
    let line = hbox(6);
    let amend = gtk::CheckButton::builder().label("Enmendar").tooltip_text("Sustituye el último commit").hexpand(true).build();
    let amended = later(|p| p.amend_changed());
    amend.connect_toggled(move |_| amended());
    let length = label("", &["dim-label"]);
    length.set_tooltip_text(Some("Conviene que el título no pase de 72 caracteres"));
    let (commit_push, commit) = (button("Commit y push", "commit-push"), button("Commit", "commit"));
    commit.add_css_class("suggested-action");
    commit.set_tooltip_text(Some("Ctrl+Intro"));
    line.append(&amend);
    line.append(&length);
    line.append(&commit_push);
    line.append(&commit);
    write.append(&line);
    changes.append(&write);
    tabs.add_named(&changes, Some("changes"));

    // Pull request
    let all = vbox(10);
    margins(&all, 12, 12);
    let pr_box = vbox(8);
    let form = vbox(8);
    let form_title = label("", &["own"]);
    let form_note = wrapped("La rama no tiene commits propios todavía.", &["dim-label"]);
    let title = gtk::Entry::builder().placeholder_text("Título").build();
    named(&title, "Título de la PR");
    ui::compose(&title);
    let typed = later(|p| {
        let s = p.s.borrow();
        let ready = s.busy.is_none() && s.snap.base.as_ref().is_some_and(|b| b.ahead > 0);
        p.w.create.set_sensitive(ready && !p.w.title.text().trim().is_empty())
    });
    title.connect_changed(move |_| typed());
    let (body, frame) = editor(130, "Descripción de la PR");
    let draft = gtk::CheckButton::with_label("Borrador");
    let create = button("Crear PR…", "pr-create");
    create.add_css_class("suggested-action");
    create.set_halign(gtk::Align::Start);
    form.append(&form_title);
    form.append(&form_note);
    form.append(&title);
    form.append(&frame);
    form.append(&draft);
    form.append(&create);
    all.append(&pr_box);
    all.append(&form);
    tabs.add_named(&gtk::ScrolledWindow::builder().child(&all).hscrollbar_policy(gtk::PolicyType::Never).build(), Some("pr"));

    let status = hbox(8);
    margins(&status, 10, 8);
    page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    page.append(&status);
    Widgets {
        pages, name, spinner, more, branch, branch_label, fetch, pull, push, origin, lanes, base, fork, update, counts, banner, banner_text, go_on, skip, tabs,
        tab_buttons, scope, selected, commits, selection, load_more, empty, actions, pick, one, files, clean, message, hint, amend, length, commit, commit_push,
        pr_box, form, form_title, form_note, title, body, draft, create, status,
    }
}

/// Acceso de la prueba de humo a los campos de texto.
impl GitPanel {
    pub fn type_message(&self, s: &str) {
        self.w.message.buffer().set_text(s)
    }
    pub fn pull_enabled(&self) -> bool {
        self.w.pull.is_sensitive()
    }
    pub fn pr_title(&self) -> String {
        self.w.title.text().into()
    }
}
