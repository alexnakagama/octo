//! Pushing a worktree's branch and opening a GitHub pull request for it, with
//! `git` and the `gh` CLI. [`prepare`] is the local step; [`publish`] and
//! [`push_again`] use the network and can take minutes.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use octo_protocol::{
    CheckFailure, PrChecks, PrFeedback, PrState, PrStatus, PullRequest, ReviewNote,
};
use serde::Deserialize;

use crate::worktree::{self, Worktree, WorktreeError, git};

const PUSH_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const QUERY_TIMEOUT: Duration = Duration::from_secs(60);
/// Limits on what [`feedback`] collects.
const MAX_FAILURES: usize = 5;
const MAX_LOG_LINES: usize = 150;
const MAX_LOG_BYTES: usize = 12 * 1024;
const MAX_THREADS: usize = 50;
/// How often a running command is checked on.
const POLL: Duration = Duration::from_millis(10);
/// Most names tried for the branch on the remote.
const MAX_BRANCH_NAMES: u32 = 100;
/// `gh pr view --json` leaves out the commit a review was made on.
const STATUS_QUERY: &str = "\
query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      state
      headRefOid
      latestOpinionatedReviews(first: 50, writersOnly: true) {
        nodes { state commit { oid } }
      }
      commits(last: 1) {
        nodes { commit { statusCheckRollup { contexts(first: 100) { nodes {
          ... on CheckRun { status conclusion }
          ... on StatusContext { state }
        } } } } }
      }
    }
  }
}";

/// What the local step leaves for the network step.
#[derive(Debug, Clone)]
pub(crate) struct Prepared {
    pub remote: String,
    /// Branch the pull request is to be merged into.
    pub base: String,
    /// Commit to push.
    pub head: String,
    /// Subjects of the branch's commits, oldest first.
    pub subjects: Vec<String>,
    /// Commits of the local base branch that the remote's doesn't have, and
    /// that the pull request will therefore include.
    pub unpushed_base: u32,
}

/// Commits what is uncommitted in the worktree with `message`, and collects
/// what is to be pushed. Doesn't touch the network or the main checkout.
pub(crate) fn prepare(wt: &Worktree, message: &str) -> Result<Prepared, WorktreeError> {
    let refuse = |reason: String| Err(WorktreeError::Refused(reason));
    let Some(base) = &wt.base_branch else {
        return refuse("the worktree started on a detached HEAD".to_string());
    };
    if worktree::current_branch(&wt.path).as_ref() != Some(&wt.branch) {
        return refuse(format!("the worktree is not on {}", wt.branch));
    }
    if worktree::is_merging(&wt.path) {
        return refuse("the worktree has a merge in progress".to_string());
    }
    // Before `add --all`, which would take the conflict markers as resolved.
    worktree::refuse_unmerged(&wt.path)?;
    // A remote of `.` means the base branch tracks a local one.
    let remote = git(
        &wt.repo,
        ["config", "--get", &format!("branch.{base}.remote")],
    )
    .ok()
    .filter(|r| r != ".")
    .unwrap_or_else(|| "origin".to_string());
    if git(&wt.repo, ["remote", "get-url", &remote]).is_err() {
        return refuse(format!("{} has no remote {remote}", wt.repo.display()));
    }

    if !worktree::is_clean(&wt.path)? {
        worktree::commit_all(&wt.path, message)?;
    }
    let reference = format!("refs/heads/{}", wt.branch);
    let head = git(&wt.repo, ["rev-parse", "--verify", &reference])?;
    let fork = worktree::current_base(wt, &wt.repo, &head);
    let log = git(
        &wt.repo,
        [
            "log",
            "--reverse",
            "--format=%s",
            &format!("{fork}..{head}"),
        ],
    )?;
    let subjects: Vec<String> = log.lines().map(str::to_string).collect();
    if subjects.is_empty() {
        return refuse("nothing to propose".to_string());
    }
    let tracking = format!("refs/remotes/{remote}/{base}");
    let unpushed_base = git(
        &wt.repo,
        ["rev-list", "--count", &format!("{tracking}..{fork}")],
    )
    .ok()
    .and_then(|n| n.parse().ok())
    .unwrap_or(0);
    Ok(Prepared {
        remote,
        base: base.clone(),
        head,
        subjects,
        unpushed_base,
    })
}

/// Pushes to a new branch on the remote and opens a pull request for it, or
/// adopts the one already open there. The flag says whether it was created.
pub(crate) fn publish(
    gh: &Path,
    wt: &Worktree,
    p: &Prepared,
    title: &str,
    issue: Option<u64>,
) -> Result<(PullRequest, bool), WorktreeError> {
    let branch = remote_branch(wt, p)?;
    push(wt, p, &branch)?;

    #[derive(Deserialize)]
    struct Open {
        number: u64,
        url: String,
    }
    let listed = run_gh(
        gh,
        wt,
        &[
            "pr",
            "list",
            "--head",
            &branch,
            "--state",
            "open",
            "--json",
            "number,url",
        ],
        "",
    )?;
    let open: Vec<Open> = parse(&listed)?;
    if let Some(Open { number, url }) = open.into_iter().next() {
        return Ok((
            PullRequest {
                number,
                url,
                branch,
            },
            false,
        ));
    }

    let mut body: String = p.subjects.iter().map(|s| format!("- {s}\n")).collect();
    if let Some(issue) = issue {
        body.push_str(&format!("\nCloses #{issue}\n"));
    }
    let created = run_gh(
        gh,
        wt,
        &[
            "pr",
            "create",
            "--base",
            &p.base,
            "--head",
            &branch,
            "--title",
            title,
            "--body-file",
            "-",
        ],
        &body,
    )?;
    // `gh` prints the new pull request's URL.
    let url = created.lines().rev().map(str::trim).find(|l| !l.is_empty());
    let number = url.and_then(|u| u.rsplit('/').next()?.parse().ok());
    let (Some(url), Some(number)) = (url, number) else {
        return Err(unexpected(&created));
    };
    let url = url.to_string();
    Ok((
        PullRequest {
            number,
            url,
            branch,
        },
        true,
    ))
}

/// Pushes to the branch of an open pull request. False, with nothing pushed, if
/// it is no longer open.
pub(crate) fn push_again(
    gh: &Path,
    wt: &Worktree,
    p: &Prepared,
    pr: &PullRequest,
) -> Result<bool, WorktreeError> {
    #[derive(Deserialize)]
    struct View {
        state: String,
    }
    let number = pr.number.to_string();
    let viewed = run_gh(gh, wt, &["pr", "view", &number, "--json", "state"], "")?;
    if parse::<View>(&viewed)?.state != "OPEN" {
        return Ok(false);
    }
    push(wt, p, &pr.branch)?;
    Ok(true)
}

/// Asks GitHub where a pull request stands. Also returns its head commit.
pub(crate) fn status(
    gh: &Path,
    wt: &Worktree,
    pr: &PullRequest,
) -> Result<(PrStatus, String), WorktreeError> {
    let found: StatusData = query(gh, wt, pr, STATUS_QUERY)?;
    let found = found.repository.pull_request;
    let state = match found.state.as_str() {
        "OPEN" => PrState::Open,
        "MERGED" => PrState::Merged,
        "CLOSED" => PrState::Closed,
        other => return Err(unexpected(other)),
    };
    let reviews = &found.latest_opinionated_reviews.nodes;
    // A review of an older commit is answered by the push that followed it.
    let changes_requested = reviews.iter().any(|review| {
        review.state == "CHANGES_REQUESTED"
            && review
                .commit
                .as_ref()
                .is_some_and(|c| c.oid == found.head_ref_oid)
    });
    let approved = reviews.iter().any(|r| r.state == "APPROVED")
        && !reviews.iter().any(|r| r.state == "CHANGES_REQUESTED");
    let contexts: Vec<&Context> = found
        .commits
        .nodes
        .iter()
        .filter_map(|node| node.commit.status_check_rollup.as_ref())
        .flat_map(|rollup| &rollup.contexts.nodes)
        .collect();
    let status = PrStatus {
        state,
        checks: combine(&contexts),
        changes_requested,
        approved,
    };
    Ok((status, found.head_ref_oid))
}

fn combine(contexts: &[&Context]) -> PrChecks {
    let is = |wanted| contexts.iter().any(|c| c.result() == wanted);
    if contexts.is_empty() {
        PrChecks::None
    } else if is(PrChecks::Pending) {
        PrChecks::Pending
    } else if is(PrChecks::Failing) {
        PrChecks::Failing
    } else {
        PrChecks::Passing
    }
}

#[derive(Deserialize)]
struct StatusData {
    repository: StatusRepository,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusRepository {
    pull_request: StatusPr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusPr {
    state: String,
    head_ref_oid: String,
    latest_opinionated_reviews: Nodes<Review>,
    commits: Nodes<CommitNode>,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
struct Review {
    state: String,
    commit: Option<Oid>,
}

#[derive(Deserialize)]
struct Oid {
    oid: String,
}

#[derive(Deserialize)]
struct CommitNode {
    commit: Commit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    contexts: Nodes<Context>,
}

/// A `CheckRun` has `status` and `conclusion`, a `StatusContext` has `state`.
/// The names and URLs are only asked for by [`feedback`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Context {
    name: Option<String>,
    context: Option<String>,
    details_url: Option<String>,
    target_url: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    state: Option<String>,
}

impl Context {
    fn result(&self) -> PrChecks {
        if let Some(state) = self.state.as_deref() {
            return match state {
                "SUCCESS" => PrChecks::Passing,
                "PENDING" | "EXPECTED" => PrChecks::Pending,
                _ => PrChecks::Failing,
            };
        }
        if self.status.as_deref() != Some("COMPLETED") {
            return PrChecks::Pending;
        }
        match self.conclusion.as_deref() {
            Some("SUCCESS" | "SKIPPED" | "NEUTRAL") => PrChecks::Passing,
            _ => PrChecks::Failing,
        }
    }
}

/// Runs a GraphQL query about one pull request, with its `owner`, `name` and
/// `number` taken from its URL.
fn query<T: for<'de> Deserialize<'de>>(
    gh: &Path,
    wt: &Worktree,
    pr: &PullRequest,
    text: &str,
) -> Result<T, WorktreeError> {
    let parts = pr
        .url
        .split_once("://")
        .map(|(_, rest)| rest.split('/').collect::<Vec<_>>());
    let Some([host, owner, name, "pull", number]) = parts.as_deref() else {
        return Err(WorktreeError::Refused(format!(
            "not a pull request URL: {}",
            pr.url
        )));
    };
    #[derive(Deserialize)]
    struct Response<T> {
        data: T,
    }
    let answer = run_gh(
        gh,
        wt,
        &[
            "api",
            "graphql",
            "--hostname",
            host,
            "-f",
            &format!("query={text}"),
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-F",
            &format!("number={number}"),
        ],
        "",
    )?;
    serde_json::from_str::<Response<T>>(&answer)
        .map(|response| response.data)
        .map_err(|_| unexpected(&answer))
}

const FEEDBACK_QUERY: &str = "\
query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      headRefOid
      latestOpinionatedReviews(first: 50, writersOnly: true) {
        nodes { state body author { login } commit { oid } }
      }
      reviewThreads(first: 100) {
        nodes { isResolved comments(first: 10) { nodes { author { login } body path line } } }
      }
      commits(last: 1) {
        nodes { commit { statusCheckRollup { contexts(first: 100) { nodes {
          ... on CheckRun { name status conclusion detailsUrl }
          ... on StatusContext { context state targetUrl }
        } } } } }
      }
    }
  }
}";

/// Collects the failed checks and unanswered review remarks of a pull request.
pub(crate) fn feedback(
    gh: &Path,
    wt: &Worktree,
    pr: &PullRequest,
) -> Result<PrFeedback, WorktreeError> {
    let found: FeedbackData = query(gh, wt, pr, FEEDBACK_QUERY)?;
    let found = found.repository.pull_request;
    let failures = found
        .commits
        .nodes
        .iter()
        .filter_map(|node| node.commit.status_check_rollup.as_ref())
        .flat_map(|rollup| &rollup.contexts.nodes)
        .filter(|c| c.result() == PrChecks::Failing)
        .take(MAX_FAILURES)
        .map(|c| {
            let url = c.details_url.as_ref().or(c.target_url.as_ref());
            let url = url.cloned().unwrap_or_default();
            CheckFailure {
                name: c
                    .name
                    .as_ref()
                    .or(c.context.as_ref())
                    .cloned()
                    .unwrap_or_default(),
                log: job_log(gh, wt, pr, &url),
                url,
            }
        })
        .collect();
    let requested = found
        .latest_opinionated_reviews
        .nodes
        .into_iter()
        .filter(|review| {
            review.state == "CHANGES_REQUESTED"
                && review
                    .commit
                    .as_ref()
                    .is_some_and(|c| c.oid == found.head_ref_oid)
                && !review.body.trim().is_empty()
        })
        .map(|review| note(review.author, None, None, review.body));
    let threads = found
        .review_threads
        .nodes
        .into_iter()
        .filter(|thread| !thread.is_resolved)
        .take(MAX_THREADS)
        .flat_map(|thread| thread.comments.nodes)
        .map(|c| note(c.author, c.path, c.line, c.body));
    Ok(PrFeedback {
        failures,
        reviews: requested.chain(threads).collect(),
    })
}

fn note(
    author: Option<Author>,
    path: Option<String>,
    line: Option<u32>,
    body: String,
) -> ReviewNote {
    ReviewNote {
        // A deleted account has no author.
        author: author.map_or_else(|| "ghost".to_string(), |a| a.login),
        path,
        line,
        body,
    }
}

/// The end of a GitHub Actions job's failed steps, if `url` is such a job of
/// the pull request's repository and its log can be had.
fn job_log(gh: &Path, wt: &Worktree, pr: &PullRequest, url: &str) -> Option<String> {
    let (repository, _) = pr.url.split_once("/pull/")?;
    let run = url
        .strip_prefix(repository)?
        .strip_prefix("/actions/runs/")?;
    let (_, job) = run.split_once("/job/")?;
    let job: u64 = job.split(['?', '#']).next()?.parse().ok()?;
    let repository = repository.split_once("://")?.1;
    let job = job.to_string();
    let log = run_gh(
        gh,
        wt,
        &[
            "run",
            "view",
            "--repo",
            repository,
            "--job",
            &job,
            "--log-failed",
        ],
        "",
    )
    .inspect_err(|e| tracing::debug!("no log for job {job}: {e}"))
    .ok()?;
    (!log.is_empty()).then(|| tail(&log).to_string())
}

/// The last lines of a log, within both limits.
fn tail(log: &str) -> &str {
    let log = log.trim_end();
    let mut start = log.len().saturating_sub(MAX_LOG_BYTES);
    while !log.is_char_boundary(start) {
        start += 1;
    }
    let tail = &log[start..];
    match tail.rmatch_indices('\n').nth(MAX_LOG_LINES - 1) {
        Some((newline, _)) => &tail[newline + 1..],
        None => tail,
    }
}

#[derive(Deserialize)]
struct FeedbackData {
    repository: FeedbackRepository,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeedbackRepository {
    pull_request: FeedbackPr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeedbackPr {
    head_ref_oid: String,
    latest_opinionated_reviews: Nodes<Opinion>,
    review_threads: Nodes<Thread>,
    commits: Nodes<CommitNode>,
}

#[derive(Deserialize)]
struct Opinion {
    state: String,
    body: String,
    author: Option<Author>,
    commit: Option<Oid>,
}

#[derive(Deserialize)]
struct Author {
    login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    is_resolved: bool,
    comments: Nodes<Comment>,
}

#[derive(Deserialize)]
struct Comment {
    author: Option<Author>,
    body: String,
    path: Option<String>,
    line: Option<u32>,
}

/// The first of `branch`, `branch-2`, … that the remote doesn't have, or has at
/// a commit we already contain, as after a failed attempt. Slugs repeat and
/// merged branches linger, so the local name may be someone else's there.
fn remote_branch(wt: &Worktree, p: &Prepared) -> Result<String, WorktreeError> {
    for n in 1..=MAX_BRANCH_NAMES {
        let name = if n == 1 {
            wt.branch.clone()
        } else {
            format!("{}-{n}", wt.branch)
        };
        let reference = format!("refs/heads/{name}");
        let mut command = worktree::git_command(&wt.repo);
        command.args(["ls-remote", &p.remote, &reference]);
        let listed = run(command, "", QUERY_TIMEOUT)?;
        let theirs = listed
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find_map(|(commit, found)| (found == reference).then_some(commit));
        if theirs.is_none_or(|commit| worktree::is_ancestor(&wt.repo, commit, &p.head)) {
            return Ok(name);
        }
    }
    Err(WorktreeError::Refused(format!(
        "{} has too many branches named like {}",
        p.remote, wt.branch
    )))
}

/// Never forced: a branch that moved on the remote is left as it is.
fn push(wt: &Worktree, p: &Prepared, branch: &str) -> Result<(), WorktreeError> {
    let mut command = worktree::git_command(&wt.repo);
    command.args([
        "push",
        &p.remote,
        &format!("{}:refs/heads/{branch}", p.head),
    ]);
    run(command, "", PUSH_TIMEOUT)?;
    Ok(())
}

/// Runs `gh` in the main checkout, which outlives the worktree.
fn run_gh(gh: &Path, wt: &Worktree, args: &[&str], input: &str) -> Result<String, WorktreeError> {
    run_gh_in(gh, &wt.repo, args, input)
}

pub(crate) fn run_gh_in(
    gh: &Path,
    dir: &Path,
    args: &[&str],
    input: &str,
) -> Result<String, WorktreeError> {
    let mut command = Command::new(gh);
    command.args(args).current_dir(dir);
    run(command, input, QUERY_TIMEOUT)
}

pub(crate) fn parse<T: for<'de> Deserialize<'de>>(output: &str) -> Result<T, WorktreeError> {
    serde_json::from_str(output).map_err(|_| unexpected(output))
}

fn unexpected(output: &str) -> WorktreeError {
    WorktreeError::Refused(format!("unexpected output from gh: {output}"))
}

/// Runs a command that must not wait for anyone, killing it after `timeout`,
/// and returns its trimmed stdout. Input and output go through temporary files:
/// a killed command can leave children holding its pipes open.
fn run(mut command: Command, input: &str, timeout: Duration) -> Result<String, WorktreeError> {
    let mut stdin = tempfile::tempfile()?;
    stdin.write_all(input.as_bytes())?;
    stdin.rewind()?;
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?));
    let program = Path::new(command.get_program())
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut child = command.spawn().map_err(|e| {
        // A missing working directory reads the same as a missing program.
        let directory_exists = command.get_current_dir().is_none_or(Path::is_dir);
        if e.kind() == io::ErrorKind::NotFound && directory_exists {
            WorktreeError::Refused(format!("`{program}` is not installed"))
        } else {
            WorktreeError::Io(e)
        }
    })?;
    let deadline = Instant::now() + timeout;
    let status: ExitStatus = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(WorktreeError::Refused(format!(
                "`{program}` timed out after {}s",
                timeout.as_secs()
            )));
        }
        std::thread::sleep(POLL);
    };
    let read = |file: &mut File| -> io::Result<String> {
        let mut bytes = Vec::new();
        file.rewind()?;
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).trim().to_string())
    };
    if status.success() {
        return Ok(read(&mut stdout)?);
    }
    let message = match read(&mut stderr)? {
        s if s.is_empty() => match read(&mut stdout)? {
            s if s.is_empty() => format!("`{program}` failed: {status}"),
            s => s,
        },
        s => s,
    };
    Err(WorktreeError::Git(message))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;
    use crate::worktree::tests::{repo, run as git_run};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn run_passes_input_and_returns_stdout() -> TestResult {
        let out = run(sh("cat; echo $GIT_TERMINAL_PROMPT"), "in\n", QUERY_TIMEOUT)?;
        assert_eq!(out, "in\n0");
        Ok(())
    }

    #[test]
    fn run_failure_keeps_stderr() {
        let err = run(sh("echo no; echo why >&2; exit 1"), "", QUERY_TIMEOUT).unwrap_err();
        assert_eq!(err.to_string(), "why");
    }

    #[test]
    fn run_timeout_kills_the_command() {
        let started = Instant::now();
        // The `sleep` outlives the killed shell.
        let err = run(sh("sleep 5; true"), "", Duration::from_millis(100)).unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn run_reports_a_missing_program() {
        let command = Command::new("octo-no-such-program");
        let err = run(command, "", QUERY_TIMEOUT).unwrap_err();
        assert_eq!(err.to_string(), "`octo-no-such-program` is not installed");
    }

    /// A repository with a bare `origin` that has its branch, a worktree with
    /// one uncommitted file, and a stand-in for `gh`.
    pub(crate) struct Fixture {
        pub repo: TempDir,
        pub remote: TempDir,
        pub gh_dir: TempDir,
        pub base: String,
    }

    impl Fixture {
        pub(crate) fn new() -> Result<Self, Box<dyn std::error::Error>> {
            let repo = repo()?;
            let remote = tempfile::tempdir()?;
            git_run(remote.path(), &["init", "--quiet", "--bare"])?;
            let url = remote.path().to_string_lossy().into_owned();
            git_run(repo.path(), &["remote", "add", "origin", &url])?;
            let base = git_run(repo.path(), &["branch", "--show-current"])?;
            git_run(repo.path(), &["push", "--quiet", "origin", &base])?;
            let fixture = Fixture {
                repo,
                remote,
                gh_dir: tempfile::tempdir()?,
                base,
            };
            fixture.write_gh()?;
            Ok(fixture)
        }

        /// The stand-in logs its arguments, and answers from the files `list`,
        /// `state`, `graphql`, `joblog`
        /// and `issue` in its directory.
        fn write_gh(&self) -> TestResult {
            let dir = self.gh_dir.path().display();
            let script = format!(
                r#"#!/bin/sh
echo "$@" >> '{dir}/log'
case "$1 $2" in
'api graphql') cat '{dir}/graphql' ;;
'run view') cat '{dir}/joblog' ;;
'issue view') cat '{dir}/issue' ;;
*) case "$2" in
list) cat '{dir}/list' 2>/dev/null || echo '[]' ;;
view) printf '{{"state":"%s"}}' "$(cat '{dir}/state' 2>/dev/null || echo OPEN)" ;;
create) cat > '{dir}/body'; echo https://github.com/o/r/pull/7 ;;
esac ;;
esac
"#
            );
            // Written by a child, so that no test running alongside can inherit
            // a handle open for writing and make running it fail as busy.
            let mut command = sh(r#"cat > "$0" && chmod +x "$0""#);
            command.arg(self.gh());
            run(command, &script, QUERY_TIMEOUT)?;
            Ok(())
        }

        pub(crate) fn gh(&self) -> PathBuf {
            self.gh_dir.path().join("gh")
        }

        pub(crate) fn set(&self, file: &str, text: &str) -> std::io::Result<()> {
            std::fs::write(self.gh_dir.path().join(file), text)
        }

        fn log(&self) -> String {
            std::fs::read_to_string(self.gh_dir.path().join("log")).unwrap_or_default()
        }

        fn worktree(&self) -> Result<Worktree, Box<dyn std::error::Error>> {
            let wt = worktree::create(self.repo.path(), "claude")?;
            std::fs::write(wt.path.join("new.txt"), "hello\n")?;
            Ok(wt)
        }

        pub(crate) fn remote_tip(
            &self,
            branch: &str,
        ) -> Result<String, Box<dyn std::error::Error>> {
            let reference = format!("refs/heads/{branch}");
            git_run(self.remote.path(), &["rev-parse", "--verify", &reference])
        }
    }

    /// An answer to the status query.
    pub(crate) fn graphql(state: &str, head: &str, reviews: &str, checks: &str) -> String {
        format!(
            r#"{{"data":{{"repository":{{"pullRequest":{{"state":"{state}","headRefOid":"{head}",
            "latestOpinionatedReviews":{{"nodes":[{reviews}]}},
            "commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{{"contexts":{{"nodes":[{checks}]}}}}}}}}]}}}}}}}}}}"#
        )
    }

    fn pull_request() -> PullRequest {
        PullRequest {
            number: 7,
            url: "https://github.com/o/r/pull/7".to_string(),
            branch: "octo/claude".to_string(),
        }
    }

    #[test]
    fn status_asks_the_host_in_the_url() -> TestResult {
        let f = Fixture::new()?;
        f.set("graphql", &graphql("MERGED", "abc", "", ""))?;
        let wt = f.worktree()?;

        let (found, head) = status(&f.gh(), &wt, &pull_request())?;

        assert_eq!(found.state, PrState::Merged);
        assert_eq!(found.checks, PrChecks::None);
        assert_eq!(head, "abc");
        let log = f.log();
        assert!(log.contains("api graphql --hostname github.com"), "{log}");
        assert!(log.contains("owner=o -f name=r -F number=7"), "{log}");
        Ok(())
    }

    #[test]
    fn status_combines_the_checks() -> TestResult {
        let passed = r#"{"status":"COMPLETED","conclusion":"SUCCESS"}"#;
        let skipped = r#"{"status":"COMPLETED","conclusion":"SKIPPED"}"#;
        let neutral = r#"{"status":"COMPLETED","conclusion":"NEUTRAL"}"#;
        let failed = r#"{"status":"COMPLETED","conclusion":"FAILURE"}"#;
        let running = r#"{"status":"IN_PROGRESS","conclusion":null}"#;
        let context = |state: &str| format!(r#"{{"state":"{state}"}}"#);
        let f = Fixture::new()?;
        let wt = f.worktree()?;
        for (checks, expected) in [
            (
                [passed, skipped, neutral, &context("SUCCESS")].join(","),
                PrChecks::Passing,
            ),
            ([passed, failed].join(","), PrChecks::Failing),
            ([failed, running].join(","), PrChecks::Pending),
            (context("ERROR"), PrChecks::Failing),
            (context("PENDING"), PrChecks::Pending),
        ] {
            f.set("graphql", &graphql("OPEN", "abc", "", &checks))?;
            let (found, _) = status(&f.gh(), &wt, &pull_request())?;
            assert_eq!(found.checks, expected, "{checks}");
        }
        Ok(())
    }

    #[test]
    fn status_drops_changes_requested_on_an_older_commit() -> TestResult {
        let f = Fixture::new()?;
        let wt = f.worktree()?;
        let changes = r#"{"state":"CHANGES_REQUESTED","commit":{"oid":"abc"}}"#;
        for (head, expected) in [("abc", true), ("def", false)] {
            f.set("graphql", &graphql("OPEN", head, changes, ""))?;
            let (found, _) = status(&f.gh(), &wt, &pull_request())?;
            assert_eq!(found.changes_requested, expected);
            assert!(!found.approved);
        }
        let approval = r#"{"state":"APPROVED","commit":{"oid":"abc"}}"#;
        f.set("graphql", &graphql("OPEN", "abc", approval, ""))?;
        assert!(status(&f.gh(), &wt, &pull_request())?.0.approved);
        Ok(())
    }

    #[test]
    fn feedback_collects_failures_and_unresolved_remarks() -> TestResult {
        let job = "https://github.com/o/r/actions/runs/1/job/22";
        let checks = format!(
            r#"{{"name":"test","status":"COMPLETED","conclusion":"FAILURE","detailsUrl":"{job}"}},
            {{"context":"ci/other","state":"ERROR","targetUrl":"https://ci.example/1"}},
            {{"name":"lint","status":"COMPLETED","conclusion":"SUCCESS"}}"#
        );
        let reviews = r#"{"state":"CHANGES_REQUESTED","body":"please fix","author":{"login":"ana"},"commit":{"oid":"abc"}},
            {"state":"CHANGES_REQUESTED","body":"old","author":{"login":"bo"},"commit":{"oid":"000"}}"#;
        let threads = r#"{"isResolved":false,"comments":{"nodes":[{"author":null,"body":"typo","path":"a.rs","line":3}]}},
            {"isResolved":true,"comments":{"nodes":[{"author":{"login":"ana"},"body":"done","path":"a.rs","line":9}]}}"#;
        let f = Fixture::new()?;
        f.set(
            "graphql",
            &graphql("OPEN", "abc", reviews, &checks).replace(
                r#""commits""#,
                &format!(r#""reviewThreads":{{"nodes":[{threads}]}},"commits""#),
            ),
        )?;
        f.set("joblog", "boom\n")?;
        let wt = f.worktree()?;

        let found = feedback(&f.gh(), &wt, &pull_request())?;

        let failure = |name: &str, url: &str, log: Option<&str>| CheckFailure {
            name: name.to_string(),
            url: url.to_string(),
            log: log.map(str::to_string),
        };
        assert_eq!(
            found.failures,
            [
                failure("test", job, Some("boom")),
                failure("ci/other", "https://ci.example/1", None),
            ]
        );
        let remarks: Vec<_> = found
            .reviews
            .iter()
            .map(|r| {
                (
                    r.author.as_str(),
                    r.path.as_deref(),
                    r.line,
                    r.body.as_str(),
                )
            })
            .collect();
        assert_eq!(
            remarks,
            [
                ("ana", None, None, "please fix"),
                ("ghost", Some("a.rs"), Some(3), "typo"),
            ]
        );
        assert!(
            f.log()
                .contains("run view --repo github.com/o/r --job 22 --log-failed"),
            "{}",
            f.log()
        );

        // A log that can't be had is left out.
        std::fs::remove_file(f.gh_dir.path().join("joblog"))?;
        assert_eq!(
            feedback(&f.gh(), &wt, &pull_request())?.failures[0].log,
            None
        );
        Ok(())
    }

    #[test]
    fn feedback_keeps_the_end_of_a_long_log() {
        let lines: String = (0..1000).map(|n| format!("{n}\n")).collect();
        let kept = tail(&lines);
        assert_eq!(kept.lines().count(), MAX_LOG_LINES);
        assert!(kept.starts_with("850\n") && kept.ends_with("999"));

        // Two bytes each, and an odd length, so the limit falls inside one.
        let wide = format!("{}x", "é".repeat(MAX_LOG_BYTES));
        assert_eq!(tail(&wide).len(), MAX_LOG_BYTES - 1);
    }

    fn refusal(wt: &Worktree) -> String {
        prepare(wt, "m").unwrap_err().to_string()
    }

    #[test]
    fn prepare_commits_and_collects() -> TestResult {
        let f = Fixture::new()?;
        // A base commit that was never pushed.
        git_run(
            f.repo.path(),
            &["commit", "--quiet", "--allow-empty", "-m", "local"],
        )?;
        let wt = f.worktree()?;

        let p = prepare(&wt, "claude (octo/claude)")?;

        assert_eq!(p.remote, "origin");
        assert_eq!(p.base, f.base);
        assert_eq!(p.head, git_run(&wt.path, &["rev-parse", "HEAD"])?);
        assert_eq!(p.subjects, ["claude (octo/claude)"]);
        assert_eq!(p.unpushed_base, 1);
        assert_eq!(git_run(&wt.path, &["status", "--porcelain"])?, "");
        Ok(())
    }

    #[test]
    fn prepare_refuses_what_cannot_be_proposed() -> TestResult {
        let f = Fixture::new()?;
        let wt = worktree::create(f.repo.path(), "claude")?;
        assert_eq!(refusal(&wt), "nothing to propose");

        let detached = Worktree {
            base_branch: None,
            ..wt.clone()
        };
        assert!(refusal(&detached).contains("detached HEAD"));

        git_run(&wt.path, &["checkout", "--quiet", "-b", "other"])?;
        assert!(refusal(&wt).contains("is not on"));
        git_run(&wt.path, &["checkout", "--quiet", &wt.branch])?;

        git_run(f.repo.path(), &["remote", "remove", "origin"])?;
        std::fs::write(wt.path.join("new.txt"), "hello\n")?;
        assert!(refusal(&wt).contains("has no remote"));
        // Refused before committing.
        assert!(!git_run(&wt.path, &["status", "--porcelain"])?.is_empty());
        Ok(())
    }

    #[test]
    fn prepare_refuses_conflicts_and_a_merge_in_progress() -> TestResult {
        let f = Fixture::new()?;
        let wt = f.worktree()?;
        prepare(&wt, "m")?;
        std::fs::write(f.repo.path().join("new.txt"), "theirs\n")?;
        git_run(f.repo.path(), &["add", "new.txt"])?;
        git_run(f.repo.path(), &["commit", "--quiet", "-m", "theirs"])?;

        assert!(git_run(&wt.path, &["merge", &f.base]).is_err());
        assert!(refusal(&wt).contains("merge in progress"));

        git_run(&wt.path, &["merge", "--abort"])?;
        std::fs::write(wt.path.join("new.txt"), "stashed\n")?;
        git_run(&wt.path, &["stash"])?;
        std::fs::write(wt.path.join("new.txt"), "committed\n")?;
        git_run(&wt.path, &["commit", "--quiet", "-am", "c"])?;
        assert!(git_run(&wt.path, &["stash", "pop"]).is_err());
        assert!(refusal(&wt).contains("unresolved conflicts"));
        Ok(())
    }

    #[test]
    fn publish_pushes_and_creates() -> TestResult {
        let f = Fixture::new()?;
        let wt = f.worktree()?;
        let p = prepare(&wt, "first")?;

        let (pr, created) = publish(&f.gh(), &wt, &p, "Title", None)?;

        assert!(created);
        assert_eq!(pr.number, 7);
        assert_eq!(pr.url, "https://github.com/o/r/pull/7");
        assert_eq!(pr.branch, "octo/claude");
        assert_eq!(f.remote_tip(&pr.branch)?, p.head);
        assert_eq!(
            std::fs::read_to_string(f.gh_dir.path().join("body"))?,
            "- first\n"
        );
        assert!(
            f.log().contains("--head octo/claude --title Title"),
            "{}",
            f.log()
        );
        Ok(())
    }

    #[test]
    fn publish_adopts_an_open_pull_request() -> TestResult {
        let f = Fixture::new()?;
        f.set(
            "list",
            r#"[{"number":3,"url":"https://github.com/o/r/pull/3"}]"#,
        )?;
        let wt = f.worktree()?;

        let (pr, created) = publish(&f.gh(), &wt, &prepare(&wt, "m")?, "Title", None)?;

        assert!(!created);
        assert_eq!(pr.number, 3);
        assert!(!f.log().contains("pr create"));
        Ok(())
    }

    #[test]
    fn publish_takes_a_suffix_when_the_name_is_taken() -> TestResult {
        let f = Fixture::new()?;
        let base = &f.base;
        git_run(f.repo.path(), &["checkout", "--quiet", "-b", "theirs"])?;
        git_run(
            f.repo.path(),
            &["commit", "--quiet", "--allow-empty", "-m", "theirs"],
        )?;
        git_run(
            f.repo.path(),
            &["push", "--quiet", "origin", "theirs:octo/claude"],
        )?;
        git_run(f.repo.path(), &["checkout", "--quiet", base])?;
        let theirs = f.remote_tip("octo/claude")?;
        let wt = f.worktree()?;

        let (pr, _) = publish(&f.gh(), &wt, &prepare(&wt, "m")?, "Title", None)?;

        assert_eq!(pr.branch, "octo/claude-2");
        assert_eq!(f.remote_tip("octo/claude")?, theirs);
        // A retry finds its own branch again.
        let (again, _) = publish(&f.gh(), &wt, &prepare(&wt, "m")?, "Title", None)?;
        assert_eq!(again.branch, "octo/claude-2");
        Ok(())
    }

    #[test]
    fn publish_again_leaves_a_closed_pull_request_alone() -> TestResult {
        let f = Fixture::new()?;
        let wt = f.worktree()?;
        let (pr, _) = publish(&f.gh(), &wt, &prepare(&wt, "one")?, "Title", None)?;
        let first = f.remote_tip(&pr.branch)?;
        std::fs::write(wt.path.join("two.txt"), "two\n")?;
        let p = prepare(&wt, "two")?;

        f.set("state", "CLOSED")?;
        assert!(!push_again(&f.gh(), &wt, &p, &pr)?);
        assert_eq!(f.remote_tip(&pr.branch)?, first);

        f.set("state", "OPEN")?;
        assert!(push_again(&f.gh(), &wt, &p, &pr)?);
        assert_eq!(f.remote_tip(&pr.branch)?, p.head);
        Ok(())
    }

    #[test]
    fn publish_again_reports_a_rejected_push() -> TestResult {
        let f = Fixture::new()?;
        let wt = f.worktree()?;
        let (pr, _) = publish(&f.gh(), &wt, &prepare(&wt, "one")?, "Title", None)?;
        let pushed = f.remote_tip(&pr.branch)?;
        git_run(
            &wt.path,
            &["commit", "--quiet", "--amend", "-m", "rewritten"],
        )?;

        let err = push_again(&f.gh(), &wt, &prepare(&wt, "m")?, &pr).unwrap_err();

        assert!(err.to_string().contains("rejected"), "{err}");
        assert_eq!(f.remote_tip(&pr.branch)?, pushed);
        Ok(())
    }
}
