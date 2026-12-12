# ADR 0030: Type replies and names where they apply

Status: Accepted
Date: 2026-12-12
Amends: [ADR 0029](0029-overview-reply.md), [ADR 0017](0017-agent-rename-and-sidebar-order.md)

## Context

Overview replies and renames were typed in the status line, far from the card or
name they change.

## Options considered

- Reply inside the selected card (chosen), in a box under it, or in a dialog with a
  larger preview. The box covers the next card; the dialog hides the other agents.
- Rename in place (chosen), in a popup beside the item, or in a centered dialog.

## Decision

- The reply takes the last two rows of its card: a rule, then the input, or the
  keys at a permission prompt.
- An agent is renamed in its sidebar entry, a workspace in its bar entry.
- When there is nowhere to type (the overview's list, a hidden or narrow sidebar,
  no bar), a centered dialog does it.
- The status line only lists the keys. Comments and PR titles are still typed there.

No protocol, config or dependency change.

## Consequences

- The reply hides two rows of the card's preview.
- A long reply or name scrolls; only its end shows.
