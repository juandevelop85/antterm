//! Programas reales dentro de un PTY real.
use crate::input::CTRL;
use crate::*;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) struct Exit(pub Mutex<Sender<i32>>);
impl SessionHandler for Exit {
    fn exit(&self, code: i32) {
        let _ = self.0.lock().unwrap().send(code);
    }
}
pub(super) struct Harness {
    pub s: Arc<Session>,
    pub exit: Receiver<i32>,
}
impl Drop for Harness {
    fn drop(&mut self) {
        self.s.terminate()
    }
}
pub(super) const LANG: &str = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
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
    pub fn wait(&self, what: &str, cond: impl Fn(&Terminal) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !self.s.with(|t| cond(t)) {
            assert!(Instant::now() < end, "Tiempo agotado: {what}\n{}", self.screen());
            std::thread::sleep(Duration::from_millis(10))
        }
    }
    pub fn screen(&self) -> String {
        self.s.with(|t| t.screen_text())
    }
    pub fn text(&self, s: &str) {
        self.wait(s, |t| t.screen_text().contains(s))
    }
    pub fn write(&self, s: &str) {
        self.s.write(s.as_bytes().to_vec())
    }
    pub fn key(&self, k: Key, m: u8) {
        self.s.send(&KeyInput::new(k, m))
    }
    pub fn code(&self) -> i32 {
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
struct Count(Arc<AtomicUsize>, Mutex<Sender<i32>>);
impl SessionHandler for Count {
    fn output(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn exit(&self, code: i32) {
        let _ = self.1.lock().unwrap().send(code);
    }
}
/// Un guion de `sh` con tarjetas. Devuelve también cuántas veces se avisó de salida nueva.
fn cards(script: &str, lookup: impl Fn(&Path) -> Option<String> + Send + 'static) -> (Harness, Arc<AtomicUsize>) {
    let (tx, exit) = channel();
    // p carpeta: prompt. c: ejecuta x. d: termina.
    let script = format!(
        r"stty -echo
p() {{ printf '\033]7;file://mac%s\007\033]133;A;k=c\007$ \033]133;B;k=c\007' $1; }}
c() {{ printf 'x\r\n\033]133;C;k=c;cmd=x\007'; }}
d() {{ printf '\033]133;D;k=c;e=0\007'; }}
{script}"
    );
    let o = SessionOptions { command: Some(["/bin/sh", "-c", &script].map(String::from).into()), ..Default::default() };
    let s = Session::open(o, |t| {
        t.enable_cards("c".into());
        t.set_cards_visible(true)
    });
    let (s, n) = (s.unwrap(), Arc::new(AtomicUsize::new(0)));
    s.run_with(Count(n.clone(), Mutex::new(tx)), lookup).unwrap();
    (Harness { s, exit }, n)
}
fn branches(h: &Harness) -> Vec<Option<String>> {
    h.s.with(|t| t.cards().filter(|c| c.command.is_some()).map(|c| c.branch.clone()).collect())
}
fn name(p: &Path) -> Option<String> {
    Some(p.file_name()?.to_str()?.into())
}
/// Cada tarjeta enseña la rama en la que empezó, aunque el comando la cambie.
#[test]
fn rama_de_cada_tarjeta() {
    let dir = std::env::temp_dir().join(format!("ant-rama-{}", std::process::id()));
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let d = dir.to_str().unwrap();
    let (h, _) = cards(&format!("p {d}; read x; echo 'ref: refs/heads/otra' > {d}/.git/HEAD; c; d; p {d}; c; d; p /no/existe; c; echo fin; sleep 5"), crate::git::head::current);
    h.wait("primera rama", |t| t.cards().any(|c| c.branch.as_deref() == Some("main")));
    h.write("\n");
    h.text("fin");
    h.wait("segunda rama", |t| t.cards().any(|c| c.branch.as_deref() == Some("otra")));
    assert_eq!(branches(&h), [Some("main".into()), Some("otra".into()), None]);
    std::fs::remove_dir_all(&dir).unwrap()
}
#[test]
fn rama_lenta_no_retrasa_la_salida() {
    let (open, gate) = channel::<()>();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let log = calls.clone();
    let (h, outputs) = cards("p /lenta; c; echo uno; read x; d; i=0; while [ $i -lt 60 ]; do i=$((i+1)); p /r$i; c; d; done; p /ultima; c; echo fin; sleep 5", move |p| {
        log.lock().unwrap().push(std::thread::current().id());
        if p == Path::new("/lenta") {
            gate.recv().ok()?;
        }
        name(p)
    });
    h.text("uno");
    h.write("\n");
    h.text("fin");
    // Todo salió con la búsqueda aún parada, y sin más salida no hay más avisos.
    assert!(calls.lock().unwrap().len() == 1 && branches(&h).iter().all(|b| b.is_none()));
    std::thread::sleep(Duration::from_millis(150));
    let before = outputs.load(Ordering::SeqCst);
    open.send(()).unwrap();
    h.wait("última rama", |t| t.cards().next_back().unwrap().branch.as_deref() == Some("ultima"));
    let end = Instant::now() + Duration::from_secs(2);
    while outputs.load(Ordering::SeqCst) == before {
        assert!(Instant::now() < end, "el resultado tardío no avisó");
        std::thread::sleep(Duration::from_millis(5))
    }
    h.s.with(|t| assert!(t.cards().all(|c| c.branch.as_ref().is_none_or(|b| format!("/{b}") == c.directory))));
    assert_eq!(branches(&h)[0].as_deref(), Some("lenta"));
    let calls = calls.lock().unwrap();
    assert!(calls.len() <= 20 && calls.iter().all(|id| *id == calls[0]), "{}", calls.len())
}
#[test]
fn rama_atascada_no_retiene_la_sesion() {
    let (open, gate) = channel::<()>();
    let (alive, ended) = channel::<()>();
    // Sin esperar a que empiece, el shell podría acabar antes y no habría nada atascado.
    let (h, _) = cards("p /lenta; c; echo uno; read x; exit 3", move |_| {
        let _ = alive.send(());
        gate.recv().ok()?;
        None
    });
    h.text("uno");
    ended.recv_timeout(Duration::from_secs(8)).unwrap();
    h.write("\n");
    assert_eq!(h.code(), 3);
    let s = Arc::downgrade(&h.s);
    drop(h);
    let end = Instant::now() + Duration::from_secs(4);
    while s.strong_count() > 0 {
        assert!(Instant::now() < end, "algo retiene la sesión");
        std::thread::sleep(Duration::from_millis(10))
    }
    // Al soltarse la búsqueda, su hilo termina.
    open.send(()).unwrap();
    assert_eq!(ended.recv_timeout(Duration::from_secs(4)), Err(std::sync::mpsc::RecvTimeoutError::Disconnected))
}
/// La app de Mac no ignora SIGPIPE: avisar a un lector que ya cerró la mataría. Se prueba en otro proceso.
#[test]
fn cerrar_durante_una_busqueda_no_mata_la_app() {
    const CHILD: &str = "ANT_PRUEBA_SIGPIPE";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::pty::cerrar_durante_una_busqueda_no_mata_la_app"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}\n{}", out.status, String::from_utf8_lossy(&out.stdout));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
        return;
    }
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let open = || (0..1024).filter(|fd| unsafe { libc::fcntl(*fd, libc::F_GETFD) } >= 0).count();
    let before = open();
    let runs = Arc::new(AtomicUsize::new(0));
    for i in 0..5000 {
        let n = runs.clone();
        let mut b = crate::branches::Branches::new(move |p: &Path| {
            n.fetch_add(1, Ordering::SeqCst);
            name(p)
        });
        b.request(vec![(i, "/a".into())]);
        // Se cierra en momentos distintos de la búsqueda.
        for _ in 0..i % 50 * 40 {
            std::hint::spin_loop()
        }
    }
    // Los hilos terminan y sueltan sus descriptores.
    let end = Instant::now() + Duration::from_secs(5);
    while open() > before || Arc::strong_count(&runs) > 1 {
        assert!(Instant::now() < end, "quedan {} descriptores y {} hilos", open() - before, Arc::strong_count(&runs) - 1);
        std::thread::sleep(Duration::from_millis(5))
    }
    assert!(runs.load(Ordering::SeqCst) > 0)
}
