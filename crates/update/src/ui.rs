//! The update dialog (feature `egui`). One small window that follows [`Updater::status`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::state::Outcome;
use crate::text::{Texts, fill, texts};
use crate::updater::{Disabled, Failure, Status, Updater};

/// What the app must do after the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    None,
    /// The helper is running: close the app now, without asking anything.
    CloseForInstall,
}

/// How long a resumed mandatory update waits before it installs itself.
const AUTO_INSTALL_SECS: u64 = 10;

/// Call every frame. `lang`: the interface language code. `idle`: nothing unsaved and no
/// running job, so the app may close for the installation.
pub fn show(ctx: &egui::Context, updater: &mut Updater, lang: &str, idle: bool) -> UiAction {
    if !updater.ui.hooked {
        updater.ui.hooked = true;
        let c = ctx.clone();
        updater.set_repaint(Arc::new(move || c.request_repaint()));
        // The first frame is up: a helper waiting for this version may stop waiting.
        updater.confirm_ready();
    }
    updater.tick();
    if let Some(d) = updater.next_wakeup() {
        ctx.request_repaint_after(d.max(Duration::from_millis(50)));
    }
    let status = updater.status();
    let mut action = UiAction::None;
    // A resumed mandatory update installs itself once the app is idle.
    if let Status::Ready { auto: true, .. } = &status {
        if idle {
            let at = *updater.ui.auto_at.get_or_insert_with(|| Instant::now() + Duration::from_secs(AUTO_INSTALL_SECS));
            if Instant::now() >= at {
                updater.ui.auto_at = None;
                if updater.install() {
                    return UiAction::CloseForInstall;
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        } else {
            updater.ui.auto_at = None;
        }
    }
    if !updater.wants_dialog() {
        return action;
    }
    if matches!(status, Status::Checking | Status::Downloading { .. } | Status::Verifying(_) | Status::Installing) {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    let t = texts(lang);
    let app = updater.app_name().to_owned();
    let mut open = true;
    egui::Window::new(t.title)
        .id(egui::Id::unique("deskwerk-update-dialog"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_max_width(460.0);
            action = body(ui, updater, &status, t, &app, lang, idle);
        });
    if !open {
        updater.dismiss();
    }
    action
}

/// The UI's own state inside the updater.
#[derive(Debug, Default)]
pub struct UiState {
    hooked: bool,
    auto_at: Option<Instant>,
}

fn body(ui: &mut egui::Ui, u: &mut Updater, status: &Status, t: &Texts, app: &str, lang: &str, idle: bool) -> UiAction {
    let mut action = UiAction::None;
    match status {
        Status::Idle => {}
        Status::Disabled(d) => {
            let s = match d {
                Disabled::NotConfigured | Disabled::BadConfig(_) => t.not_configured,
                Disabled::Unsupported => t.unsupported,
                Disabled::NotInstalled => t.not_installed,
            };
            ui.label(fill(s, &[("app", app)]));
            if ui.button(t.close).clicked() {
                u.dismiss();
            }
        }
        Status::Checking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t.checking);
            });
        }
        Status::UpToDate(v) => {
            ui.label(fill(t.up_to_date, &[("app", app), ("version", &v.to_string())]));
            if ui.button(t.close).clicked() {
                u.dismiss();
            }
        }
        Status::Available(offer) => {
            let version = offer.package.version.to_string();
            ui.label(egui::RichText::new(fill(t.available, &[("app", app), ("version", &version)])).strong());
            ui.label(fill(t.you_have, &[("version", &offer.from.to_string())]));
            if offer.mandatory()
                && let Some(reason) = offer.package.mandatory_reason.pick(lang)
            {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(fill(t.mandatory, &[("reason", reason)])).color(ui.visuals().warn_fg_color));
            }
            notes(ui, t, offer.package.notes.pick(lang));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(t.download_install).clicked() {
                    u.start_download();
                }
                if ui.button(t.later).clicked() {
                    u.dismiss();
                }
            });
        }
        Status::Incompatible { version, min_build, build } => {
            let s = fill(
                t.incompatible,
                &[("app", app), ("version", &version.to_string()), ("min", &min_build.to_string()), ("build", &build.to_string())],
            );
            ui.label(s);
            if ui.button(t.close).clicked() {
                u.dismiss();
            }
        }
        Status::Downloading { offer, .. } => {
            ui.label(fill(t.downloading, &[("app", app), ("version", &offer.package.version.to_string())]));
            if offer.mandatory()
                && let Some(reason) = offer.package.mandatory_reason.pick(lang)
            {
                ui.label(egui::RichText::new(fill(t.mandatory, &[("reason", reason)])).color(ui.visuals().warn_fg_color));
            }
            let done = u.downloaded();
            let total = offer.package.bytes.max(1);
            ui.add(egui::ProgressBar::new(done as f32 / total as f32).show_percentage());
            ui.label(format!("{:.1} / {:.1} MB", done as f64 / 1_048_576.0, total as f64 / 1_048_576.0));
            ui.horizontal(|ui| {
                if !offer.mandatory() && ui.button(t.cancel).clicked() {
                    u.cancel_download();
                }
                if ui.button(t.hide).clicked() {
                    u.dismiss();
                }
            });
        }
        Status::Verifying(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t.verifying);
            });
        }
        Status::Ready { offer, auto } => {
            let version = offer.package.version.to_string();
            ui.label(fill(t.ready, &[("app", app), ("version", &version)]));
            if offer.mandatory()
                && let Some(reason) = offer.package.mandatory_reason.pick(lang)
            {
                ui.label(egui::RichText::new(fill(t.mandatory, &[("reason", reason)])).color(ui.visuals().warn_fg_color));
            }
            if !idle {
                ui.label(egui::RichText::new(t.busy_work).italics());
            } else if *auto && let Some(at) = u.ui.auto_at {
                let left = at.saturating_duration_since(Instant::now()).as_secs() + 1;
                ui.label(fill(t.auto_install, &[("seconds", &left.to_string())]));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(idle, egui::Button::new(t.install_now)).clicked() && u.install() {
                    action = UiAction::CloseForInstall;
                }
                if ui.button(t.later).clicked() {
                    u.ui.auto_at = None;
                    u.dismiss_auto();
                    u.dismiss();
                }
            });
        }
        Status::Installing => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t.installing);
            });
        }
        Status::Finished(r) => {
            let v = r.version.as_str();
            let s = match r.outcome {
                Outcome::Healthy => fill(t.healthy, &[("app", app), ("version", v)]),
                Outcome::RebootRequired => fill(t.reboot, &[("app", app), ("version", v)]),
                Outcome::Cancelled => fill(t.cancelled, &[("version", v)]),
                Outcome::Busy => t.busy_installer.to_owned(),
                Outcome::Refused => fill(t.refused, &[("version", v)]),
                Outcome::InstallFailed => fill(t.install_failed, &[("app", app), ("version", v)]),
                Outcome::LaunchFailed => fill(t.launch_failed, &[("app", app), ("version", v)]),
            };
            ui.label(s);
            if r.outcome != Outcome::Healthy {
                details(ui, t, &r.message, r.msi_log.as_deref().or(r.helper_log.as_deref()));
            }
            if ui.button(t.close).clicked() {
                u.dismiss();
            }
        }
        Status::Failed(f) => {
            let (s, detail) = match f {
                Failure::Network(e) => (t.network, e),
                Failure::Rejected(e) => (t.rejected, e),
                Failure::Download(e) => (t.download_failed, e),
                Failure::Package(e) => (t.package_failed, e),
                Failure::Handoff(e) => (t.handoff_failed, e),
            };
            ui.label(s);
            details(ui, t, detail, None);
            ui.horizontal(|ui| {
                if ui.button(t.retry).clicked() {
                    u.check_now();
                }
                if ui.button(t.close).clicked() {
                    u.dismiss();
                }
            });
        }
    }
    action
}

fn notes(ui: &mut egui::Ui, t: &Texts, text: Option<&str>) {
    let Some(text) = text else { return };
    ui.add_space(6.0);
    ui.label(egui::RichText::new(t.whats_new).strong());
    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
        ui.label(text);
    });
}

fn details(ui: &mut egui::Ui, t: &Texts, message: &str, log: Option<&std::path::Path>) {
    egui::CollapsingHeader::new(t.details).id_salt("deskwerk-update-details").show(ui, |ui| {
        ui.add(egui::Label::new(message).selectable(true));
        if let Some(log) = log {
            ui.add(egui::Label::new(format!("{}: {}", t.log, log.display())).selectable(true));
        }
    });
}
