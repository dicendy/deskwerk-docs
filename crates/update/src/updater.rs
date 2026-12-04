//! The update client without any UI: the startup timer, one check at a time, the download, the
//! prepared transaction and the hand-over to the helper. Work runs on background threads; the
//! UI reads [`Updater::status`] every frame and calls the actions.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::catalog::{self, Package, Rejected, Selection, Verified};
use crate::config::Config;
use crate::net::{self, NetError};
use crate::state::{self, LastResult, Scope, Stage, Transaction, TrustState};
use crate::version::Version;

/// Why this build never checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disabled {
    /// Built without an update configuration.
    NotConfigured,
    /// The embedded configuration does not parse (a build error, logged).
    BadConfig(String),
    /// Not Windows, or not an architecture with an MSI.
    Unsupported,
    /// This copy was not installed by the product's MSI (a portable or development copy).
    NotInstalled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The catalog could not be fetched; retrying may help.
    Network(String),
    /// The catalog came but was refused; nothing is offered.
    Rejected(String),
    /// The MSI download failed or did not match the catalog.
    Download(String),
    /// The downloaded MSI failed the signature or table checks.
    Package(String),
    /// The helper could not be started.
    Handoff(String),
}

/// An update the catalog offers this installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub from: Version,
    pub package: Package,
    pub release_id: i64,
    /// The checked catalog, kept for the transaction.
    pub envelope: Arc<Vec<u8>>,
    pub payload_sha256: [u8; 32],
}

impl Offer {
    pub fn mandatory(&self) -> bool {
        self.package.mandatory
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Disabled(Disabled),
    Idle,
    Checking,
    /// The catalog offers nothing newer (shown after a manual check only).
    UpToDate(Version),
    Available(Offer),
    /// Newer, but this Windows is too old for it.
    Incompatible {
        version: Version,
        min_build: u32,
        build: u32,
    },
    Downloading {
        offer: Offer,
        done: u64,
    },
    Verifying(Offer),
    /// Checked and on disk. `auto`: a mandatory update prepared on an earlier run that the
    /// fresh catalog still asks for; the UI installs it on its own once the app is idle.
    Ready {
        offer: Offer,
        auto: bool,
    },
    /// The helper is running; the app must close.
    Installing,
    /// The previous installation's result, shown once after it.
    Finished(LastResult),
    Failed(Failure),
}

struct Shared {
    status: Status,
    /// What started the current operation: manual checks and the person's own actions show
    /// their failures, the startup check does not.
    manual: bool,
    /// The person closed the dialog for this status.
    dismissed: bool,
    busy: bool,
}

/// What the running copy is, according to Windows Installer.
#[derive(Debug, Clone)]
struct Install {
    version: Version,
    arch: catalog::Arch,
    scope: Scope,
    upgrade_code: String,
    windows_build: u32,
}

/// Asks the UI for a repaint from the worker thread.
pub type Repaint = Arc<dyn Fn() + Send + Sync>;

pub struct Updater {
    cfg: Option<Arc<Config>>,
    dir: Option<PathBuf>,
    app_version: Version,
    install: Option<Install>,
    shared: Arc<Mutex<Shared>>,
    progress: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    startup_at: Option<Instant>,
    repaint: Arc<Mutex<Option<Repaint>>>,
    #[cfg(feature = "egui")]
    pub(crate) ui: crate::ui::UiState,
}

impl Updater {
    /// The updater of this build. `app_version` is the app's Cargo version.
    pub fn new(app_version: &str) -> Updater {
        let app_version = Version::from_cargo(app_version).unwrap_or(Version(0, 0, 0));
        let (cfg, status) = match Config::embedded() {
            None => (None, Status::Disabled(Disabled::NotConfigured)),
            Some(Err(e)) => {
                log::error!("update configuration: {e}");
                (None, Status::Disabled(Disabled::BadConfig(e)))
            }
            Some(Ok(c)) => (Some(Arc::new(c)), Status::Idle),
        };
        Updater::with_config(cfg, app_version, status)
    }

    /// An updater for a given configuration (tests, tools).
    pub fn from_config(cfg: Config, app_version: &str) -> Updater {
        Updater::with_config(Some(Arc::new(cfg)), Version::from_cargo(app_version).unwrap_or(Version(0, 0, 0)), Status::Idle)
    }

    fn with_config(cfg: Option<Arc<Config>>, app_version: Version, mut status: Status) -> Updater {
        let mut install = None;
        let mut dir = None;
        if let Some(c) = &cfg {
            match detect_install(c) {
                Ok(i) => install = Some(i),
                Err(d) => status = Status::Disabled(d),
            }
            dir = state::state_dir(&c.product_id);
        }
        let mut manual = false;
        if install.is_some()
            && let Some(d) = &dir
        {
            if let Some(r) = LastResult::take(d) {
                log::info!("update: last installation {:?}: {}", r.outcome, r.message);
                status = Status::Finished(r);
                manual = true;
            }
            // A hand-over that never reached the helper (the app was killed, the helper did
            // not start): back to prepared.
            if let Some(mut tx) = Transaction::load(d)
                && tx.stage != Stage::Prepared
                && !crate::install::install_in_progress(d)
            {
                tx.stage = Stage::Prepared;
                let _ = tx.save(d);
            }
        }
        Updater {
            cfg,
            dir,
            app_version,
            install,
            shared: Arc::new(Mutex::new(Shared { status, manual, dismissed: false, busy: false })),
            progress: Arc::new(AtomicU64::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
            startup_at: None,
            repaint: Arc::new(Mutex::new(None)),
            #[cfg(feature = "egui")]
            ui: crate::ui::UiState::default(),
        }
    }

    pub fn config(&self) -> Option<&Config> {
        self.cfg.as_deref()
    }

    pub fn app_version(&self) -> Version {
        self.app_version
    }

    pub fn app_name(&self) -> &str {
        self.cfg.as_deref().map_or("", |c| c.app_name.as_str())
    }

    /// Wakes the UI when background work changes the status.
    pub fn set_repaint(&self, f: Repaint) {
        *lock(&self.repaint) = Some(f);
    }

    /// The check after start: once per launch, 3–12 s (uniformly random) from now.
    pub fn schedule_startup_check(&mut self) {
        if self.install.is_none() || self.startup_at.is_some() {
            return;
        }
        let mut r = [0u8; 2];
        let _ = getrandom::fill(&mut r);
        let ms = 3_000 + u64::from(u16::from_le_bytes(r)) % 9_001;
        self.startup_at = Some(Instant::now() + Duration::from_millis(ms));
    }

    /// Time until the startup check, for the UI's repaint timer.
    pub fn next_wakeup(&self) -> Option<Duration> {
        self.startup_at.map(|t| t.saturating_duration_since(Instant::now()))
    }

    /// Call every frame: runs the startup check when its time comes.
    pub fn tick(&mut self) {
        if let Some(at) = self.startup_at
            && Instant::now() >= at
        {
            self.startup_at = Some(Instant::now() + Duration::from_secs(365 * 24 * 3600));
            self.start_check(false);
        }
    }

    /// Help › Check for Updates: now, and its outcome is shown whatever it is.
    pub fn check_now(&mut self) {
        // Started by hand, the startup timer has no more work.
        if self.startup_at.is_some() {
            self.startup_at = Some(Instant::now() + Duration::from_secs(365 * 24 * 3600));
        }
        if self.cfg.is_none() || self.install.is_none() {
            let mut s = lock(&self.shared);
            s.manual = true;
            s.dismissed = false;
            return;
        }
        self.start_check(true);
    }

    pub fn status(&self) -> Status {
        lock(&self.shared).status.clone()
    }

    /// Bytes downloaded so far (live, also between status updates).
    pub fn downloaded(&self) -> u64 {
        self.progress.load(Ordering::Relaxed)
    }

    /// Whether the dialog should be on screen.
    pub fn wants_dialog(&self) -> bool {
        let s = lock(&self.shared);
        if s.dismissed {
            return false;
        }
        match &s.status {
            Status::Idle => false,
            Status::Disabled(_) | Status::Checking | Status::UpToDate(_) | Status::Failed(_) => s.manual,
            Status::Downloading { offer, .. } | Status::Verifying(offer) => s.manual || offer.mandatory(),
            Status::Available(_) | Status::Incompatible { .. } | Status::Ready { .. } | Status::Installing | Status::Finished(_) => true,
        }
    }

    /// Closes the dialog (Later, Close). A running download continues; a new check reopens it.
    pub fn dismiss(&mut self) {
        let mut s = lock(&self.shared);
        s.dismissed = true;
        if matches!(s.status, Status::Finished(_) | Status::UpToDate(_) | Status::Failed(_)) && !s.busy {
            s.status = Status::Idle;
        }
    }

    /// "Later" on a resumed mandatory update: no installing on its own in this run.
    pub fn dismiss_auto(&mut self) {
        let mut s = lock(&self.shared);
        if let Status::Ready { auto, .. } = &mut s.status {
            *auto = false;
        }
    }

    pub fn is_busy(&self) -> bool {
        lock(&self.shared).busy
    }

    fn set(shared: &Mutex<Shared>, repaint: &Mutex<Option<Repaint>>, status: Status) {
        lock(shared).status = status;
        if let Some(f) = lock(repaint).clone() {
            f();
        }
    }

    fn start_check(&mut self, manual: bool) {
        let (Some(cfg), Some(install), Some(dir)) = (self.cfg.clone(), self.install.clone(), self.dir.clone()) else {
            return;
        };
        {
            let mut s = lock(&self.shared);
            if s.busy || matches!(s.status, Status::Installing) {
                if manual {
                    s.manual = true;
                    s.dismissed = false;
                }
                return;
            }
            // A ready update stays ready: a new check would only find it again.
            if let Status::Ready { .. } = s.status {
                if manual {
                    s.dismissed = false;
                }
                return;
            }
            s.busy = true;
            s.manual = manual;
            s.dismissed = false;
            s.status = Status::Checking;
        }
        let shared = self.shared.clone();
        let repaint = self.repaint.clone();
        let progress = self.progress.clone();
        let cancel = self.cancel.clone();
        let app_version = self.app_version;
        std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let status = check(&cfg, &install, &dir, app_version, !manual);
                let auto_download = match &status {
                    Status::Available(offer) if offer.mandatory() => Some(offer.clone()),
                    _ => None,
                };
                if let Status::Failed(f) = &status {
                    log::warn!("update check: {f:?}");
                }
                lock(&shared).busy = auto_download.is_some();
                Updater::set(&shared, &repaint, status);
                if let Some(offer) = auto_download {
                    download(&cfg, &dir, offer, &install, &shared, &repaint, &progress, &cancel);
                }
            })
            .map(drop)
            .unwrap_or_else(|e| {
                log::warn!("update check thread: {e}");
                lock(&self.shared).busy = false;
            });
    }

    /// Download and check the offered MSI (after the person agreed, or on its own for a
    /// mandatory update).
    pub fn start_download(&mut self) {
        let (Some(cfg), Some(install), Some(dir)) = (self.cfg.clone(), self.install.clone(), self.dir.clone()) else {
            return;
        };
        let offer = {
            let mut s = lock(&self.shared);
            let Status::Available(offer) = &s.status else { return };
            if s.busy {
                return;
            }
            let offer = offer.clone();
            s.busy = true;
            s.manual = true;
            s.dismissed = false;
            offer
        };
        let shared = self.shared.clone();
        let repaint = self.repaint.clone();
        let progress = self.progress.clone();
        let cancel = self.cancel.clone();
        cancel.store(false, Ordering::Relaxed);
        let _ = std::thread::Builder::new()
            .name("update-download".into())
            .spawn(move || download(&cfg, &dir, offer, &install, &shared, &repaint, &progress, &cancel));
    }

    /// Stops a running download (it starts over next time).
    pub fn cancel_download(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Hands the prepared update to the helper. `true`: the app must close now.
    pub fn install(&mut self) -> bool {
        let (Some(cfg), Some(dir)) = (self.cfg.clone(), self.dir.clone()) else {
            return false;
        };
        if !matches!(self.status(), Status::Ready { .. }) {
            return false;
        }
        match crate::install::begin_install(&cfg, &dir) {
            Ok(()) => {
                Updater::set(&self.shared, &self.repaint, Status::Installing);
                true
            }
            Err(e) => {
                log::warn!("update: {e}");
                let mut s = lock(&self.shared);
                s.manual = true;
                s.dismissed = false;
                drop(s);
                Updater::set(&self.shared, &self.repaint, Status::Failed(Failure::Handoff(e)));
                false
            }
        }
    }

    /// Tells a waiting helper that this (new) version started. Call after the first frame.
    pub fn confirm_ready(&self) {
        if let Some(cfg) = &self.cfg {
            crate::install::confirm_ready(cfg, &self.app_version.to_string());
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(windows)]
fn detect_install(cfg: &Config) -> Result<Install, Disabled> {
    let arch = catalog::Arch::of_this_build().ok_or(Disabled::Unsupported)?;
    let upgrade_code = cfg.upgrade_code(arch).ok_or(Disabled::Unsupported)?.to_owned();
    let products = crate::win::installed_products(&upgrade_code);
    let [product] = products.as_slice() else {
        if products.len() > 1 {
            log::warn!("update: {} copies of the product are installed", products.len());
        }
        return Err(Disabled::NotInstalled);
    };
    let version = Version::parse(&product.version).ok_or(Disabled::NotInstalled)?;
    // This process must be the installed copy, not one started from elsewhere.
    let dir = crate::win::install_dir(&cfg.install_dir_key, product.scope).ok_or(Disabled::NotInstalled)?;
    let exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    let installed = dir.join(&cfg.exe_name).canonicalize().ok();
    if exe.is_none() || exe != installed {
        return Err(Disabled::NotInstalled);
    }
    Ok(Install { version, arch, scope: product.scope, upgrade_code, windows_build: crate::win::windows_build() })
}

#[cfg(not(windows))]
fn detect_install(_cfg: &Config) -> Result<Install, Disabled> {
    Err(Disabled::Unsupported)
}

/// One catalog check, start to end. `startup`: a prepared mandatory update may resume.
fn check(cfg: &Config, install: &Install, dir: &std::path::Path, app_version: Version, startup: bool) -> Status {
    let body = match net::fetch_catalog(&cfg.catalog_url()) {
        Ok(b) => b,
        Err(e) => return Status::Failed(Failure::Network(e.to_string())),
    };
    let installed = catalog::Installed {
        arch: install.arch,
        version: install.version,
        windows_build: install.windows_build,
        upgrade_code: &install.upgrade_code,
        local_min_build: cfg.min_windows_build,
    };
    match accept(cfg, dir, &body, &installed, chrono::Utc::now()) {
        Err(e) => {
            log::warn!("update catalog refused: {e}");
            Status::Failed(Failure::Rejected(e.to_string()))
        }
        Ok((verified, selection)) => after_selection(dir, install, app_version, verified, selection, body, startup),
    }
}

/// Verifies a catalog body, checks and records the release sequence, and selects the package.
fn accept(
    cfg: &Config,
    dir: &std::path::Path,
    body: &[u8],
    installed: &catalog::Installed<'_>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(Verified, Selection), Rejected> {
    let v = catalog::verify(cfg, body, now)?;
    let mut trust = TrustState::load(dir);
    catalog::check_sequence(trust.last(cfg.channel.as_str(), &cfg.base_url), v.manifest.release_id, v.payload_sha256)?;
    let selection = catalog::select(&v.manifest, installed)?;
    trust.accept(cfg.channel.as_str(), &cfg.base_url, v.manifest.release_id, &v.payload_sha256);
    if let Err(e) = trust.save(dir) {
        log::warn!("update trust state: {e}");
    }
    Ok((v, selection))
}

fn after_selection(
    dir: &std::path::Path,
    install: &Install,
    app_version: Version,
    v: Verified,
    selection: Selection,
    body: Vec<u8>,
    startup: bool,
) -> Status {
    let prepared = Transaction::load(dir);
    match selection {
        Selection::Nothing => {
            // The catalog no longer offers what was prepared (installed meanwhile, withdrawn).
            if prepared.is_some() {
                Transaction::remove(dir);
                state::clean_staging(dir, None);
            }
            Status::UpToDate(install.version.max(app_version))
        }
        Selection::Incompatible { version, min_build } => {
            if prepared.is_some() {
                Transaction::remove(dir);
                state::clean_staging(dir, None);
            }
            Status::Incompatible { version, min_build, build: install.windows_build }
        }
        Selection::Offer(package) => {
            let offer = Offer {
                from: install.version,
                package,
                release_id: v.manifest.release_id,
                envelope: Arc::new(body),
                payload_sha256: v.payload_sha256,
            };
            match prepared {
                Some(tx) if tx.msi_sha256 == offer.package.sha256_hex() && tx.msi_path.is_file() && tx.scope == install.scope => {
                    let same_release = tx.release_id == offer.release_id && tx.payload_sha256 == catalog::hex(&offer.payload_sha256);
                    // The same MSI under a newer catalog: keep the file, take the new catalog.
                    let tx = Transaction {
                        release_id: offer.release_id,
                        payload_sha256: catalog::hex(&offer.payload_sha256),
                        envelope_base64: b64(&offer.envelope),
                        mandatory: offer.mandatory(),
                        ..tx
                    };
                    if let Err(e) = tx.save(dir) {
                        return Status::Failed(Failure::Download(format!("transaction: {e}")));
                    }
                    let auto = startup && same_release && offer.mandatory();
                    Status::Ready { offer, auto }
                }
                other => {
                    if other.is_some() {
                        Transaction::remove(dir);
                    }
                    state::clean_staging(dir, None);
                    Status::Available(offer)
                }
            }
        }
    }
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[allow(clippy::too_many_arguments)]
fn download(
    cfg: &Config,
    dir: &std::path::Path,
    offer: Offer,
    install: &Install,
    shared: &Mutex<Shared>,
    repaint: &Mutex<Option<Repaint>>,
    progress: &AtomicU64,
    cancel: &AtomicBool,
) {
    progress.store(0, Ordering::Relaxed);
    Updater::set(shared, repaint, Status::Downloading { offer: offer.clone(), done: 0 });
    let id = state::new_tx_id();
    let staging = state::staging_dir(dir);
    state::clean_staging(dir, None);
    let part = staging.join(format!("{id}.part"));
    let msi = staging.join(format!("{id}.msi"));
    let url = format!("{}{}", cfg.base_url, offer.package.url);
    let last_paint = Mutex::new(Instant::now());
    let on_progress = |done: u64| {
        progress.store(done, Ordering::Relaxed);
        let mut t = lock(&last_paint);
        if t.elapsed() > Duration::from_millis(200) {
            *t = Instant::now();
            if let Some(f) = lock(repaint).clone() {
                f();
            }
        }
    };
    let result = net::download(&url, &part, offer.package.bytes, &offer.package.sha256, cancel, &on_progress)
        .map_err(|e| match e {
            NetError::Cancelled => None,
            e => Some(Failure::Download(e.to_string())),
        })
        .and_then(|()| std::fs::rename(&part, &msi).map_err(|e| Some(Failure::Download(e.to_string()))))
        .and_then(|()| {
            Updater::set(shared, repaint, Status::Verifying(offer.clone()));
            verify_file(cfg, &msi, &offer.package).map_err(|e| Some(Failure::Package(e)))
        });
    let status = match result {
        Ok(()) => {
            let tx = Transaction {
                id,
                stage: Stage::Prepared,
                channel: cfg.channel.as_str().to_owned(),
                source: cfg.base_url.clone(),
                release_id: offer.release_id,
                payload_sha256: catalog::hex(&offer.payload_sha256),
                envelope_base64: b64(&offer.envelope),
                from_version: install.version.to_string(),
                version: offer.package.version.to_string(),
                architecture: offer.package.architecture.as_str().to_owned(),
                msi_sha256: offer.package.sha256_hex(),
                msi_bytes: offer.package.bytes,
                msi_path: msi.clone(),
                scope: install.scope,
                mandatory: offer.mandatory(),
                created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            };
            match tx.save(dir) {
                Ok(()) => Status::Ready { offer, auto: false },
                Err(e) => Status::Failed(Failure::Download(format!("transaction: {e}"))),
            }
        }
        Err(failure) => {
            let _ = std::fs::remove_file(&part);
            let _ = std::fs::remove_file(&msi);
            match failure {
                None => Status::Available(offer),
                Some(f) => {
                    log::warn!("update download: {f:?}");
                    Status::Failed(f)
                }
            }
        }
    };
    {
        let mut s = lock(shared);
        s.busy = false;
        s.manual = true;
    }
    Updater::set(shared, repaint, status);
}

#[cfg(windows)]
fn verify_file(cfg: &Config, msi: &std::path::Path, package: &Package) -> Result<(), String> {
    crate::install::verify_package_file(cfg, msi, package)
}

#[cfg(not(windows))]
fn verify_file(_cfg: &Config, _msi: &std::path::Path, _package: &Package) -> Result<(), String> {
    Err("MSI updates are Windows-only".into())
}

#[cfg(test)]
mod tests {
    use super::{Install, Status, accept, after_selection};
    use crate::catalog::{Arch, Rejected, Selection};
    use crate::config::tests::test_config;
    use crate::state::{Scope, TrustState};
    use crate::version::Version;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339("2026-12-04T00:00:00Z").expect("time").with_timezone(&chrono::Utc)
    }

    fn vector(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/data/{name}.json", env!("CARGO_MANIFEST_DIR"))).expect("vector")
    }

    fn install(version: &str) -> Install {
        Install {
            version: Version::parse(version).expect("v"),
            arch: Arch::X64,
            scope: Scope::User,
            upgrade_code: "{78337589-0956-416B-B1C6-FA48562A3C8C}".into(),
            windows_build: 26100,
        }
    }

    /// The protocol's acceptance table (§8) on the catalog side, with a real trust state.
    #[test]
    fn scenarios_from_the_handoff() {
        let cfg = test_config();
        let dir = std::env::temp_dir().join(format!("deskwerk-update-scenarios-{}", crate::state::new_tx_id()));
        let run = |name: &str, version: &str| {
            let i = install(version);
            let installed = crate::catalog::Installed {
                arch: i.arch,
                version: i.version,
                windows_build: i.windows_build,
                upgrade_code: &i.upgrade_code,
                local_min_build: 17763,
            };
            accept(&cfg, &dir, &vector(name), &installed, now())
        };
        // 1.9.9 installed, 1.10.0 offered.
        let (v, sel) = run("ok", "1.9.9").expect("ok");
        assert!(matches!(sel, Selection::Offer(_)));
        let status = after_selection(&dir, &install("1.9.9"), Version(1, 9, 9), v, sel, vector("ok"), true);
        assert!(matches!(status, Status::Available(_)), "{status:?}");
        // The same release again is fine.
        assert!(run("ok", "1.9.9").is_ok());
        // New releaseId, same package, already installed: the number is kept, nothing offered.
        let (_, sel) = run("newer-same-packages", "1.10.0").expect("newer");
        assert_eq!(sel, Selection::Nothing);
        assert_eq!(TrustState::load(&dir).last("pilot", "https://localhost:5443/").map(|l| l.0), Some(7));
        // Older releaseId, or other bytes under an accepted number: refused.
        assert!(matches!(run("ok", "1.9.9"), Err(Rejected::Rollback { seen: 7, got: 5 })));
        assert!(matches!(run("older", "1.9.9"), Err(Rejected::Rollback { .. })));
        // Another product or channel, even correctly signed: refused, and the state stays.
        assert!(matches!(run("wrong-product", "1.9.9"), Err(Rejected::WrongProduct(_))));
        assert!(matches!(run("wrong-channel", "1.9.9"), Err(Rejected::WrongChannel(_))));
        assert_eq!(TrustState::load(&dir).last("pilot", "https://localhost:5443/").map(|l| l.0), Some(7));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_check_falls_in_three_to_twelve_seconds() {
        let mut u = super::Updater::from_config(test_config(), "1.9.9");
        // Not installed by MSI here: no timer at all.
        u.schedule_startup_check();
        assert!(u.next_wakeup().is_none());
        u.install = Some(install("1.9.9"));
        for _ in 0..50 {
            u.startup_at = None;
            u.schedule_startup_check();
            let d = u.next_wakeup().expect("scheduled");
            assert!(d <= std::time::Duration::from_secs(12) && d >= std::time::Duration::from_millis(2_900), "{d:?}");
        }
    }
}
