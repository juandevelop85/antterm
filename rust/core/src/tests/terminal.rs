use crate::cell::*;
use crate::config::unescape;
use crate::input::{ALT, CTRL, SHIFT};
use crate::split::*;
use crate::*;

fn term(c: usize, r: usize, s: &str) -> Terminal {
    term_sb(c, r, s, 100)
}
fn term_sb(c: usize, r: usize, s: &str, sb: usize) -> Terminal {
    let mut t = Terminal::new(c, r, sb);
    t.feed(s.as_bytes());
    t
}
trait Extra {
    fn put(&mut self, s: &str);
    fn reply(&mut self) -> String;
    fn screen(&self) -> Vec<String>;
    fn hist(&self) -> Vec<String>;
}
impl Extra for Terminal {
    fn put(&mut self, s: &str) {
        self.feed(s.as_bytes())
    }
    fn reply(&mut self) -> String {
        String::from_utf8(self.take_responses()).unwrap()
    }
    fn screen(&self) -> Vec<String> {
        (0..self.rows()).map(|y| self.row_text(y)).collect()
    }
    fn hist(&self) -> Vec<String> {
        (0..self.scrollback_count()).map(|i| self.line(self.first_abs() + i).unwrap().text()).collect()
    }
}
fn row(c: usize, s: &str) -> String {
    term(c, 1, s).row_text(0)
}
fn p(line: usize, col: usize) -> GridPoint {
    GridPoint::new(line, col)
}

// --- Escritura

#[test]
fn text_and_deferred_wrap() {
    let mut t = term(5, 3, "hello");
    assert_eq!((t.cursor_x(), t.cursor_y()), (4, 0)); // el salto es diferido
    t.put("X");
    assert_eq!(t.screen(), ["hello", "X", ""]);
    assert!(t.lines[0].wrapped);
}
#[test]
fn no_autowrap_overwrites_last_column() {
    assert_eq!(term(5, 2, "\x1b[?7labcdefgh").screen(), ["abcdh", ""]);
}
#[test]
fn utf8_split_across_reads() {
    let mut t = term(10, 4, "");
    for b in "ñ€😀".bytes() {
        t.feed(&[b])
    }
    assert!(t.row_text(0) == "ñ€😀" && t.cursor_x() == 4);
}
#[test]
fn invalid_utf8() {
    let mut t = term(10, 4, "");
    t.feed(&[0xC3, 0x41, 0xFF, 0xE2, 0x82, 0x42, 0xED, 0xA0, 0x80]);
    assert_eq!(t.row_text(0), "\u{FFFD}A\u{FFFD}\u{FFFD}B\u{FFFD}\u{FFFD}\u{FFFD}");
}
#[test]
fn escape_interrupts_utf8() {
    let mut t = term(10, 4, "");
    t.feed(&[0xE2, 0x82]);
    t.put("\x1b[1mZ");
    assert!(t.row_text(0) == "\u{FFFD}Z" && t.lines[0].cells[1].has(BOLD));
}
#[test]
fn wide_wraps_whole() {
    let t = term(5, 2, "abcd日");
    assert_eq!(t.screen(), ["abcd", "日"]);
    assert!(t.lines[0].cells[4].has(SPACER_HEAD));
}
#[test]
fn overwrite_half_of_wide() {
    assert_eq!(row(6, "日本\x1b[2GX"), " X本");
}
#[test]
fn graphemes() {
    for (s, w) in [("e\u{301}", 1), ("👨‍👩‍👧", 2), ("👍🏽", 2), ("🇪🇸", 2), ("❤️", 2), ("한", 2), ("\u{1112}\u{1161}\u{11AB}", 2)] {
        let t = term(10, 1, s);
        assert_eq!((t.cursor_x(), t.lines[0].cells[0].text().as_str()), (w, s));
    }
}
#[test]
fn two_flags() {
    let t = term(10, 1, "🇪🇸🇫🇷");
    assert!(t.cursor_x() == 4 && t.lines[0].cells[2].text() == "🇫🇷");
}
#[test]
fn charsets() {
    assert_eq!(row(10, "\x1b(0lqk\x1b(Bq"), "┌─┐q");
    assert_eq!(row(10, "\x1b)0\x0ex\x0fx"), "│x");
}
#[test]
fn insert_mode_and_rep() {
    assert_eq!(row(6, "abc\r\x1b[4hXY"), "XYabc");
    assert_eq!(row(10, "a\x1b[3b"), "aaaa");
}

// --- Control

#[test]
fn movement() {
    assert_eq!(term(10, 5, "\x1b[3;4H*\x1b[2A\x1b[3D^\x1b[99;99H$").screen(), [" ^", "", "   *", "", "         $"]);
}
#[test]
fn tabs() {
    assert_eq!(row(20, "a\tb"), "a       b");
    assert_eq!(row(20, "\x1b[3g\x1b[5G\x1bH\r\tx"), "    x");
    assert_eq!(row(20, "\x1b[18G\x1b[Zx"), "                x");
}
#[test]
fn erase_and_edit() {
    for (s, want) in [("\x1b[3G\x1b[K", "ab"), ("\x1b[3G\x1b[1K", "   def"), ("\x1b[2G\x1b[2P", "adef"), ("\x1b[2G\x1b[2@", "a  bcd"), ("\x1b[2G\x1b[2X", "a  def")] {
        assert_eq!(row(6, &format!("abcdef{s}")), want);
    }
    assert_eq!(term(3, 3, "a\r\nb\r\nc\x1b[2;1H\x1b[J").screen(), ["a", "", ""]);
    assert_eq!(term(3, 3, "a\r\nb\r\nc\x1b[2;1H\x1b[1J").screen(), ["", "", "c"]);
}
#[test]
fn erase_uses_background() {
    assert_eq!(term(4, 1, "\x1b[44m\x1b[2J").lines[0].cells[3].bg, indexed(4));
}
#[test]
fn scroll_region() {
    let mut t = term(5, 5, "1\r\n2\r\n3\r\n4\r\n5\x1b[2;4r\x1b[4;1H\n");
    assert!(t.screen() == ["1", "3", "4", "", "5"] && t.scrollback_count() == 0);
    t.put("\x1b[2;1H\x1bM");
    assert_eq!(t.screen(), ["1", "", "3", "4", "5"]);
}
#[test]
fn insert_delete_lines() {
    assert_eq!(term(5, 4, "1\r\n2\r\n3\r\n4\x1b[2;1H\x1b[L").screen(), ["1", "", "2", "3"]);
    assert_eq!(term(5, 4, "1\r\n2\r\n3\r\n4\x1b[2;1H\x1b[2M").screen(), ["1", "4", "", ""]);
}
#[test]
fn left_right_margins() {
    assert_eq!(term(6, 3, "abcdef\r\nghijkl\r\nmnopqr\x1b[?69h\x1b[2;4s\x1b[1;2H\x1b[M").screen(), ["ahijef", "gnopkl", "m   qr"]);
    assert_eq!(term(6, 2, "\x1b[?69h\x1b[2;4s\x1b[1;2Hwxyz").screen(), [" wxy", " z"]);
}
#[test]
fn origin_mode() {
    assert_eq!(term(5, 5, "\x1b[2;4r\x1b[?6h\x1b[1;1HX\x1b[99;1HY").screen(), ["", "X", "", "Y", ""]);
}
#[test]
fn save_restore() {
    let t = term(10, 3, "\x1b[2;3H\x1b[31m\x1b7\x1b[H\x1b[0m\x1b8A");
    assert!(t.row_text(1) == "  A" && t.lines[1].cells[2].fg == indexed(1));
}
#[test]
fn alt_screen_restores() {
    let mut t = term(10, 3, "shell$ \x1b[?1049h\x1b[HTUI");
    assert!(t.is_alt() && t.row_text(0) == "TUI" && t.scrollback_count() == 0);
    t.put("\n\n\n\n\n\x1b[?1049l!");
    assert!(!t.is_alt() && t.screen() == ["shell$ !", "", ""]);
}
#[test]
fn malformed_sequences_recover() {
    let mut t = term(20, 2, "\x1b[1;2\x18a\x1b[?1?2hb\x1b[99999999999999Cc\x1b_apc\x1b\\d\x1b^x\x1b\\e");
    assert!(t.row_text(0).starts_with("ab"));
    t.put(&format!("\x1bc\x1b[{}mok", "1;".repeat(500)));
    assert_eq!(t.row_text(0), "ok");
}
#[test]
fn reset() {
    let t = term(10, 3, "\x1b[?1049h\x1b[31;1mxx\x1b[?1000h\x1b[>1u\x1bc");
    assert!(!t.is_alt() && t.pen == Cell::default() && t.modes.mouse == MouseMode::Off && t.kitty_flags() == 0 && t.screen_text() == "\n\n");
}
/// Entrada aleatoria: no debe bloquearse ni romper invariantes.
#[test]
fn fuzz() {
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
        "\x1b[", "\x1b]", "\x1bP", "\x1b", ";", ":", "?", "1", "9", "200", "H", "m", "r", "s", "L", "M", "@", "P", "S", "T", "J", "K", "h",
        "l", "69", "6", "1049", "日", "👍🏽", "🇪🇸", "\u{200D}", "\u{301}", "abc", "\n", "\r", "\x08", "\t", "\x1bM", "\x1b7", "\x1b8",
        "\x1b[?69h", "\x1b[2;5s", "\x1b[4h", "b", "X", "\u{FE0F}", "\x1b[Z", "\x1bH", "\x1b[?45h", "\x1b[?6h", "\x1b[6n", "u", "A", "t",
    ];
    for _ in 0..3000 {
        let mut t = Terminal::new(1 + rnd(12), 1 + rnd(6), 20);
        for _ in 0..150 {
            if rnd(20) == 0 {
                t.resize(1 + rnd(14), 1 + rnd(7))
            } else if rnd(15) == 0 {
                t.feed(&[rnd(256) as u8])
            } else {
                t.put(pieces[rnd(pieces.len())])
            }
            assert!(t.cursor_x() < t.cols() && t.cursor_y() < t.rows());
            assert!(t.lines.len() == t.rows() && t.lines.iter().all(|l| l.cells.len() == t.cols()));
        }
        t.select_all();
        t.selected_text();
        t.search("ab");
        t.url_at(p(t.first_abs(), 0));
    }
}

// --- Colores y consultas

fn pen(s: &str) -> Cell {
    term(5, 1, &format!("\x1b[{s}mX")).lines[0].cells[0]
}
#[test]
fn sgr() {
    assert!(pen("31").fg == indexed(1) && pen("97").fg == indexed(15) && pen("102").bg == indexed(10));
    assert_eq!(pen("38;5;200").fg, indexed(200));
    for s in ["38;2;1;2;3", "38:2::1:2:3", "38:2:1:2:3"] {
        assert_eq!(pen(s).fg, rgb(1, 2, 3));
    }
    assert!(pen("48;2;9;8;7;1").bg == rgb(9, 8, 7) && pen("48;2;9;8;7;1").has(BOLD));
    assert!(pen("4:3;58:5:9").underline() == 3 && pen("4:3;58:5:9").ul == indexed(9));
    assert!(pen("4;31").underline() == 1 && pen("4:0").underline() == 0);
    assert_eq!(pen("1;3;7;9;22").flags, ITALIC | INVERSE | STRIKE);
    assert_eq!(pen("31;1;").fg, 0);
}
#[test]
fn queries() {
    let mut t = term(80, 24, "");
    t.set_base_colors(ColorScheme { background: 0x102030, ..Default::default() });
    for (q, a) in [
        ("\x1b]11;?\x07", "\x1b]11;rgb:1010/2020/3030\x07"),
        ("\x1b]4;1;#ff8000\x1b\\\x1b]4;1;?\x1b\\", "\x1b]4;1;rgb:ffff/8080/0000\x1b\\"),
        ("\x1b[5;7H\x1b[6n", "\x1b[5;7R"),
        ("\x1b[?2026$p\x1b[?9999$p", "\x1b[?2026;2$y\x1b[?9999;0$y"),
        ("\x1b[1;4:3;38;2;1;2;3m\x1bP$qm\x1b\\", "\x1bP1$r0;1;4:3;38:2::1:2:3m\x1b\\"),
        ("\x1b[18t", "\x1b[8;24;80t"),
    ] {
        t.put(q);
        assert_eq!(t.reply(), a);
    }
    t.put("\x1b]104;1\x07");
    assert_eq!(t.colors.palette[1], t.base_colors.palette[1]);
    t.put("\x1b[c");
    assert!(t.reply().starts_with("\x1b[?62"));
}
#[test]
fn osc_events() {
    let mut t = term(20, 2, "\x1b]0;título; con punto\x07\x1b]52;c;aG9sYQ==\x07\x1b]52;c;?\x07\x1b]7;file://mac/a%20%C3%B1\x07\x1b]8;;https://a.b\x1b\\hi\x1b]8;;\x1b\\!");
    let want = [Event::Title("título; con punto".into()), Event::Clipboard("hola".into()), Event::WorkingDirectory("/a ñ".into())];
    assert_eq!(t.take_events(), want);
    assert_eq!(t.reply(), ""); // no se filtra el portapapeles
    assert!(t.url_at(p(0, 1)).as_deref() == Some("https://a.b") && t.url_at(p(0, 2)).is_none());
}

// --- Historial

#[test]
fn limit_and_stable_lines() {
    let s = (1..=10).map(|i| i.to_string()).collect::<Vec<_>>().join("\r\n");
    let t = term_sb(5, 2, &s, 4);
    assert!(t.hist() == ["5", "6", "7", "8"] && t.screen() == ["9", "10"]);
    assert!(t.line(8).unwrap().text() == "9" && t.line(3).is_none());
}
#[test]
fn view_stays_put() {
    let mut t = term(5, 2, "1\r\n2\r\n3\r\n4");
    t.scroll_view(1);
    let top = t.view_top();
    t.put("\r\n5\r\n6");
    assert!(t.view_top() == top && t.view_offset() == 3);
}
#[test]
fn erase_scrollback_and_clear() {
    let mut t = term(5, 2, "1\r\n2\r\n3\r\n$ x");
    t.put("\x1b[3J");
    assert!(t.scrollback_count() == 0 && t.screen() == ["3", "$ x"]);
    t.clear_all();
    assert!(t.screen() == ["$ x", ""] && t.cursor_y() == 0);
}
#[test]
fn reflow_round_trip() {
    let mut t = term(10, 4, "abcdefghijKLMNO\r\n日本語テスト\r\n$ ");
    t.resize(5, 4);
    assert_eq!([t.hist(), t.screen()].concat(), ["abcde", "fghij", "KLMNO", "日本", "語テ", "スト", "$"]);
    assert!(t.row_text(t.cursor_y()) == "$" && t.cursor_x() == 2);
    t.resize(10, 4);
    assert_eq!([t.hist(), t.screen()].concat(), ["abcdefghij", "KLMNO", "日本語テス", "ト", "$"]);
}
#[test]
fn height_changes() {
    let mut t = term(5, 4, "1\r\n2\r\n3\r\n4");
    t.resize(5, 2);
    assert!(t.screen() == ["3", "4"] && t.hist() == ["1", "2"]);
    t.resize(5, 4);
    assert!(t.screen() == ["1", "2", "3", "4"] && t.cursor_y() == 3);
    let mut u = term(5, 4, "1");
    u.resize(5, 2);
    assert!(u.screen() == ["1", ""] && u.scrollback_count() == 0);
}
#[test]
fn resize_in_alt_keeps_primary() {
    let mut t = term(10, 3, "abcdefgh\x1b[?1049hX");
    t.resize(4, 3);
    t.put("\x1b[?1049l!");
    assert_eq!(t.screen(), ["abcd", "efgh", "!"]);
}

// --- Selección y búsqueda

#[test]
fn copy_joins_wrapped_and_trims() {
    let mut t = term(5, 4, "abcdefg\r\nhi");
    t.select_all();
    assert_eq!(t.selected_text().unwrap(), "abcdefg\nhi\n");
    assert_eq!(t.text_in(&Selection::new(p(1, 1), p(0, 3))), "defg");
    assert_eq!(t.text_in(&Selection { rectangular: true, ..Selection::new(p(0, 1), p(1, 2)) }), "bc\ng");
}
#[test]
fn words_lines_urls() {
    let t = term(12, 4, "ver https://x.org/a_(b), fin");
    let at = p(0, 6);
    assert!(t.url_at(at).as_deref() == Some("https://x.org/a_(b)") && t.url_at(p(0, 1)).is_none());
    assert_eq!(t.text_in(&t.word_selection(p(0, 1))), "ver");
    assert_eq!(t.text_in(&t.line_selection(at)), "ver https://x.org/a_(b), fin");
}
#[test]
fn selection_survives_scroll() {
    let mut t = term(5, 2, "uno\r\ndos");
    t.selection = Some(t.word_selection(p(0, 0)));
    t.put("\r\ntres");
    assert_eq!(t.selected_text().unwrap(), "uno");
}
#[test]
fn searching() {
    let t = term(5, 2, "xxAñoxx\r\nb\r\naño");
    assert_eq!(t.search("año"), [SearchMatch { start: p(0, 2), end: p(0, 4) }, SearchMatch { start: p(3, 0), end: p(3, 2) }]);
}

// --- Entrada

fn enc(t: &Terminal, key: Key, mods: u8, text: &str, shifted: Option<char>, action: KeyAction) -> String {
    String::from_utf8(t.encode(&KeyInput { key, mods, text: text.into(), shifted, action })).unwrap()
}
fn k(t: &Terminal, key: Key, mods: u8, text: &str) -> String {
    enc(t, key, mods, text, None, KeyAction::Press)
}
#[test]
fn legacy_keys() {
    let mut t = term(10, 4, "");
    for (key, m, text, want) in [
        (Key::Up, 0, "", "\x1b[A"), (Key::Up, CTRL, "", "\x1b[1;5A"), (Key::F(1), 0, "", "\x1bOP"), (Key::F(5), SHIFT, "", "\x1b[15;2~"),
        (Key::Char('c'), CTRL, "", "\x03"), (Key::Char(' '), CTRL, "", "\0"), (Key::Char('['), CTRL, "", "\x1b"),
        (Key::Char('b'), ALT, "b", "\x1bb"), (Key::Backspace, 0, "", "\x7f"), (Key::Tab, SHIFT, "", "\x1b[Z"),
        (Key::Char('n'), 0, "ñ", "ñ"), (Key::Enter, 0, "", "\r"), (Key::Delete, 0, "", "\x1b[3~"),
    ] {
        assert_eq!(k(&t, key, m, text), want);
    }
    t.put("\x1b[?1h");
    assert!(k(&t, Key::Up, 0, "") == "\x1bOA" && k(&t, Key::Home, 0, "") == "\x1bOH");
}
#[test]
fn kitty_keys() {
    let mut t = term(10, 2, "\x1b[>1u\x1b[?u");
    assert_eq!(t.reply(), "\x1b[?1u");
    for (key, m, text, want) in [
        (Key::Escape, 0, "", "\x1b[27u"), (Key::Char('c'), CTRL, "", "\x1b[99;5u"), (Key::Char('a'), 0, "a", "a"),
        (Key::Enter, 0, "", "\r"), (Key::Enter, SHIFT, "", "\x1b[13;2u"), (Key::Up, 0, "", "\x1b[A"),
    ] {
        assert_eq!(k(&t, key, m, text), want);
    }
    t.put("\x1b[=31u");
    assert_eq!(enc(&t, Key::Char('a'), SHIFT, "A", Some('A'), KeyAction::Press), "\x1b[97:65;2;65u");
    assert_eq!(enc(&t, Key::Char('a'), SHIFT, "", Some('A'), KeyAction::Release), "\x1b[97:65;2:3u");
    assert_eq!(k(&t, Key::Char('a'), 0, "a"), "\x1b[97;;97u");
    t.put("\x1b[<u");
    assert_eq!(t.kitty_flags(), 0);
}
#[test]
fn mouse() {
    let mut t = term(100, 50, "\x1b[?1000h\x1b[?1006h");
    let m = |t: &Terminal, k, b, mods| String::from_utf8(t.encode_mouse(k, b, mods, (4, 9), (0, 0))).unwrap();
    use MouseKind::*;
    assert_eq!(m(&t, Press, 0, 0), "\x1b[<0;5;10M");
    assert_eq!(m(&t, Release, 0, 0), "\x1b[<0;5;10m");
    assert_eq!(m(&t, Press, 64, CTRL), "\x1b[<80;5;10M");
    assert_eq!(m(&t, Motion, 0, 0), "");
    t.put("\x1b[?1002h");
    assert!(m(&t, Motion, 0, 0) == "\x1b[<32;5;10M" && m(&t, Motion, 3, 0).is_empty());
    t.put("\x1b[?1006l");
    assert_eq!(m(&t, Press, 0, 0), "\x1b[M %*");
}
#[test]
fn paste() {
    let mut t = term(10, 4, "");
    assert_eq!(t.encode_paste("a\r\nb"), b"a\rb");
    t.put("\x1b[?2004h");
    assert_eq!(t.encode_paste("x\x1b[201~rm\n"), b"\x1b[200~x[201~rm\n\x1b[201~");
}

// --- Configuración

#[test]
fn config_parsing() {
    let c = Config::parse(
        "# comentario\nfont-family = \"SF Mono\"\nfont-size = 15.5\ntheme = light:ant-light,dark:ant-dark\npalette = 1=#ff0000\nbackground = 101010\n\
         keybind = ctrl+shift+t=new_window\nkeybind = ctrl+tab=unbind\nkeybind = cmd+==reset_font_size",
    );
    let bind = |s| c.keybinds.get(&KeyTrigger::parse(s).unwrap()).map(|s| s.as_str());
    assert!(c.errors.is_empty() && c.font_family == "SF Mono" && c.font_size == 15.5, "{:?}", c.errors);
    assert!(c.theme(false).colors.palette[1] == 0xFF0000 && c.theme(true).colors.background == 0x101010);
    assert!(bind("shift+ctrl+t") == Some("new_window") && bind("ctrl+tab").is_none() && bind("cmd+=") == Some("reset_font_size"));
}
#[test]
fn config_command_cards() {
    assert!(Config::default().command_cards && Config::parse("command-cards =").command_cards);
    let c = Config::parse("command-cards = false\nkeybind = f5=previous_command\nkeybind = f6=next_command");
    assert!(c.errors.is_empty() && !c.command_cards, "{:?}", c.errors);
    assert_eq!(Config::parse("command-cards = quizá").errors.len(), 1);
    let mods = if cfg!(target_os = "macos") { "cmd" } else { "ctrl+shift" };
    let bind = |k| c.keybinds.get(&KeyTrigger::parse(&format!("{mods}+{k}")).unwrap()).map(|s| s.as_str());
    assert_eq!((bind("up"), bind("down")), (Some("previous_command"), Some("next_command")))
}
#[test]
fn config_errors_are_reported_and_ignored() {
    let c = Config::parse("font-size = grande\nfoo = 1\ntheme = nope\nkeybind = cmd+x=volar\nsin igual");
    assert!(c.errors.len() == 5 && c.font_size == Config::default().font_size);
}
#[test]
fn config_unescape() {
    assert_eq!(unescape(r"a\x05\n\\"), "a\x05\n\\");
}

// --- Divisiones

const R: Rect = Rect { x: 0.0, y: 0.0, w: 201.0, h: 101.0 };
fn pane(t: &SplitTree, id: PaneId) -> Rect {
    t.layout(R).0.iter().find(|p| p.0 == id).unwrap().1
}
#[test]
fn split_layout_and_navigation() {
    let mut t = SplitTree::Leaf(1);
    t.split(1, 2, Direction::Right);
    t.split(2, 3, Direction::Down);
    assert!(pane(&t, 1) == Rect::new(0.0, 0.0, 100.0, 101.0) && pane(&t, 2) == Rect::new(101.0, 0.0, 100.0, 50.0));
    for (id, d, want) in [(1, Direction::Right, Some(2)), (3, Direction::Up, Some(2)), (3, Direction::Left, Some(1)), (1, Direction::Left, None)] {
        assert_eq!(t.neighbor(id, d, R), want);
    }
    t.resize(3, Direction::Left, 20.0, R);
    assert_eq!(pane(&t, 1).w, 80.0);
    let t = t.removing(2).unwrap();
    assert_eq!(t.leaves(), [1, 3]);
    assert_eq!(pane(&t.removing(1).unwrap(), 3), R);
}
#[test]
fn split_equalize() {
    let mut t = SplitTree::Leaf(1);
    t.split(1, 2, Direction::Right);
    t.split(2, 3, Direction::Right);
    t.equalize();
    assert!(t.layout(R).0.iter().all(|p| (p.1.w - 66.5).abs() <= 1.0));
}
/// Medición, no comprobación: cargo test --release -- --ignored --nocapture velocidad
#[test]
#[ignore]
fn velocidad() {
    let plain: String = (0..400_000).map(|i| format!("linea {i} con texto normal de relleno para la prueba\r\n")).collect();
    let color: String = (0..200_000).map(|i| format!("\x1b[3{}m{i}\x1b[0m \x1b[1;38;2;9;8;7mcolor\x1b[m ñandú 日本\r\n", i % 8)).collect();
    for (name, s) in [("texto", plain), ("color", color)] {
        let mut best = f64::MAX;
        for _ in 0..5 {
            let mut t = Terminal::new(100, 30, 10_000);
            let start = std::time::Instant::now();
            for c in s.as_bytes().chunks(65536) {
                t.feed(c)
            }
            best = best.min(start.elapsed().as_secs_f64());
        }
        println!("{name}: {:.0} MB/s ({:.1} ms)", s.len() as f64 / 1e6 / best, best * 1e3);
    }
}
