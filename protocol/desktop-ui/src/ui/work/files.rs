//! Work Files sub-view: file clipboard offers, shared folders, selected drive mounts, and active
//! or resumable file transfers with explicit consent, resume, cancel, and integrity verification.

use egui::{Id, Label, RichText, Ui, vec2};

use crate::strings::tr;
use crate::theme::{
    ERROR, MOON, OK, ON_MOON, ON_SURFACE, ON_SURFACE_VARIANT, SURFACE_HIGH, WARN, regular,
    semibold, space, text,
};
use crate::ui::Icon;
use crate::ui::widgets::Tone;

use super::model::{TransferDirection, TransferStatus, WorkHostState, WorkIntent};
use super::{badge, grant_locked_banner, section_heading, work_button, work_card};

pub fn show(ui: &mut Ui, work: &WorkHostState, tv: bool, intents: &mut Vec<WorkIntent>) {
    show_offers_card(ui, work, tv, intents);
    ui.add_space(space::M);
    show_shared_folders_card(ui, work, tv, intents);
    ui.add_space(space::M);
    show_drive_mounts_card(ui, work, tv, intents);
    ui.add_space(space::M);
    show_transfers_card(ui, work, tv, intents);
}

fn show_offers_card(ui: &mut Ui, work: &WorkHostState, tv: bool, intents: &mut Vec<WorkIntent>) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("File offers"),
            Some(tr(
                "Files copied or dragged in the workstation require fresh consent per entry before transfer.",
            )),
        );
        ui.add_space(space::S);

        if !work.grants.can_files_read() && !work.grants.can_files_write() {
            grant_locked_banner(
                ui,
                tr("File sharing requires Files read or Files write grants on the PC."),
            );
            return;
        }

        if work.file_offers.is_empty() {
            ui.label(
                RichText::new(tr("No pending file offers."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }

        for (idx, offer) in work.file_offers.iter().enumerate() {
            if idx > 0 {
                ui.add_space(space::S);
                ui.separator();
                ui.add_space(space::S);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                ui.label(
                    RichText::new(&offer.name)
                        .font(semibold(text::LABEL))
                        .color(*ON_SURFACE),
                );
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        format_bytes(offer.size_bytes),
                        offer.source_label
                    ))
                    .font(regular(text::CAPTION))
                    .color(*ON_SURFACE_VARIANT),
                );
                if offer.accepted {
                    badge(ui, tr("Accepted"), *OK, *ON_MOON);
                } else {
                    let accept = work_button(
                        ui,
                        Id::unique(("work-files-accept-offer", offer.offer_id)),
                        Some(Icon::Download),
                        tr("Accept"),
                        Tone::Primary,
                        work.grants.can_files_read(),
                        tv,
                    );
                    if accept.clicked() && work.grants.can_files_read() {
                        intents.push(WorkIntent::AcceptFileOffer {
                            offer_id: offer.offer_id,
                        });
                    }
                    let decline = work_button(
                        ui,
                        Id::unique(("work-files-decline-offer", offer.offer_id)),
                        Some(Icon::Close),
                        tr("Decline"),
                        Tone::Quiet,
                        true,
                        tv,
                    );
                    if decline.clicked() {
                        intents.push(WorkIntent::DeclineFileOffer {
                            offer_id: offer.offer_id,
                        });
                    }
                }
            });
        }
    });
}

fn show_shared_folders_card(
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Shared folders"),
            Some(tr("Browse folders explicitly shared with this device.")),
        );
        ui.add_space(space::S);

        if work.shared_folders.is_empty() {
            ui.label(
                RichText::new(tr("No shared folders configured for this device."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }

        let can_read = work.grants.can_files_read();
        for (idx, folder) in work.shared_folders.iter().enumerate() {
            if idx > 0 {
                ui.add_space(space::XS);
                ui.separator();
                ui.add_space(space::XS);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                ui.label(
                    RichText::new(&folder.name)
                        .font(semibold(text::LABEL))
                        .color(*ON_SURFACE),
                );
                badge(
                    ui,
                    if folder.read_only {
                        tr("Read-only")
                    } else {
                        tr("Read & write")
                    },
                    *SURFACE_HIGH,
                    *ON_SURFACE_VARIANT,
                );
                if folder.mounted {
                    badge(ui, tr("Mounted"), *OK, *ON_MOON);
                }
                let browse = work_button(
                    ui,
                    Id::unique(("work-files-browse-folder", folder.id.as_str())),
                    Some(Icon::Folder),
                    tr("Browse"),
                    Tone::Quiet,
                    can_read,
                    tv,
                );
                if browse.clicked() && can_read {
                    intents.push(WorkIntent::BrowseSharedFolder {
                        folder_id: folder.id.clone(),
                    });
                }
            });
        }
    });
}

fn show_drive_mounts_card(
    ui: &mut Ui,
    work: &WorkHostState,
    tv: bool,
    intents: &mut Vec<WorkIntent>,
) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Selected drive mounts"),
            Some(tr(
                "Mount only explicitly selected local drives into the workstation. Never resumes into another device’s share after handoff.",
            )),
        );
        ui.add_space(space::S);

        let can_mount = work.grants.can_mount();
        if !can_mount {
            grant_locked_banner(ui, tr("Drive mounts require the Mounts grant on the PC."));
            if work.drive_mounts.is_empty() {
                return;
            }
            ui.add_space(space::S);
        }

        if work.drive_mounts.is_empty() {
            ui.label(
                RichText::new(tr("No local drives selected for mounting."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }

        for (idx, mount) in work.drive_mounts.iter().enumerate() {
            if idx > 0 {
                ui.add_space(space::XS);
                ui.separator();
                ui.add_space(space::XS);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                ui.label(
                    RichText::new(&mount.label)
                        .font(semibold(text::LABEL))
                        .color(*ON_SURFACE),
                );
                if mount.read_only {
                    badge(ui, tr("Read-only"), *SURFACE_HIGH, *ON_SURFACE_VARIANT);
                }
                if mount.mounted {
                    badge(ui, tr("Mounted"), *OK, *ON_MOON);
                }
                let btn = work_button(
                    ui,
                    Id::unique(("work-files-toggle-mount", mount.id.as_str())),
                    Some(Icon::Folder),
                    if mount.mounted {
                        tr("Unmount")
                    } else {
                        tr("Mount")
                    },
                    if mount.mounted {
                        Tone::Quiet
                    } else {
                        Tone::Primary
                    },
                    can_mount,
                    tv,
                );
                if btn.clicked() && can_mount {
                    intents.push(WorkIntent::ToggleDriveMount {
                        mount_id: mount.id.clone(),
                        mount: !mount.mounted,
                    });
                }
            });
        }
    });
}

fn show_transfers_card(ui: &mut Ui, work: &WorkHostState, tv: bool, intents: &mut Vec<WorkIntent>) {
    work_card(ui, |ui| {
        section_heading(
            ui,
            tr("Active and resumable transfers"),
            Some(tr(
                "Resuming rechecks access, file identity, destination, and offset. Integrity is verified before finalizing.",
            )),
        );
        ui.add_space(space::S);

        if work.transfers.is_empty() {
            ui.label(
                RichText::new(tr("No active or resumable transfers."))
                    .font(regular(text::LABEL))
                    .color(*ON_SURFACE_VARIANT),
            );
            return;
        }

        for (idx, transfer) in work.transfers.iter().enumerate() {
            if idx > 0 {
                ui.add_space(space::S);
                ui.separator();
                ui.add_space(space::S);
            }
            let dir_label = match transfer.direction {
                TransferDirection::Upload => tr("Upload"),
                TransferDirection::Download => tr("Download"),
            };
            let (status_label, status_bg, status_fg) = match transfer.status {
                TransferStatus::AwaitingConsent => (tr("Awaiting consent"), *WARN, *ON_MOON),
                TransferStatus::InProgress => (tr("In progress"), *MOON, *ON_MOON),
                TransferStatus::PausedResumable => {
                    (tr("Paused · resumable"), *SURFACE_HIGH, *ON_SURFACE)
                }
                TransferStatus::VerifyingIntegrity => (tr("Verifying integrity"), *MOON, *ON_MOON),
                TransferStatus::CompletedVerified => (tr("Completed · verified"), *OK, *ON_MOON),
                TransferStatus::FailedIntegrity => (tr("Integrity failed"), *ERROR, *ON_MOON),
                TransferStatus::Cancelled => (tr("Cancelled"), *SURFACE_HIGH, *ON_SURFACE_VARIANT),
            };

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                ui.label(
                    RichText::new(&transfer.name)
                        .font(semibold(text::CARD_TITLE))
                        .color(*ON_SURFACE),
                );
                badge(ui, dir_label, *SURFACE_HIGH, *ON_SURFACE_VARIANT);
                badge(ui, status_label, status_bg, status_fg);
                if transfer.integrity_verified {
                    badge(ui, tr("Integrity verified"), *OK, *ON_MOON);
                }
            });

            let progress = if transfer.bytes_total == 0 {
                0.0
            } else {
                (transfer.bytes_done as f32 / transfer.bytes_total as f32).clamp(0.0, 1.0)
            };
            ui.add_space(space::XS);
            ui.add(egui::ProgressBar::new(progress).text(format!(
                "{} / {}",
                format_bytes(transfer.bytes_done),
                format_bytes(transfer.bytes_total)
            )));

            if let Some(detail) = transfer.detail.as_deref().filter(|s| !s.is_empty()) {
                ui.add_space(space::XS);
                ui.add(
                    Label::new(
                        RichText::new(detail)
                            .font(regular(text::CAPTION))
                            .color(*ON_SURFACE_VARIANT),
                    )
                    .wrap(),
                );
            }

            let direction_granted = match transfer.direction {
                TransferDirection::Upload => work.grants.can_files_write(),
                TransferDirection::Download => work.grants.can_files_read(),
            };
            let resumable = matches!(
                transfer.status,
                TransferStatus::AwaitingConsent | TransferStatus::PausedResumable
            );
            let cancellable = matches!(
                transfer.status,
                TransferStatus::AwaitingConsent
                    | TransferStatus::InProgress
                    | TransferStatus::PausedResumable
                    | TransferStatus::VerifyingIntegrity
            );

            if resumable || cancellable {
                ui.add_space(space::XS);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(space::S, space::XS);
                    if resumable {
                        let label = if transfer.requires_fresh_consent
                            || transfer.status == TransferStatus::AwaitingConsent
                        {
                            tr("Consent & resume")
                        } else {
                            tr("Resume")
                        };
                        let resume_btn = work_button(
                            ui,
                            Id::unique(("work-files-resume", transfer.transfer_id)),
                            Some(Icon::Play),
                            label,
                            Tone::Primary,
                            direction_granted,
                            tv,
                        );
                        if resume_btn.clicked() && direction_granted {
                            intents.push(WorkIntent::ResumeTransfer {
                                transfer_id: transfer.transfer_id,
                            });
                        }
                    }
                    if cancellable {
                        let cancel_btn = work_button(
                            ui,
                            Id::unique(("work-files-cancel", transfer.transfer_id)),
                            Some(Icon::Close),
                            tr("Cancel"),
                            Tone::Danger,
                            true,
                            tv,
                        );
                        if cancel_btn.clicked() {
                            intents.push(WorkIntent::CancelTransfer {
                                transfer_id: transfer.transfer_id,
                            });
                        }
                    }
                });
            }
        }
    });
}

fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}
