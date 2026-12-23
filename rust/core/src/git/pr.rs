use super::command::{find, run, CommandResult};
use super::json::Json;
use super::repo::Repository;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub url: String,
    pub is_draft: bool,
    pub base: String,
    pub review: String,
    pub passed: usize,
    pub failed: usize,
    pub pending: usize,
}
impl PullRequest {
    pub(crate) fn parse(text: &str) -> Option<PullRequest> {
        let j = Json::parse(text)?;
        let Some(Json::Number(n)) = j.get("number") else { return None };
        let s = |k| j.text(k).to_string();
        let mut pr = PullRequest {
            number: *n as u64, title: s("title"), state: s("state"), url: s("url"),
            is_draft: matches!(j.get("isDraft"), Some(Json::Bool(true))), base: s("baseRefName"), review: s("reviewDecision"),
            ..Default::default()
        };
        if let Some(Json::List(checks)) = j.get("statusCheckRollup") {
            for c in checks {
                // CheckRun usa status/conclusion; StatusContext usa state.
                match [c.text("conclusion"), c.text("state")].into_iter().find(|s| !s.is_empty()).unwrap_or("PENDING") {
                    "SUCCESS" | "NEUTRAL" | "SKIPPED" => pr.passed += 1,
                    "PENDING" | "EXPECTED" | "QUEUED" | "IN_PROGRESS" => pr.pending += 1,
                    _ => pr.failed += 1,
                }
            }
        }
        Some(pr)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteHost {
    pub host: String,
    pub path: String,
}
impl RemoteHost {
    /// Entiende https://, ssh:// y git@host:ruta. Descarta credenciales.
    pub fn parse(url: &str) -> Option<Self> {
        let (host, path) = match url.split_once("://") {
            Some((scheme, rest)) => {
                if !["http", "https", "ssh", "git"].contains(&scheme) {
                    return None;
                }
                let (authority, path) = rest.split_once('/')?;
                let host = authority.rsplit('@').next()?;
                (host.split(':').next()?, path)
            }
            None => {
                let (h, p) = url.split_once(':').filter(|(h, _)| !h.contains('/'))?;
                (h.rsplit('@').next()?, p)
            }
        };
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        (!host.is_empty() && path.contains('/')).then(|| RemoteHost { host: host.into(), path: path.into() })
    }
    pub fn is_github(&self) -> bool {
        self.host == "github.com" || self.host.starts_with("github.")
    }
    /// Página web para crear la PR/MR.
    pub fn new_request_url(&self, branch: &str, base: &str) -> Option<String> {
        let q = |s: &str| -> String {
            s.bytes()
                .map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
                .collect()
        };
        let (root, branch, base) = (format!("https://{}/{}", self.host, self.path), q(branch), q(base));
        if self.is_github() {
            Some(format!("{root}/compare/{base}...{branch}?expand=1"))
        } else if self.host.contains("gitlab") {
            Some(format!("{root}/-/merge_requests/new?merge_request%5Bsource_branch%5D={branch}&merge_request%5Btarget_branch%5D={base}"))
        } else if self.host.contains("bitbucket") {
            Some(format!("{root}/pull-requests/new?source={branch}&dest={base}"))
        } else {
            None
        }
    }
}

// --- Pull requests mediante la herramienta oficial `gh`, con la sesión que el usuario ya tenga.

fn slot() -> &'static Mutex<Option<String>> {
    static P: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(find("gh")))
}
pub fn gh_path() -> Option<String> {
    slot().lock().unwrap().clone()
}
/// Permite a las pruebas sustituir `gh`.
pub fn set_gh_path(p: Option<String>) -> Option<String> {
    std::mem::replace(&mut *slot().lock().unwrap(), p)
}
fn gh(r: &Repository, args: &[&str], input: Option<&str>, timeout: f64) -> CommandResult {
    let Some(path) = gh_path() else { return CommandResult::failure(127, "No se encontró gh") };
    let mut env: Vec<(String, String)> =
        ["GH_PROMPT_DISABLED", "NO_COLOR", "GH_NO_UPDATE_NOTIFIER"].map(|k| (k.into(), "1".into())).into();
    env.extend(r.environment.iter().cloned());
    run(&path, args, &r.root, &env, input, timeout)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    None,
    Found(PullRequest),
    Failed(String),
}
pub fn current(r: &Repository, branch: &str) -> Lookup {
    let fields = "number,title,state,url,isDraft,baseRefName,reviewDecision,statusCheckRollup";
    let x = gh(r, &["pr", "view", branch, "--json", fields], None, 20.0);
    if let Some(pr) = x.ok().then(|| PullRequest::parse(&x.text())).flatten() {
        return Lookup::Found(pr);
    }
    if x.err.contains("no pull requests found") { Lookup::None } else { Lookup::Failed(x.message()) }
}
/// La rama ya debe estar publicada.
pub fn create(r: &Repository, branch: &str, base: &str, title: &str, body: &str, draft: bool) -> CommandResult {
    let mut a = vec!["pr", "create", "--head", branch, "--base", base, "--title", title, "--body-file", "-"];
    if draft {
        a.push("--draft")
    }
    gh(r, &a, Some(body), 60.0)
}
