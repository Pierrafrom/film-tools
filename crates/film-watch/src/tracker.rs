//! The quiet-period bookkeeping of pending entries (spec 003 R4, R5, R8).
//!
//! Pure state: every method takes the current time, so tests drive it
//! with chosen instants instead of sleeping.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Where a pending entry stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Waiting for the quiet period to pass since `since`.
    Waiting { since: Instant },
    /// Left alone until a new event: organize-films already skipped it.
    Parked { at: Instant },
}

/// Events on a parked entry this soon after parking are echoes of the run
/// that parked it (organize-films writing there, events delivered late),
/// not new activity.
const PARK_GRACE: Duration = Duration::from_secs(2);

/// Pending entries and when each one last changed.
#[derive(Debug, Clone)]
pub struct Tracker {
    quiet_period: Duration,
    entries: BTreeMap<String, State>,
}

impl Tracker {
    /// Create an empty tracker with the given quiet period.
    pub fn new(quiet_period: Duration) -> Self {
        Self {
            quiet_period,
            entries: BTreeMap::new(),
        }
    }

    /// Record activity on a pending entry: its quiet period restarts, and a
    /// parked entry is tracked again.
    pub fn touch(&mut self, name: &str, now: Instant) {
        if let Some(State::Parked { at }) = self.entries.get(name)
            && now.saturating_duration_since(*at) < PARK_GRACE
        {
            return;
        }
        self.entries
            .insert(name.to_owned(), State::Waiting { since: now });
    }

    /// Stop tracking an entry (deleted, or renamed by organize-films).
    pub fn forget(&mut self, name: &str) {
        self.entries.remove(name);
    }

    /// Leave an entry alone until its next event.
    pub fn park(&mut self, name: &str, now: Instant) {
        if let Some(state) = self.entries.get_mut(name) {
            *state = State::Parked { at: now };
        }
    }

    /// Return the entries whose quiet period has passed, in name order.
    pub fn due(&self, now: Instant) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(_, state)| match state {
                State::Waiting { since } => {
                    now.saturating_duration_since(*since) >= self.quiet_period
                }
                State::Parked { .. } => false,
            })
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Tell whether an entry is tracked (waiting or parked).
    pub fn is_tracked(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: Duration = Duration::from_secs(120);

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn an_entry_is_due_once_quiet_for_the_whole_period() {
        let start = Instant::now();
        let mut tracker = Tracker::new(QUIET);
        tracker.touch("New.Film.2024", start);
        assert_eq!(tracker.due(after(start, 119)), Vec::<String>::new());
        assert_eq!(tracker.due(after(start, 120)), ["New.Film.2024"]);
    }

    #[test]
    fn new_activity_restarts_the_period() {
        let start = Instant::now();
        let mut tracker = Tracker::new(QUIET);
        tracker.touch("A", start);
        tracker.touch("A", after(start, 100));
        assert_eq!(tracker.due(after(start, 200)), Vec::<String>::new());
        assert_eq!(tracker.due(after(start, 220)), ["A"]);
    }

    #[test]
    fn touching_a_due_entry_waits_another_period() {
        let start = Instant::now();
        let mut tracker = Tracker::new(QUIET);
        tracker.touch("A", start);
        tracker.touch("A", after(start, 120));
        assert_eq!(tracker.due(after(start, 200)), Vec::<String>::new());
        assert_eq!(tracker.due(after(start, 240)), ["A"]);
    }

    #[test]
    fn parked_entries_wait_for_a_new_event() {
        let start = Instant::now();
        let mut tracker = Tracker::new(QUIET);
        tracker.touch("Unparsable name", start);
        tracker.park("Unparsable name", start);
        tracker.touch("Unparsable name", after(start, 1));
        assert_eq!(tracker.due(after(start, 500)), Vec::<String>::new());
        assert_eq!(tracker.due(after(start, 10_000)), Vec::<String>::new());
        assert!(tracker.is_tracked("Unparsable name"));
        tracker.touch("Unparsable name", after(start, 10_000));
        assert_eq!(tracker.due(after(start, 10_120)), ["Unparsable name"]);
    }

    #[test]
    fn forgotten_entries_are_gone() {
        let start = Instant::now();
        let mut tracker = Tracker::new(QUIET);
        tracker.touch("A", start);
        tracker.forget("A");
        assert!(!tracker.is_tracked("A"));
        assert_eq!(tracker.due(after(start, 1_000)), Vec::<String>::new());
    }
}
