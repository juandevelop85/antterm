//! Pestañas: orden, nombre, color, posición y las fijadas que vuelven.
use super::*;
use crate::window::Window;
use antterm_core::tabs::{load, state_path};
use std::os::unix::fs::PermissionsExt;

fn saved() -> Vec<Option<String>> {
    load(&state_path()).into_iter().map(|t| t.name).collect()
}
fn names(w: &Window) -> Vec<Option<String>> {
    w.tabs.borrow().iter().map(|t| t.name.borrow().clone()).collect()
}
fn list(n: &[&str]) -> Vec<Option<String>> {
    n.iter().map(|s| (!s.is_empty()).then(|| s.to_string())).collect()
}
impl Test {
    fn win(&self) -> Rc<Window> {
        self.app.current().expect("sin ventana")
    }
    /// Abre una pestaña y espera a su shell.
    async fn open(&self, name: &str) -> Rc<Tab> {
        let old = self.view();
        self.app.perform("new_tab");
        self.until(&format!("abre «{name}»"), || self.view() != old && self.view().session().with(|t| t.cursor_x() > 0)).await;
        self.win().rename(&self.tab(), name);
        self.tab()
    }
    async fn to(&self, x: &Rc<Tab>) {
        self.win().select(x);
        self.until("elige la pestaña", || Rc::ptr_eq(&self.tab(), x) && self.focused()).await
    }
    fn focused(&self) -> bool {
        self.view().is_focus() // la ventana virtual puede no estar activa
    }
    /// Color de un punto de la ventana.
    fn pixel(&self, x: f32, y: f32) -> u32 {
        let w = self.win().win.clone();
        let (p, s) = (gtk::WidgetPaintable::new(Some(&w)), gtk::Snapshot::new());
        p.snapshot(&s, w.width() as f64, w.height() as f64);
        let Some(t) = s.to_node().and_then(|n| Some(w.native()?.renderer()?.render_texture(n, Some(&graphene::Rect::new(x.floor(), y.floor(), 1.0, 1.0))))) else { return 0 };
        let mut b = [0u8; 4];
        t.download(&mut b, 4);
        u32::from_le_bytes(b) & 0xFFFFFF
    }
}

pub async fn tabs(t: &Test) {
    let w = t.win();
    // Lo que quede de las partes anteriores.
    while w.tabs.borrow().len() > 1 {
        let other = w.tabs.borrow().iter().find(|x| !Rc::ptr_eq(x, &t.tab())).cloned().unwrap();
        w.remove(&other)
    }
    let o = t.tab();
    let config = Config::default_path();
    let text = || std::fs::read_to_string(&config).unwrap_or_default();
    let before = (*t.app.config()).clone();
    t.check("arriba y con una pestaña no hay barra", !w.bar.root.is_visible());
    t.app.perform("tab_color:red");
    t.check("con color sí", w.bar.root.is_visible());
    t.app.perform("tab_color:none");
    t.check("y sin él se va", !w.bar.root.is_visible());

    let a = t.open("a").await;
    t.app.perform("toggle_tab_pin");
    t.check("fijar la lleva al principio", Rc::ptr_eq(&w.tabs.borrow()[0], &a) && a.pinned.get());
    let b = t.open("b").await;
    t.check("la nueva va detrás de las fijadas", names(&w) == list(&["a", "b", ""]));
    t.check("una fijada queda guardada", saved() == list(&["a"]));

    // Oculta pero viva
    b.name.replace(None);
    t.view().send_text("sleep 0.5; cd /usr/share; echo OCUL''TA\r");
    t.to(&o).await;
    t.until("una pestaña oculta sigue trabajando", || b.active().session().with(|t| t.screen_text().contains("OCULTA")) && b.title().contains("/usr/share")).await;
    t.to(&a).await;
    t.view().send_text("cd /usr/share\r");
    t.until("la carpeta de la fijada se recuerda", || load(&state_path()).first().is_some_and(|s| s.directory.as_deref() == Some("/usr/share"))).await;

    for p in ["left", "right", "top"] {
        t.app.perform(&format!("tab_position:{p}"));
        let at = |p: &str| {
            let (Some(b), Some(v)) = (w.bar.root.compute_bounds(&w.win), a.root.compute_bounds(&w.win)) else { return false };
            let fits = b.width() > 100.0 && b.height() > 20.0 && v.width() > 100.0;
            fits && match p {
                "left" => b.x() + b.width() <= v.x(),
                "right" => v.x() + v.width() <= b.x(),
                _ => b.y() + b.height() <= v.y(),
            }
        };
        t.until(&format!("posición {p}"), || at(p)).await;
        t.check("queda en la configuración", text().contains(&format!("\ntab-position = {p}\n")) && text().contains("# font-family"));
        t.until("y el foco sigue en el terminal", || t.focused()).await
    }
    // El usuario del contenedor es root: por eso cuenta el permiso y no si se puede escribir.
    let lock = |m| std::fs::set_permissions(&config, std::fs::Permissions::from_mode(m)).unwrap();
    lock(0o444);
    t.app.perform("tab_position:left");
    t.check("de solo lectura: cambia igualmente y no se toca", t.app.config().tab_position == "left" && Config::load().tab_position == "top");
    lock(0o644);

    // Nombre
    t.to(&b).await;
    let screen = t.view().session().with(|t| t.screen_text());
    w.bar.pressed(&b, 1);
    w.bar.pressed(&b, 2);
    let entry = w.bar.entry();
    t.check("doble clic edita el nombre", entry.is_some());
    let e = entry.unwrap();
    e.set_text("servidor");
    e.emit_activate();
    t.until("Intro lo guarda", || b.name.borrow().as_deref() == Some("servidor") && w.win.title().as_deref() == Some("servidor") && w.bar.entry().is_none()).await;
    t.until("y vuelve el foco", || t.focused()).await;
    t.check("sin que el shell reciba nada", t.view().session().with(|t| t.screen_text()) == screen);
    t.app.perform("rename_tab");
    w.bar.entry().unwrap().set_text("otro");
    w.bar.end_rename(false);
    t.check("cancelar lo deja como estaba", b.name.borrow().as_deref() == Some("servidor"));
    t.app.perform("rename_tab");
    w.bar.entry().unwrap().set_text("  ");
    w.bar.end_rename(true);
    t.check("vacío recupera el automático", b.name.borrow().is_none() && b.title().contains("/usr/share"));
    t.app.perform("rename_tab");
    w.bar.entry().unwrap().set_text("al salir");
    w.bar.pressed(&a, 1);
    t.until("elegir otra guarda el nombre", || b.name.borrow().as_deref() == Some("al salir") && Rc::ptr_eq(&t.tab(), &a)).await;
    let gone = t.open("x").await;
    t.app.perform("rename_tab");
    w.remove(&gone);
    t.check("cerrar mientras se edita", w.tabs.borrow().len() == 3 && w.bar.entry().is_none());
    let (gone, n) = (t.open("y").await, w.tabs.borrow().len());
    gone.active().send_text("sleep 0.6; exit\r");
    t.to(&a).await;
    t.app.perform("rename_tab");
    let e = w.bar.entry().unwrap();
    e.set_text("a medias");
    t.until("otra pestaña termina mientras se edita", || w.tabs.borrow().len() == n - 1).await;
    glib::timeout_future(Duration::from_millis(200)).await;
    let inside = gtk::prelude::GtkWindowExt::focus(&w.win).is_some_and(|f| f.is_ancestor(&e));
    t.check("y no quita el foco al nombre", w.bar.entry().as_ref() == Some(&e) && inside);
    w.bar.end_rename(false);

    // Arrastrar
    w.rename(&o, "o");
    w.rename(&b, "b");
    glib::timeout_future(Duration::from_millis(150)).await;
    w.bar.drag(&o, 20.0, 1.0);
    t.check("arrastrar no entra en las fijadas", names(&w) == list(&["a", "o", "b"]));
    glib::timeout_future(Duration::from_millis(150)).await;
    w.bar.drag(&o, 20.0, 5000.0);
    t.check("y al final sí llega", names(&w) == list(&["a", "b", "o"]));

    // Color
    t.to(&a).await;
    w.set_color(&a, TabColor::parse("red"));
    w.set_color(&b, TabColor::parse("blue"));
    w.set_pinned(&o, true);
    glib::timeout_future(Duration::from_millis(250)).await;
    let strip = || w.bar.spot(&a, &w.win).map_or(0, |(r, _)| t.pixel(r.x() + 1.0, r.y() + r.height() / 2.0));
    let red = strip();
    t.check(&format!("franja del color del tema ({red:06x})"), red == 0xF07178);
    t.shot("pestanas-izquierda").await;
    t.app.perform("tab_position:right");
    t.shot("pestanas-derecha").await;
    t.app.perform("tab_position:top");
    t.shot("pestanas-arriba").await;
    t.app.reload(Config::parse("theme = ant-light\ntab-position = left\ncommand-cards = false"));
    t.shot("pestanas-claro").await;
    t.app.reload(before.clone());
    t.app.perform("tab_position:left");
    t.app.perform("tab_color:none");
    glib::timeout_future(Duration::from_millis(250)).await;
    t.check("sin color no hay franja", strip() != 0xF07178);

    // Cerrar una fijada pregunta. La prueba responde que sí.
    ui::ASKED.with_borrow_mut(|a| a.clear());
    t.app.perform("close_surface");
    t.check("cerrar una fijada pregunta", ui::ASKED.with_borrow(|a| a == "¿Cerrar la pestaña fijada «a»?"));
    t.check("y se olvida", saved() == list(&["o"]) && w.tabs.borrow().len() == 2);
    w.set_pinned(&o, false);
    t.check("al soltarla, también", saved().is_empty());

    // Dos ventanas con fijadas; cerrar una no las pierde
    t.to(&b).await;
    w.set_pinned(&b, true);
    t.app.perform("new_window");
    t.until("otra ventana", || t.app.windows.borrow().len() == 2).await;
    let w2 = t.app.windows.borrow()[1].clone();
    let c = w2.current().unwrap();
    w2.rename(&c, "c");
    w2.set_color(&c, TabColor::parse("green"));
    w2.set_pinned(&c, true);
    t.check("se guardan las de todas", saved() == list(&["b", "c"]));
    w2.force_close();
    t.until("se cierra", || t.app.windows.borrow().len() == 1).await;
    w.rename(&b, "b2");
    t.check("cerrar una ventana no las olvida", saved() == list(&["c", "b2"]));

    // Sin ventanas GTK termina la app: se sujeta para abrir otra, como al volver a arrancar.
    let hold = t.app.gtk.hold();
    t.view().send_text("mkdir ~/borrada; cd ~/borrada\r");
    t.until("carpeta que se borrará", || load(&state_path()).iter().any(|s| s.directory.as_deref().is_some_and(|d| d.ends_with("/borrada")))).await;
    w.force_close();
    t.until("sin ventanas siguen guardadas", || t.app.windows.borrow().is_empty() && saved().len() == 2).await;
    std::fs::remove_dir(home().join("borrada")).unwrap();
    t.app.perform("new_window");
    let w = t.win();
    t.check("vuelven, con una normal activa", names(&w) == list(&["c", "b2", ""]) && !t.tab().pinned.get() && t.tab().name.borrow().is_none());
    let (c, b) = (w.tabs.borrow()[0].clone(), w.tabs.borrow()[1].clone());
    t.check("con su color", c.color.get() == TabColor::parse("green") && c.pinned.get() && b.pinned.get());
    t.until("la ventana se dibuja", || t.view().is_mapped() && t.view().width() > 200).await;
    t.to(&b).await;
    t.until("si la carpeta no existe, en la personal", || t.view().session().working_directory().is_some_and(|d| d == home().to_string_lossy())).await;
    t.until("su shell está listo", || t.view().session().with(|t| t.cursor_x() > 0)).await;
    let folder = |end: &str| load(&state_path()).iter().any(|s| s.name.as_deref() == Some("b2") && s.directory.as_deref().is_some_and(|d| d.ends_with(end)));
    w.set_color(&b, TabColor::parse("blue"));
    t.check("pero se recuerda la suya, por si vuelve", folder("/borrada"));
    t.view().send_text("cd /usr/share\r");
    t.until("hasta que se va a otra", || folder("/usr/share")).await;
    t.view().send_text("exit\r");
    t.until("exit en una fijada la olvida", || saved() == list(&["c"]) && w.tabs.borrow().len() == 2).await;
    w.remove(&c);
    t.check("no queda ninguna", saved().is_empty());
    drop(hold);
    t.app.perform("tab_position:top");
    t.app.reload(before);
    t.until("como al principio", || !w.bar.root.is_visible() && t.focused()).await
}
