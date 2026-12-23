//! What the person reads while Work shows no picture: which side it fails on and what helps.

use nightjar_core::work_picture::NoPicture;
use nightjar_desktop_config::strings::en;
use nightjar_desktop_ui::ui::work::NO_WINDOW_OPEN;

const REFUSED: &str = en(
    "The PC can’t show Work right now. Nightjar keeps trying. If no picture comes, restart the workstation.",
);
const USELESS_ANSWER: &str = en(
    "Nightjar can’t use the PC’s answer, so Work shows no picture. It keeps trying. If none comes, update Nightjar and the PC’s streaming app.",
);
const NOT_SHOWN: &str = en(
    "The PC sends the picture of Work, but this device can’t show it. Update Nightjar or install it again. Its log says why.",
);
const NONE_CAME: &str = en(
    "Work is connected, but no picture has come from the PC yet. Nightjar keeps waiting. If none comes, disconnect and connect again.",
);

pub const WINDOW_KEEPS_FAILING: &str =
    en("The PC can’t show one of your windows right now. Nightjar keeps trying.");

pub fn words(why: NoPicture) -> &'static str {
    match why {
        NoPicture::Refused => REFUSED,
        NoPicture::UselessAnswer => USELESS_ANSWER,
        NoPicture::NotShown => NOT_SHOWN,
        NoPicture::NoneCame => NONE_CAME,
    }
}

/// Whether `notice` is one of these and goes away once a picture shows.
pub fn is_note(notice: &str) -> bool {
    [
        NO_WINDOW_OPEN,
        WINDOW_KEEPS_FAILING,
        REFUSED,
        USELESS_ANSWER,
        NOT_SHOWN,
        NONE_CAME,
    ]
    .contains(&notice)
}
