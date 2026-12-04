//! Windows calls: the MSI database and registration, Authenticode, the registry, processes.
//! The only module with `unsafe`; every block is a plain FFI call on owned buffers.
#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
    WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    WinVerifyTrust,
};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
    INSTALLPROPERTY_ASSIGNMENTTYPE, INSTALLPROPERTY_VERSIONSTRING, MSIDBOPEN_READONLY, MSIHANDLE, MsiCloseHandle, MsiDatabaseOpenViewW,
    MsiEnumRelatedProductsW, MsiGetProductInfoW, MsiGetSummaryInformationW, MsiOpenDatabaseW, MsiRecordGetStringW, MsiSummaryInfoGetPropertyW,
    MsiViewExecute, MsiViewFetch,
};
use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

use crate::state::Scope;

const ERROR_SUCCESS: u32 = 0;
const ERROR_MORE_DATA: u32 = 234;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const PID_TEMPLATE: u32 = 7;
/// VT_LPSTR, the summary property type of strings.
const VT_LPSTR: u32 = 30;

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn wstr(s: &str) -> Vec<u16> {
    wide(OsStr::new(s))
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

struct Msi(MSIHANDLE);

impl Drop for Msi {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { MsiCloseHandle(self.0) };
        }
    }
}

/// What an MSI file says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsiInfo {
    pub upgrade_code: String,
    pub product_version: String,
    /// The summary's Template: `x64;1033`, `Arm64;1033`, `Intel;1033`.
    pub template: String,
}

impl MsiInfo {
    pub fn architecture(&self) -> Option<crate::catalog::Arch> {
        let platform = self.template.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        match platform.as_str() {
            "x64" | "amd64" => Some(crate::catalog::Arch::X64),
            "arm64" => Some(crate::catalog::Arch::Arm64),
            _ => None,
        }
    }
}

fn record_string(rec: MSIHANDLE, field: u32) -> Result<String, String> {
    let mut buf = vec![0u16; 256];
    loop {
        let mut len = buf.len() as u32;
        let r = unsafe { MsiRecordGetStringW(rec, field, buf.as_mut_ptr(), &mut len) };
        match r {
            ERROR_SUCCESS => return Ok(from_wide(&buf)),
            ERROR_MORE_DATA => buf = vec![0u16; len as usize + 1],
            e => return Err(format!("MsiRecordGetString: {e}")),
        }
    }
}

fn property(db: &Msi, name: &str) -> Result<Option<String>, String> {
    // Property names here are fixed identifiers, never input.
    let query = wstr(&format!("SELECT `Value` FROM `Property` WHERE `Property` = '{name}'"));
    let mut view = Msi(0);
    let r = unsafe { MsiDatabaseOpenViewW(db.0, query.as_ptr(), &mut view.0) };
    if r != ERROR_SUCCESS {
        return Err(format!("MsiDatabaseOpenView: {r}"));
    }
    let r = unsafe { MsiViewExecute(view.0, 0) };
    if r != ERROR_SUCCESS {
        return Err(format!("MsiViewExecute: {r}"));
    }
    let mut rec = Msi(0);
    match unsafe { MsiViewFetch(view.0, &mut rec.0) } {
        ERROR_SUCCESS => Ok(Some(record_string(rec.0, 1)?)),
        ERROR_NO_MORE_ITEMS => Ok(None),
        e => Err(format!("MsiViewFetch: {e}")),
    }
}

/// Reads UpgradeCode, ProductVersion and the platform from an MSI, read-only.
pub fn msi_info(path: &Path) -> Result<MsiInfo, String> {
    let p = wide(path.as_os_str());
    let mut db = Msi(0);
    let r = unsafe { MsiOpenDatabaseW(p.as_ptr(), MSIDBOPEN_READONLY, &mut db.0) };
    if r != ERROR_SUCCESS {
        return Err(format!("cannot open the MSI database ({r})"));
    }
    let upgrade_code = property(&db, "UpgradeCode")?.ok_or("MSI has no UpgradeCode")?;
    let product_version = property(&db, "ProductVersion")?.ok_or("MSI has no ProductVersion")?;
    let mut si = Msi(0);
    let r = unsafe { MsiGetSummaryInformationW(db.0, std::ptr::null(), 0, &mut si.0) };
    if r != ERROR_SUCCESS {
        return Err(format!("MsiGetSummaryInformation: {r}"));
    }
    let mut buf = vec![0u16; 256];
    let mut len = buf.len() as u32;
    let mut kind = 0u32;
    let mut int = 0i32;
    let r = unsafe { MsiSummaryInfoGetPropertyW(si.0, PID_TEMPLATE, &mut kind, &mut int, std::ptr::null_mut(), buf.as_mut_ptr(), &mut len) };
    if r != ERROR_SUCCESS || kind != VT_LPSTR {
        return Err(format!("MSI summary Template ({r})"));
    }
    Ok(MsiInfo { upgrade_code, product_version, template: from_wide(&buf) })
}

/// A product of the family registered with Windows Installer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledProduct {
    pub product_code: String,
    pub version: String,
    pub scope: Scope,
}

fn product_info(product: &[u16], prop: *const u16) -> Option<String> {
    let mut buf = vec![0u16; 128];
    loop {
        let mut len = buf.len() as u32;
        let r = unsafe { MsiGetProductInfoW(product.as_ptr(), prop, buf.as_mut_ptr(), &mut len) };
        match r {
            ERROR_SUCCESS => return Some(from_wide(&buf)),
            ERROR_MORE_DATA => buf = vec![0u16; len as usize + 1],
            _ => return None,
        }
    }
}

/// Every product of an MSI family (`UpgradeCode`) installed for this user or the machine.
pub fn installed_products(upgrade_code: &str) -> Vec<InstalledProduct> {
    let code = wstr(upgrade_code);
    let mut out = Vec::new();
    for index in 0..64 {
        let mut buf = [0u16; 39];
        let r = unsafe { MsiEnumRelatedProductsW(code.as_ptr(), 0, index, buf.as_mut_ptr()) };
        if r != ERROR_SUCCESS {
            break;
        }
        let product = buf.to_vec();
        let Some(version) = product_info(&product, INSTALLPROPERTY_VERSIONSTRING) else {
            continue;
        };
        let scope = match product_info(&product, INSTALLPROPERTY_ASSIGNMENTTYPE).as_deref() {
            Some("1") => Scope::Machine,
            _ => Scope::User,
        };
        out.push(InstalledProduct { product_code: from_wide(&product), version, scope });
    }
    out
}

/// The signer of a file whose Authenticode signature Windows trusts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    pub subject: String,
    /// SHA-256 of the signer certificate (DER), lower-case hex.
    pub cert_sha256: String,
}

/// WinVerifyTrust on a file, no UI, revocation checked for the chain except the root; then the
/// leaf certificate of the first signer.
pub fn verify_authenticode(path: &Path) -> Result<Signer, String> {
    verify(path).map_err(trust_error)?
}

/// Like [`verify_authenticode`], but a file without any signature is `Ok(None)`. A signature that
/// is present but bad is still an error.
pub fn authenticode_if_signed(path: &Path) -> Result<Option<Signer>, String> {
    match verify(path) {
        Err(status) if status as u32 == TRUST_E_NOSIGNATURE => Ok(None),
        Err(status) => Err(trust_error(status)),
        Ok(signer) => signer.map(Some),
    }
}

const TRUST_E_NOSIGNATURE: u32 = 0x800B0100;

/// The WinVerifyTrust status if it is not success, else the signer lookup.
fn verify(path: &Path) -> Result<Result<Signer, String>, i32> {
    let p = wide(path.as_os_str());
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: p.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) };
    let signer = if status == 0 { Ok(signer_of(data.hWVTStateData)) } else { Err(status) };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) };
    signer
}

fn trust_error(status: i32) -> String {
    let code = status as u32;
    let what = match code {
        0x800B0100 => "the file is not signed",
        0x800B0109 => "the certificate chain ends in an untrusted root",
        0x80096010 => "the signature does not match the file",
        0x800B0101 => "the certificate has expired",
        0x800B010C => "the certificate was revoked",
        0x80092012 | 0x80092013 => "the revocation status could not be checked",
        0x800B0111 => "the publisher is explicitly distrusted",
        _ => "the signature is not trusted",
    };
    format!("{what} (0x{code:08X})")
}

fn signer_of(state: HANDLE) -> Result<Signer, String> {
    unsafe {
        let prov = WTHelperProvDataFromStateData(state);
        if prov.is_null() {
            return Err("no signer data".into());
        }
        let sgnr = WTHelperGetProvSignerFromChain(prov, 0, 0, 0);
        if sgnr.is_null() || (*sgnr).csCertChain == 0 || (*sgnr).pasCertChain.is_null() {
            return Err("no signer certificate".into());
        }
        let cert = (*(*sgnr).pasCertChain).pCert;
        if cert.is_null() || (*cert).pbCertEncoded.is_null() {
            return Err("no signer certificate".into());
        }
        let der = std::slice::from_raw_parts((*cert).pbCertEncoded, (*cert).cbCertEncoded as usize);
        let cert_sha256 = crate::catalog::hex(&crate::catalog::sha256(der));
        let mut buf = vec![0u16; 512];
        let n = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, std::ptr::null(), buf.as_mut_ptr(), buf.len() as u32);
        let subject = if n > 1 { from_wide(&buf) } else { String::new() };
        Ok(Signer { subject, cert_sha256 })
    }
}

fn reg_string(root: HKEY, key: &str, value: &str) -> Option<String> {
    let k = wstr(key);
    let v = wstr(value);
    let mut buf = vec![0u16; 1024];
    let mut bytes = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(root, k.as_ptr(), v.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut bytes) };
    (r == ERROR_SUCCESS).then(|| from_wide(&buf))
}

/// The install folder the MSI recorded (`InstallDir` under HKCU or HKLM).
pub fn install_dir(key: &str, scope: Scope) -> Option<PathBuf> {
    let root = match scope {
        Scope::User => HKEY_CURRENT_USER,
        Scope::Machine => HKEY_LOCAL_MACHINE,
    };
    reg_string(root, key, "InstallDir").filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// The Windows build number (`CurrentBuildNumber`, e.g. 26100).
pub fn windows_build() -> u32 {
    reg_string(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// `C:\Windows\System32`.
pub fn system_dir() -> Option<PathBuf> {
    let mut buf = vec![0u16; 260];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| PathBuf::from(from_wide(&buf)))
}

/// Waits for a process to exit; `true` when it has (or no longer exists).
pub fn wait_for_process(pid: u32, timeout_ms: u32) -> bool {
    let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if h.is_null() {
        return true;
    }
    let r = unsafe { WaitForSingleObject(h, timeout_ms) };
    unsafe { CloseHandle(h) };
    r == WAIT_OBJECT_0
}
