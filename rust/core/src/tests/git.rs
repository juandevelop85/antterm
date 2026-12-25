use crate::git::command::Env;
use crate::git::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Repositorio temporal aislado de la configuración del usuario; el remoto es una carpeta local.
struct Sandbox {
    dir: PathBuf,
    work: String,
    repo: Repository,
}
fn isolated() -> Env {
    [
        ("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_SYSTEM", "/dev/null"), ("GIT_AUTHOR_NAME", "Ana"), ("GIT_AUTHOR_EMAIL", "ana@example.com"),
        ("GIT_COMMITTER_NAME", "Ana"), ("GIT_COMMITTER_EMAIL", "ana@example.com"), ("LC_ALL", "C"),
    ]
    .map(|(k, v)| (k.into(), v.into()))
    .into()
}
fn git_in(dir: &str, a: &[&str]) -> String {
    let r = run(&find("git").unwrap(), a, dir, &isolated(), None, 15.0);
    assert!(r.ok(), "git {a:?}: {}", r.message());
    r.line()
}
impl Sandbox {
    fn new() -> Self {
        Self::make(false)
    }
    fn make(remote: bool) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("ant-git-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let work = dir.join("con espacio ñ").to_str().unwrap().to_string();
        std::fs::create_dir_all(&work).unwrap();
        git_in(&work, &["init", "-q", "-b", "main"]);
        if remote {
            let r = dir.join("remoto.git");
            git_in(&work, &["init", "-q", "--bare", "-b", "main", r.to_str().unwrap()]);
            git_in(&work, &["remote", "add", "origin", r.to_str().unwrap()]);
        }
        let mut repo = Repository::discover(&work).unwrap();
        repo.environment = isolated();
        Sandbox { dir, work, repo }
    }
    fn git(&self, a: &[&str]) -> String {
        git_in(&self.work, a)
    }
    fn file(&self, n: &str, s: &str) {
        std::fs::write(Path::new(&self.work).join(n), s).unwrap()
    }
    fn commit_with(&self, n: &str, s: &str) {
        self.file(n, s);
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", n]);
    }
    fn commit(&self, n: &str) {
        self.commit_with(n, n)
    }
    fn snap(&self) -> RepoSnapshot {
        self.scope(GraphScope::Branch)
    }
    fn scope(&self, s: GraphScope) -> RepoSnapshot {
        self.repo.snapshot(&s, 200, None).unwrap()
    }
    fn subjects(&self, n: usize) -> Vec<String> {
        self.git(&["log", &format!("-{n}"), "--format=%s"]).lines().map(String::from).collect()
    }
    fn script(&self, path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, body).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn subj(c: &[Commit]) -> Vec<&str> {
    c.iter().map(|c| c.subject.as_str()).collect()
}
fn paths(c: &[FileChange]) -> Vec<&str> {
    c.iter().map(|c| c.path.as_str()).collect()
}

fn c(id: &str, parents: &[&str]) -> Commit {
    Commit { id: id.into(), parents: parents.iter().map(|p| p.to_string()).collect(), ..Default::default() }
}
#[test]
fn graph_linear() {
    let r = layout(&[c("b", &["a"]), c("a", &[])]);
    assert!(r[0].column == 0 && r[1].column == 0);
    assert_eq!(r[1].segments, [GraphSegment { from: 0, to: 0, color: 0, top: true }]);
}
#[test]
fn graph_fork_and_merge() {
    // M fusiona f en b; ambos salen de a.
    let r = layout(&[c("M", &["b", "f"]), c("f", &["a"]), c("b", &["a"]), c("a", &[])]);
    assert_eq!(r.iter().map(|r| r.column).take(3).collect::<Vec<_>>(), [0, 1, 0]);
    assert_eq!(r[0].segments.iter().filter(|s| !s.top).map(|s| s.to).collect::<Vec<_>>(), [0, 1]);
    assert!(r[3].segments.iter().all(|s| s.top && s.to == r[3].column));
    assert!(r[0].color == r[2].color && r[0].color != r[1].color);
}
/// Todo carril que sale por abajo de una fila entra por arriba en la siguiente.
#[test]
fn graph_continuity() {
    let r = layout(&[c("h", &["g"]), c("x", &["y", "z", "w"]), c("g", &["z"]), c("w", &["y"]), c("z", &["y"]), c("y", &["a"]), c("q", &[]), c("a", &[])]);
    for w in r.windows(2) {
        let set = |v: Vec<usize>| v.into_iter().collect::<std::collections::BTreeSet<_>>();
        let out = set(w[0].segments.iter().filter(|s| !s.top).map(|s| s.to).collect());
        assert_eq!(out, set(w[1].segments.iter().filter(|s| s.top).map(|s| s.from).collect()));
    }
}

#[test]
fn outside_repo() {
    assert!(Repository::discover("/usr/share").is_none());
}
#[test]
fn unborn_stage_unstage_commit() {
    let s = Sandbox::new();
    s.file("a ñ.txt", "x");
    s.file("-raro*.txt", "y");
    let n = s.snap();
    assert!(n.head.is_none() && n.branch.as_deref() == Some("main") && n.changes.len() == 2 && n.changes.iter().all(|c| c.is_untracked));
    assert!(s.repo.stage(&n.changes).ok());
    let n = s.snap();
    assert!(n.staged().len() == 2 && n.unstaged().is_empty());
    assert!(s.repo.unstage(&n.staged()[..1], false).ok());
    assert_eq!(s.snap().staged().len(), 1);
    assert!(s.repo.stage_all().ok() && s.repo.commit("Título\n\n# no es comentario", false).ok());
    assert!(s.repo.last_message() == "Título\n\n# no es comentario" && s.snap().changes.is_empty());
    assert!(s.repo.commit("Otro", true).ok() && s.subjects(9) == ["Otro"]);
    assert!(!s.repo.commit("vacío", false).ok());
}
#[test]
fn status_rename_diff_discard() {
    let s = Sandbox::new();
    s.commit_with("uno", "1\n2\n3\n4\n5\n");
    s.commit("dos");
    s.git(&["mv", "uno", "tres"]);
    s.file("dos", "cambio\n");
    let n = s.snap();
    let (st, un) = (n.staged(), n.unstaged());
    assert!(st[0].path == "tres" && st[0].original.as_deref() == Some("uno") && paths(&un) == ["dos"]);
    assert!(s.repo.diff(&un[0], false).contains("+cambio"));
    assert!(s.repo.discard(&un[0]).ok() && s.repo.unstage(&st, true).ok());
    let after = s.snap().changes;
    let mut names = paths(&after);
    names.sort();
    assert_eq!(names, ["tres", "uno"]);
    s.file("nuevo", "hola\n");
    let n = s.snap();
    assert!(s.repo.diff(n.changes.iter().find(|c| c.path == "nuevo").unwrap(), false).contains("+hola"));
}
#[test]
fn origin_from_reflog_and_default() {
    let s = Sandbox::new();
    s.commit("m1");
    s.git(&["branch", "develop"]);
    s.commit("m2");
    s.git(&["switch", "-q", "develop"]);
    s.commit("d1");
    assert!(s.repo.create_branch("feature/x", None).ok());
    s.commit("f1");
    s.commit("f2");
    // Creada desde HEAD: el reflog no dice la rama, se usa la principal.
    let b = s.snap().base.unwrap();
    assert_eq!((b.name.as_str(), b.source, b.ahead, b.behind), ("main", BaseSource::DefaultBranch, 3, 1));
    s.git(&["switch", "-qc", "feature/y", "develop"]);
    s.commit("y1");
    let n = s.snap();
    let b = n.base.unwrap();
    assert_eq!((b.name.as_str(), b.source, b.ahead, b.behind), ("develop", BaseSource::Reflog, 1, 0));
    assert_eq!(b.merge_base, s.git(&["rev-parse", "develop"]));
    assert_eq!(n.own.into_iter().collect::<Vec<_>>(), [s.git(&["rev-parse", "HEAD"])]);
    let chosen = s.repo.snapshot(&GraphScope::Branch, 200, Some("main")).unwrap().base.unwrap();
    assert!(chosen.name == "main" && chosen.source == BaseSource::Chosen);
    s.git(&["switch", "-q", "main"]);
    assert!(s.snap().base.is_none());
}
#[test]
fn graph_scopes() {
    let s = Sandbox::new();
    s.commit("a");
    s.git(&["tag", "v1"]);
    s.git(&["switch", "-qc", "otra"]);
    s.commit("o");
    s.git(&["switch", "-q", "main"]);
    s.commit("b");
    assert_eq!(subj(&s.snap().commits), ["b", "a"]);
    let all = s.scope(GraphScope::All).commits;
    assert_eq!(all.len(), 3);
    let refs = |n: &str| all.iter().find(|c| c.subject == n).unwrap().refs.clone();
    assert!(refs("a") == [GitRef { kind: RefKind::Tag, name: "v1".into() }] && refs("b") == [GitRef { kind: RefKind::Head, name: "main".into() }]);
    assert_eq!(s.scope(GraphScope::Compare("otra".into())).commits.len(), 3);
    let one = s.repo.snapshot(&GraphScope::Branch, 1, None).unwrap();
    assert!(one.commits.len() == 1 && one.has_more);
}
#[test]
fn cherry_pick_order_and_revert() {
    let s = Sandbox::new();
    s.commit("base");
    s.git(&["switch", "-qc", "f"]);
    s.commit("p1");
    s.commit("p2");
    s.git(&["switch", "-q", "main"]);
    let mut picks: Vec<_> = s.scope(GraphScope::Compare("f".into())).commits.into_iter().filter(|c| c.subject.starts_with('p')).collect();
    picks.reverse();
    assert!(s.repo.cherry_pick(&picks).ok() && s.subjects(9) == ["p2", "p1", "base"]);
    assert!(s.repo.revert(&s.snap().commits[..1]).ok() && s.subjects(1) == ["Revert \"p2\""]);
    assert!(s.repo.undo_commit().ok() && s.subjects(1) == ["p2"] && s.snap().staged().len() == 1);
}
#[test]
fn conflict_abort_and_continue() {
    let s = Sandbox::new();
    s.commit_with("t", "0\n");
    s.git(&["switch", "-qc", "f"]);
    s.file("t", "f\n");
    s.git(&["commit", "-qam", "en f"]);
    s.git(&["switch", "-q", "main"]);
    s.file("t", "m\n");
    s.git(&["commit", "-qam", "en main"]);
    let pick: Vec<_> = s.scope(GraphScope::Compare("f".into())).commits.into_iter().filter(|c| c.subject == "en f").collect();
    assert!(!s.repo.cherry_pick(&pick).ok());
    let n = s.snap();
    assert!(n.operation == Some(Operation::CherryPick) && n.conflicts() == 1);
    assert!(s.repo.resolve(Operation::CherryPick, Step::Abort).ok());
    let n = s.snap();
    assert!(n.operation.is_none() && n.changes.is_empty());
    s.repo.cherry_pick(&pick);
    s.file("t", "resuelto\n");
    assert!(s.repo.stage(&s.snap().changes).ok() && s.repo.resolve(Operation::CherryPick, Step::Continue).ok());
    assert!(s.subjects(1) == ["en f"] && s.snap().operation.is_none());
    assert!(!s.repo.merge("f").ok() && s.snap().operation == Some(Operation::Merge) && s.repo.resolve(Operation::Merge, Step::Abort).ok());
    assert!(!s.repo.rebase("f").ok() && s.snap().operation == Some(Operation::Rebase) && s.repo.resolve(Operation::Rebase, Step::Abort).ok());
    assert_eq!(s.snap().branch.as_deref(), Some("main"));
}
#[test]
fn push_never_targets_foreign_upstream() {
    let s = Sandbox::make(true);
    s.commit("a");
    assert!(s.repo.push(&s.snap(), false).ok());
    let n = s.snap();
    assert!(n.upstream.as_deref() == Some("origin/main") && n.is_published());
    s.git(&["switch", "-qc", "f", "origin/main"]);
    s.commit("f1");
    let n = s.snap();
    assert!(n.upstream.as_deref() == Some("origin/main") && !n.is_published() && n.ahead == 1);
    let before = s.git(&["rev-parse", "origin/main"]);
    assert!(s.repo.push(&n, false).ok());
    let n = s.snap();
    assert!(n.upstream.as_deref() == Some("origin/f") && n.is_published());
    assert!(s.git(&["ls-remote", "origin", "refs/heads/main"]).starts_with(&before));
    s.git(&["commit", "-q", "--amend", "-m", "f1 bis"]);
    assert!(!s.repo.push(&s.snap(), false).ok() && s.repo.push(&s.snap(), true).ok());
}
#[test]
fn fetch_pull_and_remote_branches() {
    let s = Sandbox::make(true);
    s.commit("a");
    s.repo.push(&s.snap(), false);
    let (r, o) = (s.dir.join("remoto.git"), s.dir.join("otro"));
    let o = o.to_str().unwrap();
    s.git(&["clone", "-q", r.to_str().unwrap(), o]);
    for a in [&["commit", "-q", "--allow-empty", "-m", "remoto"][..], &["push", "-q"], &["switch", "-qc", "suya"], &["push", "-q", "-u", "origin", "suya"]] {
        git_in(o, a);
    }
    assert!(s.repo.fetch().ok() && s.snap().behind == 1 && s.repo.pull(PullMode::FfOnly).ok() && s.subjects(1) == ["remoto"]);
    let b = s.snap().branches.into_iter().find(|b| b.name == "origin/suya").unwrap();
    assert!(s.repo.switch_to(&b, &["main".into()]).ok() && s.snap().branch.as_deref() == Some("suya"));
}
#[test]
fn stash_detach_and_bad_names() {
    let s = Sandbox::new();
    s.commit("a");
    s.file("n", "n");
    assert!(s.repo.stash().ok());
    let n = s.snap();
    assert!(n.stashes == 1 && n.changes.is_empty() && s.repo.stash_pop().ok() && s.snap().changes.len() == 1);
    assert!(!s.repo.create_branch("--force", None).ok() && !s.repo.create_branch("a..b", None).ok());
    assert!(s.repo.detach(&n.head.unwrap()).ok());
    let n = s.snap();
    assert!(n.branch.is_none() && !s.repo.push(&n, false).ok());
}
/// Entrar en una carpeta no debe ejecutar programas que defina su .git/config.
#[test]
fn reads_do_not_run_repo_programs() {
    let s = Sandbox::new();
    s.commit_with("a", "1\n");
    s.file("a", "2\n");
    let (mark, script) = (s.dir.join("ejecutado"), s.dir.join("malo.sh"));
    s.script(&script, &format!("#!/bin/sh\ntouch '{}'\n", mark.display()));
    for k in ["core.fsmonitor", "diff.external", "core.pager", "gpg.program"] {
        s.git(&["config", k, script.to_str().unwrap()]);
    }
    s.git(&["config", "log.showSignature", "true"]);
    let _ = std::fs::remove_file(&mark);
    let n = s.snap();
    s.repo.diff(&n.changes[0], false);
    s.repo.show(&n.head.unwrap());
    assert!(!mark.exists());
}
#[test]
fn hook_failure_is_reported() {
    let s = Sandbox::new();
    s.commit("a");
    let hooks = Path::new(&s.work).join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    s.script(&hooks.join("pre-commit"), "#!/bin/sh\necho 'lint roto' >&2; exit 1\n");
    s.file("a", "z");
    s.repo.stage_all();
    let r = s.repo.commit("x", false);
    assert!(!r.ok() && r.message() == "lint roto");
}
#[test]
fn command_timeout_kills_the_whole_group() {
    let t = std::time::Instant::now();
    let r = run("/bin/sh", &["-c", "sleep 20 & sleep 20"], "/tmp", &[], None, 0.3);
    assert!(r.timed_out && !r.ok() && t.elapsed().as_secs() < 3);
}

#[test]
fn remotes() {
    let url = |u: &str, b: &str| RemoteHost::parse(u).and_then(|r| r.new_request_url(b, "main"));
    for u in ["git@github.com:org/app.git", "https://user:tok@github.com/org/app.git", "ssh://git@github.com:22/org/app"] {
        assert_eq!(url(u, "feat/a#1").unwrap(), "https://github.com/org/app/compare/main...feat/a%231?expand=1");
    }
    assert!(url("git@gitlab.com:g/s/app.git", "x").unwrap().contains("/g/s/app/-/merge_requests/new?"));
    assert!(RemoteHost::parse("/tmp/remoto.git").is_none() && RemoteHost::parse("file:///tmp/a/b.git").is_none());
}
#[test]
fn pr_parsing() {
    let j = r#"{"number":7,"title":"T \"ñ\" \ud83d\udc1c\n","state":"OPEN","url":"https://x","isDraft":true,"baseRefName":"main","reviewDecision":"APPROVED","statusCheckRollup":[{"status":"COMPLETED","conclusion":"SUCCESS"},{"status":"IN_PROGRESS","conclusion":""},{"state":"FAILURE"}], "x": [1, -2.5e3, null, {}]}"#;
    let p = PullRequest::parse(j).unwrap();
    assert_eq!((p.number, p.passed, p.pending, p.failed, p.is_draft, p.title.as_str()), (7, 1, 1, 1, true, "T \"ñ\" 🐜\n"));
    for bad in ["", "{", "[1", "{\"number\":\"7\"}", "nul", "{\"number\":1}x"] {
        assert!(PullRequest::parse(bad).is_none());
    }
}
/// `gh` simulado: comprueba los argumentos exactos sin tocar GitHub.
#[test]
fn create_uses_literal_arguments() {
    let s = Sandbox::new();
    let (fake, log) = (s.dir.join("gh"), s.dir.join("log"));
    s.script(&fake, &format!("#!/bin/sh\nprintf '%s|' \"$@\" > '{0}'; cat >> '{0}'; echo https://github.com/o/r/pull/1\n", log.display()));
    let old = pr::set_gh_path(Some(fake.to_str().unwrap().into()));
    let r = pr::create(&s.repo, "f", "main", "Hola $(rm) \"x\"", "línea 1\nlínea 2", true);
    pr::set_gh_path(old);
    assert!(r.ok() && r.line().ends_with("/pull/1"));
    let want = "pr|create|--head|f|--base|main|--title|Hola $(rm) \"x\"|--body-file|-|--draft|línea 1\nlínea 2";
    assert_eq!(std::fs::read_to_string(log).unwrap(), want);
}
#[test]
fn rama_en_worktree_y_head_separado() {
    use head::current;
    let b = Sandbox::new();
    let work = Path::new(&b.work);
    let sub = work.join("a/b");
    std::fs::create_dir_all(&sub).unwrap();
    assert_eq!(current(work).as_deref(), Some("main")); // aún sin commits
    b.commit("uno");
    b.git(&["switch", "-qc", "función/ñ"]);
    assert_eq!((current(work), current(&sub)), (Some("función/ñ".into()), Some("función/ñ".into())));
    let tree = b.dir.join("otro árbol");
    b.git(&["worktree", "add", "-q", "-b", "otra", tree.to_str().unwrap()]);
    assert_eq!((current(&tree).as_deref(), current(work).as_deref()), (Some("otra"), Some("función/ñ")));
    b.git(&["checkout", "-q", "--detach"]);
    assert_eq!(current(work).unwrap(), b.git(&["rev-parse", "HEAD"])[..7]);
    // Enlace a una carpeta de dentro del repositorio.
    std::os::unix::fs::symlink(&sub, b.dir.join("enlace")).unwrap();
    assert_eq!(current(&b.dir.join("enlace")), current(work));
    // Submódulo: `gitdir:` relativo.
    let entry = std::fs::read_dir(work.join(".git/worktrees")).unwrap().next().unwrap().unwrap().file_name();
    std::fs::write(sub.join(".git"), format!("gitdir: ../../.git/worktrees/{}\n", entry.to_str().unwrap())).unwrap();
    assert_eq!(current(&sub).as_deref(), Some("otra"));
}
#[test]
fn rama_sin_repositorio_valido() {
    use head::current;
    let b = Sandbox::new();
    let work = Path::new(&b.work);
    assert_eq!((current(&b.dir), current(&work.join("no existe")), current(Path::new("a\0b")), current(Path::new(""))), (None, None, None, None));
    // Una carpeta `.git` vacía no es un repositorio; un archivo roto corta la búsqueda, como en git.
    let sub = work.join("sub");
    std::fs::create_dir_all(sub.join(".git")).unwrap();
    assert_eq!(current(&sub).as_deref(), Some("main"));
    std::fs::remove_dir(sub.join(".git")).unwrap();
    std::fs::write(sub.join(".git"), "gitdir: /no/existe\n").unwrap();
    assert_eq!(current(&sub), None);
    let head = work.join(".git/HEAD");
    for bad in [&b""[..], b"\xff\xfe", b"ref: ", b"abc", b"no es un hash", b"ref: refs/heads/.invalid"] {
        std::fs::write(&head, bad).unwrap();
        assert_eq!(current(work), None, "{bad:?}");
    }
    // Una tubería sin nadie al otro lado no bloquea.
    std::fs::remove_file(&head).unwrap();
    let path = std::ffi::CString::new(head.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    assert_eq!(current(work), None)
}
