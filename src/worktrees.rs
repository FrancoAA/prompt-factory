//! Settings → App → Worktrees: the git worktrees of the agents, and their removal.
//!
//! - Which ones: the folders of the T3 Code threads whose title starts with
//!   "<KEY> · ", for each key that has or had a run or a stage here. So the
//!   worktrees of cards that left the board are in the list too. An agent that
//!   finds the repository itself makes its worktree in the thread's scratch folder.
//! - A worktree stays while an agent works in it or waits for the user, while it has
//!   changes that are not committed, and while it has commits that are not pushed.
//! - Git removes the folder (`git worktree remove`, not forced: git does its own
//!   check too). The local branch goes only after the merge.
//! - T3 Code makes the worktree again when its thread gets a new message.

use crate::engine::{self, Claim, Phase, Run, S};
use crate::gitlab::MergeRequest;
use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Git and GitLab get this time to answer a question. A removal has no limit.
const ANSWER: Duration = Duration::from_secs(20);
/// "Remove after the merge" waits this long: the steps after the merge start first.
const AFTER_MERGE_MIN: i64 = 5;
/// "Remove after the merge" looks again after this time at a worktree that stayed.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// Worktrees that are read at the same time.
const AT_ONCE: usize = 4;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Its merge request is merged.
    Merged,
    /// Its merge request is closed, and not merged.
    Closed,
    /// It has work that is not merged.
    Open,
    /// It has no commits that the default branch does not have.
    Nothing,
    // From here on the worktree stays.
    /// An agent works on the ticket.
    Working,
    /// An agent waits for the user.
    Waits,
    /// A T3 Code project uses the folder.
    Project,
    /// It has files that are not committed (`count`).
    Changes,
    /// It has commits that are only on this computer (`count`).
    Commits,
    /// Git did not answer.
    Unknown,
}

impl State {
    fn stays(self) -> bool {
        !matches!(self, State::Merged | State::Closed | State::Open | State::Nothing)
    }

    /// Why the worktree stays.
    fn why(self, count: u32) -> String {
        let s = if count == 1 { "" } else { "s" };
        match self {
            State::Working => "An agent works in it.".into(),
            State::Waits => "An agent waits for your answer.".into(),
            State::Project => "A T3 Code project uses this folder.".into(),
            State::Changes => format!("It has {count} change{s} not committed."),
            State::Commits => format!("It has {count} commit{s} not pushed."),
            _ => "Git could not read it.".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub path: String,
    /// The title of the agent's thread: "<KEY> · …".
    pub title: String,
    /// Empty: no branch is checked out.
    pub branch: String,
    pub state: State,
    pub count: u32,
    pub stays: bool,
}

// ---------------------------------------------------------------- T3 Code

/// A T3 Code thread with a folder. Deleted threads too: their worktrees can stay on the disk.
struct Thread {
    id: String,
    title: String,
    path: String,
    branch: String,
}

/// The threads with a folder, oldest first, and the ids of the ones where an
/// agent works or waits. T3 Code's database, read only.
fn read_threads(sh: &S) -> Result<(Vec<Thread>, HashSet<String>)> {
    let db = sh.t3.userdata().join("statev2.sqlite");
    let conn = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| format!("Cannot open T3 Code's database {}", db.display()))?;
    conn.busy_timeout(Duration::from_secs(3))?;
    let threads = conn
        .prepare(
            "SELECT thread_id, title, json_extract(payload_json, '$.worktreePath'), COALESCE(json_extract(payload_json, '$.branch'), '')
             FROM orchestration_v2_projection_threads
             WHERE json_extract(payload_json, '$.worktreePath') IS NOT NULL ORDER BY created_at",
        )?
        .query_map([], |r| Ok(Thread { id: r.get(0)?, title: r.get(1)?, path: r.get(2)?, branch: r.get(3)? }))?
        .collect::<rusqlite::Result<_>>()?;
    // After a crash the database can say "running" for a turn that nothing runs.
    let working = if sh.t3.server_running() {
        conn.prepare(
            "SELECT thread_id FROM orchestration_v2_projection_runs WHERE status NOT IN ('completed', 'failed', 'cancelled', 'interrupted')
             UNION SELECT thread_id FROM orchestration_v2_projection_runtime_requests WHERE status NOT IN ('resolved', 'cancelled')",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?
    } else {
        HashSet::new()
    };
    Ok((threads, working))
}

/// A folder that can be a worktree of an agent.
struct Place {
    path: String,
    key: String,
    title: String,
    /// The branch that T3 Code gave the thread.
    branch: String,
    /// All threads that work in the folder, the user's own ones too.
    threads: Vec<String>,
}

/// The folders of the threads of `keys` that have a `.git` file.
fn places(threads: &[Thread], keys: &HashSet<String>, scratch: &Path) -> Vec<Place> {
    let is_linked = |p: &Path| p.join(".git").is_file();
    let mut out: Vec<Place> = Vec::new();
    for t in threads {
        let Some((key, _)) = t.title.split_once(" · ").filter(|(k, _)| keys.contains(*k)) else { continue };
        let own = Path::new(&t.path);
        let mut folders = Vec::new();
        if is_linked(own) {
            folders.push(own.to_path_buf());
        } else if own.parent() == Some(scratch) {
            let inside = std::fs::read_dir(own).into_iter().flatten().flatten().map(|e| e.path());
            folders.extend(inside.filter(|p| is_linked(p)));
        }
        for f in folders {
            let path = f.to_string_lossy().to_string();
            if out.iter().any(|p| p.path == path) {
                continue;
            }
            let threads = threads.iter().filter(|o| Path::new(&o.path).starts_with(&f) || o.path == t.path).map(|o| o.id.clone()).collect();
            out.push(Place { path, key: key.to_string(), title: t.title.clone(), branch: t.branch.clone(), threads });
        }
    }
    out
}

// ---------------------------------------------------------------- git

/// Runs git, and returns what it prints. An error has git's own words.
async fn git(args: &[&str]) -> Result<String> {
    let out = tokio::process::Command::new("git")
        // No lock files of ours in a worktree where an agent uses git too.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .await
        .context("Could not start git")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("{}", err.trim().trim_start_matches("fatal: "));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `git` in the folder `dir`, for a question.
async fn ask(dir: &str, args: &[&str]) -> Result<String> {
    let all: Vec<&str> = ["-C", dir].iter().chain(args).copied().collect();
    tokio::time::timeout(ANSWER, git(&all)).await.map_err(|_| anyhow!("Git did not answer."))?
}

fn number(s: &str) -> Result<u32> {
    s.parse().with_context(|| format!("Git gave \"{s}\", not a number."))
}

/// A linked worktree, as git sees it.
#[derive(Debug)]
struct Checkout {
    path: String,
    /// The git folder of the repository, that all its worktrees share.
    repo: String,
    /// Empty: no branch is checked out.
    branch: String,
    /// The repository has a remote.
    remote: bool,
}

impl Checkout {
    /// None: the folder is not a linked worktree (a submodule, or its repository is gone).
    async fn read(path: &str) -> Option<Self> {
        let text = ask(path, &["rev-parse", "--path-format=absolute", "--git-dir", "--git-common-dir", "--show-toplevel"]).await.ok()?;
        let [dir, repo, top] = text.lines().collect::<Vec<_>>()[..] else { return None };
        let same = |a: &str, b: &str| matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b);
        if same(dir, repo) || !same(top, path) || !Path::new(dir).parent().is_some_and(|p| p.ends_with("worktrees")) {
            return None;
        }
        Some(Self {
            path: path.to_string(),
            repo: repo.to_string(),
            branch: ask(path, &["symbolic-ref", "--short", "--quiet", "HEAD"]).await.unwrap_or_default(),
            remote: !ask(path, &["remote"]).await.ok()?.is_empty(),
        })
    }

    /// The files that are changed or new, and not committed.
    async fn changes(&self) -> Result<u32> {
        let text = ask(&self.path, &["status", "--porcelain", "--untracked-files=normal", "--ignore-submodules=none"]).await?;
        Ok(text.lines().count() as u32)
    }

    /// The commits that no remote has. `pushed`: commits that GitLab knows; the
    /// remote branch can be gone here after the merge. With no remote: the
    /// commits that the main checkout does not have.
    async fn commits(&self, pushed: &[String]) -> Result<u32> {
        let mut args = vec!["rev-list", "--count", "--ignore-missing", "HEAD", "--not"];
        let main;
        if self.remote {
            args.push("--remotes");
        } else {
            main = git(&["--git-dir", &self.repo, "rev-parse", "HEAD"]).await?;
            args.push(&main);
        }
        args.extend(pushed.iter().map(String::as_str));
        let mut n = number(&ask(&self.path, &args).await?)?;
        if Path::new(&self.path).join(".gitmodules").is_file() {
            let text = ask(&self.path, &["submodule", "--quiet", "foreach", "--recursive", "git rev-list --count HEAD --not --remotes"]).await?;
            for line in text.lines() {
                n += number(line)?;
            }
        }
        Ok(n)
    }

    /// True when the default branch, or `base`, has all commits.
    async fn has_nothing(&self, base: &str) -> bool {
        let main = git(&["--git-dir", &self.repo, "rev-parse", "HEAD"]).await.unwrap_or_default();
        for b in ["refs/remotes/origin/HEAD", base, &main] {
            if !b.is_empty() && ask(&self.path, &["merge-base", "--is-ancestor", "HEAD", b]).await.is_ok() {
                return true;
            }
        }
        false
    }

    /// Removes the folder. Git refuses when a file changed since our checks.
    async fn remove(&self) -> Result<()> {
        let args = ["--git-dir", &self.repo, "worktree", "remove", &self.path];
        match git(&args).await {
            // Git removes no worktree with submodules unless it is forced, not even a clean one.
            Err(e) if e.to_string().contains("submodules") && self.changes().await? == 0 => {
                git(&[&args[..4], &["--force", &self.path]].concat()).await.map(|_| ())
            }
            res => res.map(|_| ()),
        }
    }

    async fn delete_branch(&self) -> Result<()> {
        git(&["--git-dir", &self.repo, "branch", "-D", "--", &self.branch]).await.map(|_| ())
    }
}

// ---------------------------------------------------------------- the list

struct Found {
    view: Worktree,
    key: String,
    checkout: Checkout,
    threads: Vec<String>,
    /// The merge is done and the branch is the agent's: the local branch goes too.
    branch_too: bool,
}

/// What the checks of all worktrees share.
struct Shared<'a> {
    sh: &'a S,
    /// The runs now, then the old ones, newest first.
    runs: Vec<Run>,
    working: HashSet<String>,
    /// The folders of the T3 Code projects.
    projects: Vec<PathBuf>,
    /// GitLab did not answer: the next worktrees do not ask it.
    down: AtomicBool,
}

/// True when `branch` is `of`, or a QA branch that Prompt Factory made from it.
fn same_work(branch: &str, of: &str) -> bool {
    !of.is_empty() && branch.strip_prefix(of).is_some_and(|rest| rest.is_empty() || rest.starts_with("-qa"))
}

/// The merge request that a card's key names: "group/app!12".
fn mr_of_key(key: &str) -> Option<MergeRequest> {
    let (path, n) = key.rsplit_once('!').filter(|(p, _)| p.contains('/'))?;
    Some(MergeRequest { project_path: path.to_string(), iid: n.parse().ok()?, ..Default::default() })
}

impl Shared<'_> {
    /// Waits for GitLab, but not for each worktree when it does not answer.
    async fn gitlab<T>(&self, call: impl Future<Output = Result<T>>) -> Option<T> {
        if self.down.load(Ordering::Relaxed) {
            return None;
        }
        let res = tokio::time::timeout(ANSWER, call).await.ok().and_then(Result::ok);
        if res.is_none() {
            self.down.store(true, Ordering::Relaxed);
        }
        res
    }

    /// The run that made the branch. With no branch (the agent checked out a commit): the newest run.
    fn run_of(&self, key: &str, branch: &str) -> Option<&Run> {
        self.runs.iter().filter(|r| r.key == key).find(|r| branch.is_empty() || same_work(branch, &r.work_branch()) || same_work(branch, &r.branch))
    }

    /// The merge request with the code of a worktree: a merged one first.
    async fn mr_of(&self, key: &str, branch: &str) -> Option<MergeRequest> {
        let on_card = engine::ticket_mr(self.sh, key).filter(|m| same_work(branch, &m.source_branch) || crate::sources::key_of(m) == key);
        let all: Vec<MergeRequest> = self.run_of(key, branch).and_then(|r| r.mr.clone()).into_iter().chain(on_card.clone()).chain(mr_of_key(key)).collect();
        let mr = all.iter().find(|m| m.state == "merged").or(all.first())?.clone();
        // The board reads the merge requests of its cards each minute. A card that left has an old state.
        if mr.state == "merged" || self.sh.get_run(key).and_then(|r| r.mr).or(on_card).is_some_and(|m| m == mr) {
            return Some(mr);
        }
        let Ok(gl) = self.sh.gitlab() else { return Some(mr) };
        Some(self.gitlab(gl.refresh(&mr)).await.unwrap_or(mr))
    }

    /// What Prompt Factory and T3 Code do with the worktree now.
    fn in_use(&self, p: &Place) -> Option<State> {
        let sh = self.sh;
        let run = sh.get_run(&p.key);
        if sh.is_live(&p.key)
            || sh.is_settling(&p.key)
            || run.as_ref().is_some_and(|r| matches!(r.phase, Phase::Implementing | Phase::Qa))
            || sh.action_runs.lock().unwrap().iter().any(|r| r.key == p.key && r.state == "running")
            || p.threads.iter().any(|id| self.working.contains(id))
        {
            Some(State::Working)
        } else if run.is_some_and(|r| r.phase == Phase::NeedsInput) {
            Some(State::Waits)
        } else if self.projects.iter().any(|root| root.starts_with(&p.path)) {
            Some(State::Project)
        } else {
            None
        }
    }

    async fn state(&self, p: &Place, c: &Checkout, mr: Option<&MergeRequest>) -> Result<(State, u32)> {
        if let Some(s) = self.in_use(p) {
            return Ok((s, 0));
        }
        let n = c.changes().await?;
        if n > 0 {
            return Ok((State::Changes, n));
        }
        let mut n = c.commits(&[]).await?;
        if n > 0
            && let Some(m) = mr
        {
            let mut pushed = vec![m.sha.clone()];
            if let Ok(gl) = self.sh.gitlab() {
                pushed.extend(self.gitlab(gl.pushed_heads(m)).await.unwrap_or_default());
            }
            pushed.retain(|s| !s.is_empty());
            n = c.commits(&pushed).await?;
        }
        if n > 0 {
            return Ok((State::Commits, n));
        }
        Ok((
            match mr.map(|m| m.state.as_str()) {
                Some("merged") => State::Merged,
                Some("closed") => State::Closed,
                _ => {
                    let base = self.run_of(&p.key, &c.branch).map(|r| r.base_branch.clone()).unwrap_or_default();
                    if c.has_nothing(&base).await { State::Nothing } else { State::Open }
                }
            },
            0,
        ))
    }

    async fn check(&self, p: Place) -> Option<Found> {
        let c = Checkout::read(&p.path).await?;
        let mr = self.mr_of(&p.key, &c.branch).await;
        let (state, count) = self.state(&p, &c, mr.as_ref()).await.unwrap_or_else(|e| {
            crate::debug::error("worktrees", &format!("{}: {e:#}", p.path));
            (State::Unknown, 0)
        });
        let known = c.branch == p.branch || self.run_of(&p.key, &c.branch).is_some();
        let branch_too = state == State::Merged && !c.branch.is_empty() && known && mr.is_some_and(|m| m.target_branch != c.branch);
        Some(Found {
            view: Worktree { path: p.path, title: p.title, branch: c.branch.clone(), state, count, stays: state.stays() },
            key: p.key,
            checkout: c,
            threads: p.threads,
            branch_too,
        })
    }
}

/// Finds the worktrees that `want` takes, and checks each one.
async fn look(sh: &S, want: impl Fn(&Place) -> bool) -> Result<Vec<Found>> {
    let (threads, working) = read_threads(sh)?;
    let mut runs: Vec<Run> = sh.runs.lock().unwrap().values().cloned().collect();
    runs.extend(crate::stats::load_history().into_iter().rev());
    let mut keys: HashSet<String> = runs.iter().map(|r| r.key.clone()).collect();
    keys.extend(sh.action_runs.lock().unwrap().iter().map(|r| r.key.clone()));
    let scratch = sh.t3.userdata().parent().map(|h| h.join("scratch")).unwrap_or_default();
    let places: Vec<Place> = places(&threads, &keys, &scratch).into_iter().filter(want).collect();
    let projects = sh.t3.projects()?.into_iter().map(|p| PathBuf::from(p.root)).collect();
    let shared = Shared { sh, runs, working, projects, down: AtomicBool::new(false) };
    let checks: Vec<_> = places.into_iter().map(|p| shared.check(p)).collect();
    Ok(futures_util::stream::iter(checks).buffered(AT_ONCE).filter_map(|f| async { f }).collect().await)
}

/// The worktrees for the page: the merged ones first, and the ones that stay last.
pub async fn list(sh: &S) -> Result<Vec<Worktree>> {
    let mut out: Vec<Worktree> = look(sh, |_| true).await?.into_iter().map(|f| f.view).collect();
    out.sort_by_key(|w| (w.stays, w.state != State::Merged));
    Ok(out)
}

/// The disk space of a worktree in bytes. It reads each file, so it can take some seconds.
pub async fn size(path: String) -> Result<u64> {
    if !Path::new(&path).join(".git").is_file() {
        bail!("The worktree is gone.");
    }
    Ok(tauri::async_runtime::spawn_blocking(move || disk_size(Path::new(&path))).await?)
}

/// The space that a removal gives back. A file with links outside the folder
/// (a package store) gives back nothing.
fn disk_size(root: &Path) -> u64 {
    let mut total = 0;
    #[cfg(unix)]
    let mut linked: HashMap<(u64, u64), (u64, u64)> = HashMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            // Of the link itself, not of its target.
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                dirs.push(e.path());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let bytes = m.blocks() * 512;
                if m.is_dir() || m.nlink() < 2 {
                    total += bytes;
                } else {
                    let seen = linked.entry((m.dev(), m.ino())).or_insert((0, bytes));
                    seen.0 += 1;
                    if seen.0 == m.nlink() {
                        total += seen.1;
                    }
                }
            }
            #[cfg(not(unix))]
            {
                total += m.len();
            }
        }
    }
    total
}

// ---------------------------------------------------------------- removal

/// The worktrees that are being removed now.
static REMOVING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Removes one worktree after new checks, and its local branch after the merge.
pub async fn remove(sh: &S, path: &str) -> Result<()> {
    let _claim = Claim::take(&REMOVING, path.to_string()).ok_or_else(|| anyhow!("It is being removed now."))?;
    let f = look(sh, |p| p.path == path).await?.pop().ok_or_else(|| anyhow!("The worktree is not there any more."))?;
    if f.view.stays {
        bail!("{}", f.view.state.why(f.view.count));
    }
    if sh.t3.server_running() {
        for id in &f.threads {
            // An error: T3 Code does not have the thread any more.
            if sh.t3.thread_show(id).await.is_ok_and(|t| t.is_busy() || t.pending_requests > 0) {
                bail!("{}", State::Working.why(0));
            }
        }
    }
    f.checkout.remove().await?;
    let mut detail = f.view.branch.clone();
    if f.branch_too {
        match f.checkout.delete_branch().await {
            Ok(()) => detail.push_str(" · the local branch too"),
            Err(e) => crate::debug::error("worktrees", &format!("Could not delete the branch {}: {e:#}", f.view.branch)),
        }
    }
    crate::debug::log("worktrees", &format!("Removed {path} ({detail})"));
    sh.update(&f.key, |r| {
        for t in [&mut r.impl_thread, &mut r.qa_thread].into_iter().flatten() {
            if t.worktree_path == path {
                t.worktree_path.clear();
            }
        }
        r.event("info", "Removed the worktree").detail = detail;
    });
    Ok(())
}

/// "Remove after the merge": on from now, or off.
pub fn set_after_merge(sh: &S, on: bool) -> Result<()> {
    {
        let mut c = sh.config.lock().unwrap();
        c.worktrees.remove_after_merge = on;
        c.worktrees.since = if on { crate::actions::now() } else { String::new() };
        c.save()?;
    }
    sh.emit();
    Ok(())
}

/// True when GitLab merged it after the user turned on the switch, and some minutes ago.
fn is_due(mr: &MergeRequest, since: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
    let time = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    let (Some(merged), Some(since)) = (time(&mr.merged_at), time(since)) else { return false };
    mr.state == "merged" && merged >= since && now.signed_duration_since(merged).num_minutes() >= AFTER_MERGE_MIN
}

/// The switch "Remove after the merge": removes the worktrees of the merge
/// requests that GitLab merged since the user turned it on. In the background:
/// a big folder takes time.
pub fn after_merge(sh: &S) {
    static AT_WORK: Mutex<Vec<()>> = Mutex::new(Vec::new());
    static STAYED: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);
    let set = sh.config().worktrees;
    if !set.remove_after_merge {
        return;
    }
    let mut keys: HashSet<String> = sh.runs.lock().unwrap().keys().cloned().collect();
    keys.extend(sh.tasks.lock().unwrap().tasks.iter().map(|t| t.key.clone()));
    let now = chrono::Utc::now();
    keys.retain(|k| engine::ticket_mr(sh, k).is_some_and(|m| is_due(&m, &set.since, now)));
    if keys.is_empty() {
        return;
    }
    let Some(claim) = Claim::take(&AT_WORK, ()) else { return };
    let sh = sh.clone();
    tauri::async_runtime::spawn(async move {
        let _claim = claim;
        let wait = |path: &str| STAYED.lock().unwrap().as_ref().and_then(|m| m.get(path)).is_some_and(|t| t.elapsed() < AGAIN);
        let found = match look(&sh, |p| keys.contains(&p.key) && !wait(&p.path)).await {
            Ok(f) => f,
            Err(e) => return crate::debug::error("worktrees", &format!("{e:#}")),
        };
        for f in found {
            let res = if f.view.state == State::Merged { remove(&sh, &f.view.path).await } else { Err(anyhow!("{}", f.view.state.why(f.view.count))) };
            if let Err(e) = res {
                crate::debug::log("worktrees", &format!("{} stays: {e:#}", f.view.path));
                STAYED.lock().unwrap().get_or_insert_default().insert(f.view.path, Instant::now());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with a remote and one linked worktree on the branch `f/1`.
    struct Lab(PathBuf);

    impl Lab {
        fn new(name: &str) -> Self {
            let base = std::env::temp_dir().join(format!("pf-worktrees-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir_all(&base).unwrap();
            let lab = Lab(std::fs::canonicalize(&base).unwrap());
            lab.git(".", "init -q --bare -b main remote");
            lab.git(".", "init -q -b main app");
            lab.write("app/.gitignore", "node_modules\n");
            lab.git("app", "add .");
            lab.git("app", "commit -qm one");
            lab.git("app", "remote add origin ../remote");
            lab.git("app", "push -q origin main");
            lab.git("app", "worktree add -q ../w1 -b f/1");
            lab
        }
        fn git(&self, dir: &str, args: &str) -> String {
            let id = "-c user.name=a -c user.email=a@example.com -c commit.gpgsign=false -c protocol.file.allow=always";
            let out = std::process::Command::new("git").arg("-C").arg(self.0.join(dir)).args(id.split(' ')).args(args.split(' ')).output().unwrap();
            assert!(out.status.success(), "git {args}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }
        fn write(&self, file: &str, text: &str) {
            let p = self.0.join(file);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        fn commit(&self, dir: &str, file: &str) -> String {
            self.write(&format!("{dir}/{file}"), "x");
            self.git(dir, "add .");
            self.git(dir, "commit -qm more");
            self.git(dir, "rev-parse HEAD")
        }
        fn path(&self, dir: &str) -> String {
            self.0.join(dir).to_string_lossy().to_string()
        }
        async fn checkout(&self, dir: &str) -> Option<Checkout> {
            Checkout::read(&self.path(dir)).await
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn git_says_what_a_worktree_has() {
        let lab = Lab::new("facts");
        assert!(lab.checkout("app").await.is_none(), "the main checkout is not a worktree");
        let c = lab.checkout("w1").await.unwrap();
        assert_eq!((c.branch.as_str(), c.remote), ("f/1", true));
        assert_eq!((c.changes().await.unwrap(), c.commits(&[]).await.unwrap()), (0, 0));
        assert!(c.has_nothing("").await);
        // Files that git ignores do not count. New files do.
        lab.write("w1/node_modules/a.js", "x");
        assert_eq!(c.changes().await.unwrap(), 0);
        lab.write("w1/new.txt", "x");
        assert_eq!(c.changes().await.unwrap(), 1);
        let sha = lab.commit("w1", "new.txt");
        assert_eq!((c.changes().await.unwrap(), c.commits(&[]).await.unwrap()), (0, 1));
        assert!(!c.has_nothing("").await);
        // GitLab knows the commit; a commit that is not here changes nothing.
        assert_eq!(c.commits(&["1".repeat(40), sha]).await.unwrap(), 0);
        assert_eq!(c.commits(&["1".repeat(40)]).await.unwrap(), 1);
        lab.git("w1", "push -q origin f/1");
        assert_eq!(c.commits(&[]).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn with_no_remote_the_main_checkout_counts() {
        let lab = Lab::new("local");
        lab.git("app", "remote remove origin");
        lab.commit("w1", "a.txt");
        let c = lab.checkout("w1").await.unwrap();
        assert!(!c.remote);
        assert_eq!(c.commits(&[]).await.unwrap(), 1);
        lab.git("app", "merge -q f/1");
        assert_eq!(c.commits(&[]).await.unwrap(), 0);
        assert!(c.has_nothing("").await);
    }

    #[tokio::test]
    async fn git_keeps_a_worktree_with_changes() {
        let lab = Lab::new("remove");
        lab.write("w1/node_modules/a.js", "x");
        lab.write("w1/new.txt", "x");
        let c = lab.checkout("w1").await.unwrap();
        assert!(c.remove().await.is_err());
        assert!(Path::new(&c.path).join("new.txt").is_file());
        std::fs::remove_file(lab.0.join("w1/new.txt")).unwrap();
        c.remove().await.unwrap();
        assert!(!Path::new(&c.path).exists());
        assert_eq!(lab.git("app", "branch --list f/1"), "f/1");
        c.delete_branch().await.unwrap();
        assert_eq!(lab.git("app", "branch --list f/1"), "");
    }

    #[tokio::test]
    async fn a_worktree_with_submodules_goes_when_it_is_clean() {
        let lab = Lab::new("modules");
        lab.git(".", "init -q --bare -b main lib");
        lab.git(".", "clone -q lib libsrc");
        lab.commit("libsrc", "l.txt");
        lab.git("libsrc", "push -q origin HEAD:main");
        lab.git("w1", "submodule --quiet add ../lib lib");
        lab.git("w1", "commit -qm lib");
        lab.git("w1", "push -q origin f/1");
        let c = lab.checkout("w1").await.unwrap();
        assert_eq!((c.changes().await.unwrap(), c.commits(&[]).await.unwrap()), (0, 0));
        // The submodule is not a worktree of an agent.
        assert!(lab.checkout("w1/lib").await.is_none());
        // Its commits count too.
        lab.commit("w1/lib", "m.txt");
        assert_eq!((c.changes().await.unwrap(), c.commits(&[]).await.unwrap()), (1, 1));
        assert!(c.remove().await.is_err());
        lab.git("w1/lib", "reset -q --hard HEAD~1");
        c.remove().await.unwrap();
        assert!(!Path::new(&c.path).exists());
    }

    #[test]
    fn the_threads_of_tickets_give_the_folders() {
        let base = std::env::temp_dir().join(format!("pf-worktrees-places-{}", std::process::id()));
        for d in ["wt/a", "wt/b", "wt/c", "scratch/t1/app", "scratch/t1/clone/.git"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        for d in ["wt/a", "wt/b", "scratch/t1/app"] {
            std::fs::write(base.join(d).join(".git"), "gitdir: x").unwrap();
        }
        let t = |id: &str, title: &str, path: &str| Thread { id: id.into(), title: title.into(), path: base.join(path).to_string_lossy().into(), branch: String::new() };
        let threads = [
            t("1", "PF-1 · Fix it", "wt/a"),
            t("2", "A thread of my own", "wt/a"),
            t("3", "XX-1 · Not a ticket of ours", "wt/b"),
            t("4", "PF-1 · No git here", "wt/c"),
            t("5", "PF-2 · The agent finds the repository", "scratch/t1"),
            t("6", "PF-3 · The folder is gone", "wt/gone"),
        ];
        let keys = ["PF-1", "PF-2", "PF-3"].map(String::from).into();
        let got = places(&threads, &keys, &base.join("scratch"));
        let short: Vec<(String, Vec<String>)> =
            got.into_iter().map(|p| (Path::new(&p.path).strip_prefix(&base).unwrap().to_string_lossy().replace('\\', "/"), p.threads)).collect();
        assert_eq!(short, [("wt/a".to_string(), vec!["1".to_string(), "2".to_string()]), ("scratch/t1/app".to_string(), vec!["5".to_string()])]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_branch_and_the_key_give_the_work() {
        assert!(same_work("factory/pf-1", "factory/pf-1"));
        assert!(same_work("factory/pf-1-qa2-101010", "factory/pf-1"));
        assert!(!same_work("factory/pf-12", "factory/pf-1"));
        assert!(!same_work("factory/pf-1", ""));
        let mr = mr_of_key("group/app!12").unwrap();
        assert_eq!((mr.project_path.as_str(), mr.iid), ("group/app", 12));
        assert!(mr_of_key("PF-1").is_none());
    }

    #[test]
    fn the_switch_takes_only_new_merges() {
        let at = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().to_utc();
        let mr = |state: &str, merged_at: &str| MergeRequest { state: state.into(), merged_at: merged_at.into(), ..Default::default() };
        let since = "2026-12-23T10:00:00Z";
        let now = at("2026-12-23T12:00:00Z");
        assert!(is_due(&mr("merged", "2026-12-23T11:00:00.000Z"), since, now));
        assert!(!is_due(&mr("merged", "2026-12-23T09:00:00.000Z"), since, now), "before the switch");
        assert!(!is_due(&mr("merged", "2026-12-23T11:58:00.000Z"), since, now), "too new");
        assert!(!is_due(&mr("merged", ""), since, now));
        assert!(!is_due(&mr("closed", "2026-12-23T11:00:00.000Z"), since, now));
        assert!(!is_due(&mr("merged", "2026-12-23T11:00:00.000Z"), "", now));
    }

    #[cfg(unix)]
    #[test]
    fn the_size_counts_the_space_that_comes_back() {
        let base = std::env::temp_dir().join(format!("pf-worktrees-size-{}", std::process::id()));
        std::fs::create_dir_all(base.join("w/in")).unwrap();
        let data: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        std::fs::write(base.join("store"), &data).unwrap();
        std::fs::hard_link(base.join("store"), base.join("w/linked")).unwrap();
        assert!(disk_size(&base.join("w")) < 200_000, "a file of the package store stays");
        std::fs::write(base.join("w/in/a"), &data).unwrap();
        std::fs::hard_link(base.join("w/in/a"), base.join("w/b")).unwrap();
        std::os::unix::fs::symlink(base.join("store"), base.join("w/link")).unwrap();
        let n = disk_size(&base.join("w"));
        assert!((250_000..450_000).contains(&n), "one copy: {n}");
        let _ = std::fs::remove_dir_all(&base);
    }
}
