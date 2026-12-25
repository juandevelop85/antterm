//! Todas las operaciones de Git entran por `ant_git`: nombre, repositorio y argumentos.
use crate::wire::{Reader, Writer};
use crate::{input, AntBuf};
use antterm_core::git::*;

fn result(w: &mut Writer, r: &CommandResult) {
    w.int(r.status);
    w.bytes(&r.out);
    w.str(&r.err);
    w.bool(r.timed_out);
    w.str(&r.message());
}
fn pairs(r: &mut Reader) -> Vec<(String, String)> {
    r.list(|r| (r.str(), r.str()))
}
fn repository(r: &mut Reader) -> Repository {
    Repository { root: r.str(), git_dir: r.str(), common_dir: r.str(), environment: pairs(r) }
}
/// Solo lo que usan el grafo y las acciones.
fn commits(r: &mut Reader) -> Vec<Commit> {
    r.list(|r| Commit { id: r.str(), parents: r.list(Reader::str), ..Default::default() })
}
fn change(r: &mut Reader) -> FileChange {
    let letter = |r: &mut Reader| char::from_u32(r.int() as u32).unwrap_or('.');
    FileChange {
        path: r.str(), original: r.opt(Reader::str), index: letter(r), worktree: letter(r), is_untracked: r.bool(), is_conflict: r.bool(),
    }
}
fn operation(name: &str) -> Operation {
    [Operation::Merge, Operation::Rebase, Operation::CherryPick, Operation::Revert].into_iter().find(|o| o.verb() == name).expect("operación")
}

fn snapshot(w: &mut Writer, s: &RepoSnapshot) {
    let text = |w: &mut Writer, v: &Option<String>| w.opt(v.as_ref(), |w, v| w.str(v));
    text(w, &s.branch);
    text(w, &s.head);
    text(w, &s.upstream);
    w.int(s.ahead);
    w.int(s.behind);
    w.opt(s.base.as_ref(), |w, b| {
        w.str(&b.name);
        w.int(b.source as i64);
        w.str(&b.merge_base);
        w.int(b.ahead);
        w.int(b.behind)
    });
    w.list(s.own.iter(), |w, h| w.str(h));
    w.list(s.changes.iter(), |w, c| {
        w.str(&c.path);
        w.opt(c.original.as_ref(), |w, o| w.str(o));
        w.int(c.index as u32);
        w.int(c.worktree as u32);
        w.bool(c.is_untracked);
        w.bool(c.is_conflict)
    });
    w.opt(s.operation, |w, o| w.str(o.verb()));
    w.list(s.branches.iter(), |w, b| {
        w.str(&b.name);
        w.bool(b.is_remote)
    });
    w.int(s.stashes);
    text(w, &s.remote);
    text(w, &s.remote_url);
    w.list(s.commits.iter(), |w, c| {
        w.str(&c.id);
        w.list(c.parents.iter(), |w, p| w.str(p));
        w.str(&c.author);
        w.int(c.date);
        w.list(c.refs.iter(), |w, r| {
            w.int(r.kind as i64);
            w.str(&r.name)
        });
        w.str(&c.subject)
    });
    w.bool(s.has_more);
}

fn pull_request(w: &mut Writer, p: &PullRequest) {
    w.int(p.number);
    for s in [&p.title, &p.state, &p.url, &p.base, &p.review] {
        w.str(s)
    }
    w.bool(p.is_draft);
    for n in [p.passed, p.failed, p.pending] {
        w.int(n)
    }
}

/// Operaciones que no necesitan un repositorio abierto. Devuelve false si no conoce el nombre.
fn general(op: &str, r: &mut Reader, w: &mut Writer) -> bool {
    match op {
        "discover" => w.opt(Repository::discover(&r.str()), |w, x| {
            for s in [&x.root, &x.git_dir, &x.common_dir] {
                w.str(s)
            }
        }),
        "find" => w.opt(find(&r.str()), |w, p| w.str(&p)),
        "loginPath" => w.str(command::login_path()),
        "run" => {
            let (path, args, dir, env) = (r.str(), r.list(Reader::str), r.str(), pairs(r));
            let (text, timeout) = (r.opt(Reader::str), r.real());
            result(w, &run(&path, &args, &dir, &env, text.as_deref(), timeout))
        }
        "layout" => w.list(layout(&commits(r)).iter(), |w, row| {
            w.int(row.column);
            w.int(row.color);
            w.int(row.width);
            w.list(row.segments.iter(), |w, s| {
                w.int(s.from);
                w.int(s.to);
                w.int(s.color);
                w.bool(s.top)
            })
        }),
        "remoteHost" => w.opt(RemoteHost::parse(&r.str()), |w, h| {
            w.str(&h.host);
            w.str(&h.path)
        }),
        "newRequestURL" => {
            let (h, branch, base) = (RemoteHost { host: r.str(), path: r.str() }, r.str(), r.str());
            w.opt(h.new_request_url(&branch, &base), |w, u| w.str(&u))
        }
        "ghPath" => w.opt(pr::gh_path(), |w, p| w.str(&p)),
        "setGhPath" => {
            pr::set_gh_path(r.opt(Reader::str));
        }
        _ => return false,
    }
    true
}

fn action(op: &str, g: &Repository, r: &mut Reader) -> CommandResult {
    match op {
        "stage" => g.stage(&r.list(change)),
        "stageAll" => g.stage_all(),
        "unstage" => {
            let c = r.list(change);
            g.unstage(&c, r.bool())
        }
        "discard" => g.discard(&change(r)),
        "commit" => {
            let m = r.str();
            g.commit(&m, r.bool())
        }
        "undoCommit" => g.undo_commit(),
        "fetch" => g.fetch(),
        "pull" => g.pull([PullMode::FfOnly, PullMode::Rebase, PullMode::Merge][r.size()]),
        "push" => {
            let s = RepoSnapshot { branch: r.opt(Reader::str), upstream: r.opt(Reader::str), remote: r.opt(Reader::str), ..Default::default() };
            g.push(&s, r.bool())
        }
        "switch" => {
            let b = Branch { name: r.str(), is_remote: r.bool() };
            g.switch_to(&b, &r.list(Reader::str))
        }
        "detach" => g.detach(&r.str()),
        "createBranch" => {
            let n = r.str();
            g.create_branch(&n, r.opt(Reader::str).as_deref())
        }
        "cherryPick" => g.cherry_pick(&commits(r)),
        "revert" => g.revert(&commits(r)),
        "rebase" => g.rebase(&r.str()),
        "merge" => g.merge(&r.str()),
        "stash" => g.stash(),
        "stashPop" => g.stash_pop(),
        "resolve" => {
            let o = operation(&r.str());
            g.resolve(o, [Step::Continue, Step::Skip, Step::Abort][r.size()])
        }
        "createPR" => {
            let (branch, base, title, body) = (r.str(), r.str(), r.str(), r.str());
            pr::create(g, &branch, &base, &title, &body, r.bool())
        }
        _ => panic!("operación de Git desconocida: {op}"),
    }
}

/// # Safety
/// `p` debe apuntar a `n` bytes escritos por `Writer` de AntBridge.
#[no_mangle]
pub unsafe extern "C" fn ant_git(p: *const u8, n: usize) -> AntBuf {
    let (mut r, mut w) = (Reader(input(p, n)), Writer::default());
    let op = r.str();
    if !general(&op, &mut r, &mut w) {
        let g = repository(&mut r);
        match op.as_str() {
            "snapshot" => {
                let scope = match r.int() {
                    0 => GraphScope::Branch,
                    1 => GraphScope::All,
                    _ => GraphScope::Compare(r.str()),
                };
                let limit = r.size();
                let s = g.snapshot(&scope, limit, r.opt(Reader::str).as_deref());
                w.opt(s.as_ref(), snapshot)
            }
            "diff" => {
                let c = change(&mut r);
                w.str(&g.diff(&c, r.bool()))
            }
            "show" => w.str(&g.show(&r.str())),
            "lastMessage" => w.str(&g.last_message()),
            "currentPR" => match pr::current(&g, &r.str()) {
                Lookup::None => w.int(0),
                Lookup::Found(p) => {
                    w.int(1);
                    pull_request(&mut w, &p)
                }
                Lookup::Failed(m) => {
                    w.int(2);
                    w.str(&m)
                }
            },
            _ => result(&mut w, &action(&op, &g, &mut r)),
        }
    }
    w.0.into()
}
