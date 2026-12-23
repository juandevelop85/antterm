use super::command::{find, run, CommandResult, Env};
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    Head,
    Local,
    Remote,
    Tag,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRef {
    pub kind: RefKind,
    pub name: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    /// Segundos desde 1970.
    pub date: i64,
    pub refs: Vec<GitRef>,
    pub subject: String,
}
impl Commit {
    pub fn short(&self) -> &str {
        self.id.get(..7).unwrap_or(&self.id)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub original: Option<String>,
    /// Letras de `git status`: índice y árbol de trabajo («.» sin cambios).
    pub index: char,
    pub worktree: char,
    pub is_untracked: bool,
    pub is_conflict: bool,
}
impl FileChange {
    pub fn is_staged(&self) -> bool {
        !self.is_untracked && !self.is_conflict && self.index != '.'
    }
    pub fn is_unstaged(&self) -> bool {
        self.is_untracked || self.is_conflict || self.worktree != '.'
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseSource {
    Chosen,
    Config,
    Reflog,
    DefaultBranch,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchBase {
    pub name: String,
    pub source: BaseSource,
    pub merge_base: String,
    pub ahead: usize,
    pub behind: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub is_remote: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}
impl Operation {
    pub fn verb(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphScope {
    Branch,
    All,
    Compare(String),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullMode {
    FfOnly,
    Rebase,
    Merge,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Continue,
    Skip,
    Abort,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoSnapshot {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub base: Option<BranchBase>,
    pub own: HashSet<String>,
    pub changes: Vec<FileChange>,
    pub operation: Option<Operation>,
    pub branches: Vec<Branch>,
    pub stashes: usize,
    pub remote: Option<String>,
    pub remote_url: Option<String>,
    pub commits: Vec<Commit>,
    pub has_more: bool,
}
impl RepoSnapshot {
    pub fn staged(&self) -> Vec<FileChange> {
        self.changes.iter().filter(|c| c.is_staged()).cloned().collect()
    }
    pub fn unstaged(&self) -> Vec<FileChange> {
        self.changes.iter().filter(|c| c.is_unstaged()).cloned().collect()
    }
    pub fn conflicts(&self) -> usize {
        self.changes.iter().filter(|c| c.is_conflict).count()
    }
    /// El upstream es la copia remota de esta misma rama (y no, p. ej., origin/main).
    pub fn is_published(&self) -> bool {
        match (&self.branch, self.upstream.as_deref().and_then(|u| u.split_once('/'))) {
            (Some(b), Some((_, u))) => b == u,
            _ => false,
        }
    }
}

type Trash = fn(&Path) -> Result<(), String>;
static TRASH: OnceLock<Trash> = OnceLock::new();
/// La papelera depende del sistema: la proporciona la interfaz.
pub fn set_trash(f: Trash) {
    let _ = TRASH.set(f);
}

fn git_path() -> Option<&'static str> {
    static G: OnceLock<Option<String>> = OnceLock::new();
    G.get_or_init(|| find("git")).as_deref()
}
fn env(pairs: &[(&str, &str)]) -> Env {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// Operaciones sobre un repositorio. Bloqueantes: usar fuera del hilo de la interfaz.
#[derive(Clone, Debug)]
pub struct Repository {
    pub root: String,
    pub git_dir: String,
    pub common_dir: String,
    /// PATH para hooks; vacío en lecturas.
    pub environment: Env,
}

const SAFE_DIFF: [&str; 2] = ["--no-ext-diff", "--no-textconv"];

impl Repository {
    pub fn discover(dir: &str) -> Option<Repository> {
        let args = ["rev-parse", "--path-format=absolute", "--show-toplevel", "--git-dir", "--git-common-dir"];
        let r = run(git_path()?, &args, dir, &env(&[("LC_ALL", "C"), ("GIT_OPTIONAL_LOCKS", "0")]), None, 5.0);
        let text = r.text();
        let l: Vec<&str> = text.lines().collect();
        if !r.ok() || l.len() != 3 {
            return None;
        }
        Some(Repository { root: l[0].into(), git_dir: l[1].into(), common_dir: l[2].into(), environment: Vec::new() })
    }

    /// Lecturas automáticas: sin bloqueos y sin ejecutar programas definidos por el repositorio
    /// (fsmonitor, verificación de firmas, diff externo).
    pub fn read(&self, args: &[&str]) -> CommandResult {
        let Some(git) = git_path() else { return CommandResult::failure(127, "No se encontró git") };
        let mut a = vec!["--no-pager", "--literal-pathspecs"];
        for c in ["core.fsmonitor=false", "log.showSignature=false", "core.quotePath=false", "color.ui=false"] {
            a.extend(["-c", c])
        }
        a.extend(args);
        run(git, &a, &self.root, &env(&[("LC_ALL", "C"), ("GIT_OPTIONAL_LOCKS", "0"), ("GIT_TERMINAL_PROMPT", "0")]), None, 15.0)
    }
    /// Acciones pedidas por el usuario.
    fn write_with(&self, args: &[&str], input: Option<&str>, timeout: f64) -> CommandResult {
        let Some(git) = git_path() else { return CommandResult::failure(127, "No se encontró git") };
        let mut a = vec!["--no-pager"];
        if args.contains(&"--") {
            a.push("--literal-pathspecs")
        }
        a.extend(args);
        let utf8 = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
        let mut e = env(&[("LC_CTYPE", utf8), ("GIT_TERMINAL_PROMPT", "0"), ("GIT_EDITOR", "true"), ("GIT_SEQUENCE_EDITOR", "true")]);
        e.extend(self.environment.iter().cloned());
        run(git, &a, &self.root, &e, input, timeout)
    }
    pub fn write(&self, args: &[&str]) -> CommandResult {
        self.write_with(args, None, 120.0)
    }

    // --- Lectura

    pub fn snapshot(&self, scope: &GraphScope, limit: usize, chosen: Option<&str>) -> Option<RepoSnapshot> {
        let mut s = RepoSnapshot::default();
        let st = self.read(&["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal"]);
        if !st.ok() {
            return None;
        }
        parse_status(&st.text(), &mut s);
        s.operation = self.operation();
        // Consultas independientes entre sí: en paralelo.
        std::thread::scope(|t| {
            let refs = t.spawn(|| {
                let f = ["for-each-ref", "--sort=-committerdate", "--count=400", "--format=%(refname)", "refs/heads", "refs/remotes"];
                let branch = |l: &str| match l.strip_prefix("refs/heads/") {
                    Some(n) => Some(Branch { name: n.into(), is_remote: false }),
                    None => l
                        .strip_prefix("refs/remotes/")
                        .filter(|n| !n.ends_with("/HEAD"))
                        .map(|n| Branch { name: n.into(), is_remote: true }),
                };
                self.read(&f).text().lines().filter_map(branch).collect()
            });
            let stashes = t.spawn(|| self.read(&["stash", "list", "--format=%H"]).text().lines().count());
            s.remote = self.remote_name(s.branch.as_deref());
            s.remote_url = s.remote.as_deref().map(|r| self.read(&["remote", "get-url", r]).line());
            s.branches = refs.join().unwrap();
            s.stashes = stashes.join().unwrap()
        });
        if s.head.is_none() {
            return Some(s);
        }

        s.base = self.find_base(&s, chosen);
        let mut revs: Vec<String> = match scope {
            GraphScope::All => ["--branches", "--remotes", "--tags", "HEAD"].map(String::from).into(),
            GraphScope::Branch => {
                let up = s.upstream.as_ref().map(|u| format!("refs/remotes/{u}"));
                let base = s.base.as_ref().map(|b| b.name.clone());
                ["HEAD".to_string()].into_iter().chain(up.into_iter().chain(base).filter(|r| self.exists(r))).collect()
            }
            GraphScope::Compare(r) => ["HEAD".to_string()].into_iter().chain(Some(r.clone()).filter(|r| self.exists(r))).collect(),
        };
        revs.push("--".into());
        std::thread::scope(|t| {
            let own = t.spawn(|| match &s.base {
                Some(b) => self.read(&["rev-list", "--max-count=2000", &format!("{}..HEAD", b.name), "--"]).text().lines().map(String::from).collect(),
                None => HashSet::new(),
            });
            let max = format!("--max-count={}", limit + 1);
            let mut a = vec!["log", "--topo-order", "--decorate=full", &max, "-z", "--format=%H%x1f%P%x1f%an%x1f%at%x1f%D%x1f%s"];
            a.extend(revs.iter().map(|r| r.as_str()));
            let commits = parse_log(&self.read(&a).text());
            let own = own.join().unwrap();
            s.commits = commits;
            s.own = own
        });
        s.has_more = s.commits.len() > limit;
        s.commits.truncate(limit);
        Some(s)
    }

    fn exists(&self, r: &str) -> bool {
        !r.starts_with('-') && self.read(&["rev-parse", "--verify", "--quiet", &format!("{r}^{{commit}}")]).ok()
    }
    fn operation(&self) -> Option<Operation> {
        let dir = Path::new(&self.git_dir);
        let has = |n: &str| dir.join(n).exists();
        if has("rebase-merge") || has("rebase-apply") {
            Some(Operation::Rebase)
        } else if has("CHERRY_PICK_HEAD") {
            Some(Operation::CherryPick)
        } else if has("REVERT_HEAD") {
            Some(Operation::Revert)
        } else if has("MERGE_HEAD") {
            Some(Operation::Merge)
        } else {
            // Secuencia de varios commits detenida sin HEAD pendiente.
            let todo = std::fs::read_to_string(dir.join("sequencer/todo")).ok()?;
            Some(if todo.starts_with("revert") { Operation::Revert } else { Operation::CherryPick })
        }
    }
    fn config(&self, key: &str) -> Option<String> {
        let r = self.read(&["config", "--get", key]);
        Some(r.line()).filter(|l| r.ok() && !l.is_empty())
    }
    fn remote_name(&self, branch: Option<&str>) -> Option<String> {
        if let Some(r) = branch.and_then(|b| self.config(&format!("branch.{b}.remote"))).filter(|r| r != ".") {
            return Some(r);
        }
        let text = self.read(&["remote"]).text();
        let mut all = text.lines();
        all.clone().find(|r| *r == "origin").or_else(|| all.next()).map(String::from)
    }

    /// Git no guarda de qué rama nació otra; se deduce por orden de fiabilidad.
    fn find_base(&self, s: &RepoSnapshot, chosen: Option<&str>) -> Option<BranchBase> {
        let remote = s.remote.as_deref().unwrap_or("origin");
        let known = |n: &str| s.branches.iter().any(|b| b.name == n);
        // Prefiere la copia local, si existe.
        let resolve = |raw: &str| -> Option<String> {
            let n = raw.strip_prefix("refs/heads/").or(raw.strip_prefix("refs/remotes/")).unwrap_or(raw);
            if s.branch.as_ref().is_some_and(|b| n == b || n == format!("{remote}/{b}")) {
                return None;
            }
            [n.to_string(), format!("{remote}/{n}")].into_iter().find(|c| known(c))
        };
        let mut found = chosen.and_then(resolve).map(|c| (c, BaseSource::Chosen));
        if let (None, Some(b)) = (&found, &s.branch) {
            found = self.config(&format!("branch.{b}.gh-merge-base")).and_then(|c| resolve(&c)).map(|c| (c, BaseSource::Config)).or_else(|| {
                let log = self.read(&["reflog", "show", "--format=%gs", &format!("refs/heads/{b}"), "--"]).text();
                let from = log.lines().last()?.split_once("Created from ")?.1;
                Some((resolve(from)?, BaseSource::Reflog))
            })
        }
        let (name, source) = found.or_else(|| {
            let head = self.read(&["symbolic-ref", "--quiet", "--short", &format!("refs/remotes/{remote}/HEAD")]).line();
            let main = head.strip_prefix(&format!("{remote}/")).unwrap_or(&head);
            // En la propia rama principal no hay origen que mostrar.
            let m = [main, "main", "master", "trunk", "develop"].into_iter().filter(|m| !m.is_empty());
            let m = m.into_iter().find(|m| known(m) || known(&format!("{remote}/{m}")))?;
            if Some(m) == s.branch.as_deref() {
                return None;
            }
            Some((resolve(m)?, BaseSource::DefaultBranch))
        })?;
        let mb = self.read(&["merge-base", "HEAD", &name]);
        let counts = self.read(&["rev-list", "--left-right", "--count", &format!("HEAD...{name}"), "--"]).line();
        let mut n = counts.split_whitespace().filter_map(|c| c.parse().ok());
        if !mb.ok() {
            return None;
        }
        Some(BranchBase { name, source, merge_base: mb.line(), ahead: n.next()?, behind: n.next()? })
    }

    pub fn diff(&self, c: &FileChange, staged: bool) -> String {
        let mut a = vec!["diff"];
        a.extend(SAFE_DIFF);
        if c.is_untracked {
            if c.path.ends_with('/') {
                return format!("Carpeta nueva sin seguimiento: {}", c.path);
            }
            a.extend(["--no-index", "--", "/dev/null", &c.path])
        } else if staged {
            a.extend(["--cached", "-M", "--", &c.path]);
            a.extend(c.original.as_deref())
        } else {
            a.extend(["--", &c.path])
        }
        self.read(&a).text()
    }
    pub fn show(&self, hash: &str) -> String {
        let mut a = vec!["show"];
        a.extend(SAFE_DIFF);
        a.extend(["--stat", "--patch", "--format=commit %H%nAutor: %an <%ae>%nFecha: %ad%n%n%B", "--date=iso-local", hash, "--"]);
        self.read(&a).text()
    }
    pub fn last_message(&self) -> String {
        self.read(&["log", "-1", "--format=%B"]).line()
    }

    // --- Acciones

    fn on_paths(&self, args: &[&str], c: &[FileChange], originals: bool) -> CommandResult {
        let mut a = args.to_vec();
        a.push("--");
        for f in c {
            a.push(&f.path);
            if originals {
                a.extend(f.original.as_deref())
            }
        }
        self.write(&a)
    }
    pub fn stage(&self, c: &[FileChange]) -> CommandResult {
        self.on_paths(&["add", "-A"], c, false)
    }
    pub fn stage_all(&self) -> CommandResult {
        self.write(&["add", "-A"])
    }
    pub fn unstage(&self, c: &[FileChange], has_head: bool) -> CommandResult {
        self.on_paths(if has_head { &["restore", "--staged"] } else { &["rm", "-r", "-q", "--cached"] }, c, true)
    }
    /// Descarta cambios sin preparar. Los archivos nuevos van a la papelera.
    pub fn discard(&self, c: &FileChange) -> CommandResult {
        if !c.is_untracked {
            return self.write(&["restore", "--worktree", "--", &c.path]);
        }
        let r = match TRASH.get() {
            Some(trash) => trash(&Path::new(&self.root).join(&c.path)),
            None => Err("La papelera no está disponible.".into()),
        };
        r.map_or_else(|e| CommandResult::failure(1, e), |_| CommandResult::default())
    }
    pub fn commit(&self, message: &str, amend: bool) -> CommandResult {
        let a: &[&str] = if amend { &["commit", "--amend", "-F", "-"] } else { &["commit", "-F", "-"] };
        self.write_with(a, Some(message), 600.0) // los hooks pueden tardar
    }
    pub fn undo_commit(&self) -> CommandResult {
        self.write(&["reset", "--soft", "HEAD~1"])
    }
    pub fn fetch(&self) -> CommandResult {
        self.write(&["fetch", "--all"])
    }
    pub fn pull(&self, m: PullMode) -> CommandResult {
        self.write(match m {
            PullMode::FfOnly => &["pull", "--ff-only"],
            PullMode::Rebase => &["pull", "--rebase"],
            PullMode::Merge => &["pull", "--no-rebase", "--no-edit"],
        })
    }
    /// Siempre publica en una rama remota con el mismo nombre, nunca en el upstream si es otra (p. ej. origin/main).
    pub fn push(&self, s: &RepoSnapshot, force_with_lease: bool) -> CommandResult {
        let Some(b) = &s.branch else { return CommandResult::failure(1, "HEAD no está en ninguna rama.") };
        let triangular = self.config(&format!("branch.{b}.pushRemote")).or_else(|| self.config("remote.pushDefault"));
        let Some(remote) = triangular.as_deref().or(s.remote.as_deref()) else {
            return CommandResult::failure(1, "El repositorio no tiene ningún remoto.");
        };
        let mut a = vec!["push"];
        if !s.is_published() && (s.upstream.is_none() || triangular.is_none()) {
            a.push("-u")
        }
        if force_with_lease {
            a.push("--force-with-lease")
        }
        let spec = format!("refs/heads/{b}:refs/heads/{b}");
        a.extend([remote, &spec]);
        self.write_with(&a, None, 600.0)
    }
    pub fn switch_to(&self, b: &Branch, locals: &[String]) -> CommandResult {
        let short = b.name.split_once('/').map_or(b.name.as_str(), |p| p.1);
        if !b.is_remote {
            self.write(&["switch", &b.name])
        } else if locals.iter().any(|l| l == short) {
            self.write(&["switch", short])
        } else {
            self.write(&["switch", "--track", &b.name])
        }
    }
    pub fn detach(&self, hash: &str) -> CommandResult {
        self.write(&["switch", "--detach", hash])
    }
    pub fn create_branch(&self, name: &str, at: Option<&str>) -> CommandResult {
        if name.starts_with('-') || !self.read(&["check-ref-format", "--branch", name]).ok() {
            return CommandResult::failure(1, format!("«{name}» no es un nombre de rama válido."));
        }
        let mut a = vec!["switch", "-c", name];
        a.extend(at);
        self.write(&a)
    }
    /// Los commits deben ir del más antiguo al más reciente.
    pub fn cherry_pick(&self, c: &[Commit]) -> CommandResult {
        self.sequence(&["cherry-pick"], c.iter().collect())
    }
    pub fn revert(&self, c: &[Commit]) -> CommandResult {
        self.sequence(&["revert", "--no-edit"], c.iter().rev().collect())
    }
    fn sequence(&self, verb: &[&str], c: Vec<&Commit>) -> CommandResult {
        let merges = c.iter().filter(|c| c.parents.len() > 1).count();
        if merges > 0 && merges < c.len() {
            return CommandResult::failure(1, "La selección mezcla commits normales y de fusión; aplícalos por separado.");
        }
        let mut a = verb.to_vec();
        if merges > 0 {
            a.extend(["-m", "1"])
        }
        a.extend(c.iter().map(|c| c.id.as_str()));
        self.write(&a)
    }
    pub fn rebase(&self, onto: &str) -> CommandResult {
        self.write(&["rebase", onto])
    }
    pub fn merge(&self, b: &str) -> CommandResult {
        self.write(&["merge", "--no-edit", b])
    }
    /// Sin `--`: `git stash -u` usa por dentro el patrón «:/», incompatible con las rutas literales.
    pub fn stash(&self) -> CommandResult {
        self.write(&["stash", "push", "--include-untracked"])
    }
    pub fn stash_pop(&self) -> CommandResult {
        self.write(&["stash", "pop"])
    }
    pub fn resolve(&self, op: Operation, step: Step) -> CommandResult {
        let s = match step {
            Step::Continue => "--continue",
            Step::Skip => "--skip",
            Step::Abort => "--abort",
        };
        self.write(&[op.verb(), s])
    }
}

fn parse_status(text: &str, s: &mut RepoSnapshot) {
    let mut it = text.split('\0').filter(|e| !e.is_empty());
    while let Some(e) = it.next() {
        let f: Vec<&str> = e.split(' ').collect();
        let count = |i: usize| f.get(i).and_then(|v| v.trim_start_matches(['+', '-']).parse().ok()).unwrap_or(0);
        let mut change = |skip: usize, original: Option<String>, is_conflict: bool| {
            let mut xy = f.get(1).unwrap_or(&"..").chars();
            let path = e.splitn(skip + 1, ' ').last().unwrap_or("").into();
            let (index, worktree) = (xy.next().unwrap_or('.'), xy.next().unwrap_or('.'));
            s.changes.push(FileChange { path, original, index, worktree, is_untracked: false, is_conflict })
        };
        match f[0] {
            "1" => change(8, None, false),
            "2" => change(9, it.next().map(String::from), false),
            "u" => change(10, None, true),
            "?" => s.changes.push(FileChange {
                path: e[2..].into(), original: None, index: '?', worktree: '?', is_untracked: true, is_conflict: false,
            }),
            "#" if f.len() >= 3 => {
                let v = Some(f[2].to_string());
                match f[1] {
                    "branch.oid" => s.head = v.filter(|v| v != "(initial)"),
                    "branch.head" => s.branch = v.filter(|v| v != "(detached)"),
                    "branch.upstream" => s.upstream = v,
                    "branch.ab" => (s.ahead, s.behind) = (count(2), count(3)),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn parse_log(text: &str) -> Vec<Commit> {
    let reference = |r: &str| -> Option<GitRef> {
        let (kind, name) = if r == "HEAD" {
            (RefKind::Head, r)
        } else if let Some(n) = r.strip_prefix("HEAD -> refs/heads/") {
            (RefKind::Head, n)
        } else if let Some(n) = r.strip_prefix("tag: refs/tags/") {
            (RefKind::Tag, n)
        } else if let Some(n) = r.strip_prefix("refs/heads/") {
            (RefKind::Local, n)
        } else {
            (RefKind::Remote, r.strip_prefix("refs/remotes/").filter(|n| !n.ends_with("/HEAD"))?)
        };
        Some(GitRef { kind, name: name.into() })
    };
    text.split('\0')
        .filter_map(|rec| {
            let f: Vec<&str> = rec.splitn(6, '\x1f').collect();
            if f.len() != 6 {
                return None;
            }
            Some(Commit {
                id: f[0].into(), parents: f[1].split_whitespace().map(String::from).collect(), author: f[2].into(),
                date: f[3].parse().unwrap_or(0), refs: f[4].split(", ").filter_map(reference).collect(), subject: f[5].into(),
            })
        })
        .collect()
}
