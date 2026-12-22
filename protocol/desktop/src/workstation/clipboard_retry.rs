//! When to try the device's clipboard again after another program had it open.

use std::time::{Duration, Instant};

/// The wait before each new try. After the last one the copy is given up.
const WAITS: [Duration; 4] = [
    Duration::from_millis(50),
    Duration::from_millis(200),
    Duration::from_millis(800),
    Duration::from_millis(2000),
];

/// The tries one copy has had so far.
#[derive(Default)]
pub(super) struct ClipboardRetry {
    refused: usize,
    due: Option<Instant>,
}

impl ClipboardRetry {
    pub(super) fn due(&self, now: Instant) -> bool {
        self.due.is_none_or(|due| now >= due)
    }

    /// True when a refusal of the next try is final.
    pub(super) fn last(&self) -> bool {
        self.refused >= WAITS.len()
    }

    /// Notes a refused try. False when there is none left.
    pub(super) fn refused(&mut self, now: Instant) -> bool {
        let wait = WAITS.get(self.refused);
        self.refused += 1;
        self.due = wait.map(|wait| now + *wait);
        wait.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_copy_gets_a_few_later_tries_and_then_none() {
        let mut retry = ClipboardRetry::default();
        let mut now = Instant::now();
        for wait in WAITS {
            assert!(retry.due(now) && !retry.last());
            assert!(retry.refused(now));
            assert!(!retry.due(now + wait - Duration::from_millis(1)));
            now += wait;
        }
        assert!(retry.due(now) && retry.last());
        assert!(!retry.refused(now));
    }
}
