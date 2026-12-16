Status: done 2026-12-16
# Close (delete) an agent from the phone view
**Goal:** let a paired phone that may reply close an agent, the same as the TUI's `ClientMsg::Close`. No protocol change.
**ADR:** amends [0061](../../decisions/0061-phone-stop.md) and [0063](../../decisions/0063-phone-agent-view.md)

## Decisions
- New route `POST /api/panes/<id>/close` rather than a reply key, because closing isn't a reply and a separate route keeps the status codes clear.
- Same gates as reply and spawn: `gates.reply`, a device that isn't read-only, and the `X-Octo-Reply` header. Replies off gives 404; otherwise a failed gate gives 403.
- Calls `Engine::close(pane)`, which kills the pane, removes it and cleans up its worktree. A worktree with changes is kept, and `close` returns a notice saying so.
- Responses: 204 when it's closed; 200 with the notice text when the worktree was kept; 404 for an unknown pane; 422 for any other error.
- The button goes only in the agent view, in red, and needs two taps like Stop: the first tap shows "Delete agent? Tap again" for 3 seconds. After a delete the view closes.

## Assumptions
- ⚠ "Delete" means close. A worktree that has changes is never removed, as in the TUI.
- Shell panes can be closed too, since closing one does no harm.
- There's no button on the cards in the list, so a stray tap while scrolling can't delete an agent.

## Touches
- `crates/octo-server/src/web.rs` (modify), `crates/octo-server/src/web/index.html` (modify)
- `docs/decisions/0066-phone-close-agent.md` (new)

## Risks
- `Engine::close` runs git worktree cleanup synchronously inside the async handler. `spawn_agent` does the same already, so I'm accepting it.
- The page's JS isn't run by tests, and nobody will try it on a real phone.
