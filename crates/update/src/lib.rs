//! Deskwerk's update client for Windows: a signed catalog on the product's own HTTPS server
//! offers a full MSI, the app downloads and checks it, and a helper hands it to Windows
//! Installer (README.md has the protocol, the integration and the release steps).
//!
//! Integration, in this order:
//! 1. `main`: `if let Some(code) = deskwerk_update::early_init(env!("CARGO_PKG_VERSION")) { std::process::exit(code) }`
//!    before anything else (helper mode, and the start confirmation of a new version).
//! 2. The app keeps an [`Updater`] (`Updater::new(env!("CARGO_PKG_VERSION"))`) and calls
//!    [`Updater::schedule_startup_check`] once when its window opens.
//! 3. Every frame: `deskwerk_update::ui::show(ctx, &mut updater, lang, idle)`; on
//!    [`ui::UiAction::CloseForInstall`] the app closes without asking anything.
//! 4. Help › Check for Updates calls [`Updater::check_now`].

// Windows-only in practice (the apps never build it for wasm), so the clock is always there; Sheets'
// clippy.toml bans `Instant::now` for its wasm build.
#![allow(clippy::disallowed_methods)]

pub mod catalog;
pub mod config;
pub mod install;
pub(crate) mod json;
pub mod net;
pub mod selftest;
pub mod state;
pub mod text;
#[cfg(feature = "egui")]
pub mod ui;
pub mod updater;
pub mod version;
#[cfg(windows)]
pub mod win;

pub use config::Config;
pub use install::early_init;
pub use updater::{Disabled, Failure, Offer, Status, Updater};
pub use version::Version;
