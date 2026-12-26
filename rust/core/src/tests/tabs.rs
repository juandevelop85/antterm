use crate::config::with_value;
use crate::tabs::*;
use crate::{Config, Theme};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

struct Dir(PathBuf);
impl Dir {
    fn new() -> Dir {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("ant-tabs-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}
fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}
fn tab(name: Option<&str>, color: Option<TabColor>, dir: Option<&str>) -> SavedTab {
    SavedTab { name: name.map(Into::into), color, directory: dir.map(Into::into) }
}

#[test]
fn pinned_tabs_stay_first() {
    assert_eq!(place(&[true, true, false, false], 3, 0), 2); // una normal no entra
    assert_eq!(place(&[true, true, false, false], 0, 3), 1); // una fijada no sale
    assert_eq!(place(&[true, false, true], 2, 2), 1); // fijar la última
    assert_eq!(place(&[false, true, false], 0, 0), 1); // soltar la primera
    assert_eq!(place(&[true, true, false], 2, 1), 2); // nueva desde una fijada
    assert_eq!(place(&[false, false, false], 0, 9), 2);
    assert_eq!(place(&[false], 0, 0), 0);
}
#[test]
fn names_are_cleaned() {
    assert_eq!(clean_name("  a\tb\n "), Some("a b".into()));
    assert_eq!(clean_name(" \n"), None);
    assert_eq!(clean_name(&"ñ".repeat(300)).unwrap().chars().count(), 100);
}
#[test]
fn colors_follow_the_theme() {
    let t: Theme = Config::default().theme(true);
    assert_eq!(TabColor::Red.rgb(&t), 0xF07178);
    assert_eq!(TabColor::Gray.rgb(&t), t.colors.palette[8]);
    let c = Config::parse("palette = 1=#000000\npalette = 3=#204060").theme(true);
    assert_eq!(TabColor::Orange.rgb(&c), 0x102030);
    assert!(TabColor::ALL.iter().all(|c| TabColor::parse(c.id()) == Some(*c)));
    assert_eq!(TabColor::parse("none"), None);
}
#[test]
fn state_survives_odd_names() {
    let d = Dir::new();
    let p = d.0.join("nueva/tabs");
    assert!(load(&p).is_empty());
    let tabs = vec![
        tab(Some("a\\tb"), Some(TabColor::Red), Some("/tmp/con espacio")),
        tab(Some("🐜 hormiga"), None, Some("/tmp/a\tb\nc\r")),
        tab(None, Some(TabColor::Purple), None),
        tab(None, None, None),
    ];
    save(&p, &tabs).unwrap();
    assert_eq!(load(&p), tabs);
    assert_eq!(mode(&p), 0o600);
    save(&p, &[]).unwrap();
    assert!(load(&p).is_empty());
}
#[test]
fn damaged_state_lines_are_skipped() {
    let d = Dir::new();
    let p = d.0.join("tabs");
    std::fs::write(&p, b"# antTerm\nred\tuno\t/a\nbasura\nmarron\tx\t/b\n\xff\xfe\n\tdos\t/c\n").unwrap();
    assert_eq!(load(&p), [tab(Some("uno"), Some(TabColor::Red), Some("/a")), tab(Some("dos"), None, Some("/c"))]);
}

#[test]
fn one_setting_changes_and_the_rest_stays() {
    let set = |t: &str| with_value(t, "tab-position", "left");
    assert_eq!(set("a = 1\r\ntab-position = top\r\n# fin"), "a = 1\r\ntab-position = left\r\n# fin");
    assert_eq!(set("tab-position = top\ntab-position=right\n"), "tab-position = top\ntab-position = left\n");
    assert_eq!(set("# Barra\n# tab-position = top\n# otra\n"), "# Barra\n# tab-position = top\ntab-position = left\n# otra\n");
    assert_eq!(set("# tab-position = top"), "# tab-position = top\ntab-position = left\n");
    assert_eq!(set("a = 1"), "a = 1\ntab-position = left\n");
    assert_eq!(set(""), "tab-position = left\n");
    assert_eq!(set("a = 1\r\n"), "a = 1\r\ntab-position = left\r\n");
}
#[test]
fn saving_a_setting_respects_the_file() {
    let d = Dir::new();
    let (real, link) = (d.0.join("real"), d.0.join("config"));
    std::fs::write(&real, "font-size = 15\n").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
    symlink("real", &link).unwrap();
    Config::save_value(&link, "tab-position", "right", "").unwrap();
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!((read(&real).as_str(), mode(&real)), ("font-size = 15\ntab-position = right\n", 0o640));

    let new = d.0.join("otra/config");
    Config::save_value(&new, "tab-position", "left", "# tab-position = top\n").unwrap();
    assert_eq!(read(&new), "# tab-position = top\ntab-position = left\n");

    std::fs::set_permissions(&d.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    // El usuario root puede escribir igualmente: es el caso del contenedor de Linux.
    if std::fs::write(d.0.join("x"), "").is_err() {
        assert!(Config::save_value(&link, "tab-position", "top", "").is_err());
        assert_eq!(read(&real), "font-size = 15\ntab-position = right\n");
    }
}
/// Un archivo de solo lectura lo es a propósito: no se sustituye aunque la carpeta lo permita.
#[test]
fn read_only_settings_are_not_replaced() {
    let d = Dir::new();
    let p = d.0.join("config");
    std::fs::write(&p, "a = 1\n").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(Config::save_value(&p, "tab-position", "left", "").is_err());
    assert_eq!(read(&p), "a = 1\n");
    // Y uno que no es UTF-8 tampoco: al reescribirlo se perderían bytes.
    let q = d.0.join("latin1");
    std::fs::write(&q, b"# a\xf1o\n").unwrap();
    assert!(Config::save_value(&q, "tab-position", "left", "").is_err());
}
#[test]
fn tab_settings_and_actions() {
    let c = Config::default();
    assert_eq!((c.tab_position.as_str(), c.tab_bar_width), ("top", 200.0));
    let c = Config::parse("tab-position = right\ntab-bar-width = 260\nkeybind = f5=rename_tab\nkeybind = f6=tab_color:red\nkeybind = f7=toggle_tab_pin\nkeybind = f8=tab_position:left");
    assert!(c.errors.is_empty() && c.tab_position == "right" && c.tab_bar_width == 260.0, "{:?}", c.errors);
    assert_eq!(Config::parse("tab-position = abajo\ntab-bar-width = 50").errors.len(), 2);
}
#[test]
fn a_shell_that_fell_back_has_not_moved() {
    let d = Dir::new();
    let (dir, home) = (d.0.to_str().unwrap(), crate::session::home());
    assert!(!moved(&home, None) && !moved(&format!("{home}/"), None));
    assert!(!moved(std::env::current_dir().unwrap().to_str().unwrap(), None));
    assert!(moved(dir, None) && moved(dir, Some("/no/existe")) && !moved(dir, Some(dir)));
}
