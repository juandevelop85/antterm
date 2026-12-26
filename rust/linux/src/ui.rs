//! Diálogos, menús, estilos y aspecto claro/oscuro.
use antterm_core::input::{ALT, CMD, CTRL, SHIFT};
use antterm_core::{luminance, Config, KeyTrigger, TabColor};
use gtk::{gdk, gio, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    /// La prueba de humo responde por sí misma a las confirmaciones.
    pub static AUTO_ANSWER: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Lo último que se habría preguntado durante la prueba.
    pub static ASKED: RefCell<String> = const { RefCell::new(String::new()) };
    static DARK: Cell<bool> = const { Cell::new(true) };
    /// Si el tema del terminal en uso es oscuro; la interfaz lo sigue.
    static DARK_UI: Cell<bool> = const { Cell::new(true) };
    static CSS: gtk::CssProvider = gtk::CssProvider::new();
}

// --- Claro/oscuro, según el portal del escritorio

pub fn is_dark() -> bool {
    DARK.get()
}
/// Consulta la preferencia del escritorio y avisa si cambia. Sin portal se asume oscuro.
pub fn watch_appearance(app: &gtk::Application, changed: impl Fn() + 'static) {
    const DEST: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const FACE: &str = "org.freedesktop.portal.Settings";
    const SPACE: &str = "org.freedesktop.appearance";
    fn value(mut v: glib::Variant) -> Option<u32> {
        while let Some(x) = v.as_variant() {
            v = x
        }
        v.get()
    }
    let Some(bus) = app.dbus_connection() else { return };
    let args = (SPACE, "color-scheme").to_variant();
    let r = bus.call_sync(Some(DEST), PATH, FACE, "Read", Some(&args), None, gio::DBusCallFlags::NONE, 400, gio::Cancellable::NONE);
    // 0 sin preferencia, 1 oscuro, 2 claro.
    if let Some(v) = r.ok().and_then(|r| value(r.child_value(0))) {
        DARK.set(v != 2)
    }
    let s = bus.subscribe_to_signal(Some(DEST), Some(FACE), Some("SettingChanged"), Some(PATH), Some(SPACE), gio::DBusSignalFlags::NONE, move |s| {
        if s.parameters.child_value(1).str() == Some("color-scheme") {
            if let Some(v) = value(s.parameters.child_value(2)) {
                if DARK.replace(v != 2) != (v != 2) {
                    changed()
                }
            }
        }
    });
    std::mem::forget(s) // dura lo que la aplicación
}

pub fn mix(a: u32, b: u32, f: f64) -> u32 {
    [16, 8, 0].iter().fold(0, |o, s| {
        let (x, y) = ((a >> s & 0xFF) as f64, (b >> s & 0xFF) as f64);
        o | ((x + (y - x) * f).round() as u32) << s
    })
}
/// Color de los divisores para un fondo dado.
pub fn divider(bg: u32) -> u32 {
    mix(bg, if luminance(bg) < 0.5 { 0xFFFFFF } else { 0 }, 0.25)
}
pub fn style(c: &Config) {
    let colors = c.theme(is_dark()).colors;
    let (bg, fg) = (colors.background, colors.foreground);
    let dark = luminance(bg) < 0.5;
    let ink = if dark { 0xFFFFFF } else { 0 };
    let hex = |c: u32| format!("#{c:06x}");
    let (side, line, field) = (hex(mix(bg, ink, 0.05)), hex(divider(bg)), hex(mix(bg, ink, 0.1)));
    let theme = c.theme(is_dark());
    // Franja lateral en vertical e inferior arriba.
    let tabs: String = TabColor::ALL
        .iter()
        .map(|k| format!(".ant-tabs .tab-{0} {{ box-shadow: inset 0 -3px {1}; }} .ant-tabs.vertical .tab-{0} {{ box-shadow: inset 3px 0 {1}; }}\n", k.id(), hex(k.rgb(&theme))))
        .collect();
    let css = format!(
        "window.antterm {{ background: transparent; color: {fg}; }}
window.antterm headerbar {{ background: {bg}; color: {fg}; box-shadow: none; border-bottom: 1px solid {side}; min-height: 34px; }}
window.antterm notebook, window.antterm notebook > stack {{ background: transparent; }}
.ant-tabs {{ background: {side}; color: {fg}; font-size: 12px; border-bottom: 1px solid {line}; }}
.ant-tabs.vertical {{ border-bottom: none; padding: 4px 0; }}
.ant-tabs .tab {{ min-height: 30px; padding: 0 6px 0 11px; }}
.ant-tabs .tab > label {{ opacity: 0.7; }}
.ant-tabs .tab.selected {{ background: {field}; }}
.ant-tabs .tab.selected > label {{ opacity: 1; font-weight: 600; }}
.ant-tabs .heading {{ font-size: 10px; font-weight: 600; opacity: 0.65; padding: 5px 11px 3px; }}
.ant-tabs button {{ min-width: 18px; min-height: 18px; padding: 2px 4px; }}
.ant-tabs > button {{ min-height: 24px; padding: 2px 8px; }}
.ant-tabs entry {{ min-height: 22px; padding: 0 4px; font-size: 12px; background: {bg}; color: {fg}; }}
.ant-tabs separator {{ background: {line}; margin: 4px 8px; min-height: 1px; min-width: 1px; }}
{tabs}
window.antterm paned > separator {{ background: {line}; min-width: 1px; }}
.ant-search {{ background: {field}; color: {fg}; border: 1px solid {line}; border-radius: 8px; padding: 6px 10px 6px 6px; margin: 8px; }}
.ant-git {{ background: {side}; color: {fg}; font-size: 12px; }}
.ant-git listview {{ background: transparent; color: {fg}; }}
.ant-git listview > row {{ padding: 0 8px 0 4px; }}
.ant-git listview > row:selected {{ background: alpha(#3584e4, 0.35); color: {fg}; }}
.ant-git button {{ min-height: 22px; padding: 2px 9px; }}
.ant-git button.flat {{ padding: 2px 6px; }}
.ant-git button.suggested-action:disabled:backdrop {{ opacity: 0.5; }}
.ant-git textview, .ant-git textview > text {{ background: {field}; color: {fg}; }}
.ant-git .title {{ font-size: 14px; font-weight: 600; }}
.ant-git .small {{ font-size: 11px; }}
.ant-git .meta {{ font-size: 10px; opacity: 0.65; }}
.ant-git .card {{ background: {field}; border-radius: 6px; padding: 8px; box-shadow: none; }}
.ant-git .warn {{ background: alpha(#ff7800, 0.15); border-radius: 6px; padding: 8px; }}
.ant-git .own {{ font-weight: 600; }}
.ant-git .chip {{ font-size: 10px; border-radius: 8px; padding: 0 6px; }}
.ant-git .letter {{ font-family: monospace; font-weight: 700; }}
.ant-git .mono, .ant-diff {{ font-family: monospace; }}
.blue {{ background: alpha(#3584e4, 0.35); }} .green {{ background: alpha(#33d17a, 0.3); }} .yellow {{ background: alpha(#e5a50a, 0.35); }}
.orange {{ background: alpha(#ff7800, 0.35); }} .gray {{ background: alpha(#9a9996, 0.3); }}
.fg-orange {{ color: {orange}; }} .fg-green {{ color: {green}; }} .fg-red {{ color: {red}; }} .fg-yellow {{ color: {yellow}; }} .fg-purple {{ color: {purple}; }}",
        tabs = tabs, fg = hex(fg), bg = hex(bg), side = side, line = line, field = field,
        orange = if dark { "#ffa348" } else { "#a84300" }, green = if dark { "#57e389" } else { "#1c7a43" },
        red = if dark { "#ff7b7b" } else { "#b3131c" }, yellow = if dark { "#f8e45c" } else { "#7a5b00" }, purple = if dark { "#dc8add" } else { "#813d9c" },
    );
    CSS.with(|p| {
        p.load_from_string(&css);
        if let Some(d) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&d, p, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION)
        }
    });
    if let Some(s) = gtk::Settings::default() {
        // GTK 4.20 sustituye el ajuste antiguo por este.
        let new = s.find_property("gtk-interface-color-scheme")
            .and_then(|p| glib::EnumClass::with_type(p.value_type())?.to_value_by_nick(if dark { "dark" } else { "light" }));
        match new {
            Some(v) => s.set_property_from_value("gtk-interface-color-scheme", &v),
            None => s.set_gtk_application_prefer_dark_theme(dark),
        }
        DARK_UI.set(dark)
    }
}

// --- Diálogos

fn window_of(w: &impl IsA<gtk::Widget>) -> Option<gtk::Window> {
    w.as_ref().root().and_downcast()
}
pub fn alert(w: Option<&gtk::Window>, title: &str, text: &str) {
    if AUTO_ANSWER.with_borrow(|a| a.is_some()) {
        return eprintln!("{title}: {text}");
    }
    gtk::AlertDialog::builder().message(title).detail(text).buttons(["Aceptar"]).modal(true).build().show(w)
}
pub fn confirm(at: &impl IsA<gtk::Widget>, title: &str, text: &str, button: &str, go: impl FnOnce() + 'static) {
    if AUTO_ANSWER.with_borrow(|a| a.is_some()) {
        ASKED.with_borrow_mut(|a| *a = title.into());
        return go();
    }
    let d = gtk::AlertDialog::builder().message(title).detail(text).buttons(["Cancelar", button]).cancel_button(0).default_button(1).modal(true).build();
    let at = at.as_ref().clone();
    d.choose(window_of(&at).as_ref(), gio::Cancellable::NONE, move |r| {
        at.grab_focus();
        if r == Ok(1) {
            go()
        }
    })
}
fn sheet(at: &impl IsA<gtk::Widget>, title: &str) -> gtk::Window {
    let w = gtk::Window::builder().modal(true).title(title).destroy_with_parent(true).build();
    w.set_transient_for(window_of(at).as_ref());
    let k = gtk::EventControllerKey::new();
    k.connect_key_pressed(glib::clone!(#[weak] w, #[upgrade_or] glib::Propagation::Proceed, move |_, key, _, _| {
        if key == gdk::Key::Escape {
            w.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }));
    w.add_controller(k);
    w
}
pub fn ask(at: &impl IsA<gtk::Widget>, title: &str, text: &str, button: &str, go: impl Fn(String) + 'static) {
    if let Some(s) = AUTO_ANSWER.with_borrow(|a| a.clone()) {
        return go(s);
    }
    let w = sheet(at, title);
    w.set_resizable(false);
    let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for m in [gtk::Box::set_margin_top, gtk::Box::set_margin_bottom, gtk::Box::set_margin_start, gtk::Box::set_margin_end] {
        m(&b, 16)
    }
    let entry = gtk::Entry::builder().width_chars(34).activates_default(true).build();
    entry.update_property(&[gtk::accessible::Property::Label(title)]);
    compose(&entry);
    let ok = gtk::Button::builder().label(button).css_classes(["suggested-action"]).halign(gtk::Align::End).sensitive(false).build();
    entry.connect_changed(glib::clone!(#[weak] ok, move |e| ok.set_sensitive(!e.text().trim().is_empty())));
    ok.connect_clicked(glib::clone!(#[weak] w, #[weak] entry, move |_| {
        let s = entry.text().trim().to_string();
        w.close();
        if !s.is_empty() {
            go(s)
        }
    }));
    b.append(&gtk::Label::builder().label(text).xalign(0.0).ellipsize(pango::EllipsizeMode::End).max_width_chars(50).build());
    b.append(&entry);
    b.append(&ok);
    w.set_child(Some(&b));
    w.set_default_widget(Some(&ok));
    w.present()
}
/// Teclas muertas y Compose en un campo de texto. Con GTK 4.24, el método de entrada de Wayland no hace nada con ellas:
/// las que nadie quiso las compone otro contexto, como en `TerminalView::key_down`, y mientras tanto el acento no se ve.
/// El campo ya debe estar dentro de otro widget.
pub fn compose(field: &impl IsA<gtk::Widget>) {
    // `Entry` y `SearchEntry` llevan dentro el campo que recibe las teclas.
    let field = field.dynamic_cast_ref::<gtk::Editable>().and_then(|e| e.delegate()).map_or(field.clone().upcast(), |d| d.upcast::<gtk::Widget>());
    let (im, writes) = (gtk::IMContextSimple::new(), Rc::new(Cell::new(false)));
    im.connect_commit(glib::clone!(#[weak] field, #[strong] writes, move |_, s| {
        if writes.get() {
            let selected = match field.downcast_ref::<gtk::TextView>() {
                Some(v) => v.buffer().has_selection(),
                None => field.dynamic_cast_ref::<gtk::Editable>().is_some_and(|e| e.selection_bounds().is_some()),
            };
            if selected {
                field.emit_by_name::<()>("backspace", &[])
            }
            field.emit_by_name::<()>("insert-at-cursor", &[&s])
        }
    }));
    let f = gtk::EventControllerFocus::new();
    f.connect_leave(glib::clone!(#[strong] im, #[strong] writes, move |_| {
        writes.set(false);
        im.reset()
    }));
    field.add_controller(f);
    // Antes que el campo, solo si ya está componiendo. Para empezar, desde el widget que lo contiene: allí solo llega lo que
    // no quisieron el campo ni su método de entrada. En el propio campo iríamos delante de un `TextView`.
    let Some(parent) = field.parent() else { return };
    for (at, phase) in [(&field, gtk::PropagationPhase::Capture), (&parent, gtk::PropagationPhase::Bubble)] {
        let k = gtk::EventControllerKey::new();
        k.set_propagation_phase(phase);
        k.connect_key_pressed(glib::clone!(#[weak] field, #[strong] im, #[strong] writes, #[upgrade_or] glib::Propagation::Proceed, move |c, _, _, _| {
            let composing = || !im.preedit_string().0.is_empty();
            let e = c.current_event().and_then(|e| e.downcast::<gdk::KeyEvent>().ok()).filter(|e| !e.is_modifier() && field.is_focus());
            let Some(e) = e.filter(|_| composing() == (phase == gtk::PropagationPhase::Capture)) else { return glib::Propagation::Proceed };
            writes.set(composing());
            let handled = im.filter_keypress(&e);
            (if writes.get() { handled } else { composing() }).into()
        }));
        at.add_controller(k)
    }
}
/// Texto con colores de diff en una ventana sobre la actual.
pub fn show_diff(at: &impl IsA<gtk::Widget>, title: &str, text: &str) -> gtk::Window {
    const MAX: usize = 8000;
    let w = sheet(at, title);
    let (pw, ph) = window_of(at).map_or((900, 700), |p| (p.width(), p.height()));
    w.set_default_size((pw - 60).clamp(480, 1000), (ph - 60).clamp(300, 760));
    let v = gtk::TextView::builder().editable(false).cursor_visible(false).monospace(true).left_margin(12).right_margin(12).top_margin(8).build();
    v.add_css_class("ant-diff");
    let b = v.buffer();
    let dark = DARK_UI.get();
    let tag = |n: &str, fg: &str, bg: Option<&str>| {
        let t = gtk::TextTag::builder().name(n).foreground(fg).build();
        t.set_paragraph_background(bg);
        b.tag_table().add(&t);
    };
    let pick = |d: &'static str, l: &'static str| if dark { d } else { l };
    tag("add", pick("#7ee2a0", "#116329"), Some(pick("#1a3526", "#dafbe1")));
    tag("del", pick("#ff9b9b", "#a40e26"), Some(pick("#40222a", "#ffebe9")));
    tag("hunk", pick("#6ccfd6", "#0a6c74"), None);
    tag("meta", pick("#9aa3b2", "#5c6473"), None);
    let mut at_end = b.end_iter();
    let lines: Vec<&str> = if text.is_empty() { vec!["Sin diferencias de texto."] } else { text.lines().collect() };
    for l in lines.iter().take(MAX) {
        let name = if ["+++", "---", "diff ", "index "].iter().any(|p| l.starts_with(p)) {
            "meta"
        } else {
            match l.as_bytes().first() {
                Some(b'+') => "add",
                Some(b'-') => "del",
                Some(b'@') => "hunk",
                _ => "",
            }
        };
        let line = format!("{l}\n");
        if name.is_empty() { b.insert(&mut at_end, &line) } else { b.insert_with_tags_by_name(&mut at_end, &line, &[name]) }
    }
    if lines.len() > MAX {
        b.insert(&mut at_end, &format!("… diff recortado ({} líneas)", lines.len()))
    }
    b.place_cursor(&b.start_iter());
    w.set_child(Some(&gtk::ScrolledWindow::builder().child(&v).build()));
    w.present();
    w
}

// --- Iconos

/// Iconos propios: un escritorio mínimo puede no tener ningún tema de iconos instalado.
pub fn icon(name: &'static str) -> gtk::DrawingArea {
    let a = gtk::DrawingArea::builder().content_width(16).content_height(16).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    a.set_draw_func(move |a, c, w, h| {
        let k = a.color();
        let paint = |alpha: f64| c.set_source_rgba(k.red() as f64, k.green() as f64, k.blue() as f64, k.alpha() as f64 * alpha);
        paint(1.0);
        c.translate((w - 16) as f64 / 2.0, (h - 16) as f64 / 2.0);
        c.set_line_width(1.6);
        c.set_line_cap(gtk::cairo::LineCap::Round);
        c.set_line_join(gtk::cairo::LineJoin::Round);
        let path = |points: &[(f64, f64)]| {
            points.iter().for_each(|p| c.line_to(p.0, p.1));
            let _ = c.stroke();
        };
        let dot = |x: f64, y: f64| {
            c.arc(x, y, 1.9, 0.0, std::f64::consts::TAU);
            let _ = c.fill();
        };
        match name {
            "add" => {
                path(&[(8.0, 3.0), (8.0, 13.0)]);
                path(&[(3.0, 8.0), (13.0, 8.0)])
            }
            "close" => {
                path(&[(4.5, 4.5), (11.5, 11.5)]);
                path(&[(11.5, 4.5), (4.5, 11.5)])
            }
            "pin" => {
                paint(0.75);
                [(5.5, 2.0, 5.0, 1.8), (6.3, 3.0, 3.4, 5.0), (4.0, 8.0, 8.0, 1.8), (7.4, 9.5, 1.2, 4.5)].iter().for_each(|r| c.rectangle(r.0, r.1, r.2, r.3));
                let _ = c.fill();
            }
            "panel" => {
                c.rectangle(2.0, 3.0, 12.0, 10.0);
                let _ = c.stroke();
                paint(0.6);
                c.rectangle(9.5, 3.0, 4.5, 10.0);
                let _ = c.fill();
            }
            "checked" | "unchecked" => {
                c.rectangle(2.5, 2.5, 11.0, 11.0);
                let _ = c.stroke();
                if name == "checked" {
                    c.set_line_width(2.0);
                    path(&[(5.0, 8.2), (7.2, 10.5), (11.0, 5.5)])
                }
            }
            "undo" => {
                path(&[(6.0, 3.0), (3.0, 6.0), (6.0, 9.0)]);
                c.move_to(3.0, 6.0);
                c.line_to(9.5, 6.0);
                c.arc(9.5, 9.5, 3.5, -std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);
                c.line_to(6.0, 13.0);
                let _ = c.stroke();
            }
            "branch" => {
                path(&[(4.5, 3.5), (4.5, 12.5)]);
                c.move_to(11.5, 4.5);
                c.curve_to(11.5, 9.0, 4.5, 7.0, 4.5, 11.0);
                let _ = c.stroke();
                [(4.5, 3.0), (4.5, 13.0), (11.5, 3.5)].iter().for_each(|p| dot(p.0, p.1))
            }
            _ => {}
        }
    });
    a
}

// --- Menús

/// Texto que GTK entiende como atajo, para mostrarlo en los menús.
fn accelerator(t: &KeyTrigger) -> String {
    let mut s = String::new();
    for (bit, name) in [(CTRL, "<Control>"), (SHIFT, "<Shift>"), (ALT, "<Alt>"), (CMD, "<Super>")] {
        if t.mods & bit != 0 {
            s += name
        }
    }
    let named = |k: &str| {
        Some(match k {
            "up" => "Up", "down" => "Down", "left" => "Left", "right" => "Right", "home" => "Home", "end" => "End",
            "pageup" => "Page_Up", "pagedown" => "Page_Down", "enter" => "Return", "tab" => "Tab", "escape" => "Escape",
            "backspace" => "BackSpace", "delete" => "Delete", "insert" => "Insert", "space" => "space",
            _ => return None,
        })
    };
    let mut c = t.key.chars();
    s + &match (named(&t.key), c.next(), c.next()) {
        (Some(n), ..) => n.to_string(),
        (_, Some(ch), None) => unsafe { <gdk::Key as glib::translate::FromGlib<u32>>::from_glib(gdk::unicode_to_keyval(ch as u32)) }.name().map(|n| n.to_string()).unwrap_or_default(),
        _ => t.key.to_uppercase(),
    }
}
pub fn menu(c: &Config, sections: &[&[(&str, &str)]]) -> gio::Menu {
    let m = gio::Menu::new();
    for s in sections {
        let part = gio::Menu::new();
        for (title, action) in *s {
            let i = gio::MenuItem::new(Some(title), None);
            i.set_action_and_target_value(Some("app.do"), Some(&action.to_variant()));
            let t = c.keybinds.iter().filter(|(_, a)| *a == action || **a == format!("{action}:1")).map(|(t, _)| t);
            if let Some(t) = t.min_by_key(|t| (t.mods.count_ones(), t.key == "=", t.key.clone())) {
                i.set_attribute_value("accel", Some(&accelerator(t).to_variant()))
            }
            part.append_item(&i)
        }
        m.append_section(None, &part)
    }
    m
}
/// `card`: título y acción, del grupo `card`, de lo que se puede hacer con la tarjeta bajo el ratón.
pub fn context_menu(c: &Config, card: &[(&str, &str, Option<&str>)]) -> gio::Menu {
    let m = menu(c, &[
        &[("Copiar", "copy_to_clipboard"), ("Pegar", "paste_from_clipboard")],
        &[("Dividir a la derecha", "new_split:right"), ("Dividir abajo", "new_split:down")],
        &[("Limpiar", "clear_screen"), ("Reiniciar terminal", "reset")],
        &[("Cerrar panel", "close_surface")],
    ]);
    if !card.is_empty() {
        let part = gio::Menu::new();
        card.iter().for_each(|(title, action, _)| part.append(Some(title), Some(&format!("card.{action}"))));
        m.insert_section(1, None, &part)
    }
    m
}
/// Ayuda en un elemento de un menú: el modelo no la admite.
pub fn explain(menu: &gtk::Widget, title: &str, text: Option<&str>) {
    let mut next = menu.first_child();
    while let Some(w) = next {
        if w.find_property("text").is_some_and(|p| p.value_type() == String::static_type()) && w.property::<Option<String>>("text").as_deref() == Some(title) {
            w.set_tooltip_text(text)
        }
        explain(&w, title, text);
        next = w.next_sibling()
    }
}
pub fn main_menu(c: &Config) -> gio::Menu {
    let m = menu(c, &[
        &[("Nueva ventana", "new_window"), ("Nueva pestaña", "new_tab")],
        &[("Dividir a la derecha", "new_split:right"), ("Dividir abajo", "new_split:down"), ("Ampliar panel", "toggle_split_zoom"), ("Igualar paneles", "equalize_splits")],
        &[("Buscar…", "start_search"), ("Panel Git", "toggle_git_panel"), ("Limpiar", "clear_screen"), ("Pantalla completa", "toggle_fullscreen")],
        &[("Aumentar texto", "increase_font_size"), ("Reducir texto", "decrease_font_size"), ("Tamaño original", "reset_font_size")],
        &[("Abrir configuración", "open_config"), ("Recargar configuración", "reload_config")],
    ]);
    let tab = menu(c, &[&[("Renombrar…", "rename_tab"), ("Fijar o soltar", "toggle_tab_pin")], &[("Cerrar pestaña", "close_tab")]]);
    let mut colors: Vec<(&str, String)> = TabColor::ALL.iter().map(|k| (k.label(), format!("tab_color:{}", k.id()))).collect();
    colors.push(("Ninguno", "tab_color:none".into()));
    let colors: Vec<(&str, &str)> = colors.iter().map(|(t, a)| (*t, a.as_str())).collect();
    tab.append_submenu(Some("Color"), &menu(c, &[&colors]));
    let place = gio::Menu::new();
    for (title, id) in [("Arriba", "top"), ("A la izquierda", "left"), ("A la derecha", "right")] {
        place.append(Some(title), Some(&format!("app.tab-position::{id}")))
    }
    let tabs = gio::Menu::new();
    tabs.append_submenu(Some("Pestaña"), &tab);
    tabs.append_submenu(Some("Barra de pestañas"), &place);
    m.insert_section(1, None, &tabs);
    let end = gio::Menu::new();
    end.append(Some("Acerca de antTerm"), Some("app.about"));
    let quit = gio::MenuItem::new(Some("Salir"), None);
    quit.set_action_and_target_value(Some("app.do"), Some(&"quit".to_variant()));
    end.append_item(&quit);
    m.append_section(None, &end);
    m
}
