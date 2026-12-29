// From WordCraft (https://github.com/storytold/wordcraft), MIT OR Apache-2.0: see LICENSES.
// Changed for Slide Reports.

//! Where WordCraft keeps its settings and the files beside them: the settings store (with the
//! one-time import of the old `ui.json`), the custom dictionary and the user's fonts.
//!
//! Every path comes from [`wordcraft_control_key::settings_dir`], the one settings-folder rule,
//! so `config.toml`, `window.json`, logs, recovery, fonts and templates share a folder. Runs
//! without preferences (`WORDCRAFT_NO_PREFS`, agents' test runs) neither read nor write any of it.

use std::io::Read;
use std::path::{Path, PathBuf};

use craft::font_manager::Catalog;
use craft::settings::{
    LegacyFile, LoadReport, Location, OpenOptions, SettingsStore, SharedSettings, Source,
};
use craft::window::restore::Store;
use wordcraft_fonts::FontDb;
use wordcraft_ui_egui::prefs::{Prefs, import_legacy_window, legacy_ui_json_slots};

/// The most of an old `ui.json` read for its window entry; the file is a few kilobytes.
const LEGACY_LIMIT: u64 = 8 << 20;

/// Whether this run reads and writes preferences.
pub(crate) fn enabled() -> bool {
    std::env::var_os("WORDCRAFT_NO_PREFS").is_none()
}

/// `custom-dictionary.txt` in the settings folder: the words Add to Dictionary kept (#40).
pub(crate) fn user_dict_path() -> Option<PathBuf> {
    wordcraft_control_key::settings_dir().map(|b| b.join(wordcraft_engine::Session::USER_DICT_FILE))
}

/// `Normal.dotx` in the settings folder: the Normal template new documents start from (#4237).
/// Runs without preferences have none, so they use the built-in formatting and never change it.
pub(crate) fn normal_store()
-> Option<std::sync::Arc<dyn wordcraft_engine::normal_template::NormalStore>> {
    if !enabled() {
        return None;
    }
    let dir = wordcraft_control_key::settings_dir()?;
    Some(wordcraft_engine::normal_template::FileStore::in_dir(&dir))
}

/// Opens the settings store in the settings folder, or in memory when `enabled` is false or there
/// is no folder. On a first run after the move from `ui.json` the old file's settings are
/// imported, and its window entry goes into `placement`, which `LegacyFile::parse` cannot reach.
pub(crate) fn open(enabled: bool, placement: &mut Store) -> (SharedSettings<Prefs>, LoadReport) {
    open_in(
        wordcraft_control_key::settings_dir().filter(|_| enabled),
        placement,
    )
}

/// [`open`] over an explicit settings folder (`None` keeps everything in memory).
fn open_in(dir: Option<PathBuf>, placement: &mut Store) -> (SharedSettings<Prefs>, LoadReport) {
    let mut options = match &dir {
        Some(dir) => OpenOptions::new(Location::Dir(dir.clone())),
        None => OpenOptions::new(Location::Memory),
    };
    if let Some(dir) = &dir {
        options = options.legacy(vec![LegacyFile {
            paths: vec![dir.join("ui.json")],
            parse: legacy_ui_json_slots,
        }]);
    }
    let (store, report) = SettingsStore::<Prefs>::open_with(options);
    if let Source::Legacy(path) = &report.source {
        import_window(path, placement);
    }
    (SharedSettings::new(store), report)
}

/// Moves the window place of the legacy file at `path` into `placement` and saves it.
fn import_window(path: &Path, placement: &mut Store) {
    let mut bytes = Vec::new();
    if let Err(e) =
        std::fs::File::open(path).and_then(|f| f.take(LEGACY_LIMIT).read_to_end(&mut bytes))
    {
        log::debug!(
            "preferences: cannot read {} for its window place: {e}",
            path.display()
        );
        return;
    }
    import_legacy_window(&bytes, placement);
    if let Err(e) = placement.save() {
        log::warn!("window place: {e}");
    }
}

/// Loads the custom dictionary into the spell checker and counts its words as loaded settings:
/// the words only the file has are in `Prefs::dictionary`, so the app's preferences list is the
/// whole dictionary (#3773). `default_path` is `custom-dictionary.txt` in the settings folder.
///
/// A bound custom dictionary file (`editing.custom_dictionary`, #5840) that reads is the source of
/// truth and the write target. If it is missing or unreadable, the default file is read for
/// spelling only and `user_dict_path` stays unset, so later writes never go to the default file
/// while the setting still names the custom one. With no custom file, the default is read and written.
pub(crate) fn load_user_dictionary(
    session: &mut wordcraft_engine::Session,
    settings: &SharedSettings<Prefs>,
    default_path: PathBuf,
) {
    session.default_user_dict_path = Some(default_path.clone());
    let custom = settings
        .lock()
        .get()
        .editing
        .custom_dictionary
        .as_ref()
        .map(PathBuf::from);
    let mut words = Vec::new();
    let mut loaded = false;
    if let Some(p) = &custom {
        if p.is_file() {
            match wordcraft_engine::custom_dict::load_custom_dictionary_replacing(p) {
                Ok(w) => {
                    words = w;
                    session.user_dict_path = Some(p.clone());
                    loaded = true;
                }
                Err(e) => log::warn!("custom dictionary: failed to load '{}': {e}", p.display()),
            }
        } else {
            log::warn!("custom dictionary: '{}' is not a regular file", p.display());
        }
    }
    if !loaded {
        if default_path.is_file() {
            if custom.is_some() {
                match wordcraft_engine::custom_dict::load_custom_dictionary_replacing(&default_path)
                {
                    Ok(w) => words = w,
                    Err(e) => log::warn!(
                        "default dictionary: failed to load '{}': {e}",
                        default_path.display()
                    ),
                }
            } else {
                words = wordcraft_proof::load_user_dictionary(&default_path);
                session.user_dict_path = Some(default_path);
            }
        } else if custom.is_none() {
            // A missing default file is not a replacement: keep any words restored from preferences.
            session.user_dict_path = Some(default_path);
        }
    }
    settings.lock().update(|prefs| {
        for word in words {
            if !prefs.dictionary.contains(&word) {
                prefs.dictionary.push(word);
            }
        }
    });
}

/// Fonts the user added (#582) live in `fonts` in the settings folder: load them, and store fonts
/// added later there. Runs without preferences neither read nor keep them.
pub(crate) fn load_user_fonts() -> bool {
    if !enabled() {
        return false;
    }
    let Some(dir) = wordcraft_control_key::settings_dir().map(|d| d.join("fonts")) else {
        return false;
    };
    load_user_fonts_in(dir, FontDb::global(), Catalog::global());
    true
}

fn load_user_fonts_in(dir: PathBuf, db: &FontDb, catalog: &Catalog) {
    let (loaded, skipped) = db.load_user_fonts(&dir);
    if !loaded.is_empty() || !skipped.is_empty() {
        log::info!(
            "user fonts: {} loaded, {} skipped from {}",
            loaded.len(),
            skipped.len(),
            dir.display()
        );
    }
    // The picker reads the same private source on its first scan, including a folder that
    // doesn't exist yet. A link in the folder must not add more directories to the scan.
    catalog.set_confined_dirs(vec![dir.clone()]);
    catalog.set_app_dirs(vec![dir]);
}

/// Scan off the UI thread, with at most one more refresh queued during a scan. Add Font may
/// finish several files in one turn, and a removal during a scan needs a subsequent scan. If the
/// worker thread can't be started, each refresh scans on the calling thread instead.
pub(crate) fn user_font_refresh(
    catalog: std::sync::Arc<Catalog>,
    wake: impl Fn() + Clone + Send + 'static,
) -> Box<dyn Fn()> {
    let (request, pending) = std::sync::mpsc::sync_channel(1);
    let worker_catalog = catalog.clone();
    let worker_wake = wake.clone();
    match std::thread::Builder::new()
        .name("wordcraft-user-fonts".into())
        .spawn(move || {
            while pending.recv().is_ok() {
                worker_catalog.rescan();
                worker_wake();
            }
        }) {
        Ok(_) => Box::new(move || {
            let _ = request.try_send(());
        }),
        Err(error) => {
            log::warn!("couldn't start the user font catalog worker: {error}");
            Box::new(move || {
                catalog.rescan();
                wake();
            })
        }
    }
}
