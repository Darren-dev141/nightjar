//! The order covers load in: the ones the launcher asked for last come first.

use std::collections::{BTreeMap, VecDeque};

/// Covers waiting to load. Scrolling through a long library asks for every cover it passes, and
/// loaded in that order the ones on screen came last. The covers of the newest frame load first,
/// in the order that frame asked for them; the ones scrolled past follow.
#[derive(Debug)]
pub struct CoverQueue<T> {
    frames: BTreeMap<u64, VecDeque<T>>,
}

impl<T> Default for CoverQueue<T> {
    fn default() -> Self {
        Self {
            frames: BTreeMap::new(),
        }
    }
}

impl<T> CoverQueue<T> {
    /// Adds what the launcher asked for in its frame number `frame`.
    pub fn push(&mut self, frame: u64, cover: T) {
        self.frames.entry(frame).or_default().push_back(cover);
    }

    pub fn pop(&mut self) -> Option<T> {
        let mut newest = self.frames.last_entry()?;
        let cover = newest.get_mut().pop_front();
        if newest.get().is_empty() {
            newest.remove();
        }
        cover
    }

    pub fn len(&self) -> usize {
        self.frames.values().map(VecDeque::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_on_screen_load_before_the_ones_scrolled_past() {
        // A fast scroll through 3,000 games, 30 new covers a frame.
        let mut queue = CoverQueue::default();
        for cover in 0..3000_u64 {
            queue.push(cover / 30, cover);
        }
        assert_eq!(queue.len(), 3000);
        let loaded: Vec<u64> = std::iter::from_fn(|| queue.pop()).collect();
        assert!(loaded[..30].iter().copied().eq(2970..3000));
        assert!(loaded[30..60].iter().copied().eq(2940..2970));
        assert_eq!(loaded.len(), 3000);
        assert!(queue.is_empty());
    }

    #[test]
    fn a_library_on_one_screen_loads_in_its_order() {
        let mut queue = CoverQueue::default();
        for cover in 0..20 {
            queue.push(7, cover);
        }
        assert!(std::iter::from_fn(|| queue.pop()).eq(0..20));
    }
}
