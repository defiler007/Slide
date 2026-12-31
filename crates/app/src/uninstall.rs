// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Removing Arke from this PC: Settings > About > "Remove Arke from this PC", or
//! `slide --uninstall [--keep-settings] [--quiet] [--dry-run]` for package managers and scripts.
//!
//! Steps, each reported; a failed step doesn't stop the rest:
//! 1. Quit the resident process (it holds the log and index files open).
//! 2. Remove the search service, if installed (administrator approval, `--indexd uninstall`).
//! 3. Hand folders back to File Explorer (`platform/windows/folder_handler.rs`); a kept settings
//!    file gets "Open folders in Arke" turned off.
//! 4. Remove the `.slide` file type (`platform/windows/file_type.rs`).
//! 5. Delete the Start menu and "Start with Windows" shortcuts.
//! 6. Delete saved SFTP/WebDAV passwords (Credential Manager, `Slide:...`; without an Arke also
//!    `Arke:...`, their names up to 0.20.0).
//! 7. Clear the taskbar jump list.
//! 8. Delete `%LOCALAPPDATA%\Slide` (index, log, downloaded updates) and, unless settings are
//!    kept, `%APPDATA%\Slide` (settings, workspaces, trusted host keys) and `%APPDATA%\Slide Reports`,
//!    those of Slide Reports.
//! 9. Delete the exe once this process has exited (a hidden `cmd` that retries until the file is
//!    free), unless Scoop or winget installed it: then the package manager owns it. A copy the
//!    installer put in place is left to its uninstaller, which runs this with `--quiet` first and
//!    then removes the files, the Start menu shortcut and the entry in Settings > Apps; "Remove
//!    Arke from this PC" starts that uninstaller instead.
//!
//! - An Arke this user has shares nothing with Slide. Only the passwords saved up to 0.20.0 have
//!   names that could be its: they stay while there is one.
//! - Another copy of Slide for this user (see [`SLIDE`]) shares the search service, the folder
//!   handler, saved passwords, the jump list and both data folders. While one is left, only this
//!   copy's exe (and what points at it: the folder handler, the `.slide` file type, the "Start with
//!   Windows" shortcut) goes, and only a resident process running this exe is asked to quit.
//! - Only Slide's own folders are deleted: a folder must be exactly `<base>\Slide` or
//!   `<base>\Slide Reports` under the expected base and never a drive root or a profile folder, otherwise it is refused.
//! - The app doesn't remove itself in-process: it starts `slide --uninstall --wait-pid <pid>` and
//!   quits, so nothing of its own is open while the files go. That process shows the summary.
//! - Without `--quiet`, the command line asks first in a message box (a GUI program can't read
//!   the terminal reliably) and shows the summary the same way; `--quiet` asks nothing and only
//!   prints. The administrator prompt for the search service can't be skipped.
//! - `ARKE_UNINSTALL_SANDBOX` (automated checks with a temporary profile) leaves out the steps that
//!   reach beyond the profile folders: the search service, saved passwords and the jump list.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::update::PackageManager;

/// `slide.exe --uninstall ...`
pub(crate) const ARG: &str = "--uninstall";
const KEEP_SETTINGS: &str = "--keep-settings";
const QUIET: &str = "--quiet";
const DRY_RUN: &str = "--dry-run";
/// Internal: the app that started the uninstall; waited for before anything is removed.
const WAIT_PID: &str = "--wait-pid";
/// Test-only: leave out steps that reach beyond the (temporary) profile folders.
const SANDBOX_ENV: &str = "ARKE_UNINSTALL_SANDBOX";

/// Command line options of `--uninstall`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) keep_settings: bool,
    pub(crate) quiet: bool,
    pub(crate) dry_run: bool,
    /// Started by the app, which already asked: wait for it to exit first.
    pub(crate) wait_pid: Option<u32>,
}

impl Options {
    /// Parses the arguments after `--uninstall`.
    pub(crate) fn parse(args: &[String]) -> Self {
        let mut options = Self::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                KEEP_SETTINGS => options.keep_settings = true,
                QUIET => options.quiet = true,
                DRY_RUN => options.dry_run = true,
                WAIT_PID => options.wait_pid = it.next().and_then(|p| p.parse().ok()),
                _ => {}
            }
        }
        options
    }
}

/// Where Slide Reports keeps its settings, in `%APPDATA%` (`settings_dir` in
/// `reports/app/src/main.rs`).
const REPORTS_FOLDER: &str = "Slide Reports";
/// What is the user's work in that folder: their templates, and reports that were open when Slide
/// Reports ended without saving them.
const REPORTS_WORK: [&str; 2] = ["Templates", "recovery"];

/// What the plan depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Machine {
    pub(crate) exe: PathBuf,
    pub(crate) appdata: Option<PathBuf>,
    pub(crate) local_appdata: Option<PathBuf>,
    /// The folder of Slide Reports in `appdata` ([`REPORTS_FOLDER`]), if there is one.
    pub(crate) reports: Option<PathBuf>,
    /// The package manager that owns the exe.
    pub(crate) manager: Option<PackageManager>,
    /// The installer put the exe here (`installer/slide.iss`); its uninstaller removes it.
    pub(crate) setup: bool,
    /// The search service is installed.
    pub(crate) service: bool,
    /// Only touch the profile folders and the exe (see `ARKE_UNINSTALL_SANDBOX`).
    pub(crate) sandbox: bool,
    /// Other copies of Slide this user keeps ([`Program::copies`]).
    pub(crate) others: Vec<PathBuf>,
    /// An Arke this user has. The passwords Slide saved up to 0.20.0 have the names Arke gives its
    /// own, so removing them would take them from it.
    pub(crate) arke: Option<PathBuf>,
    /// What every copy shares but that points at this exe, so it goes with it.
    pub(crate) ours: Ours,
}

/// Shared things that start this copy's exe (and not another copy's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one independent answer for each shared thing"
)]
pub(crate) struct Ours {
    /// The folder handler (folder verbs or Win+E).
    pub(crate) folder_handler: bool,
    /// The `.slide` file type.
    pub(crate) file_type: bool,
    /// The Start menu shortcut, or there is none.
    pub(crate) start_menu: bool,
    /// The "Start with Windows" shortcut, or there is none.
    pub(crate) startup: bool,
}

impl Machine {
    /// This PC, as seen from the environment. `service`: whether the search service is installed
    /// (the app already knows; the command line asks Windows).
    pub(crate) fn detect(service: bool) -> Option<Self> {
        let env = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let sandbox = std::env::var_os(SANDBOX_ENV).is_some();
        let exe = crate::paths::own_exe().ok()?;
        let appdata = env("APPDATA");
        // A shortcut that is missing or starts this exe is this copy's to remove.
        let ours = |link: PathBuf| {
            !link.exists()
                || crate::platform::windows::read_shortcut(&link)
                    .is_some_and(|(target, _)| crate::instance::same_file(&target, &exe))
        };
        let start_menu_ours = appdata
            .as_ref()
            .is_none_or(|a| ours(crate::platform::windows::start_menu_shortcut(a)));
        let startup_ours = appdata
            .as_ref()
            .is_none_or(|a| ours(crate::platform::windows::autostart_shortcut(a)));
        Some(Self {
            reports: appdata
                .as_ref()
                .map(|a| a.join(REPORTS_FOLDER))
                .filter(|folder| folder.is_dir()),
            others: SLIDE.copies(&exe),
            arke: ARKE.copies(&exe).into_iter().next(),
            ours: Ours {
                folder_handler: crate::platform::windows::folder_handler::handled_by_this_exe(),
                file_type: crate::platform::windows::file_type::opens_this_exe(),
                start_menu: start_menu_ours,
                startup: startup_ours,
            },
            appdata,
            local_appdata: env("LOCALAPPDATA"),
            manager: crate::update::package_manager(),
            setup: crate::update::installed_by_setup(),
            service: service && !sandbox,
            sandbox,
            exe,
        })
    }
}

/// The installers' entries in Settings > Apps: Slide's (`AppId` in `installer/slide.iss`), and
/// Arke's, which Slide had as well up to 0.20.0. The exe in the folder says which one it is.
const SETUP_UNINSTALL_KEYS: [&str; 2] = [
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{C34FE0C9-0C0C-45F7-B75A-601A000B2719}_is1",
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{3593FF9D-559F-4CAF-98F5-21A310C846D4}_is1",
];

/// A program whose copies are looked for.
struct Program {
    /// Its folder below `Programs`; in lower case the name of its exe and what Scoop calls it.
    name: &'static str,
    /// Its id with winget.
    winget: &'static str,
}

/// Other copies share the search service, the folder handler, saved passwords, the jump list and
/// the data folders with this one.
const SLIDE: Program = Program {
    name: "Slide",
    winget: "defiler007.Slide",
};

/// Uses the names Slide had for saved passwords up to 0.20.0.
const ARKE: Program = Program {
    name: "Arke",
    winget: "Koimsurai.Arke",
};

impl Program {
    /// The copies this user has besides `exe`: installed by the installer (for this user or for
    /// all users), by winget or by Scoop, in the usual per-user folder, or running now in this
    /// session (a portable copy). Only reads.
    fn copies(&self, exe: &Path) -> Vec<PathBuf> {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let setup: Vec<PathBuf> = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .into_iter()
            .flat_map(|root| SETUP_UNINSTALL_KEYS.map(|key| (root, key)))
            .filter_map(|(root, key)| {
                crate::platform::windows::read_reg_string(root, key, "InstallLocation")
            })
            .map(PathBuf::from)
            .collect();
        let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let mut candidates = self.places(&setup, env);
        candidates.extend(running().into_iter().filter(|path| self.is_exe(path)));
        distinct_others(exe, candidates)
    }

    /// Where the exes of installed copies are, if there are any. `setup`: the folders the installer
    /// says it used.
    fn places(&self, setup: &[PathBuf], env: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
        let lower = self.name.to_lowercase();
        let exe = format!("{lower}.exe");
        let mut places: Vec<PathBuf> = setup.iter().map(|dir| dir.join(&exe)).collect();
        if let Some(local) = env("LOCALAPPDATA") {
            places.push(local.join("Programs").join(self.name).join(&exe));
            // winget's portable install: Packages\<id>_<source>\<exe>
            if let Ok(dirs) = std::fs::read_dir(local.join(r"Microsoft\WinGet\Packages")) {
                let package = format!("{}_", self.winget);
                places.extend(
                    dirs.flatten()
                        .filter(|d| d.file_name().to_string_lossy().starts_with(&package))
                        .map(|d| d.path().join(&exe)),
                );
            }
        }
        let scoop_roots = [
            env("SCOOP"),
            env("SCOOP_GLOBAL"),
            env("USERPROFILE").map(|p| p.join("scoop")),
            env("ProgramData").map(|p| p.join("scoop")),
        ];
        places.extend(
            scoop_roots
                .into_iter()
                .flatten()
                .map(|root| root.join("apps").join(&lower).join("current").join(&exe)),
        );
        places
    }

    /// Whether `path` is named as a copy of this program is (`slide*.exe`): not its search service,
    /// nor Slide Reports.
    fn is_exe(&self, path: &Path) -> bool {
        let lower = |part: Option<&std::ffi::OsStr>| {
            part.map_or_default(|text| text.to_string_lossy().to_lowercase())
        };
        let stem = lower(path.file_stem());
        let rest = stem.strip_prefix(&self.name.to_lowercase());
        lower(path.extension()) == "exe"
            && rest.is_some_and(|rest| !matches!(rest, "-indexd" | "-reports"))
    }
}

/// `candidates` that are files, aren't `exe` and aren't listed twice.
fn distinct_others(exe: &Path, candidates: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    use crate::instance::same_file;
    let mut out: Vec<PathBuf> = Vec::new();
    for path in candidates {
        if path.is_file() && !same_file(&path, exe) && !out.iter().any(|o| same_file(o, &path)) {
            out.push(path);
        }
    }
    out
}

/// The exes of the processes in this session.
fn running() -> Vec<PathBuf> {
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let mut pids = vec![0u32; 4096];
    let mut used = 0u32;
    let bytes = u32::try_from(pids.len() * 4).unwrap_or(u32::MAX);
    // SAFETY: `pids` is writable for `bytes` bytes; `used` is a valid out pointer.
    if unsafe { EnumProcesses(pids.as_mut_ptr(), bytes, &raw mut used) }.is_err() {
        return Vec::new();
    }
    pids.truncate(used as usize / 4);
    let session = |pid: u32| {
        let mut id = 0u32;
        // SAFETY: valid out pointer.
        unsafe { ProcessIdToSessionId(pid, &raw mut id) }
            .is_ok()
            .then_some(id)
    };
    let mine = session(std::process::id());
    pids.into_iter()
        .filter(|&pid| pid != 0 && session(pid) == mine)
        .filter_map(crate::instance::process_exe)
        .collect()
}

/// Which shortcut a step deletes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shortcut {
    StartMenu,
    Startup,
}

/// One thing the uninstall does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    QuitArke,
    RemoveService,
    /// Hand folders back to File Explorer; with kept settings, also turn the setting off in this
    /// file.
    RestoreFolderHandler {
        settings: Option<PathBuf>,
    },
    /// `.slide` files no longer open with Slide.
    RemoveFileType,
    DeleteShortcut(Shortcut, PathBuf),
    /// `old_names`: also the ones saved up to 0.20.0, whose names an Arke uses.
    ForgetPasswords {
        old_names: bool,
    },
    ClearJumpList,
    /// `%LOCALAPPDATA%\Slide`: rebuilt by Arke, nothing of the user's.
    DeleteData(PathBuf),
    /// `%APPDATA%\Slide`: settings, workspaces, trusted host keys.
    DeleteSettings(PathBuf),
    /// `%APPDATA%\Slide Reports`, without what is the user's work in it ([`REPORTS_WORK`]).
    DeleteReports(PathBuf),
    KeepSettings(PathBuf),
    /// `%APPDATA%\Slide` kept although it was to be deleted: handing folders back failed, and the
    /// backup of what to put back is in it. Running the removal again can then finish (#360).
    KeepForRetry(PathBuf),
    DeleteExe(PathBuf),
    KeepExe(PackageManager),
    /// The installer's uninstaller removes the files and the Start menu shortcut.
    LeaveToSetup,
    /// Another copy of Arke stays, with everything it shares with this one.
    KeepShared(PathBuf),
}

/// The steps for this PC, in order.
pub(crate) fn plan(m: &Machine, keep_settings: bool) -> Vec<Step> {
    if let Some(other) = m.others.first() {
        return plan_with_other_copy(m, other);
    }
    let slide = |base: &PathBuf| base.join("Slide");
    let mut steps = vec![Step::QuitArke];
    if m.service {
        steps.push(Step::RemoveService);
    }
    steps.push(Step::RestoreFolderHandler {
        settings: m
            .appdata
            .as_ref()
            .filter(|_| keep_settings)
            .map(|a| slide(a).join("settings.json")),
    });
    steps.push(Step::RemoveFileType);
    if let Some(appdata) = &m.appdata {
        // The installer's own Start menu shortcut goes with its uninstaller.
        if !m.setup {
            steps.push(Step::DeleteShortcut(
                Shortcut::StartMenu,
                crate::platform::windows::start_menu_shortcut(appdata),
            ));
        }
        steps.push(Step::DeleteShortcut(
            Shortcut::Startup,
            crate::platform::windows::autostart_shortcut(appdata),
        ));
    }
    if !m.sandbox {
        steps.push(Step::ForgetPasswords {
            old_names: m.arke.is_none(),
        });
        steps.push(Step::ClearJumpList);
    }
    if let Some(local) = &m.local_appdata {
        steps.push(Step::DeleteData(slide(local)));
    }
    if let Some(appdata) = &m.appdata {
        steps.push(if keep_settings {
            Step::KeepSettings(slide(appdata))
        } else {
            Step::DeleteSettings(slide(appdata))
        });
        let reports = m.reports.as_ref().filter(|_| !keep_settings);
        steps.extend(reports.cloned().map(Step::DeleteReports));
    }
    steps.push(match m.manager {
        Some(manager) => Step::KeepExe(manager),
        None if m.setup => Step::LeaveToSetup,
        None => Step::DeleteExe(m.exe.clone()),
    });
    steps
}

/// [`plan`] while `other` (another copy of Arke) stays: only this copy and what points at it go.
fn plan_with_other_copy(m: &Machine, other: &Path) -> Vec<Step> {
    let mut steps = vec![Step::QuitArke, Step::KeepShared(other.to_path_buf())];
    if m.ours.folder_handler {
        // Folders go back to File Explorer, so the shared setting reads off; the other copy can
        // turn it on again for itself.
        steps.push(Step::RestoreFolderHandler {
            settings: m
                .appdata
                .as_ref()
                .map(|a| a.join("Slide").join("settings.json")),
        });
    }
    if m.ours.file_type {
        steps.push(Step::RemoveFileType);
    }
    if let Some(appdata) = &m.appdata {
        // Every copy uses the same shortcut names: only the ones that start this exe go.
        if !m.setup && m.ours.start_menu {
            steps.push(Step::DeleteShortcut(
                Shortcut::StartMenu,
                crate::platform::windows::start_menu_shortcut(appdata),
            ));
        }
        if m.ours.startup {
            steps.push(Step::DeleteShortcut(
                Shortcut::Startup,
                crate::platform::windows::autostart_shortcut(appdata),
            ));
        }
    }
    steps.push(match m.manager {
        Some(manager) => Step::KeepExe(manager),
        None if m.setup => Step::LeaveToSetup,
        None => Step::DeleteExe(m.exe.clone()),
    });
    steps
}

/// Why a path was not deleted.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refused {
    /// Not Arke's own folder (or file), so it is never deleted.
    #[error("{}", t!("uninstall.refused", path = .0.display().to_string()))]
    NotArke(PathBuf),
}

/// Checks that `folder` is Slide's own: `<base>\Slide` or `<base>\Slide Reports`, where `base` is an
/// absolute folder below a drive root and not the folder holding user profiles (`C:\Users`).
pub(crate) fn check_folder(folder: &Path) -> Result<(), Refused> {
    let refuse = || Refused::NotArke(folder.to_path_buf());
    let named_arke = folder
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("Slide") || n == REPORTS_FOLDER);
    let base = folder.parent().ok_or_else(refuse)?;
    let base_is_root = base.parent().is_none();
    let base_holds_profiles = base
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("Users"));
    let is_profile = std::env::var_os("USERPROFILE")
        .is_some_and(|p| arke_core::path::same(Path::new(&p), folder));
    if !folder.is_absolute() || !named_arke || base_is_root || base_holds_profiles || is_profile {
        return Err(refuse());
    }
    Ok(())
}

/// Checks that `exe` can go: an absolute `.exe` path the hidden `cmd` can quote safely.
fn check_exe(exe: &Path) -> Result<(), Refused> {
    let text = exe.to_string_lossy();
    let is_exe = exe
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !exe.is_absolute() || !is_exe || exe.parent().is_none() || text.contains(['%', '"']) {
        return Err(Refused::NotArke(exe.to_path_buf()));
    }
    Ok(())
}

/// The `cmd` command line that deletes `exe` (and `exe.old`, left by an update) once nothing runs
/// it: a running exe can't be deleted, so it retries every second for a minute.
fn delete_exe_command(exe: &Path) -> String {
    let exe = exe.display();
    format!(
        "/d /q /c for /l %i in (1,1,60) do @(del /f /q \"{exe}.old\" 2>nul & \
         if exist \"{exe}\" (del /f /q \"{exe}\" 2>nul & \
         if exist \"{exe}\" ping -n 2 127.0.0.1 >nul))"
    )
}

/// Starts the hidden `cmd` that deletes the exe after this process exits.
fn schedule_exe_deletion(exe: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    let system =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    std::process::Command::new(system.join("System32").join("cmd.exe"))
        .raw_arg(delete_exe_command(exe))
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
}

/// How a step went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Done, with an optional note (how many passwords, when the exe goes).
    Done(Option<String>),
    /// Nothing to do, and why.
    Skipped(String),
    Failed(String),
}

/// Ends every other process running `exe` (this one excepted) and returns how many: what is
/// left once the resident Arke has quit is context menu helpers finishing a command.
fn stop_other_copies(exe: &Path) -> usize {
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    };
    use windows::core::Owned;
    let mut pids = vec![0u32; 4096];
    let mut used = 0u32;
    let bytes = u32::try_from(pids.len() * 4).unwrap_or(u32::MAX);
    // SAFETY: `pids` is writable for `bytes` bytes; `used` is a valid out pointer.
    if unsafe { EnumProcesses(pids.as_mut_ptr(), bytes, &raw mut used) }.is_err() {
        return 0;
    }
    pids.truncate(used as usize / 4);
    let me = std::process::id();
    let mut stopped = 0;
    for pid in pids.into_iter().filter(|&p| p != 0 && p != me) {
        // SAFETY: plain Win32 call; no pointers.
        let Ok(process) = (unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        }) else {
            continue;
        };
        // SAFETY: OpenProcess returned a new handle that only this loop pass holds.
        let process = unsafe { Owned::new(process) };
        let mut buf = [0u16; 1024];
        let mut len = u32::try_from(buf.len()).unwrap_or(0);
        // SAFETY: `buf` is writable for `len` characters; the handle has query access.
        let named = unsafe {
            QueryFullProcessImageNameW(
                *process,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &raw mut len,
            )
        }
        .is_ok();
        let path = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
        if named && crate::instance::same_file(&path, exe) {
            // SAFETY: the handle has terminate access.
            let terminated = unsafe { TerminateProcess(*process, 1) };
            if terminated.is_ok() {
                // Ignored: the process is ending either way; this only gives it a moment to.
                // SAFETY: the handle has synchronize access.
                let _ = unsafe { WaitForSingleObject(*process, 3000) };
                stopped += 1;
            }
        }
    }
    stopped
}

/// Short description of a step, for the confirmation list and the summary.
pub(crate) fn label(step: &Step) -> String {
    let path = |p: &Path| p.display().to_string();
    match step {
        Step::QuitArke => t!("uninstall.step_quit"),
        Step::RemoveService => t!("uninstall.step_service"),
        Step::RestoreFolderHandler { .. } => t!("uninstall.step_takeover"),
        Step::RemoveFileType => t!("uninstall.step_file_type"),
        Step::DeleteShortcut(Shortcut::StartMenu, _) => t!("uninstall.step_start_menu"),
        Step::DeleteShortcut(Shortcut::Startup, _) => t!("uninstall.step_startup"),
        Step::ForgetPasswords { .. } => t!("uninstall.step_passwords"),
        Step::ClearJumpList => t!("uninstall.step_jump_list"),
        Step::DeleteData(p) => t!("uninstall.step_data", path = path(p)),
        Step::DeleteSettings(p) => t!("uninstall.step_settings", path = path(p)),
        Step::DeleteReports(p) => t!("uninstall.step_reports", path = path(p)),
        Step::KeepSettings(p) => t!("uninstall.step_keep_settings", path = path(p)),
        Step::KeepForRetry(p) => t!("uninstall.step_keep_for_retry", path = path(p)),
        Step::DeleteExe(p) => t!("uninstall.step_exe", path = path(p)),
        Step::KeepExe(m) => t!(
            "uninstall.step_keep_exe",
            manager = m.name(),
            command = m.uninstall_command()
        ),
        Step::LeaveToSetup => t!("uninstall.step_leave_to_setup"),
        Step::KeepShared(other) => t!("uninstall.step_keep_shared", path = path(other)),
    }
    .into_owned()
}

/// The step to run in place of `step`. When handing folders back failed earlier, the settings
/// folder holds the backup that step restores from, so it stays for running the removal again
/// instead of being deleted (#360).
fn after_restore(step: Step, restore_failed: bool) -> Step {
    match step {
        Step::DeleteSettings(folder) if restore_failed => Step::KeepForRetry(folder),
        other => other,
    }
}

fn io_error(err: &std::io::Error) -> Outcome {
    Outcome::Failed(err.to_string())
}

/// Runs one step. Blocking.
fn run_step(step: &Step, exe: &Path) -> Outcome {
    match step {
        Step::QuitArke => {
            use crate::instance::Quit;
            let quit = crate::instance::quit_resident_of(exe, Duration::from_secs(15));
            // A context menu helper that just ran a command stays a while after Arke quits
            // (`shell_host.rs`) and keeps the exe busy; Arke is going, so it goes too.
            let stopped = stop_other_copies(exe);
            if stopped > 0 {
                log::info!("uninstall: stopped {stopped} leftover Arke processes");
            }
            match quit {
                Quit::Gone => Outcome::Done(None),
                Quit::StillRunning => Outcome::Failed(t!("uninstall.still_running").into_owned()),
                Quit::OtherCopy(other) => Outcome::Skipped(
                    t!(
                        "uninstall.other_running",
                        path = other.display().to_string()
                    )
                    .into_owned(),
                ),
            }
        }
        Step::RemoveService => {
            match crate::platform::windows::run_elevated(exe, "--indexd uninstall") {
                Ok(0) => Outcome::Done(None),
                Ok(code) => Outcome::Failed(t!("uninstall.exit_code", code = code).into_owned()),
                Err(err) => Outcome::Failed(err.to_string()),
            }
        }
        Step::RestoreFolderHandler { settings } => {
            if let Err(err) = crate::platform::windows::folder_handler::restore_folder_handler() {
                return Outcome::Failed(err.to_string());
            }
            if settings
                .as_deref()
                .is_some_and(|path| !crate::settings::turn_off_takeover(path))
            {
                return Outcome::Failed(t!("uninstall.settings_unreadable").into_owned());
            }
            Outcome::Done(None)
        }
        Step::RemoveFileType => crate::platform::windows::file_type::unregister()
            .map_or_else(|e| Outcome::Failed(e.to_string()), |()| Outcome::Done(None)),
        Step::DeleteShortcut(_, path) => {
            if !path.exists() {
                return Outcome::Skipped(t!("uninstall.none").into_owned());
            }
            crate::platform::windows::remove_shortcut(path)
                .map_or_else(|e| io_error(&e), |()| Outcome::Done(None))
        }
        Step::ForgetPasswords { old_names } => match arke_remote::creds::forget_all(*old_names) {
            Ok(0) => Outcome::Skipped(t!("uninstall.none").into_owned()),
            Ok(n) => Outcome::Done(Some(tn!("uninstall.passwords_removed", n).into_owned())),
            Err(err) => Outcome::Failed(err.to_string()),
        },
        Step::ClearJumpList => {
            crate::platform::windows::jumplist::clear(crate::platform::windows::taskbar_app_id())
                .map_or_else(|e| Outcome::Failed(e.to_string()), |()| Outcome::Done(None))
        }
        Step::DeleteData(folder) | Step::DeleteSettings(folder) => delete_folder(folder),
        Step::DeleteReports(folder) => delete_reports(folder),
        Step::KeepSettings(_) | Step::KeepExe(_) | Step::LeaveToSetup | Step::KeepShared(_) => {
            Outcome::Done(None)
        }
        Step::KeepForRetry(_) => Outcome::Skipped(t!("uninstall.kept_for_retry").into_owned()),
        Step::DeleteExe(path) => match check_exe(path) {
            Err(refused) => Outcome::Failed(refused.to_string()),
            Ok(()) => schedule_exe_deletion(path).map_or_else(
                |e| io_error(&e),
                |()| Outcome::Done(Some(t!("uninstall.exe_later").into_owned())),
            ),
        },
    }
}

/// Deletes one of Arke's folders after [`check_folder`].
fn delete_folder(folder: &Path) -> Outcome {
    if let Err(refused) = check_folder(folder) {
        return Outcome::Failed(refused.to_string());
    }
    match std::fs::symlink_metadata(folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Outcome::Skipped(t!("uninstall.none").into_owned())
        }
        Err(e) => io_error(&e),
        // A link (junction) is removed itself; what it points to stays.
        Ok(meta) if meta.file_type().is_symlink() => std::fs::remove_dir(folder)
            .or_else(|_| std::fs::remove_file(folder))
            .map_or_else(|e| io_error(&e), |()| Outcome::Done(None)),
        Ok(_) => {
            std::fs::remove_dir_all(folder).map_or_else(|e| io_error(&e), |()| Outcome::Done(None))
        }
    }
}

/// Deletes the folder of Slide Reports. Templates and reports that were never saved are work, not
/// settings: they stay, and the summary says so.
fn delete_reports(folder: &Path) -> Outcome {
    let work: Vec<_> = REPORTS_WORK
        .iter()
        .map(|name| folder.join(name))
        .filter(|work| std::fs::read_dir(work).is_ok_and(|mut inside| inside.next().is_some()))
        .collect();
    let is_link = std::fs::symlink_metadata(folder).is_ok_and(|m| m.file_type().is_symlink());
    if work.is_empty() || is_link {
        return delete_folder(folder);
    }
    if let Err(refused) = check_folder(folder) {
        return Outcome::Failed(refused.to_string());
    }
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(err) => return io_error(&err),
    };
    let mut failed = None;
    for path in entries.flatten().map(|entry| entry.path()) {
        if work.contains(&path) {
            continue;
        }
        let is_folder = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
        let gone = if is_folder {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path))
        };
        failed = gone.err().or(failed);
    }
    failed.map_or_else(
        || Outcome::Done(Some(t!("uninstall.reports_kept").into_owned())),
        |err| io_error(&err),
    )
}

/// One line of the summary.
pub(crate) fn report_line(step: &Step, outcome: &Outcome) -> String {
    let label = label(step);
    match outcome {
        Outcome::Done(None) => format!("✓ {label}"),
        Outcome::Done(Some(note)) => format!("✓ {label} ({note})"),
        Outcome::Skipped(why) => format!("– {label} ({why})"),
        Outcome::Failed(err) => format!("✗ {label}: {err}"),
    }
}

/// The whole summary, and whether everything went through.
fn summary(results: &[(Step, Outcome)]) -> (String, bool) {
    let ok = results
        .iter()
        .all(|(_, o)| !matches!(o, Outcome::Failed(_)));
    let head = if ok {
        t!("uninstall.summary_ok")
    } else {
        t!("uninstall.summary_failed")
    };
    let lines: Vec<String> = results.iter().map(|(s, o)| report_line(s, o)).collect();
    (format!("{head}\n\n{}", lines.join("\n")), ok)
}

/// Waits up to 30 s for the app that started the uninstall to exit.
fn wait_for_exit(pid: u32) {
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    use windows::core::Owned;
    // SAFETY: only requests wait access; no pointers.
    if let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        // SAFETY: OpenProcess returned a new handle that only this function holds.
        let handle = unsafe { Owned::new(handle) };
        // Ignored: the uninstall goes on the same way whether the app exited or the wait timed
        // out.
        // SAFETY: the handle has synchronize access.
        let _ = unsafe { WaitForSingleObject(*handle, 30_000) };
    }
}

/// A message box from this windowless process. Returns whether the user chose Yes (or OK).
pub(crate) fn message_box(text: &str, ask: bool, warning: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDOK, IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND,
        MB_YESNO, MessageBoxW,
    };
    use windows::core::PCWSTR;
    let text = arke_core::wide(text);
    let title = arke_core::wide("Slide");
    let mut style = MB_SETFOREGROUND;
    style |= if ask { MB_YESNO | MB_DEFBUTTON2 } else { MB_OK };
    style |= if ask || warning {
        MB_ICONWARNING
    } else {
        MB_ICONINFORMATION
    };
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let answer = unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), style) };
    answer == IDYES || answer == IDOK
}

/// `slide --uninstall ...`: runs everything and returns the exit code (1 if a step failed).
pub(crate) fn run_cli(args: &[String]) -> std::process::ExitCode {
    use crate::bench_index::console;
    let options = Options::parse(args);
    let attached = console::attach();
    let lead = if attached { "\n" } else { "" };
    if let Some(pid) = options.wait_pid {
        wait_for_exit(pid);
    }
    // Asks the service manager only; nothing is changed.
    let Some(machine) = Machine::detect(arke_indexd::client::installed()) else {
        console::stderr("arke: cannot find its own exe\n");
        return std::process::ExitCode::FAILURE;
    };
    let steps = plan(&machine, options.keep_settings);
    let list: Vec<String> = steps
        .iter()
        .filter(|s| !matches!(s, Step::QuitArke))
        .map(|s| format!("• {}", label(s)))
        .collect();
    let list = list.join("\n");
    if options.dry_run {
        console::stdout(&format!("{lead}{}\n{list}\n", t!("uninstall.intro")));
        return std::process::ExitCode::SUCCESS;
    }
    // From the app the user already confirmed; from a terminal, ask (unless quiet).
    let ask = options.wait_pid.is_none() && !options.quiet;
    if ask
        && !message_box(
            &format!(
                "{}\n\n{}\n{list}",
                t!("uninstall.confirm_title"),
                t!("uninstall.intro")
            ),
            true,
            true,
        )
    {
        return std::process::ExitCode::FAILURE;
    }
    console::stdout(lead);
    let mut restore_failed = false;
    let results: Vec<(Step, Outcome)> = steps
        .into_iter()
        .map(|step| {
            let step = after_restore(step, restore_failed);
            let outcome = run_step(&step, &machine.exe);
            restore_failed |= matches!(step, Step::RestoreFolderHandler { .. })
                && matches!(outcome, Outcome::Failed(_));
            console::stdout(&format!("{}\n", report_line(&step, &outcome)));
            (step, outcome)
        })
        .collect();
    let (text, ok) = summary(&results);
    if !options.quiet {
        message_box(&text, false, !ok);
    }
    if ok {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

/// From the app: starts `slide --uninstall --wait-pid <this> [--keep-settings]`, which finishes
/// after the app has quit. The caller quits right after this returns `Ok`.
pub(crate) fn start_from_app(keep_settings: bool) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // A test pressing "Remove Arke" (the keyboard reach tests press every button) would start
    // the test binary as the uninstaller and quit the app under the test: it gets the error
    // instead, which the dialog shows.
    if cfg!(test) {
        return Err(std::io::Error::other("tests never remove Arke"));
    }
    let exe = crate::paths::own_exe()?;
    if crate::update::installed_by_setup()
        && let Some(uninstaller) = exe.parent().and_then(crate::update::setup_uninstaller)
    {
        // The installer's uninstaller: it runs `--uninstall --quiet` for Arke's own changes, then
        // removes the files and the entry in Settings > Apps. The user already confirmed here.
        return std::process::Command::new(uninstaller)
            .arg("/SILENT")
            .arg(if keep_settings {
                "/KEEPSETTINGS"
            } else {
                "/REMOVESETTINGS"
            })
            .current_dir(std::env::temp_dir())
            .spawn()
            .map(drop);
    }
    let mut command = std::process::Command::new(exe);
    command
        .arg(ARG)
        .arg(WAIT_PID)
        .arg(std::process::id().to_string())
        // The summary in the language the app shows now (the settings may be gone by then).
        .env("ARKE_LANG", &*rust_i18n::locale())
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW);
    if keep_settings {
        command.arg(KEEP_SETTINGS);
    }
    command.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(root: &Path) -> Machine {
        Machine {
            exe: root.join("Tools").join("slide.exe"),
            appdata: Some(root.join("Roaming")),
            local_appdata: Some(root.join("Local")),
            reports: None,
            manager: None,
            setup: false,
            service: false,
            sandbox: false,
            others: Vec::new(),
            arke: None,
            ours: Ours {
                folder_handler: true,
                file_type: true,
                start_menu: true,
                startup: true,
            },
        }
    }

    #[test]
    fn parses_the_command_line() {
        let args = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(Options::parse(&[]), Options::default());
        let all = Options::parse(&args(&[
            "--keep-settings",
            "--quiet",
            "--dry-run",
            "--wait-pid",
            "42",
        ]));
        assert!(all.keep_settings && all.quiet && all.dry_run);
        assert_eq!(all.wait_pid, Some(42));
        assert_eq!(Options::parse(&args(&["--wait-pid", "x"])).wait_pid, None);
    }

    #[test]
    fn plans_every_step_in_order() {
        let root = Path::new(r"C:\Users\me\AppData");
        let mut m = machine(root);
        m.service = true;
        let steps = plan(&m, false);
        assert_eq!(
            steps,
            vec![
                Step::QuitArke,
                Step::RemoveService,
                Step::RestoreFolderHandler { settings: None },
                Step::RemoveFileType,
                Step::DeleteShortcut(
                    Shortcut::StartMenu,
                    PathBuf::from(
                        r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Slide.lnk"
                    )
                ),
                Step::DeleteShortcut(
                    Shortcut::Startup,
                    PathBuf::from(
                        r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\Slide.lnk"
                    )
                ),
                Step::ForgetPasswords { old_names: true },
                Step::ClearJumpList,
                Step::DeleteData(PathBuf::from(r"C:\Users\me\AppData\Local\Slide")),
                Step::DeleteSettings(PathBuf::from(r"C:\Users\me\AppData\Roaming\Slide")),
                Step::DeleteExe(PathBuf::from(r"C:\Users\me\AppData\Tools\slide.exe")),
            ]
        );
    }

    /// With another copy installed (say a per-user one next to an all-users test install), only
    /// this copy goes: the service, passwords, jump list and data folders stay for the other.
    #[test]
    fn another_copy_keeps_what_is_shared() {
        let root = Path::new(r"C:\Users\me\AppData");
        let other = PathBuf::from(r"C:\Users\me\AppData\Local\Programs\Slide\slide.exe");
        let mut m = machine(root);
        m.service = true;
        m.others = vec![other.clone()];
        // Settings would go without the other copy; with it they stay either way.
        for keep in [false, true] {
            assert_eq!(
                plan(&m, keep),
                vec![
                    Step::QuitArke,
                    Step::KeepShared(other.clone()),
                    Step::RestoreFolderHandler {
                        settings: Some(PathBuf::from(
                            r"C:\Users\me\AppData\Roaming\Slide\settings.json"
                        )),
                    },
                    Step::RemoveFileType,
                    Step::DeleteShortcut(
                        Shortcut::StartMenu,
                        PathBuf::from(
                            r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Slide.lnk"
                        )
                    ),
                    Step::DeleteShortcut(
                        Shortcut::Startup,
                        PathBuf::from(
                            r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\Slide.lnk"
                        )
                    ),
                    Step::DeleteExe(PathBuf::from(r"C:\Users\me\AppData\Tools\slide.exe")),
                ]
            );
        }
        // The folder handler and shortcuts that start the other copy are left alone too; an
        // installed copy leaves its files to the installer.
        m.ours = Ours {
            folder_handler: false,
            file_type: false,
            start_menu: false,
            startup: false,
        };
        m.setup = true;
        assert_eq!(
            plan(&m, false),
            vec![Step::QuitArke, Step::KeepShared(other), Step::LeaveToSetup]
        );
    }

    /// Slide saved passwords under Arke's names up to 0.20.0: those stay while there is an Arke, and
    /// all that is Slide's own goes.
    #[test]
    fn an_arke_keeps_its_passwords_and_nothing_else_of_slide_stays() {
        let root = Path::new(r"C:\Users\me\AppData");
        let mut m = machine(root);
        m.service = true;
        let mut expected = plan(&m, false);
        m.arke = Some(PathBuf::from(
            r"C:\Users\me\AppData\Local\Programs\Arke\arke.exe",
        ));
        for step in &mut expected {
            if let Step::ForgetPasswords { old_names } = step {
                assert!(*old_names);
                *old_names = false;
            }
        }
        assert_eq!(plan(&m, false), expected);
        assert!(expected.contains(&Step::RemoveService));
        // Another Slide shares them all.
        m.others = vec![PathBuf::from(r"D:\Slide\slide.exe")];
        let steps = plan(&m, false);
        assert!(steps.contains(&Step::KeepShared(m.others[0].clone())));
        assert!(!steps.contains(&Step::RemoveService));
        assert!(
            !steps
                .iter()
                .any(|s| matches!(s, Step::ForgetPasswords { .. }))
        );
    }

    /// With Arke's id, the setups of the two took each other's place.
    #[test]
    fn the_installer_has_an_id_of_its_own() {
        let script = include_str!("../../../installer/slide.iss");
        let id = |key: &str| {
            let (_, id) = key.rsplit_once('{').unwrap();
            id.trim_end_matches("}_is1").to_owned()
        };
        let [own, old] = SETUP_UNINSTALL_KEYS.map(id);
        assert!(script.contains(&format!("\nAppId={{{{{own}}}")));
        for (name, key) in ["UninstallKey", "OldKey"].iter().zip(SETUP_UNINSTALL_KEYS) {
            assert!(script.contains(&format!("  {name} = '{key}';")), "{name}");
        }
        assert_eq!(
            script.matches(&old).count(),
            1,
            "only to find an older Slide"
        );
    }

    #[test]
    fn copies_are_looked_for_where_each_installer_puts_them() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let dir = tmp_dir.path();
        let env = |name: &str| match name {
            "LOCALAPPDATA" => Some(dir.join("Local")),
            "USERPROFILE" => Some(dir.join("me")),
            _ => None,
        };
        let winget = r"Local\Microsoft\WinGet\Packages";
        let places = |name: &str, id: &str| {
            let exe = format!("{}.exe", name.to_lowercase());
            [
                dir.join("setup").join(&exe),
                dir.join(r"Local\Programs").join(name).join(&exe),
                dir.join(winget).join(format!("{id}_x")).join(&exe),
                dir.join(r"me\scoop\apps")
                    .join(name.to_lowercase())
                    .join("current")
                    .join(&exe),
            ]
        };
        let (slide, arke) = (
            places("Slide", "defiler007.Slide"),
            places("Arke", "Koimsurai.Arke"),
        );
        for exe in slide.iter().chain(&arke) {
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(exe, b"").unwrap();
        }
        let setup = [dir.join("setup")];
        assert_eq!(
            distinct_others(&slide[0], SLIDE.places(&setup, env)),
            slide[1..]
        );
        assert_eq!(distinct_others(&slide[0], ARKE.places(&setup, env)), arke);
        // By the name of the program that runs, wherever it is.
        let named = |exe: &str| (SLIDE.is_exe(Path::new(exe)), ARKE.is_exe(Path::new(exe)));
        assert_eq!(named(r"D:\a\Slide-0.20.0.exe"), (true, false));
        assert_eq!(named(r"D:\a\slide (1).exe"), (true, false));
        assert_eq!(named(r"D:\a\arke.exe"), (false, true));
        assert_eq!(named(r"D:\a\arke-0.15.2.exe"), (false, true));
        for other in [
            "arke-indexd.exe",
            "slide-indexd.exe",
            "slide-reports.exe",
            "arke.txt",
            "other.exe",
        ] {
            assert_eq!(named(&format!(r"D:\a\{other}")), (false, false), "{other}");
        }
    }

    #[test]
    fn other_copies_are_existing_files_listed_once() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let dir = tmp_dir.path().to_path_buf();
        let (me, other, missing) = (
            dir.join("a").join("slide.exe"),
            dir.join("b").join("slide.exe"),
            dir.join("c").join("slide.exe"),
        );
        for exe in [&me, &other] {
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(exe, b"").unwrap();
        }
        let upper = PathBuf::from(other.to_string_lossy().to_uppercase());
        let found = distinct_others(&me, [me.clone(), other.clone(), upper, missing]);
        assert_eq!(found, [other]);
    }

    #[test]
    fn matches_its_own_exe_only() {
        let exe = Path::new(r"C:\Users\me\AppData\Local\Programs\Slide\slide.exe");
        assert!(crate::instance::same_file(
            Path::new(r"c:\users\ME\appdata\local\programs\slide\SLIDE.EXE"),
            exe
        ));
        assert!(!crate::instance::same_file(
            Path::new(r"D:\Slide\slide.exe"),
            exe
        ));
        assert!(!crate::instance::same_file(
            Path::new(r"C:\Users\me\AppData\Local\Programs\Slide\slide.exe.old"),
            exe
        ));
    }

    #[test]
    fn leaves_an_installed_copy_to_its_uninstaller() {
        let root = Path::new(r"C:\Users\me\AppData");
        let mut m = machine(root);
        m.exe = PathBuf::from(r"C:\Users\me\AppData\Local\Programs\Slide\slide.exe");
        m.setup = true;
        let steps = plan(&m, false);
        assert_eq!(steps.last(), Some(&Step::LeaveToSetup));
        assert!(
            !steps
                .iter()
                .any(|s| matches!(s, Step::DeleteShortcut(Shortcut::StartMenu, _))),
            "the installer's shortcut goes with its uninstaller"
        );
        assert!(steps.contains(&Step::DeleteSettings(root.join("Roaming").join("Slide"))));
        // The settings of Slide Reports go and stay with Slide's.
        let reports = root.join("Roaming").join(REPORTS_FOLDER);
        let delete = Step::DeleteReports(reports.clone());
        assert!(!steps.contains(&delete));
        m.reports = Some(reports);
        assert!(plan(&m, false).contains(&delete));
        assert!(!plan(&m, true).contains(&delete));
        assert_eq!(after_restore(delete.clone(), true), delete);
        assert!(
            steps
                .iter()
                .any(|s| matches!(s, Step::DeleteShortcut(Shortcut::Startup, _)))
        );
    }

    #[test]
    fn keeps_settings_and_package_managed_exes() {
        let root = Path::new(r"C:\Users\me\AppData");
        let mut m = machine(root);
        m.exe = PathBuf::from(r"C:\Users\me\scoop\apps\slide\current\slide.exe");
        m.manager = crate::update::package_manager_for(&m.exe, &[]);
        let steps = plan(&m, true);
        assert!(
            !steps.contains(&Step::RemoveService),
            "no service installed"
        );
        assert!(steps.contains(&Step::RestoreFolderHandler {
            settings: Some(PathBuf::from(
                r"C:\Users\me\AppData\Roaming\Slide\settings.json"
            ))
        }));
        assert!(steps.contains(&Step::KeepSettings(PathBuf::from(
            r"C:\Users\me\AppData\Roaming\Slide"
        ))));
        assert!(
            !steps.iter().any(|s| matches!(s, Step::DeleteSettings(_))),
            "{steps:?}"
        );
        // Passwords go even when settings stay.
        assert!(steps.contains(&Step::ForgetPasswords { old_names: true }));
        assert_eq!(steps.last(), Some(&Step::KeepExe(PackageManager::Scoop)));
        // winget's portable folder too; a plain folder is Arke's to delete.
        let winget = PathBuf::from(
            r"C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\defiler007.Slide_x\slide.exe",
        );
        m.manager = crate::update::package_manager_for(&winget, &[]);
        assert_eq!(
            plan(&m, false).last(),
            Some(&Step::KeepExe(PackageManager::Winget))
        );
        m.exe = PathBuf::from(r"D:\Apps\Slide\slide.exe");
        m.manager = crate::update::package_manager_for(&m.exe, &[]);
        assert_eq!(
            plan(&m, false).last(),
            Some(&Step::DeleteExe(m.exe.clone()))
        );
    }

    #[test]
    fn sandbox_and_missing_folders_leave_steps_out() {
        let mut m = machine(Path::new(r"C:\Temp\slide-test"));
        m.sandbox = true;
        m.appdata = None;
        let steps = plan(&m, false);
        assert!(
            !steps
                .iter()
                .any(|s| matches!(s, Step::ForgetPasswords { .. }))
        );
        assert!(!steps.contains(&Step::ClearJumpList));
        assert!(
            !steps
                .iter()
                .any(|s| matches!(s, Step::DeleteShortcut(..) | Step::DeleteSettings(_)))
        );
        assert!(steps.contains(&Step::DeleteData(PathBuf::from(
            r"C:\Temp\slide-test\Local\Slide"
        ))));
    }

    #[test]
    fn refuses_folders_that_are_not_arkes_own() {
        assert!(check_folder(Path::new(r"C:\Users\me\AppData\Roaming\Slide")).is_ok());
        assert!(check_folder(Path::new(r"C:\Users\me\AppData\Local\slide")).is_ok());
        assert!(check_folder(Path::new(r"C:\Users\me\AppData\Roaming\Slide Reports")).is_ok());
        for bad in [
            r"C:\Slide",
            r"C:\",
            r"C:\Users\me\AppData\Roaming",
            r"C:\Users\Slide",
            r"Slide",
            r"AppData\Slide",
            r"C:\Users\me\AppData\Roaming\Slide\..",
            r"C:\Users\me\AppData\Roaming\Arkey",
        ] {
            assert!(check_folder(Path::new(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn deletes_only_the_arke_folder_in_a_temp_profile() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let root = tmp_dir.path().to_path_buf();
        let roaming = root.join("Roaming");
        let slide = roaming.join("Slide");
        std::fs::create_dir_all(slide.join("sub")).unwrap();
        std::fs::write(slide.join("settings.json"), b"{}").unwrap();
        std::fs::write(slide.join("sub").join("x.json"), b"{}").unwrap();
        let neighbour = roaming.join("Other");
        std::fs::create_dir_all(&neighbour).unwrap();
        std::fs::write(neighbour.join("keep.txt"), b"mine").unwrap();

        assert_eq!(delete_folder(&slide), Outcome::Done(None));
        assert!(!slide.exists());
        assert!(neighbour.join("keep.txt").exists(), "neighbours stay");
        assert!(roaming.exists(), "the parent stays");
        assert!(matches!(delete_folder(&slide), Outcome::Skipped(_)));
        assert!(matches!(delete_folder(&neighbour), Outcome::Failed(_)));
        assert!(neighbour.exists());
    }

    #[test]
    fn templates_and_unsaved_reports_stay() {
        let tmp_dir = tempfile::tempdir().unwrap();
        let reports = tmp_dir.path().join("Roaming").join(REPORTS_FOLDER);
        let make = || {
            for folder in ["logs", "Templates", "recovery"] {
                std::fs::create_dir_all(reports.join(folder)).unwrap();
            }
            for file in ["config.toml", "logs/today.log"] {
                std::fs::write(reports.join(file), b"x").unwrap();
            }
        };
        make();
        assert_eq!(delete_reports(&reports), Outcome::Done(None));
        assert!(!reports.exists(), "nothing of the user's was in it");

        make();
        std::fs::write(reports.join("Templates").join("Letter.dotx"), b"mine").unwrap();
        assert!(matches!(delete_reports(&reports), Outcome::Done(Some(_))));
        let left: Vec<_> = std::fs::read_dir(&reports)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["Templates"]);
        assert!(reports.join("Templates").join("Letter.dotx").exists());

        let other = tmp_dir.path().join("Roaming").join("Other");
        std::fs::create_dir_all(other.join("recovery").join("one")).unwrap();
        assert!(matches!(delete_reports(&other), Outcome::Failed(_)));
        assert!(other.join("recovery").join("one").exists());
    }

    #[test]
    fn exe_deletion_quotes_the_path_and_retries() {
        let exe = Path::new(r"C:\Program Files (x86)\My Tools & Co\slide.exe");
        assert!(check_exe(exe).is_ok());
        let command = delete_exe_command(exe);
        assert!(command.contains(r#"del /f /q "C:\Program Files (x86)\My Tools & Co\slide.exe""#));
        assert!(command.contains(r#""C:\Program Files (x86)\My Tools & Co\slide.exe.old""#));
        assert!(command.contains("for /l %i in (1,1,60)"));
        assert!(check_exe(Path::new(r"C:\x\100%\slide.exe")).is_err());
        assert!(check_exe(Path::new(r"C:\x\slide.dll")).is_err());
        assert!(check_exe(Path::new(r"slide.exe")).is_err());
    }

    #[test]
    fn summary_lists_each_step() {
        let results = vec![
            (Step::ClearJumpList, Outcome::Done(None)),
            (
                Step::ForgetPasswords { old_names: true },
                Outcome::Skipped("nothing to remove".into()),
            ),
            (Step::RemoveService, Outcome::Failed("declined".into())),
        ];
        let (text, ok) = summary(&results);
        assert!(!ok);
        assert!(text.contains(&format!("✓ {}", label(&Step::ClearJumpList))));
        assert!(text.contains(&format!(
            "– {} (nothing to remove)",
            label(&Step::ForgetPasswords { old_names: true })
        )));
        assert!(text.contains(&format!("✗ {}: declined", label(&Step::RemoveService))));
        assert!(summary(&results[..2]).1);
    }

    /// #360: when handing folders back failed, the settings folder that holds its backup isn't
    /// deleted (even with --purge): running the removal again can still finish. Otherwise it goes
    /// as planned, and nothing else changes.
    #[test]
    fn the_settings_stay_when_folders_were_not_handed_back() {
        let settings = PathBuf::from(r"C:\Users\me\AppData\Roaming\Slide");
        assert_eq!(
            after_restore(Step::DeleteSettings(settings.clone()), true),
            Step::KeepForRetry(settings.clone())
        );
        assert_eq!(
            after_restore(Step::DeleteSettings(settings.clone()), false),
            Step::DeleteSettings(settings.clone())
        );
        let data = PathBuf::from(r"C:\Users\me\AppData\Local\Slide");
        assert_eq!(
            after_restore(Step::DeleteData(data.clone()), true),
            Step::DeleteData(data)
        );
        assert!(label(&Step::KeepForRetry(settings.clone())).contains(r"Roaming\Slide"));
        assert!(matches!(
            run_step(&Step::KeepForRetry(settings), Path::new(r"C:\x\slide.exe")),
            Outcome::Skipped(_)
        ));
    }
}
