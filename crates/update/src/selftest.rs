//! A run of the updater without a window, for the automated test stand
//! (`stand/run-stand.ps1`). Only builds with a test configuration (`"test": true`) have it.
//!
//! `<app>.exe --deskwerk-update-selftest <report.json> [check|download|install]`
//!
//! It checks the catalog like Help › Check for Updates; `download` also downloads and checks
//! an offered MSI; `install` then hands it to the helper and exits, as the app does when the
//! person clicks Install. Every step's status goes into the report. The new version that the
//! helper starts confirms and exits at once (see `early_init`), so the helper's result is
//! complete without anyone looking at a window; the next selftest run reports it.

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::config::Config;
use crate::updater::{Disabled, Failure, Status, Updater};

pub const SELFTEST_FLAG: &str = "--deskwerk-update-selftest";
/// Set by a selftest run for the processes it starts (the helper, then the new version).
pub(crate) const SELFTEST_ENV: &str = "DESKWERK_UPDATE_SELFTEST";
const STEP_TIMEOUT: Duration = Duration::from_secs(600);

/// The test configuration of this build, if it has one.
pub(crate) fn test_config() -> Option<Config> {
    match Config::embedded() {
        Some(Ok(c)) if c.test => Some(c),
        _ => None,
    }
}

pub(crate) fn run(args: &[OsString], app_version: &str) -> i32 {
    let Some(out) = args.first() else { return 2 };
    let mode = args.get(1).and_then(|m| m.to_str()).unwrap_or("check");
    if !matches!(mode, "check" | "download" | "install") {
        return 2;
    }
    let Some(cfg) = test_config() else { return 3 };
    // Nothing else runs yet (`early_init` is first in `main`).
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var(SELFTEST_ENV, "1")
    };
    let mut u = Updater::from_config(cfg, app_version);
    let mut steps = vec![step("start", &u.status())];
    let mut code = 0;
    if !matches!(u.status(), Status::Disabled(_)) {
        u.check_now();
        code = wait(&u);
        steps.push(step("check", &u.status()));
        if code == 0 && mode != "check" && matches!(u.status(), Status::Available(_)) {
            u.start_download();
            code = wait(&u);
            steps.push(step("download", &u.status()));
        }
        if code == 0 && mode == "install" && matches!(u.status(), Status::Ready { .. }) {
            let handed = u.install();
            steps.push(step("install", &u.status()));
            if !handed {
                code = 1;
            }
        }
    }
    let report = json!({ "appVersion": app_version, "mode": mode, "steps": steps, "timedOut": code == 4 });
    match write(Path::new(out), &report) {
        Ok(()) => code,
        Err(_) => 5,
    }
}

/// Until the background work is over; 4 when it is not over in time.
fn wait(u: &Updater) -> i32 {
    let deadline = Instant::now() + STEP_TIMEOUT;
    while u.is_busy() || matches!(u.status(), Status::Checking) {
        if Instant::now() >= deadline {
            return 4;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    0
}

fn write(path: &Path, report: &Value) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(report).map_err(std::io::Error::other)?;
    std::fs::write(path, bytes)
}

fn step(name: &str, status: &Status) -> Value {
    let mut v = status_json(status);
    v["step"] = json!(name);
    v
}

fn status_json(status: &Status) -> Value {
    match status {
        Status::Disabled(d) => json!({ "status": "disabled", "reason": match d {
            Disabled::NotConfigured => "not_configured".to_owned(),
            Disabled::BadConfig(e) => format!("bad_config: {e}"),
            Disabled::Unsupported => "unsupported".to_owned(),
            Disabled::NotInstalled => "not_installed".to_owned(),
        } }),
        Status::Idle => json!({ "status": "idle" }),
        Status::Checking => json!({ "status": "checking" }),
        Status::UpToDate(v) => json!({ "status": "up_to_date", "version": v.to_string() }),
        Status::Available(o) => {
            json!({ "status": "available", "version": o.package.version.to_string(), "mandatory": o.mandatory(), "releaseId": o.release_id })
        }
        Status::Incompatible { version, min_build, build } => {
            json!({ "status": "incompatible", "version": version.to_string(), "minBuild": min_build, "build": build })
        }
        Status::Downloading { offer, done } => json!({ "status": "downloading", "version": offer.package.version.to_string(), "done": done }),
        Status::Verifying(o) => json!({ "status": "verifying", "version": o.package.version.to_string() }),
        Status::Ready { offer, auto } => {
            json!({ "status": "ready", "version": offer.package.version.to_string(), "mandatory": offer.mandatory(), "auto": auto })
        }
        Status::Installing => json!({ "status": "installing" }),
        Status::Finished(r) => json!({ "status": "finished", "result": r }),
        Status::Failed(f) => {
            let (kind, message) = match f {
                Failure::Network(m) => ("network", m),
                Failure::Rejected(m) => ("rejected", m),
                Failure::Download(m) => ("download", m),
                Failure::Package(m) => ("package", m),
                Failure::Handoff(m) => ("handoff", m),
            };
            json!({ "status": "failed", "failure": kind, "message": message })
        }
    }
}
