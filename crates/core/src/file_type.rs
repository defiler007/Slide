// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The `.slide`, `.slidelib` and `.slidereport` file types: a double click on the file of a project
//! or a library in File Explorer opens it in Slide, and one on a report in Slide Reports, the
//! program beside Slide. Each file shows its own icon.
//!
//! What is written for each [`FileType`], all under `HKCU\Software\Classes`:
//! - The class [`FileType::class`]: its name, `DefaultIcon` (resource [`FileType::icon`] of
//!   `slide.exe`) and the `open` command, `"<slide.exe>" "%1"`.
//! - `.slide\OpenWithProgids`, so Slide is always listed under "Open with".
//! - The default value of `.slide`, only while no other program has the type. One that does keeps
//!   it: Slide never replaces it, so there is nothing to put back. What the user picks under "Open
//!   with" (`UserChoice`) comes before all of this and is never touched.
//!
//! The installer writes the class and the default itself (`installer/slide.iss`), for all users
//! in `HKLM`. An account needs nothing of its own then. A user can't remove the machine-wide
//! default, so turning the type off writes an empty default for the account, which hides it.
//! Reports are registered only where Slide Reports is beside Slide.

use std::path::{Path, PathBuf};

use crate::folder_handler::{CLASSES, Error, RegValue, Registry, registered_exe, same_exe};

/// One of Slide's file types.
pub struct FileType {
    /// Slide's class for these files.
    pub class: &'static str,
    /// The extension, with its dot.
    pub ext: &'static str,
    /// The resource id of the icon in the exe (`crates/app/slide.rc`).
    pub icon: u32,
    /// The type's name in File Explorer's "Type" column.
    name: &'static str,
    /// The program that opens it, in the folder of Slide's own; Slide itself without one.
    program: Option<&'static str>,
}

/// The file of a project.
pub const PROJECT: FileType = FileType {
    class: "Slide.Project",
    ext: ".slide",
    icon: 2,
    name: "Slide project",
    program: None,
};

/// The file of a library.
pub const LIBRARY: FileType = FileType {
    class: "Slide.Library",
    ext: ".slidelib",
    icon: 3,
    name: "Slide library",
    program: None,
};

/// A report of Slide Reports.
pub const REPORT: FileType = FileType {
    class: "Slide.Report",
    ext: ".slidereport",
    icon: 4,
    name: "Slide report",
    program: Some("slide-reports.exe"),
};

/// Every type Slide registers.
pub const TYPES: [&FileType; 3] = [&PROJECT, &LIBRARY, &REPORT];

/// Makes the account's registration match `wanted` for the exe at `exe`. `machine` is only read.
/// `is_there` says whether a program is there: a type whose program is not is not registered. Safe
/// to repeat: only what differs is written, which also repairs a moved exe. Returns how many values
/// changed.
///
/// # Errors
/// A registry call failed.
pub fn sync(
    user: &dyn Registry,
    machine: &dyn Registry,
    exe: &Path,
    wanted: bool,
    is_there: impl Fn(&Path) -> bool,
) -> Result<usize, Error> {
    let changed = |kind: &&FileType| {
        let wanted = wanted && (kind.program.is_none() || is_there(&kind.opener(exe)));
        kind.sync(user, machine, exe, wanted)
    };
    TYPES.iter().map(changed).sum()
}

/// Removes the account's registration, for the uninstaller. Another program's values stay.
/// Returns how many values were removed.
///
/// # Errors
/// A registry call failed.
pub fn unregister(user: &dyn Registry) -> Result<usize, Error> {
    TYPES.iter().map(|kind| kind.remove(user, false)).sum()
}

/// Whether the account's registration starts `exe`, and not another copy of Slide.
pub fn starts(reg: &dyn Registry, exe: &Path) -> bool {
    TYPES.iter().any(|kind| kind.starts(reg, exe))
}

impl FileType {
    fn class_key(&self, rest: &str) -> String {
        format!(r"{CLASSES}\{}{rest}", self.class)
    }

    fn extension_key(&self) -> String {
        format!(r"{CLASSES}\{}", self.ext)
    }

    fn open_with_key(&self) -> String {
        format!(r"{CLASSES}\{}\OpenWithProgids", self.ext)
    }

    /// The program that opens the type, for Slide's exe at `exe`.
    fn opener(&self, exe: &Path) -> PathBuf {
        self.program
            .map_or_else(|| exe.to_path_buf(), |name| exe.with_file_name(name))
    }

    /// The class's keys with their default values, for the exe at `exe`.
    fn class_values(&self, exe: &Path) -> [(String, String); 3] {
        let opener = self.opener(exe);
        let (exe, opener) = (exe.display(), opener.display());
        [
            (self.class_key(""), self.name.to_owned()),
            (
                self.class_key(r"\DefaultIcon"),
                format!(r#""{exe}",-{}"#, self.icon),
            ),
            (
                self.class_key(r"\shell\open\command"),
                format!(r#""{opener}" "%1""#),
            ),
        ]
    }

    /// [`sync`], for this type.
    fn sync(
        &self,
        user: &dyn Registry,
        machine: &dyn Registry,
        exe: &Path,
        wanted: bool,
    ) -> Result<usize, Error> {
        let extension = self.extension_key();
        let machine_wide = self.is_ours(machine.read(&extension, "")?.as_ref());
        if !wanted {
            return self.remove(user, machine_wide);
        }
        if machine_wide && self.starts(machine, exe) && !self.has_other_owner(user, machine)? {
            let changed = self.remove(user, false)?;
            // What is left names a program that is gone, and would hide the machine-wide default.
            let gone = delete(user, &extension, "")?;
            user.delete_key_if_empty(&extension)?;
            return Ok(changed + gone);
        }
        let mut changed = 0;
        for (key, text) in self.class_values(exe) {
            changed += set(user, &key, "", &text)?;
        }
        changed += set(user, &self.open_with_key(), self.class, "")?;
        if !self.has_other_owner(user, machine)? {
            changed += set(user, &extension, "", self.class)?;
        }
        Ok(changed)
    }

    /// [`starts`], for this type.
    fn starts(&self, reg: &dyn Registry, exe: &Path) -> bool {
        reg.read(&self.class_key(r"\shell\open\command"), "")
            .ok()
            .flatten()
            .and_then(|value| value.as_sz())
            .and_then(|command| registered_exe(&command))
            .is_some_and(|path| same_exe(&path, &self.opener(exe)))
    }

    /// Removes what [`sync`] writes. With `hide`, the account's default stays empty, over the
    /// machine-wide one.
    fn remove(&self, user: &dyn Registry, hide: bool) -> Result<usize, Error> {
        let mut changed = 0;
        for (key, _) in self.class_values(Path::new("")) {
            changed += delete(user, &key, "")?;
        }
        changed += delete(user, &self.open_with_key(), self.class)?;
        let extension = self.extension_key();
        let current = user.read(&extension, "")?;
        if self.is_ours(current.as_ref()) || is_empty(current.as_ref()) {
            changed += if hide {
                set(user, &extension, "", "")?
            } else {
                delete(user, &extension, "")?
            };
        }
        // Deepest first; a key somebody else put something in stays.
        for key in [
            self.class_key(r"\shell\open\command"),
            self.class_key(r"\shell\open"),
            self.class_key(r"\shell"),
            self.class_key(r"\DefaultIcon"),
            self.class_key(""),
            self.open_with_key(),
            extension,
        ] {
            user.delete_key_if_empty(&key)?;
        }
        Ok(changed)
    }

    /// Whether another program has the type: the account's default counts before the machine's. A
    /// class that is registered nowhere belongs to a program that is gone.
    fn has_other_owner(&self, user: &dyn Registry, machine: &dyn Registry) -> Result<bool, Error> {
        let extension = self.extension_key();
        let mut default = user.read(&extension, "")?;
        if is_empty(default.as_ref()) {
            default = machine.read(&extension, "")?;
        }
        if is_empty(default.as_ref()) || self.is_ours(default.as_ref()) {
            return Ok(false);
        }
        let Some(class) = default.and_then(|value| value.as_sz()) else {
            return Ok(true);
        };
        let key = format!(r"{CLASSES}\{class}");
        Ok(user.key_exists(&key)? || machine.key_exists(&key)?)
    }

    fn is_ours(&self, default: Option<&RegValue>) -> bool {
        default
            .and_then(RegValue::as_sz)
            .is_some_and(|text| text.eq_ignore_ascii_case(self.class))
    }
}

/// No value, or an empty one: the type has no class.
fn is_empty(default: Option<&RegValue>) -> bool {
    default.is_none_or(|value| value.as_sz().is_some_and(|text| text.is_empty()))
}

/// Writes the text unless it is there already. Returns 1 when it was written.
fn set(reg: &dyn Registry, key: &str, value: &str, text: &str) -> Result<usize, Error> {
    let wanted = RegValue::sz(text);
    if reg.read(key, value)?.as_ref() == Some(&wanted) {
        return Ok(0);
    }
    reg.write(key, value, &wanted)?;
    Ok(1)
}

/// Deletes the value. Returns 1 when there was one.
fn delete(reg: &dyn Registry, key: &str, value: &str) -> Result<usize, Error> {
    if reg.read(key, value)?.is_none() {
        return Ok(0);
    }
    reg.delete_value(key, value)?;
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_handler::MemoryRegistry;

    const EXE: &str = r"C:\Users\me\AppData\Local\Programs\Slide\slide.exe";
    const EXT: &str = r"Software\Classes\.slide";
    const CLASS: &str = r"Software\Classes\Slide.Project";
    const ICON: &str = r"Software\Classes\Slide.Project\DefaultIcon";
    const COMMAND: &str = r"Software\Classes\Slide.Project\shell\open\command";
    const OPEN_WITH: &str = r"Software\Classes\.slide\OpenWithProgids";

    fn exe() -> &'static Path {
        Path::new(EXE)
    }

    /// What the installer writes for all users.
    fn installed_for_all(exe: &str) -> MemoryRegistry {
        let machine = MemoryRegistry::default();
        machine.put(EXT, "", PROJECT.class);
        machine.put(COMMAND, "", &format!(r#""{exe}" "%1""#));
        machine
    }

    #[test]
    fn on_registers_once_and_off_leaves_nothing() {
        let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
        assert_eq!(PROJECT.sync(&user, &machine, exe(), true).unwrap(), 5);
        assert_eq!(user.text(EXT, "").as_deref(), Some("Slide.Project"));
        assert_eq!(user.text(OPEN_WITH, PROJECT.class).as_deref(), Some(""));
        assert_eq!(user.text(CLASS, "").as_deref(), Some("Slide project"));
        assert_eq!(user.text(ICON, ""), Some(format!(r#""{EXE}",-2"#)));
        assert_eq!(user.text(COMMAND, ""), Some(format!(r#""{EXE}" "%1""#)));
        assert!(PROJECT.starts(&user, exe()));

        let writes = user.writes();
        assert_eq!(PROJECT.sync(&user, &machine, exe(), true).unwrap(), 0);
        assert_eq!(user.writes(), writes, "nothing written again");

        assert_eq!(PROJECT.sync(&user, &machine, exe(), false).unwrap(), 5);
        assert!(user.snapshot().is_empty(), "{:?}", user.snapshot());
        assert_eq!(PROJECT.sync(&user, &machine, exe(), false).unwrap(), 0);
    }

    #[test]
    fn a_moved_exe_is_repaired() {
        let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
        PROJECT
            .sync(&user, &machine, Path::new(r"C:\Old\slide.exe"), true)
            .unwrap();
        assert!(!PROJECT.starts(&user, exe()));
        assert_eq!(PROJECT.sync(&user, &machine, exe(), true).unwrap(), 2);
        assert!(PROJECT.starts(&user, exe()));
        assert_eq!(user.text(ICON, ""), Some(format!(r#""{EXE}",-2"#)));
    }

    /// Another program's default stays, for the account or machine-wide, whether the setting is
    /// on or off; Slide is only listed under "Open with".
    #[test]
    fn another_programs_default_stays() {
        for machine_wide in [false, true] {
            let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
            let theirs = if machine_wide { &machine } else { &user };
            theirs.put(EXT, "", "Other.Deck");
            theirs.put(r"Software\Classes\Other.Deck", "", "Deck");
            let before = (user.snapshot(), machine.snapshot());

            PROJECT.sync(&user, &machine, exe(), true).unwrap();
            assert_ne!(user.text(EXT, "").as_deref(), Some(PROJECT.class));
            assert_eq!(user.text(OPEN_WITH, PROJECT.class).as_deref(), Some(""));

            PROJECT.sync(&user, &machine, exe(), false).unwrap();
            assert_eq!((user.snapshot(), machine.snapshot()), before);
        }
    }

    #[test]
    fn the_default_of_a_program_that_is_gone_is_taken() {
        let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
        user.put(EXT, "", "Gone.Deck");
        PROJECT.sync(&user, &machine, exe(), true).unwrap();
        assert_eq!(user.text(EXT, "").as_deref(), Some(PROJECT.class));

        // Installed for all users, it goes: it would hide what the installer registered.
        let (user, machine) = (MemoryRegistry::default(), installed_for_all(EXE));
        user.put(EXT, "", "Gone.Deck");
        assert_eq!(PROJECT.sync(&user, &machine, exe(), true).unwrap(), 1);
        assert!(user.snapshot().is_empty(), "{:?}", user.snapshot());
    }

    /// The account's own program for the type stays, also over an install for all users.
    #[test]
    fn an_accounts_own_program_stays_over_an_install_for_all_users() {
        let (user, machine) = (MemoryRegistry::default(), installed_for_all(EXE));
        user.put(EXT, "", "Other.Deck");
        user.put(r"Software\Classes\Other.Deck", "", "Deck");
        PROJECT.sync(&user, &machine, exe(), true).unwrap();
        assert_eq!(user.text(EXT, "").as_deref(), Some("Other.Deck"));
        assert_eq!(user.text(OPEN_WITH, PROJECT.class).as_deref(), Some(""));
    }

    /// Installed for all users: the account needs nothing, and off hides the machine-wide type.
    #[test]
    fn an_install_for_all_users_is_hidden_and_shown_again() {
        let user = MemoryRegistry::default();
        let machine = installed_for_all(EXE);
        let before = machine.snapshot();
        assert_eq!(PROJECT.sync(&user, &machine, exe(), true).unwrap(), 0);
        assert!(user.snapshot().is_empty());

        assert_eq!(PROJECT.sync(&user, &machine, exe(), false).unwrap(), 1);
        assert_eq!(user.text(EXT, "").as_deref(), Some(""));
        assert_eq!(
            PROJECT.sync(&user, &machine, exe(), false).unwrap(),
            0,
            "once"
        );

        assert_eq!(PROJECT.sync(&user, &machine, exe(), true).unwrap(), 1);
        assert!(user.snapshot().is_empty());
        assert_eq!(machine.snapshot(), before, "never written");
    }

    /// The machine-wide type starts another copy of Slide: this one registers for the account.
    #[test]
    fn a_copy_beside_an_install_for_all_users_registers_itself() {
        let user = MemoryRegistry::default();
        let machine = installed_for_all(r"C:\Program Files\Slide\slide.exe");
        PROJECT.sync(&user, &machine, exe(), true).unwrap();
        assert!(PROJECT.starts(&user, exe()));
        assert_eq!(user.text(EXT, "").as_deref(), Some(PROJECT.class));
    }

    #[test]
    fn the_uninstaller_removes_only_what_is_slides() {
        let (user, machine) = (MemoryRegistry::default(), installed_for_all(EXE));
        user.put(OPEN_WITH, "Other.Deck", "");
        let before = user.snapshot();
        PROJECT.sync(&user, &machine, exe(), false).unwrap();
        unregister(&user).unwrap();
        assert_eq!(user.snapshot(), before, "the hidden default goes too");
    }

    /// Projects and libraries go together, each with its own icon; the one never takes the other's.
    #[test]
    fn libraries_are_registered_beside_projects() {
        let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
        assert_eq!(sync(&user, &machine, exe(), true, |_| false).unwrap(), 10);
        let text = |key: &str| user.text(key, "");
        assert_eq!(text(EXT).as_deref(), Some("Slide.Project"));
        assert_eq!(
            text(r"Software\Classes\.slidelib").as_deref(),
            Some("Slide.Library")
        );
        assert_eq!(
            text(r"Software\Classes\Slide.Library\DefaultIcon"),
            Some(format!(r#""{EXE}",-3"#))
        );
        assert_eq!(
            text(r"Software\Classes\Slide.Library\shell\open\command"),
            Some(format!(r#""{EXE}" "%1""#))
        );
        assert!(starts(&user, exe()));
        assert_eq!(unregister(&user).unwrap(), 10);
        assert!(user.snapshot().is_empty(), "{:?}", user.snapshot());
    }

    /// An install for all users from before libraries had a type: the account gets that one only.
    #[test]
    fn an_older_install_for_all_users_lacks_only_the_library_type() {
        let (user, machine) = (MemoryRegistry::default(), installed_for_all(EXE));
        let changed = sync(&user, &machine, exe(), true, |_| false);
        assert_eq!(changed.unwrap(), 5);
        assert_eq!(user.text(EXT, ""), None);
        assert_eq!(
            user.text(r"Software\Classes\.slidelib", "").as_deref(),
            Some("Slide.Library")
        );
    }

    /// Reports open in the program beside Slide, and are only registered while it is there. Only
    /// Windows finds the folder in these paths.
    #[cfg(windows)]
    #[test]
    fn reports_are_registered_for_their_own_program() {
        let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
        let reports = Path::new(r"C:\Users\me\AppData\Local\Programs\Slide\slide-reports.exe");
        let sync = |there: bool| {
            let is_there = |path: &Path| there && path == reports;
            super::sync(&user, &machine, exe(), true, is_there).unwrap()
        };
        assert_eq!(sync(true), 15);
        assert_eq!(sync(true), 0);
        let text = |key: &str| user.text(key, "");
        assert_eq!(
            text(r"Software\Classes\.slidereport").as_deref(),
            Some("Slide.Report")
        );
        assert_eq!(
            text(r"Software\Classes\Slide.Report\shell\open\command"),
            Some(format!(r#""{}" "%1""#, reports.display()))
        );
        assert_eq!(
            text(r"Software\Classes\Slide.Report\DefaultIcon"),
            Some(format!(r#""{EXE}",-4"#))
        );
        assert!(REPORT.starts(&user, exe()));
        assert_eq!(sync(false), 5, "the program is gone");
        assert_eq!(text(r"Software\Classes\.slidereport"), None);
        assert_eq!(text(EXT).as_deref(), Some("Slide.Project"));
        assert_eq!(sync(true), 5);
        assert_eq!(unregister(&user).unwrap(), 15);
        assert!(user.snapshot().is_empty(), "{:?}", user.snapshot());
    }

    /// The installer and the exe's resources spell out the same names.
    #[test]
    fn the_installer_and_the_icon_agree() {
        let script = include_str!("../../../installer/slide.iss");
        let resources = include_str!("../../app/slide.rc");
        for (kind, define) in TYPES
            .iter()
            .zip(["ProjectClass", "LibraryClass", "ReportClass"])
        {
            let FileType {
                class,
                ext,
                icon,
                name,
                program,
            } = kind;
            let program = program.unwrap_or("slide.exe");
            for line in [
                format!(r#"#define {define} "{class}""#),
                format!("slide.exe\"\",-{icon}\""),
                format!(
                    r#"{{#{define}}}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{{app}}\{program}"" ""%1""""#
                ),
                format!(r#"ValueData: "{name}""#),
                format!(r#"Subkey: "Software\Classes\{ext}";"#),
                format!("ForgetFileType('{{#{define}}}', '{ext}')"),
            ] {
                assert!(script.contains(&line), "{line}");
            }
            assert!(resources.contains(&format!("\n{icon} ICON ")));
        }
    }
}
