use crate::session::{home, is_executable, login_shell};
use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub type Env = Vec<(String, String)>;

#[derive(Clone, Debug, Default)]
pub struct CommandResult {
    pub status: i32,
    pub out: Vec<u8>,
    pub err: String,
    pub timed_out: bool,
}
impl CommandResult {
    pub fn failure(status: i32, err: impl Into<String>) -> Self {
        CommandResult { status, err: err.into(), ..Default::default() }
    }
    pub fn ok(&self) -> bool {
        self.status == 0 && !self.timed_out
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }
    pub fn line(&self) -> String {
        self.text().trim().into()
    }
    /// Mensaje legible para mostrar al usuario.
    pub fn message(&self) -> String {
        if self.timed_out {
            return "La operación tardó demasiado y se canceló.".into();
        }
        let e = self.err.lines().filter(|l| !l.starts_with("hint:")).collect::<Vec<_>>().join("\n");
        let m = if e.trim().is_empty() { self.line() } else { e.trim().into() };
        if m.is_empty() { format!("El comando terminó con código {}.", self.status) } else { m }
    }
}

const PLACES: [&'static str; 7] = [
    "/opt/homebrew/bin", "/usr/local/bin", "/run/current-system/sw/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin",
];

/// Busca un ejecutable en el PATH y en las ubicaciones habituales (una app gráfica no hereda el PATH del shell).
pub fn find(name: &str) -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_default();
    // Las entradas relativas se ignoran: dependerían de la carpeta actual.
    let path = path.split(':').filter(|d| d.starts_with('/'));
    // En macOS se prefiere Homebrew: desde Finder el PATH solo trae los de /usr/bin.
    let dirs: Vec<&str> = if cfg!(target_os = "macos") { PLACES.into_iter().chain(path).collect() } else { path.chain(PLACES).collect() };
    let found = dirs.into_iter().map(|d| format!("{d}/{name}")).find(|p| is_executable(p) && !std::path::Path::new(p).is_dir());
    found
}

/// PATH del shell de inicio de sesión, para que los hooks encuentren node, python, etc.
pub fn login_path() -> &'static str {
    static P: OnceLock<String> = OnceLock::new();
    P.get_or_init(|| {
        let r = run(&login_shell(), &["-ilc", "printf '\\n__ANTS__%s\\n' \"$PATH\""], &home(), &[], None, 4.0);
        let text = r.text();
        let found = text.lines().rev().find_map(|l| l.strip_prefix("__ANTS__")).filter(|p| p.contains('/'));
        let own = std::env::var("PATH").unwrap_or_default();
        found.into_iter().map(String::from).chain((!own.is_empty()).then_some(own)).chain([PLACES.join(":")]).collect::<Vec<_>>().join(":")
    })
}

/// Ejecuta sin shell (argumentos literales) y bloquea hasta terminar. No llamar en el hilo de la interfaz.
pub fn run<S: AsRef<str>>(path: &str, args: &[S], dir: &str, env: &[(String, String)], input: Option<&str>, timeout: f64) -> CommandResult {
    let mut c = Command::new(path);
    c.args(args.iter().map(|a| a.as_ref())).current_dir(dir).envs(env.iter().map(|(k, v)| (k, v)));
    c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Sesión propia: no compite por el terminal desde el que se abrió la app y se puede cancelar entera.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = match c.spawn() {
        Ok(p) => p,
        Err(e) => return CommandResult::failure(127, e.to_string()),
    };
    if let (Some(mut w), Some(text)) = (child.stdin.take(), input.map(String::from)) {
        std::thread::spawn(move || w.write_all(text.as_bytes()));
    }
    let (tx, rx) = channel();
    let read = |mut from: Box<dyn Read + Send>| {
        let (data, tx) = (Arc::new(Mutex::new(Vec::new())), tx.clone());
        let sink = data.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16384];
            while let Ok(n @ 1..) = from.read(&mut buf) {
                sink.lock().unwrap().extend_from_slice(&buf[..n])
            }
            let _ = tx.send(());
        });
        data
    };
    let out = read(Box::new(child.stdout.take().unwrap()));
    let err = read(Box::new(child.stderr.take().unwrap()));

    let pid = child.id() as i32;
    let (done_tx, done) = channel();
    std::thread::spawn(move || done_tx.send(child.wait()));
    let mut timed_out = false;
    let mut status = done.recv_timeout(Duration::from_secs_f64(timeout)).ok();
    for sig in [libc::SIGTERM, libc::SIGKILL] {
        if status.is_none() {
            timed_out = true;
            unsafe { libc::killpg(pid, sig) };
            status = done.recv_timeout(Duration::from_secs(2)).ok()
        }
    }
    // Un nieto en segundo plano (p. ej. ssh ControlPersist) puede retener la tubería.
    let end = Instant::now() + Duration::from_secs(1);
    for _ in 0..2 {
        if rx.recv_timeout(end.saturating_duration_since(Instant::now())).is_err() {
            break;
        }
    }
    let take = |d: Arc<Mutex<Vec<u8>>>| std::mem::take(&mut *d.lock().unwrap());
    let status = status.and_then(|s| s.ok()).map_or(-1, |s| s.code().unwrap_or(128 + s.signal().unwrap_or(0)));
    CommandResult { status, out: take(out), err: String::from_utf8_lossy(&take(err)).into_owned(), timed_out }
}
