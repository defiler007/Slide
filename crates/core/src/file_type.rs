// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The `.slide` file type: a double click on a project file in File Explorer opens it in Slide,
//! and the file shows the project icon.
//!
//! What is written, all under `HKCU\Software\Classes`:
//! - The class [`PROG_ID`]: its name, `DefaultIcon` (resource [`ICON_ID`] of the exe) and the
//!   `open` command, `"<slide.exe>" "%1"`.
//! - `.slide\OpenWithProgids`, so Slide is always listed under "Open with".
//! - The default value of `.slide`, only while no other program has the type. One that does keeps
//!   it: Slide never replaces it, so there is nothing to put back. What the user picks under "Open
//!   with" (`UserChoice`) comes before all of this and is never touched.
//!
//! The installer writes the class and the default itself (`installer/slide.iss`), for all users
//! in `HKLM`. An account needs nothing of its own then. A user can't remove the machine-wide
//! default, so turning the type off writes an empty default for the account, which hides it.

use std::path::Path;

use crate::folder_handler::{CLASSES, Error, RegValue, Registry, registered_exe, same_exe};

/// Slide's class for project files.
pub const PROG_ID: &str = "Slide.Project";
/// The resource id of the project icon in the exe (`crates/app/slide.rc`).
pub const ICON_ID: u32 = 2;
/// The type's name in File Explorer's "Type" column.
const TYPE_NAME: &str = "Slide project";

fn class_key(rest: &str) -> String {
    format!(r"{CLASSES}\{PROG_ID}{rest}")
}

fn extension_key() -> String {
    format!(r"{CLASSES}\.slide")
}

fn open_with_key() -> String {
    format!(r"{CLASSES}\.slide\OpenWithProgids")
}

/// The class's keys with their default values, for the exe at `exe`.
fn class_values(exe: &Path) -> [(String, String); 3] {
    let exe = exe.display();
    [
        (class_key(""), TYPE_NAME.to_owned()),
        (class_key(r"\DefaultIcon"), format!(r#""{exe}",-{ICON_ID}"#)),
        (
            class_key(r"\shell\open\command"),
            format!(r#""{exe}" "%1""#),
        ),
    ]
}

/// Makes the account's registration match `wanted` for the exe at `exe`. `machine` is only read.
/// Safe to repeat: only what differs is written, which also repairs a moved exe. Returns how many
/// values changed.
///
/// # Errors
/// A registry call failed.
pub fn sync(
    user: &dyn Registry,
    machine: &dyn Registry,
    exe: &Path,
    wanted: bool,
) -> Result<usize, Error> {
    let machine_wide = is_ours(machine.read(&extension_key(), "")?.as_ref());
    if !wanted {
        return remove(user, machine_wide);
    }
    if machine_wide && starts(machine, exe) && !has_other_owner(user, machine)? {
        let changed = remove(user, false)?;
        // What is left names a program that is gone, and would hide the machine-wide default.
        let gone = delete(user, &extension_key(), "")?;
        user.delete_key_if_empty(&extension_key())?;
        return Ok(changed + gone);
    }
    let mut changed = 0;
    for (key, text) in class_values(exe) {
        changed += set(user, &key, "", &text)?;
    }
    changed += set(user, &open_with_key(), PROG_ID, "")?;
    if !has_other_owner(user, machine)? {
        changed += set(user, &extension_key(), "", PROG_ID)?;
    }
    Ok(changed)
}

/// Removes the account's registration, for the uninstaller. Another program's values stay.
/// Returns how many values were removed.
///
/// # Errors
/// A registry call failed.
pub fn unregister(user: &dyn Registry) -> Result<usize, Error> {
    remove(user, false)
}

/// Whether the account's registration starts `exe`, and not another copy of Slide.
pub fn starts(reg: &dyn Registry, exe: &Path) -> bool {
    reg.read(&class_key(r"\shell\open\command"), "")
        .ok()
        .flatten()
        .and_then(|value| value.as_sz())
        .and_then(|command| registered_exe(&command))
        .is_some_and(|path| same_exe(&path, exe))
}

/// Removes what [`sync`] writes. With `hide`, the account's default stays empty, over the
/// machine-wide one.
fn remove(user: &dyn Registry, hide: bool) -> Result<usize, Error> {
    let mut changed = 0;
    for (key, _) in class_values(Path::new("")) {
        changed += delete(user, &key, "")?;
    }
    changed += delete(user, &open_with_key(), PROG_ID)?;
    let extension = extension_key();
    let current = user.read(&extension, "")?;
    if is_ours(current.as_ref()) || is_empty(current.as_ref()) {
        changed += if hide {
            set(user, &extension, "", "")?
        } else {
            delete(user, &extension, "")?
        };
    }
    // Deepest first; a key somebody else put something in stays.
    for key in [
        class_key(r"\shell\open\command"),
        class_key(r"\shell\open"),
        class_key(r"\shell"),
        class_key(r"\DefaultIcon"),
        class_key(""),
        open_with_key(),
        extension,
    ] {
        user.delete_key_if_empty(&key)?;
    }
    Ok(changed)
}

/// Whether another program has the type: the account's default counts before the machine's. A
/// class that is registered nowhere belongs to a program that is gone.
fn has_other_owner(user: &dyn Registry, machine: &dyn Registry) -> Result<bool, Error> {
    let mut default = user.read(&extension_key(), "")?;
    if is_empty(default.as_ref()) {
        default = machine.read(&extension_key(), "")?;
    }
    if is_empty(default.as_ref()) || is_ours(default.as_ref()) {
        return Ok(false);
    }
    let Some(class) = default.and_then(|value| value.as_sz()) else {
        return Ok(true);
    };
    let key = format!(r"{CLASSES}\{class}");
    Ok(user.key_exists(&key)? || machine.key_exists(&key)?)
}

fn is_ours(default: Option<&RegValue>) -> bool {
    default
        .and_then(RegValue::as_sz)
        .is_some_and(|text| text.eq_ignore_ascii_case(PROG_ID))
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
        machine.put(EXT, "", PROG_ID);
        machine.put(COMMAND, "", &format!(r#""{exe}" "%1""#));
        machine
    }

    #[test]
    fn on_registers_once_and_off_leaves_nothing() {
        let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
        assert_eq!(sync(&user, &machine, exe(), true).unwrap(), 5);
        assert_eq!(user.text(EXT, "").as_deref(), Some("Slide.Project"));
        assert_eq!(user.text(OPEN_WITH, PROG_ID).as_deref(), Some(""));
        assert_eq!(user.text(CLASS, "").as_deref(), Some("Slide project"));
        assert_eq!(user.text(ICON, ""), Some(format!(r#""{EXE}",-2"#)));
        assert_eq!(user.text(COMMAND, ""), Some(format!(r#""{EXE}" "%1""#)));
        assert!(starts(&user, exe()));

        let writes = user.writes();
        assert_eq!(sync(&user, &machine, exe(), true).unwrap(), 0);
        assert_eq!(user.writes(), writes, "nothing written again");

        assert_eq!(sync(&user, &machine, exe(), false).unwrap(), 5);
        assert!(user.snapshot().is_empty(), "{:?}", user.snapshot());
        assert_eq!(sync(&user, &machine, exe(), false).unwrap(), 0);
    }

    #[test]
    fn a_moved_exe_is_repaired() {
        let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
        sync(&user, &machine, Path::new(r"C:\Old\slide.exe"), true).unwrap();
        assert!(!starts(&user, exe()));
        assert_eq!(sync(&user, &machine, exe(), true).unwrap(), 2);
        assert!(starts(&user, exe()));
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

            sync(&user, &machine, exe(), true).unwrap();
            assert_ne!(user.text(EXT, "").as_deref(), Some(PROG_ID));
            assert_eq!(user.text(OPEN_WITH, PROG_ID).as_deref(), Some(""));

            sync(&user, &machine, exe(), false).unwrap();
            assert_eq!((user.snapshot(), machine.snapshot()), before);
        }
    }

    #[test]
    fn the_default_of_a_program_that_is_gone_is_taken() {
        let (user, machine) = (MemoryRegistry::default(), MemoryRegistry::default());
        user.put(EXT, "", "Gone.Deck");
        sync(&user, &machine, exe(), true).unwrap();
        assert_eq!(user.text(EXT, "").as_deref(), Some(PROG_ID));

        // Installed for all users, it goes: it would hide what the installer registered.
        let (user, machine) = (MemoryRegistry::default(), installed_for_all(EXE));
        user.put(EXT, "", "Gone.Deck");
        assert_eq!(sync(&user, &machine, exe(), true).unwrap(), 1);
        assert!(user.snapshot().is_empty(), "{:?}", user.snapshot());
    }

    /// The account's own program for the type stays, also over an install for all users.
    #[test]
    fn an_accounts_own_program_stays_over_an_install_for_all_users() {
        let (user, machine) = (MemoryRegistry::default(), installed_for_all(EXE));
        user.put(EXT, "", "Other.Deck");
        user.put(r"Software\Classes\Other.Deck", "", "Deck");
        sync(&user, &machine, exe(), true).unwrap();
        assert_eq!(user.text(EXT, "").as_deref(), Some("Other.Deck"));
        assert_eq!(user.text(OPEN_WITH, PROG_ID).as_deref(), Some(""));
    }

    /// Installed for all users: the account needs nothing, and off hides the machine-wide type.
    #[test]
    fn an_install_for_all_users_is_hidden_and_shown_again() {
        let user = MemoryRegistry::default();
        let machine = installed_for_all(EXE);
        let before = machine.snapshot();
        assert_eq!(sync(&user, &machine, exe(), true).unwrap(), 0);
        assert!(user.snapshot().is_empty());

        assert_eq!(sync(&user, &machine, exe(), false).unwrap(), 1);
        assert_eq!(user.text(EXT, "").as_deref(), Some(""));
        assert_eq!(sync(&user, &machine, exe(), false).unwrap(), 0, "once");

        assert_eq!(sync(&user, &machine, exe(), true).unwrap(), 1);
        assert!(user.snapshot().is_empty());
        assert_eq!(machine.snapshot(), before, "never written");
    }

    /// The machine-wide type starts another copy of Slide: this one registers for the account.
    #[test]
    fn a_copy_beside_an_install_for_all_users_registers_itself() {
        let user = MemoryRegistry::default();
        let machine = installed_for_all(r"C:\Program Files\Slide\slide.exe");
        sync(&user, &machine, exe(), true).unwrap();
        assert!(starts(&user, exe()));
        assert_eq!(user.text(EXT, "").as_deref(), Some(PROG_ID));
    }

    #[test]
    fn the_uninstaller_removes_only_what_is_slides() {
        let (user, machine) = (MemoryRegistry::default(), installed_for_all(EXE));
        user.put(OPEN_WITH, "Other.Deck", "");
        let before = user.snapshot();
        sync(&user, &machine, exe(), false).unwrap();
        unregister(&user).unwrap();
        assert_eq!(user.snapshot(), before, "the hidden default goes too");
    }

    /// The installer and the exe's resources spell out the same names.
    #[test]
    fn the_installer_and_the_icon_agree() {
        let script = include_str!("../../../installer/slide.iss");
        assert!(script.contains(&format!(r#"#define ProjectClass "{PROG_ID}""#)));
        assert!(script.contains(&format!("slide.exe\"\",-{ICON_ID}\"")));
        assert!(script.contains(&format!(r#"ValueData: "{TYPE_NAME}""#)));
        let resources = include_str!("../../app/slide.rc");
        assert!(resources.contains(&format!("\n{ICON_ID} ICON ")));
    }
}
