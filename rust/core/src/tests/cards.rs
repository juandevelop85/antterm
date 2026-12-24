use crate::cards::unquote;
use crate::*;

/// Cambia `<A>`, `<B>`, `<C:cmd>` y `<D:n>` por la marca con la clave de prueba.
fn marks(t: &mut Terminal, s: &str) {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let (tag, next) = rest[i + 1..].split_once('>').unwrap();
        let (kind, arg) = tag.split_once(':').unwrap_or((tag, ""));
        let field = match kind {
            "C" if !arg.is_empty() => format!(";cmd={}", arg.replace(' ', "\\ ")),
            "D" => format!(";e={arg}"),
            _ => String::new(),
        };
        out.push_str(&format!("\x1b]133;{kind};k=clave{field}\x1b\\"));
        rest = next
    }
    out.push_str(rest);
    t.feed(out.as_bytes())
}
fn term(cols: usize, rows: usize, s: &str) -> Terminal {
    term_sb(cols, rows, 100, s)
}
fn term_sb(cols: usize, rows: usize, scrollback: usize, s: &str) -> Terminal {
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
fn find(t: &Terminal, text: &str) -> usize {
    let first = t.first_abs();
    (first..first + t.total_lines()).find(|y| t.line(*y).unwrap().text().contains(text)).unwrap_or_else(|| panic!("falta {text}"))
}
fn last(t: &Terminal) -> &Card {
    t.cards().next_back().unwrap()
}
fn check(t: &Terminal) {
    let v: Vec<&Card> = t.cards().collect();
    assert!(v.windows(2).all(|w| w[0].start < w[1].start), "{v:?}");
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
        "<A>", "<B>", "<C:ls>", "<C:abc abc>", "<D:0>", "<D:1>", "<A>$ <B>", "<A>$ <B>abc abc      hora\r\n<C:abc abc>", "<A>$ <B>ls\x1b[9Ghora y mas\r\n<C:ls>1\r\n2", "\r\n<C:ls>", "\r\n<D:0><A>dir\r\n$ <B>", "ls", "abc abc", "日",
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
        }
    }
}
