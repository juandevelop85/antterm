//! Pestañas, sin interfaz: colores, orden, nombres y las fijadas que vuelven al abrir la app.
use crate::config::Theme;
use crate::session::home;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabColor { Red, Orange, Yellow, Green, Cyan, Blue, Purple, Gray }
impl TabColor {
    pub const ALL: [TabColor; 8] = {
        use TabColor::*;
        [Red, Orange, Yellow, Green, Cyan, Blue, Purple, Gray]
    };
    pub fn id(self) -> &'static str {
        ["red", "orange", "yellow", "green", "cyan", "blue", "purple", "gray"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Rojo", "Naranja", "Amarillo", "Verde", "Cian", "Azul", "Morado", "Gris"][self as usize]
    }
    pub fn parse(id: &str) -> Option<TabColor> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }
    /// Sale de la paleta del tema; el naranja, que no está en ella, entre el rojo y el amarillo.
    pub fn rgb(self, t: &Theme) -> u32 {
        let p = &t.colors.palette;
        match self {
            TabColor::Red => p[1],
            TabColor::Orange => [16, 8, 0].iter().fold(0, |o, s| o | ((p[1] >> s & 0xFF) + (p[3] >> s & 0xFF)) / 2 << s),
            TabColor::Yellow => p[3],
            TabColor::Green => p[2],
            TabColor::Cyan => p[6],
            TabColor::Blue => p[4],
            TabColor::Purple => p[5],
            TabColor::Gray => p[8],
        }
    }
}

/// Dónde queda la pestaña `from` al llevarla a `to`: las fijadas van siempre primero.
/// `pinned` ya incluye el cambio, si lo hay; el resultado es el índice una vez quitada `from`.
pub fn place(pinned: &[bool], from: usize, to: usize) -> usize {
    let first = pinned.iter().enumerate().filter(|(i, p)| *i != from && **p).count();
    let last = pinned.len().saturating_sub(1);
    if pinned.get(from) == Some(&true) { to.min(first) } else { to.max(first).min(last) }
}

/// Nombre en una línea, sin controles y de 100 caracteres como mucho. None: título automático.
/// Si la carpeta actual dice algo: falso mientras el shell siga donde cayó por no existir la suya.
/// Antes de arrancar el shell, su proceso está aún en la carpeta de la app.
pub fn moved(now: &str, configured: Option<&str>) -> bool {
    let real = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
    let app = std::env::current_dir().ok().map(|d| real(&d.to_string_lossy()));
    let now = real(now);
    now != real(&crate::session::home()) && Some(&now) != app.as_ref() && configured.is_none_or(|d| now != real(d))
}
pub fn clean_name(s: &str) -> Option<String> {
    let words: Vec<_> = s.split(|c: char| c.is_control() || c.is_whitespace()).filter(|w| !w.is_empty()).collect();
    let name: String = words.join(" ").chars().take(100).collect();
    (!name.is_empty()).then(|| name.trim_end().into())
}

// --- Fijadas entre sesiones

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SavedTab {
    pub name: Option<String>,
    pub color: Option<TabColor>,
    pub directory: Option<String>,
}

pub fn state_path() -> PathBuf {
    let base = std::env::var("XDG_STATE_HOME").ok().filter(|v| v.starts_with('/')).unwrap_or_else(|| home() + "/.local/state");
    PathBuf::from(base).join("antterm/tabs")
}
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}
fn field(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| crate::config::unescape(s))
}
/// Las líneas dañadas se saltan.
pub fn load(path: &Path) -> Vec<SavedTab> {
    let Ok(data) = std::fs::read(path) else { return vec![] };
    let line = |l: &str| {
        let mut f = l.split('\t');
        let (color, name, directory) = (f.next()?, f.next()?, f.next()?);
        let color = if color.is_empty() { None } else { Some(TabColor::parse(color)?) };
        f.next().is_none().then(|| SavedTab { name: field(name), color, directory: field(directory) })
    };
    String::from_utf8_lossy(&data).lines().filter(|l| !l.starts_with('#')).filter_map(line).collect()
}
pub fn save(path: &Path, tabs: &[SavedTab]) -> Result<(), String> {
    let mut s = String::from("# antTerm: pestañas fijadas\n");
    for t in tabs {
        let text = |v: &Option<String>| v.as_deref().map(escape).unwrap_or_default();
        s += &format!("{}\t{}\t{}\n", t.color.map_or("", |c| c.id()), text(&t.name), text(&t.directory))
    }
    replace(path, s.as_bytes(), 0o600)
}

/// Escribe un archivo entero de una vez: si algo falla, queda el que había.
pub(crate) fn replace(path: &Path, data: &[u8], mode: u32) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("No se pudo escribir {}: {e}", path.display());
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(failed)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = dir.join(format!(".{name}.{}", std::process::id()));
    let write = || {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(&temp)?;
        f.set_permissions(std::fs::Permissions::from_mode(mode))?;
        f.write_all(data)?;
        f.sync_all()?;
        std::fs::rename(&temp, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        failed(e)
    })
}
