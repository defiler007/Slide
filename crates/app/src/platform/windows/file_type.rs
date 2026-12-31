// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Keeps the file types of projects and libraries (`arke_core::file_type`) in step with "Open
//! .slide, .slidelib and .slidereport files with Slide".
//!
//! Only an installed copy (the installer's, winget's, Scoop's) registers. It stays where it is; an
//! exe run from where it was downloaded may be gone tomorrow, or run beside the installed copy
//! and take the type from it. Settings dims the switch there.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::file_type;
use arke_core::folder_handler::{Error, Registry};
use gpui::{App, Entity};

use super::folder_handler::shell_allowed;
use super::registry::{MachineRegistry, UserRegistry};
use super::shell_notify::tell_associations_changed;
use crate::settings::SettingsStore;

/// Where the type is registered, and for which exe.
struct FileType {
    user: Arc<dyn Registry>,
    /// Only read.
    machine: Arc<dyn Registry>,
    exe: PathBuf,
    /// Tells the shell, after a change only.
    changed: Box<dyn Fn() + Send>,
}

impl FileType {
    fn sync(&self, wanted: bool) {
        let is_there = |program: &Path| program.is_file();
        match file_type::sync(&*self.user, &*self.machine, &self.exe, wanted, is_there) {
            Ok(0) => {}
            Ok(values) => {
                log::info!("file types on: {wanted}, {values} values changed");
                (self.changed)();
            }
            Err(err) => log::warn!("file types: cannot register: {err}"),
        }
    }
}

/// Follows the setting for the rest of the run: at the start (which repairs the registration) and
/// each time it changes.
pub(crate) fn follow(store: &Entity<SettingsStore>, cx: &mut App) {
    if !shell_allowed() || !crate::update::installed() {
        return;
    }
    let Ok(exe) = crate::paths::own_exe() else {
        return;
    };
    let real = FileType {
        user: Arc::new(UserRegistry),
        machine: Arc::new(MachineRegistry),
        exe,
        changed: Box::new(tell_associations_changed),
    };
    follow_with(store, real, cx);
}

/// [`follow`]; the registry work is on a thread of its own, where only the latest setting counts.
fn follow_with(store: &Entity<SettingsStore>, file_type: FileType, cx: &mut App) {
    let (tx, rx) = flume::unbounded::<bool>();
    crate::platform::spawn_thread("file-type", move || {
        while let Ok(first) = rx.recv() {
            file_type.sync(rx.try_iter().last().unwrap_or(first));
        }
    });
    let mut applied: Option<bool> = None;
    let mut follow = move |store: &SettingsStore| {
        // Before settings load the values are defaults.
        if !store.loaded {
            return;
        }
        let wanted = store.settings.project_file_type;
        if applied.replace(wanted) != Some(wanted) {
            let _ = tx.send(wanted);
        }
    };
    follow(store.read(cx));
    cx.observe(store, move |store, cx| follow(store.read(cx)))
        .detach();
}

/// Whether the account's project files open with this exe, and not with another copy of Slide.
pub(crate) fn opens_this_exe() -> bool {
    shell_allowed()
        && crate::paths::own_exe().is_ok_and(|exe| file_type::starts(&UserRegistry, &exe))
}

/// Removes the account's registration (the uninstaller's step). Blocking.
pub(crate) fn unregister() -> Result<(), Error> {
    if shell_allowed() && file_type::unregister(&UserRegistry)? > 0 {
        tell_associations_changed();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use arke_core::folder_handler::MemoryRegistry;
    use gpui::TestAppContext;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    const EXT: &str = r"Software\Classes\.slide";

    fn wait_for(cx: &mut TestAppContext, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            cx.run_until_parked();
            assert!(Instant::now() < deadline, "timed out waiting for: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// On by default: registered once the settings are read, and the switch applies at once. The
    /// shell hears of each change, and of nothing else.
    #[gpui::test]
    fn the_registration_follows_the_setting(cx: &mut TestAppContext) {
        let user = Arc::new(MemoryRegistry::default());
        let told = Arc::new(AtomicUsize::new(0));
        let told_by = |times: usize| {
            let told = Arc::clone(&told);
            move || told.load(Ordering::SeqCst) == times
        };
        let file_type = || {
            let told = Arc::clone(&told);
            FileType {
                user: Arc::clone(&user) as Arc<dyn Registry>,
                machine: Arc::new(MemoryRegistry::default()),
                exe: PathBuf::from(r"C:\Apps\Slide\slide.exe"),
                changed: Box::new(move || {
                    told.fetch_add(1, Ordering::SeqCst);
                }),
            }
        };
        let store = cx.update(|cx| {
            let store = SettingsStore::global(cx);
            follow_with(&store, file_type(), cx);
            store
        });
        cx.run_until_parked();
        assert_eq!(user.writes(), 0, "not before the settings are read");

        cx.update(|cx| store.update(cx, SettingsStore::mark_loaded));
        wait_for(cx, "registered", told_by(1));
        assert_eq!(
            user.text(EXT, "").as_deref(),
            Some(file_type::PROJECT.class)
        );

        // The next start finds everything there.
        file_type().sync(true);
        assert!(told_by(1)(), "nothing changed, so the shell isn't told");

        cx.update(|cx| {
            store.update(cx, |s, cx| s.update(|st| st.project_file_type = false, cx));
        });
        wait_for(cx, "removed", told_by(2));
        assert!(user.snapshot().is_empty());
    }
}
