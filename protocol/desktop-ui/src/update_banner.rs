//! Pure egui update availability / download progress banner, decoupled from HTTP and
//! `self_update` OS installers.

use crate::strings::trf;
use crate::ui::safe_area;

/// The banner's space left and right of its words.
const PAD_X: i8 = 16;

/// Everything the banner needs to draw on one frame.
#[derive(Clone, Debug)]
pub struct UpdateBannerState {
    pub version: String,
    pub url: String,
    pub progress: Option<(u64, u64)>,
    pub failure_text: Option<String>,
    pub can_install: bool,
    /// Whether this device has a browser for the release's page: an Apple TV has none.
    pub opens_page: bool,
    pub held: bool,
}

/// What the user clicked on the update banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateBannerAction {
    UpdateNow,
    Cancel,
    OpenDownloadPage(String),
    Close,
    SkipVersion,
}

/// Where the banner stands from the bottom-right corner, and how wide its words may run: clear of a
/// phone's home indicator and tab bar and of a TV's overscan, and no wider than an upright phone.
fn place(ctx: &egui::Context) -> (egui::Vec2, f32) {
    const MARGIN: f32 = 24.0;
    let (screen, safe) = (ctx.content_rect(), safe_area::safe_area(ctx));
    let bar = if safe_area::uses_bottom_tab_bar(ctx, screen) {
        crate::ui::BOTTOM_TAB_BAR_ROOM
    } else {
        0.0
    };
    let room = screen.width() - safe.left - safe.right - 2.0 * MARGIN - 2.0 * f32::from(PAD_X);
    (
        -egui::vec2(safe.right + MARGIN, safe.bottom + bar + MARGIN),
        room.clamp(1.0, 360.0),
    )
}

/// Draws the update banner over the bottom-right corner of the launcher, returning any clicked action.
pub fn show(ctx: &egui::Context, state: &UpdateBannerState) -> Option<UpdateBannerAction> {
    let mut action = None;
    let (offset, width) = place(ctx);
    egui::Area::new(egui::Id::unique("update-notice"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_BOTTOM, offset)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(*crate::theme::SURFACE_HIGHEST)
                .corner_radius(egui::CornerRadius::same(14))
                .inner_margin(egui::Margin::symmetric(PAD_X, 12))
                .show(ui, |ui| {
                    ui.set_max_width(width);
                    if let Some((received, size)) = state.progress {
                        ui.label(trf("Downloading Nightjar {}", &[&state.version]));
                        ui.add(
                            egui::ProgressBar::new(received as f32 / size.max(1) as f32)
                                .desired_width(width.min(280.0))
                                .show_percentage(),
                        );
                        if crate::ui::quiet_button(ui, "Cancel").clicked() {
                            action = Some(UpdateBannerAction::Cancel);
                        }
                        return;
                    }
                    ui.label(trf("Nightjar {} is available.", &[&state.version]));
                    ui.weak(trf("You’re using version {}.", &[&crate::VERSION]));
                    if let Some(failure) = &state.failure_text {
                        ui.colored_label(ui.visuals().error_fg_color, failure);
                    }
                    // Neither on an Apple TV, and no empty line for them.
                    if state.can_install || state.opens_page {
                        ui.horizontal_wrapped(|ui| {
                            if state.can_install
                                && ui
                                    .add_enabled_ui(!state.held, |ui| {
                                        crate::ui::primary_button(ui, "Update now")
                                    })
                                    .inner
                                    .clicked()
                            {
                                action = Some(UpdateBannerAction::UpdateNow);
                            }
                            if state.opens_page
                                && crate::ui::quiet_button(ui, "Open download page").clicked()
                            {
                                action =
                                    Some(UpdateBannerAction::OpenDownloadPage(state.url.clone()));
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        if crate::ui::quiet_button(ui, "Not now").clicked() {
                            action = Some(UpdateBannerAction::Close);
                        }
                        if crate::ui::quiet_button(ui, "Skip this version").clicked() {
                            action = Some(UpdateBannerAction::SkipVersion);
                        }
                    });
                });
        });
    action
}
