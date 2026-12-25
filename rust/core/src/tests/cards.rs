use crate::cards::unquote;
use crate::*;
use std::time::{Duration, Instant};

/// Cambia `<A>`, `<B>`, `<C:cmd>` y `<D:n>` por la marca con la clave de prueba.
pub(super) fn marks(t: &mut Terminal, s: &str) {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let (tag, next) = rest[i + 1..].split_once('>').unwrap();
        let (kind, arg) = tag.split_once(':').unwrap_or((tag, ""));
        let field = match kind {
            "C" if !arg.is_empty() => format!(";cmd={}", arg.replace(' ', "\\ ")),
            "D" => format!(";e={arg}"),
            "A" | "P" if !arg.is_empty() => format!(";{arg}"),
            _ => String::new(),
        };
        out.push_str(&format!("\x1b]133;{kind};k=clave{field}\x1b\\"));
        rest = next
    }
    out.push_str(rest);
    t.feed(out.as_bytes())
}
pub(super) fn term(cols: usize, rows: usize, s: &str) -> Terminal {
    term_sb(cols, rows, 100, s)
}
pub(super) fn term_sb(cols: usize, rows: usize, scrollback: usize, s: &str) -> Terminal {
    let mut t = Terminal::new(cols, rows, scrollback);
    t.enable_cards("clave".into());
    t.set_cards_visible(true);
    marks(&mut t, s);
    t
}
fn states(t: &Terminal) -> Vec<CardState> {
    t.cards().map(|c| c.state).collect()
}
/// Texto de las líneas que se ven, cada una con sus columnas.
fn visible(t: &Terminal) -> Vec<String> {
    let first = t.first_abs();
    let mut v: Vec<String> = (first..first + t.total_lines())
        .filter_map(|y| t.visible_columns(y).map(|(a, b)| (y, a, b)))
        .map(|(y, a, b)| {
            let mut s = String::new();
            t.line(y).unwrap().cells.iter().take(b).skip(a).for_each(|c| c.push_text(&mut s));
            s.trim_end().into()
        })
        .collect();
    while v.last().is_some_and(|s| s.is_empty()) {
        v.pop();
    }
    v
}
pub(super) fn find(t: &Terminal, text: &str) -> usize {
    let first = t.first_abs();
    (first..first + t.total_lines()).find(|y| t.line(*y).unwrap().text().contains(text)).unwrap_or_else(|| panic!("falta {text}"))
}
pub(super) fn last(t: &Terminal) -> &Card {
    t.cards().next_back().unwrap()
}
fn check(t: &Terminal) {
    let v: Vec<&Card> = t.cards().collect();
    assert!(v.windows(2).all(|w| w[0].start < w[1].start), "{v:?}");
    assert!(v.iter().all(|c| t.card(c.id).is_some_and(|f| f.start == c.start)) && t.card(u32::MAX).is_none(), "{v:?}");
    for (i, c) in v.iter().enumerate() {
        let input = c.input.map_or(c.prompt, |p| p.line);
        assert!(c.start <= c.prompt && c.prompt <= input && c.output.is_none_or(|o| o >= input), "{c:?}");
        let (shown, hidden) = (c.first_shown(t.cols()), c.hidden.clone());
        let end = v.get(i + 1).map_or(t.history.dropped + t.history.len() + t.rows(), |n| n.start);
        if !hidden.is_empty() {
            assert!(shown < hidden.start && hidden.end <= end && hidden.end <= c.output.unwrap(), "{c:?}");
        }
        assert!(c.command_end.is_none_or(|p| p.line >= shown && p.line < end && p.line < c.output.unwrap()), "{c:?}");
        if t.cards_active() {
            assert!((c.start..end).all(|y| t.visible_columns(y).is_none() == (y < shown || hidden.contains(&y))), "{c:?}");
        }
        assert!(v.get(i + 1).is_none_or(|n| input < n.start && c.output.is_none_or(|o| o <= n.start)), "{v:?}");
    }
    if !t.is_alt() {
        let (first, end) = (t.first_abs(), t.first_abs() + t.total_lines());
        assert!(v[0].start == first && last(t).start < end, "{first}..{end} {v:?}");
        assert!((first..end).all(|y| t.card_at(y).is_some()) && t.card_at(end).is_none());
    }
}
use CardState::*;

#[test]
fn comando_correcto_y_fallido() {
    let t = term(40, 10, "<A>$ <B>true\r\n<C:true>ok\r\n<D:0><A>$ <B>npm test\r\n<C:npm test>mal\r\n<D:1><A>$ <B>");
    let done: Vec<&Card> = t.cards().filter(|c| c.state == Done).collect();
    assert_eq!(done.iter().map(|c| (c.command.as_deref(), c.status)).collect::<Vec<_>>(), [(Some("true"), Some(0)), (Some("npm test"), Some(1))]);
    assert!(done.iter().all(|c| c.duration.is_some() && c.started.is_some()));
    assert_eq!((done[0].output, done[1].output), (Some(1), Some(3)));
    assert_eq!(states(&t), [Done, Done, Writing]);
    assert_eq!(visible(&t), ["true", "ok", "npm test", "mal", "$"]);
    assert!(t.card(done[1].id).unwrap().start == 2 && t.card(99).is_none());
    check(&t)
}
#[test]
fn carpeta_al_ejecutar() {
    let mut t = term(40, 10, "\x1b]7;file://mac/a%20b\x07<A>$ <B>cd /\r\n<C:cd />");
    marks(&mut t, "\x1b]7;file://mac/\x07<D:0><A>$ <B>ls\r\n<C:ls>");
    assert_eq!(t.cards().map(|c| c.directory.as_str()).collect::<Vec<_>>(), ["/a b", "/"]);
    assert!(t.cards().all(|c| c.branch.is_none()))
}
#[test]
fn prompt_oculto_tras_ejecutar() {
    let mut t = term(30, 6, "<A>~/tienda main\r\n$ <B>\x1b[2;25Hhora\x1b[2;3Hls -l");
    assert_eq!((t.visible_columns(0), t.visible_columns(1)), (Some((0, 30)), Some((0, 30))));
    marks(&mut t, "\r\n<C:ls -l>total 0\r\n");
    assert_eq!((t.visible_columns(0), t.visible_columns(1)), (None, Some((2, 2 + 5))));
    assert_eq!((t.visible_columns(2), t.visible_columns(6)), (Some((0, 30)), None));
    // Al estrechar, la parte derecha baja de fila y sigue oculta.
    t.resize(10, 6);
    assert_eq!(visible(&t), ["ls -l", "total 0"]);
    t.set_cards_visible(false);
    assert!(!t.cards_active() && t.visible_columns(0) == Some((0, 10)));
}
#[test]
fn comando_que_no_coincide() {
    let t = term(20, 6, "<A>$ <B>!!\r\n<C:ls>x\r\n<D:0><A>$ <B>lsof\r\n<C:ls>");
    assert_eq!((t.visible_columns(0), t.visible_columns(2)), (Some((2, 20)), Some((2, 20))));
}
#[test]
fn comando_de_varias_filas() {
    // Un salto automático, un salto escrito y un prompt que llena justo su fila.
    let t = term(8, 9, "<A>$ <B>echo abcdef\r\n> done\r\n<C:echo abcdef$'\\n'done>x\r\n<D:0>");
    assert_eq!(visible(&t), ["echo a", "bcdef", "> done", "x"]);
    let t = term(4, 6, "<A>abc$<B>ls\r\n<C:ls>x");
    assert_eq!(visible(&t), ["ls", "x"]);
    assert_eq!(t.visible_columns(0), None)
}
#[test]
fn sin_clave_se_ignora() {
    let mut t = term(20, 5, "");
    t.feed(b"\x1b]133;A\x07$ \x1b]133;C;k=otra;cmd=rm\x07\x1b]133;C;cmd=rm;k=clave\x07");
    assert!(states(&t) == [Loose] && !t.cards_active());
    let mut t = Terminal::new(20, 5, 10);
    marks(&mut t, "<A>$ <B>");
    assert!(t.cards().count() == 0 && t.card_at(0).is_none() && t.visible_columns(0) == Some((0, 20)));
}
#[test]
fn intro_vacio_no_deja_tarjeta() {
    let mut t = term(20, 8, "hola\r\n<A>dir\r\n$ <B>\r\n<D:0><A>dir\r\n$ <B>\r\n<D:0><A>dir\r\n$ <B>");
    assert_eq!(states(&t), [Loose, Writing]);
    assert_eq!(visible(&t), ["hola", "dir", "$"]);
    assert!((1..5).all(|y| t.visible_columns(y).is_none()));
    // Ctrl+C con texto a medias.
    marks(&mut t, "git comm^C\r\n<D:130><A>$ <B>");
    assert_eq!(visible(&t), ["hola", "$"]);
    marks(&mut t, "ls\r\n<C:ls>x");
    assert_eq!(visible(&t), ["hola", "ls", "x"]);
    check(&t)
}
#[test]
fn salida_de_fondo_se_conserva() {
    let t = term(20, 8, "<A>$ <B>\r\n[1] listo\r\n<A>$ <B>");
    assert_eq!(states(&t), [Loose, Writing]);
    assert_eq!(visible(&t), ["[1] listo", "$"]);
    // El proceso escribe donde está el cursor: en la fila del prompt.
    let mut t = term(20, 8, "<A>$ <B>uno\r\ndos\r\n\r\n<A>$ <B>");
    assert_eq!(visible(&t), ["uno", "dos", "$"]);
    marks(&mut t, "\r\n<A>$ <B>solo\r\n\r\n<A>$ <B>\r\n<A>$ <B>");
    assert_eq!(visible(&t), ["uno", "dos", "solo", "$"]);
    check(&t)
}
#[test]
fn redibujar_mueve_el_inicio() {
    let mut t = term(20, 6, "a\r\nb\r\n<A>$ <B>ls\r<A>$ <B>ls");
    assert_eq!(states(&t), [Loose, Writing]);
    let id = last(&t).id;
    // Más arriba también es la misma (el prompt creció o Ctrl+L).
    marks(&mut t, "\x1b[2;1H\x1b[J<A>$ <B>ls");
    assert!(states(&t) == [Loose, Writing] && last(&t).id == id && last(&t).start == 1);
    marks(&mut t, "\x1b[H\x1b[2J<A>$ <B>ls");
    assert!(states(&t) == [Writing] && last(&t).id == id && last(&t).input == Some(GridPoint::new(0, 2)));
    check(&t)
}
#[test]
fn clear_no_deja_tarjeta() {
    for clear in ["\x1b[H\x1b[2J\x1b[3J", "\x1b[H\x1b[J", "\x1bc"] {
        let mut t = term(20, 4, "<A>$ <B>ls\r\n<C:ls>1\r\n2\r\n3\r\n4\r\n<D:0><A>$ <B>clear\r\n<C:clear>");
        marks(&mut t, clear);
        marks(&mut t, "<D:0>");
        check(&t);
        marks(&mut t, "\r\n<A>$ <B>");
        // Con `H` y `J` queda lo que ya estaba en el historial.
        assert_eq!(states(&t), if clear.ends_with('J') && !clear.contains("3J") { vec![Done, Writing] } else { vec![Writing] });
        assert!(last(&t).command.is_none() && visible(&t).last().unwrap() == "$");
        check(&t)
    }
    // Sin borrar la pantalla, un comando sin salida sí deja tarjeta.
    assert_eq!(states(&term(20, 4, "<A>$ <B>true\r\n<C:true><D:0><A>$ <B>")), [Done, Writing]);
}
#[test]
fn limpiar_y_seguir() {
    let mut t = term(20, 4, "<A>$ <B>ls\r\n<C:ls>1\r\n2\r\n3\r\n<D:0><A>$ <B>clear && npm run dev\r\n<C:clear && npm run dev>");
    marks(&mut t, "\x1b[H\x1b[2Jlisto\r\n");
    let c = last(&t);
    assert!(c.state == Running && c.start == t.view_top() && c.input.is_none() && c.output == Some(c.start));
    assert_eq!(c.command.as_deref(), Some("clear && npm run dev"));
    marks(&mut t, "<D:0><A>$ <B>");
    assert_eq!(states(&t), [Done, Done, Writing]);
    assert!(visible(&t).ends_with(&["listo".into(), "$".into()]));
    check(&t)
}
#[test]
fn escribir_encima_recorta_la_anterior() {
    let base = "<A>$ <B>uno\r\n<C:uno>1\r\n2\r\n3\r\n<D:0><A>$ <B>dos\r\n<C:dos>";
    for (over, start) in [("\x1b[3;1Hx", 2), ("\x1b[4;1H\x1b[K", 3), ("\x1b[3;1H\x1b[L", 2), ("\x1b[3;1H\x1b[M", 2), ("\x1b[3;1Hñ", 2)] {
        let mut t = term(20, 9, base);
        marks(&mut t, over);
        assert_eq!(t.cards().map(|c| c.start).collect::<Vec<_>>(), [0, start], "{over:?}");
        assert!(last(&t).input.is_none() && last(&t).output == Some(start) && t.card_at(start - 1).unwrap().command.as_deref() == Some("uno"));
        check(&t)
    }
    // Las que se quedan sin filas desaparecen.
    let mut t = term(20, 9, base);
    marks(&mut t, "\x1b[1;1Hx");
    assert_eq!(states(&t), [Running]);
    // Pisar solo el comando propio lo deja a la vista.
    let mut t = term(20, 9, base);
    marks(&mut t, "\x1b[A\x1b[2Kx");
    assert!(last(&t).input.is_none() && t.visible_columns(4) == Some((0, 20)) && t.cards().count() == 2);
}
#[test]
fn region_con_historial() {
    // Barra fija abajo: el texto sube al historial y las filas bajo la región cambian de número.
    let t = term(20, 5, "<A>$ <B>apt\r\n<C:apt>\x1b[1;4r\x1b[2;1Ha\r\nb\r\nc\r\nd\r\ne");
    assert_eq!(t.scrollback_count(), 2);
    assert!(states(&t) == [Running] && last(&t).start == 0 && last(&t).input == Some(GridPoint::new(0, 2)));
    assert_eq!(visible(&t), ["apt", "a", "b", "c", "d", "e"]);
    check(&t);
    // El prompt está bajo la región: sigue a su texto.
    let mut t = term(20, 5, "\r\n\r\n\r\n<A>dir\r\n$ <B>\x1b[1;3r\x1b[3;1H\n\x1b[r\x1b[5;3H");
    let dir = find(&t, "dir");
    assert_eq!((dir, last(&t).prompt), (4, 4));
    marks(&mut t, "ls\r\n");
    check(&t);
    let mut t = term(20, 5, "\r\n\r\n<A>dir\r\n$ <B>\x1b[1;4r\x1b[4;1H\n\x1b[r");
    marks(&mut t, "<C:ls>");
    check(&t)
}
#[test]
fn region_mueve_el_comando() {
    let mut t = term(20, 6, "a\r\n<A>$ <B>x\x1b[2;5r\x1b[5;1H\n");
    assert_eq!(last(&t).input, None);
    marks(&mut t, "\r\n<C:x>y");
    assert!(t.cards_active() && last(&t).state == Running);
    check(&t)
}
#[test]
fn historial_descartado() {
    let mut t = term_sb(20, 4, 10, "<A>$ <B>ls\r\n<C:ls>x\r\n<D:0><A>$ <B>seq 50\r\n<C:seq 50>");
    let id = last(&t).id;
    (1..=50).for_each(|i| marks(&mut t, &format!("{i}\r\n")));
    marks(&mut t, "<D:3><A>$ <B>");
    assert_eq!(states(&t), [Done, Writing]);
    let c = t.card(id).unwrap();
    assert!(c.command.as_deref() == Some("seq 50") && c.status == Some(3) && c.input.is_none());
    assert!(c.start == t.first_abs() && c.output == Some(c.start) && t.total_lines() == 14);
    check(&t);
    t.clear_scrollback();
    check(&t)
}
#[test]
fn cambio_de_ancho() {
    let long = "palabra ".repeat(20);
    let mut t = term(80, 12, "bienvenida\r\n");
    marks(&mut t, &format!("<A>$ <B>uno {long}\r\n<C:uno {long}>salida1 {long}\r\n<D:0><A>dir\r\n$ <B>dos\r\n<C:dos>salida2 {long}\r\n<D:1>"));
    marks(&mut t, "<A>~/carpeta/muy/larga/tienda\r\n$ <B>escribiendo un comando a medias");
    let texts = ["bienvenida", "$ uno", "salida1", "$ dos", "salida2", "~/carpeta", "escri"];
    let ids = |t: &Terminal| texts.map(|s| t.card_at(find(t, s)).unwrap().id);
    let (before, shown) = (ids(&t), visible(&t));
    for (cols, rows) in [(20, 12), (7, 5), (20, 3), (80, 12)] {
        t.resize(cols, rows);
        check(&t);
        if cols == 20 {
            assert_eq!(ids(&t), before);
        }
    }
    assert_eq!(ids(&t), before);
    assert_eq!(visible(&t), shown);
    let c = last(&t);
    assert_eq!(c.input, Some(GridPoint::new(find(&t, "escri"), 2)));
    assert_eq!(c.prompt, find(&t, "~/carpeta"))
}
#[test]
fn fila_llena_antes_de_un_prompt() {
    // La salida llena su fila y el prompt empieza en la que iba a continuarla.
    let mut t = term(10, 6, "<A>$ <B>x\r\n<C:x>0123456789ab\r\x1b[K<D:0><A>$ <B>");
    t.resize(20, 6);
    assert!(find(&t, "0123456789") + 1 == last(&t).prompt && visible(&t) == ["x", "0123456789", "$"]);
    check(&t)
}
#[test]
fn pantalla_alternativa() {
    let mut t = term(20, 5, "<A>$ <B>vim\r\n<C:vim>");
    let before = format!("{:?}", t.cards().collect::<Vec<_>>());
    assert!(t.cards_active());
    marks(&mut t, "\x1b[?1049h\x1b[H\x1b[2J~\r\n\n\n\n\n\n<D:0><A><B>");
    assert!(!t.cards_active() && t.card_at(t.first_abs()).is_none() && t.visible_columns(t.first_abs()) == Some((0, 20)));
    assert_eq!(format!("{:?}", t.cards().collect::<Vec<_>>()), before);
    t.resize(3, 5);
    marks(&mut t, "\x1b[?1049l");
    assert!(t.cards_active() && last(&t).input == Some(GridPoint::new(0, 2)) && last(&t).output == Some(2));
    marks(&mut t, "<D:0><A>$ <B>");
    assert_eq!(states(&t), [Done, Writing]);
    check(&t)
}
#[test]
fn comillas_de_zsh_y_bash() {
    for (quoted, plain) in [
        (r"echo\ ñ$'\n'done", "echo ñ\ndone"),
        (r"$'\303\261'", "ñ"),
        (r"$'a\tb\'c\\d\E[m\0'x", "a\tb'c\\d\x1b[m\0x"),
        (r"'a  b;c'\''d'", "a  b;c'd"),
        (r"echo\ \$HOME\;\ ls $5", "echo $HOME; ls $5"),
        ("$'abierta\\", "abierta"),
        ("''", ""),
    ] {
        assert_eq!(unquote(quoted), plain);
    }
    for (field, plain) in [("cmd=a;k=b", "a;k=b"), ("url=echo%20%C3%B1;x%0Ab", "echo ñ;x\nb")] {
        let mut t = term(20, 5, "<A><B>");
        t.feed(format!("\x1b]133;C;k=clave;{field}\x07").as_bytes());
        assert_eq!(last(&t).command.as_deref(), Some(plain));
    }
}
#[test]
fn marcas_perdidas() {
    let mut t = term(20, 9, "<A>$ ls\r\n<C:ls>");
    assert!(!t.cards_active());
    marks(&mut t, "<D:0><A>$ <B>ls\r\n<C:ls>x");
    assert!(!t.cards_active());
    // Una B de un comando anterior no vale.
    let t = term(20, 9, "<A>$ <B>ls\r\n<C:ls><D:0><A>$ ls\r\n<C:ls>");
    assert!(!t.cards_active());
    // Que un programa borre la zona del comando no es perder la marca.
    let t = term(20, 9, "a\r\n<A>$ <B>ls\x1b[H\x1b[2J\r\n<C:ls>");
    assert!(t.cards_active() && last(&t).state == Running);
    // Falta C (texto demasiado largo): la salida sigue visible.
    let t = term(20, 9, "<A>$ <B>x\r\nsalida\r\n<D:0><A>$ <B>ls\r\n<C:ls>");
    assert!(t.cards_active() && visible(&t).contains(&"salida".into()) && states(&t) == [Loose, Running]);
    check(&t);
    // Falta D.
    let t = term(20, 9, "<A>$ <B>x\r\n<C:x>y\r\n<A>$ <B>");
    assert!(states(&t) == [Done, Writing] && t.cards().next().unwrap().status.is_none());
}
#[test]
fn limpiar_todo_y_reiniciar() {
    let mut t = term(20, 5, "<A>$ <B>ls\r\n<C:ls>1\r\n2\r\n3\r\n<D:0><A>dir\r\n$ <B>git");
    t.clear_all();
    assert!(states(&t) == [Writing] && last(&t).input == Some(GridPoint::new(t.first_abs(), 2)));
    check(&t);
    marks(&mut t, "\r\n<C:git>x\r\n");
    t.full_reset();
    assert!(states(&t) == [Running] && last(&t).command.as_deref() == Some("git") && last(&t).input.is_none());
    check(&t);
    marks(&mut t, "x\r\n<D:0>");
    t.clear_all();
    assert_eq!(states(&t), [Loose]);
    check(&t)
}
#[test]
fn fin_del_shell() {
    let mut t = term(20, 5, "<A>$ <B>exit\r\n<C:exit>");
    assert!(last(&t).duration.is_none());
    t.finish_cards();
    assert!(last(&t).state == Done && last(&t).duration.is_some() && last(&t).status.is_none());
}
#[test]
fn salida_sin_salto_final() {
    // A mitad de pantalla, en la última fila (desplaza) y con el salto pendiente.
    for (rows, out) in [(8, "foo"), (2, "foo"), (8, "0123456789"), (2, "0123456789")] {
        let mut t = term(10, rows, &format!("<A>$ <B>x\r\n<C:x>{out}<D:0><A>$ <B>"));
        assert_eq!(visible(&t), ["x", out, "$"]);
        assert!(last(&t).prompt == 2 && last(&t).input == Some(GridPoint::new(2, 2)) && t.scrollback_count() == 3usize.saturating_sub(rows));
        // Los redibujados no saltan de línea.
        marks(&mut t, "ls<A>\r<A>$ <B>ls\r\n<C:ls>");
        assert_eq!(visible(&t), ["x", out, "ls"]);
        check(&t)
    }
    // Sin A, la B no parte el prompt; con el cursor al principio no hay salto.
    let t = term(10, 5, "<A>$ <B>x\r\n<C:x><D:0>$ <B>");
    let mode = term(20, 5, "<A>$ <B>x\r\n<C:x><D:0>(ins)<A>$ <B>");
    assert_eq!(visible(&mode), ["x", "(ins)$"]);
    let mode = term(20, 5, "<A>$ <B>x\r\n<C:x>(ins)<D:0><N><A>$ <B>");
    assert_eq!(visible(&mode), ["x", "(ins)$"]);
    assert!(last(&t).prompt == 1 && t.cursor_y() == 1);
}
#[test]
fn filas_ocultas_en_medio() {
    let hidden = |t: &Terminal| (t.first_abs()..t.first_abs() + t.total_lines()).filter(|y| t.visible_columns(*y).is_none()).collect::<Vec<_>>();
    let mut t = term(30, 6, "<A>$ <B>\x1b[1;25Hhora\x1b[1;3Hls -l\r\n<C:ls -l>total 0\r\n");
    t.resize(10, 6);
    assert_eq!((t.visible_columns(0), hidden(&t), t.visible_columns(3)), (Some((2, 7)), vec![1, 2], Some((0, 10))));
    check(&t);
    t.resize(30, 6);
    assert_eq!((t.visible_columns(0), hidden(&t)), (Some((2, 7)), vec![]));
    // El comando llena justo su fila y sigue un espacio.
    let mut t = term(10, 6, "<A>$ <B>12345678 \r\n<C:12345678>x");
    assert_eq!((t.visible_columns(0), hidden(&t)), (Some((2, 10)), vec![1]));
    t.resize(5, 6);
    assert_eq!(visible(&t), ["123", "45678", "x"]);
    check(&t);
    // Si el historial descarta el comando, lo que seguía oculto lo sigue estando.
    let mut t = term_sb(10, 2, 3, "<A>$ <B>ls\x1b[1;10Habcdefghijkl\r\n<C:ls>1\r\n2");
    assert_eq!(visible(&t), ["ls", "1", "2"]);
    marks(&mut t, "\r\n3");
    assert_eq!(visible(&t), ["1", "2", "3"]);
    t.resize(5, 2);
    check(&t);
    assert!(!visible(&t).iter().any(|s| s.contains('l')));
    // Y si no le queda nada visible, la tarjeta desaparece.
    let mut t = term_sb(10, 2, 2, "<A>$ <B>ls\x1b[1;10Habcdefghijkl\r\n<C:ls><D:0><A>$ <B>");
    assert_eq!(states(&t), [Done, Writing]);
    marks(&mut t, "\r\n<A>$ <B>");
    check(&t);
    assert_eq!((states(&t), visible(&t)), (vec![Writing], vec!["$".to_string()]));
    marks(&mut t, "x\r\n<C:x>");
    check(&t);
    // Pisar el comando lo enseña todo.
    let mut t = term(10, 6, "<A>$ <B>12345678 \r\n<C:12345678>x\x1b[Hz");
    assert_eq!(hidden(&t), []);
    marks(&mut t, "\r\n<D:0>");
    check(&t)
}
#[test]
fn puntos_que_retroceden() {
    for cols in [1, 2] {
        let mut t = term(4, 4, "<A>abc$<B>\r\x1b[3C日\r\x1b[Kxyz<C:q>");
        t.resize(cols, 4);
        check(&t)
    }
}
#[test]
fn prompt_absorbido_desde_el_historial() {
    let mut t = term(10, 4, "<A>$ <B>\r\n0123456789 \r\n\r\n\r\n\r\n\r\n\r\n<A>$ <B>");
    t.resize(20, 4);
    assert_eq!(visible(&t), ["0123456789", "$"]);
    check(&t)
}
#[test]
fn cambiar_el_tamano_mientras_un_programa_lee() {
    let mut t = term(4, 6, &format!("<A>$ <B>x\r\n<C:x>{}\r\n\x1b[?2004h", "0123456789".repeat(4)));
    t.resize(40, 4);
    assert!(t.shell_idle());
    check(&t);
    assert_eq!(visible(&t)[..2], ["x", &"0123456789".repeat(4)]);
    // Lo que se escribió desde que empezó a leer queda fuera de la tarjeta.
    for (from, to) in [(4, 40), (40, 4), (7, 3)] {
        let mut t = term(from, 12, "<A>$ <B>x\r\n<C:x>0123456789\r\n\x1b[?2004hotro> \r\nfin");
        t.resize(to, 12);
        assert!(t.shell_idle());
        check(&t);
        let c = t.cards().rfind(|c| c.state == Done).unwrap().id;
        let (first, end) = (t.first_abs(), t.first_abs() + t.total_lines());
        let text: String = (first..end).filter(|y| t.card_at(*y).unwrap().id == c).map(|y| t.line(y).unwrap().text()).collect();
        assert_eq!(text, "$ x0123456789", "{from} {to}")
    }
}
#[test]
fn entrada_aleatoria() {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1;
    println!("semilla {seed}");
    let mut x = seed;
    let mut rnd = move |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 8) as usize % n
    };
    let pieces = [
        "<A>", "<B>", "<C:ls>", "<C:abc abc>", "\r\n<C>", "<D:0>", "<D:1>", "<L>", "<R>", "<P>", "<P:w=1>", FISH_A, "\x1b[?2004h", "\x1b[?2004l", "\r\n<P>\x1b]133;A\x07dir\r\n$ \x1b[?2004h", "sin<D:0>⏎            ", "<A>$ <B>", "<A>$ <B>abc abc      hora\r\n<C:abc abc>", "<A>$ <B>ls\x1b[9Ghora y mas\r\n<C:ls>1\r\n2", "\r\n<C:ls>", "\r\n<D:0><A>dir\r\n$ <B>", "ls", "abc abc", "日",
        "\u{301}", "\r\n", "\n", "\r", "0123456789", "\x1b[H", "\x1b[2J", "\x1b[3J", "\x1b[J", "\x1b[1J", "\x1b[K", "\x1b[A", "\x1b[3B", "\x1b[2L",
        "\x1b[2M", "\x1b[2S", "\x1b[T", "\x1bM", "\x1b[1;2r", "\x1b[2;4r", "\x1b[r", "\x1b7", "\x1b8", "\x1b[?1049h", "\x1b[?1049l", "\x1b[?1049l",
        "\x1b[?69h\x1b[2;4s", "\x1b[?69l", "\x1b[2;2H", "\x1b[4;1H", "\x1b[P", "\x1b[@", "\x1b#8", "\x1bc", "\x1b[41m", "\x1b[m",
    ];
    for round in 0..200 {
        let mut t = term_sb(1 + rnd(12), 1 + rnd(6), [0, 5, 20][round % 3], "");
        for _ in 0..100 {
            match rnd(25) {
                0 => t.resize(1 + rnd(14), 1 + rnd(7)),
                1 if rnd(4) == 0 => t.clear_all(),
                _ => marks(&mut t, pieces[rnd(pieces.len())]),
            }
            check(&t);
            visible(&t);
            if rnd(10) == 0 {
                views(&mut t)
            }
        }
    }
}

/// Lo que escribe zsh tras una salida sin salto final, y su aviso.
fn zsh_end(cols: usize, mark: &str) -> String {
    format!("\x1b[1m\x1b[7m{mark}\x1b[27m\x1b[0m{}\r{}\r<D:0;m=%1b[1m%1b[7m{}%1b[0m>", " ".repeat(cols - mark.len()), " ".repeat(mark.len()), mark.replace('%', "%25"))
}
#[test]
fn marca_de_zsh() {
    use CardAction::*;
    let out = |t: &Terminal| t.card_text(t.cards().next().unwrap().id, CopyOutput);
    for mark in ["%", "#", "%%", "[fin]"] {
        for text in ["sin", "100%", "%", "a\r\nb", "0123456789", "0123456789abcdefghi", "0123456789abcdefghij", "[fin]", "hola\r\n", "", "日本"] {
            for (rows, history) in [(6, 100), (2, 100), (2, 3)] {
                let mut t = term_sb(10, rows, history, &format!("<A>$ <B>x\r\n<C:x>{text}{}<A>$ <B>", zsh_end(10, mark)));
                let expected = Some(text.trim_end().replace('\r', "")).filter(|s| !s.is_empty());
                assert_eq!(out(&t), expected, "{mark} {text}\n{}", t.screen_text());
                assert_eq!(t.card_text(t.cards().next().unwrap().id, CopyAll), Some(expected.clone().map_or("x".into(), |s| format!("x\n{s}"))));
                for cols in [3, 25, 10] {
                    t.resize(cols, rows);
                    if history > 3 {
                        assert_eq!(out(&t), expected, "{mark} {text} {cols}")
                    }
                }
            }
        }
    }
    // Sin el aviso, con otra marca, sin su estilo o si no está justo donde zsh la escribe, se deja.
    let put = |s: &str| out(&term(10, 6, &format!("<A>$ <B>x\r\n<C:x>{s}<A>$ <B>"))).unwrap();
    assert_eq!(put("sin%\r\n<D:0>"), "sin%");
    assert_eq!(put("sin%\r\n<D:0;m=%25>"), "sin%");
    assert_eq!(put("sin%\r\n<D:0;m=%1b[7m%25>"), "sin%");
    assert_eq!(put(&zsh_end(10, "%").replace("<D", "<D:0><D").replacen("\x1b[1m", "sin\x1b[1m", 1)), "sin%");
    assert_eq!(put("sin%      \x20\x20\x20\r \r<D:0;m=%1b[7m%25>"), "sin%");
    assert_eq!(put("sin%\x1b[K\r\n\x20\x20\x20\r<D:0;m=%25>"), "sin%");
    // Solo la marca: no hay nada que copiar.
    let t = term(80, 6, &format!("<A>$ <B>x\r\n<C:x> {}<A>$ <B>", zsh_end(80, "%")));
    let id = t.cards().next().unwrap().id;
    assert!(out(&t).is_none() && t.card_header(id, true, Instant::now()).unwrap().buttons.iter().all(|b| b.enabled == (b.action != CopyOutput)));
}

/// fish avisa del final y después escribe `⏎`, espacios hasta la fila siguiente y el prompt.
#[test]
fn marca_de_fish() {
    let out = |s: &str| {
        let t = term(10, 6, &format!("<A>$ <B>x\r\n<C:x>{s}<A>$ <B>"));
        let id = t.cards().next().unwrap().id;
        t.card_text(id, CardAction::CopyOutput)
    };
    let end = "<D:0>⏎         \r⏎ \r\x1b[K";
    for text in ["sin", "a\r\nb", "123456789", "0123456789", "0123456789ab", "x⏎", "日本"] {
        assert_eq!(out(&format!("{text}{end}")), Some(text.replace('\r', "")), "{text}")
    }
    assert_eq!(out(&format!("hola\r\n{end}")).as_deref(), Some("hola"));
    assert_eq!(out(end), None);
    // Si no es justo eso, se deja.
    assert_eq!(out("sin<D:0>⏎  mas   \r\n").as_deref(), Some("sin⏎  mas"));
    assert_eq!(out("sin<D:0>⏎\r\n").as_deref(), Some("sin⏎"))
}
/// `R`: lo que lee ahora es el propio comando, y no hay que cerrar su tarjeta. Solo vale para esa lectura.
#[test]
fn comando_que_lee_como_un_prompt() {
    let mut t = term(20, 8, "<A>$ <B>\x1b[?2004hx\r\n\x1b[?2004l<C:x><R>dime \x1b[?2004h");
    assert!(!t.shell_idle() && last(&t).state == Running);
    marks(&mut t, "si\r\n\x1b[?2004l> \x1b[?2004h");
    assert!(t.shell_idle())
}
/// Lo que envía fish al abrir un prompt: nuestro aviso, su marca sin clave y, ya con todo dibujado, el pegado entre corchetes.
fn fish(prompt: &str) -> String {
    format!("<P>\r{FISH_A}{prompt}\x1b[K\x1b[?2004h")
}
const FISH_A: &str = "\x1b]133;A;special_key=1\x07";
#[test]
fn prompt_de_fish() {
    // Sin nuestro aviso, sus marcas no valen.
    let mut t = term(20, 10, &format!("{FISH_A}$ \x1b[?2004hx"));
    assert!(states(&t) == [Loose] && !t.cards_active());
    marks(&mut t, &format!("\r\n{}", fish("dir\r\n$ ")));
    let first = last(&t).clone();
    assert_eq!((first.state, first.prompt, first.input, t.cards_active()), (Writing, 1, Some(GridPoint::new(2, 2)), true));
    // Al redibujar es el mismo, aunque ya haya algo escrito y vuelva a leer.
    marks(&mut t, &format!("ls\r\x1b[A{FISH_A}dir\r\n$ ls\x1b[K\x1b[?2004l\x1b[?2004h"));
    assert_eq!((last(&t).id, last(&t).input), (first.id, first.input));
    marks(&mut t, &format!("\r\n<C:ls>a\r\n{FISH_A}b\x1b[?2004hc\r\n"));
    // En marcha, lo que escriba un programa no cuenta.
    assert_eq!((last(&t).state, last(&t).command.as_deref()), (Running, Some("ls")));
    marks(&mut t, &format!("<D:0>{}", fish("dir\r\n$ ")));
    assert_eq!(states(&t), [Loose, Done, Writing]);
    assert_eq!(visible(&t), ["$ x", "ls", "a", "bc", "dir", "$"]);
    assert!(t.can_repeat(first.id));
    marks(&mut t, "l");
    assert!(!t.can_repeat(first.id));
    check(&t)
}
/// Sin otro aviso, fish puede empezar otro prompt más abajo, con lo escrito: tras un error de sintaxis, por ejemplo.
#[test]
fn prompt_de_fish_mas_abajo() {
    let mut t = term(20, 12, &format!("{}ls\r\n<C:ls>a\r\n<D:0>{}echo )\r\nmal\r\n{FISH_A}$ echo )\x1b[?2004l\x1b[?2004h", fish("$ "), fish("$ ")));
    let id = t.cards().find(|c| c.state == Done).unwrap().id;
    assert!(!t.can_repeat(id));
    marks(&mut t, "\x08b\r\n<C:echo b>b\r\n<D:0>");
    assert_eq!(visible(&t), ["ls", "a", "echo )", "mal", "echo b", "b"]);
    // Cancelado: el nuevo está vacío y el anterior se oculta.
    marks(&mut t, &format!("{}no^C\r\n{FISH_A}$ ", fish("$ ")));
    assert!(t.can_repeat(id) && !visible(&t).iter().any(|l| l.contains("no^C")), "{:?}", visible(&t));
    check(&t)
}
/// El prompt cambia al redibujarlo, o empieza con algo escrito: se busca el comando al ejecutarlo.
#[test]
fn prompt_de_fish_que_cambia() {
    let ls = format!("{}ls\r\n<C:ls>a\r\n<D:0>", fish("$ "));
    for next in [
        format!("{}\r{FISH_A}(main) $ ", fish("$ ")),
        format!("<P:w=1>\r{FISH_A}$ hola\x1b[?2004h\x08\x08\x08\x08\x1b[K"),
        format!("<P:w=1>\r{FISH_A}(main) $ hola\x1b[?2004h\x08\x08\x08\x08\x1b[K"),
    ] {
        let mut t = term(30, 10, &format!("{ls}{next}"));
        let id = t.cards().next().unwrap().id;
        marks(&mut t, "pwd");
        assert!(!t.can_repeat(id), "{next:?}");
        marks(&mut t, "\r\n<C:pwd>/\r\n");
        assert_eq!((visible(&t).join("|").as_str(), last(&t).command.as_deref()), ("ls|a|pwd|/", Some("pwd")), "{next:?}");
        check(&t)
    }
    // Se acorta con algo ya escrito, y el cursor queda justo donde empezaba lo escrito con el largo.
    for (long, short) in [("(main) $ ", "$ "), ("dir\r\n(main) $ ", "dir\r\n$ "), ("dir\r\n(main) $ ", "$ ")] {
        let up = if long.contains('\n') { "\r\x1b[A\x1b[J" } else { "\r\x1b[K" };
        let mut t = term(30, 10, &format!("{ls}{}", fish(long)));
        let id = t.cards().next().unwrap().id;
        assert!(t.can_repeat(id));
        marks(&mut t, &format!("{up}{FISH_A}{short}echo ho"));
        assert!(!t.can_repeat(id), "{long:?} {short:?}");
        marks(&mut t, &format!("{}{FISH_A}{long}", up.replace("\x1b[A", if short.contains('\n') { "\x1b[A" } else { "" })));
        assert!(t.can_repeat(id), "{long:?} {short:?} {}", t.screen_text());
        check(&t)
    }
    // Si solo cambia por encima de donde se escribe, se puede repetir.
    let mut t = term(30, 10, &format!("{ls}{}", fish("rama\r\n$ ")));
    marks(&mut t, &format!("\r\x1b[A\x1b[J{FISH_A}ra\r\n$ "));
    assert!(t.can_repeat(t.cards().next().unwrap().id));
    // El primero de todos ya tenía algo escrito.
    let t = term(30, 10, &format!("<P:w=1>\r{FISH_A}$ ls\x1b[?2004h\r\n<C:ls>a\r\n"));
    assert_eq!(visible(&t), ["ls", "a"]);
    // Con un prompt vacío no envía la suya.
    let mut t = term(30, 10, "<P>\r\x1b[?2004hls\r\n<C:ls>a<D:0>⏎                             \r⏎ \r\x1b[K<P>\x1b[?2004h\r\n<P>\x1b[?2004hpwd\r\n<C:pwd>");
    let id = t.cards().next().unwrap().id;
    assert_eq!((visible(&t).join("|").as_str(), t.card_text(id, CardAction::CopyOutput).as_deref(), t.cards_active()), ("ls|a⏎|pwd", Some("a"), true));
    check(&t);
    marks(&mut t, "<D:0><P>\r\x1b[?2004h");
    assert!(t.can_repeat(id));
    // Una versión de fish sin marcas propias: vista clásica.
    let t = term(30, 10, "<P>\r$ \x1b[?2004hls\r\n<C:ls>a\r\n");
    assert!(!t.cards_active())
}

// --- Cabecera, textos y acciones

fn secs(s: f64) -> Duration {
    Duration::from_millis((s * 1000.0).round() as u64)
}
fn header_text(h: &Header) -> String {
    let mut s = String::new();
    h.cells.iter().filter(|c| !c.has(cell::SPACER)).for_each(|c| c.push_text(&mut s));
    s
}
/// Un comando en `dir`, terminado con `status` tras `took` segundos, y el prompt siguiente vacío.
fn done(cols: usize, dir: &str, branch: Option<&str>, status: i32, took: f64) -> (Terminal, u32) {
    let mut t = term(cols, 10, &format!("\x1b]7;file://mac{dir}\x07<A>$ <B>npm test\r\n<C:npm test>mal\r\n<D:{status}><A>$ <B>"));
    let id = t.cards().next().unwrap().id;
    let c = t.card_mut(id).unwrap();
    c.branch = branch.map(String::from);
    c.duration = Some(secs(took));
    (t, id)
}
/// Cabeceras, textos, selección y búsqueda de cualquier estado: sin pánicos y sin enseñar lo oculto.
fn views(t: &mut Terminal) {
    let now = Instant::now() + secs(5.0);
    for id in t.cards().map(|c| c.id).collect::<Vec<_>>() {
        let headed = t.card_header(id, true, now).inspect(|h| assert_eq!(h.cells.len(), t.cols())).is_some();
        assert_eq!(headed, matches!(t.card(id).unwrap().state, Running | Done));
        let command = t.card_text(id, CardAction::CopyCommand);
        assert!(!t.can_repeat(id) || command.is_some());
        t.card_text(id, CardAction::CopyAll);
    }
    let _ = (t.accessible_text(), t.next_tick(now));
    if t.cards_active() {
        let shown = |p: GridPoint| t.visible_columns(p.line).is_some_and(|(a, b)| (a..b).contains(&p.col));
        assert!(t.search("a").iter().all(|m| shown(m.start) && shown(m.end)));
        t.select_all();
        let rows = visible(t).len();
        assert!(t.selected_text().unwrap_or_default().trim_end().split('\n').count() <= rows.max(1));
        t.selection = None
    }
}
/// Izquierda y derecha de la cabecera, sin el hueco.
fn sides(t: &Terminal, id: u32, buttons: bool) -> (String, String) {
    let h = t.card_header(id, buttons, Instant::now()).unwrap();
    assert_eq!(h.cells.len(), t.cols());
    let s = header_text(&h);
    let (a, b) = s.split_once("  ").unwrap_or((&s, ""));
    (a.trim().into(), b.trim_start().into())
}
#[test]
fn texto_de_la_duracion() {
    let v = [0.34, 12.4, 125.0, 3780.0, 0.0, 59.99, 60.0, 3600.0].map(|s| duration_text(secs(s)));
    assert_eq!(v, ["0,3 s", "12,4 s", "2 min 5 s", "1 h 3 min", "0,0 s", "59,9 s", "1 min 0 s", "1 h 0 min"]);
}
#[test]
fn cabecera_de_cada_estado() {
    let dir = format!("{}/tienda", session::home());
    let suspended = 128 + libc::SIGTSTP;
    for (status, took, right) in
        [(1, 12.4, "Error 1 · 12,4 s"), (130, 3.0, "Interrumpido · 3,0 s"), (suspended, 5.0, "Suspendido · 5,0 s"), (0, 0.1, "0,1 s")]
    {
        let (t, id) = done(60, &dir, Some("main"), status, took);
        assert_eq!(sides(&t, id, false), ("~/tienda · main".into(), right.into()));
        let h = t.card_header(id, false, Instant::now()).unwrap();
        assert!(h.buttons.is_empty() && h.cells.last().unwrap().cp == 's' as u32);
        // Solo el fallo lleva color; lo demás, atenuado.
        let red: String = h.cells.iter().filter(|c| c.fg == cell::indexed(1)).map(|c| c.text()).collect();
        assert_eq!(red, if status == 1 { "Error 1" } else { "" });
        assert!(h.cells.iter().all(|c| c.cp == 0 || c.has(cell::FAINT) != (c.fg == cell::indexed(1))));
    }
    // Menos de una décima no dice nada.
    for (status, took, right) in [(0, 0.099, ""), (3, 0.0, "Error 3"), (3, 0.1, "Error 3 · 0,1 s")] {
        let (t, id) = done(60, &dir, None, status, took);
        assert_eq!(sides(&t, id, false).1, right);
        assert_eq!(t.accessible_text().contains(" s\n"), took >= 0.1)
    }
    // Sin carpeta ni código.
    let mut t = term(30, 6, "<A>$ <B>x\r\n<C:x>y\r\n<A>$ <B>");
    let id = t.cards().next().unwrap().id;
    t.card_mut(id).unwrap().duration = Some(secs(2.0));
    assert_eq!(header_text(&t.card_header(id, false, Instant::now()).unwrap()).trim(), "2,0 s");
    // El prompt y el texto suelto no llevan cabecera.
    let id = last(&t).id;
    assert!(t.card_header(id, true, Instant::now()).is_none() && t.card_header(99, true, Instant::now()).is_none());
}
#[test]
fn cabecera_en_marcha_y_siguiente_cambio() {
    let mut t = term(40, 6, "<A>$ <B>x\r\n<C:x>");
    let (id, start) = (last(&t).id, last(&t).started.unwrap());
    let at = |t: &Terminal, s: f64| (header_text(&t.card_header(id, false, start + secs(s)).unwrap()).trim().to_string(), t.next_tick(start + secs(s)));
    assert_eq!(at(&t, 0.25), ("".into(), Some(secs(0.75))));
    assert_eq!(at(&t, 1.0), ("1 s".into(), Some(secs(1.0))));
    assert_eq!(at(&t, 7.9), ("7 s".into(), Some(secs(0.1))));
    assert_eq!(at(&t, 125.5), ("2 min 5 s".into(), Some(secs(0.5))));
    assert_eq!(at(&t, 3785.5), ("1 h 3 min".into(), Some(secs(54.5))));
    t.set_cards_visible(false);
    assert_eq!(t.next_tick(start), None);
    t.set_cards_visible(true);
    marks(&mut t, "<D:0>");
    assert_eq!(t.next_tick(start), None)
}
#[test]
fn botones_de_la_cabecera() {
    use CardAction::*;
    let dir = format!("{}/proyectos/tienda-online", session::home());
    let (mut t, id) = done(120, &dir, Some("feature/new_changes"), 3, 12.4);
    let mut at = |cols| {
        t.resize(cols, 10);
        let h = t.card_header(id, true, Instant::now()).unwrap();
        // Lo que se pulsa es lo que se lee.
        for b in &h.buttons {
            let label: String = h.cells[b.from..b.to].iter().map(|c| c.text()).collect();
            assert!(b.enabled && matches!((b.action, label.trim_start_matches("Copiar ").to_lowercase().as_str()), (CopyCommand, "comando") | (CopyOutput, "salida") | (Repeat, "repetir")), "{b:?} {label}")
        }
        sides(&t, id, true)
    };
    let full = "Copiar comando · Copiar salida · Repetir";
    // Primero se acorta la carpeta, luego la rama; después se quita el tiempo y al final se acortan los botones.
    assert_eq!(at(120), ("~/proyectos/tienda-online · feature/new_changes".into(), format!("Error 3 · 12,4 s · {full}")));
    assert_eq!(at(100), ("…/tienda-online · feature/new_changes".into(), format!("Error 3 · 12,4 s · {full}")));
    assert_eq!(at(90), ("…/tienda-online · feature/ne…".into(), format!("Error 3 · 12,4 s · {full}")));
    assert_eq!(at(80), ("…/tienda-online".into(), format!("Error 3 · 12,4 s · {full}")));
    assert_eq!(at(70), ("…/tienda-online".into(), format!("Error 3 · {full}")));
    assert_eq!(at(60), ("…/tienda-online".into(), "Error 3 · Comando · Salida · Repetir".into()));
    assert_eq!(at(43), ("".into(), "Error 3 · Comando · Salida · Repetir".into()));
    assert_eq!(at(35).1, "Error 3 · Salida · Repetir");
    assert_eq!(at(25).1, "Error 3 · Repetir");
    assert_eq!(at(20).1, "Error 3 · 12,4 s");
    assert_eq!(at(10).1, "Error 3")
}
/// Un botón no se mueve ni desaparece bajo el ratón: su sitio solo depende del ancho.
#[test]
fn botones_quietos() {
    use CardAction::*;
    let places = |h: Header| h.buttons.iter().map(|b| (b.action, b.from, b.to)).collect::<Vec<_>>();
    let enabled = |t: &Terminal, id| t.card_header(id, true, Instant::now()).unwrap().buttons.iter().map(|b| b.enabled).collect::<Vec<_>>();
    for cols in 1..130 {
        let expected = match cols { 0..22 => 0, 22..31 => 1, 31..41 => 2, _ => 3 };
        let mut t = term(cols, 30, "\x1b]7;file://mac/a/tienda\x07<A>$ <B>x\r\n<C:x>");
        let (id, start) = (last(&t).id, last(&t).started.unwrap());
        let before = places(t.card_header(id, true, start).unwrap());
        assert_eq!(before.len(), expected, "{cols}");
        assert!(before.last().is_none_or(|b| b.0 == Repeat && b.2 == cols));
        t.card_mut(id).unwrap().branch = Some("una-rama-muy-larga".into());
        for s in [1.0, 59.0, 3599.0, 360000.0] {
            assert_eq!(places(t.card_header(id, true, start + secs(s)).unwrap()), before, "{cols} {s}")
        }
        for status in [0, 1, 130, 128 + libc::SIGTSTP, 255] {
            let (mut t, id) = done(cols, "/a/tienda", None, status, 3599.0);
            let h = t.card_header(id, true, Instant::now()).unwrap();
            // El resultado se ve entero siempre que haya botones.
            let result = match status { 0 => "", 1 => "Error 1", 255 => "Error 255", 130 => "Interrumpido", _ => "Suspendido" };
            assert!(expected == 0 || header_text(&h).contains(result), "{cols} {}", header_text(&h));
            assert_eq!(places(h), before, "{cols} {status}");
            marks(&mut t, "algo");
            assert_eq!(places(t.card_header(id, true, Instant::now()).unwrap()), before);
            t.card_mut(id).unwrap().incomplete = true;
            assert_eq!(places(t.card_header(id, true, Instant::now()).unwrap()), before)
        }
    }
    // Lo que no se puede hacer se queda en su sitio, desactivado.
    let mut t = term(80, 6, "<A>$ <B>x\r\n<C:x>");
    let id = last(&t).id;
    assert_eq!(enabled(&t, id), [true, false, false]);
    marks(&mut t, "y\r\n");
    assert_eq!(enabled(&t, id), [true, true, false]);
    marks(&mut t, "<D:0><A>$ <B>");
    assert_eq!(enabled(&t, id), [true; 3]);
    marks(&mut t, "z");
    assert_eq!(enabled(&t, id), [true, true, false])
}
#[test]
fn cabecera_con_poco_ancho() {
    let dir = format!("{}/proyectos/tienda", session::home());
    let (mut t, id) = done(60, &dir, Some("main"), 0, 0.1);
    let mut left = |cols| {
        t.resize(cols, 10);
        sides(&t, id, false).0
    };
    assert_eq!(left(33), "~/proyectos/tienda · main");
    assert_eq!(left(24), "…/tienda · main");
    assert_eq!((left(21), left(20)), ("…tienda · main".into(), "main".into()));
    let (t, id) = done(16, &dir, Some("una-rama-muy-larga"), 1, 12.4);
    assert_eq!(header_text(&t.card_header(id, false, Instant::now()).unwrap()), "Error 1 · 12,4 s");
    let (t, id) = done(20, &dir, Some("una-rama-muy-larga"), 0, 0.1);
    assert_eq!(header_text(&t.card_header(id, false, Instant::now()).unwrap()), "una-rama-muy…  0,1 s");
}
/// Un nombre de carpeta a medias no dice nada: o se lee entero o no está.
#[test]
fn carpeta_entera_o_ninguna() {
    let name = "tienda-online-de-prueba";
    for branch in [None, Some("main"), Some("feature/new_changes")] {
        for cols in 1..130 {
            for (buttons, status) in [(false, 0), (true, 0), (true, 3)] {
                let (t, id) = done(cols, &format!("/a/{name}"), branch, status, 12.4);
                let s = header_text(&t.card_header(id, buttons, Instant::now()).unwrap());
                let whole = s.contains(name);
                let left = s.trim_start().split([' ', '·']).next().unwrap_or("");
                assert!(whole || !name.contains(left.trim_start_matches('…')) || left.is_empty(), "{cols} {buttons} {s}");
                // Sin carpeta, la rama aprovecha el sitio y no queda un separador suelto.
                assert!(!s.trim_start().starts_with('·'), "{cols} {buttons} {s}");
                assert!(whole || !buttons || branch != Some("main") || cols < 60 || s.starts_with("main"), "{cols} {s}")
            }
        }
    }
}
#[test]
fn resumen_para_lectores() {
    let dir = format!("{}/tienda", session::home());
    let (mut t, id) = done(60, &dir, Some("main"), 1, 12.4);
    assert_eq!(t.card_summary(id).as_deref(), Some("~/tienda · main · Error 1 · 12,4 s\nnpm test"));
    assert_eq!(t.card_summary(last(&t).id), None);
    t.set_cards_visible(false);
    assert_eq!(t.card_summary(id), None)
}
/// Un lector de pantalla lo leería entero.
#[test]
fn resumen_corto() {
    let summary = |command: &str, dir: &str, branch: &str| {
        let (mut t, id) = done(60, dir, Some(branch), 0, 12.4);
        t.cards.list.iter_mut().find(|c| c.id == id).unwrap().command = Some(command.into());
        t.card_summary(id).unwrap()
    };
    let command = |s: &str| summary(s, "/a", "main").split_once('\n').unwrap().1.to_string();
    assert_eq!(command("for i in 1\ndo echo\ndone"), "for i in 1…");
    assert_eq!(command("\n  ls\n"), "ls");
    assert_eq!(command(&"ñ".repeat(200)), "ñ".repeat(200));
    assert_eq!(command(&"ñ".repeat(60_000)), "ñ".repeat(200) + "…");
    assert!(summary("ls", &format!("/{}", "a".repeat(9000)), &"b".repeat(9000)).chars().count() < 500)
}
#[test]
fn cabecera_siempre_del_mismo_ancho() {
    for dir in ["/%1b%5b31m%00a%0ab%7f/%c2%9b", "/日本語/日本語日本語", "/cafe%cc%81/%cc%81", "/", "/a/", "/%e2%80%aeabc", "/%e2%80%8e%e2%80%8f%d8%9c", "/%ff%fe"] {
        for branch in [None, Some("日本\u{7}"), Some("main")] {
            for cols in 1..40 {
                let (t, id) = done(cols, dir, branch, 1, 12.4);
                for buttons in [false, true] {
                    let h = t.card_header(id, buttons, Instant::now()).unwrap();
                    assert_eq!(h.cells.len(), cols);
                    assert!(!header_text(&h).chars().any(|c| c.is_control() || matches!(c, '\u{202e}' | '\u{200e}' | '\u{200f}' | '\u{61c}')));
                    for (i, c) in h.cells.iter().enumerate() {
                        assert_eq!(c.has(cell::WIDE_HEAD), h.cells.get(i + 1).is_some_and(|n| n.has(cell::SPACER)), "{dir} {cols}");
                    }
                }
            }
        }
    }
    let (t, id) = done(40, "/cafe%cc%81", None, 0, 0.1);
    assert_eq!(sides(&t, id, false).0, "/cafe\u{301}");
    // Una carpeta que solo empieza igual que la personal no se abrevia.
    let dir = format!("{}x", session::home());
    let (t, id) = done(200, &dir, None, 0, 0.1);
    assert_eq!(sides(&t, id, false).0, dir)
}
#[test]
fn copiar_salida_sin_cabecera_ni_prompt() {
    use CardAction::*;
    let mut t = term(12, 4, "<A>dir\r\n$ <B>ls -l\x1b[2;9Hhora\r\n<C:ls -l>\r\nuna línea larga  \r\n  dos\r\n\r\n<D:0>\r\n<A>dir\r\n$ <B>");
    let id = t.cards().next().unwrap().id;
    let all = |t: &Terminal| [CopyCommand, CopyOutput, Repeat, CopyAll].map(|a| t.card_text(id, a));
    let want = ["ls -l", "\nuna línea larga\n  dos", "ls -l", "ls -l\n\nuna línea larga\n  dos"].map(|s| Some(s.to_string()));
    assert_eq!(all(&t), want);
    t.resize(5, 4);
    assert_eq!(all(&t), want);
    marks(&mut t, "\x1b[?1049h");
    assert_eq!(all(&t), [None, None, None, None]);
    // Sin salida, y el prompt actual no tiene nada que copiar.
    let t = term(20, 6, "<A>$ <B>true\r\n<C:true><D:0><A>$ <B>");
    let id = t.cards().next().unwrap().id;
    assert_eq!((t.card_text(id, CopyOutput), t.card_text(id, CopyAll)), (None, Some("true".into())));
    assert_eq!(t.card_text(last(&t).id, CopyAll), None)
}
#[test]
fn seleccion_omite_lo_oculto() {
    let mut t = term(20, 9, "<A>dir\r\n$ <B>ls\x1b[2;15Hhora\r\n<C:ls>uno\r\n\r\ndos\r\n<D:0><A>dir\r\n$ <B>pwd\r\n<C:pwd>/\r\n<D:0><A>dir\r\n$ <B>");
    t.select_all();
    assert_eq!(t.selected_text().unwrap().trim_end(), "ls\nuno\n\ndos\npwd\n/\ndir\n$");
    // Acaba en filas ocultas: sin salto final.
    let text = |t: &Terminal, a, b| t.text_in(&Selection::new(GridPoint::new(a, 0), GridPoint::new(b, 19)));
    assert_eq!((text(&t, 4, 5), text(&t, 0, 0), text(&t, 5, 6)), ("dos".into(), "".into(), "pwd".into()));
    t.set_cards_visible(false);
    assert_eq!(text(&t, 4, 6), "dos\ndir\n$ pwd");
    // La parte derecha bajó de fila: el comando y la salida no se pegan.
    let mut t = term(30, 6, "<A>$ <B>\x1b[1;25Hhora\x1b[1;3Hls -l\r\n<C:ls -l>total 0");
    t.resize(10, 6);
    t.select_all();
    assert_eq!(t.selected_text().unwrap().trim_end(), "ls -l\ntotal 0")
}
#[test]
fn busqueda_omite_prompts() {
    let mut t = term(30, 9, "<A>main\r\n$ <B>echo main\x1b[2;25Hmain\r\n<C:echo main>main\r\n<D:0><A>main\r\n$ <B>");
    let lines = |t: &Terminal| t.search("main").iter().map(|m| (m.start.line, m.start.col)).collect::<Vec<_>>();
    assert_eq!(lines(&t), [(1, 7), (2, 0), (3, 0)]);
    t.set_cards_visible(false);
    assert_eq!(lines(&t), [(0, 0), (1, 7), (1, 24), (2, 0), (3, 0)])
}
#[test]
fn repetir_solo_con_prompt_vacio() {
    let mut t = term(20, 9, "<A>$ <B>ls\r\n<C:ls>x\r\n");
    let id = last(&t).id;
    assert!(!t.can_repeat(id)); // en marcha
    marks(&mut t, "<D:0><A>$ ");
    assert!(!t.can_repeat(id)); // falta B
    marks(&mut t, "<B>\x1b7\x1b[15Ghora\x1b8");
    assert!(t.can_repeat(id) && !t.can_repeat(last(&t).id) && !t.can_repeat(99));
    marks(&mut t, "g");
    assert!(!t.can_repeat(id));
    marks(&mut t, "\r\x1b[2C");
    assert!(!t.can_repeat(id)); // cursor al principio de algo escrito
    marks(&mut t, "\x1b[K g\r\x1b[2C");
    assert!(!t.can_repeat(id));
    marks(&mut t, "\x1b[K");
    assert!(t.can_repeat(id));
    marks(&mut t, "\x1b[?1049h");
    assert!(!t.can_repeat(id));
    // El prompt llena justo su fila; el cursor puede estar ya en la siguiente.
    let mut t = term(4, 9, "<A>abc$<B>ls\r\n<C:ls><D:0><A>abc$<B>");
    let id = t.cards().next().unwrap().id;
    assert!(t.can_repeat(id));
    marks(&mut t, " \r");
    assert!(t.can_repeat(id));
    // Varias líneas escritas, con la primera vacía o llena de espacios.
    let mut t = term(8, 9, "<A>$ <B>ls\r\n<C:ls>x\r\n<D:0><A>$ <B>\x1b7\r\n> ls\x1b8");
    let id = t.cards().next().unwrap().id;
    assert!(!t.can_repeat(id));
    marks(&mut t, "\x1b[J");
    assert!(t.can_repeat(id));
    marks(&mut t, "\x1b7         ls\x1b8");
    assert!(!t.can_repeat(id));
    // Comando desconocido.
    let t = term(20, 9, "<A>$ <B>a\r\n> b\r\n<C>x\r\n<D:0><A>$ <B>");
    assert!(!t.can_repeat(t.cards().next().unwrap().id))
}
#[test]
fn repetir_varias_lineas_exige_pegado_delimitado() {
    let repeat = |cmd: &str, paste: bool| {
        let (on, off) = if paste { ("\x1b[?2004h", "\x1b[?2004l") } else { ("", "") };
        let t = term(20, 9, &format!("<A>$ <B>{on}\r\n{off}<C:{cmd}>x\r\n<D:0><A>$ <B>{on}"));
        let id = t.cards().next().unwrap().id;
        t.can_repeat(id)
    };
    for cmd in ["a$'\\n'b", "a$'\\t'b"] {
        assert!(!repeat(cmd, false) && repeat(cmd, true), "{cmd}");
    }
    // Al pegar se quitan estos controles: se escribiría otro comando.
    assert!(!repeat("a$'\\e'b", false) && !repeat("a$'\\e'b", true));
    assert!(repeat("ls", false) && repeat("ls", true));
    // Un programa que murió lo dejó activado, pero este shell no lo usa en sus prompts: ejecutaría cada línea.
    let t = term(40, 9, "<A>$ <B>a\r\n<C:$'a\\nb'>x\x1b[?2004h\r\n<D:137><A>$ <B>");
    let id = t.cards().next().unwrap().id;
    assert!(t.modes.bracketed_paste && !t.can_repeat(id) && t.card_text(id, CardAction::CopyCommand).is_some());
    // Y a este se lo apagaron.
    let mut t = term(40, 9, "<A>$ <B>\x1b[?2004ha\r\n\x1b[?2004l<C:$'a\\nb'>x\r\n<D:0><A>$ <B>");
    let id = t.cards().next().unwrap().id;
    assert!(!t.can_repeat(id));
    marks(&mut t, "\x1b[?2004h");
    assert!(t.can_repeat(id))
}
/// Lo que se ve pudo escribirlo otro programa: sin el texto del shell no hay comando, y lo demás sigue igual.
#[test]
fn comando_desconocido() {
    use CardAction::*;
    for c in ["C", "C;v=1", "C;v=1;p=> ;cmd=pwd", "C;v=1;cmd=''"] {
        let mut t = term(60, 9, "<A>$ <B>ls -l\r\n");
        t.feed(format!("\x1b]133;{};k=clave{}\x07", &c[..1], &c[1..]).as_bytes());
        marks(&mut t, "uno\r\n<D:0><A>$ <B>");
        let id = t.cards().next().unwrap().id;
        assert_eq!((states(&t), visible(&t)), (vec![Done, Writing], vec!["ls -l".into(), "uno".into(), "$".into()]), "{c}");
        assert_eq!([CopyCommand, Repeat, CopyOutput, CopyAll].map(|a| t.card_text(id, a)), [None, None, Some("uno".into()), Some("uno".into())], "{c}");
        assert!(!t.can_repeat(id));
        let on = t.card_header(id, true, Instant::now()).unwrap().buttons.iter().map(|b| (b.action, b.enabled)).collect::<Vec<_>>();
        assert_eq!(on, [(CopyCommand, false), (CopyOutput, true), (Repeat, false)], "{c}");
        check(&t)
    }
}
#[test]
fn comando_que_no_se_puede_reproducir() {
    let command = |field: &[u8]| {
        let mut t = term(40, 5, "<A>$ <B>rm x\r\n");
        t.feed(&[b"\x1b]133;C;k=clave;", field, b"\x07"].concat());
        assert_eq!(last(&t).state, Running);
        last(&t).command.clone()
    };
    for bad in [&b"cmd=rm\\ $'\\351'"[..], b"cmd=rm\\ \xe9", b"url=rm%20%e9", b"url=rm%20\xe9", b"cmd='rm\tx'", b"cmd='rm\nx'"] {
        assert_eq!(command(bad), None, "{bad:?}");
    }
    assert_eq!(command("cmd=rm\\ é".as_bytes()).as_deref(), Some("rm é"))
}
/// Con `v=1` el comando puede no ser el que se ejecutó: solo vale si es lo que se ve. Si no, queda desconocido.
#[test]
fn comando_por_verificar() {
    let read = |screen: &str, field: &str| {
        let mut t = term(20, 9, "<A>$ <B>");
        t.feed(format!("{screen}\r\n\x1b]133;C;k=clave;v=1;p=> ;{field}\x07").as_bytes());
        assert_eq!(last(&t).state, Running);
        last(&t).command.clone()
    };
    for (s, field) in [("abcde fg", "cmd=abcde\\ fg"), ("echo 0123 56  89 1234", "cmd='echo 0123 56  89 1234'"), ("echo  7890123 567", "cmd='echo  7890123 567'")] {
        assert_eq!(read(s, field).as_deref(), Some(s));
        assert_eq!(read(s, "cmd=otro"), None, "{s}");
    }
    for (s, field) in [("ls", "cmd=pwd"), ("ls -l", "cmd=ls"), ("ls", "cmd=ls\\ -l"), (" ls", "cmd=ls"), ("ls     # x", "cmd=ls"), ("for x\r\n> do", "cmd=for\\ x")] {
        assert_eq!(read(s, field), None, "{s:?} {field}")
    }
    assert_eq!(read("ls\x1b[1;17Hhora", "cmd=ls").as_deref(), Some("ls"));
    // Un proceso en segundo plano escribió encima, antes de Intro.
    assert_eq!(read("ls /dev\x1b7\r\x1b[2Cecho FALSO\x1b[K\x1b8", "cmd=ls\\ /dev"), None);
    // Un tabulador se ve como 1 a 8 espacios, según lo que ocupe el prompt.
    for s in ["a b", "a        b"] {
        assert_eq!(read(s, "cmd=$'a\\tb'").as_deref(), Some("a\tb"), "{s}")
    }
    assert_eq!(read("      ls", "cmd=$'\\tls'").as_deref(), Some("\tls"));
    assert_eq!(read("for x\r\n>    do ls\r\n> done", "cmd=$'for x; \\tdo ls; done'").as_deref(), Some("for x; \tdo ls; done"));
    for (s, field) in [("ab", "$'a\\tb'"), ("a         b", "$'a\\tb'"), ("a b", "$'a\\t b'"), ("a   b", "'a b'"), ("ls", "$'\\tls'"), ("a   c", "$'a\\tb'")] {
        assert_eq!(read(s, &format!("cmd={field}")), None, "{s:?} {field}")
    }
    // Varias líneas: el historial las une, y cada una lleva delante el prompt de continuación.
    assert_eq!(read("for x\r\n> do ls\r\n> done", "cmd='for x; do ls; done'").as_deref(), Some("for x; do ls; done"));
    assert_eq!(read("a \\\r\n> b", "cmd='a b'").as_deref(), Some("a b"));
    assert_eq!(read("echo 'a\r\n> b'", "cmd=echo\\ $'\\'a\\nb\\''").as_deref(), Some("echo 'a\nb'"));
    for bad in ["'for x; do ls'", "'for x; do ls; done; rm'", "'do ls; done'", "done", "'for x; done'"] {
        assert_eq!(read("for x\r\n> do ls\r\n> done", &format!("cmd={bad}")), None, "{bad}")
    }
    // El shell enseña el comando expandido en su propia fila.
    assert_eq!(read("!!\r\nls -l", "cmd=ls\\ -l").as_deref(), Some("ls -l"));
    assert_eq!(read("!!\r\nls -l", "cmd=ls"), None);
    assert_eq!(read(" x\r\nls", "cmd=ls"), None);
    // Controles y bytes que el shell enseña de otra forma, y una barra final a la que le falta su espacio.
    for s in ["echo ^[[31m", "a^?", "a^@b", "a^[b", "a<00e9>", "a\u{FFFD}", "echo a\\"] {
        assert_eq!(read(s, &format!("cmd='{s}'")), None, "{s:?}");
    }
    assert_eq!(read("echo a\\ ", "cmd='echo a\\ '").as_deref(), Some("echo a\\ "));
    assert_eq!(read("a^b <c>", "cmd='a^b <c>'").as_deref(), Some("a^b <c>"))
}
/// Varias órdenes pegadas se ejecutan sin prompt en medio: la tarjeta no es de ninguna de ellas.
#[test]
fn varias_ordenes_en_una_tarjeta() {
    let mut t = term(20, 9, "<A>$ <B>uno\r\ndos\r\n<C:uno>1\r\n<C:dos>2\r\n");
    assert_eq!((states(&t), last(&t).command.clone()), (vec![Running], None));
    marks(&mut t, "<D:0><A>$ <B>");
    assert_eq!(states(&t), [Done, Writing]);
    check(&t)
}
/// Con dos sitios posibles vale el más cercano al cursor.
#[test]
fn comando_redibujado_mas_cercano() {
    let t = term(20, 9, "<A>ls\r\nlargo> <B>ls\r\x1b[K> ls\r\n<C:ls>");
    assert_eq!(visible(&t), ["ls"]);
    assert_eq!(last(&t).input, Some(GridPoint::new(1, 2)))
}
/// Un proceso en segundo plano escribió mucho desde el prompt: el comando solo se busca cerca del cursor.
#[test]
fn comando_redibujado_lejos() {
    for (rows, col) in [(5, 2), (200, 7)] {
        let t = term_sb(20, 9, 1000, &format!("<A>largo> <B>ls\r\x1b[K> ls\r\n{}<C:ls>", "fondo\r\n".repeat(rows)));
        assert_eq!((last(&t).input, last(&t).command.as_deref()), (Some(GridPoint::new(0, col)), Some("ls")), "{rows}");
        check(&t)
    }
}
/// Un tema que acorta el prompt al ejecutar lo redibuja sin marcas: el comando ya no está donde B.
#[test]
fn prompt_que_se_acorta() {
    let mut t = term(20, 9, "<A>dir\r\nlargo> <B>ls -l\r\x1b[A\x1b[J> ls -l\r\n<C:ls -l>x\r\n<D:0><A>dir\r\nlargo> <B>");
    assert_eq!(visible(&t), ["ls -l", "x", "dir", "largo>"]);
    // Sin salida, y en la misma fila.
    marks(&mut t, "true\r\x1b[A\x1b[J> true\r\n<C:true><D:0><A>$largo> <B>pwd\r\x1b[K> pwd\r\n<C:pwd>/\r\n<D:0><A>$ <B>");
    assert_eq!(visible(&t), ["ls -l", "x", "true", "pwd", "/", "$"]);
    assert_eq!(states(&t), [Done, Done, Done, Writing]);
    // Comando desconocido: se ve la fila entera.
    marks(&mut t, "a\r\n<C:a><D:0><A>dir\r\n$ <B>\r\x1b[A\x1b[J> \x1b[1;1H\x1b[9;1H<C>");
    assert!(states(&t).ends_with(&[Running]));
    let t = term(20, 9, "<A>dir\r\n$ <B>b\r\x1b[A\x1b[J> otro\r\n<C:b><D:0><A>$ <B>");
    assert_eq!(visible(&t), ["> otro", "$"]);
    check(&t)
}
/// D sin comando dice dónde acabó lo escrito, aunque el tema enseñe algo antes del prompt siguiente.
#[test]
fn linea_cancelada_y_tema_con_linea_en_blanco() {
    let mut t = term(20, 9, "hola\r\n<A>$ <B>abc^C\r\n<D:130>\r\n<A>$ <B>");
    assert_eq!(visible(&t), ["hola", "$"]);
    marks(&mut t, "abc^C\r\n<D:130>aviso\r\n<A>$ <B>");
    assert_eq!(visible(&t), ["hola", "aviso", "$"]);
    // Más filas de las escritas: pueden ser de un proceso en segundo plano.
    marks(&mut t, "uno\r\ndos\r\n<D:0>\r\n<A>$ <B>");
    assert_eq!(visible(&t), ["hola", "aviso", "uno", "dos", "$"]);
    check(&t)
}
/// bash avisa del final cuando PROMPT_COMMAND ya escribió: lo que cuenta es dónde dejó de leer.
#[test]
fn final_que_llega_tarde() {
    let mut t = term(20, 12, "\x1b[?2004h<A>$ <B>abc^C\x1b[?2004l\r\x1b[?2004h\x1b[?2004l\r\r\n\r\n<D:;l=1><A:l=1>$ <B>");
    assert_eq!(visible(&t), ["$"]);
    marks(&mut t, "\r\n\x1b[?2004l\r\r\n<D:;l=1><A:l=1>$ <B>");
    assert_eq!(visible(&t), ["$"]);
    // Más filas de las escritas: un proceso en segundo plano, también si después se cancela.
    marks(&mut t, "uno\r\ndos\r\n^C\x1b[?2004l\r\r\n\r\n<D:;l=1><A:l=1>$ <B>");
    assert_eq!(visible(&t), ["uno", "dos", "^C", "$"]);
    check(&t)
}
/// PROMPT_COMMAND escribió algo en la fila del prompt, o la salida no acabó en salto: no se toca y va sin tarjeta.
#[test]
fn prompt_pegado_a_otro_texto() {
    let mut t = term(20, 12, "hora <A:l=1>$ <B>ls\r\n<C:ls>a\r\n");
    assert!(!t.cards_active() && t.cards().all(|c| c.state == Loose));
    marks(&mut t, "<D:0;l=1><A:l=1>$ <B>ls\r\n<C:ls>a\r\nb<D:3;l=1><A:l=1>$ <B>pwd\r\n<C:pwd>/\r\n");
    assert!(t.cards_active());
    assert_eq!(states(&t), [Loose, Done, Loose]);
    assert_eq!(visible(&t)[2..], ["ls", "a", "b$ pwd", "/"]);
    // El siguiente vuelve a tener tarjeta, y la anterior no cambia.
    marks(&mut t, "<D:5;l=1><A:l=1>$ <B>true\r\n<C:true><D:0;l=1><A:l=1>$ <B>");
    assert_eq!(t.cards().filter(|c| c.state == Done).map(|c| (c.command.as_deref(), c.status)).collect::<Vec<_>>(), [(Some("ls"), Some(3)), (Some("true"), Some(0))]);
    check(&t)
}
/// El shell vuelve a leer sin haber avisado del final.
#[test]
fn prompt_sin_marcas_tras_un_comando() {
    let running = "\x1b[?2004h<A>$ <B>ls\r\n\x1b[?2004l\r<C:ls>a\r\n";
    // Sin nadie leyendo no se cierra.
    let mut t = term(20, 12, running);
    assert!(!t.shell_idle());
    marks(&mut t, "\x1b[?2004huno\r\notro> ");
    assert!(t.shell_idle() && !t.shell_idle());
    assert_eq!((states(&t), t.card_at(find(&t, "uno")).unwrap().state), (vec![Done, Loose], Loose));
    // El código llega con el comando siguiente, que va sin tarjeta.
    marks(&mut t, "ls\r\n<D:4><L>b\r\n<D:7>");
    let c = t.cards().find(|c| c.state == Done).unwrap();
    assert_eq!((c.status, c.command.as_deref()), (Some(4), Some("ls")));
    assert_eq!(visible(&t), ["ls", "a", "uno", "otro> ls", "b"]);
    marks(&mut t, "<A>$ <B>");
    assert_eq!(states(&t), [Done, Loose, Writing]);
    // Lo mismo si se escribió antes de poder comprobarlo, o si ya no habrá más marcas.
    for next in ["<L>", "<C:ls>"] {
        let mut t = term(20, 12, &format!("{running}\x1b[?2004hotro> ls\r\n\x1b[?2004l\r<D:4>{next}b\r\n"));
        assert_eq!((states(&t), t.card_at(find(&t, "otro")).unwrap().state), (vec![Done, Loose], Loose));
        assert!(t.cards_active() == (next == "<L>") && !t.shell_idle());
        check(&t)
    }
    // Un programa que ya dejó de leer.
    let mut t = term(20, 12, &format!("{running}\x1b[?2004h>>> \r\n\x1b[?2004l"));
    assert!(!t.shell_idle());
    // Un shell que no usa el pegado entre corchetes: el prompt está en la fila del cursor.
    let mut t = term(20, 12, "<A>$ <B>ls\r\n<C:ls>a\r\notro> ");
    assert!(t.shell_idle() && t.card_at(find(&t, "otro")).unwrap().state == Loose);
    check(&t)
}
/// Comprueba qué se ofrece y se copia de una tarjeta a la que puede faltarle salida, y devuelve su cabecera.
fn incomplete(t: &Terminal, command: &str) -> String {
    use CardAction::*;
    let c = t.cards().find(|c| c.command.as_deref() == Some(command)).unwrap();
    assert!(c.incomplete && c.state == Done, "{c:?}");
    let h = t.card_header(c.id, true, Instant::now()).unwrap();
    let repeat = t.can_repeat(c.id);
    assert_eq!(h.buttons.iter().map(|b| (b.action, b.enabled)).collect::<Vec<_>>(), [(CopyCommand, true), (CopyOutput, false), (Repeat, repeat)]);
    assert_eq!([CopyCommand, Repeat].map(|a| t.card_text(c.id, a)), [Some(command.to_string()), Some(command.to_string())]);
    assert_eq!([CopyOutput, CopyAll].map(|a| t.card_text(c.id, a)), [None, None]);
    header_text(&t.card_header(c.id, false, Instant::now()).unwrap()).trim().into()
}
/// La última fila de la salida quedó en la del prompt: no se copia a medias, pero el tiempo es bueno.
#[test]
fn salida_cortada_por_el_prompt() {
    let mut t = term(60, 12, "<A:l=1>$ <B>ls\r\n<C:ls>a\r\nb<D:3;l=1><A:l=1>$ <B>");
    assert_eq!(incomplete(&t, "ls"), "Error 3");
    // Sigue así al cambiar el ancho y con el prompt siguiente, que ya permite repetir.
    marks(&mut t, "\r\n<D:;l=1><A:l=1>$ <B>");
    t.resize(50, 12);
    assert_eq!(incomplete(&t, "ls"), "Error 3");
    assert!(t.can_repeat(t.cards().find(|c| c.state == Done).unwrap().id));
    // El texto seleccionado a mano se copia como siempre.
    let y = find(&t, "a");
    t.selection = Some(Selection::new(GridPoint::new(y, 0), GridPoint::new(y + 1, 0)));
    assert_eq!(t.selected_text().as_deref(), Some("a\nb"));
    // También si se perdió el final.
    let t = term(60, 12, "<A:l=1>$ <B>ls\r\n<C:ls>a\r\nb<A:l=1>$ <B>");
    assert_eq!(incomplete(&t, "ls"), "");
    // Con salto final, o si el prompt pegado no va justo detrás, no falta nada.
    let t = term(60, 12, "<A:l=1>$ <B>ls\r\n<C:ls>a\r\n<D:0;l=1><A:l=1>$ <B>\r\nhora <D:;l=1><A:l=1>$ <B>");
    let c = t.cards().next().unwrap();
    assert!(!c.incomplete && t.card_text(c.id, CardAction::CopyAll).as_deref() == Some("ls\na"));
}
/// Sin A, o con el modo de edición delante, solo se sabe por la columna en la que bash empezó a leer.
#[test]
fn salida_cortada_por_un_prompt_con_texto_delante() {
    for prompt in ["(venv) <D:0>$ <B>", "(ins)<D:0><N><A>$ <B>"] {
        let run = |out: &str| term(60, 12, &format!("\x1b[?2004h<A>$ <B>ls\r\n\x1b[?2004l\r<C:ls>{out}\x1b[?2004h{prompt}"));
        assert_eq!(incomplete(&run("a\r\nb"), "ls"), "");
        let mut t = run("a\r\nb\r\n");
        let id = t.cards().next().unwrap().id;
        assert_eq!(t.card_text(id, CardAction::CopyOutput).as_deref(), Some("a\nb"));
        // Un programa que leyó a mitad de fila no cuenta para el comando siguiente.
        marks(&mut t, &format!("x\r\n\x1b[?2004l\r<C:x>dime \x1b[?2004h\r\n\x1b[?2004l\x1b[?2004h{prompt}y\r\n<C:y>z\r\n{prompt}"));
        assert!(t.cards().all(|c| !c.incomplete));
        check(&t)
    }
    // Si la salida se separa del prompt, no falta nada.
    let t = term(60, 12, "<A>$ <B>ls\r\n<C:ls>b\x1b[?2004h<D:0><A>$ <B>");
    let c = t.cards().next().unwrap();
    assert!(!c.incomplete && t.card_text(c.id, CardAction::CopyOutput).as_deref() == Some("b"));
}
/// Cerrada al ver el shell esperando: ni la salida ni el tiempo son de fiar, y el código llega después.
#[test]
fn cerrada_sin_aviso_del_final() {
    let mut t = term(60, 12, "<A>$ <B>ls\r\n<C:ls>a\r\ndime ");
    assert!(t.shell_idle());
    assert_eq!(incomplete(&t, "ls"), "");
    marks(&mut t, "x\r\nfin\r\n<D:7><A>$ <B>");
    assert_eq!(incomplete(&t, "ls"), "Error 7");
    assert_eq!(t.accessible_text().trim_end(), "Error 7\nls\na\ndime x\nfin\n$");
    // Lo mismo si se escribió la orden siguiente antes de poder comprobarlo.
    let t = term(60, 12, "\x1b[?2004h<A>$ <B>ls\r\n\x1b[?2004l\r<C:ls>a\r\n\x1b[?2004hotro> x\r\n\x1b[?2004l\r<D:4><L>b\r\n");
    assert_eq!(incomplete(&t, "ls"), "Error 4");
}
#[test]
fn cuando_se_busca_la_rama() {
    let mut t = term(40, 9, "\x1b]7;file://mac/a\x07<A>$ <B>");
    let first = last(&t).id;
    assert_eq!(t.take_lookups(), [(first, "/a".into())]);
    marks(&mut t, "\r<A>$ <B>ls\r<A>$ <B>ls\r\n<C:ls>");
    assert_eq!(t.take_lookups(), []); // ni al redibujar ni al ejecutar
    assert!(t.set_branch(first, "/a", Some("main".into())) && !t.set_branch(first, "/a", Some("main".into())));
    marks(&mut t, "<D:0><A>$ <B>");
    let second = last(&t).id;
    assert_eq!(t.take_lookups(), [(second, "/a".into())]);
    // Escribiendo no hay cabecera que redibujar.
    assert!(!t.set_branch(second, "/a", Some("main".into())) && last(&t).branch.as_deref() == Some("main"));
    // La carpeta cambió con el prompt ya puesto: el resultado anterior no vale.
    marks(&mut t, "\x1b]7;file://mac/b\x07ls\r\n<C:ls>");
    assert_eq!((t.take_lookups(), &last(&t).branch), (vec![(second, "/b".into())], &None));
    assert!(!t.set_branch(second, "/a", Some("main".into())) && last(&t).branch.is_none());
    assert!(t.set_branch(second, "/b", Some("otra".into())) && !t.set_branch(99, "/b", None));
    // Sin carpeta en A, se busca en C.
    let mut t = term(40, 9, "<A>$ <B>");
    assert_eq!(t.take_lookups(), []);
    marks(&mut t, "\x1b]7;file://mac/c\x07ls\r\n<C:ls>");
    assert_eq!(t.take_lookups(), [(last(&t).id, "/c".into())])
}
#[test]
fn texto_para_lectores_de_pantalla() {
    let dir = format!("{}/tienda", session::home());
    let (mut t, _) = done(40, &dir, Some("main"), 1, 12.4);
    assert_eq!(t.accessible_text().trim_end(), "~/tienda · main · Error 1 · 12,4 s\nnpm test\nmal\n$");
    t.set_cards_visible(false);
    assert_eq!(t.accessible_text(), t.screen_text())
}
