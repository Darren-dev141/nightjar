//! Saving a backup of this device's settings and PCs, and restoring one: the password, what goes
//! along, and the question before a restore.

use super::*;

/// The shortest password a backup takes. A backup leaves the device, so its password is all there is.
const SHORTEST_PASSWORD: usize = 8;

impl Launcher {
    pub(super) fn draw_backup_dialog(
        &mut self,
        ctx: &egui::Context,
        commands: &mut Vec<Command>,
        dialog: &mut Dialog,
        flow: &mut DialogFlow,
    ) -> bool {
        match dialog {
            Dialog::BackupSave {
                password,
                pairings,
                error,
            } => {
                modal(ctx, "backup-save", |ui| {
                    dialog_width(ui, 460.0);
                    dialog_title(ui, tr("Save a backup"));
                    ui.label(
                        RichText::new(tr("It holds this device’s settings, PCs, profiles, shortcuts and controller buttons. Without the password nobody can open it, you neither."))
                            .color(ON_SURFACE_VARIANT),
                    );
                    ui.add_space(space::S);
                    // Shown as it is typed: a slip here would only come out when it is too late.
                    let submitted = password_field(ui, password, false, flow);
                    ui.add_space(space::S);
                    pairings_row(
                        ui,
                        pairings,
                        tr(
                            "Your PCs then need no new PIN. Anyone with the file and the password can play on them until you remove this device on each PC.",
                        ),
                    );
                    if let Some(error) = error {
                        ui.label(RichText::new(error.as_str()).color(ERROR));
                    }
                    dialog_buttons(ui, |ui| {
                        if primary_button(ui, "Save").clicked() || submitted {
                            if password.chars().count() < SHORTEST_PASSWORD {
                                *error =
                                    Some(trf("Use at least {} characters.", &[&SHORTEST_PASSWORD]));
                            } else {
                                commands.push(Command::SaveBackup {
                                    password: std::mem::take(password),
                                    pairings: *pairings,
                                });
                                flow.close = true;
                            }
                        }
                        if quiet_button(ui, "Cancel").clicked() {
                            flow.close = true;
                        }
                    });
                });
            }
            Dialog::BackupOpen { password, error } => {
                modal(ctx, "backup-open", |ui| {
                    dialog_width(ui, 460.0);
                    dialog_title(ui, tr("Restore a backup"));
                    ui.label(
                        RichText::new(tr("Enter the password it was saved with."))
                            .color(ON_SURFACE_VARIANT),
                    );
                    ui.add_space(space::S);
                    let submitted = password_field(ui, password, true, flow);
                    if let Some(error) = error {
                        ui.label(RichText::new(error.as_str()).color(ERROR));
                    }
                    dialog_buttons(ui, |ui| {
                        let ready = !password.is_empty();
                        let go = ui
                            .add_enabled_ui(ready, |ui| primary_button(ui, "Continue"))
                            .inner;
                        if (go.clicked() || submitted) && ready {
                            commands.push(Command::OpenBackup {
                                password: std::mem::take(password),
                            });
                            flow.close = true;
                        }
                        if quiet_button(ui, "Cancel").clicked() {
                            flow.close = true;
                        }
                    });
                });
            }
            Dialog::BackupReview {
                pcs,
                assistants,
                has_pairings,
                pairings,
            } => {
                modal(ctx, "backup-review", |ui| {
                    dialog_width(ui, 460.0);
                    dialog_title(ui, tr("Restore this backup?"));
                    ui.label(
                        RichText::new(tr("It replaces this device’s settings, PCs, profiles, shortcuts and controller buttons. Nightjar closes, and has them when you open it again."))
                            .color(ON_SURFACE_VARIANT),
                    );
                    ui.add_space(space::S);
                    ui.label(
                        RichText::new(tr("Restore only a backup you saved yourself."))
                            .color(ON_SURFACE_VARIANT),
                    );
                    ui.add_space(space::S);
                    ui.label(
                        RichText::new(trf("PCs in the backup: {}", &[&*pcs])).color(ON_SURFACE),
                    );
                    if *assistants {
                        ui.add_space(space::S);
                        ui.label(
                            RichText::new(tr("Access for AI assistants comes back off."))
                                .color(ON_SURFACE),
                        );
                    }
                    if *has_pairings {
                        ui.add_space(space::S);
                        pairings_row(
                            ui,
                            pairings,
                            tr(
                                "Leave this off if the other device stays in use. Your PCs could not tell the two apart.",
                            ),
                        );
                    }
                    dialog_buttons(ui, |ui| {
                        if primary_button(ui, "Restore and close").clicked() {
                            commands.push(Command::RestoreBackup {
                                pairings: *has_pairings && *pairings,
                            });
                            flow.close = true;
                        }
                        // Focus starts on Cancel: this replaces what is here.
                        let cancel = quiet_button(ui, "Cancel");
                        if flow.focus_first {
                            cancel.request_focus();
                            flow.focused = true;
                        }
                        if cancel.clicked() {
                            flow.close = true;
                        }
                    });
                });
            }
            _ => return false,
        }
        true
    }
}

/// The password's field, with keys on screen for a controller. True when Enter sent it.
fn password_field(ui: &mut Ui, password: &mut String, masked: bool, flow: &mut DialogFlow) -> bool {
    let edit = dialog_field(
        ui,
        egui::TextEdit::singleline(password)
            .password(masked)
            .hint_text(hint(tr("Backup password"), regular(text::BODY))),
    )
    .accessible_name(tr("Backup password"));
    if flow.keys_on_screen {
        pad_field(ui, &edit);
        ui.add_space(space::S);
        let first = text_pad(ui, password, None);
        if flow.focus_first {
            first.request_focus();
            flow.focused = true;
        }
    } else if flow.focus_first {
        edit.request_focus();
        flow.focused = true;
    }
    edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

fn pairings_row(ui: &mut Ui, pairings: &mut bool, note: &str) {
    ui.horizontal(|ui| {
        toggle(ui, pairings).accessible_name(tr("Include the pairings"));
        ui.label(RichText::new(tr("Include the pairings")).color(ON_SURFACE));
    });
    ui.label(
        RichText::new(note)
            .font(regular(text::CAPTION))
            .color(ON_SURFACE_VARIANT),
    );
}
