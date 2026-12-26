//! antTerm para Linux: interfaz GTK4 sobre el motor común.
extern crate gtk4 as gtk;

mod boxes;
mod draw;
mod panel;
mod smoke;
mod split;
mod tabbar;
mod ui;
mod view;
mod window;

use antterm_core::{git, tabs, Config, SavedTab, VERSION};
use gtk::{gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use window::{Launch, Window};

pub struct App {
    pub gtk: gtk::Application,
    config: RefCell<Rc<Config>>,
    pub windows: RefCell<Vec<Rc<Window>>>,
    /// Fijadas sin ventana: al arrancar, todas; después, las de ventanas cerradas.
    pub parked: RefCell<Vec<SavedTab>>,
    stored: RefCell<Vec<SavedTab>>,
    warned: Cell<bool>,
}
impl App {
    pub fn config(&self) -> Rc<Config> {
        self.config.borrow().clone()
    }
    pub fn current(&self) -> Option<Rc<Window>> {
        let w = self.windows.borrow();
        w.iter().find(|w| w.win.is_active()).or_else(|| w.last()).cloned()
    }
    /// Carpeta y tamaño de letra del panel activo, para abrir otro igual.
    fn like_current(&self) -> Launch {
        let v = self.current().and_then(|w| w.current()).map(|t| t.active());
        Launch { directory: v.as_ref().and_then(|v| v.session().working_directory()), font_size: v.map(|v| v.font_size()), command: None }
    }
    pub fn perform(self: &Rc<Self>, action: &str) {
        let (name, arg) = action.split_once(':').unwrap_or((action, ""));
        match name {
            "new_window" => drop(Window::new(self, self.like_current())),
            "new_tab" => self.tab(self.like_current()),
            "quit" => self.quit(),
            "open_config" => self.open_config(),
            "reload_config" => self.reload(Config::load()),
            "tab_position" => self.set_tab_position(arg),
            _ => self.current().iter().for_each(|w| w.perform(name, arg)),
        }
    }
    /// Guarda las fijadas si algo cambió.
    pub fn tabs_changed(&self) {
        let mut now = self.parked.borrow().clone();
        for w in self.windows.borrow().iter() {
            now.extend(w.tabs.borrow().iter().filter(|t| t.pinned.get()).map(|t| t.saved()))
        }
        if now == *self.stored.borrow() {
            return;
        }
        let r = tabs::save(&tabs::state_path(), &now);
        self.stored.replace(now);
        if let Err(e) = r {
            if !self.warned.replace(true) {
                self.alert("No se pudieron guardar las pestañas fijadas", &e)
            }
        }
    }
    fn alert(&self, title: &str, text: &str) {
        ui::alert(self.current().map(|w| w.win.clone().upcast()).as_ref(), title, text)
    }
    /// Cambia la barra al momento y lo guarda en la configuración, sin tocar el resto.
    fn set_tab_position(&self, p: &str) {
        if !["top", "left", "right"].contains(&p) {
            return;
        }
        let c = Rc::new(Config { tab_position: p.into(), ..(*self.config()).clone() });
        self.config.replace(c.clone());
        self.show_position();
        self.windows.borrow().iter().for_each(|w| w.place_bar(&c));
        if let Err(e) = Config::save_value(&Config::default_path(), "tab-position", p, include_str!("../data/config.example")) {
            self.alert("No se pudo guardar la posición", &format!("{e}\nSe aplica solo en esta sesión."))
        }
    }
    /// Marca la posición actual en el menú.
    fn show_position(&self) {
        if let Some(a) = self.gtk.lookup_action("tab-position").and_downcast::<gio::SimpleAction>() {
            a.set_state(&self.config().tab_position.to_variant())
        }
    }
    fn tab(self: &Rc<Self>, l: Launch) {
        match self.current() {
            Some(w) => drop(w.add_tab(l)),
            None => drop(Window::new(self, l)),
        }
    }
    fn quit(self: &Rc<Self>) {
        let busy = self.windows.borrow().iter().flat_map(|w| w.busy()).collect();
        let me = self.clone();
        if let Some(w) = self.current() {
            w.confirm(busy, move || {
                let all = me.windows.borrow().clone();
                all.iter().for_each(|w| w.force_close())
            })
        }
    }
    pub fn reload(&self, c: Config) {
        let c = Rc::new(c);
        self.config.replace(c.clone());
        self.show_position();
        ui::style(&c);
        self.windows.borrow().iter().for_each(|w| w.apply(&c));
        self.show_errors()
    }
    fn show_errors(&self) {
        let c = self.config();
        if !c.errors.is_empty() {
            let text = c.errors.iter().take(12).cloned().collect::<Vec<_>>().join("\n") + "\n\nEl resto de opciones se ha aplicado.";
            ui::alert(self.current().map(|w| w.win.clone().upcast()).as_ref(), "Hay errores en la configuración", &text)
        }
    }
    fn open_config(self: &Rc<Self>) {
        let path = Config::default_path();
        if !path.exists() {
            let made = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&path, include_str!("../data/config.example")));
            if let Err(e) = made {
                return ui::alert(self.current().map(|w| w.win.clone().upcast()).as_ref(), "No se pudo crear la configuración", &e.to_string());
            }
        }
        // Se edita aquí mismo: no todos los escritorios tienen un editor gráfico asociado.
        let editor = ["VISUAL", "EDITOR"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()));
        let editor = editor.unwrap_or_else(|| ["nano", "nvim", "vim"].into_iter().find(|e| git::find(e).is_some()).unwrap_or("vi").into());
        let command = vec!["/bin/sh".into(), "-c".into(), format!("exec {editor} \"$1\""), "sh".into(), path.to_string_lossy().into()];
        self.tab(Launch { command: Some(command), ..self.like_current() })
    }
}

const HELP: &str = "antTerm, terminal para desarrollo.

Uso: antterm [opciones] [-e comando [argumentos…]]
  -d, --working-directory CARPETA  Carpeta inicial
  -e COMANDO…                      Ejecuta un comando en lugar del shell
      --smoke-test CARPETA         Prueba automática de la interfaz; guarda capturas
      --version                    Muestra la versión
  -h, --help                       Muestra esta ayuda

Configuración: ~/.config/antterm/config (o la variable ANTTERM_CONFIG)";

fn parse(args: &[String], cwd: Option<String>) -> Result<Launch, String> {
    // Los lanzadores de escritorio arrancan en «/»: en ese caso se usa la carpeta configurada.
    let mut l = Launch { directory: cwd.filter(|d| d != "/"), ..Default::default() };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-e" | "--" => {
                let rest: Vec<String> = it.by_ref().cloned().collect();
                if rest.is_empty() {
                    return Err(format!("{a} necesita un comando"));
                }
                l.command = Some(rest)
            }
            "-d" | "--working-directory" => l.directory = Some(it.next().ok_or(format!("{a} necesita una carpeta"))?.clone()),
            _ => match a.strip_prefix("--working-directory=") {
                Some(d) => l.directory = Some(d.into()),
                None => return Err(format!("opción desconocida: {a}")),
            },
        }
    }
    Ok(l)
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("--version") => {
            println!("antTerm {VERSION}");
            return glib::ExitCode::SUCCESS;
        }
        Some("-h" | "--help") => {
            println!("{HELP}");
            return glib::ExitCode::SUCCESS;
        }
        _ => {}
    }
    let smoke = args.iter().position(|a| a == "--smoke-test").map(|i| args.get(i + 1).cloned().unwrap_or_else(|| "/tmp/antterm-smoke".into()));
    if let (None, Err(e)) = (&smoke, parse(&args[1..], None)) {
        eprintln!("antterm: {e}\n\n{HELP}");
        return glib::ExitCode::from(2);
    }
    if smoke.is_some() {
        smoke::prepare()
    }
    git::set_trash(|p| gio::File::for_path(p).trash(gio::Cancellable::NONE).map_err(|e| e.message().to_string()));
    glib::set_application_name("antTerm");

    let mut flags = gio::ApplicationFlags::HANDLES_COMMAND_LINE;
    if smoke.is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE
    }
    let gtk = gtk::Application::new(Some("dev.antterm.app"), flags);
    let app = Rc::new(App { gtk: gtk.clone(), config: RefCell::default(), windows: RefCell::default(), parked: RefCell::default(), stored: RefCell::default(), warned: Cell::default() });

    let (a, testing) = (app.clone(), smoke.is_some());
    gtk.connect_startup(move |g| {
        // La prueba interna empieza en la vista clásica; las tarjetas tienen su parte.
        a.config.replace(Rc::new(if testing { Config { command_cards: false, ..Config::default() } } else { Config::load() }));
        let me = Rc::downgrade(&a);
        ui::watch_appearance(g, move || {
            if let Some(a) = me.upgrade() {
                ui::style(&a.config());
                let all = a.windows.borrow().clone();
                all.iter().flat_map(|w| w.tabs.borrow().clone()).flat_map(|t| t.panes()).for_each(|v| v.appearance_changed())
            }
        });
        ui::style(&a.config());
        let run = gio::SimpleAction::new("do", Some(glib::VariantTy::STRING));
        let me = Rc::downgrade(&a);
        run.connect_activate(move |_, v| {
            if let (Some(a), Some(s)) = (me.upgrade(), v.and_then(|v| v.str())) {
                a.perform(s)
            }
        });
        g.add_action(&run);
        let place = gio::SimpleAction::new_stateful("tab-position", Some(glib::VariantTy::STRING), &a.config().tab_position.to_variant());
        let me = Rc::downgrade(&a);
        place.connect_activate(move |_, v| {
            if let (Some(a), Some(s)) = (me.upgrade(), v.and_then(|v| v.str())) {
                a.perform(&format!("tab_position:{s}"))
            }
        });
        g.add_action(&place);
        let saved = tabs::load(&tabs::state_path());
        a.stored.replace(saved.clone());
        a.parked.replace(saved);
        let about = gio::SimpleAction::new("about", None);
        let me = Rc::downgrade(&a);
        about.connect_activate(move |_, _| {
            let d = gtk::AboutDialog::builder().program_name("antTerm").version(VERSION).logo_icon_name("dev.antterm.app").comments("Terminal para desarrollo, de la familia antOs y antFlow.").modal(true).build();
            d.set_transient_for(me.upgrade().and_then(|a| a.current()).map(|w| w.win.clone()).as_ref());
            d.present()
        });
        g.add_action(&about);
    });
    let a = app.clone();
    gtk.connect_command_line(move |_, c| {
        let first = a.windows.borrow().is_empty();
        let l = if smoke.is_some() {
            Ok(Launch { directory: Some("/tmp".into()), ..Default::default() })
        } else {
            let args: Vec<String> = c.arguments().iter().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
            parse(&args, c.cwd().map(|p| p.to_string_lossy().into_owned()))
        };
        match l {
            Err(_) => return glib::ExitCode::from(2), // ya se comprobó al arrancar
            Ok(l) => drop(Window::new(&a, l)),
        }
        if first {
            a.show_errors()
        }
        if let Some(d) = &smoke {
            smoke::start(a.clone(), d.clone())
        }
        glib::ExitCode::SUCCESS
    });
    gtk.run()
}
