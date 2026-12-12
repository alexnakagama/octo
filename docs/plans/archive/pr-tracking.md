Status: done 2026-12-12
# PR tracking
**Goal:** follow a PR after octo opens it: show CI/review/merged status, ask for attention on trouble, hand failures to the agent after a preview, clean up after a merge.   **ADR:** to write (0028); amends [0027](../../decisions/0027-open-pr.md)
## Decisions
- Trouble is derived from the PR status, never a new `AgentState`: an agent can be idle while CI is red.
- Only two troubles alert: CI failed (no check still pending, at least one failed) and changes requested. Merged, closed and approved are only displayed.
- Status is one GraphQL call (`gh api graphql --hostname`, owner/repo/number parsed from `PullRequest.url`). Not `gh pr view --json`: it returns empty review commit ids (checked, gh 2.104).
- Changes requested counts only if that review's commit is the PR head, so a push clears it. `latestOpinionatedReviews(writersOnly: true)` ignores strangers' reviews.
- `PaneInfo.pr_status` is separate from `pr` and not saved: the daemon polls again after a restart. The manifest is unchanged.
- The daemon polls every 60 s on a plain thread, one poll at a time: `spawn_blocking` would hold up shutdown (ADR 0027). Merged PRs aren't polled again. A failed poll keeps the old status and logs at debug.
- A successful `P` sets `pr_status` to `None`; a poll that started before the push is dropped (per-pane generation counter).
- One new key, `Ctrl-B f` ("PR follow-up"): trouble → preview; merged → confirm cleanup; otherwise flash the status.
- The daemon returns structured feedback and the client composes the prompt, as in ADR 0024.
- Cleanup asks GitHub again and refuses unless the PR is merged, the worktree is clean and local `HEAD` is contained in the PR head. `X` stays the way to force it.
## Wire types (protocol 14)
- `PrState { Open, Merged, Closed }`, `PrChecks { None, Pending, Passing, Failing }`
- `PrStatus { state: PrState, checks: PrChecks, changes_requested: bool, approved: bool }`; `PaneInfo.pr_status: Option<PrStatus>`
- `PrTrouble { ChecksFailed, ChangesRequested }`
- `PrFeedback { failures: Vec<CheckFailure>, reviews: Vec<ReviewNote> }`, `CheckFailure { name, url, log: Option<String> }`, `ReviewNote { author, path: Option<String>, line: Option<u32>, body }`
- `ClientMsg::PrFeedback { pane }` → `ServerMsg::PrFeedback { pane, feedback }`; `ClientMsg::CleanUpPr { pane }` → `Notice` or `Error`
## Assumptions
- ⚠ Logs come only from GitHub Actions checks (job id in `detailsUrl`); other CI gets its name and link.
- Limits: 5 failed checks, the last 150 lines / 12 KB of each log; 50 threads, unresolved only.
- The interval is a constant, not a config key.
- A pane in trouble leaves the attention queue while its agent is working or has exited. It sorts after waiting agents.
## Touches
- `octo-protocol`: `messages.rs`, `lib.rs` · `octo-core`: `pr.rs`, `engine.rs`, `pane.rs` · `octo-server`: `lib.rs`, `connection.rs`, `notify.rs`
- `octo-tui`: `app.rs`, `view.rs`, `review.rs` · `octo`: `main.rs` · docs
## Risks
- Logs and comments are untrusted. A raw `ESC[201~` would end the paste and let the rest act as typed keys, so control characters must be stripped before both preview and paste.
- Someone's text can still try to instruct the agent: the preview shows all of it, with authors, and the prompt labels it as quoted data.
- After a restart, a PR that is still failing notifies once more.
- Fine-grained tokens without checks access may make the query fail; the status then stays unknown.
