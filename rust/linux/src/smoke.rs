//! Prueba automática: usa la interfaz real con procesos y repositorios reales, y guarda capturas.
use crate::panel::PrState;
use crate::view::TerminalView;
use crate::window::Tab;
use crate::{ui, App};
use antterm_core::git::pr;
use antterm_core::*;
use gtk::{gdk, glib, graphene, prelude::*};
use std::cell::Cell;
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

struct Test {
    app: Rc<App>,
    dir: String,
    ok: Cell<u32>,
    bad: Cell<u32>,
}
impl Test {
    fn check(&self, name: &str, ok: bool) {
        println!("{} {name}", if ok { "✓" } else { "✗" });
        if !ok {
            let p = &self.tab().panel;
            println!("  panel: libre={} operación={:?} aviso={:?}", p.is_idle(), p.snapshot().operation.map(|o| o.verb()), p.notice())
        }
        let c = if ok { &self.ok } else { &self.bad };
        c.set(c.get() + 1)
    }
    async fn until(&self, name: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !f() && Instant::now() < end {
            glib::timeout_future(Duration::from_millis(15)).await
        }
        self.check(name, f())
    }
    fn tab(&self) -> Rc<Tab> {
        self.app.current().and_then(|w| w.current()).expect("sin pestaña")
    }
    fn view(&self) -> TerminalView {
        self.tab().active()
    }
    async fn shows(&self, name: &str, text: &str) {
        self.until(name, || self.view().session().with(|t| t.screen_text().contains(text))).await
    }
    async fn shot(&self, name: &str) {
        glib::timeout_future(Duration::from_millis(250)).await;
        let Some(w) = self.app.current().map(|w| w.win.clone()) else { return };
        let (p, s) = (gtk::WidgetPaintable::new(Some(&w)), gtk::Snapshot::new());
        let (pw, ph) = (w.width() as f64, w.height() as f64);
        p.snapshot(&s, pw, ph);
        let texture = s.to_node().and_then(|n| Some(w.native()?.renderer()?.render_texture(n, Some(&graphene::Rect::new(0.0, 0.0, pw as f32, ph as f32)))));
        let saved = texture.is_some_and(|t| t.save_to_png(format!("{}/{name}.png", self.dir)).is_ok());
        if !saved {
            self.check(&format!("captura {name}"), false)
        }
    }
}
fn sh(script: &str) {
    let r = Command::new("/bin/sh").args(["-c", &format!("set -e\n{script}")]).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr))
}

pub fn start(app: Rc<App>, dir: String) {
    ui::AUTO_ANSWER.with_borrow_mut(|a| *a = Some("feature/prueba".into()));
    let t = Rc::new(Test { app, dir, ok: Cell::new(0), bad: Cell::new(0) });
    glib::spawn_future_local(async move {
        std::fs::create_dir_all(&t.dir).unwrap();
        terminal(&t).await;
        git(&t).await;
        println!("{} correctas, {} con fallo", t.ok.get(), t.bad.get());
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("antterm-prueba-{}", std::process::id())));
        std::process::exit((t.bad.get() > 0) as i32)
    });
}

async fn terminal(t: &Test) {
    let v = t.view();
    t.until("la ventana se dibuja", || v.width() > 200 && v.is_mapped()).await;
    t.until("el shell está listo", || v.session().with(|t| t.cursor_x() > 0)).await;
    // El escritorio puede cambiar el tamaño nada más abrir la ventana.
    glib::timeout_future(Duration::from_millis(400)).await;
    let (c, r) = v.grid();
    v.send_text("stty size; echo A=$((6*7)) ñandú\r");
    t.shows("el PTY tiene el tamaño de la ventana", &format!("{r} {c}")).await;
    t.check("la letra es monoespaciada", v.font_is_fixed());
    t.shows("ejecuta y muestra UTF-8", "A=42 ñandú").await;

    v.send_text("clear; printf '\\033[1;31mrojo\\033[0m \\033[3;32mcursiva\\033[0m \\033[4:3;58;5;208mondulado\\033[0m \\033[9mtachado\\033[0m \\033[7minverso\\033[0m\\n'; for i in 0 1 2 3 4 5 6 7; do printf \"\\033[4${i}m   \\033[10${i}m   \"; done; printf '\\033[0m\\n┌─┬─┐ ╔═╦═╗ ╭───╮ ▁▂▃▄▅▆▇█ ░▒▓ ⣿⡇ ┃┏┓\\n│a│b│ ║a║b║ │ ñ │ ┄┄┅┅ ╱╲╳\\n└─┴─┘ ╚═╩═╝ ╰───╯\\n'; echo fin\r");
    t.shows("dibuja colores y marcos", "fin").await;
    t.shot("1-colores").await;

    let start = Instant::now();
    v.send_text("clear; seq 1 400000; echo he''cho\r");
    t.shows("salida masiva", "hecho").await;
    println!("  400.000 líneas en {:.2} s", start.elapsed().as_secs_f64());

    t.app.perform("scroll_page_up");
    t.check("el historial se desplaza", v.session().with(|t| t.view_offset() > 0));
    v.send_text("echo volver\r");
    t.check("escribir vuelve al final", v.session().with(|t| t.view_offset() == 0));

    t.app.perform("start_search");
    let e = v.search_entry().expect("sin buscador");
    e.set_text("399999");
    t.until("la búsqueda encuentra", || v.match_count() == 1).await;
    t.check("y enseña el resultado", v.session().with(|t| (0..t.rows()).any(|y| t.line(t.view_top() + y).is_some_and(|l| l.text() == "399999"))));
    t.shot("2-busqueda").await;
    v.end_search();

    v.session().with(|t| {
        t.clear_all();
        t.feed(b"\x1b[2J\x1b[Huno dos");
        t.select_all()
    });
    t.app.perform("copy_to_clipboard");
    let text = v.clipboard().read_text_future().await;
    t.check("copia al portapapeles", matches!(&text, Ok(Some(s)) if s.starts_with("uno dos")));
    v.session().with(|t| t.selection = None);
    v.send_text("\r");
    v.clipboard().set_text("echo pegado-$((1+1))");
    t.app.perform("paste_from_clipboard");
    t.shows("pega", "echo pegado-").await;
    v.send_text("\r");
    t.shows("y ejecuta lo pegado", "pegado-2").await;

    v.send_text("cd /usr/share\r");
    t.until("conoce el directorio", || v.session().working_directory().as_deref() == Some("/usr/share")).await;
    t.app.perform("new_split:right");
    t.until("divide a la derecha", || t.tab().panes().len() == 2 && t.view().width() > 0 && t.view() != v).await;
    t.until("en la misma carpeta", || t.view().session().working_directory().as_deref() == Some("/usr/share")).await;
    t.app.perform("new_split:down");
    t.until("divide abajo", || t.tab().panes().len() == 3 && t.view().height() > 0).await;
    t.view().send_text("vim -u NONE -i NONE -n /etc/os-release\r");
    t.until("vim usa la pantalla alternativa", || t.view().session().with(|t| t.is_alt())).await;
    t.check("cerrar avisaría: hay un proceso", t.app.current().unwrap().busy().len() == 1);
    t.shot("3-divisiones").await;
    let width = v.width();
    t.app.perform("resize_split:right,60");
    t.until("los divisores se mueven", || (v.width() - width - 60).abs() <= 1).await;
    t.app.perform("toggle_split_zoom");
    t.until("ampliar oculta los demás", || !v.parent().unwrap().is_child_visible()).await;
    t.app.perform("toggle_split_zoom");
    t.view().send_text(":q!\r");
    t.until("vim devuelve la pantalla", || t.view().session().with(|t| !t.is_alt())).await;
    t.app.perform("goto_split:left");
    t.until("el foco va a la izquierda", || t.view() == v).await;
    t.app.perform("goto_split:next");
    t.view().send_text("exit\r");
    t.until("salir del shell cierra el panel", || t.tab().panes().len() == 2).await;
    t.check("y el foco pasa al vecino", t.view() == v);
    t.app.perform("goto_split:next");
    t.app.perform("close_surface");
    t.until("y el atajo también", || t.tab().panes().len() == 1 && t.view() == v).await;

    t.app.perform("new_tab");
    t.until("abre una pestaña", || t.app.current().unwrap().tabs.borrow().len() == 2 && t.view() != v).await;
    t.shot("4-pestanas").await;
    t.app.perform("goto_tab:1");
    t.until("cambia de pestaña", || t.view() == v).await;
    t.app.perform("last_tab");
    t.until("vuelve a la última", || t.view() != v).await;
    t.view().send_text("exit\r");
    t.until("la pestaña se cierra sola", || t.app.current().unwrap().tabs.borrow().len() == 1 && t.view() == v).await;

    let cols = v.grid().0;
    t.app.perform("increase_font_size:4");
    t.check("agrandar la letra reduce columnas", v.grid().0 < cols);
    t.app.perform("reset_font_size");
    t.check("y se recupera", v.grid().0 == cols);
    let plain = (*t.app.config()).clone();
    t.app.reload(Config::parse("theme = ant-light\nfont-size = 13"));
    t.check("recargar aplica el tema", v.background() == 0xFAFAF7);
    t.shot("5-claro").await;
    t.app.reload(plain);

    let find = |mods, key, shifted| crate::view::shortcut(&v.config(), key, mods, shifted);
    use antterm_core::input::{CTRL, SHIFT};
    t.check("Ctrl+Mayús+T abre pestaña", find(CTRL | SHIFT, Key::Char('t'), Some('T')).as_deref() == Some("new_tab"));
    t.check("Ctrl y + con Mayús agranda", find(CTRL | SHIFT, Key::Char('='), Some('+')).as_deref() == Some("increase_font_size:1"));
    t.check("Ctrl+C llega al programa", find(CTRL, Key::Char('c'), Some('C')).is_none());
}

async fn git(t: &Test) {
    // Fuera de la carpeta de salida, que puede ser compartida con otro sistema y lenta.
    let base = std::env::temp_dir().join(format!("antterm-prueba-{}", std::process::id())).to_string_lossy().into_owned();
    sh(&format!(
        "rm -rf '{base}'; mkdir -p '{base}/app' '{base}/bin'; cd '{base}/app'
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME='Ana Ñ' GIT_AUTHOR_EMAIL=a@example.com GIT_COMMITTER_NAME=Ana GIT_COMMITTER_EMAIL=a@example.com
git init -q -b main; git config user.name 'Ana Ñ'; git config user.email a@example.com
git init -q --bare -b main ../remoto.git; git remote add origin ../remoto.git
echo 1 > uno; git add .; git commit -qm 'Primera versión'; git tag v1; echo 2 > dos; git add .; git commit -qm 'Añade dos'; git push -q -u origin main
git switch -qc feature/panel; echo 3 > tres; git add .; git commit -qm 'Dibuja el panel'; echo 4 >> tres; git commit -qam 'Pule el panel'
git switch -qc otra main; echo x > equis; git add .; git commit -qm 'Arreglo suelto'; echo y > ye; git add .; git commit -qm 'Otro arreglo'
git switch -q main; echo 5 > cinco; git add .; git commit -qm 'Avanza main'; git merge -q --no-ff -m 'Fusiona otra' otra
git switch -q feature/panel; echo cambio >> uno; echo nuevo > 'archivo ñ.txt'"
    ));
    let v = t.view();
    v.send_text(&format!("clear; cd '{base}/app'\r"));
    let tab = t.tab();
    let p = tab.panel.clone();
    t.until("el panel aparece al entrar en un repositorio", || tab.is_shown() && p.snapshot().commits.len() >= 4).await;
    let s = p.snapshot();
    t.check("Pull desactivado sin rama remota", !p.pull_enabled());
    t.check("rama actual", s.branch.as_deref() == Some("feature/panel"));
    t.check("origen: sale de main", s.base.as_ref().is_some_and(|b| b.name == "main" && b.ahead == 2 && b.behind == 4));
    t.check("cambios detectados", s.unstaged().len() == 2 && s.staged().is_empty());
    t.shot("6-grafo").await;

    p.perform("tab|changes");
    p.perform("stage|archivo ñ.txt");
    t.until("prepara un archivo", || p.snapshot().staged().len() == 1 && p.is_idle()).await;
    t.shot("7-cambios").await;
    p.type_message("Añade el archivo\n\nCon acentos: ñ");
    p.perform("commit");
    t.until("crea el commit", || p.is_idle() && p.snapshot().commits[0].subject == "Añade el archivo").await;
    t.check("el aviso lo confirma", p.notice() == Some(("Commit creado.".into(), false)));
    std::fs::write(format!("{base}/app/externo"), "x").unwrap();
    t.until("ve cambios hechos desde fuera", || p.snapshot().changes.iter().any(|c| c.path == "externo")).await;
    p.perform("stage-all");
    t.until("prepara todo", || p.is_idle() && p.snapshot().staged().len() == 2).await;
    p.perform("unstage-all");
    t.until("quita todo", || p.is_idle() && p.snapshot().staged().is_empty()).await;
    p.perform("stash");
    t.until("guarda en stash", || p.is_idle() && p.snapshot().stashes == 1 && p.snapshot().changes.is_empty()).await;
    p.perform("stash-pop");
    t.until("recupera el stash", || p.is_idle() && p.snapshot().stashes == 0 && p.snapshot().changes.len() == 2).await;
    p.perform("discard|uno");
    t.until("descarta un cambio", || p.is_idle() && p.snapshot().changes.len() == 1).await;
    p.perform("stash");
    t.until("limpia el árbol", || p.is_idle() && p.snapshot().changes.is_empty()).await;

    p.perform("tab|graph");
    p.perform("scope|compare|otra");
    let id = |n: &str| p.snapshot().commits.iter().find(|c| c.subject == n).map(|c| c.id.clone()).unwrap_or_default();
    t.until("compara con otra rama", || !id("Otro arreglo").is_empty() && p.is_idle()).await;
    let (a, b) = (id("Arreglo suelto"), id("Otro arreglo"));
    p.select(&[&b, &a]);
    t.check("selecciona dos commits en orden", p.selected().iter().map(|c| c.subject.as_str()).collect::<Vec<_>>() == ["Arreglo suelto", "Otro arreglo"]);
    t.shot("8-comparar").await;
    p.perform("pick");
    t.until("cherry-pick de los dos", || p.is_idle() && p.snapshot().commits.first().is_some_and(|c| c.subject == "Otro arreglo" && c.id != b)).await;
    p.perform("undo");
    t.until("deshace el último", || p.is_idle() && p.snapshot().staged().len() == 1).await;
    p.type_message("Rehecho");
    p.perform("commit-push");
    t.until("commit y push", || p.is_idle() && p.snapshot().is_published() && p.snapshot().ahead == 0).await;

    sh(&format!("cd '{base}/app'; git switch -q main; echo choque > tres; git add .; git commit -qm 'Choca'; git switch -q feature/panel"));
    p.perform("scope|branch");
    t.until("main avanza", || p.is_idle() && p.snapshot().base.is_some_and(|b| b.behind >= 5)).await;
    p.perform("merge");
    t.until("el conflicto se enseña", || p.is_idle() && p.snapshot().conflicts() == 1).await;
    t.shot("9-conflicto").await;
    p.perform("resolve|abort");
    t.until("abortar lo deja limpio", || p.is_idle() && p.snapshot().operation.is_none() && p.snapshot().changes.is_empty()).await;
    p.perform("branch");
    t.until("crea una rama", || p.is_idle() && p.snapshot().branch.as_deref() == Some("feature/prueba")).await;
    p.perform("switch|local|feature/panel");
    t.until("vuelve a la anterior", || p.is_idle() && p.snapshot().branch.as_deref() == Some("feature/panel")).await;

    // `gh` simulado: nada sale a la red.
    let gh = format!("{base}/bin/gh");
    sh(&format!(
        "cat > '{gh}' <<'X'
#!/bin/sh
case \"$2\" in
view) if [ -f '{base}/pr' ]; then echo '{{\"number\":12,\"title\":\"Panel Git\",\"state\":\"OPEN\",\"url\":\"https://github.com/o/r/pull/12\",\"isDraft\":false,\"baseRefName\":\"main\",\"reviewDecision\":\"REVIEW_REQUIRED\",\"statusCheckRollup\":[{{\"conclusion\":\"SUCCESS\"}},{{\"conclusion\":\"FAILURE\"}}]}}'; else echo 'no pull requests found' >&2; exit 1; fi;;
create) cat > '{base}/pr'; echo https://github.com/o/r/pull/12;;
esac
X
chmod +x '{gh}'; cd '{base}/app'; git config url.'{base}/remoto.git'.insteadOf x; git remote set-url --push origin ../remoto.git; git remote set-url origin https://github.com/o/r.git"
    ));
    pr::set_gh_path(Some(gh));
    p.perform("tab|pr");
    p.perform("refresh");
    t.until("ofrece crear la PR", || p.pr_state() == PrState::None && !p.pr_title().is_empty()).await;
    t.shot("10-pr-nueva").await;
    p.perform("pr-create");
    t.until("crea y muestra la PR", || matches!(p.pr_state(), PrState::Found(x) if x.number == 12 && x.failed == 1)).await;
    t.shot("11-pr").await;

    let c = p.snapshot().commits[0].id.clone();
    p.perform(&format!("show|{c}"));
    let sheet = || gtk::Window::list_toplevels().into_iter().filter_map(|w| w.downcast::<gtk::Window>().ok()).find(|w| w.is_modal() && w.is_visible());
    t.until("enseña el diff", || sheet().is_some()).await;
    sheet().iter().for_each(|w| w.close());
    t.app.perform("toggle_git_panel");
    t.until("el atajo oculta el panel", || !tab.is_shown()).await;
    t.app.perform("toggle_git_panel");
    t.until("y lo enseña", || tab.is_shown()).await;
    v.send_text("cd /\r");
    t.until("salir del repositorio vacía el panel", || !p.has_repo()).await;
    let _ = gdk::Display::default();
}
