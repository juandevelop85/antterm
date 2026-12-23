use crate::terminal::{MouseFormat, MouseMode, Terminal};

pub const SHIFT: u8 = 1;
pub const ALT: u8 = 2;
pub const CTRL: u8 = 4;
/// ⌘ en macOS, Super en Linux.
pub const CMD: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Enter, Tab, Backspace, Escape, Up, Down, Left, Right, Home, End, PageUp, PageDown, Insert, Delete,
    F(u8),
    /// Tecla de texto: escalar sin modificadores.
    Char(char),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Press = 1,
    Repeat = 2,
    Release = 3,
}
#[derive(Clone, Debug)]
pub struct KeyInput {
    pub key: Key,
    pub mods: u8,
    pub text: String,
    pub shifted: Option<char>,
    pub action: KeyAction,
}
impl KeyInput {
    pub fn new(key: Key, mods: u8) -> Self {
        KeyInput { key, mods, text: String::new(), shifted: None, action: KeyAction::Press }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Press,
    Release,
    Motion,
}

/// Letra final o número `~` de una tecla de función.
fn function(key: Key) -> Option<(u32, char)> {
    Some(match key {
        Key::Up => (1, 'A'),
        Key::Down => (1, 'B'),
        Key::Right => (1, 'C'),
        Key::Left => (1, 'D'),
        Key::Home => (1, 'H'),
        Key::End => (1, 'F'),
        Key::Insert => (2, '~'),
        Key::Delete => (3, '~'),
        Key::PageUp => (5, '~'),
        Key::PageDown => (6, '~'),
        Key::F(n @ 1..=4) => (1, ['P', 'Q', 'R', 'S'][n as usize - 1]),
        Key::F(n @ 5..=20) => ([15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34][n as usize - 5], '~'),
        _ => return None,
    })
}

fn control(c: char) -> Option<char> {
    let cp = c as u32;
    let v = match cp {
        0x61..=0x7A => cp - 0x60,
        0x40..=0x5F => cp - 0x40,
        0x20 | 0x32 => 0,
        0x33..=0x37 => cp - 0x33 + 0x1B,
        0x38 | 0x3F => 0x7F,
        0x2F | 0x2D => 0x1F,
        _ => return None,
    };
    char::from_u32(v)
}

impl Terminal {
    pub fn encode(&self, k: &KeyInput) -> Vec<u8> {
        if self.kitty_flags() != 0 {
            self.kitty(k)
        } else if k.action == KeyAction::Release {
            String::new()
        } else {
            self.legacy(k)
        }
        .into_bytes()
    }

    fn legacy(&self, k: &KeyInput) -> String {
        let alt = if k.mods & ALT != 0 { "\x1b" } else { "" };
        let m = 1 + (k.mods & 7);
        if let Some((num, end)) = function(k.key) {
            return if m > 1 {
                format!("\x1b[{num};{m}{end}")
            } else if end == '~' {
                format!("\x1b[{num}~")
            } else if matches!(k.key, Key::F(_)) || self.modes.app_cursor {
                format!("\x1bO{end}")
            } else {
                format!("\x1b[{end}")
            };
        }
        match k.key {
            Key::Enter => format!("{alt}\r"),
            Key::Tab if k.mods & SHIFT != 0 => "\x1b[Z".into(),
            Key::Tab => format!("{alt}\t"),
            Key::Backspace => format!("{alt}{}", if k.mods & CTRL != 0 { '\x08' } else { '\x7f' }),
            Key::Escape => format!("{alt}\x1b"),
            Key::Char(base) => {
                if k.mods & CMD != 0 {
                    return String::new();
                }
                if k.mods & CTRL != 0 {
                    if let Some(c) = control(k.shifted.unwrap_or(base)).or(control(base)) {
                        return format!("{alt}{c}");
                    }
                }
                if k.text.is_empty() { String::new() } else { format!("{alt}{}", k.text) }
            }
            _ => String::new(),
        }
    }

    /// https://sw.kovidgoyal.net/kitty/keyboard-protocol/
    fn kitty(&self, k: &KeyInput) -> String {
        let flags = self.kitty_flags();
        let (events, all, release) = (flags & 2 != 0, flags & 8 != 0, k.action == KeyAction::Release);
        if release && !events {
            return String::new();
        }
        let m = 1 + (k.mods & 15);
        let event = if events && k.action != KeyAction::Press { format!(":{}", k.action as u8) } else { String::new() };
        let field = if m > 1 || !event.is_empty() { format!(";{m}{event}") } else { String::new() };

        if let Some((num, end)) = function(k.key) {
            return if k.key == Key::F(3) {
                format!("\x1b[13{field}~")
            } else if end == '~' {
                format!("\x1b[{num}{field}~")
            } else if field.is_empty() {
                format!("\x1b[{end}")
            } else {
                format!("\x1b[1{field}{end}")
            };
        }
        let code = match k.key {
            Key::Escape => 27,
            Key::Enter | Key::Tab | Key::Backspace => {
                let (code, raw) = match k.key {
                    Key::Enter => (13, "\r"),
                    Key::Tab => (9, "\t"),
                    _ => (127, "\x7f"),
                };
                if !all && m == 1 {
                    return if release { "" } else { raw }.into();
                }
                code
            }
            Key::Char(base) => {
                if !all && k.mods & !SHIFT == 0 {
                    return if release { String::new() } else { k.text.clone() };
                }
                base as u32
            }
            _ => return String::new(),
        };
        let mut out = format!("\x1b[{code}");
        if let Some(s) = k.shifted.filter(|s| flags & 4 != 0 && k.mods & SHIFT != 0 && *s as u32 != code) {
            out += &format!(":{}", s as u32)
        }
        if all && flags & 16 != 0 && !release && !k.text.is_empty() && k.text.chars().all(|c| c >= ' ' && c != '\x7f') {
            let cps: Vec<String> = k.text.chars().map(|c| (c as u32).to_string()).collect();
            return format!("{out}{};{}u", if field.is_empty() { ";" } else { &field }, cps.join(":"));
        }
        format!("{out}{field}u")
    }

    /// button: 0 izq., 1 central, 2 der., 3 ninguno, 64/65 rueda. Coordenadas base 0.
    pub fn encode_mouse(&self, kind: MouseKind, button: u32, mods: u8, cell: (usize, usize), px: (usize, usize)) -> Vec<u8> {
        let motion = kind == MouseKind::Motion;
        let ignore = match self.modes.mouse {
            MouseMode::Off => true,
            MouseMode::X10 => kind != MouseKind::Press || button > 2,
            MouseMode::Normal => motion,
            MouseMode::Button => motion && button == 3,
            MouseMode::Any => false,
        };
        if ignore {
            return Vec::new();
        }
        let mut b = button;
        if self.modes.mouse != MouseMode::X10 {
            b += (mods & (SHIFT | ALT | CTRL)) as u32 * 4
        }
        if motion {
            b += 32
        }
        let (cx, cy) = (cell.0.min(self.cols - 1) + 1, cell.1.min(self.rows - 1) + 1);
        let end = if kind == MouseKind::Release { 'm' } else { 'M' };
        match self.modes.mouse_format {
            MouseFormat::Sgr => return format!("\x1b[<{b};{cx};{cy}{end}").into_bytes(),
            MouseFormat::SgrPixels => return format!("\x1b[<{b};{};{}{end}", px.0 + 1, px.1 + 1).into_bytes(),
            _ => {}
        }
        if kind == MouseKind::Release {
            b |= 3
        }
        match self.modes.mouse_format {
            MouseFormat::Urxvt => format!("\x1b[{};{cx};{cy}M", b + 32).into_bytes(),
            MouseFormat::Utf8 => {
                let mut s = String::from("\x1b[M");
                s.extend([b as usize, cx, cy].map(|v| char::from_u32((v as u32 + 32).min(2047)).unwrap_or(' ')));
                s.into_bytes()
            }
            _ if cx <= 223 && cy <= 223 => vec![0x1B, b'[', b'M', (b + 32) as u8, (cx + 32) as u8, (cy + 32) as u8],
            _ => Vec::new(),
        }
    }

    /// Prepara texto pegado. Quita controles que podrían escapar del pegado delimitado.
    pub fn encode_paste(&self, text: &str) -> Vec<u8> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let safe: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
        if self.modes.bracketed_paste {
            format!("\x1b[200~{safe}\x1b[201~").into_bytes()
        } else {
            safe.replace('\n', "\r").into_bytes()
        }
    }
}
