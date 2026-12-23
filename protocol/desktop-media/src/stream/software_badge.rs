//! That a stream is decoded in software (`Notice::DecoderFallback`), said in two ways: for the
//! rest of the stream in the Control Center ("SW decode") and the statistics ("SW"), and for a few
//! seconds in a badge on the picture (`nightjar_desktop_ui::ui::stream_hud::sw_decode_badge`).
//! The badge shows whatever **Hide connection warnings** says, which is on by default: no stream
//! falls back without a word. The overlay asks only for the badge on show, so once it is gone
//! nothing is drawn over the picture for its sake.

use super::*;

/// How long the badge stays: long enough to read its sentence in every language.
const SHOWN: Duration = Duration::from_secs(8);

#[derive(Debug, Default)]
pub(super) struct SoftwareDecoding {
    /// Why the stream is decoded in software, in the words of the latest notice.
    notice: Option<String>,
    /// When the badge goes; None while there is none.
    badge_until: Option<Instant>,
}

impl SoftwareDecoding {
    /// Decoding fell back to software `now`, whether for the first time or again: the badge comes
    /// up for its whole time. Returns the toast that says so too, unless `warnings_hidden`.
    pub(super) fn began(
        &mut self,
        notice: String,
        warnings_hidden: bool,
        now: Instant,
    ) -> Option<String> {
        self.badge_until = Some(now + SHOWN);
        self.notice = Some(notice.clone());
        (!warnings_hidden).then_some(notice)
    }

    /// Takes the badge down once its time is over. True when it went just now, so the picture has
    /// to be drawn once more without it.
    fn take_down(&mut self, now: Instant) -> bool {
        self.badge_until.take_if(|until| now >= *until).is_some()
    }

    /// What the badge says while it is up.
    fn badge(&self) -> Option<&str> {
        self.badge_until.and(self.notice.as_deref())
    }

    pub(super) fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }
}

impl Streaming {
    /// Why the stream is decoded in software, for as long as it runs: for the statistics and the
    /// Control Center. What is drawn over the picture goes by `software_badge`.
    pub fn decoder_fallback_notice(&self) -> Option<&str> {
        self.software_decoding.notice()
    }

    /// What the badge on the picture says, while it is up.
    pub fn software_badge(&self) -> Option<&str> {
        self.software_decoding.badge()
    }

    /// Once a pass of the stream's loop: takes the badge down when it is due, over a still
    /// picture too.
    pub fn follow_software_badge(&mut self) {
        if self.software_decoding.take_down(Instant::now()) {
            self.needs_redraw = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHY: &str = "Now decoding in software.";

    fn began(now: Instant) -> SoftwareDecoding {
        let mut decoding = SoftwareDecoding::default();
        decoding.began(WHY.into(), false, now);
        decoding
    }

    #[test]
    fn the_badge_shows_for_its_time_and_goes_once() {
        let start = Instant::now();
        let mut decoding = began(start);
        assert_eq!(decoding.badge(), Some(WHY));
        let last = start + SHOWN - Duration::from_millis(1);
        assert!(!decoding.take_down(last));
        assert_eq!(decoding.badge(), Some(WHY), "until its time is over");
        assert!(decoding.take_down(start + SHOWN), "redrawn without");
        assert_eq!(decoding.badge(), None);
        assert!(
            !decoding.take_down(start + SHOWN * 2),
            "one redraw, not one for every pass"
        );
    }

    #[test]
    fn the_statistics_say_it_for_the_rest_of_the_stream() {
        let start = Instant::now();
        let mut decoding = began(start);
        decoding.take_down(start + SHOWN);
        assert_eq!(decoding.notice(), Some(WHY));
        assert_eq!(SoftwareDecoding::default().notice(), None);
    }

    /// The setting is on by default: with it a fallback would pass without a word.
    #[test]
    fn the_badge_shows_with_warnings_hidden_too() {
        let start = Instant::now();
        let mut decoding = SoftwareDecoding::default();
        assert_eq!(decoding.began(WHY.into(), true, start), None, "no toast");
        assert_eq!(decoding.badge(), Some(WHY));
        assert!(!decoding.take_down(start + SHOWN / 2), "as long as ever");
        assert!(decoding.take_down(start + SHOWN));
        let toast = decoding.began(WHY.into(), false, start);
        assert_eq!(toast.as_deref(), Some(WHY));
    }

    #[test]
    fn a_later_fallback_brings_the_badge_back_for_its_whole_time() {
        let start = Instant::now();
        let mut decoding = began(start);
        decoding.take_down(start + SHOWN);
        let later = start + Duration::from_secs(600);
        decoding.began("Again.".into(), true, later);
        assert_eq!(decoding.badge(), Some("Again."));
        // Still up when the next one comes: that one's time counts.
        let next = later + SHOWN / 2;
        decoding.began(WHY.into(), true, next);
        assert!(!decoding.take_down(later + SHOWN));
        assert!(decoding.take_down(next + SHOWN));
    }
}
