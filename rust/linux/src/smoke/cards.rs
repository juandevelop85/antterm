//! Las tarjetas de comandos con un bash real y la carpeta personal temporal de la prueba.
use super::*;

const ALT: gdk::ModifierType = gdk::ModifierType::ALT_MASK;

fn settings(extra: &str) -> Config {
    Config::parse(&format!("cursor-style-blink = false\nconfirm-close-surface = false\ngit-panel = hidden\n{extra}"))
}
fn frames(v: &TerminalView) -> Vec<Frame> {
    v.session().with(|t| t.layout().frames)
}
/// Tarjetas terminadas con la cabecera a la vista.
fn done(v: &TerminalView) -> Vec<Frame> {
    frames(v).into_iter().filter(|f| f.header.is_some() && f.state == CardState::Done).collect()
}
fn header(v: &TerminalView, id: u32) -> String {
    v.session().with(|t| t.card_header(id, false, Instant::now())).map_or(String::new(), |h| h.cells.iter().map(|c| c.text()).collect())
}
fn buttons(v: &TerminalView, id: u32) -> Vec<Button> {
    v.session().with(|t| t.card_header(id, true, Instant::now())).map_or(Vec::new(), |h| h.buttons)
}
fn offers(v: &TerminalView, id: u32) -> bool {
    buttons(v, id).iter().any(|b| b.action == CardAction::Repeat && b.enabled)
}
fn prompt(v: &TerminalView) -> String {
    v.session().with(|t| t.row_text(t.cursor_y()))
}
/// Márgenes en píxeles físicos.
fn pad(v: &TerminalView) -> (i32, i32) {
    let (c, s) = (v.config(), v.font().scale);
    ((c.padding_x * s).round() as i32, (c.padding_y * s).round() as i32)
}
/// Punto de la vista en una columna y altura de la rejilla.
fn at(v: &TerminalView, col: usize, y: i32) -> (f64, f64) {
    let (f, (px, py)) = (v.font(), pad(v));
    ((px as f64 + (col as f64 + 0.5) * f.cw as f64) / f.scale, (py as f64 + y as f64 + 0.5) / f.scale)
}
fn hover(v: &TerminalView, col: usize, y: i32) {
    v.pointer_moved(Some(at(v, col, y)), NONE)
}
fn click(v: &TerminalView, p: (f64, f64)) {
    v.mouse_down(1, p, NONE);
    v.mouse_up(NONE)
}
fn drag(v: &TerminalView, a: (f64, f64), b: (f64, f64), s: gdk::ModifierType) {
    v.mouse_down(1, a, s);
    v.mouse_dragged(b, s);
    v.mouse_up(s)
}
/// Color en un punto de la vista, en píxeles físicos.
fn pixel(v: &TerminalView, x: i32, y: i32) -> u32 {
    let (p, w) = pixels(v);
    p.get(y as usize * w + x as usize).map_or(0, |p| p & 0xFF_FFFF)
}
/// Color del lado izquierdo de un marco.
fn side(v: &TerminalView, c: &Frame) -> u32 {
    let (x, y) = pad(v);
    pixel(v, x * 3 / 8, y + (c.top.max(0) + c.bottom) / 2)
}
/// Opciones del menú abierto: título, si se puede elegir y ayuda.
fn options(w: &gtk::Widget, out: &mut Vec<(String, bool, Option<String>)>) {
    let mut next = w.first_child();
    while let Some(w) = next {
        if w.find_property("role").is_some() && w.find_property("text").is_some() {
            out.push((w.property::<Option<String>>("text").unwrap_or_default(), w.is_sensitive(), w.tooltip_text().map(|s| s.into())))
        }
        options(&w, out);
        next = w.next_sibling()
    }
}

impl Test {
    fn run(&self, command: &str) {
        self.view().send_text(&format!("{command}\r"))
    }
    /// Espera a que haya `n` tarjetas, la última en el prompt.
    async fn ready(&self, n: usize, what: &str) {
        let v = self.view();
        let ok = || { let f = frames(&v); f.len() == n && f.last().is_some_and(|f| f.state == CardState::Writing) };
        self.until(what, ok).await;
        if !ok() {
            println!("  se esperaban {n} tarjetas: {:?}\n{}", frames(&v), v.session().with(|t| t.screen_text()))
        }
    }
    async fn copied(&self) -> String {
        self.view().clipboard().read_text_future().await.ok().flatten().map(|s| s.into()).unwrap_or_default()
    }
    /// Pulsa un botón de una tarjeta como lo haría el usuario: primero pasa por encima.
    fn press(&self, action: CardAction, card: &Frame, clicks: usize) {
        let v = self.view();
        let y = card.header.unwrap() + v.font().ch / 2;
        hover(&v, 1, y);
        let Some(b) = buttons(&v, card.card).into_iter().find(|b| b.action == action) else { return self.check(&format!("botón {action:?}"), false) };
        hover(&v, b.from + 1, y);
        (0..clicks).for_each(|_| click(&v, at(&v, b.from + 1, y)))
    }
    /// Abre el menú contextual en un punto, lo lee y lo cierra.
    async fn menu(&self, p: (f64, f64)) -> Vec<(String, bool, Option<String>)> {
        let v = self.view();
        v.mouse_down(3, p, NONE);
        v.mouse_up(NONE);
        let mut out = Vec::new();
        options(v.upcast_ref(), &mut out);
        let mut next = v.first_child();
        while let Some(w) = next {
            next = w.next_sibling();
            w.downcast_ref::<gtk::Popover>().iter().for_each(|p| p.popdown())
        }
        pause(Duration::from_millis(80)).await;
        out
    }
    async fn clear(&self) {
        self.run("clear");
        self.ready(1, "clear deja el panel limpio").await
    }
    /// Siempre el mismo contenido, para mirar el aspecto.
    async fn scene(&self) {
        for (i, c) in ["clear", "stty size", "ls /nada", "printf 'una línea\\notra línea\\n'", "(exit 130)"].iter().enumerate() {
            self.run(c);
            self.ready(i + 1, &format!("escena: {c}")).await
        }
    }
}

pub async fn cards(t: &Test) {
    sh("cd ~; printf \"PS1='\\\\\\\\W $ '\\n\" > .bash_profile; git init -q -b main tienda");
    ordinary(t).await;
    t.app.reload(settings(""));
    t.app.perform("new_tab");
    let v = t.view();
    t.until("el panel nuevo se dibuja", || v.is_mapped() && v.width() > 200).await;
    t.ready(1, "el shell integrado empieza una tarjeta").await;
    t.run("cd ~/tienda");
    t.ready(2, "entra en la carpeta").await;
    basics(t, &v).await;
    keyboard(t, &v).await;
    mouse(t, &v).await;
    scrolled(t, &v).await;
    running(t, &v).await;
    looks(t, &v).await;
    classic(t, &v).await
}

/// Lo de siempre, en una pestaña con tarjetas y sin la de la vista clásica.
async fn ordinary(t: &Test) {
    t.app.reload(Config { confirm_close: false, ..Config::default() });
    let old = t.view();
    t.app.perform("new_tab");
    t.app.perform("goto_tab:1");
    t.until("la pestaña clásica", || t.view() == old).await;
    t.app.perform("close_surface");
    t.until("solo queda la de tarjetas", || t.app.current().unwrap().tabs.borrow().len() == 1 && t.view() != old).await;
    let gone = old.downgrade();
    drop(old);
    t.until("la pestaña cerrada se libera", || gone.upgrade().is_none()).await;
    t.app.reload(Config::default());
    t.mode.set("con tarjetas");
    t.ready(1, "empieza una").await;
    terminal(t, true).await;
    t.mode.set("")
}

async fn basics(t: &Test, v: &TerminalView) {
    let (red, accent) = v.session().with(|t| (t.colors().palette[1], t.colors().cursor.unwrap()));
    t.clear().await;
    t.check("los scripts van a la caché temporal", std::path::Path::new(&std::env::var("XDG_CACHE_HOME").unwrap()).join("antterm/bash/ant.bash").exists());
    t.check("la que se escribe, con acento", side(v, &frames(v)[0]) == accent);
    t.run("stty size");
    t.ready(2, "comando correcto").await;
    let (cols, rows) = v.grid();
    t.shows("el tamaño del programa no cambia", &format!("{rows} {cols}")).await;
    t.check("cabecera con carpeta y rama, sin duración si es breve", header(v, done(v)[0].card).trim() == "~/tienda · main");
    t.run("printf 'FAIL carrito.test.ts\\n1 failed, 34 passed\\n'; (exit 3)");
    t.ready(3, "comando fallido").await;
    let (good, failed) = (done(v)[0], done(v)[1]);
    t.check("tarjeta fallida en rojo", side(v, &failed) == red && ![red, accent].contains(&side(v, &good)) && header(v, failed.card).contains("Error 3"));
    pause(Duration::from_millis(50)).await;
    t.check("la descripción accesible dice cómo acabó", v.description().starts_with("~/tienda · main · Error 3\nprintf") && gtk::test_accessible_has_property(v, gtk::AccessibleProperty::Description));
    t.shot("11-tarjetas").await;
    // Ctrl+L quita las tarjetas de la pantalla y deja como última una del historial: no es una noticia.
    t.run("seq 100");
    t.shows("salida que llega al historial", "\n100").await;
    t.run("echo nuevo");
    t.until("se describe el último", || v.description().ends_with("echo nuevo")).await;
    let last = v.description();
    v.send_text("\x0c");
    t.until("Ctrl+L limpia la pantalla", || !v.session().with(|t| t.screen_text().contains("nuevo"))).await;
    pause(Duration::from_millis(100)).await;
    t.check("y no describe un comando anterior", v.description() == last);
    t.run(&format!(": {}", "a".repeat(3000)));
    t.until("un comando muy largo se describe en parte", || v.description() != last).await;
    t.check("con un límite", (200..300).contains(&v.description().chars().count()));
    t.clear().await;
    t.run("stty size");
    t.ready(2, "comando correcto").await;
    t.run("printf 'FAIL carrito.test.ts\\n1 failed, 34 passed\\n'; (exit 3)");
    t.ready(3, "comando fallido").await;
    let (good, failed) = (done(v)[0], done(v)[1]);

    t.press(CardAction::CopyOutput, &failed, 1);
    t.check("copiar salida", t.copied().await == "FAIL carrito.test.ts\n1 failed, 34 passed");
    t.shot("12-tarjetas-botones").await;
    t.press(CardAction::CopyCommand, &good, 1);
    t.check("copiar comando", t.copied().await == "stty size");
    let count = frames(v).len();
    t.press(CardAction::Repeat, &good, 2);
    t.until("repetir escribe el comando una vez, aunque sea un doble clic", || prompt(v).ends_with("$ stty size")).await;
    pause(Duration::from_millis(500)).await;
    t.check("repetir no ejecuta", prompt(v).ends_with("$ stty size") && frames(v).len() == count);
    t.check("con algo escrito no se puede repetir", !offers(v, good.card));
    // Sin mover el ratón, el botón sigue debajo: otro clic, ya sin contar como doble, no hace otra cosa.
    let still = buttons(v, good.card).into_iter().find(|b| b.action == CardAction::Repeat).unwrap().from + 1;
    v.clipboard().set_text("nada");
    click(v, at(v, still, good.header.unwrap() + v.font().ch / 2));
    pause(Duration::from_millis(300)).await;
    t.check("un segundo clic tras Repetir no hace nada", t.copied().await == "nada" && prompt(v).ends_with("$ stty size") && v.session().with(|t| t.selection.is_none()));
    t.check("sobre un botón desactivado no sale la mano", !v.has_hand());
    t.shot("25-tarjetas-repetir-desactivado").await;
    v.send_text("\x15");
    t.until("el prompt queda vacío", || prompt(v).trim_end().ends_with('$')).await;

    // Ni al acabar el comando ni al fallar se mueven los botones.
    v.pointer_moved(None, NONE);
    for (command, end) in [("sleep 0.6", " s"), ("sleep 0.6; (exit 3)", "Error 3 · ")] {
        t.clear().await;
        t.run(command);
        t.until("en marcha", || frames(v).last().is_some_and(|f| f.state == CardState::Running)).await;
        let id = frames(v).last().unwrap().card;
        let places = |v| buttons(v, id).iter().map(|b| (b.from, b.to)).collect::<Vec<_>>();
        let before = places(v);
        t.ready(2, "acaba").await;
        t.check(&format!("los botones siguen en su sitio tras «{command}»"), before.len() == 3 && places(v) == before && header(v, id).contains(end) && header(v, id).ends_with(" s"))
    }
    // La mano se quita si el botón se va de debajo del ratón.
    let c = done(v)[0];
    hover(v, buttons(v, c.card)[0].from + 1, c.header.unwrap() + 4);
    t.check("la mano sobre un botón", v.has_hand());
    v.session().write(b"clear\r".to_vec());
    t.until("la mano se quita sola, sin mover el ratón", || !v.has_hand()).await;
    v.pointer_moved(None, NONE);
    t.ready(1, "limpio").await
}

async fn keyboard(t: &Test, v: &TerminalView) {
    let (red, accent) = v.session().with(|t| (t.colors().palette[1], t.colors().cursor.unwrap()));
    t.run("stty size");
    t.ready(2, "comando correcto otra vez").await;
    t.run("printf 'FAIL carrito.test.ts\\n1 failed, 34 passed\\n'; (exit 3)");
    t.ready(3, "comando fallido otra vez").await;
    let (good, failed) = (done(v)[0], done(v)[1]);
    t.app.perform("previous_command");
    t.check("previous_command selecciona", { pixels(v); v.selected_card() == Some(failed.card) } && side(v, &failed) == accent);
    t.check("solo la seleccionada lleva el acento", side(v, frames(v).last().unwrap()) != accent);
    t.shot("13-tarjetas-seleccionada").await;
    t.app.perform("previous_command");
    t.check("otra vez, la anterior", v.selected_card() == Some(good.card));
    t.app.perform("previous_command");
    t.check("antes de la primera no hay nada", v.selected_card() == Some(good.card));
    t.app.perform("next_command");
    v.clipboard().set_text("nada");
    t.app.perform("copy_to_clipboard");
    t.check("copiar sin texto seleccionado copia la salida de la seleccionada", t.copied().await == "FAIL carrito.test.ts\n1 failed, 34 passed");
    t.app.perform("next_command");
    t.check("detrás de la última se quita la selección", v.selected_card().is_none() && side(v, &failed) == red && side(v, frames(v).last().unwrap()) == accent);
    t.app.perform("previous_command");
    v.send_text("x");
    t.check("escribir la quita", v.selected_card().is_none());
    v.send_text("\x15");
    t.app.perform("previous_command");
    click(v, at(v, 40, v.grid().1 as i32 * v.font().ch - 2));
    t.check("un clic también", v.selected_card().is_none());

    // Varias líneas: con pegado delimitado se escriben enteras y sin él no se ofrecen. Sin `lithist`, bash las une en una.
    t.run("shopt -s lithist");
    t.clear().await;
    t.run("for i in uno dos\rdo echo $i\rdone");
    t.ready(2, "comando de varias líneas").await;
    let lines = done(v)[0];
    t.press(CardAction::Repeat, &lines, 1);
    t.until("repetir varias líneas las escribe", || v.session().with(|t| t.screen_text().matches("echo $i").count() == 2)).await;
    pause(Duration::from_millis(300)).await;
    t.check("sin ejecutarlas", frames(v).len() == 2 && frames(v)[1].state == CardState::Writing);
    v.send_text("\x03");
    pause(Duration::from_millis(200)).await;
    t.run("bind 'set enable-bracketed-paste off'; echo ya");
    t.ready(3, "sin pegado delimitado").await;
    t.check("sin pegado delimitado no se ofrece repetir varias líneas", v.session().with(|t| !t.modes().bracketed_paste) && !offers(v, lines.card) && offers(v, done(v)[1].card));
    let items = t.menu(at(v, 3, done(v)[0].header.unwrap() + 4)).await;
    t.check("el menú dice por qué", items.contains(&("Repetir".into(), false, Some("Este shell ejecutaría cada línea al escribirla".into()))));
    t.run("bind 'set enable-bracketed-paste on'");
    t.ready(4, "con él otra vez").await
}

async fn mouse(t: &Test, v: &TerminalView) {
    let ch = v.font().ch;
    t.clear().await;
    t.run("echo uno dos");
    t.ready(2, "una tarjeta").await;
    t.run("echo tres cuatro");
    t.ready(3, "dos tarjetas").await;
    let (a, b) = (done(v)[0], done(v)[1]);
    let row = |s: &str| v.session().with(|t| *t.layout().rows.iter().find(|r| t.line(r.line).is_some_and(|l| l.text().starts_with(s))).expect("fila"));
    let (one, two) = (row("uno dos"), row("tres cuatro"));
    let first = v.session().with(|t| *t.layout().rows.iter().find(|r| r.from > 0).expect("comando corrido"));
    let mid = |r: &RowSpot| r.y + ch / 2;
    let text = || v.session().with(|t| t.selected_text()).unwrap_or_default();

    hover(v, 1, a.header.unwrap() + 4);
    v.mouse_down(1, at(v, 4, mid(&one)), NONE);
    hover(v, 3, b.header.unwrap() + 4);
    v.mouse_dragged(at(v, 3, mid(&two)), NONE);
    let hot = |f: &Frame| { let y = pad(v).1 + f.header.unwrap() + ch / 2; let (p, w) = pixels(v); let from = v.grid().0 * v.font().cw as usize * 6 / 10; p[(y - 4) as usize * w..(y + 4) as usize * w].chunks(w).any(|r| r[from..w - 20].iter().any(|c| *c != r[from])) };
    t.check("al arrastrar no van apareciendo botones", hot(&a) && !hot(&b));
    v.mouse_up(NONE);
    t.check("selección entre dos tarjetas sin cabeceras", text() == "dos\necho tres cuatro\ntres");
    v.pointer_moved(None, NONE);
    t.shot("14-tarjetas-seleccion").await;
    pause(CLICKS).await;
    click(v, at(v, 6, mid(&first)));
    click(v, at(v, 6, mid(&first)));
    t.check("clic en la celda correcta bajo una cabecera", text() == "uno");
    drag(v, at(v, 5, mid(&first)), at(v, 6, mid(&one)), ALT);
    t.check("rectángulo sobre el comando corrido", text() == "un\nos");
    t.shot("15-tarjetas-rectangulo").await;
    drag(v, at(v, 20, mid(&one)), at(v, 15, mid(&first)), ALT);
    t.check("el rectángulo sigue al ratón más allá del comando", v.session().with(|t| t.selected_columns(&t.selection?, first.line)) == Some((first.from + 15, first.from + 20)));
    pause(CLICKS).await;
    let below = at(v, 40, v.grid().1 as i32 * ch - 2);
    click(v, below);

    // Menú contextual
    let names = |m: &[(String, bool, Option<String>)]| m.iter().map(|i| i.0.clone()).collect::<Vec<_>>();
    let items = t.menu(at(v, 3, a.header.unwrap() + 4)).await;
    t.check("el menú ofrece las acciones de la tarjeta", ["Copiar comando", "Copiar salida", "Copiar todo", "Repetir"].iter().all(|n| items.contains(&(n.to_string(), true, None))));
    let act = |name: &str| v.activate_action(&format!("card.{name}"), None).is_ok();
    // El menú pudo abrirse antes de escribir algo.
    v.send_text("x");
    t.until("algo escrito", || prompt(v).ends_with("$ x")).await;
    act("repeat");
    pause(Duration::from_millis(300)).await;
    t.check("repetir desde un menú viejo no añade nada", prompt(v).ends_with("$ x"));
    v.send_text("\x15");
    t.until("línea vacía", || prompt(v).trim_end().ends_with('$')).await;
    act("repeat");
    t.until("repetir desde el menú", || prompt(v).ends_with("$ echo uno dos")).await;
    v.send_text("\x15");
    act("copy-all");
    t.check("copiar todo", t.copied().await == "echo uno dos\nuno dos");
    t.check("fuera de las tarjetas, el menú de siempre", !names(&t.menu(below).await).contains(&"Copiar todo".into()));

    // Si puede faltar salida, no se ofrece copiarla.
    t.clear().await;
    t.run("printf 'parte\\n\\e]133;L;k=%s\\a' \"$_ant_key\"");
    t.ready(2, "tarjeta incompleta").await;
    let part = done(v)[0];
    let items = t.menu(at(v, 3, part.header.unwrap() + 4)).await;
    let why = |n: &str| items.contains(&(n.into(), false, Some("Falta parte de la salida".into())));
    let enabled: Vec<_> = buttons(v, part.card).iter().map(|b| b.enabled).collect();
    t.check("salida incompleta: ni botón ni menú para copiarla", v.session().with(|t| t.card(part.card).unwrap().incomplete) && enabled == [true, false, true] && why("Copiar salida") && why("Copiar todo"));
    v.clipboard().set_text("nada");
    t.app.perform("previous_command");
    t.app.perform("copy_to_clipboard");
    act("copy-all");
    act("copy-output");
    t.press(CardAction::CopyOutput, &part, 1);
    v.pointer_moved(None, NONE);
    t.check("ni con el atajo, ni con la acción", t.copied().await == "nada");
    v.send_text("\x15")
}

async fn scrolled(t: &Test, v: &TerminalView) {
    let ch = v.font().ch;
    t.run("clear; seq 1 200");
    t.ready(2, "tarjeta larga").await;
    t.app.perform("start_search");
    v.search_entry().expect("sin buscador").set_text("137");
    t.until("busca dentro de una tarjeta", || v.match_count() == 1 && v.session().with(|t| t.layout().rows.iter().any(|r| t.line(r.line).is_some_and(|l| l.text() == "137")))).await;
    t.shot("16-tarjetas-busqueda").await;
    v.end_search();

    // Cabecera cortada: nada sobre el margen, salvo el marco.
    t.app.perform("previous_command");
    let id = v.selected_card();
    t.app.perform("copy_to_clipboard");
    t.check("se copia entera aunque no quepa", t.copied().await.ends_with("199\n200"));
    v.session().with(|t| t.scroll_px(-(ch * 2 / 3) as i64));
    let clean = |v: &TerminalView| {
        let ((x, y), (p, w)) = (pad(v), pixels(v));
        let bottom = (y + v.grid().1 as i32 * ch) as usize;
        let inside = |r: usize| p[r * w + x as usize..r * w + x as usize + 20 * v.font().cw as usize].iter().all(|c| c & 0xFF_FFFF == v.background());
        inside(y as usize - 1) && inside(bottom)
    };
    t.check("cabecera cortada arriba, con los márgenes limpios", frames(v).iter().any(|f| Some(f.card) == id && f.header.is_some_and(|y| y < 0)) && clean(v));
    t.shot("17-tarjetas-cortada-seleccionada").await;
    v.session().with(|t| t.selection = None);
    t.app.perform("next_command");
    t.app.perform("scroll_to_top");
    v.session().with(|t| t.scroll_px(-(ch * 2 / 3) as i64));
    t.shot("17-tarjetas-cortada").await;
    t.app.perform("scroll_to_bottom")
}

async fn running(t: &Test, v: &TerminalView) {
    t.run("clear; echo compilando; sleep 3.4; echo listo");
    pause(Duration::from_millis(1300)).await;
    let time = || frames(v).last().map_or(String::new(), |f| header(v, f.card));
    let early = time();
    t.shot("18-tarjetas-en-marcha").await;
    let before = pixels(v).0;
    // `pixels` dibuja: a partir de aquí solo debe hacerlo el temporizador.
    pause(Duration::from_millis(1000)).await;
    t.check("el tiempo avanza en marcha", early.ends_with(" 1 s") && time().ends_with(" 2 s") && v.is_ticking() && pixels(v).0 != before);
    t.ready(2, "termina").await;
    t.until("sin temporizador en reposo", || !v.is_ticking()).await;

    t.run("vim -u NONE -i NONE -n /etc/os-release");
    t.until("vim ocupa todo", || v.session().with(|t| t.is_alt() && t.layout().frames.is_empty() && t.layout().rows.len() == t.rows())).await;
    pause(Duration::from_millis(300)).await;
    t.run(":q!");
    t.until("al salir vuelven las tarjetas", || frames(v).len() == 3).await;

    // Soltar fuera un botón que tenía un programa: los de la tarjeta no se quedan a la vista.
    let c = done(v)[0];
    hover(v, buttons(v, c.card)[0].from + 1, c.header.unwrap() + 4);
    feed(v, "\x1b[?1000h");
    v.mouse_down(3, at(v, 40, v.grid().1 as i32 * v.font().ch - 2), NONE);
    v.pointer_moved(None, NONE);
    v.mouse_dragged((-50.0, 60.0), NONE);
    let held = v.has_hand();
    v.mouse_up(NONE);
    t.check("al soltar fuera un botón que tenía un programa, se quitan los de la tarjeta", held && !v.has_hand());
    feed(v, "\x1b[?1000l");
    // Los dos avisos del ratón llegan a bash. Si Ctrl+C lo pilla a mitad de uno, el resto se queda en el prompt siguiente.
    t.until("bash termina de leer el ratón", || prompt(v).split_once('#').is_some_and(|(_, at)| at.trim_end().chars().count() == 2)).await;
    v.send_text("\x03");
    t.until("y Ctrl+C lo borra", || prompt(v).trim_end().ends_with('$')).await;

    // Al cerrar un panel con algo en marcha no queda nada pendiente.
    t.app.perform("new_split:right");
    t.until("otro panel", || t.view() != *v).await;
    t.ready(1, "con su tarjeta").await;
    let other = t.view();
    t.run("sleep 30");
    t.until("con el tiempo en marcha", || other.is_ticking()).await;
    t.app.perform("close_surface");
    other.draw(&gtk::Snapshot::new(), (0.0, 0.0));
    t.check("sin temporizador al cerrar el panel", !other.is_ticking());
    pause(Duration::from_millis(1100)).await;
    t.check("ni después", !other.is_ticking() && t.view() == *v);
    let gone = other.downgrade();
    drop(other);
    t.until("el panel cerrado se libera, con su historial", || gone.upgrade().is_none()).await;

    // Un shell que falla nada más empezar se queda a la vista, sin nada en marcha.
    t.app.perform("new_split:right");
    let dead = t.view();
    t.ready(1, "shell a punto de morir").await;
    t.run("exec sh -c 'sleep 0.2; exit 3'");
    t.until("el shell termina", || dead.session().with(|t| t.screen_text().contains("código 3")) || t.tab().panes().len() == 1).await;
    pause(Duration::from_millis(100)).await;
    t.check("sin temporizador tras morir el shell", !dead.is_ticking() && frames(&dead).iter().all(|f| f.state != CardState::Running));
    if t.tab().panes().len() == 2 {
        t.app.perform("close_surface")
    }
    t.until("queda un panel", || t.tab().panes().len() == 1).await
}

/// Aspecto en otras condiciones.
async fn looks(t: &Test, v: &TerminalView) {
    let red = v.session().with(|t| t.colors().palette[1]);
    t.app.reload(settings("theme = ant-light"));
    t.scene().await;
    hover(v, 1, done(v)[2].header.unwrap() + 4);
    t.shot("19-tarjetas-claro").await;
    t.app.perform("previous_command");
    t.shot("20-tarjetas-claro-seleccionada").await;
    v.pointer_moved(None, NONE);
    t.app.reload(settings("window-padding-x = 0\nwindow-padding-y = 0"));
    pause(Duration::from_millis(200)).await;
    t.scene().await;
    let reach = (3.0 * v.font().scale).round() as i32;
    t.check("ventana sin márgenes: líneas sin lados", frames(v).len() == 5 && pixel(v, 0, frames(v)[1].top - reach) == red && pixel(v, 0, frames(v)[1].bottom - 1) != red);
    t.shot("21-tarjetas-sin-margenes").await;
    t.run("seq 60");
    pause(Duration::from_millis(400)).await;
    t.shot("22-tarjetas-sin-margenes-llena").await;
    t.app.reload(settings(""));
    t.run("PS1='\\[\\e[44;30m\\] \\w \\[\\e[42m\\] main \\[\\e[0m\\] '");
    t.scene().await;
    v.send_text("npm run dev");
    pause(Duration::from_millis(200)).await;
    t.shot("23-tarjetas-prompt-con-fondo").await;
    v.send_text("\x15");
    t.run("PS1='\\W $ '");

    // Paneles estrechos: el de la izquierda queda sin foco.
    t.scene().await;
    t.app.perform("new_split:right");
    t.until("otro panel", || t.view() != *v && t.view().width() > 0).await;
    t.ready(1, "con su tarjeta").await;
    t.scene().await;
    let other = t.view();
    hover(&other, 1, done(&other)[1].header.unwrap() + 4);
    t.shot("26-tarjetas-division").await;
    // El marco del vecino no pasa del divisor.
    let edge = pixels(&other);
    t.check("los marcos no salen de su panel", edge.0.chunks(edge.1).all(|r| r[0] & 0xFF_FFFF == other.background()));
    for (cols, n, name) in [(45, 3, "28-tarjetas-45-columnas"), (35, 2, "24-tarjetas-estrecha"), (24, 1, "29-tarjetas-24-columnas")] {
        let extra = (other.grid().0 as f64 - cols as f64) * other.font().cell().0;
        t.app.perform(&format!("resize_split:right,{}", extra.round()));
        t.until(&format!("panel de unas {cols} columnas"), || other.grid().0.abs_diff(cols) <= 1).await;
        t.scene().await;
        let c = done(&other)[1];
        hover(&other, 1, c.header.unwrap() + 4);
        t.check(&format!("{n} botones en {} columnas", other.grid().0), buttons(&other, c.card).len() == n);
        t.shot(name).await
    }
    t.app.perform("close_surface");
    t.until("queda un panel", || t.tab().panes().len() == 1).await
}

async fn classic(t: &Test, v: &TerminalView) {
    t.scene().await;
    let size = v.grid();
    t.app.reload(settings("command-cards = false"));
    t.check("vista clásica al recargar con command-cards = false", v.session().with(|t| { let l = t.layout(); l.frames.is_empty() && l.rows.iter().all(|r| r.from == 0) }) && v.grid() == size);
    t.check("y sin la descripción del último comando", v.description().is_empty());
    t.shot("27-tarjetas-desactivadas").await;
    let rows = v.session().with(|t| t.layout().rows);
    t.app.perform("previous_command");
    t.check("sin tarjetas, el atajo no hace nada", v.selected_card().is_none() && v.session().with(|t| t.layout().rows) == rows);
    t.app.reload(settings(""));
    t.check("al activarlas vuelven", frames(v).len() == 5);
    t.app.reload(settings("command-cards = false"));
    t.app.perform("new_tab");
    t.until("pestaña nueva sin tarjetas", || t.view() != *v && t.view().session().with(|t| t.cursor_x() > 0)).await;
    t.run("echo cla''sica");
    t.shows("ejecuta", "\nclasica").await;
    t.app.reload(settings(""));
    t.check("sin integrar no hay ni rastro", frames(&t.view()).is_empty())
}
