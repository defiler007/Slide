// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Installs and removes the service. Needs admin; Arke launches it through a UAC prompt.
//!
//! Safeguards:
//! - The binary is copied to `%ProgramFiles%\Slide` (admin-writable only) and the service points
//!   at that copy. A SYSTEM service running from a user-writable path could be swapped out for
//!   privilege escalation.
//! - Demand start only (not at boot); it exits on its own when idle.
//! - The token keeps only `SeChangeNotifyPrivilege`; every other privilege is dropped.
//! - Service ACL: only the users named at install can start it; everyone else can only query.
//! - Uninstall removes the registration and the copied binary.
//!
//! Up to 0.20.0 the service had the name of Arke's. One that is there under that name goes on
//! working ([`crate::client`]) until the next install, which asks for approval anyway, puts one under
//! Slide's own name in its place. Under Arke's name only a service that runs Slide's program is
//! touched ([`is_slides`]).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::proto::{OLD_SERVICE_NAME, SERVICE_NAME};
use crate::sec::{SecurityDescriptor, is_plain_sid};
use arke_core::wide;
use windows::Win32::Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE, HANDLE};
use windows::Win32::Security::DACL_SECURITY_INFORMATION;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, ControlService, CreateServiceW, DeleteService,
    ENUM_SERVICE_TYPE, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
    QueryServiceStatus, QueryServiceStatusEx, SC_HANDLE, SC_MANAGER_CONNECT,
    SC_MANAGER_CREATE_SERVICE, SC_STATUS_PROCESS_INFO, SERVICE_ALL_ACCESS,
    SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, SERVICE_CONTROL_STOP,
    SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL,
    SERVICE_REQUIRED_PRIVILEGES_INFOW, SERVICE_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
    SERVICE_WIN32_OWN_PROCESS, SetServiceObjectSecurity,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
use windows::core::{Owned, PCWSTR, PWSTR};

/// Not "Slide Index", as up to 0.20.0: Windows has no two services with one display name, and the old
/// one is there until the new one is.
const DISPLAY_NAME: &str = "Slide Search Index";
const DESCRIPTION: &str = "Lets Slide see file changes on NTFS drives instantly, including \
    changes made while Slide was closed (reads the change journal; never reads file contents). \
    Installed only when you choose it in Slide; remove it there.";

/// A service or service control manager handle, closed when dropped.
struct Handle(Owned<SC_HANDLE>);

impl Handle {
    /// Takes ownership of `handle`.
    ///
    /// # Safety
    /// `handle` is an open service handle that nothing else closes.
    unsafe fn new(handle: SC_HANDLE) -> Self {
        // SAFETY: the caller hands over sole ownership of an open handle.
        Self(unsafe { Owned::new(handle) })
    }
}

/// Why installing or removing the service failed. Display is the text printed by the CLI.
#[derive(Debug, thiserror::Error)]
pub(crate) enum InstallError {
    /// `--user` is not a plain SID.
    #[error("not a SID: {user}")]
    NotSid {
        /// The rejected value.
        user: String,
    },
    /// The Program Files folder could not be located.
    #[error("cannot find Program Files")]
    NoProgramFiles,
    /// The service control manager could not be opened.
    #[error("{source}")]
    Manager {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The existing service could not be opened.
    #[error("{source}")]
    OpenService {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The stop request was refused.
    #[error("{source}")]
    Stop {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The service status could not be read while waiting for it to stop.
    #[error("{source}")]
    QueryStatus {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The service was still running after the stop timeout.
    #[error("the service did not stop")]
    StopTimeout,
    /// The running executable's path is unknown.
    #[error("{source}")]
    CurrentExe {
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The install folder could not be created.
    #[error("{}: {source}", .path.display())]
    CreateDir {
        /// The install folder.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The binary could not be copied to the install folder.
    #[error("{}: {source}", .path.display())]
    Copy {
        /// The copy's destination.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The service could not be registered.
    #[error("{source}")]
    Create {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The existing registration could not be updated.
    #[error("{source}")]
    ChangeConfig {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The description could not be set.
    #[error("{source}")]
    Describe {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The required privileges could not be set.
    #[error("{source}")]
    Privileges {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The service ACL could not be built.
    #[error("{source}")]
    Sddl {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The service ACL could not be applied.
    #[error("{source}")]
    SetSecurity {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The registration could not be deleted.
    #[error("{source}")]
    Delete {
        /// Underlying error.
        #[source]
        source: windows::core::Error,
    },
    /// The installed binary could not be removed.
    #[error("{}: {source}", .path.display())]
    RemoveBinary {
        /// The installed binary.
        path: PathBuf,
        /// Underlying error.
        #[source]
        source: std::io::Error,
    },
}

/// The service's program file.
const PROGRAM: &str = "slide-indexd.exe";

/// `%ProgramFiles%\Slide\slide-indexd.exe`. The location comes from the system, not environment
/// variables: users can change those and point a SYSTEM service at their own folder.
pub(crate) fn install_path() -> Option<PathBuf> {
    // SAFETY: the string is allocated by the system and freed with CoTaskMemFree below.
    let raw =
        unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KNOWN_FOLDER_FLAG(0), None) }.ok()?;
    // SAFETY: raw is a valid NUL-terminated string.
    let dir = unsafe { raw.to_string() }.ok();
    // SAFETY: raw was allocated by SHGetKnownFolderPath.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    Some(PathBuf::from(dir?).join("Slide").join(PROGRAM))
}

fn manager(access: u32) -> Result<Handle, InstallError> {
    // SAFETY: the local service control manager; no pointers.
    let manager = unsafe { OpenSCManagerW(None, None, access) }
        .map_err(|source| InstallError::Manager { source })?;
    // SAFETY: OpenSCManagerW returned a new handle that only the caller holds.
    Ok(unsafe { Handle::new(manager) })
}

fn open(manager: &Handle, name: &str) -> Result<Option<Handle>, InstallError> {
    let name = wide(name);
    // SAFETY: name is NUL-terminated and valid for the call.
    match unsafe { OpenServiceW(*manager.0, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS) } {
        Ok(h) => {
            // SAFETY: OpenServiceW returned a new handle that only the caller holds.
            Ok(Some(unsafe { Handle::new(h) }))
        }
        Err(err) if err.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
        Err(source) => Err(InstallError::OpenService { source }),
    }
}

/// How long stopping the service may take, including its process exiting.
const STOP_TIMEOUT: Duration = Duration::from_secs(15);

/// A process handle, closed when dropped.
struct Process(Owned<HANDLE>);

/// The running service's process, to wait for it to exit.
fn service_process(service: &Handle) -> Option<Process> {
    let mut info = [0u8; size_of::<SERVICE_STATUS_PROCESS>()];
    let mut needed = 0u32;
    // SAFETY: info is a writable buffer of the size passed; needed is a valid out pointer.
    unsafe {
        QueryServiceStatusEx(
            *service.0,
            SC_STATUS_PROCESS_INFO,
            Some(&mut info),
            &raw mut needed,
        )
    }
    .ok()?;
    // SAFETY: the call filled info with a SERVICE_STATUS_PROCESS (read unaligned from bytes).
    let pid = unsafe {
        info.as_ptr()
            .cast::<SERVICE_STATUS_PROCESS>()
            .read_unaligned()
    }
    .dwProcessId;
    if pid == 0 {
        return None;
    }
    // SAFETY: plain Win32 call; no pointers.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok()?;
    // SAFETY: OpenProcess returned a new handle that only the returned Process holds.
    Some(Process(unsafe { Owned::new(process) }))
}

/// Stops the service and waits until its process has exited. The service reports stopped before
/// that, while its process still has the program file open, so replacing the file right after
/// fails (in use).
fn stop(service: &Handle) -> Result<(), InstallError> {
    let process = service_process(service);
    let mut status = SERVICE_STATUS::default();
    // SAFETY: service is a valid handle; status is a valid out pointer.
    match unsafe { ControlService(*service.0, SERVICE_CONTROL_STOP, &raw mut status) } {
        Ok(()) => {}
        Err(err) if err.code() == ERROR_SERVICE_NOT_ACTIVE.to_hresult() => return Ok(()),
        Err(source) => return Err(InstallError::Stop { source }),
    }
    let started = Instant::now();
    while started.elapsed() < STOP_TIMEOUT {
        // SAFETY: as above.
        unsafe { QueryServiceStatus(*service.0, &raw mut status) }
            .map_err(|source| InstallError::QueryStatus { source })?;
        if status.dwCurrentState == SERVICE_STOPPED {
            if let Some(process) = process {
                let left = STOP_TIMEOUT.saturating_sub(started.elapsed());
                let ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX);
                // Ignored: when the wait fails or times out, replacing the file is retried while
                // it is in use (`retry_in_use`).
                // SAFETY: the handle has synchronize access and is open.
                let _ = unsafe { WaitForSingleObject(*process.0, ms) };
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(InstallError::StopTimeout)
}

/// Runs `op` until it succeeds, retrying for up to 5 seconds while the file is still in use (a
/// process that has just exited, or a virus scanner looking at the file).
fn retry_in_use(mut op: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let started = Instant::now();
    loop {
        match op() {
            Err(e)
                if e.kind() != std::io::ErrorKind::NotFound
                    && started.elapsed() < Duration::from_secs(5) =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

/// Whether a service with this command line runs Slide's program: Arke's runs its own.
pub(crate) fn is_slides(command: &str) -> bool {
    let command = command.trim_start();
    let program = command.strip_prefix('"').map_or_else(
        || command.split_whitespace().next().unwrap_or_default(),
        |rest| rest.split('"').next().unwrap_or_default(),
    );
    let name = program.rsplit(['\\', '/']).next().unwrap_or_default();
    name.eq_ignore_ascii_case(PROGRAM)
}

/// The command line `service` is registered with; empty when it can't be read.
pub(crate) fn command_of(service: SC_HANDLE) -> String {
    let mut needed = 0u32;
    // Ignored: without a buffer this call fails by design; it only reports the size needed, and
    // `needed` is checked below.
    // SAFETY: the first call only asks for the required size.
    let _ = unsafe { QueryServiceConfigW(service, None, 0, &raw mut needed) };
    if needed == 0 || needed > 64 * 1024 {
        return String::new();
    }
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    let config = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: buf holds at least `needed` bytes, is suitably aligned and valid for the call.
    if unsafe { QueryServiceConfigW(service, Some(config), needed, &raw mut needed) }.is_err() {
        return String::new();
    }
    // SAFETY: the call succeeded, so config points to a QUERY_SERVICE_CONFIGW in buf.
    let binary_path = unsafe { (*config).lpBinaryPathName };
    // SAFETY: the config's string pointers point into buf, which is still alive, and the
    // strings are NUL-terminated.
    unsafe { binary_path.to_string() }.unwrap_or_default()
}

/// The `--allow <SID>` values in a command line.
pub(crate) fn parse_allowed(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut words = command.split_whitespace();
    while let Some(w) = words.next() {
        if w == "--allow"
            && let Some(sid) = words.next()
            && is_plain_sid(sid)
            && !out.iter().any(|s: &String| s == sid)
        {
            out.push(sid.to_string());
        }
    }
    out
}

pub(crate) fn command_line(exe: &Path, allowed: &[String]) -> String {
    // Single exe: `"...\slide-indexd.exe" --indexd run ...` (that file is a copy of slide.exe).
    let mut cmd = match crate::cli::prefix() {
        Some(prefix) => format!("\"{}\" {prefix} run", exe.display()),
        None => format!("\"{}\" run", exe.display()),
    };
    for sid in allowed {
        cmd.push_str(" --allow ");
        cmd.push_str(sid);
    }
    cmd
}

/// Service ACL: full control for SYSTEM and admins, query only for interactive users, and
/// allowed users can also start it.
pub(crate) fn service_sddl(allowed: &[String]) -> String {
    let mut sddl = String::from(
        "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWLOCRRC;;;IU)",
    );
    for sid in allowed {
        // RP = start, LC = query status, CC = query config, LO = interrogate
        let _ = write!(sddl, "(A;;CCLCSWRPLOCRRC;;;{sid})");
    }
    sddl
}

/// What installing and removing does to this PC; tests have one of their own.
trait Services {
    /// The command line of the service `name`; `None` when there is none.
    fn command(&self, name: &str) -> Result<Option<String>, InstallError>;
    /// Stops the service `name` and waits until its process has exited.
    fn stop(&self, name: &str) -> Result<(), InstallError>;
    /// Creates the service `name`, or changes the one there, to run the program for `allowed`.
    fn set(&self, name: &str, allowed: &[String]) -> Result<(), InstallError>;
    fn delete(&self, name: &str) -> Result<(), InstallError>;
    /// Copies this program to where the service runs it.
    fn put_program(&self) -> Result<(), InstallError>;
    fn remove_program(&self) -> Result<(), InstallError>;
}

pub(crate) fn install(user: &str) -> Result<(), InstallError> {
    install_in(
        &Pc::open(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?,
        user,
    )
}

fn install_in(pc: &dyn Services, user: &str) -> Result<(), InstallError> {
    if !is_plain_sid(user) {
        return Err(InstallError::NotSid {
            user: user.to_string(),
        });
    }
    let existing = slides(pc)?;
    let mut allowed: Vec<String> = Vec::new();
    let known = existing
        .iter()
        .flat_map(|(_, command)| parse_allowed(command));
    for sid in known.chain([user.to_owned()]) {
        if !allowed.contains(&sid) {
            allowed.push(sid);
        }
    }
    // They run the file that is replaced now.
    for (name, _) in &existing {
        pc.stop(name)?;
    }
    pc.put_program()?;
    pc.set(SERVICE_NAME, &allowed)?;
    if existing.iter().any(|(name, _)| *name == OLD_SERVICE_NAME) {
        // Slide may have started it again since. If it can't be deleted nobody uses it any more,
        // and the next install or removal tries again.
        let gone = pc
            .stop(OLD_SERVICE_NAME)
            .and_then(|()| pc.delete(OLD_SERVICE_NAME));
        if let Err(err) = gone {
            log::warn!("the service with the old name stays: {err}");
        }
    }
    Ok(())
}

pub(crate) fn uninstall() -> Result<(), InstallError> {
    uninstall_in(&Pc::open(SC_MANAGER_CONNECT)?)
}

fn uninstall_in(pc: &dyn Services) -> Result<(), InstallError> {
    for (name, _) in slides(pc)? {
        pc.stop(name)?;
        pc.delete(name)?;
    }
    pc.remove_program()
}

/// Slide's services on this PC and their command lines.
fn slides(pc: &dyn Services) -> Result<Vec<(&'static str, String)>, InstallError> {
    let mut found = Vec::new();
    if let Some(command) = pc.command(SERVICE_NAME)? {
        found.push((SERVICE_NAME, command));
    }
    if let Some(command) = pc
        .command(OLD_SERVICE_NAME)?
        .filter(|command| is_slides(command))
    {
        found.push((OLD_SERVICE_NAME, command));
    }
    Ok(found)
}

/// This PC.
struct Pc(Handle);

impl Pc {
    fn open(access: u32) -> Result<Self, InstallError> {
        manager(access).map(Self)
    }
}

impl Services for Pc {
    fn command(&self, name: &str) -> Result<Option<String>, InstallError> {
        let service = open(&self.0, name)?;
        Ok(service.map(|service| command_of(*service.0)))
    }

    fn stop(&self, name: &str) -> Result<(), InstallError> {
        open(&self.0, name)?.map_or(Ok(()), |service| stop(&service))
    }

    fn set(&self, name: &str, allowed: &[String]) -> Result<(), InstallError> {
        let target = install_path().ok_or(InstallError::NoProgramFiles)?;
        let command = wide(command_line(&target, allowed));
        let display = wide(DISPLAY_NAME);
        let service = if let Some(service) = open(&self.0, name)? {
            // SAFETY: the strings are NUL-terminated and valid for the call; other fields kept.
            unsafe {
                ChangeServiceConfigW(
                    *service.0,
                    ENUM_SERVICE_TYPE(SERVICE_WIN32_OWN_PROCESS.0),
                    SERVICE_DEMAND_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(command.as_ptr()),
                    None,
                    None,
                    None,
                    None,
                    None,
                    PCWSTR(display.as_ptr()),
                )
            }
            .map_err(|source| InstallError::ChangeConfig { source })?;
            service
        } else {
            let name = wide(name);
            // SAFETY: strings are NUL-terminated and valid for the call; no account = LocalSystem.
            let h = unsafe {
                CreateServiceW(
                    *self.0.0,
                    PCWSTR(name.as_ptr()),
                    PCWSTR(display.as_ptr()),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_DEMAND_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(command.as_ptr()),
                    None,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .map_err(|source| InstallError::Create { source })?;
            // SAFETY: CreateServiceW returned a new handle that only this function holds.
            unsafe { Handle::new(h) }
        };
        harden(&service, allowed)
    }

    fn delete(&self, name: &str) -> Result<(), InstallError> {
        let Some(service) = open(&self.0, name)? else {
            return Ok(());
        };
        // SAFETY: service has DELETE access (SERVICE_ALL_ACCESS).
        unsafe { DeleteService(*service.0) }.map_err(|source| InstallError::Delete { source })
    }

    fn put_program(&self) -> Result<(), InstallError> {
        let target = install_path().ok_or(InstallError::NoProgramFiles)?;
        // Copy to an admin-only location.
        let me = std::env::current_exe().map_err(|source| InstallError::CurrentExe { source })?;
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|source| InstallError::CreateDir {
                path: dir.to_path_buf(),
                source,
            })?;
        }
        let same = me
            .canonicalize()
            .ok()
            .zip(target.canonicalize().ok())
            .is_some_and(|(a, b)| a == b);
        if !same {
            retry_in_use(|| std::fs::copy(&me, &target).map(|_| ())).map_err(|source| {
                InstallError::Copy {
                    path: target.clone(),
                    source,
                }
            })?;
        }
        Ok(())
    }

    fn remove_program(&self) -> Result<(), InstallError> {
        let Some(target) = install_path() else {
            return Ok(());
        };
        let me = std::env::current_exe()
            .ok()
            .and_then(|p| p.canonicalize().ok());
        let running_from_target = me.is_some_and(|me| target.canonicalize().ok() == Some(me));
        if target.exists() && !running_from_target {
            match retry_in_use(|| std::fs::remove_file(&target)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(InstallError::RemoveBinary {
                        path: target,
                        source: e,
                    });
                }
                _ => {}
            }
        }
        // Remove the folder only if empty (the user may have put things there).
        if let Some(dir) = target.parent() {
            let _ = std::fs::remove_file(dir.join("indexd.log"));
            let _ = std::fs::remove_dir(dir);
        }
        Ok(())
    }
}

/// Description, privileges and ACL: the service gets only what it needs.
fn harden(service: &Handle, allowed: &[String]) -> Result<(), InstallError> {
    let mut description = wide(DESCRIPTION);
    let info = SERVICE_DESCRIPTIONW {
        lpDescription: PWSTR(description.as_mut_ptr()),
    };
    // SAFETY: info and the string it points to are valid for the call.
    unsafe {
        ChangeServiceConfig2W(
            *service.0,
            SERVICE_CONFIG_DESCRIPTION,
            Some((&raw const info).cast()),
        )
    }
    .map_err(|source| InstallError::Describe { source })?;

    // Keep only the required privilege (the string list ends with two NULs).
    let mut privileges: Vec<u16> = "SeChangeNotifyPrivilege"
        .encode_utf16()
        .chain([0, 0])
        .collect();
    let info = SERVICE_REQUIRED_PRIVILEGES_INFOW {
        pmszRequiredPrivileges: PWSTR(privileges.as_mut_ptr()),
    };
    // SAFETY: info and the string it points to are valid for the call.
    unsafe {
        ChangeServiceConfig2W(
            *service.0,
            SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO,
            Some((&raw const info).cast()),
        )
    }
    .map_err(|source| InstallError::Privileges { source })?;

    let sd = SecurityDescriptor::from_sddl(&service_sddl(allowed))
        .map_err(|source| InstallError::Sddl { source })?;
    // SAFETY: service has WRITE_DAC (SERVICE_ALL_ACCESS); sd is valid for the call.
    unsafe { SetServiceObjectSecurity(*service.0, DACL_SECURITY_INFORMATION, sd.0) }
        .map_err(|source| InstallError::SetSecurity { source })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The update copies over the service's program right after it stops; the file may stay in
    /// use for a moment.
    #[test]
    fn a_file_in_use_for_a_moment_is_still_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp_dir = tempfile::tempdir().unwrap();
        let dir = tmp_dir.path().to_path_buf();
        let target = dir.join("slide-indexd.exe");
        let source = dir.join("new.exe");
        std::fs::write(&target, b"old").unwrap();
        std::fs::write(&source, b"new").unwrap();
        // Open with no sharing, as a running program's image is.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&target)
            .unwrap();
        assert!(std::fs::copy(&source, &target).is_err(), "in use");
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(held);
        });
        retry_in_use(|| std::fs::copy(&source, &target).map(|_| ())).unwrap();
        release.join().unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        // A missing file is not waited for.
        let started = Instant::now();
        let gone = retry_in_use(|| std::fs::remove_file(dir.join("missing.exe")));
        assert_eq!(gone.unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    const ME: &str = "S-1-5-21-1-2-3-1001";
    const YOU: &str = "S-1-5-21-1-2-3-1002";
    /// How 0.20.0 registered the service, and how Arke does.
    const OLD: &str =
        r#""C:\Program Files\Slide\slide-indexd.exe" --indexd run --allow S-1-5-21-1-2-3-1002"#;
    const ARKES: &str =
        r#""C:\Program Files\Arke\arke-indexd.exe" --indexd run --allow S-1-5-21-1-2-3-1002"#;

    /// A PC in memory: its services by name, and what was done, in order.
    #[derive(Default)]
    struct Fake {
        services: std::cell::RefCell<std::collections::BTreeMap<String, String>>,
        done: std::cell::RefCell<Vec<String>>,
        refuses_new: bool,
    }

    impl Fake {
        fn with(services: &[(&str, &str)]) -> Self {
            let fake = Self::default();
            for (name, command) in services {
                let mut all = fake.services.borrow_mut();
                all.insert((*name).to_owned(), (*command).to_owned());
            }
            fake
        }

        /// The names of the services, and the line of `name`.
        fn names(&self) -> Vec<String> {
            self.services.borrow().keys().cloned().collect()
        }

        fn line(&self, name: &str) -> Option<String> {
            self.services.borrow().get(name).cloned()
        }

        fn note(&self, what: &str) {
            self.done.borrow_mut().push(what.to_owned());
        }
    }

    impl Services for Fake {
        fn command(&self, name: &str) -> Result<Option<String>, InstallError> {
            Ok(self.line(name))
        }

        fn stop(&self, name: &str) -> Result<(), InstallError> {
            self.note(&format!("stop {name}"));
            Ok(())
        }

        fn set(&self, name: &str, allowed: &[String]) -> Result<(), InstallError> {
            if self.refuses_new {
                return Err(InstallError::StopTimeout);
            }
            self.note(&format!("set {name}"));
            let line = command_line(
                Path::new(r"C:\Program Files\Slide\slide-indexd.exe"),
                allowed,
            );
            self.services.borrow_mut().insert(name.to_owned(), line);
            Ok(())
        }

        fn delete(&self, name: &str) -> Result<(), InstallError> {
            self.note(&format!("delete {name}"));
            self.services.borrow_mut().remove(name);
            Ok(())
        }

        fn put_program(&self) -> Result<(), InstallError> {
            self.note("program");
            Ok(())
        }

        fn remove_program(&self) -> Result<(), InstallError> {
            self.note("no program");
            Ok(())
        }
    }

    /// The service of Slide up to 0.20.0 makes room for one with a name of its own, with the
    /// accounts it was for, and there is one at every step.
    #[test]
    fn installing_replaces_the_service_with_the_old_name() {
        let pc = Fake::with(&[("ArkeIndex", OLD)]);
        install_in(&pc, ME).unwrap();
        assert_eq!(pc.names(), ["SlideIndex"]);
        assert_eq!(parse_allowed(&pc.line("SlideIndex").unwrap()), [YOU, ME]);
        assert_eq!(
            *pc.done.borrow(),
            [
                "stop ArkeIndex",
                "program",
                "set SlideIndex",
                "stop ArkeIndex",
                "delete ArkeIndex"
            ]
        );
        // The next time there is only the new one.
        pc.done.borrow_mut().clear();
        install_in(&pc, ME).unwrap();
        assert_eq!(
            *pc.done.borrow(),
            ["stop SlideIndex", "program", "set SlideIndex"]
        );

        let refusing = Fake {
            refuses_new: true,
            ..Fake::with(&[("ArkeIndex", OLD)])
        };
        assert!(install_in(&refusing, ME).is_err());
        assert_eq!(
            refusing.line("ArkeIndex").as_deref(),
            Some(OLD),
            "still there"
        );
    }

    /// Arke's service is never stopped, changed or deleted, nor are its accounts taken over.
    #[test]
    fn a_service_of_arkes_is_left_alone() {
        let pc = Fake::with(&[("ArkeIndex", ARKES)]);
        install_in(&pc, ME).unwrap();
        assert_eq!(pc.names(), ["ArkeIndex", "SlideIndex"]);
        assert_eq!(parse_allowed(&pc.line("SlideIndex").unwrap()), [ME]);
        uninstall_in(&pc).unwrap();
        assert_eq!(pc.names(), ["ArkeIndex"]);
        assert_eq!(pc.line("ArkeIndex").as_deref(), Some(ARKES));
        assert!(
            !pc.done
                .borrow()
                .iter()
                .any(|what| what.contains("ArkeIndex"))
        );
    }

    #[test]
    fn removing_takes_the_service_with_the_old_name_too() {
        let pc = Fake::with(&[("ArkeIndex", OLD)]);
        uninstall_in(&pc).unwrap();
        assert_eq!(pc.names(), [""; 0]);
        assert_eq!(
            *pc.done.borrow(),
            ["stop ArkeIndex", "delete ArkeIndex", "no program"]
        );
    }

    /// Windows refuses a second service with a display name that is taken, and the one with the old
    /// name is there while the new one is made.
    #[test]
    fn the_new_service_is_not_called_as_the_old_one() {
        assert_ne!(DISPLAY_NAME, "Slide Index");
        assert!(!DISPLAY_NAME.contains("Arke"));
    }

    #[test]
    fn slides_service_is_known_by_its_program() {
        for command in [
            OLD,
            r"C:\Tools\SLIDE-INDEXD.EXE run",
            r#""C:\Program Files\Slide\slide-indexd.exe""#,
        ] {
            assert!(is_slides(command), "{command}");
        }
        for command in [
            "",
            ARKES,
            r#""C:\Program Files\Slide\arke-indexd.exe" run"#,
            r#""C:\slide-indexd.exe\other.exe" run --allow slide-indexd.exe"#,
        ] {
            assert!(!is_slides(command), "{command}");
        }
    }

    #[test]
    fn command_line_round_trips_the_allowed_users() {
        let exe = Path::new(r"C:\Program Files\Slide\slide-indexd.exe");
        let cmd = command_line(exe, &[ME.into(), YOU.into()]);
        assert_eq!(
            cmd,
            format!(r#""C:\Program Files\Slide\slide-indexd.exe" run --allow {ME} --allow {YOU}"#)
        );
        assert_eq!(parse_allowed(&cmd), [ME, YOU]);
        assert_eq!(
            parse_allowed(&format!("x --allow {ME} --allow {ME} --allow WD --allow")),
            [ME],
            "duplicates and non-SIDs are dropped"
        );
    }

    #[test]
    fn service_rules_only_let_allowed_users_start_it() {
        let sddl = service_sddl(&[ME.into()]);
        assert!(sddl.contains(&format!("(A;;CCLCSWRPLOCRRC;;;{ME})")));
        // Interactive users lack RP (start).
        assert!(sddl.contains("(A;;CCLCSWLOCRRC;;;IU)"));
        assert!(SecurityDescriptor::from_sddl(&sddl).is_ok());
    }

    #[test]
    fn installs_under_program_files() {
        let p = install_path().unwrap();
        assert!(p.ends_with(r"Slide\slide-indexd.exe"));
        assert!(p.starts_with(std::env::var("ProgramFiles").unwrap()));
    }
}
