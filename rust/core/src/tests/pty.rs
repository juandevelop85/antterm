//! Programas reales dentro de un PTY real.
use crate::input::CTRL;
use crate::*;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Exit(Mutex<Sender<i32>>);
impl SessionHandler for Exit {
    fn exit(&self, code: i32) {
        let _ = self.0.lock().unwrap().send(code);
    }
}
struct Harness {
    s: Arc<Session>,
    exit: Receiver<i32>,
}
impl Drop for Harness {
    fn drop(&mut self) {
        self.s.terminate()
    }
}
const LANG: &str = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
fn start(cmd: &[&str]) -> Harness {
    let (tx, exit) = channel();
    let mut o = SessionOptions { command: Some(cmd.iter().map(|s| s.to_string()).collect()), directory: Some("/tmp".into()), ..Default::default() };
    for (k, v) in [("LANG", LANG), ("PS1", "LISTO> "), ("LESSHISTFILE", "-"), ("BASH_SILENCE_DEPRECATION_WARNING", "1")] {
        o.environment.insert(k.into(), v.into());
    }
    Harness { s: Session::start(o, Exit(Mutex::new(tx)), |_| {}).unwrap(), exit }
}
fn shell() -> Harness {
    let h = if cfg!(target_os = "macos") { start(&["/bin/zsh", "-f", "-i"]) } else { start(&["/bin/bash", "--norc", "--noprofile", "-i"]) };
    h.text("LISTO>");
    h
}
impl Harness {
    fn wait(&self, what: &str, cond: impl Fn(&Terminal) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !self.s.with(|t| cond(t)) {
            assert!(Instant::now() < end, "Tiempo agotado: {what}\n{}", self.screen());
            std::thread::sleep(Duration::from_millis(10))
        }
    }
    fn screen(&self) -> String {
        self.s.with(|t| t.screen_text())
    }
    fn text(&self, s: &str) {
        self.wait(s, |t| t.screen_text().contains(s))
    }
    fn write(&self, s: &str) {
        self.s.write(s.as_bytes().to_vec())
    }
    fn key(&self, k: Key, m: u8) {
        self.s.send(&KeyInput::new(k, m))
    }
    fn code(&self) -> i32 {
        self.exit.recv_timeout(Duration::from_secs(8)).expect("no terminó")
    }
}
fn exists(p: &str) -> bool {
    std::path::Path::new(p).exists()
}

#[test]
fn shell_interactive() {
    let h = shell();
    h.write("tty; echo $((6*7)) $TERM ñandú日本; stty size\r");
    h.text(if cfg!(target_os = "macos") { "/dev/ttys" } else { "/dev/pts/" });
    h.text("42 xterm-256color ñandú日本");
    h.text("24 80");
    h.s.resize(101, 33, (8, 16));
    h.write("stty size\r");
    h.text("33 101");
    h.write("exit 7\r");
    assert_eq!(h.code(), 7);
}
#[test]
fn ctrl_c_and_editing() {
    let h = shell();
    h.write("sleep 100\r");
    let end = Instant::now() + Duration::from_secs(5);
    while !h.s.is_busy() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20))
    }
    assert!(h.s.is_busy() && h.s.foreground_name().is_some());
    std::thread::sleep(Duration::from_millis(100));
    h.key(Key::Char('c'), CTRL);
    h.write("echo st=$?\r");
    h.text("st=130");
    assert!(!h.s.is_busy());
    h.write("echo abX");
    h.key(Key::Backspace, 0);
    h.write("c\r");
    h.text("\nabc");
    h.key(Key::Up, 0);
    h.wait("historial", |t| t.row_text(t.cursor_y()).ends_with("echo abc"));
}
#[test]
fn bracketed_paste_does_not_run() {
    let h = shell();
    h.wait("2004", |t| t.modes().bracketed_paste);
    h.s.paste("echo uno\necho dos");
    h.text("echo dos");
    std::thread::sleep(Duration::from_millis(100));
    assert!(!h.screen().contains("\nuno"));
    h.write("\r");
    h.text("\nuno\ndos");
}
#[test]
fn vim() {
    let h = start(&["/usr/bin/vim", "-u", "NONE", "-i", "NONE", "-n"]);
    h.wait("alt", |t| t.is_alt());
    h.text("~");
    h.write("ihola ñ 日本");
    h.key(Key::Escape, 0);
    h.write("yyp:set number\r");
    h.text("  2 hola ñ 日本");
    h.s.resize(60, 12, (8, 16));
    // En el texto y no con `:echo`: si vim procesa tarde el cambio de tamaño, al redibujar borra el
    // mensaje. Se repite porque la primera orden puede llegarle antes que la señal.
    let end = Instant::now() + Duration::from_secs(8);
    while !h.screen().contains("60 12") {
        assert!(Instant::now() < end, "vim no ve el tamaño nuevo\n{}", h.screen());
        h.write(":call setline(1, &columns.' '.&lines)\r");
        std::thread::sleep(Duration::from_millis(200))
    }
    h.write(":q!\r");
    assert_eq!(h.code(), 0);
    assert!(h.s.with(|t| !t.is_alt()));
}
#[test]
fn neovim() {
    let Some(nvim) = crate::git::find("nvim") else { return eprintln!("omitida: no hay nvim") };
    let h = start(&[&nvim, "--clean", "-n", "-i", "NONE"]);
    h.wait("alt", |t| t.is_alt());
    h.text("~");
    h.write("iprueba");
    h.key(Key::Escape, 0);
    h.write(":echo 'tc' &termguicolors\r");
    h.text("tc 1");
    h.key(Key::Char('w'), CTRL);
    h.write("v");
    h.wait("split", |t| t.row_text(0).contains('│'));
    h.write(":qa!\r");
    assert_eq!(h.code(), 0);
}
#[test]
fn less() {
    let f = format!("/tmp/ant-less-{}.txt", std::process::id());
    std::fs::write(&f, (1..=200).map(|i| format!("linea {i}\n")).collect::<String>()).unwrap();
    let h = start(&["/usr/bin/less", &f]);
    h.text("linea 23");
    h.key(Key::PageDown, 0);
    h.text("linea 46");
    h.write("/linea 150\r");
    h.wait("150", |t| t.row_text(0) == "linea 150");
    h.write("q");
    assert_eq!(h.code(), 0);
    std::fs::remove_file(f).unwrap();
}
#[test]
fn top() {
    if !exists("/usr/bin/top") {
        return eprintln!("omitida: no hay top");
    }
    let h = if cfg!(target_os = "macos") { start(&["/usr/bin/top", "-s", "1"]) } else { start(&["/usr/bin/top", "-d", "1"]) };
    h.text("COMMAND");
    h.write("q");
    assert_eq!(h.code(), 0);
}
#[test]
fn curses_python() {
    let py = "import curses\ndef m(s):\n curses.mousemask(-1); s.keypad(1); s.box(); s.addstr(1,2,'curses ok'); s.refresh()\n while 1:\n  k=s.getch()\n  if k==ord('q'): return\n  s.addstr(2,2,curses.keyname(k).decode()+'      '); s.refresh()\ncurses.wrapper(m)";
    let h = start(&["/usr/bin/env", "python3", "-c", py]);
    h.text("curses ok");
    h.text("┌─");
    h.key(Key::Left, 0);
    h.text("KEY_LEFT");
    h.key(Key::F(5), 0);
    h.text("KEY_F(5)");
    h.write("q");
    assert_eq!(h.code(), 0);
}
#[test]
fn flood_keeps_last_lines() {
    let h = start(&["/usr/bin/seq", "1", "200000"]);
    assert_eq!(h.code(), 0);
    h.s.with(|t| assert!(t.scrollback_count() == 10_000 && t.row_text(22) == "200000"));
}
#[test]
fn big_paste_does_not_deadlock() {
    let h = start(&["/bin/sh", "-c", "stty raw -echo; echo go; head -c 300000 | wc -c"]);
    h.text("go");
    h.s.write(vec![b'a'; 300_000]);
    h.text("300000");
}
#[test]
fn cwd_and_terminate() {
    let h = shell();
    h.write("cd /usr/share; echo ya\r");
    h.text("\nya");
    assert_eq!(h.s.working_directory().as_deref(), Some("/usr/share"));
    h.s.terminate();
    h.code();
}
#[test]
fn bad_command() {
    assert_eq!(start(&["/no/existe"]).code(), 127);
}
/// Un proceso en segundo plano que retiene el PTY no debe impedir que se detecte la salida del shell.
#[test]
fn background_child_does_not_hide_exit() {
    let h = start(&["/bin/sh", "-c", "trap '' HUP; sleep 6 & echo fin; exit 3"]);
    let t = Instant::now();
    assert_eq!(h.code(), 3);
    assert!(t.elapsed() < Duration::from_secs(3) && h.screen().contains("fin"));
}
/// La interfaz obtiene el cerrojo pronto aunque la salida sea continua.
#[test]
fn ui_lock_is_not_starved() {
    let h = start(&["/usr/bin/yes", "abcdefghijklmnopqrstuvwxyz"]);
    h.text("xyz");
    let mut worst = Duration::ZERO;
    for _ in 0..100 {
        let t = Instant::now();
        h.s.with(|t| t.cursor_x());
        worst = worst.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(2))
    }
    assert!(worst < Duration::from_millis(60), "peor espera: {worst:?}");
}
