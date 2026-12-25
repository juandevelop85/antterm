use super::cards::{find, last, marks, term, term_sb};
use crate::*;
use CardState::*;

const M: Metrics = Metrics { cell: 10, header: 14, gap: 6 };

fn with(mut t: Terminal) -> Terminal {
    t.set_metrics(M);
    t
}
/// `n` comandos con una línea de salida, y el prompt.
fn commands(n: usize) -> String {
    (0..n).map(|i| format!("<A>$ <B>c{i}\r\n<C:c{i}>s{i}\r\n<D:0>")).collect::<String>() + "<A>$ <B>"
}
fn lines(n: usize) -> String {
    (0..n).map(|i| format!("l{i}\r\n")).collect()
}
/// Filas (texto, y) de la disposición.
fn rows(t: &Terminal) -> Vec<(String, i32)> {
    t.layout().rows.iter().map(|r| (text(t, r), r.y)).collect()
}
fn text(t: &Terminal, r: &RowSpot) -> String {
    let mut s = String::new();
    t.line(r.line).unwrap().cells.iter().take(r.to).skip(r.from).for_each(|c| c.push_text(&mut s));
    s.trim_end().into()
}
fn named(v: &[(&str, i32)]) -> Vec<(String, i32)> {
    v.iter().map(|(s, y)| (s.to_string(), *y)).collect()
}

/// Lo mismo que `layout`, recorriendo todas las líneas: alto de cada fila y tarjeta desde la primera, y final del todo.
/// De quién es cada línea y qué se oculta sale de los datos de las tarjetas, sin preguntar a `card_at` ni `visible_columns`.
struct Linear {
    rows: Vec<LinearRow>,
    cards: Vec<LinearCard>,
    lowest: i64,
}
struct LinearRow {
    line: usize,
    y: i64,
    from: usize,
    to: usize,
}
struct LinearCard {
    id: u32,
    top: i64,
    state: CardState,
    bottom: i64,
}
impl LinearCard {
    fn headed(&self) -> bool {
        matches!(self.state, Running | Done)
    }
}
fn linear(t: &Terminal) -> Linear {
    let m = t.metrics;
    let (cell, header, gap) = (m.cell as i64, m.header as i64, m.gap as i64);
    let (first, end) = (t.first_abs(), t.first_abs() + t.total_lines());
    let (screen, cursor) = (end - t.rows(), end - t.rows() + t.cursor_y());
    let list: Vec<&Card> = t.cards().filter(|_| t.cards_active()).collect();
    // Líneas visibles: tarjeta y columnas.
    let (mut shown, mut i) = (Vec::new(), 0);
    for line in first..end {
        while list.get(i + 1).is_some_and(|c| c.start <= line) {
            i += 1
        }
        let (mut from, mut to) = (0, t.cols());
        if let Some(c) = list.get(i) {
            let start = c.input.filter(|_| c.state != Writing);
            let visible = start.map_or(c.prompt, |p| if p.col < t.cols() { p.line } else { p.line + 1 });
            if line < visible || line >= c.hidden.start && line < c.hidden.end {
                continue;
            }
            if let Some(p) = start.filter(|p| p.line == line) {
                from = p.col
            }
            if let Some(p) = c.command_end.filter(|p| p.line == line) {
                to = p.col
            }
        }
        shown.push((line, i, from, to))
    }
    let text = |y: usize| !t.line(y).unwrap().cells.iter().all(|c| c.is_blank());
    let used = shown.iter().map(|r| r.0).rfind(|y| *y > cursor && text(*y)).or(shown.iter().map(|r| r.0).find(|y| *y >= cursor)).unwrap();
    let (mut h, mut rows, mut cards) = (0, Vec::new(), Vec::<LinearCard>::new());
    let (mut start, mut bottom) = (None, 0);
    for (line, i, from, to) in shown {
        let mut top = h;
        if let Some(c) = list.get(i).filter(|c| cards.last().is_none_or(|l| l.id != c.id)) {
            if cards.last().is_some_and(|l| l.state != Loose || c.state != Loose) {
                h += gap
            }
            top = h;
            cards.push(LinearCard { id: c.id, top, state: c.state, bottom: 0 });
            if cards.last().unwrap().headed() {
                h += header
            }
        }
        if line >= screen && start.is_none() {
            start = Some(top)
        }
        rows.push(LinearRow { line, y: h, from, to });
        h += cell;
        if line <= used {
            bottom = h
        }
        if let Some(c) = cards.last_mut() {
            c.bottom = h
        }
    }
    assert_eq!(cards.len(), list.len(), "tarjeta sin filas visibles");
    let (start, height) = (start.unwrap(), t.rows() as i64 * cell);
    let lowest = if !list.is_empty() && (used + 1 == end || bottom - start > height) { (bottom - height).max(0) } else { start };
    if let Some(c) = cards.last_mut() {
        c.bottom = bottom.max(c.top + if c.headed() { header } else { 0 } + cell)
    }
    Linear { rows, cards, lowest }
}
/// Compara la vista con el cálculo lineal, fila a fila y punto a punto.
fn compare(t: &Terminal, l: &Linear) {
    let (view, m) = (t.layout(), t.metrics);
    let (cell, header, h) = (m.cell as i64, m.header as i64, t.rows() as i64 * m.cell as i64);
    // Si se ve el final, la vista sigue a la salida nueva.
    assert_eq!((view.scroll.is_none(), t.view.is_none()), (t.at_bottom(), t.at_bottom()));
    let top = view.scroll.map_or(l.lowest, |s| s.0);
    assert!((0..=l.lowest).contains(&top) && view.scroll.is_none_or(|s| s.0 < l.lowest && s.1 == l.lowest + h), "{:?} {}", view.scroll, l.lowest);
    let seen: Vec<_> = view.rows.iter().map(|r| (r.line, r.y as i64, r.from, r.to)).collect();
    let expected: Vec<_> = l.rows.iter().map(|r| (r.line, r.y - top, r.from, r.to)).filter(|r| r.1 + cell > 0 && r.1 < h).collect();
    assert_eq!(seen, expected);
    if let Some(r) = seen.first() {
        assert_eq!(t.view_top(), r.0)
    }
    assert_eq!(t.view_offset() == 0, t.at_bottom());
    let line = t.first_abs() + t.total_lines() - t.rows() + t.cursor_y();
    let cursor = expected.iter().find(|r| t.at_bottom() && r.0 == line && r.2 <= t.cursor_x()).map(|r| ((t.cursor_x() - r.2) as i32, r.1 as i32));
    assert_eq!(view.cursor, cursor);
    let seen: Vec<_> = view.frames.iter().map(|f| (f.card, f.state, f.top as i64, f.header.map(i64::from), f.bottom as i64)).collect();
    let framed = l.cards.iter().filter(|c| c.state != Loose);
    let visible = |c: &LinearCard| Some(c.top - top).filter(|y| c.headed() && *y > -header && *y < h);
    let expected: Vec<_> = framed.map(|c| (c.id, c.state, c.top - top, visible(c), c.bottom - top)).filter(|c| c.2 < h + m.gap as i64 && c.4 > -m.gap as i64).collect();
    assert_eq!(seen, expected);
    for y in 0..h {
        let at = top + y;
        let hit = t.hit(0, y as i32);
        if let Some(r) = l.rows.iter().find(|r| (r.y..r.y + cell).contains(&at)) {
            assert_eq!(hit, Hit::Cell(GridPoint::new(r.line, r.from.min(t.cols() - 1))))
        } else if let Some(c) = l.cards.iter().find(|c| c.headed() && (c.top..c.top + header).contains(&at)) {
            assert_eq!(hit, Hit::Header { card: c.id, col: 0 })
        } else {
            let far = |r: &&LinearRow| if r.y > at { r.y - at } else { at - r.y - cell + 1 };
            let Hit::Gap(p) = hit else { panic!("{hit:?}") };
            assert_eq!(p.line, l.rows.iter().min_by_key(far).unwrap().line)
        }
    }
}

#[test]
fn clasica_igual_que_antes() {
    let mut t = with(Terminal::new(8, 5, 100));
    t.feed(lines(20).as_bytes());
    for (delta, offset) in [(0, 0), (3, 3), (100, 16), (-15, 1), (-1, 0)] {
        t.scroll_view(delta);
        assert_eq!((t.view_offset(), t.view_top()), (offset, 16 - offset));
        let l = t.layout();
        assert_eq!(l.rows, (0..5).map(|i| RowSpot { line: t.view_top() + i, y: i as i32 * 10, from: 0, to: 8 }).collect::<Vec<_>>());
        assert_eq!((l.frames.len(), l.cursor), (0, (offset == 0).then_some((0, 40))));
        assert_eq!(l.scroll, (offset > 0).then_some((160 - 10 * offset as i64, 210)));
        assert_eq!((t.hit(3, 25), t.hit(99, 999)), (Hit::Cell(GridPoint::new(t.view_top() + 2, 3)), Hit::Cell(GridPoint::new(t.view_top() + 4, 7))));
        assert_eq!(t.screen_cell(3, 25), (3, 2usize.saturating_sub(offset)));
    }
    // Media fila.
    t.scroll_px(4);
    assert_eq!((t.view_offset(), t.view_top(), t.layout().rows[0].y, t.layout().rows.len()), (1, 15, -6, 6));
    t.scroll_view(1);
    assert_eq!((t.view_offset(), t.layout().rows[0].y), (2, -6));
    t.scroll_view(isize::MIN);
    assert!(t.at_bottom());
    t.scroll_view(isize::MAX);
    assert_eq!(t.view_offset(), 16);
    // Centra solo lo que no se ve; al cambiar el tamaño conserva la distancia al final.
    t.reveal(3);
    assert_eq!(t.view_top(), 0);
    t.reveal(12);
    assert_eq!(t.view_top(), 10);
    t.resize(8, 4);
    assert_eq!((t.view_offset(), t.view_top()), (6, 11));
    // Si al crecer se ve el final, vuelve a seguirlo.
    t.resize(8, 40);
    t.feed(lines(30).as_bytes());
    assert_eq!(t.view_offset(), 0);
    // Las tarjetas sin mostrar tampoco cambian nada, y la pantalla alternativa va siempre pegada.
    let mut t = with(term(20, 5, &commands(6)));
    let mut plain = with(Terminal::new(20, 5, 100));
    plain.feed((0..6).map(|i| format!("$ c{i}\r\ns{i}\r\n")).collect::<String>().as_bytes());
    plain.feed(b"$ ");
    t.scroll_px(33);
    t.feed(b"\x1b[?1049h\x1b[H1");
    let l = t.layout();
    assert_eq!((l.rows.len(), l.rows[0].y, l.rows[0].line, l.cursor, l.scroll, l.frames.len()), (5, 0, t.first_abs(), Some((1, 0)), None, 0));
    t.scroll_px(50);
    assert!(t.at_bottom() && t.screen_cell(2, 31) == (2, 3));
    t.feed(b"\x1b[?1049l");
    t.set_cards_visible(false);
    for d in [0, 25, 1000, -30] {
        t.scroll_px(d);
        plain.scroll_px(d);
        assert_eq!(t.layout(), plain.layout())
    }
}
#[test]
fn tarjetas_una_debajo_de_otra() {
    let mut t = with(term(20, 20, "hola\r\n<A>~\r\n$ <B>uno\r\n<C:uno>1\r\n<D:0><A>~\r\n$ <B>dos\r\n<C:dos>2\r\n<D:3><A>~\r\n$ <B>x"));
    assert_eq!(rows(&t)[..7], named(&[("hola", 0), ("uno", 30), ("1", 40), ("dos", 70), ("2", 80), ("~", 96), ("$ x", 106)]));
    let l = t.layout();
    let ids: Vec<u32> = t.cards().map(|c| c.id).collect();
    let frame = |i: usize, top, bottom, header, state, status| Frame { card: ids[i], top, bottom, header, state, status };
    assert_eq!(l.frames, [
        frame(1, 16, 50, Some(16), Done, Some(0)),
        frame(2, 56, 90, Some(56), Done, Some(3)),
        frame(3, 96, 116, None, Writing, None),
    ]);
    assert_eq!((l.rows[1].from, l.cursor), (2, Some((3, 106))));
    assert_eq!((t.hit(1, 35), t.hit(30, 35)), (Hit::Cell(GridPoint::new(2, 3)), Hit::Cell(GridPoint::new(2, 5))));
    assert_eq!((t.hit(4, 29), t.hit(4, 52), t.hit(4, 12)), (Hit::Header { card: ids[1], col: 4 }, Hit::Gap(GridPoint::new(3, 4)), Hit::Gap(GridPoint::new(0, 4))));
    assert_eq!((t.screen_cell(1, 35), t.screen_cell(1, 20)), ((3, 2), (3, 2)));
    // En marcha: la cabecera ocupa el sitio del prompt, y el cursor sigue a la salida.
    marks(&mut t, "\r\n<C:x>");
    let l = t.layout();
    assert_eq!((l.frames[2].header, l.frames[2].state, l.cursor), (Some(96), Running, Some((0, 120))));
    assert_eq!(l.frames[2].bottom, 130);
}
#[test]
fn filas_ocultas_en_medio() {
    let mut t = with(term(20, 9, "<A>$ <B>\x1b7\x1b[1;13Hhora1234\x1b8ls\r\n<C:ls>1\r\n2\r\n<D:0><A>$ <B>"));
    t.resize(10, 9);
    let hidden = (0..5).filter(|y| t.visible_columns(*y).is_none()).count();
    assert!(hidden > 0);
    assert_eq!(rows(&t)[..4], named(&[("ls", 14), ("1", 24), ("2", 34), ("$", 50)]));
    compare(&t, &linear(&t))
}
#[test]
fn texto_de_fondo_pegado_al_prompt() {
    let t = with(term(20, 9, "<A>$ <B>fondo\r\nmas\r\n<A>$ <B>"));
    let l = t.layout();
    assert_eq!((rows(&t)[..3].to_vec(), l.rows[0].from, l.frames.len()), (named(&[("fondo", 0), ("mas", 10), ("$", 26)]), 2, 1))
}
#[test]
fn punto_y_celda_ida_y_vuelta() {
    let mut t = with(term(12, 6, &commands(9)));
    for step in 0..60 {
        let top = t.layout();
        for r in &top.rows {
            for x in r.from..r.to {
                for y in [0, 9].map(|d| r.y + d).into_iter().filter(|y| (0..60).contains(y)) {
                    assert_eq!(t.hit(x - r.from, y), Hit::Cell(GridPoint::new(r.line, x)), "{step}");
                    let screen = t.total_lines() - t.rows();
                    if let Some(row) = r.line.checked_sub(screen) {
                        assert_eq!(t.screen_cell(x - r.from, y), (x, row))
                    }
                }
            }
        }
        t.scroll_px(7)
    }
}
#[test]
fn ultima_fila_pegada_abajo() {
    let t = with(term(20, 6, &commands(9)));
    let l = t.layout();
    let r = *l.rows.last().unwrap();
    assert_eq!((r.y, text(&t, &r).as_str(), l.cursor, l.scroll), (50, "$", Some((2, 50)), None));
    assert_eq!(l.frames.last().unwrap().bottom, 60);
    // Las cabeceras empujan hacia arriba lo más antiguo.
    assert_eq!(rows(&t), named(&[("s7", -6), ("c8", 24), ("s8", 34), ("$", 50)]));
}
#[test]
fn poco_contenido_arriba() {
    let mut t = with(term(20, 12, &commands(1)));
    assert_eq!(rows(&t)[..3], named(&[("c0", 14), ("s0", 24), ("$", 40)]));
    assert!(t.at_bottom());
    t.scroll_px(500);
    assert!(t.at_bottom() && t.layout().scroll.is_none())
}
#[test]
fn clear_no_ensena_historial() {
    for clear in ["\x1b[H\x1b[2J", "\x1b[H\x1b[2J\x1b[3J", "\x1b[H\x1b[J"] {
        let mut t = with(term(20, 6, &commands(9)));
        marks(&mut t, &format!("clear\r\n<C:clear>{clear}<D:0><A>$ <B>"));
        let l = t.layout();
        assert_eq!((text(&t, &l.rows[0]).as_str(), l.rows[0].y, l.frames.len(), l.cursor), ("$", 0, 1, Some((2, 0))), "{clear:?}");
        assert!(rows(&t)[1..].iter().all(|r| r.0.is_empty()))
    }
    // `clear && npm run dev`: conserva su cabecera.
    let mut t = with(term(20, 6, &commands(9)));
    marks(&mut t, "clear; dev\r\n<C:clear; dev>\x1b[H\x1b[2Jlisto");
    assert_eq!((rows(&t)[0].clone(), t.layout().frames[0].header), (("listo".into(), 14), Some(0)))
}
#[test]
fn programa_de_pantalla_completa_se_ve_entero() {
    let mut t = with(term(20, 6, &commands(9)));
    marks(&mut t, "top\r\n<C:top>\x1b[H\x1b[2J1\r\n2\r\n3\r\n4\r\n5\r\n6");
    assert_eq!(rows(&t), named(&[("1", 0), ("2", 10), ("3", 20), ("4", 30), ("5", 40), ("6", 50)]));
    marks(&mut t, "\x1b[H");
    assert_eq!(t.layout().cursor, Some((0, 0)));
    assert_eq!((0..6).map(|y| t.screen_cell(5, y * 10)).collect::<Vec<_>>(), (0..6).map(|y| (5, y as usize)).collect::<Vec<_>>())
}
#[test]
fn leer_historial_no_se_mueve() {
    let mut t = with(term(20, 6, &commands(20)));
    for d in [55, 3, 20, 9, 14, 6] {
        t.scroll_px(d);
        let before = t.layout();
        marks(&mut t, "x\r\n<C:x>");
        t.feed(lines(7).as_bytes());
        marks(&mut t, "<D:1><A>$ <B>");
        let after = t.layout();
        assert_eq!((&after.rows, &after.frames[..]), (&before.rows, &before.frames[..]), "{d}");
        assert!(after.scroll.unwrap().0 == before.scroll.unwrap().0 && !t.at_bottom())
    }
    t.scroll_to_bottom();
    assert!(t.at_bottom() && t.view_offset() == 0)
}
/// A menos de una fila del final, quien deja de mover la vista vuelve a seguir la salida. Con y sin tarjetas.
#[test]
fn cerca_del_final() {
    for on in [true, false] {
        let mut t = with(term(20, 6, &commands(20)));
        t.set_cards_visible(on);
        assert!(t.should_follow() && t.at_bottom());
        for (px, near) in [(1, true), (8, true), (1, false), (-1, true), (30, false)] {
            t.scroll_px(px);
            assert_eq!((t.should_follow(), t.at_bottom()), (near, false), "{on} {px}")
        }
        // La salida no mueve nada. Quien ya se había alejado una fila está leyendo.
        t.scroll_px(-37);
        assert!(t.should_follow() && !t.at_bottom());
        let before = t.layout().rows;
        t.feed(lines(7).as_bytes());
        assert_eq!(t.layout().rows[..before.len()], before, "{on}");
        assert!(!t.should_follow());
        // En medio del historial, tampoco.
        t.scroll_px(60);
        t.scroll_px(1);
        assert!(!t.should_follow());
        // Bajar por filas no se queda a unos píxeles del final; subir sí sale de él.
        t.scroll_to_bottom();
        t.scroll_px(34);
        t.scroll_view(-3);
        assert!(t.at_bottom(), "{on}");
        t.scroll_view(1);
        assert!(!t.at_bottom() && !t.should_follow())
    }
    let mut t = with(Terminal::new(8, 3, 0));
    t.feed(lines(9).as_bytes());
    t.scroll_px(5);
    assert!(t.should_follow() && t.at_bottom())
}
/// Sale del final con `leave`, y llegan 40 líneas.
fn left_behind(cards: bool, leave: impl Fn(&mut Terminal)) -> Terminal {
    let mut t = with(term_sb(20, 6, 2000, &commands(20)));
    t.set_cards_visible(cards);
    leave(&mut t);
    let before = t.layout().rows;
    t.feed(lines(40).as_bytes());
    assert!(t.at_bottom() || t.layout().rows[..before.len()] == before);
    t
}
/// Píxeles por encima de la vista.
fn above(t: &Terminal) -> i64 {
    t.layout().scroll.map_or_else(|| linear(t).lowest, |s| s.0)
}
/// Un roce es no haberse alejado nunca una fila, por mucha salida que haya llegado.
#[test]
fn roce_con_salida() {
    for on in [true, false] {
        let start = |up: i64| left_behind(on, |t| t.scroll_px(up));
        assert!(start(1).should_follow() && start(9).should_follow(), "{on}");
        assert!(!start(10).should_follow() && !start(20).should_follow(), "{on}");
        assert_eq!([4, 9, 10].map(|up| start(up).touch_distance()), [Some(4), Some(9), None], "{on}");
        // Un dedo que tiembla.
        let mut t = start(4);
        for d in [5, -9, -8, 12, -13, 9] {
            t.scroll_px(d);
            assert!(t.should_follow(), "{on} {d}")
        }
        // Alejarse una fila, arriba o abajo, ya es leer: volver al punto de partida no salta.
        for d in [6, -14, 100] {
            let mut t = start(4);
            t.scroll_px(d);
            assert!(!t.should_follow(), "{on} {d}");
            t.scroll_px(-d);
            assert!(!t.should_follow() && !t.at_bottom(), "{on} {d}")
        }
        // Ir a un sitio concreto es a propósito, aunque esté al lado o ya se vea.
        let mut t = left_behind(on, |t| t.reveal(t.view_top() - 1));
        assert!(!t.should_follow());
        t.scroll_px(1);
        assert!(!t.should_follow());
        for keep in [|t: &mut Terminal| t.reveal(t.view_top() + 2), Terminal::keep_view] {
            let mut t = start(1);
            keep(&mut t);
            assert!(!t.should_follow() && !t.at_bottom())
        }
        // Zoom a mitad del gesto: cuenta en filas.
        for cell in [7, 20, 33] {
            for (px, follow) in [(9, true), (10, false)] {
                let mut t = start(px);
                for m in [Metrics { cell, header: cell + 4, gap: 6 }, M] {
                    t.set_metrics(m);
                    assert_eq!((t.should_follow(), t.at_bottom()), (follow, false), "{on} {cell} {px}")
                }
            }
        }
        // Ni descartar lo que se leía ni cambiar el tamaño cuentan como movimiento.
        for (px, follow) in [(1, true), (15, false)] {
            let mut t = start(px);
            t.resize(18, 7);
            assert_eq!((t.should_follow(), t.at_bottom()), (follow, false), "{on} {px}");
            t.feed(lines(3000).as_bytes());
            assert_eq!((t.should_follow(), t.at_bottom()), (follow, false), "{on} {px}")
        }
        // Al volver al final se olvida.
        let mut t = start(50);
        t.scroll_to_bottom();
        t.scroll_px(1);
        t.feed(lines(40).as_bytes());
        assert!(t.should_follow())
    }
    // Ir a una tarjeta también es a propósito.
    let id = |t: &Terminal| t.cards().nth(17).unwrap().id;
    assert!(!left_behind(true, |t| t.reveal_card(id(t))).should_follow())
}
/// Leer hacia abajo lo que llegó no se lo salta.
#[test]
fn leer_hacia_abajo() {
    for on in [true, false] {
        // Rueda, página y arrastre: cada paso mueve sus filas, también al pasar por el punto de partida.
        for (up, down, times) in [(3, 3, 5), (5, 5, 4), (5, 1, 12), (1, 1, 8)] {
            let mut t = left_behind(on, |t| t.scroll_view(up));
            assert!(!t.should_follow());
            for i in 0..times {
                let from = above(&t);
                t.scroll_view(-down);
                assert_eq!((above(&t), t.at_bottom(), t.should_follow()), (from + down as i64 * 10, false, false), "{on} {up} {down} {i}")
            }
            // Solo vuelve cuando de verdad queda menos de una fila.
            while !t.at_bottom() {
                assert!(linear(&t).lowest - above(&t) >= 10);
                t.scroll_view(-1)
            }
        }
        // Trackpad.
        let mut t = left_behind(on, |t| t.scroll_px(30));
        for _ in 0..25 {
            let from = above(&t);
            t.scroll_px(-4);
            assert_eq!((above(&t), t.should_follow()), (from + 4, false), "{on}")
        }
    }
}
/// Borrar la pantalla puede dejar la vista al final sin moverla: desde ahí sigue a la salida.
#[test]
fn borrar_la_pantalla_deja_de_leer() {
    let start = || {
        let mut t = term_sb(80, 24, 1000, &commands(40));
        t.set_metrics(Metrics { cell: 34, header: 44, gap: 12 });
        marks(&mut t, &format!("npm run dev\r\n<C:npm run dev>{}", lines(10)));
        t
    };
    let mut t = start();
    t.scroll_view(3);
    assert!(!t.at_bottom());
    t.feed(b"\x1b[H\x1b[2Jlisto\r\n");
    assert!(t.at_bottom());
    t.feed(lines(40).as_bytes());
    assert!(t.at_bottom() && rows(&t).iter().any(|r| r.0 == "l39"));
    // Quien lee más arriba no se mueve.
    let mut t = start();
    t.scroll_view(40);
    let before = t.layout().rows;
    t.feed(b"\x1b[H\x1b[2Jlisto\r\n");
    t.feed(lines(40).as_bytes());
    assert_eq!(t.layout().rows, before)
}
/// Al estrechar, lo escrito empieza tras llenar la última fila de la pantalla: su tarjeta no puede quedarse sin nada.
#[test]
fn tarjeta_sin_sitio_al_estrechar() {
    let mut t = with(term(10, 8, "<A>         $ <B>\r\n<C:ls>\x1b[A"));
    t.resize(1, 6);
    let l = t.layout();
    assert!(!l.rows.is_empty() && l.frames.len() == 1);
    compare(&t, &linear(&t))
}
#[test]
fn historial_descartado_mientras_se_lee() {
    let mut t = with(term_sb(20, 6, 30, &commands(30)));
    t.scroll_px(180);
    let mut top = t.layout().rows[0];
    for i in 0..60 {
        marks(&mut t, "x\r\n<C:x>y\r\n<D:0><A>$ <B>");
        let now = t.layout().rows[0];
        if t.line(top.line).is_some() && t.view_top() == top.line {
            assert_eq!(now, top, "{i}");
        } else {
            // Se descartó: la vista queda en lo más antiguo.
            assert_eq!(t.layout().scroll.unwrap().0, 0);
            top = now
        }
        compare(&t, &linear(&t))
    }
    assert!(t.first_abs() > 60)
}
#[test]
fn inicio_descartado_conserva_la_cabecera() {
    let mut t = with(term_sb(20, 4, 10, "<A>$ <B>largo\r\n<C:largo>"));
    t.feed(lines(50).as_bytes());
    let id = last(&t).id;
    t.scroll_px(1 << 40);
    let l = t.layout();
    assert_eq!((l.frames[0].card, l.frames[0].header, l.rows[0].line, l.rows[0].y), (id, Some(0), t.first_abs(), 14))
}
#[test]
fn zoom_conserva_la_linea() {
    let mut t = with(term(20, 6, &commands(20)));
    for d in [55, 3, 8, 14, 21, 9] {
        t.scroll_px(d);
        let (top, before) = (t.view_top(), t.layout());
        for cell in [20, 7, 33, 10] {
            t.set_metrics(Metrics { cell, header: cell + 4, gap: 6 });
            assert_eq!(t.view_top(), top, "{cell}")
        }
        assert!((t.layout().rows[0].y - before.rows[0].y).abs() <= 4);
        // Tampoco la pierde al cambiar el ancho ni el alto.
        let name = text(&t, &t.layout().rows[0]);
        for (cols, rows) in [(3, 6), (30, 6), (20, 9), (20, 6)] {
            t.resize(cols, rows);
            let now = text(&t, &t.layout().rows[0]);
            assert!(!now.is_empty() && name.starts_with(&now) && (cols == 3 || now == name), "{cols}x{rows}: {now} {name}")
        }
        // Ni al quitar y poner las tarjetas.
        for on in [false, true] {
            t.set_cards_visible(on);
            assert!(text(&t, &t.layout().rows[0]).ends_with(&name))
        }
    }
}
/// Cerca del final, el zoom no puede alejar la vista de él: con tarjetas, lo que hay debajo no crece igual que las filas.
#[test]
fn zoom_cerca_del_final() {
    let sizes = [Metrics { cell: 34, header: 50, gap: 30 }, Metrics { cell: 5, header: 5, gap: 0 }, Metrics { cell: 11, header: 14, gap: 6 }];
    for on in [true, false] {
        for output in [commands(20), format!("{}x\r\n<C:x>{}", commands(9), lines(30))] {
            for m in sizes {
                for d in 0..40 {
                    let mut t = with(term(20, 6, &output));
                    t.set_cards_visible(on);
                    t.scroll_px(60);
                    t.keep_view();
                    t.scroll_px(d - 60);
                    let top = t.view_top();
                    t.set_metrics(M);
                    assert_eq!(t.at_bottom(), d == 0, "sin cambios no se mueve: {d}");
                    t.set_metrics(m);
                    if d < 10 { assert!(t.at_bottom(), "{on} {d} {m:?}") } else { assert_eq!(t.view_top(), top, "{on} {d} {m:?}") }
                }
            }
        }
    }
}
#[test]
fn cabecera_de_tarjeta_cortada_arriba() {
    let mut t = with(term(20, 4, &format!("{}x\r\n<C:x>{}", commands(3), lines(9))));
    let id = last(&t).id;
    t.reveal_card(id);
    let at = |t: &Terminal| t.layout().frames.iter().find(|f| f.card == id).map(|f| (f.top, f.header, f.bottom)).unwrap();
    assert_eq!((at(&t), rows(&t)[0].clone()), ((0, Some(0), 124), ("x".into(), 14)));
    t.scroll_px(-13);
    assert_eq!((at(&t), rows(&t)[0].clone(), t.hit(2, 0)), ((-13, Some(-13), 111), ("x".into(), 1), Hit::Header { card: id, col: 2 }));
    t.scroll_px(-1);
    assert_eq!((at(&t), rows(&t)[0].clone()), ((-14, None, 110), ("x".into(), 0)));
    t.scroll_px(-15);
    assert_eq!((at(&t), rows(&t)[0].clone()), ((-29, None, 95), ("l0".into(), -5)))
}
/// El marco se dibuja en las separaciones: sale de la vista con ellas, no con el texto.
#[test]
fn el_marco_sale_entero() {
    let mut t = with(term(20, 4, &commands(9)));
    let id = last(&t).id - 4;
    t.reveal_card(id);
    let frame = |t: &Terminal, id: u32| t.layout().frames.iter().find(|f| f.card == id).map(|f| (f.top, f.header, f.bottom));
    assert_eq!((frame(&t, id), frame(&t, id - 1)), (Some((0, Some(0), 34)), None));
    t.scroll_px(-39);
    assert_eq!(frame(&t, id), Some((-39, None, -5)));
    t.scroll_px(-1);
    assert_eq!(frame(&t, id), None);
    // Por abajo, la que aún no ha entrado no tiene cabecera a la vista.
    t.scroll_px(35);
    assert_eq!((frame(&t, id + 1), frame(&t, id + 2)), (Some((35, Some(35), 69)), None));
    t.scroll_px(5);
    assert_eq!(frame(&t, id + 1), Some((40, None, 74)))
}
#[test]
fn cursor_al_volver_al_final() {
    for (cols, text) in [(20, format!("{}ab", commands(9))), (20, format!("{}x\r\n<C:x>uno", commands(3))), (20, "<A>$ <B>".into())] {
        let mut t = with(term(cols, 6, &text));
        let at_end = t.layout().cursor.unwrap();
        assert_eq!(t.cursor_at_end(), at_end);
        t.scroll_px(33);
        assert_eq!((t.cursor_at_end(), t.layout().cursor), (at_end, t.at_bottom().then_some(at_end)))
    }
    // En la fila del comando, que se dibuja sin el prompt.
    let t = with(term(20, 6, "<A>$ <B>ls\r\n<C:ls>1\x1b[1;4H"));
    assert_eq!((t.layout().cursor, t.cursor_at_end()), (Some((1, 14)), (1, 14)));
    let t = with(term(20, 6, "<A>$ <B>ls\r\n<C:ls>1\x1b[1;1H"));
    assert_eq!((t.layout().cursor, t.cursor_at_end()), (None, (0, 14)))
}
/// Un rectángulo lo es en lo que se ve, aunque la fila del comando empiece en otra columna.
#[test]
fn seleccion_rectangular_con_el_comando_corrido() {
    let mut t = with(term(20, 6, "<A>$$$ <B>abcdef\r\n<C:abcdef>123456\r\n<D:0><A>$ <B>"));
    let (cmd, out) = (find(&t, "abcdef"), find(&t, "123456"));
    let from = t.visible_columns(cmd).unwrap().0;
    assert_eq!(from, 4);
    for (a, b) in [((cmd, from + 1), (out, 3)), ((out, 1), (cmd, from + 3)), ((out, 3), (cmd, from + 1))] {
        let s = Selection { rectangular: true, ..Selection::new(GridPoint::new(a.0, a.1), GridPoint::new(b.0, b.1)) };
        assert_eq!((t.selected_columns(&s, cmd), t.selected_columns(&s, out), t.selected_columns(&s, out + 1)), (Some((5, 7)), Some((1, 3)), None));
        assert_eq!(t.text_in(&s), "bcd\n234")
    }
    t.set_cards_visible(false);
    let s = Selection { rectangular: true, ..Selection::new(GridPoint::new(cmd, 0), GridPoint::new(out, 1)) };
    assert_eq!((t.selected_columns(&s, cmd), t.text_in(&s)), (Some((0, 1)), "$$\n12".into()))
}
#[test]
fn ir_a_una_tarjeta() {
    let mut t = with(term(20, 6, &format!("hola\r\n{}", commands(9))));
    let done: Vec<u32> = t.cards().filter(|c| c.state == Done).map(|c| c.id).collect();
    let (first, end) = (done[0], done[8]);
    assert_eq!((t.step_card(None, -1), t.step_card(None, 1), t.step_card(None, 0)), (Some(end), None, None));
    assert_eq!((t.step_card(Some(end), 1), t.step_card(Some(end), -1), t.step_card(Some(end), -3)), (None, Some(done[7]), Some(done[5])));
    assert_eq!((t.step_card(Some(first), -1), t.step_card(Some(first), 2), t.step_card(Some(0), 1)), (Some(first), Some(done[2]), Some(first)));
    for id in &done {
        t.reveal_card(*id);
        let l = t.layout();
        let f = l.frames.iter().find(|f| f.card == *id).unwrap();
        assert!(f.top >= 0 && f.bottom <= 60 && f.header == Some(f.top), "{f:?}");
        // Si ya se ve entera, no se mueve.
        t.reveal_card(*id);
        assert_eq!(t.layout(), l)
    }
    let line = find(&t, "s0");
    t.reveal(line);
    let l = t.layout();
    assert!(l.rows.iter().any(|r| r.line == line && r.y >= 0 && r.y <= 50));
    t.reveal(line);
    assert_eq!(t.layout(), l);
    t.reveal_card(999);
    t.reveal(usize::MAX);
    assert!(t.at_bottom());
    t.set_cards_visible(false);
    assert_eq!(t.step_card(None, -1), None)
}
#[test]
fn medidas_sin_sentido() {
    let mut t = term(5, 3, &commands(9));
    for m in [Metrics { cell: 0, header: -4, gap: -1 }, Metrics { cell: i32::MAX, header: i32::MAX, gap: i32::MAX }, M] {
        t.scroll_px(1);
        t.set_metrics(m);
        for d in [0, 1, i64::MAX, i64::MIN] {
            t.scroll_px(d);
            t.layout();
            t.hit(usize::MAX, i32::MIN);
            t.screen_cell(usize::MAX, i32::MAX);
        }
    }
}

fn random() -> impl FnMut(usize) -> usize {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1;
    println!("semilla {seed}");
    let mut x = seed;
    move |n| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 8) as usize % n
    }
}
/// Tras cualquier operación, lo que se busca con los contadores es lo que sale de recorrer todas las líneas.
#[test]
fn igual_que_el_calculo_lineal() {
    let mut rnd = random();
    let pieces = [
        "<A>", "<B>", "<C:ls>", "\r\n<C>", "<D:0>", "<D:1>", "<A>$ <B>", "<A>$ <B>\r\n", "<A>$ <B>fondo\r\n", "\r\n<C:ls>", "\r\n<D:0><A>dir\r\n$ <B>", "<L>", "<N>", "<R>", "<P>", "<P:w=1>", "\x1b]133;A\x07", "\r\n<P>\x1b]133;A\x07dir\r\n$ \x1b[?2004h", "sin<D:0>⏎            ",
        "<A:l=1>$ <B>", "\r\n<A>dir\r\n$ <B>ls\r\n<C:ls>1\r\n2\r\n<D:0>", "\r\n<A>dir\r\n$ <B>ls\r\n<C:ls>1\r\n2\r\n<D:0>", "\r\n<A>$ <B>abc abc      hora\r\n<C:abc abc>x\r\n",
        "<A>$ <B>ls\x1b[9Ghora y mas\r\n<C:ls>1\r\n2", "<A>largo\r\n$ <B>ls\r\x1b[A\x1b[J> ls\r\n<C:ls>", "ls", "日", "\r\n", "\r\n\r\n\r\n", "\n", "\r", "0123456789",
        "\x1b[H", "\x1b[2J", "\x1b[3J", "\x1b[J", "\x1b[1J", "\x1b[K", "\x1b[A", "\x1b[3B", "\x1b[2L", "\x1b[2M", "\x1b[2S", "\x1b[T", "\x1bM", "\x1b[1;2r",
        "\x1b[2;4r", "\x1b[r", "\x1b[?1049h", "\x1b[?1049l", "\x1b[?1049l", "\x1b[2;2H", "\x1b[4;1H", "\x1bc", "\x1b[41m", "\x1b[m", "\x1b[?2004h", "\x1b[?2004l",
    ];
    for round in 0..300 {
        let mut t = with(term_sb(1 + rnd(12), 1 + rnd(7), [0, 5, 20, 60][round % 4], ""));
        // Lo que se alejó el usuario del final, o nada si ya fue una fila o eligió el sitio.
        let mut moved = Some(0);
        for _ in 0..80 {
            match rnd(33) {
                0 => t.resize(1 + rnd(14), 1 + rnd(8)),
                1 if rnd(4) == 0 => t.clear_all(),
                2 => {
                    let (from, d) = (above(&t), [rnd(200) as i64 - 60, rnd(9) as i64 - 4][rnd(2)]);
                    t.scroll_px(d);
                    moved = moved.map(|m| m + from - above(&t)).filter(|m| m.abs() < t.metrics.cell as i64)
                }
                10 | 11 => {
                    let (from, rows, cell) = (above(&t), rnd(9) as isize - 4, t.metrics.cell as i64);
                    t.scroll_view(rows);
                    let (lowest, to) = (linear(&t).lowest, (from - rows as i64 * cell).max(0));
                    assert_eq!(above(&t), if rows < 0 && lowest - to < cell { lowest } else { to.min(lowest) }, "{rows}");
                    moved = moved.filter(|_| rows == 0)
                }
                3 if rnd(4) == 0 => t.set_cards_visible(false),
                4 => t.set_cards_visible(true),
                5 => {
                    t.shell_idle();
                }
                6 => t.finish_cards(),
                7 => {
                    let old = t.metrics.cell as i64;
                    t.set_metrics([M, Metrics { cell: 7, header: 9, gap: 0 }, Metrics { cell: 5, header: 0, gap: 3 }][rnd(3)]);
                    moved = moved.map(|m| m * t.metrics.cell as i64 / old)
                }
                8 => {
                    t.reveal(t.first_abs() + rnd(t.total_lines()));
                    moved = None
                }
                9 => {
                    let ids: Vec<u32> = t.cards().map(|c| c.id).collect();
                    t.reveal_card(ids[rnd(ids.len())]);
                    moved = moved.filter(|_| !t.cards_active())
                }
                _ => marks(&mut t, pieces[rnd(pieces.len())]),
            }
            let l = linear(&t);
            compare(&t, &l);
            if t.at_bottom() {
                moved = Some(0)
            }
            let cell = t.metrics.cell as i64;
            assert_eq!(t.should_follow(), moved.is_some() || l.lowest - above(&t) < cell, "{moved:?}");
            if rnd(6) == 0 {
                let kept = t.view;
                t.scroll_px(rnd(l.lowest as usize + 20) as i64);
                compare(&t, &l);
                t.view = kept
            }
        }
    }
}
/// Mientras se lee el historial, los comandos siguientes no mueven nada.
#[test]
fn leer_mientras_llegan_comandos() {
    let mut rnd = random();
    let pieces = [
        "\r\n<A>$ <B>", "\r\n<A>dir\r\n$ <B>ls\r\n<C:ls>1\r\n2\r\n<D:0>", "\r\n<C:ls>", "<D:1>", "texto\r\n", "0123456789012345", "\r\n\r\n", "<A>$ <B>\r\n", "\x1b[H\x1b[2J", "\x1b[H",
        "\x1b[1;3r\n\n\n\x1b[r", "\x1b[A\x1b[J",
    ];
    for _ in 0..100 {
        let mut t = with(term_sb(10, 5, 60, &format!("hola\r\n{}", commands(8))));
        t.scroll_px(100 + rnd(300) as i64);
        let before = t.layout();
        let screen = t.first_abs() + t.scrollback_count();
        // Las filas que aún están en la pantalla sí pueden cambiar.
        let fixed: Vec<RowSpot> = before.rows.iter().copied().filter(|r| r.line + 1 < screen).collect();
        for _ in 0..30 {
            marks(&mut t, pieces[rnd(pieces.len())]);
            // Una C sin B deja la vista clásica.
            if t.first_abs() > fixed[0].line || !t.cards_active() {
                break;
            }
            assert_eq!(t.layout().rows[..fixed.len()], fixed)
        }
    }
}
/// En modo release: `cargo test --release no_depende -- --ignored --nocapture`.
#[test]
#[ignore]
fn no_depende_del_historial() {
    let time = |lines_each: usize, cards: usize| {
        let mut t = with(term_sb(120, 50, 200_000, ""));
        let output = "salida de un comando\r\n".repeat(lines_each - 1);
        for _ in 0..cards {
            marks(&mut t, &format!("<A>$ <B>orden\r\n<C:orden>{output}<D:0>"))
        }
        marks(&mut t, "<A>$ <B>");
        assert!(t.total_lines() > lines_each * cards && t.cards().count() == cards + 1);
        let mut worst = 0.0f64;
        for d in [0, 3000, 500_000] {
            t.scroll_px(d);
            // El mejor de varios grupos: lo que tarda sin otros procesos por medio.
            let best = (0..20).map(|_| {
                let start = std::time::Instant::now();
                (0..50).for_each(|_| drop(std::hint::black_box(t.layout())));
                start.elapsed().as_secs_f64() * 1e6 / 50.0
            });
            worst = worst.max(best.fold(f64::MAX, f64::min))
        }
        worst
    };
    let (small, large) = (time(20, 5), time(20, 5000));
    println!("layout: {small:.1} µs con 100 líneas, {large:.1} µs con 100 000 líneas y 5 000 tarjetas");
    assert!(large < 50.0)
}
