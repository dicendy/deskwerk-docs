//! Handing a prepared MSI to Windows Installer. The app copies its own executable into the
//! state directory and starts that copy as the helper (`--deskwerk-update-apply`), then closes.
//! The helper waits for the app to exit, checks the signed catalog, the trust state, the MSI
//! and the install scope again on its own, runs the system `msiexec.exe`, relaunches the
//! installed app and waits for it to confirm that it started.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::config::Config;
use crate::state::{self, LastResult, Outcome, Scope, Stage, Transaction};

pub const HELPER_FLAG: &str = "--deskwerk-update-apply";
const PARENT_FLAG: &str = "--parent";
/// Set by the helper on the relaunched app: the transaction it should confirm.
const CONFIRM_ENV: &str = "DESKWERK_UPDATE_CONFIRM";
/// How long the relaunched app has to confirm it started.
pub const CONFIRM_TIMEOUT_SECS: u64 = 120;
/// How long the helper waits for the app to close.
pub const PARENT_TIMEOUT_MS: u32 = 120_000;

static CONFIRM_TX: OnceLock<Option<String>> = OnceLock::new();

/// Call first thing in `main`, before any thread starts, with the app's Cargo version. In
/// helper mode it does the whole installation and returns the process exit code (likewise a
/// test build's selftest, `selftest.rs`); otherwise it notes whether this launch was started by
/// the helper and returns `None`.
pub fn early_init(app_version: &str) -> Option<i32> {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == HELPER_FLAG) {
        return Some(helper_main(&args[2..]));
    }
    if args.get(1).is_some_and(|a| a == crate::selftest::SELFTEST_FLAG) {
        return Some(crate::selftest::run(&args[2..], app_version));
    }
    let tx = std::env::var(CONFIRM_ENV).ok().filter(|t| valid_tx_id(t));
    if std::env::var_os(CONFIRM_ENV).is_some() {
        // Not for the app's own children. Nothing else runs yet (see above).
        #[allow(unsafe_code)]
        unsafe {
            std::env::remove_var(CONFIRM_ENV)
        };
    }
    let headless = std::env::var_os(crate::selftest::SELFTEST_ENV).is_some() && tx.is_some();
    let _ = CONFIRM_TX.set(tx);
    // Started by the helper during a selftest: confirm and exit, no window.
    if headless && let Some(cfg) = crate::selftest::test_config() {
        let version = crate::version::Version::from_cargo(app_version).map_or_else(|| app_version.to_owned(), |v| v.to_string());
        confirm_ready(&cfg, &version);
        return Some(0);
    }
    None
}

fn valid_tx_id(t: &str) -> bool {
    (1..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Call once the app is up (after its first frame): tells a waiting helper that version
/// `app_version` started.
pub fn confirm_ready(cfg: &Config, app_version: &str) {
    let Some(Some(tx)) = CONFIRM_TX.get() else { return };
    let Some(dir) = state::state_dir(&cfg.product_id) else { return };
    let version = app_version;
    if let Err(e) = state::write_atomic(&state::confirm_file(&dir, tx), version.as_bytes()) {
        log::warn!("update: cannot confirm the start of {tx}: {e}");
    }
}

/// Whether an installation holds the lock right now.
pub fn install_in_progress(dir: &Path) -> bool {
    lock(dir).is_err()
}

#[cfg(windows)]
fn lock(dir: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    std::fs::create_dir_all(dir)?;
    std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(dir.join("tx.lock"))
}

#[cfg(not(windows))]
fn lock(dir: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("tx.lock"))
}

/// Starts the helper for the prepared transaction. On `Ok` the app must close now (without
/// asking anything: installing is only offered when nothing is unsaved).
pub fn begin_install(cfg: &Config, dir: &Path) -> Result<(), String> {
    let mut tx = Transaction::load(dir).ok_or("no prepared update")?;
    if install_in_progress(dir) {
        return Err("another update is being installed".into());
    }
    let exe = std::env::current_exe().map_err(|e| format!("own executable: {e}"))?;
    let helper_dir = dir.join("helper");
    let _ = std::fs::remove_dir_all(&helper_dir);
    std::fs::create_dir_all(&helper_dir).map_err(|e| format!("helper folder: {e}"))?;
    let stem = cfg.exe_name.trim_end_matches(".exe");
    let helper = helper_dir.join(format!("{stem}-update.exe"));
    std::fs::copy(&exe, &helper).map_err(|e| format!("helper copy: {e}"))?;
    tx.stage = Stage::Handoff;
    tx.save(dir).map_err(|e| format!("transaction: {e}"))?;
    let mut cmd = std::process::Command::new(&helper);
    cmd.arg(HELPER_FLAG).arg(dir).arg(PARENT_FLAG).arg(std::process::id().to_string()).current_dir(&helper_dir);
    match spawn_detached(&mut cmd) {
        Ok(()) => Ok(()),
        Err(e) => {
            tx.stage = Stage::Prepared;
            let _ = tx.save(dir);
            Err(format!("cannot start the update helper: {e}"))
        }
    }
}

#[cfg(windows)]
fn spawn_detached(cmd: &mut std::process::Command) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    // Outlive a launcher's job object when it allows that; plain spawn otherwise.
    match cmd.creation_flags(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).spawn() {
        Ok(_) => Ok(()),
        Err(_) => cmd.creation_flags(CREATE_NO_WINDOW).spawn().map(drop),
    }
}

#[cfg(not(windows))]
fn spawn_detached(_cmd: &mut std::process::Command) -> std::io::Result<()> {
    Err(std::io::Error::other("MSI updates are Windows-only"))
}

/// What msiexec's exit code means.
pub fn classify_exit(code: i64) -> (Outcome, &'static str) {
    match code {
        0 => (Outcome::Healthy, "installed"),
        3010 => (Outcome::RebootRequired, "installed; restart Windows to finish"),
        1641 => (Outcome::RebootRequired, "installed; Windows is restarting"),
        1602 | 1223 => (Outcome::Cancelled, "the installation was cancelled"),
        1625 => (Outcome::Cancelled, "the installation was refused by policy or the administrator prompt was declined"),
        1618 => (Outcome::Busy, "another installation is in progress; try again when it finishes"),
        1638 => (Outcome::InstallFailed, "another version of the product is already installed"),
        1603 => (Outcome::InstallFailed, "the installer reported a fatal error (see the log)"),
        _ => (Outcome::InstallFailed, "the installer failed (see the log)"),
    }
}

/// The msiexec arguments for a transaction (no shell, each argument separate).
pub fn msiexec_args(msi: &Path, log: &Path, scope: Scope) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> =
        vec!["/i".into(), msi.as_os_str().into(), "/passive".into(), "/norestart".into(), "/L*v".into(), log.as_os_str().into()];
    if scope == Scope::Machine {
        args.push("ALLUSERS=1".into());
    }
    args
}

struct Helper {
    dir: PathBuf,
    log: PathBuf,
    tx: Option<Transaction>,
}

impl Helper {
    fn say(&self, line: &str) {
        state::log_line(&self.log, line);
    }

    fn finish(&self, outcome: Outcome, code: Option<i64>, message: &str, msi_log: Option<PathBuf>) -> i32 {
        self.say(&format!("result {outcome:?} code {code:?}: {message}"));
        let (id, from, to) =
            self.tx.as_ref().map_or((String::new(), String::new(), String::new()), |t| (t.id.clone(), t.from_version.clone(), t.version.clone()));
        let r = LastResult {
            tx: id,
            from_version: from,
            version: to,
            outcome,
            code,
            message: message.to_owned(),
            msi_log,
            helper_log: Some(self.log.clone()),
            finished_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        };
        if let Err(e) = r.save(&self.dir) {
            self.say(&format!("cannot save the result: {e}"));
        }
        match outcome {
            Outcome::Healthy | Outcome::RebootRequired | Outcome::LaunchFailed | Outcome::Refused => {
                // Installed, or the package is unusable: either way it is done with.
                Transaction::remove(&self.dir);
                state::clean_staging(&self.dir, None);
            }
            Outcome::Cancelled | Outcome::Busy | Outcome::InstallFailed => {
                // Keep the checked package so the user can try again.
                if let Some(mut tx) = self.tx.clone() {
                    tx.stage = Stage::Prepared;
                    let _ = tx.save(&self.dir);
                }
            }
        }
        state::prune_logs(&self.dir, 20);
        match outcome {
            Outcome::Healthy | Outcome::RebootRequired => 0,
            _ => 1,
        }
    }
}

fn helper_main(args: &[std::ffi::OsString]) -> i32 {
    let (Some(dir), Some(flag), Some(pid)) = (args.first(), args.get(1), args.get(2)) else {
        return 2;
    };
    if flag != PARENT_FLAG {
        return 2;
    }
    let Some(pid) = pid.to_str().and_then(|p| p.parse::<u32>().ok()) else {
        return 2;
    };
    let Some(Ok(cfg)) = Config::embedded() else { return 2 };
    // Only the product's own state directory, whatever the command line says.
    let Some(own_dir) = state::state_dir(&cfg.product_id) else { return 2 };
    if Path::new(dir) != own_dir {
        return 2;
    }
    let tx = Transaction::load(&own_dir);
    let log_name = format!("{}-helper.log", tx.as_ref().map_or("unknown", |t| t.id.as_str()));
    let helper = Helper { log: state::logs_dir(&own_dir).join(log_name), dir: own_dir, tx };
    let Ok(_lock) = lock(&helper.dir) else {
        helper.say("another helper holds the lock");
        return 3;
    };
    helper.say(&format!("helper {} for {}, waiting for process {pid}", env!("CARGO_PKG_VERSION"), cfg.product_id));
    run_helper(&cfg, &helper, pid)
}

#[cfg(not(windows))]
fn run_helper(_cfg: &Config, h: &Helper, _pid: u32) -> i32 {
    h.finish(Outcome::Refused, None, "MSI updates are Windows-only", None)
}

#[cfg(windows)]
fn run_helper(cfg: &Config, h: &Helper, pid: u32) -> i32 {
    use std::os::windows::fs::OpenOptionsExt as _;

    let Some(tx) = h.tx.clone() else {
        return h.finish(Outcome::Refused, None, "no prepared update", None);
    };
    if !crate::win::wait_for_process(pid, PARENT_TIMEOUT_MS) {
        return h.finish(Outcome::Cancelled, None, "the app did not close", None);
    }
    h.say("app closed");
    let checked = match recheck(cfg, &h.dir, &tx) {
        Ok(c) => c,
        Err(e) => return h.finish(Outcome::Refused, None, &e, None),
    };
    // Hold the MSI open, denying writes and deletes, from the hash check until msiexec is done.
    const FILE_SHARE_READ: u32 = 1;
    let mut held = match std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&tx.msi_path) {
        Ok(f) => f,
        Err(e) => return h.finish(Outcome::Refused, None, &format!("staged MSI: {e}"), None),
    };
    if let Err(e) = check_msi(cfg, &mut held, &tx, &checked) {
        return h.finish(Outcome::Refused, None, &e, None);
    }
    h.say("catalog, trust state, MSI hash, signature and tables checked again");
    let Some(system) = crate::win::system_dir() else {
        return h.finish(Outcome::Refused, None, "no system folder", None);
    };
    let msiexec = system.join("msiexec.exe");
    let msi_log = state::logs_dir(&h.dir).join(format!("{}-msi.log", tx.id));
    let mut running = tx.clone();
    running.stage = Stage::Installing;
    let _ = running.save(&h.dir);
    let args = msiexec_args(&tx.msi_path, &msi_log, tx.scope);
    h.say(&format!("running {} {:?}", msiexec.display(), args));
    let status = std::process::Command::new(&msiexec).args(&args).status();
    drop(held);
    let code = match status {
        Ok(s) => s.code().map_or(-1, i64::from),
        Err(e) => return h.finish(Outcome::InstallFailed, None, &format!("cannot run msiexec: {e}"), Some(msi_log)),
    };
    let (outcome, message) = classify_exit(code);
    h.say(&format!("msiexec exit code {code}"));
    if !matches!(outcome, Outcome::Healthy | Outcome::RebootRequired) {
        return h.finish(outcome, Some(code), message, Some(msi_log));
    }
    // What Windows Installer now has registered for the family.
    let installed = crate::win::installed_products(&checked.upgrade_code);
    let ok = installed.iter().any(|p| p.scope == tx.scope && p.version == tx.version);
    if !ok {
        let found: Vec<String> = installed.iter().map(|p| format!("{} ({:?})", p.version, p.scope)).collect();
        return h.finish(Outcome::InstallFailed, Some(code), &format!("installed version is {found:?}, expected {}", tx.version), Some(msi_log));
    }
    if outcome == Outcome::RebootRequired {
        return h.finish(outcome, Some(code), message, Some(msi_log));
    }
    match relaunch(cfg, &h.dir, &tx) {
        Ok(()) => h.finish(Outcome::Healthy, Some(code), message, Some(msi_log)),
        Err(e) => h.finish(Outcome::LaunchFailed, Some(code), &e, Some(msi_log)),
    }
}

/// What the helper establishes before touching the MSI.
#[cfg(windows)]
struct Checked {
    upgrade_code: String,
    package: crate::catalog::Package,
}

/// The catalog stored with the transaction must still verify, be the release the trust state
/// last accepted, and offer exactly this package for this build; the install scope must be the
/// one the product is installed in.
#[cfg(windows)]
fn recheck(cfg: &Config, dir: &Path, tx: &Transaction) -> Result<Checked, String> {
    use base64::Engine as _;
    let envelope = base64::engine::general_purpose::STANDARD.decode(&tx.envelope_base64).map_err(|e| format!("stored catalog: {e}"))?;
    let v = crate::catalog::verify(cfg, &envelope, chrono::Utc::now()).map_err(|e| e.to_string())?;
    if tx.channel != cfg.channel.as_str() || tx.source != cfg.base_url {
        return Err("the transaction is for another channel or source".into());
    }
    let trust = state::TrustState::load(dir);
    if trust.last(&tx.channel, &tx.source) != Some((v.manifest.release_id, v.payload_sha256)) || v.manifest.release_id != tx.release_id {
        return Err("the stored catalog is not the release last accepted".into());
    }
    if crate::catalog::hex(&v.payload_sha256) != tx.payload_sha256 {
        return Err("the stored catalog differs from the transaction".into());
    }
    let arch = crate::catalog::Arch::of_this_build().ok_or("unsupported architecture")?;
    let upgrade_code = cfg.upgrade_code(arch).ok_or("no MSI family for this architecture")?.to_owned();
    let package = v.manifest.packages.iter().find(|p| p.architecture == arch).ok_or("the catalog has no package for this architecture")?.clone();
    if package.sha256_hex() != tx.msi_sha256
        || package.bytes != tx.msi_bytes
        || package.version.to_string() != tx.version
        || package.upgrade_code != upgrade_code
    {
        return Err("the catalog's package differs from the prepared one".into());
    }
    let installed = crate::win::installed_products(&upgrade_code);
    match installed.as_slice() {
        [one] if one.scope == tx.scope => {}
        [] => return Err("the product is not installed".into()),
        [_] => return Err("the product's install scope changed".into()),
        _ => return Err("more than one copy of the product is installed".into()),
    }
    Ok(Checked { upgrade_code, package })
}

/// Length and SHA-256 read through the held handle, then Authenticode, the publisher and the
/// MSI tables.
#[cfg(windows)]
fn check_msi(cfg: &Config, held: &mut std::fs::File, tx: &Transaction, checked: &Checked) -> Result<(), String> {
    use sha2::Digest as _;
    use std::io::Read as _;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = held.read(&mut buf).map_err(|e| format!("staged MSI: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hasher.update(&buf[..n]);
    }
    if total != checked.package.bytes || hasher.finalize().as_slice() != checked.package.sha256 {
        return Err("the staged MSI changed since it was downloaded".into());
    }
    verify_package_file(cfg, &tx.msi_path, &checked.package)
}

/// Authenticode with an allowed publisher, and MSI tables matching the package: family,
/// version and architecture. Used after the download and again by the helper.
#[cfg(windows)]
pub fn verify_package_file(cfg: &Config, path: &Path, package: &crate::catalog::Package) -> Result<(), String> {
    // Unsigned MSIs allowed: the signed catalog's SHA-256 is the check. A signature that is
    // there must still be valid, and from an allowed publisher when publishers are listed.
    if cfg.allow_unsigned {
        match crate::win::authenticode_if_signed(path).map_err(|e| format!("MSI signature: {e}"))? {
            Some(signer) if !cfg.publishers.is_empty() => check_publisher(cfg, &signer)?,
            Some(_) => {}
            None => log::info!("update: the MSI is unsigned, as the configuration allows"),
        }
    } else {
        let signer = crate::win::verify_authenticode(path).map_err(|e| format!("MSI signature: {e}"))?;
        check_publisher(cfg, &signer)?;
    }
    check_msi_tables(path, package)
}

#[cfg(windows)]
fn check_publisher(cfg: &Config, signer: &crate::win::Signer) -> Result<(), String> {
    let allowed = cfg
        .publishers
        .iter()
        .any(|p| p.subject.as_ref().is_none_or(|s| *s == signer.subject) && p.cert_sha256.as_ref().is_none_or(|h| *h == signer.cert_sha256));
    if !allowed {
        return Err(format!("MSI is signed by `{}` ({}), not an allowed publisher", signer.subject, signer.cert_sha256));
    }
    Ok(())
}

#[cfg(windows)]
fn check_msi_tables(path: &Path, package: &crate::catalog::Package) -> Result<(), String> {
    let info = crate::win::msi_info(path)?;
    if crate::catalog::normalize_guid(&info.upgrade_code).as_deref() != Some(package.upgrade_code.as_str()) {
        return Err(format!("MSI UpgradeCode {} differs from the catalog", info.upgrade_code));
    }
    if crate::version::Version::parse(&info.product_version) != Some(package.version) {
        return Err(format!("MSI ProductVersion {} differs from the catalog", info.product_version));
    }
    if info.architecture() != Some(package.architecture) {
        return Err(format!("MSI platform `{}` differs from the catalog", info.template));
    }
    Ok(())
}

/// Starts the installed app from the folder the MSI registered and waits for it to confirm.
#[cfg(windows)]
fn relaunch(cfg: &Config, dir: &Path, tx: &Transaction) -> Result<(), String> {
    let install = crate::win::install_dir(&cfg.install_dir_key, tx.scope).ok_or("the install folder is not registered")?;
    let exe = install.join(&cfg.exe_name);
    if !exe.is_file() {
        return Err(format!("{} is missing", exe.display()));
    }
    let confirm = state::confirm_file(dir, &tx.id);
    let _ = std::fs::remove_file(&confirm);
    let mut child = std::process::Command::new(&exe)
        .env(CONFIRM_ENV, &tx.id)
        .current_dir(&install)
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(CONFIRM_TIMEOUT_SECS);
    while std::time::Instant::now() < deadline {
        if let Ok(v) = std::fs::read_to_string(&confirm) {
            let _ = std::fs::remove_file(&confirm);
            return if v.trim() == tx.version { Ok(()) } else { Err(format!("the started app is version {}, expected {}", v.trim(), tx.version)) };
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("the new version exited before it was ready ({status})"));
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err(format!("the new version did not confirm it started within {CONFIRM_TIMEOUT_SECS} s"))
}

#[cfg(test)]
mod tests {
    use super::{Outcome, Scope, classify_exit, msiexec_args, valid_tx_id};
    use std::path::Path;

    #[test]
    fn exit_codes_and_arguments() {
        assert_eq!(classify_exit(0).0, Outcome::Healthy);
        assert_eq!(classify_exit(3010).0, Outcome::RebootRequired);
        assert_eq!(classify_exit(1641).0, Outcome::RebootRequired);
        assert_eq!(classify_exit(1602).0, Outcome::Cancelled);
        assert_eq!(classify_exit(1618).0, Outcome::Busy);
        assert_eq!(classify_exit(1603).0, Outcome::InstallFailed);
        let a = msiexec_args(Path::new("C:/s/a.msi"), Path::new("C:/s/a.log"), Scope::Machine);
        assert_eq!(a.len(), 7);
        assert_eq!(a[6], "ALLUSERS=1");
        assert_eq!(msiexec_args(Path::new("a.msi"), Path::new("a.log"), Scope::User).len(), 6);
        assert!(valid_tx_id("20261204T000000-0a1b2c3d4e5f"));
        assert!(!valid_tx_id("../x"));
    }
}
