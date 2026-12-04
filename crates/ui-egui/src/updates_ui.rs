//! Software updates through `deskwerk-update` (crates/update): a signed catalog on Deskwerk's
//! own update server, a full MSI, Windows Installer. The desktop app turns the check at start on;
//! Help › Check for Updates checks now. The web build has no updates.

use crate::WordApp;

pub(crate) struct Runtime {
    #[cfg(not(target_arch = "wasm32"))]
    updater: deskwerk_update::Updater,
    #[cfg(target_arch = "wasm32")]
    pub(crate) manual_window_open: bool,
    #[cfg(target_arch = "wasm32")]
    pub(crate) status_message: Option<String>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            updater: deskwerk_update::Updater::new(env!("CARGO_PKG_VERSION")),
            #[cfg(target_arch = "wasm32")]
            manual_window_open: false,
            #[cfg(target_arch = "wasm32")]
            status_message: None,
        }
    }
}

impl WordApp {
    /// Checks for a newer release 3–12 s after start (the desktop app; tests and the web build
    /// leave it off). Builds without an update configuration never check.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn start_update_checks(&mut self) {
        self.updates_rt.updater.schedule_startup_check();
    }
}

pub(crate) fn check(app: &mut WordApp) {
    #[cfg(not(target_arch = "wasm32"))]
    app.updates_rt.updater.check_now();
    #[cfg(target_arch = "wasm32")]
    {
        app.updates_rt.manual_window_open = true;
        app.updates_rt.status_message = Some(tl!("Update check is not supported in the web browser.").to_string());
    }
}

pub(crate) fn show(app: &mut WordApp, ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        // The app closes for the installation only with nothing unsaved and no job running.
        let idle = !(app.session.dirty || app.save_unconfirmed() || app.printing.busy() || crate::panes::has_comment_drafts(app));
        let lang = crate::i18n::current().code();
        if deskwerk_update::ui::show(ctx, &mut app.updates_rt.updater, lang, idle) == deskwerk_update::ui::UiAction::CloseForInstall {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    #[cfg(target_arch = "wasm32")]
    if app.updates_rt.manual_window_open {
        let mut open = true;
        egui::Window::new(tl!("Check for Updates"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                crate::rtl::root(ui, |ui| {
                    if let Some(msg) = &app.updates_rt.status_message {
                        ui.label(msg);
                    }
                })
            });
        if !open {
            app.updates_rt.manual_window_open = false;
            app.updates_rt.status_message = None;
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use deskwerk_update::{Disabled, Status};

    /// A build without an update configuration never checks; Help › Check for Updates says so.
    #[test]
    fn without_a_configuration_a_check_explains_itself() {
        let mut app = crate::WordApp::new(deskwerk_docs_engine::Session::new(deskwerk_docs_doc::Document::new()), crate::Services::default());
        app.start_update_checks();
        assert!(app.updates_rt.updater.next_wakeup().is_none(), "no check at start");
        assert!(!app.updates_rt.updater.wants_dialog());
        super::check(&mut app);
        assert!(matches!(app.updates_rt.updater.status(), Status::Disabled(Disabled::NotConfigured)));
        assert!(app.updates_rt.updater.wants_dialog(), "the manual check shows why");
    }
}
