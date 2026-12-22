//! What the tone map of HDR pictures follows, by one rule on every desktop: a picture's own peak
//! (Dolby Vision, HDR10+) before the stream's static one. Windows' draw pass (`direct`), SDL's
//! draw on Linux and macOS (`picture_headroom`) and packed 4:4:4 (`packed444::tone`) use it.

/// SDL's "Chrome" tone map factors for content `peak` nits over `white_nits` on a display with
/// `headroom` (SDL_render_d3d11.c), or None when the content fits.
pub fn tonemap_factors(peak: f32, white_nits: f32, headroom: f32) -> Option<(f32, f32)> {
    let input = peak / white_nits;
    (input.is_finite() && headroom > 0.0 && input > headroom)
        .then(|| (headroom / (input * input), 1.0 / headroom))
}

/// Where the tone map's content peak came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PeakSource {
    DolbyVision,
    Hdr10Plus,
    Measured,
    Static,
    #[cfg(windows)]
    Hlg,
    None,
}

impl PeakSource {
    pub fn describe(self) -> &'static str {
        match self {
            Self::DolbyVision => "the stream's Dolby Vision metadata",
            Self::Hdr10Plus => "the stream's HDR10+ metadata",
            Self::Measured => "the peak measured on the pictures",
            Self::Static => "the stream's static HDR metadata",
            #[cfg(windows)]
            Self::Hlg => "the display's peak (HLG)",
            Self::None => "nothing (no tone mapping)",
        }
    }
}

/// The content peak in nits: Dolby Vision first, then HDR10+, then the measured peak (never
/// above the static one), then the static peak.
pub fn content_peak(
    dolby_vision: Option<f32>,
    hdr10_plus: Option<f32>,
    measured: Option<f32>,
    static_peak: Option<f32>,
) -> (Option<f32>, PeakSource) {
    let usable = |peak: Option<f32>| peak.filter(|p| p.is_finite() && *p > 0.0);
    if let Some(peak) = usable(dolby_vision) {
        return (Some(peak), PeakSource::DolbyVision);
    }
    if let Some(peak) = usable(hdr10_plus) {
        return (Some(peak), PeakSource::Hdr10Plus);
    }
    if let Some(peak) = usable(measured) {
        return (
            Some(usable(static_peak).map_or(peak, |s| peak.min(s))),
            PeakSource::Measured,
        );
    }
    match usable(static_peak) {
        Some(peak) => (Some(peak), PeakSource::Static),
        None => (None, PeakSource::None),
    }
}

/// The peaks a decoded picture's own metadata names, in nits.
// Linux and macOS (unix), and the tests everywhere.
#[cfg(any(unix, test))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dynamic {
    pub dolby_vision: Option<f32>,
    pub hdr10_plus: Option<f32>,
}

/// What SDL's tone map follows in a stream: the current picture's own peaks, and where the last
/// headroom came from, None until a picture had such a peak.
// Linux and macOS (unix): the presenter's state there.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Followed {
    pub peaks: Dynamic,
    pub source: Option<PeakSource>,
}

/// The headroom of a PQ picture's texture, over an SDR white of `white_nits`, that has SDL's draw
/// tone map it as Windows' draw pass does, and what it came from. None leaves the texture to the
/// static metadata, as before the stream had a peak of its own (`followed`). A picture without one
/// after that gets the static peak here, so its texture need not be made again.
// Linux and macOS (unix), and the tests everywhere.
#[cfg(any(unix, test))]
pub fn picture_headroom(
    followed: bool,
    peaks: Dynamic,
    static_peak: Option<f32>,
    white_nits: f32,
) -> Option<(f32, PeakSource)> {
    let (peak, source) = content_peak(peaks.dolby_vision, peaks.hdr10_plus, None, static_peak);
    let own = matches!(source, PeakSource::DolbyVision | PeakSource::Hdr10Plus);
    peak.filter(|_| followed || own)
        .map(|peak| peak / white_nits)
        .filter(|headroom| headroom.is_finite() && *headroom > 0.0)
        .map(|headroom| (headroom, source))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dolby_vision_wins_then_hdr10_plus_then_the_measured_peak_then_the_static_one() {
        assert_eq!(
            content_peak(Some(450.0), Some(600.0), Some(900.0), Some(1000.0)),
            (Some(450.0), PeakSource::DolbyVision)
        );
        assert_eq!(
            content_peak(None, Some(600.0), Some(900.0), Some(1000.0)),
            (Some(600.0), PeakSource::Hdr10Plus)
        );
        assert_eq!(
            content_peak(None, None, Some(900.0), Some(1000.0)),
            (Some(900.0), PeakSource::Measured)
        );
        assert_eq!(
            content_peak(None, None, Some(1500.0), Some(1000.0)),
            (Some(1000.0), PeakSource::Measured),
            "never above the static peak"
        );
        assert_eq!(
            content_peak(None, Some(0.0), None, Some(1000.0)),
            (Some(1000.0), PeakSource::Static),
            "an empty HDR10+ peak is no peak"
        );
        assert_eq!(
            content_peak(Some(f32::NAN), Some(600.0), None, None),
            (Some(600.0), PeakSource::Hdr10Plus),
            "nor an unreadable RPU peak"
        );
        assert_eq!(
            content_peak(None, None, None, None),
            (None, PeakSource::None)
        );
    }

    #[test]
    fn a_picture_in_sdls_draw_is_mapped_as_in_windows_draw_pass() {
        let white = 203.0;
        for (hdr10_plus, static_peak) in [
            (Some(260.0), Some(1000.0)),
            (Some(620.0), Some(1000.0)),
            (Some(4000.0), Some(1000.0)),
            (Some(620.0), None),
        ] {
            for headroom in [1.0, 2.0, 4.9] {
                let peaks = Dynamic {
                    hdr10_plus,
                    ..Default::default()
                };
                let (texture, source) = picture_headroom(false, peaks, static_peak, white).unwrap();
                assert_eq!(source, PeakSource::Hdr10Plus);
                let (peak, _) = content_peak(None, hdr10_plus, None, static_peak);
                let windows = tonemap_factors(peak.unwrap(), white, headroom);
                // SDL's own factors, from the texture's headroom.
                let sdl = tonemap_factors(texture, 1.0, headroom);
                assert_eq!(windows.is_some(), sdl.is_some());
                if let (Some(windows), Some(sdl)) = (windows, sdl) {
                    assert!((windows.0 - sdl.0).abs() <= windows.0 * 1e-6);
                    assert_eq!(windows.1, sdl.1);
                }
            }
        }
    }

    #[test]
    fn static_hdr10_stays_with_sdl_until_a_picture_has_its_own_peak() {
        let none = Dynamic::default();
        assert_eq!(picture_headroom(false, none, Some(1000.0), 200.0), None);
        assert_eq!(
            picture_headroom(true, none, Some(1000.0), 200.0),
            Some((5.0, PeakSource::Static)),
            "a picture that lost its metadata"
        );
        assert_eq!(picture_headroom(true, none, None, 200.0), None);
        let peaks = Dynamic {
            dolby_vision: None,
            hdr10_plus: Some(600.0),
        };
        for white in [0.0, f32::NAN] {
            assert_eq!(picture_headroom(false, peaks, None, white), None);
        }
    }
}
