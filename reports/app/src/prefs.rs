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

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use craft::settings::ReadOnlyReason;
    use craft::window::restore::MAIN;
    use wordcraft_engine::Session;

    use super::*;

    fn opened(dir: &Path) -> (SharedSettings<Prefs>, LoadReport) {
        open_in(Some(dir.to_path_buf()), &mut Store::in_memory())
    }

    fn names(dir: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(dir).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn what_is_chosen_is_there_the_next_time() {
        let dir = tempfile::tempdir().unwrap();
        // The folder is made at the first start.
        let dir = dir.path().join("Slide Reports");
        let (settings, report) = opened(&dir);
        assert_eq!(report.source, Source::Defaults);
        assert!(!report.has_problems(), "{report:?}");
        assert_eq!(*settings.lock().get(), Prefs::default());
        settings.lock().update(|prefs| {
            prefs.author = Some("Μαρία".into());
            prefs.recent = vec![r"C:\Clients\Letter.report.docx".into()];
            prefs.show_discord = false;
        });
        settings.lock().flush().unwrap();
        let (settings, report) = opened(&dir);
        assert_eq!(report.source, Source::File);
        let settings = settings.lock();
        let prefs = settings.get();
        assert_eq!(prefs.author.as_deref(), Some("Μαρία"));
        assert_eq!(prefs.recent, [r"C:\Clients\Letter.report.docx"]);
        assert!(!prefs.show_discord);
    }

    #[test]
    fn a_damaged_file_is_put_aside_and_does_not_stop_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        // As after a computer that went off while it was written.
        let damaged = "author = \"Maria\"\nlanguage = \"e";
        std::fs::write(&file, damaged).unwrap();
        let (settings, report) = opened(dir.path());
        assert!(report.has_problems());
        assert_eq!(*settings.lock().get(), Prefs::default());
        let aside = report.broken_moved_to.unwrap();
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), damaged);
        settings
            .lock()
            .update(|prefs| prefs.author = Some("New".into()));
        settings.lock().flush().unwrap();
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), damaged);
        let (settings, report) = opened(dir.path());
        assert!(!report.has_problems());
        assert_eq!(settings.lock().get().author.as_deref(), Some("New"));
    }

    #[test]
    fn one_wrong_value_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let text = "schema_version = 1\n# by hand\nauthor = \"Maria\"\nrecentCount = \"many\"\nlater = 3\n";
        std::fs::write(&file, text).unwrap();
        let (settings, report) = opened(dir.path());
        assert_eq!(report.section_errors.len(), 1, "{report:?}");
        assert_eq!(settings.lock().get().author.as_deref(), Some("Maria"));
        let count = Prefs::default().recent_count;
        assert_eq!(settings.lock().get().recent_count, count);
        settings.lock().update(|prefs| prefs.dark_page = true);
        settings.lock().flush().unwrap();
        // What this version does not know stays, for one that does.
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("later = 3") && text.contains("# by hand"));
    }

    #[test]
    fn settings_of_a_later_version_are_read_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let text = "schema_version = 99\nauthor = \"Maria\"\n";
        std::fs::write(&file, text).unwrap();
        let (settings, report) = opened(dir.path());
        let why = report.read_only.unwrap();
        assert!(matches!(why, ReadOnlyReason::NewerSchema { file: 99, .. }));
        assert_eq!(settings.lock().get().author.as_deref(), Some("Maria"));
        settings.lock().update(|prefs| prefs.author = None);
        assert!(settings.lock().flush().is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        assert_eq!(names(dir.path()), ["config.toml"]);
    }

    #[test]
    fn a_folder_that_cannot_be_made_does_not_stop_the_start() {
        let dir = tempfile::tempdir().unwrap();
        // A file is in its place.
        let taken = dir.path().join("Slide Reports");
        std::fs::write(&taken, "mine").unwrap();
        let (settings, report) = opened(&taken);
        assert!(report.read_only.is_some());
        settings.lock().update(|prefs| prefs.dark_page = true);
        assert!(settings.lock().get().dark_page, "it holds for this time");
        assert!(settings.lock().flush().is_err());
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "mine");
        let (settings, report) = open_in(None, &mut Store::in_memory());
        assert!(!report.has_problems());
        assert!(!settings.lock().is_persistent());
    }

    #[test]
    fn a_file_of_two_programs_at_once_has_what_both_changed() {
        let dir = tempfile::tempdir().unwrap();
        opened(dir.path()).0.lock().flush().unwrap();
        let (one, other) = (opened(dir.path()).0, opened(dir.path()).0);
        one.lock().update(|prefs| prefs.recent = vec!["one".into()]);
        one.lock().flush().unwrap();
        other.lock().update(|prefs| {
            prefs.recent = vec!["other".into()];
            prefs.author = Some("Maria".into());
        });
        other.lock().flush().unwrap();
        let settings = opened(dir.path()).0;
        let prefs = settings.lock().get().clone();
        assert_eq!(prefs.recent, ["other", "one"]);
        assert_eq!(prefs.author.as_deref(), Some("Maria"));
    }

    #[test]
    fn the_old_file_is_taken_over_once_with_the_place_of_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("ui.json");
        let text = r#"{"author": "Maria", "dictionary": ["zqxold"],
            "window": {"position": [40.0, 50.0], "width": 900.0, "height": 700.0, "maximized": true}}"#;
        std::fs::write(&old, text).unwrap();
        let places = dir.path().join("window.json");
        let mut placement = Store::at(&places);
        let (settings, report) = open_in(Some(dir.path().into()), &mut placement);
        assert_eq!(report.source, Source::Legacy(old.clone()));
        assert_eq!(settings.lock().get().author.as_deref(), Some("Maria"));
        settings.lock().flush().unwrap();
        let place = Store::at(&places).get(MAIN).unwrap();
        assert!(place.maximized);
        assert_eq!(place.position_px, Some([40, 50]));
        // It is left there, and counts no more.
        assert_eq!(std::fs::read_to_string(&old).unwrap(), text);
        std::fs::write(&old, r#"{"author": "Other"}"#).unwrap();
        let (settings, report) = opened(dir.path());
        assert_eq!(report.source, Source::File);
        assert_eq!(settings.lock().get().author.as_deref(), Some("Maria"));
        assert_eq!(settings.lock().get().dictionary, ["zqxold"]);
    }

    #[test]
    fn an_old_file_that_cannot_be_read_is_passed_by() {
        for text in ["", "[1, 2]", "{\"author\": ", "{\"window\": 3}"] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("ui.json"), text).unwrap();
            let mut placement = Store::in_memory();
            let (settings, _) = open_in(Some(dir.path().into()), &mut placement);
            assert_eq!(settings.lock().get().author, None, "{text}");
            assert!(placement.get(MAIN).is_none(), "{text}");
        }
    }

    /// The words of a dictionary file are for the whole process, so all is in one test.
    #[test]
    fn words_are_added_to_the_dictionary_that_was_read() {
        let dir = tempfile::tempdir().unwrap();
        let default = dir.path().join("custom-dictionary.txt");
        let (settings, _) = opened(dir.path());
        let load = || {
            let mut session = Session::new(wordcraft_doc::Document::new());
            load_user_dictionary(&mut session, &settings, default.clone());
            session.user_dict_path
        };
        let has = |word: &str| {
            let words = wordcraft_engine::proof::user_dictionary();
            words.iter().any(|held| held == word)
        };
        assert_eq!(load().as_ref(), Some(&default), "it may be made there");
        std::fs::write(&default, "zqxdefault\n").unwrap();
        assert_eq!(load().as_ref(), Some(&default));
        assert!(has("zqxdefault"));
        assert_eq!(settings.lock().get().dictionary, ["zqxdefault"]);

        let own = dir.path().join("Own.dic");
        let name = own.to_str().unwrap().to_owned();
        settings
            .lock()
            .update(|prefs| prefs.editing.custom_dictionary = Some(name.clone()));
        // While it is away nothing is written in the other one in its place.
        assert_eq!(load(), None);
        assert!(has("zqxdefault"));
        std::fs::write(&own, "zqxown\r\n").unwrap();
        assert_eq!(load().as_ref(), Some(&own));
        assert!(has("zqxown") && !has("zqxdefault"));
        assert_eq!(std::fs::read_to_string(&default).unwrap(), "zqxdefault\n");
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "zqxown\r\n");
        let kept = settings.lock().get().editing.custom_dictionary.clone();
        assert_eq!(kept, Some(name));
        for word in ["zqxown", "zqxdefault"] {
            wordcraft_engine::proof::remove_word(word);
        }
    }

    #[test]
    fn fonts_are_looked_for_again_when_one_was_added() {
        use std::sync::{Arc, mpsc};
        use std::time::Duration;

        let catalog = Arc::new(Catalog::of_files(Vec::new()));
        let (woke, heard) = mpsc::channel();
        let refresh = user_font_refresh(Arc::clone(&catalog), move || {
            let _ = woke.send(());
        });
        // Many at once are looked for together, and the last is not missed.
        for _ in 0..50 {
            refresh();
        }
        assert!(heard.recv_timeout(Duration::from_secs(20)).is_ok());
        drop(refresh);
        let more = std::iter::from_fn(|| heard.recv_timeout(Duration::from_secs(20)).ok());
        assert!(more.count() < 50);
    }
}
