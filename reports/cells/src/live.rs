// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Follows a project, so that a report shows what is saved in Slide at once.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use arke_project::{
    DATA_DIR, FROZEN_FILE, NumberStyle, OpenProject, PROJECT_STATE, SIGNOFFS_FILE, docs_dir,
    is_list_path, is_slide_path,
};
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::places::places_now;
use crate::record::{Place, Report, Tag};
use crate::source::{Gone, Snapshot, find_project, project_at};
use crate::work_out::{Shown, work_out};

/// A save changes several files: how long it has to be quiet, and how long that is waited for at
/// most.
const QUIET: Duration = Duration::from_millis(40);
const QUIET_WAIT: Duration = Duration::from_millis(400);
/// How often the project is looked at in case nothing was said, as on some network drives.
const LOOK: Duration = Duration::from_secs(5);

/// The cells of a report as they are now.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    /// The number of the report that they belong to: see [`Live::follow`].
    pub report: u64,
    /// Where the project is that was read.
    pub root: Option<PathBuf>,
    /// In the order of the report.
    pub cells: Vec<Shown>,
    /// The tags of the project. If it cannot be read, those that the report goes by, as they were.
    pub tags: Vec<Tag>,
    /// The cells of checklists that its formulas name, as they are now or were last.
    pub places: Vec<Place>,
}

enum Word {
    Follow(Box<Job>),
    Changed,
    End,
}

struct Job {
    number: u64,
    report: Report,
    places: Vec<PathBuf>,
    /// The project was found at one of `places`. A copy of it, such as last year's, has the same id:
    /// so the one where the report was last no longer stands for it.
    is_own: bool,
}

/// Works out a report on a thread of its own, again after each change in its project. Ends when it
/// is dropped.
#[derive(Debug)]
pub struct Live {
    words: Sender<Word>,
    last: u64,
}

impl Live {
    /// Starts the thread, which tells `on_update` what there is to show.
    ///
    /// # Errors
    ///
    /// Fails if the system has no thread to give.
    pub fn start(
        style: NumberStyle,
        on_update: impl Fn(Update) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (words, heard) = channel();
        let mut follower = Follower {
            words: words.clone(),
            style,
            job: None,
            watched: None,
            told: None,
        };
        std::thread::Builder::new()
            .name("report-cells".into())
            .spawn(move || follower.run(&heard, on_update))?;
        Ok(Self { words, last: 0 })
    }

    /// Follows `report` from now on. Its project is looked for at `places`, such as where the report
    /// is, and then where it was last. Returns the number that the updates about it have.
    pub fn follow(&mut self, report: Report, places: Vec<PathBuf>) -> u64 {
        self.last += 1;
        let job = Job {
            number: self.last,
            report,
            places,
            is_own: false,
        };
        // The thread only ends with this.
        let _ = self.words.send(Word::Follow(Box::new(job)));
        self.last
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.words.send(Word::End);
    }
}

/// The project that is watched, until this is dropped.
struct Watched {
    root: PathBuf,
    id: String,
    /// Sums up its files when they were last read.
    print: u64,
    _watcher: Option<RecommendedWatcher>,
}

struct Follower {
    words: Sender<Word>,
    style: NumberStyle,
    job: Option<Job>,
    watched: Option<Watched>,
    /// The last update.
    told: Option<Update>,
}

impl Follower {
    fn run(&mut self, heard: &Receiver<Word>, on_update: impl Fn(Update)) {
        loop {
            let word = if self.job.is_some() {
                heard.recv_timeout(LOOK)
            } else {
                heard.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match word {
                Ok(word) => {
                    if !self.hear(word) {
                        return;
                    }
                    let until = Instant::now() + QUIET_WAIT;
                    while Instant::now() < until {
                        match heard.recv_timeout(QUIET) {
                            Ok(word) => {
                                if !self.hear(word) {
                                    return;
                                }
                            }
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) if self.is_same() => continue,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if let Some(update) = self.look() {
                on_update(update);
            }
        }
    }

    /// Whether to go on.
    fn hear(&mut self, word: Word) -> bool {
        match word {
            Word::Follow(job) => self.job = Some(*job),
            Word::Changed => {}
            Word::End => return false,
        }
        true
    }

    /// Whether nothing changed since the project was read.
    fn is_same(&self) -> bool {
        self.watched.as_ref().is_some_and(|held| {
            is_at(&held.root, &held.id) && files_print(&held.root) == held.print
        })
    }

    /// Reads the project again. `None` if that comes to the same.
    fn look(&mut self) -> Option<Update> {
        let job = self.job.as_mut()?;
        let project = job.report.project.as_ref();
        let id = project.map(|project| project.id.clone());
        let last = project.map(|project| project.path.clone());
        let found = id.and_then(|id| {
            let own = find_project(&id, &job.places);
            job.is_own |= own.is_some();
            own.or_else(|| find_project(&id, last.as_slice()).filter(|_| !job.is_own))
        });
        let stays = |held: &Watched| {
            let same = |found: &OpenProject| found.root == held.root && found.file.id == held.id;
            found.as_ref().is_some_and(same)
        };
        if !self.watched.as_ref().is_some_and(stays) {
            self.watched = found.map(|project| Watched {
                _watcher: watch(&project.root, self.words.clone()),
                root: project.root,
                id: project.file.id,
                print: 0,
            });
        }
        let snapshot = match &mut self.watched {
            Some(held) => {
                // Before it is read: what changes meanwhile is looked at again.
                held.print = files_print(&held.root);
                Snapshot::read(&held.root).map_err(|_| {
                    held.print = 0;
                    Gone::Unreadable
                })
            }
            None => Err(Gone::Project),
        };
        let cells = work_out(
            &job.report,
            snapshot.as_ref().map_err(|why| *why),
            &self.style,
        );
        // If the project goes, these are the last values and names that were known.
        for (cell, shown) in job.report.cells.iter_mut().zip(&cells) {
            cell.last.clone_from(&shown.held);
            cell.label.clone_from(&shown.label);
        }
        let tags = match &snapshot {
            Ok(source) => {
                let tags = source.tags_after(&job.report.tags);
                job.report.set_tags(&tags);
                tags
            }
            Err(_) => job.report.tags.clone(),
        };
        if let Ok(source) = &snapshot {
            job.report.places = places_now(&job.report, source);
        }
        let update = Update {
            report: job.number,
            root: self.watched.as_ref().map(|held| held.root.clone()),
            cells,
            tags,
            places: job.report.places.clone(),
        };
        if self.told.as_ref() == Some(&update) {
            return None;
        }
        self.told = Some(update.clone());
        Some(update)
    }
}

fn is_at(root: &Path, id: &str) -> bool {
    project_at(root).is_ok_and(|project| project.file.id == id)
}

/// Beside the checklists: the state of the project, where the tags are that rules go by, and which
/// checklists are signed, with the results that those keep.
fn data_files(root: &Path) -> Vec<PathBuf> {
    [PROJECT_STATE, SIGNOFFS_FILE, FROZEN_FILE]
        .map(|name| root.join(DATA_DIR).join(name))
        .to_vec()
}

/// Sums up the files that values come from: checklists, the project file and [`data_files`]. Other
/// documents may be many and change nothing.
fn files_print(root: &Path) -> u64 {
    let mut files = data_files(root);
    let here = std::fs::read_dir(root).into_iter().flatten().flatten();
    files.extend(
        here.map(|entry| entry.path())
            .filter(|path| is_slide_path(path)),
    );
    let mut folders = vec![docs_dir(root)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if is_list_path(&path) {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut sum = DefaultHasher::new();
    for path in files {
        let about = std::fs::metadata(&path).ok();
        about
            .map(|about| (about.len(), about.modified().ok()))
            .hash(&mut sum);
        path.hash(&mut sum);
    }
    sum.finish()
}

/// Watches the project's own folder with all in it. A watch of a folder further down would keep
/// Windows from renaming the project.
fn watch(root: &Path, words: Sender<Word>) -> Option<RecommendedWatcher> {
    let (docs, data) = (docs_dir(root), data_files(root));
    let matters = move |path: &PathBuf| {
        path.extension().is_none_or(|ext| ext != "tmp")
            && (path.starts_with(&docs) || data.contains(path) || is_slide_path(path))
    };
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let changed = event.is_ok_and(|event| {
            // Whoever reads makes no change, though some systems tell of that too.
            !event.kind.is_access() && (event.need_rescan() || event.paths.iter().any(&matters))
        });
        if changed {
            let _ = words.send(Word::Changed);
        }
    })
    .ok()?;
    watcher.watch(root, RecursiveMode::Recursive).ok()?;
    Some(watcher)
}
