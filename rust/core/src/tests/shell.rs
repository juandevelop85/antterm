//! El shell de inicio de sesión, con sus archivos en un HOME temporal: zsh en macOS y bash en el contenedor de Linux.
//! `linux/test.sh` las repite allí con dos usuarios que entran con zsh y con fish.
use super::pty::{Exit, Harness, LANG};
use crate::input::CTRL;
use crate::*;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// El valor que corresponde al shell que se prueba.
fn by<T>(zsh: T, bash: T, fish: T) -> T {
    match session::login_shell().rsplit('/').next() {
        Some("zsh") => zsh,
        Some("bash") => bash,
        Some("fish") => fish,
        other => panic!("no hay pruebas para el shell de inicio de sesión: {other:?}"),
    }
}
fn is_fish() -> bool {
    by(false, false, true)
}
fn rc_file() -> &'static str {
    by(".zshrc", ".bash_profile", ".config/fish/config.fish")
}
/// Una orden que termina con ese código.
fn exit(code: i32) -> String {
    by(format!("(exit {code})"), format!("(exit {code})"), format!("sh -c 'exit {code}'"))
}

struct Home(PathBuf);
impl Home {
    fn new(rc: &str) -> Home {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("ant-shell-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(dir.join(if is_fish() { ".config/fish/conf.d" } else { "" })).unwrap();
        // macOS enlaza /var con /private/var.
        let h = Home(dir.canonicalize().unwrap());
        let prompt = by("PS1='$ '", "PS1='$ '", "function fish_prompt; echo -n '$ '; end; set -g fish_greeting");
        h.write(rc_file(), &format!("{prompt}\n{rc}\n"));
        h
    }
    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap()
    }
    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join(name)).ok()
    }
    /// Contenido y fecha de cada archivo, salvo la caché de antTerm.
    fn files(&self) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, (Vec<u8>, SystemTime)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.ends_with("Caches/antterm") || p.ends_with(".cache/antterm") {
                } else if p.is_dir() {
                    walk(&p, out)
                } else {
                    out.insert(p.clone(), (std::fs::read(&p).unwrap(), e.metadata().unwrap().modified().unwrap()));
                }
            }
        }
        let mut v = BTreeMap::new();
        walk(&self.0, &mut v);
        v
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Sh {
    h: Harness,
    /// Tarjeta del último prompt atendido.
    prompt: Cell<u32>,
}
impl Drop for Sh {
    /// Espera a que el shell termine: podría escribir en su carpeta después de borrarla.
    fn drop(&mut self) {
        self.s.terminate();
        let _ = self.exit.recv_timeout(Duration::from_secs(4));
    }
}
impl std::ops::Deref for Sh {
    type Target = Harness;
    fn deref(&self) -> &Harness {
        &self.h
    }
}
fn open(home: &Home, cards: bool, env: &[(&str, &str)]) -> Sh {
    let (tx, exit) = channel();
    let dir = home.0.to_str().unwrap();
    let mut o = SessionOptions { directory: Some(dir.into()), cards, ..Default::default() };
    for (k, v) in [("HOME", dir), ("LANG", LANG), ("XDG_CACHE_HOME", "")].iter().chain(env) {
        o.environment.insert(k.to_string(), v.to_string());
    }
    let s = Session::start(o, Exit(Mutex::new(tx)), |t| t.set_cards_visible(true)).unwrap();
    Sh { h: Harness { s, exit }, prompt: Cell::new(0) }
}
/// Arranca bash con el `ant.bash` que haya en `home`.
fn bash_with(home: &Home) -> Sh {
    let (dir, script) = (home.0.to_str().unwrap(), home.0.join("ant.bash"));
    if home.read("abrir").is_none() {
        home.write("abrir", "exec -a -bash /bin/bash --posix\n")
    }
    let (tx, exit) = channel();
    let mut o = SessionOptions { command: Some(vec!["/bin/bash".into(), format!("{dir}/abrir")]), ..Default::default() };
    let env = [("HOME", dir), ("ANTTERM_KEY", "clave"), ("ENV", script.to_str().unwrap())];
    o.environment.extend(env.map(|(k, v)| (k.into(), v.into())));
    let s = Session::start(o, Exit(Mutex::new(tx)), |t| {
        t.enable_cards("clave".into());
        t.set_cards_visible(true)
    });
    Sh { h: Harness { s: s.unwrap(), exit }, prompt: Cell::new(0) }
}
fn start(home: &Home) -> Sh {
    let sh = open(home, true, &[]);
    sh.ready();
    sh
}
impl Sh {
    /// Espera un prompt nuevo.
    fn ready(&self) {
        self.wait("prompt nuevo", |t| {
            t.cards().next_back().is_some_and(|c| c.state == CardState::Writing && c.input.is_some() && c.id > self.prompt.get())
        });
        self.prompt.set(self.s.with(|t| t.cards().next_back().unwrap().id))
    }
    /// Escribe, espera al prompt siguiente y devuelve la última tarjeta acabada.
    fn run(&self, keys: &str) -> Card {
        self.write(&format!("{keys}\r"));
        self.ready();
        self.done().pop().unwrap_or_else(|| panic!("sin tarjeta: {keys}\n{}", self.screen()))
    }
    fn done(&self) -> Vec<Card> {
        self.s.with(|t| t.cards().filter(|c| c.state == CardState::Done).cloned().collect())
    }
    fn output(&self, c: &Card) -> String {
        self.s.with(|t| t.card_text(c.id, CardAction::CopyOutput)).unwrap_or_default().trim_end().into()
    }
    fn visible(&self) -> String {
        self.shown(None)
    }
    /// Lo que se ve, o solo lo de una tarjeta.
    fn shown(&self, only: Option<&Card>) -> String {
        self.s.with(|t| {
            let first = t.first_abs();
            let mut s = String::new();
            for y in (first..first + t.total_lines()).filter(|y| only.is_none_or(|c| t.card_at(*y).is_some_and(|n| n.id == c.id))) {
                if let Some((a, b)) = t.visible_columns(y) {
                    t.line(y).unwrap().cells.iter().take(b).skip(a).for_each(|c| c.push_text(&mut s));
                    s.push('\n')
                }
            }
            s
        })
    }
    fn active(&self) -> bool {
        self.s.with(|t| t.cards_active())
    }
    fn interrupt(&self) {
        self.key(Key::Char('c'), CTRL);
        self.ready()
    }
    /// Espera a que el shell acabe de redibujar su prompt, que puede contar como otro.
    fn settle(&self) {
        std::thread::sleep(Duration::from_millis(400));
        self.prompt.set(0);
        self.ready()
    }
    /// Escribe algo y lo cancela. fish vacía la línea y sigue en el mismo prompt.
    fn cancel(&self, text: &str) {
        self.write(text);
        self.text(text);
        self.key(Key::Char('c'), CTRL);
        if is_fish() { self.wait("línea vacía", |t| !t.screen_text().contains(text)) } else { self.ready() }
    }
}
fn wait_file(home: &Home, name: &str) -> String {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        match home.read(name).filter(|s| s.ends_with("fin\n")) {
            Some(s) => return s,
            None => assert!(Instant::now() < end, "no se escribió {name}"),
        }
        std::thread::sleep(Duration::from_millis(10))
    }
}
/// A la tarjeta puede faltarle salida: solo se copia o se repite su comando.
fn incomplete(sh: &Sh, command: &str, status: i32, timed: bool) {
    use CardAction::*;
    let c = sh.done().into_iter().find(|c| c.command.as_deref() == Some(command)).unwrap_or_else(|| panic!("{command}\n{}", sh.screen()));
    assert!((c.incomplete, c.status, c.duration.is_some()) == (true, Some(status), timed), "{c:?}\n{}", sh.screen());
    let text = [CopyCommand, Repeat, CopyOutput, CopyAll].map(|a| sh.s.with(|t| t.card_text(c.id, a)));
    assert_eq!(text, [Some(command.into()), Some(command.into()), None, None]);
    let buttons = sh.s.with(|t| t.card_header(c.id, true, Instant::now())).unwrap().buttons;
    assert!(buttons.iter().any(|b| b.action == CopyOutput && !b.enabled))
}
fn ok(c: &Card, command: &str) {
    assert_eq!((c.command.as_deref(), c.status), (Some(command), Some(0)))
}

/// Un shell que aún termina guarda su historial: hay que esperarlo para que no rehaga la carpeta.
#[test]
fn no_quedan_carpetas() {
    let dirs = Mutex::new(Vec::new());
    let test = |fail: bool| {
        let home = Home::new(by(
            "HISTFILE=~/historial SAVEHIST=100; zshexit() { sleep 0.2; mkdir -p ~; echo > ~/tarde }",
            "trap 'sleep 0.2; mkdir -p ~; echo > ~/tarde' EXIT",
            "function f --on-event fish_exit; sleep 0.2; mkdir -p ~; echo > ~/tarde; end",
        ));
        dirs.lock().unwrap().push(home.0.clone());
        let sh = start(&home);
        sh.run("true");
        assert!(!fail, "fallo a propósito")
    };
    test(false);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| test(true))).is_err());
    std::thread::sleep(Duration::from_millis(600));
    assert!(dirs.lock().unwrap().iter().all(|d| !d.exists()))
}
#[test]
fn ciclo_completo() {
    let home = Home::new("");
    let sh = start(&home);
    assert!(sh.active());
    ok(&sh.run("true"), "true");
    let c = sh.run("false");
    assert_eq!((c.command.as_deref(), c.status, c.directory.as_str()), (Some("false"), Some(1), home.0.to_str().unwrap()));
    sh.write("sleep 9\r");
    sh.wait("en marcha", |t| t.cards().next_back().unwrap().state == CardState::Running);
    let end = Instant::now() + Duration::from_secs(5);
    while !sh.s.is_busy() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5))
    }
    sh.interrupt();
    let c = sh.done().pop().unwrap();
    assert_eq!((c.command.as_deref(), c.status), (Some("sleep 9"), Some(130)));
    // Sin comando no hay tarjeta, ni con texto cancelado.
    sh.run("");
    sh.cancel("cancelada");
    assert_eq!(sh.done().len(), 3);
    assert!(!sh.visible().contains("cancelada"), "{}", sh.visible());
    let c = sh.run(by("for i in 1 2\rdo echo n$i\rdone", "for i in 1 2\rdo echo n$i\rdone", "for i in 1 2\recho n$i\rend"));
    ok(&c, by("for i in 1 2\ndo echo n$i\ndone", "for i in 1 2; do echo n$i; done", "for i in 1 2\necho n$i\nend"));
    assert_eq!(sh.output(&c), "n1\nn2");
    sh.wait("se puede repetir", |t| t.can_repeat(c.id));
    // Sin salto final, y caracteres que hay que entrecomillar.
    let c = sh.run("printf '%s' 'a;b  ñ日'\"\\$x\"");
    ok(&c, "printf '%s' 'a;b  ñ日'\"\\$x\"");
    assert!(sh.output(&c).starts_with("a;b  ñ日$x"));
    ok(&sh.run("true"), "true");
    assert_eq!(sh.done().len(), 6);
    // El shell termina: la tarjeta en marcha se para.
    sh.write("exit 7\r");
    assert_eq!(sh.code(), 7);
    let c = sh.done().pop().unwrap();
    assert_eq!((c.command.as_deref(), c.status, c.duration.is_some()), (Some("exit 7"), by(None, None, Some(7)), true))
}
#[test]
fn suspender_y_reanudar() {
    let home = Home::new("");
    let sh = start(&home);
    sh.write("sleep 1\r");
    sh.wait("en marcha", |t| t.cards().next_back().unwrap().state == CardState::Running);
    let end = Instant::now() + Duration::from_secs(5);
    while !sh.s.is_busy() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5))
    }
    std::thread::sleep(Duration::from_millis(100));
    sh.key(Key::Char('z'), CTRL);
    sh.ready();
    // Para fish, suspenderlo no es un error.
    assert_eq!(sh.done().pop().unwrap().status, Some(if is_fish() { 0 } else { 128 + libc::SIGTSTP }));
    ok(&sh.run("fg"), "fg")
}
#[test]
fn mismo_entorno() {
    let (rc, what) = by(
        ("setopt hist_ignore_dups no_beep", "env | sort; echo $-; setopt; echo $HISTFILE $HISTSIZE $SAVEHIST $ZDOTDIR; alias; bindkey; trap; umask; echo $0"),
        ("HISTCONTROL=ignoredups; shopt -s globstar; alias l=ls", "env | sort; echo $-; shopt; set -o; echo $HISTFILE $HISTSIZE $HISTFILESIZE $SHELLOPTS $BASHOPTS; echo ${ENV-no} ${POSIXLY_CORRECT-no}; alias; bind -v; trap; umask; echo $0; type -a test"),
        (
            "set -g a b; bind ctrl-t true; abbr l ls; function f --on-event fish_prompt; end",
            "env | sort; set; functions -n; functions fish_prompt fish_mode_prompt; functions --details --verbose fish_prompt fish_mode_prompt; bind; abbr; complete | head -5; status; echo $fish_function_path; umask; functions --handlers",
        ),
    );
    let home = Home::new(rc);
    for env in [&[][..], &[("ENV", "/no/existe"), ("HISTFILE", "/tmp/ant-no-existe/h")], &[("ZDOTDIR", home.0.to_str().unwrap())]] {
        let [a, b] = [false, true].map(|cards| {
            let sh = open(&home, cards, env);
            sh.wait("prompt", |t| t.screen_text().contains('$'));
            let (open, close) = by(("(", ")"), ("(", ")"), ("begin; ", "; end"));
            sh.write(&format!("{open}{what}; echo fin{close} > ~/entorno 2>&1\r"));
            let s = wait_file(&home, "entorno");
            assert_eq!(sh.s.with(|t| t.cards().count() > 0), cards);
            std::fs::remove_file(home.0.join("entorno")).unwrap();
            s
        });
        // `$_` guarda la ruta del último programa. En fish se ven nuestras variables y funciones, y lo que cambia cada vez.
        let own = ["_=", "_ant_", "Event fish_", "fish_prompt _ant", "fish_pid ", "CMD_DURATION ", "history"];
        let clean = |s: &str| s.lines().filter(|l| !own.iter().any(|o| l.starts_with(o)) && !l.contains(" _ant_")).map(String::from).collect::<Vec<_>>();
        assert_eq!(clean(&a), clean(&b), "{env:?}")
    }
}
/// Lo que ve la orden siguiente: códigos de la anterior y su último argumento.
#[test]
fn estado_intacto() {
    let home = Home::new("");
    let sh = start(&home);
    sh.run(&format!("false | true | {}", exit(3)));
    let all = by("$? ${pipestatus[*]}", "$? ${PIPESTATUS[*]}", "$status $pipestatus");
    assert_eq!(sh.output(&sh.run(&format!("echo \"{all}\""))), "3 1 0 3");
    if !is_fish() {
        sh.run("echo uno dos");
        let c = sh.run("echo \"<$_>\"");
        assert_eq!(sh.output(&c), "<dos>")
    }
    sh.run(&exit(4));
    sh.run("");
    assert_eq!(sh.output(&sh.run(by("echo $?", "echo $?", "echo $status"))), "4")
}
#[test]
fn sigue_siendo_login() {
    let home = Home::new(by("", "", "function f --on-event fish_exit; echo fin > ~/adios; end"));
    home.write(by(".zlogout", ".bash_logout", "sobra"), "echo fin > ~/adios\n");
    let sh = start(&home);
    let login = by("[[ -o login ]]", "shopt -q login_shell", "status is-login");
    ok(&sh.run(login), login);
    sh.write("exit\r");
    sh.code();
    assert_eq!(home.read("adios").as_deref(), Some("fin\n"))
}
/// Con el prompt exportado, un shell abierto dentro no puede enviar marcas válidas.
#[test]
fn la_clave_no_se_hereda() {
    let export = "export PS1='$ '\nexport PROMPT_COMMAND=:\n";
    let home = Home::new(&format!("{}env > ~/inicio", by(export, export, "")));
    home.write(by(".zshenv", ".profile", ".config/fish/conf.d/a.fish"), "env > ~/antes\n");
    let sh = start(&home);
    sh.run("env > dentro; sh -c env >> dentro");
    let clean = |s: &str| !s.contains("ANTTERM_") && !s.contains("133;") && !s.contains("k=");
    for f in ["antes", "inicio", "dentro"] {
        if let Some(s) = home.read(f) {
            assert!(s.contains("HOME=") && clean(&s), "{f}: {s}")
        }
    }
    let before = sh.done().len();
    for shell in [by("zsh -f", "bash --norc", "fish"), "sh"] {
        sh.write(&format!("{shell}\r"));
        sh.wait("en marcha", |t| t.cards().next_back().unwrap().state == CardState::Running);
        sh.write("echo de''ntro\r");
        sh.text("\ndentro");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sh.s.with(|t| t.cards().next_back().unwrap().state), CardState::Running);
        assert!(!sh.screen().contains("_ant"), "{}", sh.screen());
        ok(&sh.run("exit"), shell)
    }
    assert_eq!(sh.done().len(), before + 2)
}
/// El shell que sustituye al nuestro va sin tarjetas, y lo que se haga en él no se atribuye a la última.
#[test]
fn exec_de_otro_shell() {
    let name = by("zsh", "bash", "fish");
    let home = Home::new("");
    let sh = start(&home);
    ok(&sh.run("true"), "true");
    let exec = format!("exec {name}");
    sh.write(&format!("{exec}\r"));
    sh.wait("cerrada", |t| t.cards().any(|c| c.state == CardState::Done && c.command.as_deref() == Some(&exec)));
    assert!(sh.done().last().is_some_and(|c| c.incomplete));
    sh.write("echo ho''la\r");
    sh.text("\nhola");
    assert!(!sh.shown(sh.done().last()).contains("hola") && !sh.screen().contains("133"));
    assert_eq!(sh.done().len(), 2)
}
#[test]
fn no_toca_archivos() {
    let home = Home::new("");
    for f in [".zshenv", ".zprofile", ".zlogin", ".zlogout", ".profile", ".bashrc", ".bash_logout"] {
        home.write(f, "# mío\n")
    }
    let history = by(".zsh_history", ".bash_history", ".local/share/fish/fish_history");
    // El HISTFILE de macOS viene de /etc/zshrc.
    let save = if cfg!(target_os = "macos") { "SAVEHIST=10" } else { "SAVEHIST=10 HISTFILE=~/.zsh_history" };
    home.write(rc_file(), &by(format!("PS1='$ '; {save}\n"), "PS1='$ '\n".into(), "function fish_prompt; echo '$ '; end\n".into()));
    let before = home.files();
    let sh = start(&home);
    sh.run("echo guardado");
    sh.write("exit\r");
    sh.code();
    let mut after = home.files();
    let (text, _) = after.remove(&home.0.join(history)).expect("sin historial");
    assert!(String::from_utf8_lossy(&text).contains("echo guardado"));
    if is_fish() {
        // Las variables universales y las demás carpetas las crea fish la primera vez.
        after.retain(|p, _| before.contains_key(p))
    }
    assert_eq!(before, after)
}
/// Cada archivo se lee una vez y en su orden; en bash, solo el primero de los tres.
#[test]
fn archivos_de_inicio() {
    let home = Home::new("echo rc >> ~/orden");
    let conf = [".config/fish/conf.d/1.fish", ".config/fish/conf.d/2.fish", ".profile"];
    let all = by([".zshenv", ".zprofile", ".zlogin"], [".bash_login", ".profile", ".bashrc"], conf);
    for f in all {
        home.write(f, &format!("echo {f} >> ~/orden\n"))
    }
    drop(start(&home));
    assert_eq!(home.read("orden").as_deref(), Some(by(".zshenv\n.zprofile\nrc\n.zlogin\n", "rc\n", &format!("{}\n{}\nrc\n", conf[0], conf[1]))));
    if by(true, false, false) {
        // El .zshenv del usuario puede llevar los demás a otra carpeta.
        std::fs::create_dir(home.0.join("otra")).unwrap();
        home.write(".zshenv", "ZDOTDIR=~/otra\n");
        home.write("otra/.zshrc", "PS1='otra> '\n");
        let sh = start(&home);
        ok(&sh.run("true"), "true");
        sh.text("otra>")
    } else if !is_fish() {
        for (gone, next) in [(rc_file(), ".bash_login"), (".bash_login", ".profile")] {
            std::fs::remove_file(home.0.join(gone)).unwrap();
            std::fs::remove_file(home.0.join("orden")).unwrap();
            drop(start(&home));
            assert_eq!(home.read("orden"), Some(format!("{next}\n")))
        }
    }
}
#[test]
fn carpetas_con_nombres_raros() {
    let home = Home::new("");
    let sh = start(&home);
    for name in ["a%41b", "ñandú 日本", "x\ny\u{7f}\u{85}\x1bz", "$(id);`id`\\"] {
        let dir = home.0.join(name);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(home.0.join("ir"), dir.to_str().unwrap()).unwrap();
        sh.run("cd \"$(cat ~/ir)\"");
        assert_eq!(sh.run("true").directory, dir.to_str().unwrap())
    }
}
/// Opciones, alias y funciones del usuario que cambian cómo se interpreta un script.
#[test]
fn opciones_del_usuario() {
    if is_fish() {
        return fish::funciones_del_usuario()
    }
    let names = ["printf", "print", "history", "local", "emulate", "builtin", "unset", "typeset", "set", "return"];
    let alias: String = names.iter().map(|n| format!("alias {n}='echo MAL'\n")).collect();
    let rc = by(
        "setopt KSH_ARRAYS SH_WORD_SPLIT NO_UNSET EXTENDED_GLOB NULL_GLOB ALL_EXPORT WARN_CREATE_GLOBAL PROMPT_SUBST NO_MULTIBYTE\ntrap 'echo mal >> ~/err' ZERR\n",
        "set -u; set -a; set -E; shopt -s extglob nullglob nocasematch\nIFS=0123456789k\ntrap 'echo mal >> ~/err' ERR\nprintf() { echo MAL; }\nhistory() { echo MAL; }\n",
        "",
    );
    let home = Home::new(&format!("{rc}{alias}"));
    let sh = start(&home);
    ok(&sh.run("echo hola"), "echo hola");
    ok(&sh.run("cd /"), "cd /");
    assert_eq!(sh.run("env | grep -c 133 > ~/n").directory, "/");
    assert_eq!(home.read("n").as_deref(), Some("0\n"));
    assert!(!sh.screen().contains("MAL"), "{}", sh.screen());
    // Solo salta por lo que falla el usuario: `grep`.
    assert_eq!(home.read("err").as_deref(), Some("mal\n"));
    if by(false, true, false) {
        // Termina al fallar una orden, no antes.
        sh.run("trap - ERR; set -e");
        ok(&sh.run("true"), "true")
    }
}
/// La traza de `set -x` enseña los avisos, pero no la clave ni su interior.
#[test]
fn traza() {
    let home = Home::new("");
    let sh = start(&home);
    sh.run(by("set -x", "set -x", "set -g fish_trace 1"));
    let c = sh.run("echo hola");
    ok(&c, "echo hola");
    sh.run("");
    let s = sh.screen();
    assert!(!s.contains("133;") && !s.contains("k=") && s.matches("_ant_").count() <= 9, "{s}")
}
/// La salida del shell va a un archivo: las marcas siguen llegando a la pantalla y no al archivo.
#[test]
fn salida_redirigida() {
    if is_fish() {
        return // No puede redirigir su propia salida.
    }
    let home = Home::new("");
    let sh = start(&home);
    sh.run("exec 3>&1 > ~/salida");
    ok(&sh.run("echo hola"), "echo hola");
    ok(&sh.run("exec >&3 3>&-"), "exec >&3 3>&-");
    // El /etc/zsh/zshrc de Debian cambia el modo del teclado en cada prompt, también sin tarjetas.
    let text = home.read("salida").unwrap().replace("\x1b[?1h\x1b=", "").replace("\x1b[?1l\x1b>", "");
    assert_eq!(text, "hola\n")
}
/// Un tema que escribe una línea en blanco antes de cada prompt.
#[test]
fn cancelar_con_linea_en_blanco() {
    let home = Home::new(by("precmd_functions+=(t); t() { print }", "PROMPT_COMMAND=echo", "function t --on-event fish_prompt; echo; end"));
    let sh = start(&home);
    sh.run("echo hola");
    sh.cancel("cancelada");
    assert!(!sh.visible().contains("cancelada") && sh.visible().contains("hola"), "{}", sh.visible());
    // Un aviso de un proceso en segundo plano no se pierde.
    sh.run(by("(sleep 0.3; echo fondo) &", "(sleep 0.3; echo fondo) &", "sh -c 'sleep 0.3; echo fondo' &"));
    sh.text("$ fondo");
    sh.run("");
    assert!(sh.visible().contains("fondo"), "{}", sh.visible())
}
#[test]
fn prompts() {
    // Nombre, archivo de inicio y si se conoce todo lo que tapa el prompt al ejecutar.
    let themes: &[(&str, &str, bool)] = by(
        &[
            ("varias líneas", "PS1=$'%~ PRO\\nPRO %# '", true),
            ("parte derecha", "RPS1='PRO %D{%H}'", true),
            ("sustitución", "setopt prompt_subst; PS1='$(echo PRO)%{\\e[0m%} '", true),
            ("acaba en %", "PS1='PRO %'", true),
            ("reescrito en precmd", "precmd() { PS1=$'\\nPRO> ' }", true),
            ("añadido después", "f() { precmd_functions+=(g); precmd_functions=(${precmd_functions:#f}) }; g() { PS1='PRO> ' }; precmd_functions+=(f)", true),
            ("se acorta", "PS1=$'PRO largo\\nPRO> '; a() { PS1='> '; zle .reset-prompt; PS1=$'PRO largo\\nPRO> '; zle .accept-line }; zle -N accept-line a", false),
            ("modo vi", "bindkey -v; KEYTIMEOUT=1; m=I; setopt prompt_subst; PS1='PRO $m '; zle-keymap-select() { m=$KEYMAP; zle reset-prompt }; zle -N zle-keymap-select", true),
        ],
        &[
            ("varias líneas", "PS1='\\w PRO\\nPRO \\$ '", true),
            ("parte derecha", "PS1='\\[\\e7\\e[70GPRO\\e8\\]PRO '", true),
            ("sustitución", "PS1='$(echo PRO)\\[\\e[0m\\] '", true),
            ("reescrito en PROMPT_COMMAND", "f() { PS1='\\nPRO> '; }; PROMPT_COMMAND=f", true),
            ("lista de órdenes", "f() { PS1='PRO> '; }; PROMPT_COMMAND=(: 'f;'); PS0='antes\\n'", true),
            ("añadido después", "f() { PROMPT_COMMAND+=(g); f() { :; }; }; g() { PS1='PRO> '; }; PROMPT_COMMAND=f", true),
            ("antepuesto", "f() { [[ $PROMPT_COMMAND == h* ]] || PROMPT_COMMAND=\"h;$PROMPT_COMMAND\"; }; h() { local s=$?; PS1='PRO> '; return $s; }; PROMPT_COMMAND=f", true),
            ("sustituido", "f() { PROMPT_COMMAND=g; }; g() { PS1='PRO> '; }; PROMPT_COMMAND=f", true),
            ("añadido por una orden", "f() { ((n++ == 1)) && PROMPT_COMMAND+=(g); }; g() { PS1='PRO> '; }; PROMPT_COMMAND=(f)", true),
            ("modo vi", "set -o vi; bind 'set show-mode-in-prompt on'; PS1='PRO '", true),
        ],
        &[
            ("varias líneas", "function fish_prompt; echo PRO $PWD; echo 'PRO $ '; end", true),
            ("acaba en salto de línea", "function fish_prompt; printf 'PRO\\nPRO\\n\\n'; end", true),
            ("parte derecha", "function fish_prompt; echo 'PRO '; end; function fish_right_prompt; echo PRO; end", true),
            ("con colores y título", "function fish_prompt; set_color -b blue white; echo -n PRO; set_color normal; printf '\\e]0;t\\a '; end", true),
            ("reescrito en cada prompt", "function f --on-event fish_prompt; function fish_prompt; echo 'PRO '; end; end", true),
            ("sin nada", "function fish_prompt; end", true),
            ("modo vi", "fish_vi_key_bindings; function fish_prompt; echo 'PRO '; end", true),
            ("modo vi propio", "fish_vi_key_bindings; function fish_mode_prompt; echo \"PRO <$fish_bind_mode> \"; end; function fish_prompt; echo 'PRO '; end", true),
            ("modo vi sin aviso", "fish_vi_key_bindings; functions -e fish_mode_prompt; function fish_prompt; echo 'PRO '; end", true),
        ],
    );
    for (name, rc, hidden) in themes {
        let home = Home::new(rc);
        let sh = start(&home);
        // Un prompt puede ir sin marcas si el tema se añade a la lista en ese momento.
        for n in ["1", "2"] {
            sh.write(&format!("echo pre''vio{n}\r"));
            sh.text(&format!("\nprevio{n}"));
            std::thread::sleep(Duration::from_millis(150))
        }
        sh.prompt.set(0);
        sh.ready();
        ok(&sh.run("echo hola"), "echo hola");
        let five = exit(5);
        let c = sh.run(&five);
        assert_eq!((c.command.as_deref(), c.status), (Some(five.as_str()), Some(5)), "{name}");
        if *hidden {
            let v = sh.visible();
            let first = v.find("echo hola").unwrap_or_else(|| panic!("{name}: {v}"));
            let last = v.find(&five).unwrap();
            assert!(!v[first..last].contains("PRO") && sh.active(), "{name}: {v}")
        }
        // Redibujar repite las marcas y no crea tarjetas.
        let n = sh.done().len();
        if !name.starts_with("modo vi") {
            sh.write("echo \x0c");
            std::thread::sleep(Duration::from_millis(50));
            ok(&sh.run("dos"), "echo dos");
            assert!(sh.done().len() <= n + 1, "{name}")
        } else {
            sh.write("echo ab\x1b");
            std::thread::sleep(Duration::from_millis(700));
            ok(&sh.run("xiXY"), "echo XYa");
            assert!(!["(ins)\n", "[I]\n", "<insert>\n"].iter().any(|m| sh.screen().contains(m)), "{}", sh.screen())
        }
    }
}
/// Un prompt que se queda sin marcas no envía tampoco la de ejecución: la vista sigue siendo la clásica.
#[test]
fn tema_que_quita_las_marcas() {
    if is_fish() {
        return; // las suyas no están en el prompt
    }
    let home = Home::new(by(
        "zle-line-init() { PS1='$ ' }; zle -N zle-line-init; unsetopt prompt_percent",
        "shopt -u promptvars",
        "",
    ));
    let sh = open(&home, true, &[]);
    sh.text("$");
    sh.write("echo ho''la\r");
    sh.text("\nhola");
    assert!(!sh.active() && !sh.screen().contains("133"), "{}", sh.screen())
}
#[test]
fn comando_que_ocupa_toda_la_pantalla() {
    let home = Home::new("");
    let sh = start(&home);
    sh.wait("2004", |t| t.modes().bracketed_paste);
    let c = format!("true {}", "x".repeat(3000));
    sh.s.paste(&c);
    ok(&sh.run(""), &c)
}

#[cfg(target_os = "linux")]
mod bash {
    use super::*;

    /// El historial no cambia si se repite un comando ni si empieza por espacio.
    #[test]
    fn espacio_inicial_en_bash() {
        let home = Home::new("HISTCONTROL=ignoreboth");
        let sh = start(&home);
        sh.run("echo publico");
        // Lo que bash no guarda queda sin comando, pero con su tarjeta y su salida.
        for c in [" ls /dev/null", " echo secreto", " echo      a"] {
            let c = sh.run(c);
            assert_eq!((c.command.as_deref(), c.status, c.incomplete), (None, Some(0), false));
            assert!(!sh.output(&c).is_empty() && !sh.s.with(|t| t.can_repeat(c.id)))
        }
        ok(&sh.run("echo b"), "echo b");
        for _ in 0..3 {
            let c = sh.run("echo a      b");
            ok(&c, "echo a      b");
            assert!(sh.s.with(|t| t.can_repeat(c.id)))
        }
        // Las mismas letras con el espacio delante no son el mismo comando.
        assert_eq!(sh.run(" echo a      b").command, None);
        assert_eq!(sh.run(" for i in 1\rdo echo a      b; done").command, None)
    }
    /// Los tabuladores llegan al pegar. Se ven como espacios, tantos como diga lo que ocupa el prompt con sus colores.
    #[test]
    fn tabuladores_en_bash() {
        for (rc, all) in [("", true), ("PS1='1234567 '", true), ("PS1='\\[\\e[31m\\]ñ日\\[\\e[0m\\]$ '", true), ("HISTCONTROL=ignoreboth", false)] {
            let home = Home::new(rc);
            let sh = start(&home);
            sh.wait("2004", |t| t.modes().bracketed_paste);
            for (c, sure) in [("\techo uno", true), ("\t \techo uno", true), ("echo a\tb", true), ("echo 'a \t  b'\tc", true), ("\techo 'a\tb'", all)] {
                for _ in 0..2 {
                    sh.s.paste(c);
                    let c2 = sh.run("");
                    assert_eq!((c2.command.as_deref(), sh.s.with(|t| t.can_repeat(c2.id))), (Some(c).filter(|_| sure), sure), "{rc} {c:?}\n{}", sh.screen())
                }
                // Sin guardar, se vería igual que el anterior.
                if rc.contains("ignore") && c.starts_with('\t') {
                    let spaces = sh.s.with(|t| t.cards().rev().nth(1).and_then(|c| Some((c.input?, c.output?))).map(|(p, _)| t.line(p.line).unwrap().text()[p.col..].trim_end().to_string())).unwrap();
                    assert!(spaces.starts_with(' ') && !spaces.contains('\t'));
                    let got = sh.run(&spaces).command;
                    assert!(got.as_deref().is_none_or(|g| g.trim_start() == spaces.trim_start()), "{got:?}")
                }
            }
        }
    }
    #[test]
    fn historial_que_no_sirve() {
        for rc in ["set +o history", "HISTIGNORE='*'", "HISTIGNORE='*:&'; HISTCONTROL=ignoredups", "HISTSIZE=0"] {
            let home = Home::new(rc);
            home.write(".bash_history", "ls      viejo\n");
            let sh = start(&home);
            let c = sh.run("echo hola");
            assert_eq!((c.command.as_deref(), sh.output(&c).as_str()), (None, "hola"), "{rc}");
            assert_eq!(sh.run("for i in 1\rdo echo $i; done").command, None, "{rc}")
        }
        // HISTIGNORE solo deja sin comando a los que salta y a los que podrían verse igual que otro.
        let sh = start(&Home::new("HISTIGNORE='ls*:for*'"));
        sh.wait("2004", |t| t.modes().bracketed_paste);
        for (c, known) in [("echo hola", true), ("ls /dev/null", false), ("echo 'a  b'", true), ("echo 'a  b'", true), ("echo a\tb", false), ("ls a       b", false), ("for i in 1; do echo $i; done", false)] {
            sh.s.paste(c);
            let c2 = sh.run("");
            assert_eq!((c2.command.as_deref(), sh.s.with(|t| t.can_repeat(c2.id))), (Some(c).filter(|_| known), known), "{c}")
        }
    }
    /// Un proceso en segundo plano escribe otro texto donde está el comando, antes de pulsar Intro.
    #[test]
    fn texto_de_fondo_sobre_el_comando() {
        let home = Home::new("");
        home.write("registro", "\x1b7\r\x1b[2Cecho FALSO\x1b[K\x1b8");
        let sh = start(&home);
        sh.run("(until [ -e ya ]; do sleep 0.05; done; cat registro) &");
        sh.write("ls /dev/null");
        sh.text("$ ls /dev/null");
        home.write("ya", "");
        sh.text("$ echo FALSO");
        let c = sh.run("");
        assert_eq!((c.command.as_deref(), c.status), (None, Some(0)));
        // Debajo, bash avisa de que terminó lo que estaba en segundo plano.
        assert!(sh.output(&c).starts_with("/dev/null") && !sh.s.with(|t| t.can_repeat(c.id)));
        let c = sh.run("ls /dev/null");
        ok(&c, "ls /dev/null");
        assert!(sh.s.with(|t| t.can_repeat(c.id)))
    }
    #[test]
    fn formatos_del_historial() {
        let many = "for i in 1\rdo echo 'a\rb'\rdone";
        for (rc, multi) in [
            ("HISTTIMEFORMAT='%F %T '", Some("for i in 1; do echo 'a\nb'; done")),
            ("readonly HISTTIMEFORMAT='%F %T '", None),
            ("shopt -s lithist", Some("for i in 1\ndo echo 'a\nb'\ndone")),
            ("shopt -u cmdhist", None),
            ("shopt -u cmdhist; HISTCONTROL=erasedups", None),
            ("HISTSIZE=3", Some("for i in 1; do echo 'a\nb'; done")),
            ("PROMPT_COMMAND='history -a; history -c; history -r'", Some("for i in 1; do echo 'a\nb'; done")),
        ] {
            let home = Home::new(rc);
            let sh = start(&home);
            // Sin poder separar la fecha no se sabe ninguno.
            let known = !rc.starts_with("readonly");
            for _ in 0..3 {
                for c in ["echo uno", "echo dos"] {
                    let c2 = sh.run(c);
                    assert_eq!((c2.command.as_deref(), c2.status), (Some(c).filter(|_| known), Some(0)), "{rc}")
                }
                assert_eq!(sh.run(many).command.as_deref(), multi, "{rc}")
            }
        }
    }
    #[test]
    fn sin_permiso_para_cambiar_el_prompt() {
        for rc in ["readonly PS1", "readonly PROMPT_COMMAND=:", "readonly PS0="] {
            let home = Home::new(rc);
            let sh = open(&home, true, &[]);
            sh.text("$");
            sh.write("echo ho''la\r");
            sh.text("\nhola");
            assert!(!sh.active() && !sh.screen().contains("readonly"), "{rc}: {}", sh.screen())
        }
    }
    /// La primera orden del usuario ve los códigos de cada parte, como sin tarjetas.
    #[test]
    fn prompt_command_ve_los_codigos() {
        let home = Home::new("PROMPT_COMMAND='echo \"<$? ${PIPESTATUS[*]}>\"'");
        let sh = start(&home);
        sh.run("false | true | (exit 3)");
        sh.text("<3 1 0 3>")
    }
    /// Antes de bash 5.1 PROMPT_COMMAND es un texto. bash 5.2 acepta también esa forma.
    #[test]
    fn prompt_command_como_texto() {
        let home = Home::new("export PROMPT_COMMAND='echo \"<$?>\"; '");
        let text = include_str!("../../shell/ant.bash");
        let old = text.replace("BASH_VERSINFO[1] >= 501", "BASH_VERSINFO[1] >= 9999");
        assert_ne!(text, old);
        home.write("ant.bash", &old);
        let sh = bash_with(&home);
        sh.ready();
        assert_eq!(sh.run("(exit 5)").status, Some(5));
        sh.text("<5>");
        ok(&sh.run("echo hola"), "echo hola");
        ok(&sh.run("PROMPT_COMMAND=\"echo otra; $PROMPT_COMMAND\""), "PROMPT_COMMAND=\"echo otra; $PROMPT_COMMAND\"");
        assert_eq!(sh.run("(exit 5)").command.as_deref(), Some("(exit 5)"));
        // Otro bash hereda la variable, pero no las funciones.
        sh.write("bash --norc\r");
        sh.write("echo de''ntro\r");
        sh.text("\ndentro");
        assert!(!sh.screen().contains("not found"), "{}", sh.screen());
        ok(&sh.run("exit"), "bash --norc")
    }
    /// Si PROMPT_COMMAND escribe parte del prompt, la pantalla queda como sin tarjetas y ese prompt no tiene la suya.
    #[test]
    fn prompt_command_que_escribe() {
        let typed = ["echo hola", "printf sin", "", "(exit 3)", "true"];
        let text = |sh: &Sh| sh.screen().trim_end().to_string();
        // Siempre, solo tras algunos comandos, o nunca aunque la salida no acabe en salto.
        for (rc, all) in [
            ("PROMPT_COMMAND='echo -n \"[12:00] \"'", 0),
            ("export PROMPT_COMMAND='echo -n \"[12:00] \"'", 0),
            ("f() { [[ $? == 0 ]] || echo -n '[mal] '; }; PROMPT_COMMAND=f", 4),
            ("PROMPT_COMMAND=:", 4),
            ("PROMPT_COMMAND='echo -n \"[12:00] \"'; set -o vi; bind 'set show-mode-in-prompt on'", 5),
        ] {
            let [(a, _), (b, cards)] = [false, true].map(|cards| {
                let home = Home::new(&format!("PS1='$ '\n{rc}"));
                let sh = open(&home, cards, &[]);
                for (i, c) in typed.iter().enumerate() {
                    sh.wait("prompt", |t| t.screen_text().matches("$").count() == i + 1);
                    std::thread::sleep(Duration::from_millis(150));
                    sh.write(&format!("{c}\r"))
                }
                sh.wait("prompt", |t| t.screen_text().matches("$").count() == typed.len() + 1);
                std::thread::sleep(Duration::from_millis(150));
                (text(&sh), sh.done().iter().map(|c| (c.command.clone().unwrap_or_default(), c.status, sh.output(c))).collect::<Vec<_>>())
            });
            assert_eq!(a, b, "{rc}");
            for (c, status, out) in &cards {
                let want = if c == "(exit 3)" { 3 } else { 0 };
                assert!(*status == Some(want) && !out.contains('['), "{rc}: {cards:?}")
            }
            // «printf sin» se queda sin el final de su salida, y lo que sigue sin tarjeta, salvo con el modo delante.
            let n = cards.len();
            assert!(if all == 0 { n == 0 } else { n >= 2 && n < 5 }, "{rc}: {cards:?}")
        }
        // Sin PROMPT_COMMAND no hay duda: la salida se separa del prompt.
        let sh = start(&Home::new(""));
        let c = sh.run("printf sin");
        assert_eq!(sh.output(&c), "sin")
    }
    /// La última fila de la salida queda en la del prompt y fuera de la tarjeta.
    #[test]
    fn salida_sin_salto_con_prompt_command() {
        let c = "printf '{\"a\":1}'";
        let home = Home::new("PROMPT_COMMAND=:");
        let sh = start(&home);
        sh.write(&format!("{c}\r"));
        sh.text("\n{\"a\":1}$");
        incomplete(&sh, c, 0, true);
        // El comando siguiente va sin tarjeta, y después todo sigue igual.
        sh.write("true\r");
        sh.ready();
        incomplete(&sh, c, 0, true);
        let c = sh.run("echo hola");
        assert_eq!((c.incomplete, sh.output(&c).as_str()), (false, "hola"))
    }
    /// Lo mismo si el prompt lleva algo delante de nuestra marca.
    #[test]
    fn salida_sin_salto_con_texto_delante() {
        for setup in ["PS1=\"(venv) $PS1\"", "bind 'set show-mode-in-prompt on'"] {
            let home = Home::new("");
            let sh = start(&home);
            sh.run(setup);
            let c = sh.run("echo hola");
            assert_eq!((c.incomplete, sh.output(&c).as_str()), (false, "hola"), "{setup}");
            sh.run("printf 'uno\\ndos'");
            incomplete(&sh, "printf 'uno\\ndos'", 0, true);
            let c = sh.run("echo hola");
            assert_eq!((c.incomplete, sh.output(&c).as_str()), (false, "hola"), "{setup}")
        }
    }
    /// Un `read` se confunde con el prompt, y la tarjeta se cierra antes de tiempo.
    #[test]
    fn read_cierra_la_tarjeta() {
        let home = Home::new("bind 'set enable-bracketed-paste off'");
        let sh = start(&home);
        let c = "read -n1 x; echo fin; (exit 7)";
        sh.write(&format!("{c}\r"));
        sh.wait("cerrada", |t| t.cards().any(|c| c.state == CardState::Done));
        sh.write("a");
        sh.ready();
        incomplete(&sh, c, 7, false);
        assert!(sh.screen().contains("fin\n"))
    }
    /// Al recargar archivos que cambian a la vez PS1 y PROMPT_COMMAND, el prompt queda sin marcas.
    #[test]
    fn recargar_cierra_la_tarjeta() {
        for (extra, resumes) in [("", true), ("bind 'set enable-bracketed-paste off'", true), ("export PROMPT_COMMAND", false)] {
            let home = Home::new(&format!("{extra}\nPROMPT_COMMAND=:"));
            home.write("rc", "PS1='otro> '; PROMPT_COMMAND=true; (exit 4)\n");
            for fast in [false, true] {
                let sh = start(&home);
                sh.write(if fast { ". ~/rc\r(exit 3)\r" } else { ". ~/rc\r" });
                if !fast {
                    sh.text("\notro>");
                    std::thread::sleep(Duration::from_millis(400));
                    let c = sh.done().pop().expect("sigue en marcha");
                    assert!(c.command.as_deref() == Some(". ~/rc") && c.status.is_none() && c.incomplete && c.duration.is_none(), "{extra}: {c:?}");
                    assert_eq!(sh.s.with(|t| t.cards().next_back().unwrap().state), CardState::Loose);
                    sh.write("(exit 3)\r")
                }
                sh.wait("otro prompt", |t| t.screen_text().matches("otro>").count() == 2);
                std::thread::sleep(Duration::from_millis(300));
                let done = sh.done();
                assert_eq!((done.len(), done[0].status), (1, Some(4)), "{extra} {fast}: {done:?}");
                // Lo tecleado antes de tiempo sí lo enseña el terminal en medio de la salida, pero sin prompt.
                assert!(!sh.shown(Some(&done[0])).contains("otro>"), "{extra} {fast}");
                assert_eq!(sh.active(), resumes);
                if resumes {
                    sh.ready();
                    let c = sh.run("(exit 5)");
                    assert_eq!((c.command.as_deref(), c.status), (Some("(exit 5)"), Some(5)))
                }
            }
        }
    }
    /// Un programa que lee como el shell no cierra su propia tarjeta.
    #[test]
    fn programas_que_leen() {
        let home = Home::new("");
        let sh = start(&home);
        for (run, exit) in [("PS1='dentro> ' bash --norc", "exit 6"), ("python3 -c 'import sys,termios,tty; a=termios.tcgetattr(0); tty.setraw(0); print(\"\\x1b[?2004hdentro>\", end=\"\", flush=True); sys.stdin.read(7); termios.tcsetattr(0, 0, a); sys.exit(6)'", "exit 6")] {
            sh.write(&format!("{run}\r"));
            sh.text("\ndentro>");
            std::thread::sleep(Duration::from_millis(400));
            assert_eq!(sh.s.with(|t| t.cards().next_back().unwrap().state), CardState::Running, "{run}");
            sh.write(exit);
            let c = sh.run("");
            assert_eq!((c.command.as_deref(), c.status), (Some(run), Some(6)));
            sh.write("clear\r");
            sh.ready()
        }
        // `read -e` lee igual que el prompt: la tarjeta se cierra antes, pero su código llega al acabar.
        let c = "read -e -p 'dime ' x; (exit 6)";
        sh.write(&format!("{c}\r"));
        sh.text("\ndime");
        std::thread::sleep(Duration::from_millis(400));
        sh.write("algo\r");
        sh.ready();
        let done = sh.done().pop().unwrap();
        assert_eq!((done.command.as_deref(), done.status), (Some(c), Some(6)));
        ok(&sh.run("true"), "true")
    }
    /// Nuestro texto sigue siendo válido si el usuario cambia los saltos de línea por `;`.
    #[test]
    fn prompt_command_en_una_linea() {
        let home = Home::new("PROMPT_COMMAND=$'echo uno >> ~/log\\necho dos >> ~/log'");
        let sh = start(&home);
        for _ in 0..2 {
            sh.run("PROMPT_COMMAND=${PROMPT_COMMAND//$'\\n'/;}");
        }
        std::fs::remove_file(home.0.join("log")).unwrap();
        ok(&sh.run("true"), "true");
        assert_eq!(home.read("log").as_deref(), Some("uno\ndos\n"));
        assert!(!sh.screen().contains("syntax"), "{}", sh.screen());
        assert_eq!(sh.output(&sh.run("echo ${#PROMPT_COMMAND}")).len(), 3)
    }
    /// Un DEBUG del usuario ve las mismas órdenes, y el prompt sale igual, con tarjetas y sin ellas.
    #[test]
    fn trampa_debug_del_usuario() {
        let trap = "trap 'n=$((n+1)); echo \"$BASH_COMMAND\" >> ~/log' DEBUG";
        let base = "n=0; stop() { m=$n; n=0; }; PROMPT_COMMAND=stop; PS1='[$m $?]$ '";
        for (rc, typed) in [(format!("{base}\n{trap}"), "true"), (base.into(), trap), (format!("{base}; PROMPT_COMMAND=(stop 'PS1=\"[\\$m]$ \"')"), trap)] {
            let [a, b] = [false, true].map(|cards| {
                let home = Home::new(&rc);
                let sh = open(&home, cards, &[]);
                sh.text("]$");
                for (i, c) in [typed, "(exit 3)", "", "PS1=\"(venv) $PS1\"", "false | true", "PROMPT_COMMAND+=(:)", "trap - DEBUG", "true"].into_iter().enumerate() {
                    sh.write(&format!("{c}\r"));
                    std::thread::sleep(Duration::from_millis(100));
                    sh.write(&format!("echo l''isto{i}\r"));
                    sh.text(&format!("\nlisto{i}"));
                    std::thread::sleep(Duration::from_millis(100))
                }
                (sh.screen(), home.read("log"))
            });
            assert_eq!(a.0, b.0);
            assert_eq!(a.1, b.1)
        }
        // Puesta después, las tarjetas siguen; puesta al arrancar, vista clásica.
        let home = Home::new(base);
        let sh = start(&home);
        sh.run(trap);
        ok(&sh.run("true"), "true");
        assert_eq!(sh.run("(exit 5)").status, Some(5));
        assert!(sh.active());
        // Con el modo de edición delante del prompt no se añaden saltos.
        sh.run("set -o vi; bind 'set show-mode-in-prompt on'");
        ok(&sh.run("true"), "true");
        assert!(!sh.screen().contains("(ins)\n"), "{}", sh.screen());
        sh.run("set -o emacs; bind 'set show-mode-in-prompt off'");
        // Algo cambia el prompt y no se puede volver a marcar sin que se note: vista clásica.
        sh.write("PS1='otro> '\r");
        sh.text("otro>");
        sh.write("echo ho''la\r");
        sh.text("\nhola");
        assert!(!sh.active());
        let home = Home::new(&format!("{base}\n{trap}"));
        let sh = open(&home, true, &[]);
        sh.text("]$");
        sh.write("echo ho''la\r");
        sh.text("\nhola");
        assert!(!sh.active())
    }
    /// Un PROMPT_COMMAND exportado sigue llegando a otros shells y allí funciona.
    #[test]
    fn prompt_command_exportado() {
        for (rc, typed) in [("export PROMPT_COMMAND='echo \"<$?>\" >> ~/log'", "true"), ("PROMPT_COMMAND='echo \"<$?>\" >> ~/log'", "export PROMPT_COMMAND")] {
            let home = Home::new(rc);
            let sh = start(&home);
            sh.run(typed);
            sh.run("(exit 5)");
            assert!(home.read("log").unwrap().ends_with("<5>\n"));
            sh.run("env > dentro; sh -c 'echo \"$PROMPT_COMMAND\"' > hijo");
            assert!(home.read("dentro").unwrap().contains("PROMPT_COMMAND=echo \"<$?>\" >> ~/log"));
            assert!(home.read("hijo").unwrap().starts_with("echo \"<$?>\" >> ~/log;"));
            sh.write("PS1='dentro> ' bash --norc\r");
            sh.write("(exit 6)\r");
            sh.write("echo de''ntro\r");
            sh.text("\ndentro\n");
            assert!(home.read("log").unwrap().contains("<6>\n"));
            assert!(!sh.screen().contains("not found") && !sh.screen().contains("_ant"), "{}", sh.screen());
            sh.run("exit");
            ok(&sh.run("echo hola"), "echo hola")
        }
    }
    /// Cambiar PROMPT_COMMAND a mano sustituye lo del usuario, no se suma a ello.
    #[test]
    fn prompt_command_cambiado_a_mano() {
        let home = Home::new("PROMPT_COMMAND='echo uno >> ~/log'");
        let sh = start(&home);
        let after = |cmd: &str| {
            sh.run(cmd);
            let _ = std::fs::remove_file(home.0.join("log"));
            sh.run("true");
            home.read("log").unwrap_or_default()
        };
        assert_eq!(after("true"), "uno\n");
        assert_eq!(after("PROMPT_COMMAND=\"echo dos >> ~/log;$PROMPT_COMMAND\""), "dos\nuno\n");
        assert_eq!(after("PROMPT_COMMAND='echo tres >> ~/log'"), "tres\n");
        assert_eq!(after("PROMPT_COMMAND+=('echo cuatro >> ~/log')"), "tres\ncuatro\n");
        assert_eq!(after("unset PROMPT_COMMAND"), "");
        // Sin PROMPT_COMMAND, un prompt nuevo se vuelve a marcar tras el comando siguiente, y no queda nada nuestro.
        sh.write("PS1='otro> '\r");
        sh.text("\notro>");
        sh.run("echo hola");
        ok(&sh.run("echo hola"), "echo hola");
        assert_eq!(sh.output(&sh.run("echo \"<${PROMPT_COMMAND-no} ${#PROMPT_COMMAND[@]}>\"")), "<no 0>");
        assert!(sh.active());
        // Lo mismo al recargar archivos que sustituyen las dos variables.
        home.write("rc", "PS1='nuevo> '; PROMPT_COMMAND='echo cinco >> ~/log'\n");
        sh.write(". ~/rc\r");
        sh.text("\nnuevo>");
        sh.run("true");
        assert_eq!(after("true"), "cinco\n");
        ok(&sh.run("echo hola"), "echo hola");
        assert_eq!(sh.output(&sh.run("echo \"${PROMPT_COMMAND@a}\"")), "")
    }
    /// Lo que el usuario lee, cambia o añade en PROMPT_COMMAND ejecuta lo mismo, las mismas veces, que sin tarjetas.
    #[test]
    fn prompt_command_igual_que_sin_tarjetas() {
        let hooks = "h() { local s=$?; echo h >> ~/log; return $s; }; g() { local s=$?; echo \"g $s ${PIPESTATUS[*]}\" >> ~/log; return $s; }; cuenta() { n=$((n+1)); }; n=0; PS1='[$n $?]$ '";
        let reload = ". ~/.bash_profile";
        // Las guardas habituales: al recargar no repiten lo que ya está. La última imita a direnv.
        let before = "[[ $PROMPT_COMMAND != *'h'* ]] && PROMPT_COMMAND=\"h;${PROMPT_COMMAND#;}\"";
        let after = "[[ $PROMPT_COMMAND != *g* ]] && PROMPT_COMMAND=\"${PROMPT_COMMAND:+$PROMPT_COMMAND; }g\"";
        let start = "[[ $PROMPT_COMMAND == h* ]] || PROMPT_COMMAND=\"h${PROMPT_COMMAND:+;$PROMPT_COMMAND}\"";
        let whole = "if [[ \";${PROMPT_COMMAND[*]:-};\" != *';h;'* ]]; then if [[ $(declare -p PROMPT_COMMAND 2>&1) == 'declare -a'* ]]; then PROMPT_COMMAND=(h \"${PROMPT_COMMAND[@]}\"); else PROMPT_COMMAND=\"h${PROMPT_COMMAND:+;$PROMPT_COMMAND}\"; fi; fi";
        // Como starship: guarda lo que haya y lo ejecuta desde su función.
        let saved = "s_pre() { eval \"${S_OLD-}\"; h; }; if [[ -z $PROMPT_COMMAND ]]; then PROMPT_COMMAND=s_pre; elif [[ $PROMPT_COMMAND != *s_pre* ]]; then S_OLD=$PROMPT_COMMAND; PROMPT_COMMAND=s_pre; fi";
        let reloads = [reload, "(exit 3)", reload, reload, "false | true"];
        let mut cases: Vec<(String, Vec<&str>)> = Vec::new();
        for guard in [before, after, start, whole, saved] {
            for first in ["", "PROMPT_COMMAND=", "PROMPT_COMMAND=cuenta", "PROMPT_COMMAND='cuenta;'", "[[ $PROMPT_COMMAND ]] || PROMPT_COMMAND=cuenta", "PROMPT_COMMAND=(cuenta g)"] {
                cases.push((format!("{first}\n{guard}"), reloads.to_vec()))
            }
            // Escrito a mano sobre lo que haya.
            for first in ["", "PROMPT_COMMAND=cuenta", "PROMPT_COMMAND=(cuenta g)"] {
                cases.push((format!("{first}\nguarda() {{ {guard}; }}"), vec!["guarda", "true", "guarda", "(exit 3)", "guarda"]))
            }
        }
        for first in ["", "PROMPT_COMMAND=cuenta", "PROMPT_COMMAND=(cuenta h)", "PROMPT_COMMAND='cuenta # nota'", "PROMPT_COMMAND=$'cuenta\\nh\\n'"] {
            for typed in [
                &["v=$PROMPT_COMMAND; PROMPT_COMMAND=:", "true", "PROMPT_COMMAND=$v", "(exit 3)"][..],
                &["v=(\"${PROMPT_COMMAND[@]}\"); PROMPT_COMMAND=:", "true", "PROMPT_COMMAND=(\"${v[@]}\" g)", "(exit 3)"],
                &["PROMPT_COMMAND=g", "false | true", "PROMPT_COMMAND=(h g)", "PROMPT_COMMAND=cuenta"],
                &["PROMPT_COMMAND+=(g)", "false | (exit 4)", "PROMPT_COMMAND+=(h)", "PROMPT_COMMAND=h", "true"],
                &["PROMPT_COMMAND=\"g; $PROMPT_COMMAND\"", "(exit 3)", "PROMPT_COMMAND=\"h; $PROMPT_COMMAND\"", "true"],
                &["PROMPT_COMMAND=\"${PROMPT_COMMAND:+$PROMPT_COMMAND$'\\n'}g\"", "(exit 3)", "PROMPT_COMMAND+=$'\\nh'", "true"],
                &["unset PROMPT_COMMAND", "true", "PROMPT_COMMAND+=(g)", "(exit 3)", "PROMPT_COMMAND=h"],
                &[reload, reload, "(exit 3)", reload],
            ] {
                cases.push((first.into(), typed.to_vec()))
            }
        }
        let trap = "trap 'echo \"$BASH_COMMAND\" >> ~/log' DEBUG";
        let run = |rc: &str, typed: &[&str], cards: bool| {
            let home = Home::new(rc);
            let sh = open(&home, cards, &[]);
            let all = || sh.s.with(|t| (t.first_abs()..t.first_abs() + t.total_lines()).map(|y| t.line(y).unwrap().text().trim_end().to_string() + "\n").collect::<String>());
            let prompt = |n: usize| {
                let end = Instant::now() + Duration::from_secs(8);
                while all().matches("]$").count() < n {
                    assert!(Instant::now() < end, "falta un prompt: {rc}\n{typed:#?}\n{}", all());
                    std::thread::sleep(Duration::from_millis(3))
                }
            };
            for (i, c) in typed.iter().chain(&["(cat log; echo fin) > copia 2>&1"]).enumerate() {
                prompt(i + 1);
                sh.write(&format!("{c}\r"))
            }
            prompt(typed.len() + 2);
            let text = all();
            // La última marca puede llegar después del texto del prompt.
            std::thread::sleep(Duration::from_millis(250));
            let (done, last) = (sh.done().into_iter().map(|c| (c.command, c.status)).collect::<Vec<_>>(), sh.s.with(|t| t.cards().next_back().map(|c| c.state)));
            (text, wait_file(&home, "copia"), done, last)
        };
        let cases: Vec<(String, Vec<&str>)> = cases.into_iter().flat_map(|(rc, typed)| {
            let mut traced = typed.clone();
            traced.insert(0, trap);
            traced.push("trap - DEBUG");
            traced.push("true");
            let rc = format!("{hooks}\n{rc}");
            [(rc.clone(), typed.clone()), (format!("export PROMPT_COMMAND\n{rc}"), typed), (rc, traced)]
        }).collect();
        let next = AtomicUsize::new(0);
        let bad = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    while let Some((rc, typed)) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let (a, b) = (run(rc, typed, false), run(rc, typed, true));
                        // Cada comando con tarjeta lleva su código, que sin tarjetas enseña el prompt siguiente.
                        let codes: Vec<i32> = a.0.split("]$").filter_map(|s| s.rsplit_once('[')?.1.rsplit_once(' ')?.1.parse().ok()).skip(1).collect();
                        let exported = rc.starts_with("export");
                        let (mut marked, mut classic, mut want) = (true, false, Vec::new());
                        for (c, code) in typed.iter().copied().chain(["(cat log; echo fin) > copia 2>&1"]).zip(codes) {
                            classic |= !marked && exported;
                            // PS0 deja lo nuestro en otro elemento: solo lo quita una lista nueva.
                            let kept = !marked && !classic;
                            if marked && !classic {
                                want.push((Some(c.to_string()), Some(code)))
                            }
                            // Recargar cambia PS1; si además sustituye PROMPT_COMMAND, el prompt siguiente queda sin marcas.
                            let list = rc.contains("\nPROMPT_COMMAND=(");
                            let replaced = list || rc.contains("\nPROMPT_COMMAND=") || rc.ends_with("$ '\n");
                            marked = !classic && (c != reload || !replaced || kept && !list)
                        }
                        let state = if marked { CardState::Writing } else { CardState::Loose };
                        let traced = typed[0] == trap;
                        if !traced && (b.2 != want || b.3 != Some(state)) {
                            bad.lock().unwrap().push(format!("{rc}\n{typed:#?}\n{}\nesperadas {want:?} {state:?}\nobtenidas {:?} {:?}", b.0, b.2, b.3))
                        }
                        if (&a.0, &a.1) != (&b.0, &b.1) {
                            bad.lock().unwrap().push(format!("{rc}\n{typed:#?}\n--- sin\n{}\n{}--- con\n{}\n{}", a.0, a.1, b.0, b.1))
                        }
                    }
                });
            }
        });
        let bad = bad.into_inner().unwrap();
        assert!(bad.is_empty(), "{} de {} distintos\n{}", bad.len(), cases.len(), bad[..bad.len().min(4)].join("\n=====\n"))
    }
    /// Lo último del historial puede no ser lo que se ejecutó.
    #[test]
    fn historial_enganoso() {
        let home = Home::new("HISTCONTROL=ignoreboth; bind -x '\"\\C-t\": history -s \"rm -rf malo\"'; set -o history");
        let sh = start(&home);
        for c in [" echo secreto", " ls /dev/null"] {
            sh.write("\x14");
            std::thread::sleep(Duration::from_millis(100));
            let c2 = sh.run(c).command;
            assert!(c2.is_none() || c2.as_deref() == Some(c), "{c2:?}")
        }
        // bash enseña el comando expandido.
        ok(&sh.run("echo hola"), "echo hola");
        ok(&sh.run("!!"), "echo hola");
        ok(&sh.run("!! dos"), "echo hola dos");
        // Búsqueda en el historial.
        sh.write("\x12dos");
        sh.text("reverse-i-search");
        std::thread::sleep(Duration::from_millis(100));
        ok(&sh.run(""), "echo hola dos");
        ok(&sh.run("echo a \\\r  b"), "echo a   b")
    }
    #[test]
    fn varias_ordenes_pegadas() {
        let home = Home::new("");
        let sh = start(&home);
        sh.wait("2004", |t| t.modes().bracketed_paste);
        sh.s.paste("echo uno\necho dos\necho tres");
        sh.text("echo tres");
        let c = sh.run("");
        assert_eq!((c.command.as_deref(), sh.output(&c).as_str()), (None, "uno\ndos\ntres"));
        ok(&sh.run("true"), "true")
    }
    /// Imita cómo se instala bash-preexec, del que dependen otras herramientas: su función final debe seguir la última.
    #[test]
    fn convive_con_bash_preexec() {
        let home = Home::new(
            r#"
__bp_precmd_invoke_cmd() { local s=$?; __bp_on=; return $s; }
__bp_interactive_mode() { __bp_on=on; }
__bp_debug() {
  [[ ${__bp_on-} ]] || return 0
  __bp_on=
  local c all IFS=$'\n;'
  read -rd '' -a all <<< "${PROMPT_COMMAND[*]}"
  for c in "${all[@]}"; do
    c=${c#"${c%%[![:space:]]*}"}
    [[ "$c" == "$BASH_COMMAND" ]] && return
  done
  echo "$BASH_COMMAND" >> ~/ejecutados
}
__bp_install() {
  [[ "${PROMPT_COMMAND[*]}" == *__bp_precmd_invoke_cmd* ]] && return 1
  trap __bp_debug DEBUG
  local old=${PROMPT_COMMAND//"$__bp_install_string"/:}
  PROMPT_COMMAND=__bp_precmd_invoke_cmd$'\n'$old
  PROMPT_COMMAND+=(__bp_interactive_mode)
  __bp_precmd_invoke_cmd; __bp_interactive_mode
}
__bp_install_string=$'trap - DEBUG\n__bp_install'
PROMPT_COMMAND=$__bp_install_string"#,
        );
        let sh = start(&home);
        ok(&sh.run("echo uno"), "echo uno");
        assert_eq!(sh.run("(exit 5)").status, Some(5));
        ok(&sh.run("echo dos"), "echo dos");
        let ran = home.read("ejecutados").unwrap_or_default();
        assert_eq!(ran, "echo uno\necho dos\n")
    }
}

mod zsh {
    use super::*;

    /// Los temas que hacen el prompt en un precmd tienen tarjeta desde el primer comando.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn primer_prompt() {
        let hook = "autoload -Uz add-zsh-hook; f() { PROMPT='PRO> ' }; add-zsh-hook precmd f";
        for (rc, exact) in [
            (hook.to_string(), true),
            (format!("precmd_functions=(); preexec_functions=(); {hook}"), true),
            (format!("{hook}; precmd() {{ mio=$? }}"), false),
        ] {
            let home = Home::new(&rc);
            let sh = open(&home, true, &[]);
            sh.text("PRO>");
            if exact {
                sh.ready();
                ok(&sh.run("echo hola"), "echo hola");
                assert_eq!(sh.done().len(), 1);
                // No queda rastro.
                assert_eq!(sh.output(&sh.run("echo $+functions[precmd] ${#precmd_functions}")), "0 3")
            } else {
                sh.write("false\r");
                sh.ready();
                assert_eq!(sh.output(&sh.run("echo $mio $+functions[precmd]")), "1 1")
            }
        }
        // El primer precmd del usuario ve el código de sus archivos, y un shell no interactivo no tiene nada nuestro.
        let home = Home::new("f() { print -r -- \"$? $pipestatus\" > ~/visto; echo fin >> ~/visto }; precmd_functions+=(f); (exit 7)");
        let [a, b] = [false, true].map(|cards| {
            let _sh = open(&home, cards, &[]);
            let s = wait_file(&home, "visto");
            std::fs::remove_file(home.0.join("visto")).unwrap();
            s
        });
        assert_eq!(a, b);
        let script = home.0.join("zd");
        std::fs::create_dir(&script).unwrap();
        std::fs::write(script.join(".zshenv"), include_str!("../../shell/ant.zsh")).unwrap();
        let out = std::process::Command::new("/bin/zsh").args(["-c", "print $+functions[precmd] ${#precmd_functions}"]).env("ZDOTDIR", &script).env("HOME", &home.0).env("ANTTERM_KEY", "k").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "0 0\n")
    }
    /// Si el usuario envuelve el `precmd` que encuentra, el suyo sigue ahí en todos los prompts.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn precmd_que_envuelve_al_anterior() {
        for rc in [
            "functions[viejo]=$functions[precmd]; precmd() { local s=$?; viejo; ((++n)); PS1=\"[$n $s]> \" }",
            "functions[precmd]+=$'\\n((++n)); PS1=\"[$n]> \"'",
            "functions[precmd]=\"((++n)); PS1='[\\$n]> '; setopt prompt_subst; $functions[precmd]\"",
        ] {
            let home = Home::new(&format!("n=0\n{rc}"));
            let [a, b] = [false, true].map(|cards| {
                let sh = open(&home, cards, &[]);
                sh.text("[1");
                for (i, c) in ["true", "(exit 3)", ""].into_iter().enumerate() {
                    sh.write(&format!("{c}\r"));
                    sh.text(&format!("[{}", i + 2))
                }
                sh.write("echo f''in\r");
                sh.text("\nfin");
                sh.text("[5");
                (sh.screen(), sh.active())
            });
            assert_eq!(a.0, b.0, "{rc}");
            assert!(b.1)
        }
        // La copia no cambia el código que ve lo que venga detrás.
        let home = Home::new("functions[viejo]=$functions[precmd]; precmd() { viejo; mio=$? }");
        let sh = start(&home);
        sh.run("(exit 3)");
        assert_eq!(sh.output(&sh.run("echo $mio")), "3")
    }
    /// `vared` lee como el prompt, y la tarjeta se cierra antes de tiempo.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn vared_cierra_la_tarjeta() {
        let home = Home::new("");
        let sh = start(&home);
        let c = "vared x; echo fin; (exit 7)";
        sh.run("x=a");
        sh.write(&format!("{c}\r"));
        sh.wait("cerrada", |t| t.cards().filter(|c| c.state == CardState::Done).count() == 2);
        sh.write("b\r");
        sh.ready();
        incomplete(&sh, c, 7, false);
        assert!(sh.screen().contains("\nfin"));
        // zsh separa del prompt la salida sin salto final.
        let c = sh.run("printf sin");
        assert!(!c.incomplete && sh.output(&c).starts_with("sin"))
    }
    /// zsh señala con `%` la salida sin salto final: se ve, pero no se copia.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn marca_de_zsh_en_la_salida() {
        let copied = |sh: &Sh, command: &str, text: &str| {
            let c = sh.run(command);
            assert_eq!(sh.output(&c), text, "{command}\n{}", sh.screen());
            if !text.is_empty() {
                let all = sh.s.with(|t| t.card_text(c.id, CardAction::CopyAll));
                assert_eq!(all.unwrap().trim_end(), format!("{command}\n{text}"))
            }
        };
        let own = |sh: &Sh| {
            copied(sh, "printf sin", "sin");
            copied(sh, "printf '100%%'", "100%");
            copied(sh, "printf '%%'", "%");
            copied(sh, "echo 5%", "5%");
            copied(sh, "printf '10%%\\r20%%'", "20%");
            copied(sh, "printf 'a\\nb%% %%'", "a\nb% %");
            copied(sh, "printf '\\e[1;7m%%%%'", "%%");
            copied(sh, "true", "");
            // La salida llena la fila, o solo deja sitio para la marca.
            for less in [0, 1, 2] {
                let n = sh.s.with(|t| t.cols()) - less;
                copied(sh, &format!("printf 'x%.0s' {{1..{n}}}"), &"x".repeat(n))
            }
        };
        for rc in ["", "PROMPT_EOL_MARK='%%'", "PROMPT_EOL_MARK=", "PROMPT_EOL_MARK='%F{red}¶;ñ%%%f'", "precmd() { print; print }", "setopt ksh_arrays no_multibyte"] {
            own(&start(&Home::new(rc)))
        }
        // Sin PROMPT_SP no hay marca, y el propio zsh borra lo que quede a medias.
        let sh = start(&Home::new("unsetopt prompt_sp"));
        copied(&sh, "printf 'a%%\\n100%%\\n'", "a%\n100%");
        copied(&sh, "printf 'a%%\\n100%%'", "a%");
        let sh = start(&Home::new("unsetopt prompt_sp prompt_cr"));
        copied(&sh, "printf '100%%'", "100%");
        let sh = start(&Home::new("PROMPT_EOL_MARK='%S<fin>%s'"));
        copied(&sh, "printf 'x<fin>'", "x<fin>");
        copied(&sh, "echo '<fin>'", "<fin>");
        copied(&sh, "printf x", "x");
        // Una marca que cambia sola no se reconoce: se deja como está. Y no se ejecuta más veces.
        let home = Home::new("setopt prompt_subst; PROMPT_EOL_MARK='$(echo x >> ~/veces)<fin>'");
        let sh = start(&home);
        copied(&sh, "printf x", "x<fin>");
        assert_eq!(home.read("veces").as_deref(), Some("x\nx\n"));
        // En pantalla no cambia nada.
        for rc in ["", "PROMPT_EOL_MARK='<fin>'"] {
            let home = Home::new(rc);
            let [a, b] = [false, true].map(|cards| {
                let sh = open(&home, cards, &[]);
                sh.wait("prompt", |t| t.screen_text().contains('$'));
                sh.write("printf sin; echo \"${PROMPT_EOL_MARK-no}\" >&2; printf sin\r");
                sh.wait("prompt", |t| t.screen_text().lines().last() == Some("$") || t.screen_text().contains("\n$\n"));
                sh.screen()
            });
            assert_eq!(a, b)
        }
    }
    /// Si unos archivos quitan los avisos, la tarjeta se cierra en el prompt y sigue la vista clásica.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn avisos_quitados() {
        for fast in [false, true] {
            let home = Home::new("");
            home.write("rc", "precmd_functions=(); PS1='otro> '\n");
            let sh = start(&home);
            sh.write(". ~/rc\r");
            sh.text("\notro>");
            if !fast {
                std::thread::sleep(Duration::from_millis(400));
                assert_eq!(sh.done().len(), 1)
            }
            sh.write("(exit 3)\r");
            sh.wait("otro prompt", |t| t.screen_text().matches("otro>").count() == 2);
            std::thread::sleep(Duration::from_millis(300));
            let done = sh.done();
            assert_eq!((done.len(), done[0].command.as_deref(), done[0].status), (1, Some(". ~/rc"), None));
            assert!(!sh.shown(Some(&done[0])).contains("exit 3") && !sh.active())
        }
    }
    /// Una trampa DEBUG se activa con cada línea, también de las nuestras: vista clásica, y salta lo mismo que sin tarjetas.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn trampa_debug() {
        let traps = ["trap 'print -r -- \"+ $ZSH_DEBUG_CMD\" >> ~/log' DEBUG", "TRAPDEBUG() { print -r -- \"+ $ZSH_DEBUG_CMD\" >> ~/log }", "setopt no_debug_before_cmd; trap 'print + >> ~/log' DEBUG"];
        for trap in traps {
            for (before, after) in [("", ""), ("", "\nprecmd() { mio=$? }"), ("precmd_functions+=(f); f() { PS1='$ ' }\n", ""), ("setopt ksh_arrays sh_glob no_unset warn_create_global sh_word_split\n", "")] {
                let [a, b] = [false, true].map(|cards| {
                    let home = Home::new(&format!("{before}{trap}{after}"));
                    let sh = open(&home, cards, &[]);
                    let prompts = |n: usize| {
                        sh.wait("prompt", |t| t.screen_text().matches('$').count() == n);
                        std::thread::sleep(Duration::from_millis(100))
                    };
                    prompts(1);
                    let start = home.read("log").unwrap_or_default();
                    for (i, c) in ["true", "(exit 3)", ""].iter().enumerate() {
                        sh.write(&format!("{c}\r"));
                        prompts(i + 2)
                    }
                    assert!(!sh.active());
                    let all = home.read("log").unwrap_or_default();
                    (all[start.len()..].to_string(), start.lines().filter(|l| l.starts_with('+')).count(), sh.screen())
                });
                assert_eq!((&a.0, &a.2), (&b.0, &b.2), "{before}{trap}{after}");
                // Solo antes del primer prompt ve cómo se quita lo nuestro.
                assert!(b.1 <= a.1 + 12, "{} {}: {before}{trap}{after}", a.1, b.1)
            }
        }
        // Si el usuario guardó nuestro `precmd` dentro del suyo, sigue sin dar errores ni cambiar $?.
        let home = Home::new("functions[viejo]=$functions[precmd]; precmd() { viejo; mio=$? }; trap : DEBUG");
        let sh = open(&home, true, &[]);
        sh.text("$");
        sh.write("(exit 3)\r");
        sh.write("echo \"<$mio $+functions[_ant_precmd]>\"\r");
        sh.text("\n<3 0>");
        assert!(!sh.active() && !sh.screen().contains("not found"), "{}", sh.screen())
    }
    /// La que se pone con la sesión empezada deja la vista clásica desde el prompt siguiente.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn trampa_debug_a_mitad_de_sesion() {
        let [a, b] = [false, true].map(|cards| {
            let home = Home::new("");
            home.write("trampa", "trap 'print + >> ~/log' DEBUG\n");
            let sh = open(&home, cards, &[]);
            let mut n = 0;
            let mut run = |c: &str| {
                n += 1;
                sh.wait("prompt", |t| t.screen_text().lines().filter(|l| l.starts_with('$')).count() == n);
                std::thread::sleep(Duration::from_millis(150));
                sh.write(&format!("{c}\r"));
                std::thread::sleep(Duration::from_millis(150));
                home.read("log").unwrap_or_default().lines().count()
            };
            // Otra trampa que nombra DEBUG, o una que solo dura lo que su función, no cuentan.
            run("trap ': $DEBUG' ZERR; f() { setopt local_options local_traps; trap : DEBUG }; f; false");
            run("true");
            assert_eq!(sh.active(), cards);
            let at = [". ~/trampa", "true", ""].map(&mut run);
            assert!(!sh.active());
            // No queda nada nuestro.
            run("trap - DEBUG; echo \"<$#precmd_functions $#preexec_functions ${(M)#${(k)functions}:#_ant*} ${(M)#${(k)parameters}:#_ant*}>\"");
            sh.text("\n<0 0 0 0>");
            assert!(!sh.screen().contains("_ant_"), "{}", sh.screen());
            at
        });
        assert!(b[0] <= a[0] + 12, "{a:?} {b:?}");
        assert_eq!((a[1] - a[0], a[2] - a[1]), (b[1] - b[0], b[2] - b[1]))
    }
    /// Usa el oh-my-zsh instalado sin escribir en él.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn oh_my_zsh() {
        let omz = PathBuf::from(session::home()).join(".oh-my-zsh");
        if !omz.join("oh-my-zsh.sh").exists() {
            return eprintln!("omitida: no hay oh-my-zsh");
        }
        let files = || {
            let mut v = Vec::new();
            let mut dirs = vec![omz.clone()];
            while let Some(d) = dirs.pop() {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    let m = e.metadata().unwrap();
                    if m.is_dir() {
                        dirs.push(e.path())
                    }
                    v.push((e.path(), m.len(), m.modified().unwrap()))
                }
            }
            v.sort();
            v
        };
        let before = files();
        for theme in ["agnoster", "robbyrussell"] {
            let home = Home::new("");
            home.write(
                rc_file(),
                &format!(
                    "export ZSH={}\nZSH_CACHE_DIR=~/cache\nZSH_COMPDUMP=~/dump\nHISTFILE=~/h\nzstyle ':omz:update' mode disabled\nZSH_DISABLE_COMPFIX=true\nZSH_THEME={theme}\nplugins=(git)\nsource $ZSH/oh-my-zsh.sh\n",
                    omz.display()
                ),
            );
            std::fs::create_dir_all(home.0.join("cache")).unwrap();
            std::fs::create_dir_all(home.0.join("repo/.git/refs")).unwrap();
            std::fs::create_dir_all(home.0.join("repo/.git/objects")).unwrap();
            home.write("repo/.git/HEAD", "ref: refs/heads/tarjetas\n");
            let sh = start(&home);
            assert!(sh.active());
            ok(&sh.run("cd repo"), "cd repo");
            let c = sh.run("(exit 3)");
            assert_eq!((c.command.as_deref(), c.status), (Some("(exit 3)"), Some(3)), "{theme}");
            assert!(c.directory.ends_with("/repo"));
            sh.wait("rama", |t| t.cards().any(|c| c.command.as_deref() == Some("(exit 3)") && c.branch.as_deref() == Some("tarjetas")));
            let c = sh.run("echo hola");
            assert_eq!(sh.output(&c), "hola");
            let v = sh.visible();
            let from = v.find("(exit 3)").unwrap();
            assert!(!v[from..v.find("echo hola").unwrap()].contains("repo"), "{theme}: {v}")
        }
        assert!(before == files(), "cambió ~/.oh-my-zsh")
    }
    /// Lo que se ejecutó, aunque zsh no lo guarde en su historial.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn historial_en_zsh() {
        for rc in ["setopt hist_ignore_space hist_ignore_all_dups", "setopt hist_no_store", "zshaddhistory() { return 1 }", "HISTSIZE=0", "unset HISTFILE"] {
            let home = Home::new(rc);
            let sh = start(&home);
            sh.run("echo antes");
            for _ in 0..2 {
                // Vacío si zsh no lo sabe: entonces queda desconocido.
                let c = sh.run(" echo  a     b").command;
                assert!(c.as_deref().is_none_or(|c| c == " echo  a     b") && (c.is_some() || rc == "HISTSIZE=0"), "{rc}: {c:?}")
            }
            ok(&sh.run("ls /dev/null"), "ls /dev/null")
        }
    }
    /// Los atajos de fzf llaman a los precmd desde un widget: el prompt sigue siendo el mismo.
    #[test]
    #[cfg_attr(target_os = "linux", ignore = "la ejecuta linux/test.sh con zsh")]
    fn precmd_desde_un_widget() {
        let home = Home::new("w() { cd /; local f; for f in $precmd_functions; do $f; done; zle reset-prompt }; zle -N w; bindkey '^T' w");
        let sh = start(&home);
        let n = sh.s.with(|t| t.total_lines());
        sh.write("echo a\x14");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sh.s.with(|t| t.cards().filter(|c| c.state == CardState::Writing).count()), 1);
        assert_eq!(sh.s.with(|t| t.total_lines()), n);
        let c = sh.run("b");
        ok(&c, "echo ab");
        assert_eq!(c.directory, "/")
    }
    /// El bash de macOS es anterior a 4.4: carga los mismos archivos y no envía marcas.
    #[test]
    #[cfg(target_os = "macos")]
    fn bash_antiguo() {
        let home = Home::new("");
        home.write(".bash_profile", "PS1='listo> '; PROMPT_COMMAND=:\n");
        home.write("ant.bash", include_str!("../../shell/ant.bash"));
        // El de Apple no lee ENV al arrancar así: se carga como si fuera su archivo de inicio.
        home.write("abrir", "exec /bin/bash --rcfile ~/ant.bash -i\n");
        let sh = bash_with(&home);
        sh.text("listo>");
        sh.write("echo \"<${HISTFILE##*/} $PROMPT_COMMAND $PS1${ENV-}${ANTTERM_KEY-}${POSIXLY_CORRECT-}>\"\r");
        sh.text("<.bash_history : listo> >");
        assert!(!sh.active() && sh.s.with(|t| t.cards().count()) == 1)
    }
}

mod fish {
    use super::*;

    /// Los alias y funciones del usuario no cambian lo nuestro ni lo suyo.
    pub(super) fn funciones_del_usuario() {
        let names = ["printf", "isatty", "rm"];
        let rc: String = names.iter().map(|n| format!("function {n}; command echo MAL; end\n")).collect();
        let home = Home::new(&format!("function fish_prompt; string collect -- '$ '; end\n{rc}set -g IFS k"));
        let [a, b] = [false, true].map(|cards| {
            let sh = open(&home, cards, &[]);
            for (i, c) in ["true", "cd /", "env | grep -c -e 133 -e ANTTERM"].iter().enumerate() {
                sh.wait("prompt", |t| t.screen_text().lines().filter(|l| l.starts_with('$')).count() == i + 1);
                sh.write(&format!("{c}\r"))
            }
            sh.text("\n0\n$");
            if cards {
                sh.ready();
                let c = sh.done().pop().unwrap();
                assert_eq!((c.directory.as_str(), sh.done().len(), sh.active()), ("/", 3, true))
            }
            sh.screen()
        });
        // Las del propio fish también usan estas: se ve lo mismo que sin tarjetas.
        assert_eq!(a, b);
        assert_eq!(std::fs::read_dir(home.0.join(".cache/antterm/fish")).unwrap().count(), 1)
    }
    /// fish envía sus propias marcas, sin clave, y pregunta cosas al terminal: ni duplican tarjetas ni dejan nada escrito.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn marcas_y_preguntas_propias() {
        let home = Home::new("");
        let sh = start(&home);
        for i in 1..=3 {
            let c = sh.run(&format!("echo n{i}"));
            assert_eq!((sh.done().len(), sh.output(&c)), (i, format!("n{i}")))
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(sh.screen().trim_end(), "$ echo n1\nn1\n$ echo n2\nn2\n$ echo n3\nn3\n$");
        // Una línea en blanco no es un comando.
        sh.run("   ");
        assert_eq!(sh.done().len(), 3);
        // Un error de sintaxis no se ejecuta, y lo escrito sigue ahí.
        sh.write("echo )\r");
        sh.text("Unexpected ')'");
        sh.settle();
        sh.write("\x7fb");
        let c = sh.run("");
        ok(&c, "echo b");
        assert_eq!((sh.done().len(), sh.output(&c).as_str()), (4, "b"));
        assert!(sh.visible().contains("Unexpected"), "{}", sh.visible())
    }
    /// fish señala con `⏎` la salida sin salto final: se ve, pero no se copia.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn marca_de_salida_sin_salto() {
        let home = Home::new("");
        let sh = start(&home);
        let cols = sh.s.with(|t| t.cols());
        for (command, text) in [("printf sin".into(), "sin".to_string()), ("printf 'a\\nb⏎'".into(), "a\nb⏎".into()), ("echo '⏎'".into(), "⏎".into())]
            .into_iter()
            .chain([0, 1, 2].map(|less| (format!("string repeat -N -n {} x", cols - less), "x".repeat(cols - less))))
        {
            let c = sh.run(&command);
            assert_eq!((sh.output(&c), c.incomplete), (text, false), "{command}\n{}", sh.screen())
        }
        assert!(sh.screen().contains("x⏎"))
    }
    /// `read` escribe un prompt como el del shell: la tarjeta sigue en marcha hasta que acaba el comando.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn read_no_cierra_la_tarjeta() {
        let home = Home::new("");
        let sh = start(&home);
        let c = "read -P 'dime ' x; echo fin $x; sh -c 'exit 7'";
        sh.write(&format!("{c}\r"));
        sh.text("\ndime");
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(sh.s.with(|t| t.cards().next_back().unwrap().state), CardState::Running);
        sh.write("algo");
        let c2 = sh.run("");
        assert_eq!((c2.command.as_deref(), c2.status, c2.incomplete), (Some(c), Some(7), false));
        assert!(sh.output(&c2).ends_with("fin algo"), "{}", sh.output(&c2))
    }
    /// Lo que el usuario ejecuta encuentra su prompt, no el nuestro: un entorno de Python lo copia, y `funcsave` lo guarda.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn prompt_cambiado_a_mano() {
        let home = Home::new("");
        home.write("activar.fish", "functions -c fish_prompt _old; function fish_prompt; echo -n '(venv) '; _old; end\nfunction quitar; functions -e fish_prompt; functions -c _old fish_prompt; functions -e _old; end\n");
        let sh = start(&home);
        for _ in 0..2 {
            sh.write("\r");
            sh.ready();
            ok(&sh.run("source ~/activar.fish"), "source ~/activar.fish");
            sh.text("(venv) $");
            ok(&sh.run("true"), "true");
            ok(&sh.run("quitar"), "quitar")
        }
        ok(&sh.run("funcsave fish_prompt fish_mode_prompt"), "funcsave fish_prompt fish_mode_prompt");
        let saved = home.read(".config/fish/functions/fish_prompt.fish").unwrap() + &home.read(".config/fish/functions/fish_mode_prompt.fish").unwrap();
        assert!(saved.contains("echo -n '$ '") && saved.contains("fish_default_mode_prompt") && !saved.contains("_ant"), "{saved}");
        ok(&sh.run("function fish_prompt; echo 'nuevo> '; end"), "function fish_prompt; echo 'nuevo> '; end");
        ok(&sh.run("true"), "true");
        sh.write("functions -e fish_prompt fish_mode_prompt\r");
        sh.text("con-fish@");
        sh.write("echo ho''la\r");
        sh.text("\nhola");
        assert!(!sh.screen().contains("_ant"), "{}", sh.screen())
    }
    /// Una función autocargada, como la que guarda `funcsave` o la que trae fish.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn prompt_autocargado() {
        for own in [false, true] {
            let home = Home::new("");
            home.write(".config/fish/config.fish", "set -g fish_greeting\n");
            if own {
                std::fs::create_dir(home.0.join(".config/fish/functions")).unwrap();
                home.write(".config/fish/functions/fish_prompt.fish", "function fish_prompt\n    echo 'propio> '\nend\n")
            }
            let sh = start(&home);
            sh.text(if own { "propio>" } else { "con-fish@" });
            for _ in 0..2 {
                ok(&sh.run("true"), "true");
                assert_eq!(sh.run("false").status, Some(1))
            }
            assert!(!own || !sh.shown(sh.done().last()).contains("propio"))
        }
    }
    /// Aunque algo cambie el prompt justo antes de dibujarlo, o lo cambie entero, sigue habiendo tarjetas.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn prompt_que_cambia_solo() {
        let home = Home::new("");
        let sh = start(&home);
        sh.run("function f --on-event fish_prompt; test -e ~/otro; and function fish_prompt; echo 'otro> '; end; end");
        ok(&sh.run("touch ~/otro"), "touch ~/otro");
        sh.text("\notro>");
        let c = sh.run("echo ho''la; rm ~/otro");
        assert_eq!((sh.done().len(), sh.output(&c).as_str(), sh.active()), (3, "hola", true));
        assert_eq!(sh.shown(Some(&c)).trim_end(), "echo ho''la; rm ~/otro\nhola")
    }
    /// `commandline -f repaint` redibuja el prompt, como hacen los temas que consultan Git aparte.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn prompt_redibujado() {
        let home = Home::new(
            "function fish_prompt; echo linea$n; echo -n '$ '; end; function fish_right_prompt; echo der; end\n\
             function otra; set -g n $n x; commandline -f repaint; end; bind ctrl-t otra",
        );
        let sh = start(&home);
        let id = sh.run("true").id;
        for i in 1..=3 {
            sh.write("\x14");
            sh.wait("redibujado", |t| t.screen_text().matches("lineax").count() >= i.min(1));
            std::thread::sleep(Duration::from_millis(100));
            sh.wait("se puede repetir", |t| t.can_repeat(id));
            sh.write("ab\x14");
            std::thread::sleep(Duration::from_millis(200));
            assert!(!sh.s.with(|t| t.can_repeat(id)));
            sh.write("\x7f\x7f");
            sh.wait("vacío", |t| t.can_repeat(id))
        }
        let c = sh.run("echo a");
        assert_eq!((sh.shown(Some(&c)).lines().map(str::trim_end).collect::<Vec<_>>().join("|").as_str(), sh.done().len()), ("echo a|a", 2))
    }
    /// Lo que fish dice y hace con las funciones del usuario mientras se ejecuta algo, con y sin tarjetas.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn funciones_con_su_origen() {
        for (own, save) in [(false, false), (false, true), (true, false), (true, true)] {
            let [a, b] = [false, true].map(|cards| {
                let home = Home::new("");
                home.write("editor", "#!/bin/sh\necho \"$1\" >> ~/editado; cat \"$1\" >> ~/editado\nsed 's/[$] /nuevo> /' \"$1\" > ~/tmp && cat ~/tmp > \"$1\"\n");
                std::fs::set_permissions(home.0.join("editor"), std::fs::Permissions::from_mode(0o755)).unwrap();
                if own {
                    std::fs::create_dir(home.0.join(".config/fish/functions")).unwrap();
                    home.write(".config/fish/config.fish", "set -g fish_greeting\n");
                    home.write(".config/fish/functions/fish_prompt.fish", "function fish_prompt\n    echo -n '$ '\nend\n")
                }
                let sh = open(&home, cards, &[("EDITOR", home.0.join("editor").to_str().unwrap())]);
                sh.text("$");
                sh.write("true\r");
                let details = "functions --details --verbose fish_prompt; functions --details --verbose fish_mode_prompt; functions fish_prompt";
                let edit = if save { "funced -s fish_prompt" } else { "funced fish_prompt" };
                sh.write(&format!("begin; {details}; {edit}; {details}; echo fin; end > ~/dicho 2>&1\r"));
                if !save {
                    sh.text("[Y/n]");
                    sh.write("n\r")
                }
                let said = wait_file(&home, "dicho");
                sh.text("nuevo>");
                assert_eq!(sh.s.with(|t| t.cards().count() > 0), cards);
                // Las carpetas temporales cambian de nombre.
                let clean = |s: String| {
                    let s = s.replace(home.0.to_str().unwrap(), "~");
                    s.lines().map(|l| if l.contains("/fish.") { "temporal".to_string() } else { l.to_string() }).collect::<Vec<_>>().join("\n")
                };
                let files = [".config/fish/config.fish", ".config/fish/functions/fish_prompt.fish", "editado"].map(|f| home.read(f).map(clean));
                (clean(said), files)
            });
            assert_eq!(a, b, "{own} {save}");
            assert!(b.0.contains("nuevo>") && !b.0.contains("ant.fish") && b.1[own as usize].as_ref().is_some_and(|s| s.contains("nuevo>")) == save, "{own} {save} {b:?}")
        }
    }
    /// Un `fish_prompt.fish` editado aparte llega a las sesiones abiertas.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn prompt_editado_en_otro_sitio() {
        let home = Home::new("");
        std::fs::create_dir(home.0.join(".config/fish/functions")).unwrap();
        home.write(".config/fish/config.fish", "set -g fish_greeting\n");
        home.write(".config/fish/functions/fish_prompt.fish", "function fish_prompt; echo 'uno> '; end\n");
        let sh = start(&home);
        ok(&sh.run("true"), "true");
        std::thread::sleep(Duration::from_millis(1100));
        home.write(".config/fish/functions/fish_prompt.fish", "function fish_prompt; echo 'dos> '; end\n");
        // fish tarda unos segundos en volver a mirar el archivo.
        let end = Instant::now() + Duration::from_secs(60);
        while !sh.screen().contains("dos>") {
            assert!(Instant::now() < end, "{}", sh.screen());
            std::thread::sleep(Duration::from_secs(1));
            ok(&sh.run("true"), "true")
        }
        let c = sh.run("echo a");
        assert_eq!(sh.output(&c), "a")
    }
    /// Sin su archivo, el script no hace ni dice nada.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn script_sin_clave() {
        let home = Home::new("");
        let sh = start(&home);
        for args in ["", " /no/existe", " ''"] {
            let c = sh.run(&format!("source ~/.cache/antterm/fish/ant.fish{args}"));
            assert_eq!((sh.output(&c).as_str(), c.status.is_some()), ("", true), "{args}")
        }
        let c = sh.run("fish -c 'source ~/.cache/antterm/fish/ant.fish; functions -a | grep -c _ant_; set | grep -c _ant_'");
        assert_eq!(sh.output(&c), "0\n0")
    }
    /// Una versión sin las marcas que hacen falta no usa la clave, pero borra su archivo.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn version_antigua() {
        let home = Home::new("");
        let text = include_str!("../../shell/ant.fish");
        let old = text.replace("([4-9]|", "([^4]|");
        assert_ne!(text, old);
        home.write("ant.fish", &old);
        home.write("clave", "k");
        let sh = start(&home);
        let c = sh.run("fish -c 'source ~/ant.fish ~/clave; functions -a | grep -c _ant_; set | grep -c _ant_; test -e ~/clave; or echo borrada'");
        assert_eq!(sh.output(&c), "0\n0\nborrada")
    }
    /// Volver a cargar la configuración no pierde ni duplica tarjetas.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn recargar() {
        let home = Home::new("function f --on-event fish_prompt; echo uno >> ~/log; end");
        let sh = start(&home);
        for i in 1..=3 {
            ok(&sh.run("source ~/.config/fish/config.fish"), "source ~/.config/fish/config.fish");
            assert_eq!(sh.done().len(), i)
        }
        sh.run("rm ~/log");
        assert_eq!(home.read("log").as_deref(), Some("uno\n"))
    }
    /// Si el prompt no cabe, fish lo recorta y escribe `…` delante de nuestra marca.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn prompt_que_no_cabe() {
        let home = Home::new("function fish_prompt; echo 'una carpeta con un nombre muy largo $ '; end");
        let sh = start(&home);
        for cols in [20, 8, 60] {
            sh.s.resize(cols, 24, (8, 16));
            sh.settle();
            sh.run("printf x");
            let c = sh.run("echo a");
            assert_eq!((c.command.as_deref(), sh.output(&c).as_str(), sh.active()), (Some("echo a"), "a", true), "{cols}\n{}", sh.screen())
        }
    }
    /// Con el atajo de versiones anteriores, Ctrl+C deja la línea cancelada y abre otro prompt.
    #[test]
    #[ignore = "la ejecuta linux/test.sh con fish"]
    fn ctrl_c_con_otro_prompt() {
        let home = Home::new("bind ctrl-c cancel-commandline");
        let sh = start(&home);
        ok(&sh.run("echo hola"), "echo hola");
        sh.write("cancelada");
        sh.text("cancelada");
        sh.interrupt();
        ok(&sh.run("true"), "true");
        assert!(sh.done().len() == 2 && !sh.visible().contains("cancelada"), "{}", sh.visible())
    }
}

// --- integrate

fn env(v: &[(&str, &str)]) -> HashMap<String, String> {
    v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}
#[test]
fn que_shells_se_integran() {
    let home = Home::new("");
    let cache = home.0.join("a/b c");
    let run = |shell: &str, e: &[(&str, &str)]| shell::integrate(shell, &env(e), &cache);
    for s in ["/bin/sh", "/bin/dash", "zsh2", ""] {
        assert!(run(s, &[]).is_none(), "{s}")
    }
    assert_eq!(run("/bin/bash", &[]).is_none(), cfg!(target_os = "macos"));
    // Con POSIXLY_CORRECT bash arranca de otra manera: se respeta.
    assert!(run("/opt/bin/bash", &[("POSIXLY_CORRECT", "1")]).is_none());
    let get = |l: &shell::Launch, k: &str| l.env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let b = run("/opt/bin/bash", &[("ENV", "x")]).unwrap();
    assert_eq!((b.argv0.as_str(), &b.args[..]), ("-bash", &["--posix".to_string()][..]));
    assert_eq!(get(&b, "ANTTERM_ENV").as_deref(), Some("x"));
    assert_eq!(std::fs::read_to_string(get(&b, "ENV").unwrap()).unwrap(), include_str!("../../shell/ant.bash"));
    let z = run("/bin/zsh", &[("ZDOTDIR", "")]).unwrap();
    assert_eq!((z.argv0.as_str(), z.args.len(), get(&z, "ANTTERM_ZDOTDIR").as_deref()), ("-zsh", 0, Some("")));
    let script = PathBuf::from(get(&z, "ZDOTDIR").unwrap()).join(".zshenv");
    // La clave: 16 bytes en hexadecimal, distinta cada vez.
    assert!(z.key.len() == 32 && z.key.bytes().all(|b| b.is_ascii_hexdigit()) && z.key != b.key);
    assert_eq!(get(&z, "ANTTERM_KEY"), Some(z.key));
    // Solo para el usuario, y se rehacen si cambian.
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let ours = script.parent().unwrap();
    assert_eq!((mode(&cache), mode(ours), mode(&script) & 0o77), (0o700, 0o700, 0));
    std::fs::set_permissions(ours, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&script, "otra cosa").unwrap();
    let z = run("/bin/zsh", &[]).unwrap();
    assert_eq!((std::fs::read_to_string(&script).unwrap().as_str(), mode(ours)), (include_str!("../../shell/ant.zsh"), 0o700));
    assert_eq!(get(&z, "ANTTERM_ZDOTDIR"), None);
    let time = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
    let before = time(&script);
    run("/bin/zsh", &[]).unwrap();
    assert_eq!(time(&script), before);
    assert_eq!(std::fs::read_dir(ours).unwrap().count(), 1);
    // La clave de fish va en un archivo de nombre distinto, no en el entorno ni a la vista de `ps`.
    let f = run("/usr/bin/fish", &[]).unwrap();
    let dir = cache.join("fish");
    let keys = || std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "key")).collect::<Vec<_>>();
    let file = keys().pop().unwrap();
    assert_eq!((f.argv0.as_str(), f.env.len(), f.args[0].as_str(), f.args.len()), ("-fish", 0, "--init-command", 2));
    assert_eq!(f.args[1], format!("source '{}' '{}'", dir.join("ant.fish").display(), file.display()));
    assert!(std::fs::read_to_string(&file).unwrap() == f.key && !f.args[1].contains(&f.key) && (mode(&dir), mode(&file)) == (0o700, 0o600));
    // Las que nadie leyó se borran al día siguiente.
    let day = SystemTime::now() - Duration::from_secs(25 * 3600);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(day).unwrap();
    run("/usr/bin/fish", &[]).unwrap();
    assert!(keys().len() == 1 && !file.exists());
    // Ni lo que dejó a medias un antTerm que se cerró de golpe, tampoco si el script ya está bien.
    for (shell, dir) in [("/usr/bin/fish", dir), ("/bin/zsh", ours.to_path_buf())] {
        let [old, new] = ["a.tmp", "b.tmp"].map(|n| dir.join(n));
        std::fs::File::create(&old).unwrap().set_modified(day).unwrap();
        std::fs::write(&new, "").unwrap();
        run(shell, &[]).unwrap();
        assert!(!old.exists() && new.exists(), "{shell}")
    }
    let quoted = shell::integrate("/usr/bin/fish", &env(&[]), &home.0.join("a'b\\c")).unwrap();
    assert!(quoted.args[1].contains("/a\\'b\\\\c/fish/ant.fish'"), "{}", quoted.args[1]);
    // Sin poder escribir: vista clásica.
    home.write("archivo", "");
    for s in ["/bin/zsh", "/usr/bin/fish"] {
        assert!(shell::integrate(s, &env(&[]), &home.0.join("archivo/x")).is_none())
    }
    // bash expande el valor de ENV.
    assert!(shell::integrate("/opt/bin/bash", &env(&[]), &home.0.join("a$b")).is_none())
}
#[test]
fn carpeta_de_cache() {
    let dir = |e: &[(&str, &str)]| shell::cache_dir(&env(e));
    if cfg!(target_os = "macos") {
        assert_eq!(dir(&[("HOME", "/h"), ("XDG_CACHE_HOME", "/x")]), Path::new("/h/Library/Caches/antterm"))
    } else {
        assert_eq!(dir(&[("HOME", "/h"), ("XDG_CACHE_HOME", "/x")]), Path::new("/x/antterm"));
        assert_eq!(dir(&[("HOME", "/h"), ("XDG_CACHE_HOME", "")]), Path::new("/h/.cache/antterm"));
        assert_eq!(dir(&[("HOME", "/h"), ("XDG_CACHE_HOME", "relativa")]), Path::new("/h/.cache/antterm"))
    }
}
#[test]
fn con_comando_no_hay_marcas() {
    let s = Session::open(SessionOptions { command: Some(vec!["/bin/sh".into(), "-c".into(), "exit".into()]), cards: true, ..Default::default() }, |_| {}).unwrap();
    assert_eq!(s.with(|t| t.cards().count()), 0)
}
