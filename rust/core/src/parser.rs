use crate::cell::*;
use crate::terminal::*;

/// Máquina de estados basada en el analizador VT500 de Paul Williams (vt100.net), con UTF-8.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParserState {
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIgnore,
    Osc,
    Dcs,
    IgnoreString,
}
use ParserState::*;

const MAX_STRING: usize = 1 << 20;

impl Terminal {
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut i = 0;
        while i < bytes.len() {
            if self.state == Ground {
                if self.utf8_need == 0 {
                    let n = bytes[i..].iter().position(|b| b.wrapping_sub(0x20) >= 0x5F).unwrap_or(bytes.len() - i);
                    if n > 0 {
                        self.print_ascii(&bytes[i..i + n]);
                        i += n;
                        continue;
                    }
                }
                self.ground(bytes[i])
            } else {
                self.step(bytes[i])
            }
            i += 1
        }
        self.settle_view()
    }

    fn ground(&mut self, b: u8) {
        if self.utf8_need > 0 {
            let ok = b >= self.utf8_low && b <= self.utf8_high;
            (self.utf8_low, self.utf8_high) = (0x80, 0xBF);
            if ok {
                self.utf8_acc = self.utf8_acc << 6 | (b & 0x3F) as u32;
                self.utf8_need -= 1;
                if self.utf8_need == 0 {
                    self.print_scalar(self.utf8_acc)
                }
                return;
            }
            // Secuencia truncada: un U+FFFD y se reinterpreta el byte.
            self.utf8_need = 0;
            self.print_scalar(0xFFFD);
            if (0x20..0x7F).contains(&b) {
                self.print_scalar(b as u32);
                return;
            }
        }
        match b {
            0x1B => self.begin_escape(),
            0..=0x1F => self.execute(b),
            0x7F => {}
            0xC2..=0xDF => (self.utf8_need, self.utf8_acc) = (1, (b & 0x1F) as u32),
            0xE0..=0xEF => {
                (self.utf8_need, self.utf8_acc) = (2, (b & 0x0F) as u32);
                match b {
                    0xE0 => self.utf8_low = 0xA0,
                    0xED => self.utf8_high = 0x9F,
                    _ => {}
                }
            }
            0xF0..=0xF4 => {
                (self.utf8_need, self.utf8_acc) = (3, (b & 0x07) as u32);
                match b {
                    0xF0 => self.utf8_low = 0x90,
                    0xF4 => self.utf8_high = 0x8F,
                    _ => {}
                }
            }
            _ => self.print_scalar(0xFFFD),
        }
    }

    fn begin_escape(&mut self) {
        self.state = Escape;
        self.intermediate = 0;
        self.prefix = 0
    }
    fn begin_string(&mut self, s: ParserState) {
        self.state = s;
        self.string.clear();
        (self.string_overflow, self.string_dropped) = (false, false)
    }

    fn step(&mut self, b: u8) {
        // CAN, SUB y ESC funcionan desde cualquier estado.
        if b == 0x18 || b == 0x1A {
            self.state = Ground;
            return;
        }
        if b == 0x1B {
            match self.state {
                Osc => self.dispatch_osc("\x1b\\"),
                Dcs => self.dispatch_dcs(),
                _ => {}
            }
            self.begin_escape();
            return;
        }
        match self.state {
            Ground => self.ground(b),
            Escape | EscapeIntermediate => {
                if b < 0x20 {
                    return self.execute(b);
                }
                if b < 0x30 {
                    self.intermediate = b;
                    self.state = EscapeIntermediate;
                    return;
                }
                if b == 0x7F {
                    return;
                }
                let first = self.state == Escape;
                self.state = Ground;
                if first {
                    match b {
                        b'[' => {
                            self.state = CsiEntry;
                            (self.param_count, self.param_is_sub, self.prefix, self.intermediate) = (0, 0, 0, 0);
                            return;
                        }
                        b']' => return self.begin_string(Osc),
                        b'P' => return self.begin_string(Dcs),
                        b'X' | b'^' | b'_' => {
                            self.state = IgnoreString;
                            return;
                        }
                        _ => {}
                    }
                }
                self.dispatch_esc(b)
            }
            CsiEntry | CsiParam => match b {
                0..=0x1F => self.execute(b),
                b'0'..=b'9' => {
                    if self.param_count == 0 {
                        self.param_count = 1;
                        self.params[0] = -1
                    }
                    let p = &mut self.params[self.param_count - 1];
                    *p = ((*p).max(0) * 10 + (b - b'0') as i32).min(65535);
                    self.state = CsiParam
                }
                b':' | b';' => {
                    if self.param_count == 0 {
                        self.param_count = 1;
                        self.params[0] = -1
                    }
                    if self.param_count >= 32 {
                        self.state = CsiIgnore;
                        return;
                    }
                    if b == b':' {
                        self.param_is_sub |= 1 << self.param_count
                    }
                    self.params[self.param_count] = -1;
                    self.param_count += 1;
                    self.state = CsiParam
                }
                0x3C..=0x3F => {
                    if self.state == CsiEntry {
                        self.prefix = b;
                        self.state = CsiParam
                    } else {
                        self.state = CsiIgnore
                    }
                }
                0x20..=0x2F => self.intermediate = b,
                0x40..=0x7E => {
                    self.state = Ground;
                    self.dispatch_csi(b)
                }
                _ => {}
            },
            CsiIgnore => {
                if b < 0x20 {
                    self.execute(b)
                } else if (0x40..=0x7E).contains(&b) {
                    self.state = Ground
                }
            }
            Osc => {
                if b == 0x07 {
                    self.state = Ground;
                    self.dispatch_osc("\x07")
                } else if b >= 0x20 {
                    self.collect(b)
                } else {
                    self.string_dropped = true
                }
            }
            Dcs => self.collect(b),
            IgnoreString => {}
        }
    }
    fn collect(&mut self, b: u8) {
        if self.string.len() < MAX_STRING { self.string.push(b) } else { self.string_overflow = true }
    }

    fn execute(&mut self, b: u8) {
        match b {
            0x07 => self.emit(Event::Bell),
            0x08 => self.backspace(),
            0x09 => self.tab(1),
            0x0A..=0x0C => self.line_feed(),
            0x0D => self.carriage_return(),
            0x0E => self.shift_out = true,
            0x0F => self.shift_out = false,
            _ => {}
        }
    }

    fn dispatch_esc(&mut self, b: u8) {
        match (self.intermediate, b) {
            (b'(', _) => self.g0_special = b == b'0',
            (b')', _) => self.g1_special = b == b'0',
            (b'#', b'8') => {
                // DECALN
                (self.top, self.bottom, self.left, self.right) = (0, self.rows - 1, 0, self.cols - 1);
                self.touch(0);
                for l in &mut self.lines {
                    l.wrapped = false;
                    l.cells.fill(Cell { cp: 'E' as u32, ..Cell::default() })
                }
                self.cur = Cursor::default()
            }
            (0, b'7') => self.save_cursor(),
            (0, b'8') => self.restore_cursor(),
            (0, b'D') => {
                self.cur.pending_wrap = false;
                self.index()
            }
            (0, b'E') => {
                self.cur.pending_wrap = false;
                self.cur.x = self.left;
                self.index()
            }
            (0, b'H') => self.tabs[self.cur.x] = true,
            (0, b'M') => {
                self.cur.pending_wrap = false;
                self.reverse_index()
            }
            (0, b'c') => self.full_reset(),
            (0, b'=') => self.modes.app_keypad = true,
            (0, b'>') => self.modes.app_keypad = false,
            _ => {}
        }
    }

    /// Parámetro donde 0 u omitido significan 1.
    fn p1(&self, i: usize) -> usize {
        self.p0(i).max(1)
    }
    fn p0(&self, i: usize) -> usize {
        if i < self.param_count { self.params[i].max(0) as usize } else { 0 }
    }

    fn dispatch_csi(&mut self, b: u8) {
        if self.intermediate != 0 {
            match (self.prefix, self.intermediate, b) {
                (0, b' ', b'q') => {
                    let v = self.p0(0);
                    (self.cursor_shape, self.cursor_blink) = match v {
                        0 => (self.default_shape, self.default_blink),
                        1 | 2 => (CursorShape::Block, v == 1),
                        3 | 4 => (CursorShape::Underline, v == 3),
                        5 | 6 => (CursorShape::Bar, v == 5),
                        _ => return,
                    }
                }
                (0, b'!', b'p') => self.soft_reset(),
                (_, b'$', b'p') => self.report_mode(self.p0(0), self.prefix == b'?'),
                _ => {}
            }
            return;
        }
        match self.prefix {
            0 => {}
            b'?' => {
                match b {
                    b'h' | b'l' => {
                        for i in 0..self.param_count {
                            self.set_dec(self.params[i], b == b'h')
                        }
                    }
                    b'J' => self.erase_display(self.p0(0)),
                    b'K' => self.erase_line(self.p0(0)),
                    b'u' => self.respond(&format!("\x1b[?{}u", self.kitty_flags())),
                    b'n' if self.p0(0) == 6 => self.report_cursor("?"),
                    b'n' if self.p0(0) == 996 => self.report_color_scheme(),
                    _ => {}
                }
                return;
            }
            b'>' => {
                match b {
                    b'c' => self.respond("\x1b[>1;10;0c"),
                    b'q' => self.respond(&format!("\x1bP>|antTerm {}\x1b\\", crate::VERSION)),
                    b'u' => {
                        if self.kitty_stack.len() >= 32 {
                            self.kitty_stack.remove(0);
                        }
                        self.kitty_stack.push(self.p0(0) as u32 & 31)
                    }
                    _ => {}
                }
                return;
            }
            b'<' => {
                if b == b'u' {
                    let n = self.kitty_stack.len().saturating_sub(self.p1(0));
                    self.kitty_stack.truncate(n);
                    if n == 0 {
                        self.kitty_stack.push(0)
                    }
                }
                return;
            }
            b'=' => {
                if b == b'u' {
                    let (f, how) = (self.p0(0) as u32 & 31, self.p1(1));
                    let top = self.kitty_stack.last_mut().unwrap();
                    match how {
                        1 => *top = f,
                        2 => *top |= f,
                        3 => *top &= !f,
                        _ => {}
                    }
                }
                return;
            }
            _ => return,
        }
        let n = self.p1(0);
        match b {
            b'@' => self.insert_cells(n),
            b'A' | b'k' => self.move_up(n),
            b'B' | b'e' => self.move_down(n),
            b'C' | b'a' => self.move_right(n),
            b'D' | b'j' => self.move_left(n),
            b'E' => {
                self.move_down(n);
                self.carriage_return()
            }
            b'F' => {
                self.move_up(n);
                self.carriage_return()
            }
            b'G' | b'`' => self.move_to(Some(n - 1), None),
            b'H' | b'f' => self.move_to(Some(self.p1(1) - 1), Some(n - 1)),
            b'I' => self.tab(n),
            b'J' => self.erase_display(self.p0(0)),
            b'K' => self.erase_line(self.p0(0)),
            b'L' => self.insert_lines(n),
            b'M' => self.delete_lines(n),
            b'P' => self.delete_cells(n),
            b'S' => {
                self.cur.pending_wrap = false;
                self.scroll_up(n)
            }
            b'T' if self.param_count <= 1 => {
                self.cur.pending_wrap = false;
                self.scroll_down(n, self.top)
            }
            b'X' => self.erase_chars(n),
            b'Z' => self.back_tab(n),
            b'b' if self.last_printed != 0 => {
                for _ in 0..n.min(self.cols * self.rows) {
                    self.print_scalar(self.last_printed)
                }
            }
            b'c' if self.p0(0) == 0 => self.respond("\x1b[?62;22;52c"),
            b'd' => self.move_to(None, Some(n - 1)),
            b'g' => match self.p0(0) {
                0 => self.tabs[self.cur.x] = false,
                3 => self.tabs.fill(false),
                _ => {}
            },
            b'h' | b'l' => {
                for i in 0..self.param_count {
                    match self.params[i] {
                        4 => self.modes.insert = b == b'h',
                        20 => self.modes.newline = b == b'h',
                        _ => {}
                    }
                }
            }
            b'm' => self.sgr(),
            b'n' if self.p0(0) == 5 => self.respond("\x1b[0n"),
            b'n' if self.p0(0) == 6 => self.report_cursor(""),
            b'r' => {
                let (t, e) = (n - 1, self.p0(1));
                let bt = if e == 0 { self.rows } else { e.min(self.rows) } - 1;
                if t < bt {
                    (self.top, self.bottom) = (t, bt);
                    self.move_to(Some(0), Some(0))
                }
            }
            b's' if self.modes.lr_margins => {
                let (l, e) = (n - 1, self.p0(1));
                let r = if e == 0 { self.cols } else { e.min(self.cols) } - 1;
                if l < r {
                    (self.left, self.right) = (l, r);
                    self.move_to(Some(0), Some(0))
                }
            }
            b's' => self.save_cursor(),
            b'u' => self.restore_cursor(),
            b't' => self.window_op(),
            _ => {}
        }
    }

    fn report_cursor(&mut self, mark: &str) {
        let o = self.modes.origin;
        let y = (self.cur.y + 1).saturating_sub(if o { self.top } else { 0 });
        let x = (self.cur.x + 1).saturating_sub(if o { self.left } else { 0 });
        self.respond(&format!("\x1b[{mark}{y};{x}R"))
    }
    pub fn report_color_scheme(&mut self) {
        let light = luminance(self.colors.background) > 0.5;
        self.respond(&format!("\x1b[?997;{}n", if light { 2 } else { 1 }))
    }
    fn window_op(&mut self) {
        let (w, h) = self.cell_pixels;
        match self.p0(0) {
            14 => self.respond(&format!("\x1b[4;{};{}t", self.rows * h, self.cols * w)),
            16 => self.respond(&format!("\x1b[6;{h};{w}t")),
            18 => self.respond(&format!("\x1b[8;{};{}t", self.rows, self.cols)),
            22 if self.title_stack.len() < 32 => self.title_stack.push(self.title.clone()),
            23 => {
                if let Some(t) = self.title_stack.pop() {
                    self.title = t.clone();
                    self.emit(Event::Title(t))
                }
            }
            _ => {}
        }
    }

    // --- SGR

    fn sgr(&mut self) {
        if self.param_count == 0 {
            return self.reset_pen();
        }
        let mut i = 0;
        while i < self.param_count {
            let v = self.p0(i) as u32;
            let mut next = i + 1;
            while next < self.param_count && self.param_is_sub & 1 << next != 0 {
                next += 1 // subparámetros de este atributo
            }
            let pen = &mut self.pen;
            match v {
                0 => self.reset_pen(),
                1 => pen.flags |= BOLD,
                2 => pen.flags |= FAINT,
                3 => pen.flags |= ITALIC,
                4 => {
                    let style = if next > i + 1 { self.params[i + 1].clamp(0, 5) } else { 1 };
                    self.pen.set_underline(style as u16)
                }
                5 | 6 => pen.flags |= BLINK,
                7 => pen.flags |= INVERSE,
                8 => pen.flags |= INVISIBLE,
                9 => pen.flags |= STRIKE,
                21 => pen.set_underline(2),
                22 => pen.flags &= !(BOLD | FAINT),
                23 => pen.flags &= !ITALIC,
                24 => pen.set_underline(0),
                25 => pen.flags &= !BLINK,
                27 => pen.flags &= !INVERSE,
                28 => pen.flags &= !INVISIBLE,
                29 => pen.flags &= !STRIKE,
                30..=37 => pen.fg = indexed(v - 30),
                39 => pen.fg = 0,
                40..=47 => pen.bg = indexed(v - 40),
                49 => pen.bg = 0,
                53 => pen.flags |= OVERLINE,
                55 => pen.flags &= !OVERLINE,
                59 => pen.ul = 0,
                90..=97 => pen.fg = indexed(v - 90 + 8),
                100..=107 => pen.bg = indexed(v - 100 + 8),
                38 | 48 | 58 => {
                    let p = |k: usize| self.p0(k) as u32;
                    let mut color = None;
                    if next > i + 1 {
                        let (a, n) = (i + 1, next - i - 1);
                        if p(a) == 5 && n >= 2 {
                            color = Some(indexed(p(a + 1)))
                        } else if p(a) == 2 && n >= 4 {
                            // 2:r:g:b o 2:espacio:r:g:b
                            let o = if n >= 5 { a + 2 } else { a + 1 };
                            color = Some(rgb(p(o), p(o + 1), p(o + 2)))
                        }
                    } else if p(i + 1) == 5 && i + 2 < self.param_count {
                        // Forma con punto y coma: 38;5;n o 38;2;r;g;b
                        color = Some(indexed(p(i + 2)));
                        next = i + 3
                    } else if p(i + 1) == 2 && i + 4 < self.param_count {
                        color = Some(rgb(p(i + 2), p(i + 3), p(i + 4)));
                        next = i + 5
                    } else {
                        next = self.param_count
                    }
                    if let Some(c) = color {
                        match v {
                            38 => self.pen.fg = c,
                            48 => self.pen.bg = c,
                            _ => self.pen.ul = c,
                        }
                    }
                }
                _ => {}
            }
            i = next
        }
    }
    fn reset_pen(&mut self) {
        self.pen = Cell { link: self.pen.link, ..Cell::default() }
    }

    // --- Modos

    fn set_dec(&mut self, m: i32, on: bool) {
        let format = |f| if on { f } else { MouseFormat::Legacy };
        let mouse = |m| if on { m } else { MouseMode::Off };
        match m {
            1 => self.modes.app_cursor = on,
            5 => self.modes.reverse_video = on,
            6 => {
                self.modes.origin = on;
                self.move_to(Some(0), Some(0))
            }
            7 => self.modes.autowrap = on,
            9 => self.modes.mouse = mouse(MouseMode::X10),
            1000 => self.modes.mouse = mouse(MouseMode::Normal),
            1002 => self.modes.mouse = mouse(MouseMode::Button),
            1003 => self.modes.mouse = mouse(MouseMode::Any),
            12 => self.cursor_blink = on,
            25 => self.modes.cursor_visible = on,
            45 => self.modes.reverse_wrap = on,
            47 => self.switch_screen(on, false),
            66 => self.modes.app_keypad = on,
            69 => {
                self.modes.lr_margins = on;
                if !on {
                    (self.left, self.right) = (0, self.cols - 1)
                }
            }
            1004 => self.modes.focus_events = on,
            1005 => self.modes.mouse_format = format(MouseFormat::Utf8),
            1006 => self.modes.mouse_format = format(MouseFormat::Sgr),
            1007 => self.modes.alt_scroll = on,
            1015 => self.modes.mouse_format = format(MouseFormat::Urxvt),
            1016 => self.modes.mouse_format = format(MouseFormat::SgrPixels),
            1047 => {
                if !on && self.is_alt {
                    self.switch_screen(true, true)
                }
                self.switch_screen(on, false)
            }
            1048 => if on { self.save_cursor() } else { self.restore_cursor() },
            1049 => {
                if on {
                    if !self.is_alt {
                        self.save_cursor()
                    }
                    self.switch_screen(true, true)
                } else if self.is_alt {
                    self.switch_screen(false, false);
                    self.restore_cursor()
                }
            }
            2004 => {
                self.modes.bracketed_paste = on;
                if on { self.input_started() } else { self.input_stopped() }
            }
            2026 => self.set_sync(on),
            2031 => self.modes.color_scheme_reports = on,
            2048 => {
                self.modes.in_band_resize = on;
                if on {
                    self.report_size()
                }
            }
            _ => {}
        }
    }

    fn report_mode(&mut self, m: usize, dec: bool) {
        let o = &self.modes;
        let v = match (dec, m) {
            (false, 4) => o.insert,
            (false, 20) => o.newline,
            (true, 1) => o.app_cursor,
            (true, 5) => o.reverse_video,
            (true, 6) => o.origin,
            (true, 7) => o.autowrap,
            (true, 9) => o.mouse == MouseMode::X10,
            (true, 12) => self.cursor_blink,
            (true, 25) => o.cursor_visible,
            (true, 45) => o.reverse_wrap,
            (true, 47 | 1047 | 1049) => self.is_alt,
            (true, 66) => o.app_keypad,
            (true, 69) => o.lr_margins,
            (true, 1000) => o.mouse == MouseMode::Normal,
            (true, 1002) => o.mouse == MouseMode::Button,
            (true, 1003) => o.mouse == MouseMode::Any,
            (true, 1004) => o.focus_events,
            (true, 1005) => o.mouse_format == MouseFormat::Utf8,
            (true, 1006) => o.mouse_format == MouseFormat::Sgr,
            (true, 1007) => o.alt_scroll,
            (true, 1015) => o.mouse_format == MouseFormat::Urxvt,
            (true, 1016) => o.mouse_format == MouseFormat::SgrPixels,
            (true, 2004) => o.bracketed_paste,
            (true, 2026) => o.sync_output,
            (true, 2031) => o.color_scheme_reports,
            (true, 2048) => o.in_band_resize,
            _ => return self.respond(&format!("\x1b[{}{m};0$y", if dec { "?" } else { "" })),
        };
        self.respond(&format!("\x1b[{}{m};{}$y", if dec { "?" } else { "" }, if v { 1 } else { 2 }))
    }

    // --- OSC y DCS

    fn dispatch_osc(&mut self, end: &str) {
        if self.string_overflow {
            return;
        }
        let s = String::from_utf8_lossy(&std::mem::take(&mut self.string)).into_owned();
        let (code, arg) = s.split_once(';').unwrap_or((&s, ""));
        let Ok(code) = code.parse::<u32>() else { return };
        match code {
            0 | 2 => {
                self.title = arg.chars().take(1024).collect();
                self.emit(Event::Title(self.title.clone()))
            }
            4 => {
                let parts: Vec<&str> = arg.split(';').collect();
                for p in parts.chunks_exact(2) {
                    let Some(n) = p[0].parse::<usize>().ok().filter(|n| *n < 256) else { continue };
                    if p[1] == "?" {
                        self.respond(&format!("\x1b]4;{n};{}{end}", xcolor(self.colors.palette[n])))
                    } else if let Some(c) = parse_color(p[1]) {
                        self.colors.palette[n] = c
                    }
                }
            }
            7 => {
                if let Some(p) = arg.strip_prefix("file://").and_then(|r| r.find('/').map(|i| percent_decode(&r[i..]))) {
                    self.cards.directory.clone_from(&p);
                    self.emit(Event::WorkingDirectory(p))
                }
            }
            8 => {
                // OSC 8 ; params ; URI
                let Some((_, uri)) = arg.split_once(';') else { return };
                if uri.is_empty() {
                    self.pen.link = 0
                } else if let Some(id) = self.link_index.get(uri) {
                    self.pen.link = *id
                } else if self.links.len() < 65535 {
                    self.pen.link = self.links.len() as u16;
                    self.links.push(uri.into());
                    self.link_index.insert(uri.into(), self.pen.link);
                }
            }
            10..=12 => {
                for (which, v) in (code..=12).zip(arg.split(';')) {
                    if v == "?" {
                        let c = match which {
                            10 => self.colors.foreground,
                            11 => self.colors.background,
                            _ => self.colors.cursor.unwrap_or(self.colors.foreground),
                        };
                        self.respond(&format!("\x1b]{which};{}{end}", xcolor(c)))
                    } else if let Some(c) = parse_color(v) {
                        match which {
                            10 => self.colors.foreground = c,
                            11 => self.colors.background = c,
                            _ => self.colors.cursor = Some(c),
                        }
                        self.emit(Event::ColorsChanged)
                    }
                }
            }
            52 => {
                // Solo escritura: leer el portapapeles desde un programa se rechaza a propósito.
                let Some((_, data)) = arg.split_once(';') else { return };
                if let Some(d) = base64(data).filter(|_| data != "?") {
                    self.emit(Event::Clipboard(String::from_utf8_lossy(&d).into_owned()))
                }
            }
            104 => {
                if arg.is_empty() {
                    self.colors.palette = self.base_colors.palette.clone()
                }
                for n in arg.split(';').filter_map(|p| p.parse::<usize>().ok()).filter(|n| *n < 256) {
                    self.colors.palette[n] = self.base_colors.palette[n]
                }
            }
            110..=112 => {
                match code {
                    110 => self.colors.foreground = self.base_colors.foreground,
                    111 => self.colors.background = self.base_colors.background,
                    _ => self.colors.cursor = self.base_colors.cursor,
                }
                self.emit(Event::ColorsChanged)
            }
            133 => self.shell_mark(arg, self.string_dropped),
            _ => {}
        }
    }

    fn dispatch_dcs(&mut self) {
        if self.string_overflow {
            return;
        }
        let s = String::from_utf8_lossy(&std::mem::take(&mut self.string)).into_owned();
        if let Some(q) = s.strip_prefix("$q") {
            // DECRQSS
            let r = match q {
                "m" => format!("{}m", self.pen_sgr()),
                "r" => format!("{};{}r", self.top + 1, self.bottom + 1),
                "s" => format!("{};{}s", self.left + 1, self.right + 1),
                " q" => {
                    let base = match self.cursor_shape {
                        CursorShape::Block => 2,
                        CursorShape::Underline => 4,
                        CursorShape::Bar => 6,
                    };
                    format!("{} q", base - self.cursor_blink as u32)
                }
                _ => return self.respond("\x1bP0$r\x1b\\"),
            };
            self.respond(&format!("\x1bP1$r{r}\x1b\\"))
        } else if let Some(q) = s.strip_prefix("+q") {
            // XTGETTCAP
            for hex in q.split(';').filter(|h| !h.is_empty()) {
                let v = match hex.to_uppercase().as_str() {
                    "544E" => "xterm-256color",
                    "436F" => "256",
                    "524742" => "8/8/8",
                    _ => {
                        self.respond(&format!("\x1bP0+r{hex}\x1b\\"));
                        continue;
                    }
                };
                let enc: String = v.bytes().map(|b| format!("{b:02X}")).collect();
                self.respond(&format!("\x1bP1+r{hex}={enc}\x1b\\"))
            }
        }
    }
    fn pen_sgr(&self) -> String {
        let mut out = vec!["0".to_string()];
        for (f, n) in [(BOLD, 1), (FAINT, 2), (ITALIC, 3), (BLINK, 5), (INVERSE, 7), (INVISIBLE, 8), (STRIKE, 9), (OVERLINE, 53)] {
            if self.pen.has(f) {
                out.push(n.to_string())
            }
        }
        match self.pen.underline() {
            0 => {}
            1 => out.push("4".into()),
            u => out.push(format!("4:{u}")),
        }
        for (c, base) in [(self.pen.fg, 38), (self.pen.bg, 48), (self.pen.ul, 58)] {
            let i = c & 0xFF;
            match c >> 24 {
                1 if base == 58 || i > 15 => out.push(format!("{base}:5:{i}")),
                1 => out.push((if i < 8 { base - 8 + i } else { base + 52 + i - 8 }).to_string()),
                2 => out.push(format!("{base}:2::{}:{}:{i}", c >> 16 & 0xFF, c >> 8 & 0xFF)),
                _ => {}
            }
        }
        out.join(";")
    }
}

fn xcolor(c: u32) -> String {
    let (r, g, b) = (c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF);
    format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}")
}

pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|c| (*c as char).to_digit(16));
        if let (b'%', Some(h), Some(l)) = (b[i], hex(i + 1), hex(i + 2)) {
            out.push((h * 16 + l) as u8);
            i += 3
        } else {
            out.push(b[i]);
            i += 1
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8)
        }
    }
    Some(out)
}

pub fn luminance(c: u32) -> f64 {
    (0.2126 * (c >> 16 & 0xFF) as f64 + 0.7152 * (c >> 8 & 0xFF) as f64 + 0.0722 * (c & 0xFF) as f64) / 255.0
}

/// Acepta #rgb, #rrggbb, rrggbb y rgb:h/h/h (1 a 4 dígitos).
pub fn parse_color(text: &str) -> Option<u32> {
    let hex = |s: &str| if s.bytes().all(|b| b.is_ascii_hexdigit()) { u32::from_str_radix(s, 16).ok() } else { None };
    let s = text.trim();
    if let Some(rest) = s.strip_prefix("rgb:") {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() != 3 {
            return None;
        }
        let mut out = 0;
        for p in parts {
            if p.len() > 4 {
                return None;
            }
            out = out << 8 | hex(p)? * 255 / ((1 << (4 * p.len())) - 1)
        }
        return Some(out);
    }
    let s = s.strip_prefix('#').unwrap_or(s);
    let v = hex(s)?;
    match s.len() {
        6 => Some(v),
        3 => Some((v >> 8 & 15) * 0x110000 | (v >> 4 & 15) * 0x1100 | (v & 15) * 0x11),
        _ => None,
    }
}
