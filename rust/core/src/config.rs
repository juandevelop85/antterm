//! Configuración `clave = valor`, con nombres compatibles con Ghostty cuando el significado coincide.
use crate::input::{ALT, CMD, CTRL, SHIFT};
use crate::parser::parse_color;
use crate::session::home;
use crate::tabs::replace;
use crate::terminal::{ColorScheme, CursorShape};
use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyTrigger {
    pub mods: u8,
    pub key: String,
}
impl KeyTrigger {
    pub fn new(mods: u8, key: &str) -> Self {
        KeyTrigger { mods, key: key.into() }
    }
    /// "cmd+shift+d", "ctrl+tab", "cmd++"…
    pub fn parse(text: &str) -> Option<Self> {
        let s = text.trim().to_lowercase();
        let (head, key) = if s == "+" {
            ("", "+")
        } else if let Some(h) = s.strip_suffix("++") {
            (h, "+")
        } else {
            s.rsplit_once('+').unwrap_or(("", &s))
        };
        let mut mods = 0;
        for p in head.split('+').filter(|p| !p.is_empty()) {
            mods |= match p {
                "cmd" | "super" | "command" => CMD,
                "alt" | "opt" | "option" => ALT,
                "ctrl" | "control" => CTRL,
                "shift" => SHIFT,
                _ => return None,
            }
        }
        let key = match key {
            "arrow_up" => "up",
            "arrow_down" => "down",
            "arrow_left" => "left",
            "arrow_right" => "right",
            "return" => "enter",
            "esc" => "escape",
            "plus" => "+",
            "minus" => "-",
            "equal" => "=",
            "comma" => ",",
            "page_up" => "pageup",
            "page_down" => "pagedown",
            k => k,
        };
        const NAMED: [&str; 15] = [
            "up", "down", "left", "right", "enter", "tab", "escape", "backspace", "delete", "home", "end", "pageup", "pagedown", "insert", "space",
        ];
        let function = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=20).contains(&n));
        (key.chars().count() == 1 || NAMED.contains(&key) || function).then(|| Self::new(mods, key))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub colors: ColorScheme,
    pub selection_background: u32,
    pub selection_foreground: Option<u32>,
}

pub const THEMES: [&str; 3] = ["ant-contrast", "ant-dark", "ant-light"];

/// Paletas propias del proyecto.
#[rustfmt::skip]
pub fn builtin_theme(name: &str) -> Option<Theme> {
    let (bg, fg, cursor, sel, ansi): (u32, u32, u32, u32, [u32; 16]) = match name {
        "ant-dark" => (0x14171F, 0xD8DEE9, 0x8FB8FF, 0x33415C,
            [0x232834, 0xF07178, 0x9BD48A, 0xE9C46A, 0x7AA2F7, 0xC792EA, 0x6CCFD6, 0xC8D0DC,
             0x59637A, 0xFF8B92, 0xB5E8A5, 0xFFDC8A, 0x9BBBFF, 0xDDB0FA, 0x8FE6EC, 0xF2F5FA]),
        "ant-light" => (0xFAFAF7, 0x2B303B, 0x2F6FDE, 0xCFE0FF,
            [0x2B303B, 0xC2303B, 0x3B7D2A, 0x946800, 0x2F62C4, 0x8E3FB5, 0x167C85, 0x7A8290,
             0x5C6473, 0xD9434E, 0x4B9638, 0xAD7C0A, 0x3F78E0, 0xA655CE, 0x20939D, 0x9AA1AD]),
        "ant-contrast" => (0x000000, 0xFFFFFF, 0xFFFF00, 0x0050B0,
            [0x000000, 0xFF5555, 0x55FF55, 0xFFFF55, 0x6D9BFF, 0xFF77FF, 0x55FFFF, 0xDDDDDD,
             0x888888, 0xFF8888, 0x88FF88, 0xFFFF99, 0x99BBFF, 0xFFAAFF, 0x99FFFF, 0xFFFFFF]),
        _ => return None,
    };
    let mut colors = ColorScheme { foreground: fg, background: bg, cursor: Some(cursor), ..Default::default() };
    colors.palette[..16].copy_from_slice(&ansi);
    Some(Theme { colors, selection_background: sel, selection_foreground: None })
}

#[derive(Clone, Debug)]
pub struct Config {
    pub font_family: String,
    pub font_size: f64,
    pub theme_light: String,
    pub theme_dark: String,
    pub background: Option<u32>,
    pub foreground: Option<u32>,
    pub cursor_color: Option<u32>,
    pub selection_background: Option<u32>,
    pub selection_foreground: Option<u32>,
    pub palette: BTreeMap<usize, u32>,
    pub cursor_style: CursorShape,
    pub cursor_blink: bool,
    pub padding_x: f64,
    pub padding_y: f64,
    pub cell_height_adjust: f64,
    pub background_opacity: f64,
    pub unfocused_split_opacity: f64,
    pub scrollback_lines: usize,
    /// Solo macOS: false | true | left | right.
    pub option_as_alt: String,
    pub copy_on_select: bool,
    pub confirm_close: bool,
    pub paste_protection: bool,
    pub bold_is_bright: bool,
    /// auto: aparece al entrar en un repositorio | hidden: solo con el atajo.
    pub git_panel: String,
    pub git_panel_width: f64,
    pub git_pull_requests: bool,
    pub command_cards: bool,
    /// Barra de pestañas: top | left | right.
    pub tab_position: String,
    /// Ancho inicial de la barra vertical.
    pub tab_bar_width: f64,
    pub command: Option<String>,
    pub working_directory: Option<String>,
    pub window_cols: usize,
    pub window_rows: usize,
    pub keybinds: HashMap<KeyTrigger, String>,
    pub errors: Vec<String>,
}

const ACTIONS: &str = " new_window new_tab close_surface close_window close_tab next_tab previous_tab last_tab goto_tab \
new_split goto_split resize_split equalize_splits toggle_split_zoom copy_to_clipboard paste_from_clipboard \
select_all increase_font_size decrease_font_size reset_font_size clear_screen reset scroll_to_top \
scroll_to_bottom scroll_page_up scroll_page_down start_search navigate_search toggle_fullscreen \
toggle_git_panel rename_tab toggle_tab_pin tab_color tab_position previous_command next_command open_config reload_config text quit unbind ";

#[cfg(target_os = "macos")]
const KEYS: &str = r"cmd+n=new_window|cmd+t=new_tab|cmd+w=close_surface|cmd+alt+w=close_tab|cmd+shift+w=close_window|cmd+q=quit
ctrl+tab=next_tab|ctrl+shift+tab=previous_tab|cmd+shift+]=next_tab|cmd+shift+[=previous_tab|cmd+9=last_tab
cmd+d=new_split:right|cmd+shift+d=new_split:down|cmd+]=goto_split:next|cmd+[=goto_split:previous
cmd+alt+left=goto_split:left|cmd+alt+right=goto_split:right|cmd+alt+up=goto_split:up|cmd+alt+down=goto_split:down
cmd+ctrl+left=resize_split:left,10|cmd+ctrl+right=resize_split:right,10|cmd+ctrl+up=resize_split:up,10|cmd+ctrl+down=resize_split:down,10
cmd+ctrl+0=equalize_splits|cmd+shift+enter=toggle_split_zoom|cmd+enter=toggle_fullscreen|cmd+ctrl+f=toggle_fullscreen
cmd+c=copy_to_clipboard|cmd+v=paste_from_clipboard|cmd+a=select_all|cmd+k=clear_screen
cmd++=increase_font_size:1|cmd+==increase_font_size:1|cmd+-=decrease_font_size:1|cmd+0=reset_font_size
cmd+home=scroll_to_top|cmd+end=scroll_to_bottom|cmd+pageup=scroll_page_up|cmd+pagedown=scroll_page_down
cmd+f=start_search|cmd+g=navigate_search:next|cmd+shift+g=navigate_search:previous|cmd+alt+g=toggle_git_panel
cmd+up=previous_command|cmd+down=next_command
cmd+,=open_config|cmd+shift+,=reload_config|cmd+right=text:\x05|cmd+left=text:\x01|cmd+backspace=text:\x15";
#[cfg(target_os = "macos")]
const TAB_MOD: u8 = CMD;

// Ctrl+letra pertenece a los programas; los atajos propios llevan Ctrl+Mayús, como es habitual en Linux.
#[cfg(not(target_os = "macos"))]
const KEYS: &str = r"ctrl+shift+n=new_window|ctrl+shift+t=new_tab|ctrl+shift+w=close_surface|ctrl+shift+q=quit
ctrl+tab=next_tab|ctrl+shift+tab=previous_tab|ctrl+pagedown=next_tab|ctrl+pageup=previous_tab|alt+9=last_tab
ctrl+shift+o=new_split:right|ctrl+shift+e=new_split:down|ctrl+shift+]=goto_split:next|ctrl+shift+[=goto_split:previous
ctrl+alt+left=goto_split:left|ctrl+alt+right=goto_split:right|ctrl+alt+up=goto_split:up|ctrl+alt+down=goto_split:down
ctrl+alt+shift+left=resize_split:left,10|ctrl+alt+shift+right=resize_split:right,10|ctrl+alt+shift+up=resize_split:up,10|ctrl+alt+shift+down=resize_split:down,10
ctrl+alt+0=equalize_splits|ctrl+shift+enter=toggle_split_zoom|f11=toggle_fullscreen
ctrl+shift+c=copy_to_clipboard|ctrl+shift+v=paste_from_clipboard|shift+insert=paste_from_clipboard|ctrl+shift+a=select_all|ctrl+shift+k=clear_screen
ctrl++=increase_font_size:1|ctrl+==increase_font_size:1|ctrl+-=decrease_font_size:1|ctrl+0=reset_font_size
shift+home=scroll_to_top|shift+end=scroll_to_bottom|shift+pageup=scroll_page_up|shift+pagedown=scroll_page_down
ctrl+shift+up=previous_command|ctrl+shift+down=next_command
ctrl+shift+f=start_search|ctrl+shift+g=toggle_git_panel|ctrl+,=open_config|ctrl+shift+,=reload_config";
#[cfg(not(target_os = "macos"))]
const TAB_MOD: u8 = ALT;

pub fn default_keybinds() -> HashMap<KeyTrigger, String> {
    let mut d: HashMap<_, _> = KEYS
        .split(['|', '\n'])
        .map(|item| {
            let (t, a) = split_binding(item).unwrap_or_else(|| panic!("atajo inválido: {item}"));
            (KeyTrigger::parse(t).unwrap_or_else(|| panic!("atajo inválido: {item}")), a.to_string())
        })
        .collect();
    for i in 1..=8 {
        d.insert(KeyTrigger::new(TAB_MOD, &i.to_string()), format!("goto_tab:{i}"));
    }
    d
}
/// Separa `disparador=acción`; el disparador puede terminar en `=`.
fn split_binding(s: &str) -> Option<(&str, &str)> {
    let from = s.chars().next()?.len_utf8();
    let mut i = from + s[from..].find('=')?;
    if s[i + 1..].starts_with('=') {
        i += 1
    }
    let (t, a) = (s[..i].trim(), s[i + 1..].trim());
    (!a.is_empty()).then_some((t, a))
}

impl Default for Config {
    fn default() -> Self {
        Config {
            font_family: if cfg!(target_os = "macos") { "Menlo" } else { "Monospace" }.into(),
            font_size: if cfg!(target_os = "macos") { 13.0 } else { 11.0 },
            theme_light: "ant-dark".into(), theme_dark: "ant-dark".into(),
            background: None, foreground: None, cursor_color: None, selection_background: None, selection_foreground: None,
            palette: BTreeMap::new(), cursor_style: CursorShape::Block, cursor_blink: true,
            padding_x: 8.0, padding_y: 6.0, cell_height_adjust: 0.0, background_opacity: 1.0, unfocused_split_opacity: 0.75,
            scrollback_lines: 10_000, option_as_alt: "false".into(), copy_on_select: false, confirm_close: true,
            paste_protection: true, bold_is_bright: false, git_panel: "auto".into(), git_panel_width: 360.0, git_pull_requests: true, command_cards: true,
            tab_position: "top".into(), tab_bar_width: 200.0,
            command: None, working_directory: None, window_cols: 100, window_rows: 30, keybinds: default_keybinds(), errors: Vec::new(),
        }
    }
}

trait Value: Sized + PartialOrd {
    fn read(s: &str) -> Option<Self>;
}
impl Value for f64 {
    fn read(s: &str) -> Option<f64> {
        s.parse().ok().filter(|v: &f64| v.is_finite())
    }
}
impl Value for usize {
    fn read(s: &str) -> Option<usize> {
        s.parse().ok()
    }
}

impl Config {
    pub fn default_path() -> PathBuf {
        let var = |k| std::env::var(k).ok().filter(|v| !v.is_empty());
        if let Some(p) = var("ANTTERM_CONFIG") {
            return p.into();
        }
        PathBuf::from(var("XDG_CONFIG_HOME").unwrap_or_else(|| home() + "/.config")).join("antterm/config")
    }
    pub fn load() -> Config {
        let path = Self::default_path();
        match std::fs::read_to_string(&path) {
            Ok(s) => Self::parse(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(_) => Config { errors: vec![format!("No se pudo leer {}", path.display())], ..Default::default() },
        }
    }
    /// Cambia una sola clave del archivo. Si no existe, parte de `template`. Un enlace se conserva: se escribe en su destino.
    pub fn save_value(path: &Path, key: &str, value: &str, template: &str) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("No se pudo escribir {}: {e}", path.display());
        if std::fs::symlink_metadata(path).is_err() {
            return replace(path, with_value(template, key, value).as_bytes(), 0o644);
        }
        let real = path.canonicalize().map_err(failed)?;
        let permissions = std::fs::metadata(&real).map_err(failed)?.permissions();
        if permissions.readonly() {
            return Err(format!("{} es de solo lectura", real.display()));
        }
        std::fs::OpenOptions::new().write(true).open(&real).map_err(failed)?;
        let text = std::fs::read_to_string(&real).map_err(failed)?;
        replace(&real, with_value(&text, key, value).as_bytes(), permissions.mode() & 0o7777)
    }
    pub fn parse(text: &str) -> Config {
        let (mut c, defaults) = (Config::default(), Config::default());
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let r = match line.split_once('=') {
                None => Err("falta «=»".to_string()),
                Some((k, v)) => {
                    let v = v.trim();
                    let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
                    c.set(k.trim(), v, &defaults)
                }
            };
            if let Err(e) = r {
                c.errors.push(format!("Línea {}: {e}", n + 1))
            }
        }
        c
    }

    fn set(&mut self, key: &str, v: &str, d: &Config) -> Result<(), String> {
        let bad = || format!("valor no válido para {key}: {v}");
        fn range<T: Value>(slot: &mut T, default: T, v: &str, lo: T, hi: T) -> Option<()> {
            *slot = if v.is_empty() { default } else { T::read(v).filter(|x| *x >= lo && *x <= hi)? };
            Some(())
        }
        let flag = |slot: &mut bool, default: bool| {
            *slot = match v {
                "" => default,
                "true" => true,
                "false" => false,
                _ => return None,
            };
            Some(())
        };
        let color = |slot: &mut Option<u32>| {
            *slot = if v.is_empty() { None } else { Some(parse_color(v)?) };
            Some(())
        };
        let choice = |slot: &mut String, options: &[&str]| {
            let x = if v.is_empty() { options[0] } else { v };
            options.contains(&x).then(|| *slot = x.into())
        };
        let text = |s: &str| if s.is_empty() { None } else { Some(s.to_string()) };
        let done = match key {
            "font-family" => {
                self.font_family = text(v).unwrap_or_else(|| d.font_family.clone());
                Some(())
            }
            "font-size" => range(&mut self.font_size, d.font_size, v, 4.0, 200.0),
            "theme" => {
                let (mut light, mut dark) = (v, v);
                if v.is_empty() {
                    (light, dark) = (&d.theme_light, &d.theme_dark)
                } else if v.contains(':') {
                    for p in v.split(',') {
                        match p.split_once(':').map(|(a, b)| (a.trim(), b.trim())) {
                            Some(("light", n)) => light = n,
                            Some(("dark", n)) => dark = n,
                            _ => return Err(bad()),
                        }
                    }
                }
                if ![light, dark].iter().all(|t| THEMES.contains(t)) {
                    return Err(format!("tema desconocido: {v} (disponibles: {})", THEMES.join(", ")));
                }
                (self.theme_light, self.theme_dark) = (light.into(), dark.into());
                Some(())
            }
            "background" => color(&mut self.background),
            "foreground" => color(&mut self.foreground),
            "cursor-color" => color(&mut self.cursor_color),
            "selection-background" => color(&mut self.selection_background),
            "selection-foreground" => color(&mut self.selection_foreground),
            "palette" if v.is_empty() => {
                self.palette.clear();
                Some(())
            }
            "palette" => v.split_once('=').and_then(|(i, c)| {
                let i = i.trim().parse::<usize>().ok().filter(|i| *i < 256)?;
                self.palette.insert(i, parse_color(c)?);
                Some(())
            }),
            "cursor-style" => {
                self.cursor_style = match v {
                    "" => d.cursor_style,
                    "block" => CursorShape::Block,
                    "underline" => CursorShape::Underline,
                    "bar" => CursorShape::Bar,
                    _ => return Err(bad()),
                };
                Some(())
            }
            "cursor-style-blink" => flag(&mut self.cursor_blink, d.cursor_blink),
            "window-padding-x" => range(&mut self.padding_x, d.padding_x, v, 0.0, 200.0),
            "window-padding-y" => range(&mut self.padding_y, d.padding_y, v, 0.0, 200.0),
            "adjust-cell-height" => range(&mut self.cell_height_adjust, d.cell_height_adjust, v, -10.0, 50.0),
            "background-opacity" => range(&mut self.background_opacity, d.background_opacity, v, 0.0, 1.0),
            "unfocused-split-opacity" => range(&mut self.unfocused_split_opacity, d.unfocused_split_opacity, v, 0.15, 1.0),
            "scrollback-limit-lines" => range(&mut self.scrollback_lines, d.scrollback_lines, v, 0, 10_000_000),
            "macos-option-as-alt" => choice(&mut self.option_as_alt, &["false", "true", "left", "right"]),
            "copy-on-select" => flag(&mut self.copy_on_select, d.copy_on_select),
            "confirm-close-surface" => flag(&mut self.confirm_close, d.confirm_close),
            "clipboard-paste-protection" => flag(&mut self.paste_protection, d.paste_protection),
            "bold-is-bright" => flag(&mut self.bold_is_bright, d.bold_is_bright),
            "git-panel" => choice(&mut self.git_panel, &["auto", "hidden"]),
            "git-panel-width" => range(&mut self.git_panel_width, d.git_panel_width, v, 280.0, 900.0),
            "git-pull-requests" => flag(&mut self.git_pull_requests, d.git_pull_requests),
            "command-cards" => flag(&mut self.command_cards, d.command_cards),
            "tab-position" => choice(&mut self.tab_position, &["top", "left", "right"]),
            "tab-bar-width" => range(&mut self.tab_bar_width, d.tab_bar_width, v, 120.0, 400.0),
            "command" => {
                self.command = text(v);
                Some(())
            }
            "working-directory" => {
                self.working_directory = text(v).map(|p| match p.strip_prefix('~') {
                    Some(r) if r.is_empty() || r.starts_with('/') => home() + r,
                    _ => p,
                });
                Some(())
            }
            "window-width" => range(&mut self.window_cols, d.window_cols, v, 10, 1000),
            "window-height" => range(&mut self.window_rows, d.window_rows, v, 4, 1000),
            "keybind" => {
                match v {
                    "" => self.keybinds = d.keybinds.clone(),
                    "clear" => self.keybinds.clear(),
                    _ => {
                        let (t, action) =
                            split_binding(v).and_then(|(t, a)| Some((KeyTrigger::parse(t)?, a))).ok_or(format!("atajo no válido: {v}"))?;
                        let name = action.split(':').next().unwrap_or("");
                        if name.is_empty() || !ACTIONS.contains(&format!(" {name} ")) {
                            return Err(format!("acción desconocida: {action}"));
                        }
                        if action == "unbind" {
                            self.keybinds.remove(&t);
                        } else {
                            self.keybinds.insert(t, action.into());
                        }
                    }
                }
                Some(())
            }
            _ => return Err(format!("clave desconocida: {key}")),
        };
        done.ok_or_else(bad)
    }

    pub fn theme(&self, dark: bool) -> Theme {
        let name = if dark { &self.theme_dark } else { &self.theme_light };
        let mut t = builtin_theme(name).or_else(|| builtin_theme("ant-dark")).unwrap();
        t.colors.background = self.background.unwrap_or(t.colors.background);
        t.colors.foreground = self.foreground.unwrap_or(t.colors.foreground);
        t.colors.cursor = self.cursor_color.or(t.colors.cursor);
        t.selection_background = self.selection_background.unwrap_or(t.selection_background);
        t.selection_foreground = self.selection_foreground;
        for (i, c) in &self.palette {
            t.colors.palette[*i] = *c
        }
        t
    }
}

/// El texto con `clave = valor` y todo lo demás igual. Cambia la última asignación, que es la que vale; si no hay,
/// la añade bajo su ejemplo comentado o al final.
pub fn with_value(text: &str, key: &str, value: &str) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let assigns = |l: &str| l.split_once('=').is_some_and(|(k, _)| k.trim() == key);
    let mut lines: Vec<String> = text.split_inclusive('\n').map(Into::into).collect();
    let new = format!("{key} = {value}");
    if let Some(l) = lines.iter_mut().rev().find(|l| assigns(l)) {
        let tail = l[l.trim_end_matches(['\r', '\n']).len()..].to_string();
        *l = new + &tail;
        return lines.concat();
    }
    let at = lines.iter().rposition(|l| l.trim_start().strip_prefix('#').is_some_and(assigns)).map_or(lines.len(), |i| i + 1);
    if let Some(l) = at.checked_sub(1).map(|i| &mut lines[i]).filter(|l| !l.ends_with('\n')) {
        l.push_str(end)
    }
    lines.insert(at, new + end);
    lines.concat()
}

/// Interpreta \xNN, \n, \r, \t, \e y \\ en la acción text:.
pub fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let Some(e) = rest.chars().next().filter(|_| c == '\\') else {
            out.push(c);
            continue;
        };
        rest = &rest[e.len_utf8()..];
        match e {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'e' => out.push('\x1b'),
            'x' => {
                if let Some(v) = rest.get(..2).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(v as char);
                    rest = &rest[2..]
                }
            }
            _ => out.push(e),
        }
    }
    out
}
