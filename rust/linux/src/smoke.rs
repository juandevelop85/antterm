//! Prueba automática: usa la interfaz real con procesos y repositorios reales, y guarda capturas.
use crate::panel::PrState;
use crate::view::{tells_end, TerminalView, CLICKS, SETTLE};
use crate::window::Tab;
use crate::{ui, App};
use antterm_core::git::pr;
use antterm_core::*;
use gtk::{gdk, glib, graphene, prelude::*};
use std::cell::Cell;
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

mod cards;
mod tabs;

struct Test {
    app: Rc<App>,
    dir: String,
    /// Delante del nombre de cada comprobación y detrás del de cada captura.
    mode: Cell<&'static str>,
    ok: Cell<u32>,
    bad: Cell<u32>,
}
impl Test {
    fn check(&self, name: &str, ok: bool) {
        let mode = Some(self.mode.get()).filter(|m| !m.is_empty()).map_or(String::new(), |m| format!("{m}: "));
        println!("{} {mode}{name}", if ok { "✓" } else { "✗" });
        if !ok && self.app.current().and_then(|w| w.current()).is_some() {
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
        let mode = Some(self.mode.get()).filter(|m| !m.is_empty()).map_or(String::new(), |m| format!("-{}", m.replace(' ', "-")));
        let saved = texture.is_some_and(|t| t.save_to_png(format!("{}/{name}{mode}.png", self.dir)).is_ok());
        if !saved {
            self.check(&format!("captura {name}"), false)
        }
    }
}
fn sh(script: &str) {
    let r = Command::new("/bin/sh").args(["-c", &format!("set -e\n{script}")]).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr))
}

fn home() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("antterm-casa-{}", std::process::id()))
}
/// Antes de crear ningún hilo: la prueba no lee ni escribe en la carpeta personal ni en la caché del usuario.
pub fn prepare() {
    std::fs::create_dir_all(home()).unwrap();
    for (name, dir) in [("HOME", home()), ("XDG_CACHE_HOME", home().join("cache"))] {
        std::env::set_var(name, dir)
    }
    ["XDG_CONFIG_HOME", "XDG_STATE_HOME", "ANTTERM_CONFIG"].iter().for_each(|name| std::env::remove_var(name))
}

pub fn start(app: Rc<App>, dir: String) {
    ui::AUTO_ANSWER.with_borrow_mut(|a| *a = Some("feature/prueba".into()));
    let t = Rc::new(Test { app, dir, mode: Cell::default(), ok: Cell::new(0), bad: Cell::new(0) });
    glib::spawn_future_local(async move {
        std::fs::create_dir_all(&t.dir).unwrap();
        terminal(&t, false).await;
        git(&t).await;
        cards::cards(&t).await;
        tabs::tabs(&t).await;
        println!("{} correctas, {} con fallo", t.ok.get(), t.bad.get());
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("antterm-prueba-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(home());
        std::process::exit((t.bad.get() > 0) as i32)
    });
}

/// `cards`: con la vista de tarjetas, que es la de serie. Lo que no depende de la forma de la vista debe salir igual.
async fn terminal(t: &Test, cards: bool) {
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
    partial(t, &v, cards).await;
    follow(t, &v, cards).await;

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

fn end(v: &TerminalView) -> bool {
    v.session().with(|t| t.at_bottom())
}
fn feed(v: &TerminalView, s: &str) {
    v.session().with(|t| t.feed(s.as_bytes()))
}
/// Primera línea visible y los píxeles que le faltan por arriba.
fn top(v: &TerminalView) -> (usize, i32) {
    v.session().with(|t| t.layout().rows.first().map_or((0, 0), |r| (r.line, -r.y)))
}
const TOUCH: gdk::ScrollUnit = gdk::ScrollUnit::Surface;
const NONE: gdk::ModifierType = gdk::ModifierType::empty();
/// Mueve la vista como un trackpad, en píxeles físicos; `n > 0`, hacia lo antiguo.
fn touch(v: &TerminalView, n: i32) {
    v.scroll(-n as f64 / v.font().scale, TOUCH, NONE)
}
async fn pause(d: Duration) {
    glib::timeout_future(d).await
}
/// Fotograma del panel en píxeles físicos, sin la marca de posición, y su ancho.
fn pixels(v: &TerminalView) -> (Vec<u32>, usize) {
    let (s, snap) = (v.font().scale, gtk::Snapshot::new());
    snap.scale(s as f32, s as f32);
    v.draw(&snap, (0.0, 0.0));
    let (w, h) = ((v.width() as f64 * s) as usize, (v.height() as f64 * s) as usize);
    let area = graphene::Rect::new(0.0, 0.0, w as f32, h as f32);
    let texture = v.native().unwrap().renderer().unwrap().render_texture(snap.to_node().unwrap(), Some(&area));
    let mut bytes = vec![0; w * h * 4];
    texture.download(&mut bytes, w * 4);
    let keep = w - (8.0 * s).ceil() as usize;
    (bytes.chunks_exact(w * 4).flat_map(|r| r[..keep * 4].chunks_exact(4).map(|p| u32::from_ne_bytes(p.try_into().unwrap()))).collect(), keep)
}
/// El mismo dibujo. Según la altura, el redondeo de la tarjeta gráfica cambia algún tono en una unidad.
fn alike(a: &[u32], b: &[u32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a == b || (0..32).step_by(8).all(|n| (a >> n & 0xFF).abs_diff(b >> n & 0xFF) <= 1))
}
/// Texto que selecciona un doble clic a esa altura de la rejilla.
fn word_at(v: &TerminalView, y: i32) -> String {
    let (f, c) = (v.font(), v.config());
    let p = (c.padding_x + f.cell().0 * 1.5, (((c.padding_y * f.scale).round() + y as f64) + 0.5) / f.scale);
    for _ in 0..2 {
        v.mouse_down(1, p, NONE);
        v.mouse_up(NONE)
    }
    v.session().with(|t| t.selection.take().and_then(|s| { t.selection = Some(s); t.selected_text() })).unwrap_or_default()
}
/// Contenido con todo lo que puede sobresalir de una fila.
fn fill(v: &TerminalView, n: usize) {
    let rows: String = (0..n).map(|i| format!("\r\nf{i}Ágj │┃╲⣿█ \x1b[4{}mfondo\x1b[0m \x1b[4:3mondas\x1b[0m \x1b[9mtacha\x1b[0m 日本", i % 8)).collect();
    feed(v, &rows)
}

/// Filas a medias: dibujo, recorte, clics y filas guardadas.
async fn partial(t: &Test, v: &TerminalView, cards: bool) {
    let ch = v.font().ch;
    let (rows, pad) = (v.grid().1, (v.config().padding_y * v.font().scale).round() as usize);
    // Con tarjetas, los márgenes de los lados llevan el marco y la marca de posición: ahí no se mira.
    let pixels = |v: &TerminalView| {
        let (p, w) = pixels(v);
        if !cards {
            return (p, w);
        }
        let (from, n) = ((v.config().padding_x * v.font().scale).round() as usize, v.grid().0 * v.font().cw as usize);
        (p.chunks(w).flat_map(|r| r[from..from + n].iter().copied()).collect(), n)
    };
    v.session().with(|t| t.clear_all());
    fill(v, 300);
    v.session().with(|t| {
        t.scroll_view(50);
        let l = t.view_top();
        t.selection = Some(Selection::new(GridPoint::new(l + 1, 3), GridPoint::new(l + rows - 2, 9)))
    });
    let (whole, w) = pixels(v);
    let blank = whole[0];
    let area = rows * ch as usize;
    // Parte de un fotograma dentro de la rejilla, por filas de píxeles.
    let part = |p: &[u32], from: usize, n: usize| p[(pad + from) * w..(pad + from + n) * w].to_vec();
    let (mut moved, mut clean) = (true, true);
    let mut n = 0;
    for step in [1, 4, ch - 6] {
        n += step as usize;
        touch(v, step);
        let (now, _) = pixels(v);
        moved &= alike(&part(&now, n, area - n), &part(&whole, 0, area - n));
        clean &= now[..pad * w].iter().chain(&now[(pad + area) * w..]).all(|p| *p == blank);
        if n == 5 {
            let (first, last) = v.session().with(|t| {
                let l = t.layout();
                let text = |r: &RowSpot| t.line(r.line).map_or(String::new(), |l| l.text());
                (text(&l.rows[0]), text(l.rows.last().unwrap()))
            });
            let old = v.session().with(|t| t.selection);
            let (a, b) = (word_at(v, 0), word_at(v, area as i32 - 1));
            t.check("los clics en las filas cortadas dan en su texto", a.len() > 2 && b.len() > 2 && a != b && first.starts_with(&a) && last.starts_with(&b));
            t.check("la fila de abajo empieza donde se dibuja", word_at(v, 5) != word_at(v, 4));
            v.session().with(|t| t.selection = old)
        }
    }
    t.check("a medias se ve lo mismo, corrido unos píxeles", moved);
    t.check("nada sobre los márgenes", clean);
    touch(v, 1);
    let upper = pixels(v).0;
    touch(v, 5 - ch);
    let row = ch as usize;
    t.check("la fila cortada enseña su parte", alike(&part(&pixels(v).0, 0, area - row), &part(&upper, row - 5, area - row)));

    // Lo guardado tiene que dar el mismo dibujo que hacerlo de nuevo.
    let same = |name: &str, change: &dyn Fn()| {
        let before = pixels(v).0;
        change();
        let cached = pixels(v).0;
        v.forget_rows();
        t.check(&format!("se redibuja al cambiar {name}"), cached != before && cached == pixels(v).0)
    };
    same("la selección", &|| v.session().with(|t| t.selection = None));
    same("el texto", &|| {
        v.session().with(|t| t.scroll_to_bottom());
        pixels(v);
        feed(v, "\x1b[5;1Hcambiado")
    });
    // Lejos del final: al cambiar de tamaño, el shell vuelve a escribir su prompt.
    v.session().with(|t| t.scroll_view(100));
    let plain = (*t.app.config()).clone();
    same("el tema", &|| t.app.reload(Config::parse("theme = ant-light")));
    t.app.reload(plain);
    same("la letra", &|| t.app.perform("increase_font_size:2"));
    let step = v.session().with(|t| t.layout().rows.windows(2).all(|r| r[1].y - r[0].y == v.font().ch));
    t.check("las filas miden lo que la letra", step && v.font().ch != ch);
    t.app.perform("reset_font_size");
    for _ in 0..40 {
        touch(v, 5 * ch + 3);
        pixels(v);
    }
    let at = v.session().with(|t| t.line(t.view_top() + 2).map_or(String::new(), |l| l.text()));
    let before = pixels(v).0;
    t.app.perform("start_search");
    v.search_entry().expect("sin buscador").set_text(at.split_inclusive('Á').next().unwrap());
    t.until("busca una fila que ya se ve", || v.match_count() == 1).await;
    let found = pixels(v).0;
    v.end_search();
    t.check("se redibuja al encontrar y al dejar de buscar", found != before && pixels(v).0 == before);
    let kept = v.forget_rows();
    t.check("las filas guardadas no se acumulan", kept > rows && kept <= 3 * rows + 2);
    v.session().with(|t| {
        t.selection = None;
        t.scroll_to_bottom()
    })
}

/// Píxeles por encima de la vista.
fn above(v: &TerminalView) -> i64 {
    v.session().with(|t| t.layout().scroll.map_or(0, |s| s.0))
}
/// Píxeles que faltan para el final.
fn left(v: &TerminalView) -> i64 {
    let area = v.grid().1 as i64 * v.font().ch as i64;
    v.session().with(|t| t.layout().scroll.map_or(0, |(above, total)| total - area - above))
}
/// Lo que recorre la inercia, cómo se interrumpe y qué pasa después.
async fn glides(t: &Test, v: &TerminalView) {
    let (ch, scale) = (v.font().ch as i64, v.font().scale);
    let settled = SETTLE + Duration::from_millis(200);
    // La distancia la fija la velocidad, no los fotogramas: se repite con el hilo ocupado, que deja pasar muy pocos.
    let mut far = [0; 2];
    for (n, busy) in [false, true].into_iter().enumerate() {
        v.session().with(|t| {
            t.scroll_to_bottom();
            t.scroll_view(20)
        });
        let load = busy.then(|| {
            glib::timeout_add_local(Duration::from_millis(140), || {
                std::thread::sleep(Duration::from_millis(110));
                glib::ControlFlow::Continue
            })
        });
        let from = left(v);
        v.glide(-800.0);
        pause(Duration::from_millis(1800)).await;
        if let Some(l) = load {
            l.remove()
        }
        far[n] = left(v) - from
    }
    let whole = (800.0 / 4.0 * scale) as i64;
    t.check(&format!("la inercia recorre lo mismo con pocos fotogramas: {far:?} de {whole}"), far.iter().all(|f| (whole - 5..=whole + 1).contains(f)));

    // Parada en la última fila, no puede dejar la vista a unos píxeles del final. El zoom la lleva a él al momento.
    let ways: [(&str, &dyn Fn()); 5] = [
        ("un botón que no selecciona", &|| {
            v.mouse_down(9, (60.0, 160.0), NONE);
            v.mouse_up(NONE)
        }),
        ("el zoom", &|| t.app.perform("increase_font_size:1")),
        ("una fracción de paso de la rueda", &|| v.scroll(0.1, gdk::ScrollUnit::Wheel, NONE)),
        ("un resultado de búsqueda", &|| t.app.perform("navigate_search:previous")),
        ("otra inercia que no llega a moverse", &|| v.glide(0.0)),
    ];
    for (name, stop) in ways {
        v.session().with(|t| t.scroll_to_bottom());
        if name.contains("búsqueda") {
            feed(v, "\r\ncasi-al-final");
            fill(v, 9);
            t.app.perform("start_search");
            v.search_entry().expect("sin buscador").set_text("casi-al-final");
            t.until("busca una fila del final", || v.match_count() == 1).await;
            v.session().with(|t| t.scroll_to_bottom())
        }
        touch(v, 4 * ch as i32);
        v.glide((4 * ch - 8) as f64 * 4.0 / scale);
        let limit = Instant::now() + Duration::from_secs(3);
        while left(v) >= ch && Instant::now() < limit {
            pause(Duration::from_millis(4)).await
        }
        let before = left(v);
        stop();
        let stopped = left(v);
        pause(settled).await;
        t.check(&format!("si {name} corta la inercia en la última fila, vuelve al final"), before > 0 && before < ch && (stopped > 0 || name == "el zoom") && end(v));
        v.end_search();
        t.app.perform("reset_font_size")
    }
    v.scroll(-0.1, gdk::ScrollUnit::Wheel, NONE);

    // Ir a un sitio concreto manda sobre la inercia, aunque no haga falta moverse.
    v.session().with(|t| t.scroll_to_bottom());
    feed(v, "\r\nsolo-una-vez");
    fill(v, 25);
    v.session().with(|t| t.scroll_view(5));
    t.app.perform("start_search");
    v.search_entry().expect("sin buscador").set_text("solo-una-vez");
    t.until("busca una fila a la vista", || v.match_count() == 1).await;
    touch(v, 5);
    v.glide(-1500.0);
    pause(Duration::from_millis(40)).await;
    t.app.perform("navigate_search:previous");
    let at = top(v);
    pause(settled).await;
    t.check("la inercia no se lleva el resultado de la búsqueda", top(v) == at && !end(v));
    v.end_search();
    v.session().with(|t| t.scroll_view(isize::MAX / 2));
    touch(v, -5 * ch as i32 - 5);
    v.glide(800.0);
    pause(Duration::from_millis(40)).await;
    t.app.perform("scroll_to_top");
    let at = top(v);
    pause(settled).await;
    t.check("ni la vista del principio", top(v) == at && at.1 == 0);
    v.session().with(|t| {
        t.scroll_to_bottom();
        t.scroll_view(30)
    })
}
/// Cuándo vuelve la vista al final y cuándo no.
async fn follow(t: &Test, v: &TerminalView, cards: bool) {
    let ch = v.font().ch;
    let settled = SETTLE + Duration::from_millis(150);
    touch(v, 5);
    v.follow_soon(SETTLE);
    t.check("un roce mueve la vista", !end(v));
    pause(settled).await;
    t.check("y vuelve al final", end(v));

    touch(v, 5);
    let at = top(v);
    fill(v, 40);
    pause(settled).await;
    t.check("la salida no arrastra la vista durante el gesto", top(v) == at && !end(v));
    v.follow_soon(SETTLE);
    pause(settled).await;
    t.check("un roce mientras llega salida vuelve al final", end(v));

    touch(v, 2 * ch + 5);
    v.follow_soon(SETTLE);
    fill(v, 200);
    let (at, high) = (top(v), above(v));
    pause(settled).await;
    t.check("quien se aleja más de una fila se queda", top(v) == at);
    touch(v, -4 * ch);
    v.follow_soon(SETTLE);
    pause(settled).await;
    // Con tarjetas, por el camino puede haber una cabecera: se cuentan píxeles en vez de líneas.
    let down = |n: i64| if cards { above(v) == high + n * ch as i64 } else { top(v) == (at.0 + n as usize, at.1) };
    t.check("bajar por la salida nueva no salta nada", down(4));
    v.scroll(1.0, gdk::ScrollUnit::Wheel, NONE);
    t.check("la rueda por pasos baja tres filas", down(7));

    v.glide(-1500.0);
    let at = top(v);
    t.until("la inercia sigue el movimiento", || top(v).0 + 3 < at.0).await;
    v.mouse_down(1, (60.0, 60.0), NONE);
    v.mouse_up(NONE);
    let at = top(v);
    pause(Duration::from_millis(100)).await;
    t.check("y un clic la detiene", top(v) == at);
    pause(CLICKS + Duration::from_millis(150)).await;
    t.check("lejos del final se queda donde la paró el clic", top(v) == at);
    use gdk::InputSource::*;
    t.check("solo un trackpad avisa de que se levantan los dedos", [None, Some(Mouse), Some(Pen), Some(Trackpoint), Some(Touchscreen)].iter().all(|s| !tells_end(*s)) && tells_end(Some(Touchpad)));
    glides(t, v).await;
    v.glide(60_000.0);
    t.until("la inercia que llega al final se queda en él", || end(v)).await;
    touch(v, 5);
    v.follow_soon(SETTLE);
    v.glide(-40.0);
    pause(settled).await;
    t.check("un roce no lleva inercia", end(v));
    for (n, name) in [(1, "1 píxel"), (ch / 2 - 1, "casi media fila")] {
        touch(v, n);
        v.follow_soon(SETTLE);
        v.glide(-1500.0);
        fill(v, 40);
        pause(settled).await;
        t.check(&format!("un roce de {name} no lleva inercia por rápido que sea"), end(v));
        v.session().with(|t| t.scroll_to_bottom())
    }
    touch(v, ch / 2 + 1);
    v.follow_soon(SETTLE);
    v.glide(-1500.0);
    pause(Duration::from_millis(1600)).await;
    t.check("un gesto corto y rápido desde el final sí", !end(v) && left(v) > 5 * ch as i64);
    v.session().with(|t| t.scroll_to_bottom());

    // Con el botón pulsado
    touch(v, 5);
    v.follow_soon(SETTLE);
    let at = top(v);
    v.mouse_down(1, (60.0, 160.0), NONE);
    pause(settled).await;
    t.check("no vuelve con el botón pulsado", top(v) == at);
    v.mouse_up(NONE);
    pause(CLICKS - Duration::from_millis(100)).await;
    t.check("tras un clic espera por si viene otro", top(v) == at);
    pause(Duration::from_millis(250)).await;
    t.check("y después vuelve", end(v));

    touch(v, 5);
    fill(v, 40);
    let at = top(v);
    v.mouse_down(1, (60.0, 160.0), NONE);
    v.mouse_dragged((160.0, 160.0), NONE);
    v.mouse_up(NONE);
    pause(settled).await;
    t.check("lo seleccionado tras un roce se queda a la vista", top(v) == at && v.session().with(|t| t.selected_text().is_some()));

    v.session().with(|t| t.scroll_to_bottom());
    feed(v, "\x1b[2J\x1b[H\x1b]8;;prueba:x\x07enlace\x1b]8;;\x07");
    touch(v, 5);
    v.session().with(|t| t.selection = Some(Selection::new(GridPoint::new(t.first_abs(), 0), GridPoint::new(t.first_abs(), 5))));
    feed(v, &format!("\x1b[{};1H", v.grid().1));
    fill(v, 20);
    v.mouse_down(1, (20.0, v.config().padding_y + 8.0), gdk::ModifierType::CONTROL_MASK);
    v.mouse_up(NONE);
    v.follow_soon(SETTLE);
    pause(settled).await;
    t.check("abrir un enlace con algo seleccionado no retiene la vista", end(v) && v.session().with(|t| t.selection.is_some()));

    // Un programa pide el ratón a mitad de una selección.
    v.mouse_down(1, (60.0, 160.0), NONE);
    feed(v, "\x1b[?1000h");
    v.mouse_down(3, (60.0, 160.0), NONE);
    v.mouse_up(NONE);
    touch(v, 5 * ch);
    t.check("con un programa que usa el ratón la vista no se mueve", end(v));
    feed(v, "\x1b[?1000l");
    touch(v, 5);
    v.follow_soon(SETTLE);
    pause(settled).await;
    t.check("al soltar siempre acaba la selección", end(v));
    // El shell recibió los clics como texto.
    v.send_text("\x03");
    pause(Duration::from_millis(200)).await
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
