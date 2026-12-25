//! Rama actual leyendo los archivos de Git, sin ejecutar `git`.
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Rama de la carpeta, o los 7 primeros caracteres del hash con HEAD separado. Toca el disco.
pub fn current(dir: &Path) -> Option<String> {
    // Como git, se sube por la ruta real y no por la de un enlace simbólico.
    let dir = dir.canonicalize().ok()?;
    for d in dir.ancestors() {
        let git = d.join(".git");
        if git.is_dir() {
            // Una carpeta `.git` sin HEAD no es un repositorio: se sigue subiendo.
            if let Some(head) = read(&git.join("HEAD")) {
                return name(&head);
            }
        } else if let Some(link) = read(&git) {
            // Worktree o submódulo.
            let target: PathBuf = d.join(link.strip_prefix("gitdir:")?.trim());
            return name(&read(&target.join("HEAD"))?);
        }
    }
    None
}
fn name(head: &str) -> Option<String> {
    let head = head.trim();
    if let Some(r) = head.strip_prefix("ref:") {
        let r = r.trim();
        // Con el formato reftable, HEAD contiene siempre `.invalid`.
        return Some(r.strip_prefix("refs/heads/").unwrap_or(r)).filter(|r| !r.is_empty() && *r != ".invalid").map(String::from);
    }
    (head.len() >= 40 && head.bytes().all(|b| b.is_ascii_hexdigit())).then(|| head[..7].into())
}
/// Solo archivos normales, porque abrir una tubería podría bloquear, y sin leer más de lo que ocupa una ruta.
fn read(p: &Path) -> Option<String> {
    if !p.metadata().ok()?.is_file() {
        return None;
    }
    let mut s = String::new();
    File::open(p).ok()?.take(8192).read_to_string(&mut s).ok()?;
    Some(s)
}
