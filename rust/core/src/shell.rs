//! Arranca el shell del usuario con las marcas de las tarjetas, sin tocar sus archivos.
use std::collections::HashMap;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub struct Launch {
    pub argv0: String,
    pub args: Vec<String>,
    /// Se añaden al entorno del shell.
    pub env: Vec<(String, String)>,
    /// La que llevan las marcas de esta sesión.
    pub key: String,
}

/// Carpeta de antTerm para archivos que se pueden rehacer, según el entorno del shell.
pub fn cache_dir(env: &HashMap<String, String>) -> PathBuf {
    let home = PathBuf::from(env.get("HOME").filter(|h| !h.is_empty()).cloned().unwrap_or_else(crate::session::home));
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Caches")
    } else {
        env.get("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".cache"))
    };
    base.join("antterm")
}

/// Cómo arrancar `shell` como shell de inicio de sesión con marcas. `None` si no se puede: se arranca como siempre.
/// `env` es el entorno que tendría el shell.
pub fn integrate(shell: &str, env: &HashMap<String, String>, cache: &Path) -> Option<Launch> {
    let key = new_key().ok()?;
    let name = shell.rsplit('/').next()?;
    let mut vars = vec![];
    // El script devuelve su valor a la variable que se usa para cargarlo.
    let mut replace = |name: &str, value: String| {
        vars.extend(env.get(name).map(|v| (format!("ANTTERM_{name}"), v.clone())));
        vars.push((name.into(), value))
    };
    let args = match name {
        // Un /etc/zshenv que decide ZDOTDIR no lo haría igual, o dejaría sin leer el script.
        "zsh" if !["/etc/zshenv", "/etc/zsh/zshenv"].iter().any(|p| fs::read_to_string(p).is_ok_and(|s| s.contains("ZDOTDIR"))) => {
            let dir = cache.join("zsh");
            install(cache, &dir, ".zshenv", include_str!("../shell/ant.zsh"), &key).ok()?;
            replace("ZDOTDIR", dir.to_str()?.into());
            vec![]
        }
        // El de macOS es bash 3.2. Con POSIXLY_CORRECT, bash lee otros archivos de inicio.
        "bash" if !(cfg!(target_os = "macos") && shell == "/bin/bash") && !env.contains_key("POSIXLY_CORRECT") => {
            let dir = cache.join("bash");
            // bash expande el valor de ENV.
            let script = dir.join("ant.bash").to_str().filter(|p| !p.contains(['$', '`', '\\', '"', '\'']))?.to_string();
            install(cache, &dir, "ant.bash", include_str!("../shell/ant.bash"), &key).ok()?;
            replace("ENV", script);
            vec!["--posix".into()]
        }
        // Su script se carga después de los archivos del usuario: la clave va en un archivo, que borra al leerlo, porque en
        // el entorno la heredarían los programas que ellos arranquen.
        "fish" => {
            let dir = cache.join("fish");
            install(cache, &dir, "ant.fish", include_str!("../shell/ant.fish"), &key).ok()?;
            let file = dir.join(format!("{}.key", new_key().ok()?));
            OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file).and_then(|mut f| f.write_all(key.as_bytes())).ok()?;
            let quoted = |p: &Path| Some(format!("'{}'", p.to_str()?.replace('\\', "\\\\").replace('\'', "\\'")));
            return Some(Launch {
                argv0: "-fish".into(),
                args: vec!["--init-command".into(), format!("source {} {}", quoted(&dir.join("ant.fish"))?, quoted(&file)?)],
                env: vec![],
                key,
            });
        }
        _ => return None,
    };
    vars.push(("ANTTERM_KEY".into(), key.clone()));
    Some(Launch { argv0: format!("-{name}"), args, env: vars, key })
}

fn new_key() -> io::Result<String> {
    let mut b = [0u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

/// Borra las claves que nadie leyó, por ejemplo porque config.fish arrancó otro programa en su lugar, y los scripts que se
/// quedaron a medio instalar.
fn remove_old_files(dir: &Path) {
    let old = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() > 24 * 3600));
    for f in fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
        if f.extension().is_some_and(|e| e == "key" || e == "tmp") && old(&f) {
            let _ = fs::remove_file(f);
        }
    }
}

/// Escribe el script si cambió, sin que otro shell que arranque a la vez lo vea a medias.
fn install(cache: &Path, dir: &Path, name: &str, text: &str, unique: &str) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    for d in [cache, dir] {
        if fs::metadata(d)?.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(d, Permissions::from_mode(0o700))?
        }
    }
    remove_old_files(dir);
    let path = dir.join(name);
    if fs::read(&path).is_ok_and(|b| b == text.as_bytes()) {
        return Ok(());
    }
    let new = dir.join(format!("{unique}.tmp"));
    let written = OpenOptions::new().write(true).create_new(true).mode(0o700).open(&new).and_then(|mut f| f.write_all(text.as_bytes()));
    written.and_then(|_| fs::rename(&new, &path)).inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
}
