// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Follows a project, so that a report shows what is saved in Slide at once.

use std::collections::HashSet;
use std::fs::{DirEntry, Metadata};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use arke_project::{
    DATA_DIR, FROZEN_FILE, NumberStyle, OpenProject, PROJECT_STATE, SIGNOFFS_FILE, docs_dir,
    is_list_path, is_slide_path,
};
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::elsewhere::{Elsewhere, project_around};
use crate::network::{may_read, share_of};
use crate::places::places_now;
use crate::record::{Place, ProjectRef, Report, Tag};
use crate::source::{Gone, Snapshot, find_project, project_at, unreadable};
use crate::work_out::{Shown, work_out_at};

/// A save changes several files: how long it has to be quiet, and how long that is waited for at
/// most.
const QUIET: Duration = Duration::from_millis(40);
const QUIET_WAIT: Duration = Duration::from_millis(400);
/// How often the project is looked at in case nothing was said, as on some network drives.
const LOOK: Duration = Duration::from_secs(5);
/// How often the files themselves are asked then, as their folder can be wrong about them, and how
/// often is worked out again what goes by the time.
const LOOK_WELL: Duration = Duration::from_mins(1);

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
    /// How the project writes numbers, if it was read and says so.
    pub numbers: Option<NumberStyle>,
    /// Why nothing could be read of the project.
    pub away: Option<Gone>,
    /// The names of its checklists that could not be read.
    pub damaged: Vec<String>,
    /// The project that the report lies in, if that is another one.
    pub elsewhere: Option<Elsewhere>,
}

enum Word {
    Follow(Box<Job>),
    /// The shares of servers that may be looked at.
    Allow(Vec<String>),
    /// Whether the project is only looked at when it says that it changed.
    Rest(bool),
    Changed,
    End,
}

/// Reads the project with this id at the place where it was last, or says why that cannot be done.
pub type ReadLast = fn(&str, &Path) -> Result<OpenProject, Gone>;

/// The [`ReadLast`] of all but tests.
///
/// # Errors
///
/// Says why the project cannot be read.
pub fn read_last(id: &str, last: &Path) -> Result<OpenProject, Gone> {
    find_project(id, &[last.to_path_buf()])
        .ok_or_else(|| unreadable(id, &[], Some(last)).unwrap_or(Gone::Project))
}

struct Job {
    number: u64,
    report: Report,
    places: Vec<PathBuf>,
}

impl Job {
    /// Its project, and the one that it lies in if that is another. The path in the report is then
    /// where the project is: a copy of it, such as last year's, has the same id, so once it was
    /// found at one of `places`, the one where it was last no longer stands for it. That one is left
    /// alone unless it [may be read](may_read).
    fn find(
        &mut self,
        shares: &[String],
        read_last: ReadLast,
    ) -> (Result<OpenProject, Gone>, Option<ProjectRef>) {
        let Some(project) = &mut self.report.project else {
            return (Err(Gone::Project), None);
        };
        let mut around = None;
        let found = if let Some(found) = find_project(&project.id, &self.places) {
            Ok(found)
        } else if let Some(why) = unreadable(&project.id, &self.places, None) {
            Err(why)
        } else {
            around = project_around(&self.places).filter(|around| around.id != project.id);
            if may_read(&project.path, &self.places, shares) {
                read_last(&project.id, &project.path)
            } else if share_of(&project.path).is_some() {
                Err(Gone::Remote)
            } else {
                Err(Gone::Project)
            }
        };
        if let Ok(found) = &found {
            project.path.clone_from(&found.root);
        }
        (found, around)
    }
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
        Self::start_with(style, read_last, on_update)
    }

    /// As [`Self::start`], for tests, which must not look at a real server.
    ///
    /// # Errors
    ///
    /// Fails if the system has no thread to give.
    pub fn start_with(
        style: NumberStyle,
        read_last: ReadLast,
        on_update: impl Fn(Update) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (words, heard) = channel();
        let mut follower = Follower {
            words: words.clone(),
            style,
            read_last,
            shares: Vec::new(),
            rests: false,
            job: None,
            watched: None,
            around: None,
            by_time: false,
            looked_well: Instant::now(),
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
        };
        // The thread only ends with this.
        let _ = self.words.send(Word::Follow(Box::new(job)));
        self.last
    }

    /// Also looks for projects on these shares of servers from now on, as the person wants that.
    pub fn allow(&self, shares: Vec<String>) {
        let _ = self.words.send(Word::Allow(shares));
    }

    /// Whether the project is only looked at when it says that it changed, as for a report that is
    /// not in use.
    pub fn rest(&self, rests: bool) {
        let _ = self.words.send(Word::Rest(rests));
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
    /// Sums up its files when they were last read, as their folders tell of them.
    print: u64,
    /// The same as they tell themselves.
    own_print: u64,
    _watcher: Option<RecommendedWatcher>,
}

struct Follower {
    words: Sender<Word>,
    style: NumberStyle,
    read_last: ReadLast,
    /// The shares of servers that may be looked at.
    shares: Vec<String>,
    rests: bool,
    job: Option<Job>,
    watched: Option<Watched>,
    /// The other project that the report lies in, and what sums up its files.
    around: Option<(PathBuf, u64)>,
    /// Whether something in the report or the project goes by the time.
    by_time: bool,
    /// When the files themselves were last asked.
    looked_well: Instant,
    /// The last update.
    told: Option<Update>,
}

impl Follower {
    fn run(&mut self, heard: &Receiver<Word>, on_update: impl Fn(Update)) {
        loop {
            let word = if self.job.is_some() && !self.rests {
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
            Word::Allow(shares) => self.shares = shares,
            Word::Rest(rests) => self.rests = rests,
            Word::Changed => {}
            Word::End => return false,
        }
        true
    }

    /// Whether nothing changed since the project was read.
    fn is_same(&mut self) -> bool {
        let well = self.looked_well.elapsed() >= LOOK_WELL;
        if well {
            self.looked_well = Instant::now();
        }
        let is_read = |held: &Watched| {
            let print = if well { held.own_print } else { held.print };
            is_at(&held.root, &held.id) && files_print(&held.root, well) == print
        };
        let is_same = |(root, print): &(PathBuf, u64)| files_print(root, false) == *print;
        !(well && self.by_time)
            && self.watched.as_ref().is_some_and(is_read)
            && self.around.as_ref().is_none_or(is_same)
    }

    /// Reads the project again. `None` if that comes to the same.
    fn look(&mut self) -> Option<Update> {
        let job = self.job.as_mut()?;
        let (found, around) = job.find(&self.shares, self.read_last);
        let away = found.as_ref().err().copied();
        let stays = |held: &Watched| {
            let same = |found: &OpenProject| found.root == held.root && found.file.id == held.id;
            found.as_ref().is_ok_and(same)
        };
        if !self.watched.as_ref().is_some_and(stays) {
            self.watched = found.ok().map(|project| Watched {
                _watcher: watch(&project.root, self.words.clone()),
                root: project.root,
                id: project.file.id,
                print: 0,
                own_print: 0,
            });
        }
        let snapshot = match &mut self.watched {
            Some(held) => {
                // Before it is read: what changes meanwhile is looked at again.
                held.print = files_print(&held.root, false);
                held.own_print = files_print(&held.root, true);
                self.looked_well = Instant::now();
                Snapshot::read(&held.root).map_err(|_| {
                    (held.print, held.own_print) = (0, 0);
                    Gone::Unreadable
                })
            }
            None => Err(away.unwrap_or(Gone::Project)),
        };
        // Before it is read, as above.
        self.around = around
            .as_ref()
            .map(|around| (around.path.clone(), files_print(&around.path, false)));
        self.by_time =
            job.report.goes_by_time() || snapshot.as_ref().is_ok_and(Snapshot::goes_by_time);
        let cells = work_out_at(
            &job.report,
            snapshot.as_ref().map_err(|why| *why),
            &job.report.style(&self.style),
            around.is_some(),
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
            numbers: snapshot.as_ref().ok().and_then(Snapshot::numbers),
            away: snapshot.as_ref().err().copied(),
            damaged: snapshot.map_or_else(|_| Vec::new(), |source| source.damaged().to_vec()),
            elsewhere: around.map(|around| elsewhere(&job.report, around)),
        };
        if self.told.as_ref() == Some(&update) {
            return None;
        }
        self.told = Some(update.clone());
        Some(update)
    }
}

/// Which cells of `report` can be linked to the project that it lies in.
fn elsewhere(report: &Report, project: ProjectRef) -> Elsewhere {
    let source = Snapshot::read(&project.path).ok();
    let moved = source.map(|source| report.moved_to(project.clone(), &source).1);
    Elsewhere {
        project,
        cells: moved.unwrap_or_default(),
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
/// documents may be many and change nothing. With `asked`, each file is asked itself.
fn files_print(root: &Path, asked: bool) -> u64 {
    let of_data = |path: PathBuf| {
        let about = std::fs::metadata(&path).ok();
        (path, about)
    };
    let mut files: Vec<_> = data_files(root).into_iter().map(of_data).collect();
    let here = std::fs::read_dir(root).into_iter().flatten().flatten();
    let here = here.filter(|entry| is_slide_path(&entry.path()));
    files.extend(here.map(|entry| (entry.path(), about(&entry, asked))));
    let mut folders = vec![docs_dir(root)];
    // Folders that are elsewhere, which may lead back here.
    let mut linked = HashSet::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let kind = entry.file_type().ok();
            if kind.is_some_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if kind.is_some_and(|kind| kind.is_symlink()) && path.is_dir() {
                if std::fs::canonicalize(&path).is_ok_and(|at| linked.insert(at)) {
                    folders.push(path);
                }
            } else if is_list_path(&path) {
                files.push((path, about(&entry, asked)));
            }
        }
    }
    files.sort_by(|(a, _), (b, _)| a.cmp(b));
    let mut sum = DefaultHasher::new();
    for (path, about) in files {
        about
            .map(|about| (about.len(), about.modified().ok()))
            .hash(&mut sum);
        path.hash(&mut sum);
    }
    sum.finish()
}

/// What there is to know of a file in a folder. Windows tells that with the names in the folder, so
/// that no file has to be asked, but of a link it does not tell what the link leads to. It can also
/// be old: of a file that is still open, or that was written by another name that it has. So now
/// and then the file is `asked`.
fn about(entry: &DirEntry, asked: bool) -> Option<Metadata> {
    let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
    if cfg!(windows) && !is_link && !asked {
        entry.metadata().ok()
    } else {
        std::fs::metadata(entry.path()).ok()
    }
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

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "a test may stop at the first thing that is wrong"
)]
mod tests {
    use super::*;
    use crate::record::{Cell, Kind};

    #[test]
    fn a_look_at_the_files_sees_each_change() {
        let dir = tempfile::tempdir().unwrap();
        let docs = docs_dir(dir.path()).join("Folder");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(dir.path().join(DATA_DIR)).unwrap();
        let list = docs.join("Loans.list");
        let mut seen = vec![files_print(dir.path(), false)];
        let mut look = |what: &str| {
            let print = files_print(dir.path(), false);
            assert_eq!(
                print,
                files_print(dir.path(), false),
                "{what}: twice the same"
            );
            assert!(!seen.contains(&print), "{what}");
            seen.push(print);
        };
        std::fs::write(&list, "one").unwrap();
        look("a new checklist");
        std::fs::write(&list, "longer").unwrap();
        look("another length");
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        let file = std::fs::File::options().write(true).open(&list).unwrap();
        file.set_modified(later).unwrap();
        drop(file);
        look("another time");
        std::fs::write(&data_files(dir.path())[0], "tags").unwrap();
        look("a file of the project");
        std::fs::remove_file(&list).unwrap();
        look("a checklist that is gone");
        // Other documents change nothing.
        let print = files_print(dir.path(), false);
        std::fs::write(docs.join("Letter.docx"), "letter").unwrap();
        assert_eq!(files_print(dir.path(), false), print);
    }

    /// The folder does not hear of what is written to a file by another name.
    #[test]
    fn a_file_that_is_asked_itself_tells_of_each_change() {
        let dir = tempfile::tempdir().unwrap();
        let docs = docs_dir(dir.path());
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("Loans.list"), "one").unwrap();
        let other = dir.path().join("Other name");
        std::fs::hard_link(docs.join("Loans.list"), &other).unwrap();
        let print = files_print(dir.path(), true);
        std::fs::write(&other, "longer").unwrap();
        assert_ne!(files_print(dir.path(), true), print);
    }

    fn follower(formula: &str) -> Follower {
        let formula = formula.to_owned();
        let cell = Cell::new("a".into(), String::new(), Kind::Formula { formula });
        let mut follower = Follower {
            words: channel().0,
            style: NumberStyle::default(),
            read_last,
            shares: Vec::new(),
            rests: false,
            job: None,
            watched: None,
            around: None,
            by_time: false,
            looked_well: Instant::now(),
            told: None,
        };
        let me = arke_project::Actor {
            account: "maria".into(),
            name: "Maria".into(),
            initials: "MA".into(),
        };
        let dir = tempfile::tempdir().unwrap().keep();
        let project = arke_project::create_project(&dir, "Client", &me).unwrap();
        follower.job = Some(Job {
            number: 1,
            report: Report {
                project: Some(ProjectRef {
                    id: project.file.id,
                    name: project.file.name,
                    path: project.root,
                }),
                cells: vec![cell],
                ..Report::default()
            },
            places: Vec::new(),
        });
        follower
    }

    /// A report can stay open over midnight, and nobody saves anything then.
    #[test]
    fn what_goes_by_the_time_is_worked_out_again_though_no_file_changed() {
        for (formula, by_time) in [("=TODAY()", true), ("=1+1", false)] {
            let mut follower = follower(formula);
            assert!(follower.look().is_some());
            assert!(follower.is_same(), "{formula}: not every few seconds");
            follower.looked_well = Instant::now().checked_sub(LOOK_WELL).unwrap();
            assert_eq!(follower.is_same(), !by_time, "{formula}");
            let root = follower.watched.take().unwrap().root;
            std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
        }
    }
}
