//! The buttons of a push notification: one single-use token per button, kept
//! in memory only. The buttons of one push form a group, and using any of them
//! spends them all.

use std::io;

use octo_protocol::PaneId;

use super::devices::random_hex;
use super::token_ok;

/// How long the buttons of a push work.
const TTL_MS: u64 = 30 * 60 * 1000;
/// How many pushes can have working buttons at once; the oldest is dropped.
const MAX_GROUPS: usize = 32;
/// The random bytes in a token.
const TOKEN_BYTES: usize = 16;

/// What a button does to its pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// Answers a prompt with a key.
    Key(u8),
    /// Chooses option `n` of the menu with id `menu`.
    Choose { menu: String, n: u8 },
    /// Stops the turn the agent is working on.
    Stop,
}

#[derive(Debug)]
struct Group {
    pane: PaneId,
    /// The `state_since` of the wait the buttons answer.
    since: u64,
    expires_ms: u64,
    buttons: Vec<(String, Act)>,
}

/// The buttons that still work, oldest push first.
#[derive(Debug, Default)]
pub(crate) struct Actions {
    groups: Vec<Group>,
}

impl Actions {
    /// Makes a group of buttons for `pane` and returns each label with its token.
    pub(crate) fn mint(
        &mut self,
        pane: PaneId,
        since: u64,
        acts: Vec<(String, Act)>,
        now_ms: u64,
    ) -> io::Result<Vec<(String, String)>> {
        self.prune(now_ms);
        if acts.is_empty() {
            return Ok(Vec::new());
        }
        let mut buttons = Vec::with_capacity(acts.len());
        let mut minted = Vec::with_capacity(acts.len());
        for (label, act) in acts {
            let token = random_hex(TOKEN_BYTES)?;
            minted.push((label, token.clone()));
            buttons.push((token, act));
        }
        if self.groups.len() >= MAX_GROUPS {
            self.groups.remove(0);
        }
        self.groups.push(Group {
            pane,
            since,
            expires_ms: now_ms.saturating_add(TTL_MS),
            buttons,
        });
        Ok(minted)
    }

    /// What the button holding `token` does, if it still works. Its whole
    /// group is removed.
    pub(crate) fn take(&mut self, token: &str, now_ms: u64) -> Option<(PaneId, u64, Act)> {
        self.prune(now_ms);
        let (group, button) = self.groups.iter().enumerate().find_map(|(i, group)| {
            let at = group.buttons.iter().position(|(t, _)| token_ok(token, t))?;
            Some((i, at))
        })?;
        let mut group = self.groups.remove(group);
        let (_, act) = group.buttons.swap_remove(button);
        Some((group.pane, group.since, act))
    }

    /// Voids every button.
    pub(crate) fn clear(&mut self) {
        self.groups.clear();
    }

    fn prune(&mut self, now_ms: u64) {
        self.groups.retain(|group| now_ms < group.expires_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mint(actions: &mut Actions, pane: u32, now_ms: u64) -> Vec<String> {
        let acts = vec![
            ("Allow".to_owned(), Act::Key(b'1')),
            ("Deny".to_owned(), Act::Key(0x1b)),
        ];
        let minted = actions.mint(PaneId(pane), 7, acts, now_ms).unwrap();
        minted.into_iter().map(|(_, token)| token).collect()
    }

    #[test]
    fn one_use_consumes_siblings() {
        let mut actions = Actions::default();
        let tokens = mint(&mut actions, 1, 0);
        let other = mint(&mut actions, 2, 0);
        assert_eq!(
            actions.take(&tokens[1], 1),
            Some((PaneId(1), 7, Act::Key(0x1b)))
        );
        assert_eq!(actions.take(&tokens[1], 1), None);
        assert_eq!(actions.take(&tokens[0], 1), None);
        assert!(actions.take(&other[0], 1).is_some());
    }

    #[test]
    fn expired_is_none() {
        let mut actions = Actions::default();
        let tokens = mint(&mut actions, 1, 0);
        assert_eq!(actions.take(&tokens[0], TTL_MS), None);
        assert!(actions.groups.is_empty());
    }

    #[test]
    fn cap_drops_oldest() {
        let mut actions = Actions::default();
        let first = mint(&mut actions, 0, 0);
        let second = mint(&mut actions, 1, 0);
        for pane in 2..=MAX_GROUPS as u32 {
            mint(&mut actions, pane, 0);
        }
        assert_eq!(actions.groups.len(), MAX_GROUPS);
        assert_eq!(actions.take(&first[0], 1), None);
        assert!(actions.take(&second[0], 1).is_some());
    }

    #[test]
    fn wrong_token_is_none() {
        let mut actions = Actions::default();
        let tokens = mint(&mut actions, 1, 0);
        assert_eq!(actions.take("", 1), None);
        assert_eq!(actions.take(&"z".repeat(32), 1), None);
        assert!(actions.take(&tokens[0], 1).is_some());
        actions.clear();
        assert!(actions.groups.is_empty());
    }
}
