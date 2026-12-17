//! Short-lived notifications. Only the model; `view` draws them.

use std::time::{Duration, Instant};

use octo_protocol::PaneId;

/// How many toasts are on screen at most.
const MAX: usize = 3;

/// How long before it expires a toast spends fading out.
const FADE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Waiting,
    Done,
    Failed,
    Warn,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    /// The pane it is about, if any.
    pub pane: Option<PaneId>,
    pub born: Instant,
}

#[derive(Debug, Default)]
pub struct Toasts {
    /// Newest first.
    items: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, t: Toast) {
        if t.pane.is_some() {
            self.items.retain(|old| old.pane != t.pane);
        }
        self.items.insert(0, t);
        self.items.truncate(MAX);
    }

    pub fn expire(&mut self, now: Instant, ttl: Duration) {
        self.items
            .retain(|t| now.saturating_duration_since(t.born) < ttl);
    }

    pub fn remove(&mut self, i: usize) -> Option<Toast> {
        (i < self.items.len()).then(|| self.items.remove(i))
    }

    /// Newest first.
    pub fn iter(&self) -> impl Iterator<Item = &Toast> {
        self.items.iter()
    }

    /// How visible toast `i` is: 1.0, falling to 0.0 over its last [`FADE`].
    pub fn fade(&self, i: usize, now: Instant, ttl: Duration) -> f32 {
        let Some(t) = self.items.get(i) else {
            return 0.0;
        };
        let left = ttl.saturating_sub(now.saturating_duration_since(t.born));
        (left.as_secs_f32() / FADE.as_secs_f32()).min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTL: Duration = Duration::from_secs(4);

    fn toast(text: &str, pane: Option<PaneId>, born: Instant) -> Toast {
        Toast {
            text: text.into(),
            kind: ToastKind::Info,
            pane,
            born,
        }
    }

    fn texts(toasts: &Toasts) -> Vec<&str> {
        toasts.iter().map(|t| t.text.as_str()).collect()
    }

    #[test]
    fn keeps_the_newest_three() {
        let now = Instant::now();
        let mut toasts = Toasts::default();
        for text in ["a", "b", "c", "d"] {
            toasts.push(toast(text, None, now));
        }
        assert_eq!(texts(&toasts), ["d", "c", "b"]);
    }

    #[test]
    fn replaces_the_toast_of_the_same_pane() {
        let now = Instant::now();
        let mut toasts = Toasts::default();
        toasts.push(toast("waiting", Some(PaneId(1)), now));
        toasts.push(toast("info", None, now));
        toasts.push(toast("done", Some(PaneId(1)), now));
        assert_eq!(texts(&toasts), ["done", "info"]);
    }

    #[test]
    fn expires_at_the_ttl() {
        let now = Instant::now();
        let mut toasts = Toasts::default();
        toasts.push(toast("old", None, now));
        toasts.push(toast("new", None, now + Duration::from_secs(1)));
        toasts.expire(now + TTL, TTL);
        assert_eq!(texts(&toasts), ["new"]);
    }

    #[test]
    fn removes_by_index() {
        let mut toasts = Toasts::default();
        toasts.push(toast("a", None, Instant::now()));
        assert!(toasts.remove(1).is_none());
        assert_eq!(toasts.remove(0).map(|t| t.text).as_deref(), Some("a"));
        assert!(toasts.iter().next().is_none());
    }

    #[test]
    fn fades_over_the_last_half_second() {
        let now = Instant::now();
        let mut toasts = Toasts::default();
        toasts.push(toast("a", None, now));
        let at = |ms| toasts.fade(0, now + Duration::from_millis(ms), TTL);
        assert_eq!(at(0), 1.0);
        assert_eq!(at(3500), 1.0);
        assert!((at(3750) - 0.5).abs() < 0.01);
        assert_eq!(at(4000), 0.0);
    }
}
