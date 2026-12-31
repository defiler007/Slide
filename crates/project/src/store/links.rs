// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Walks through folders that have links to other folders in them. A link that leads back to a
//! folder on the way would be gone through for ever.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;

use super::{Path, PathBuf, fs};

/// The way from where a walk began, or from the link that was followed last, to where it is.
/// Nothing is asked about it until there is a link.
pub(super) struct Way<'a> {
    /// The way to the link that this one begins at.
    above: Option<&'a Self>,
    start: PathBuf,
    /// Where `start` really is, if that can be told.
    real: OnceCell<Option<PathBuf>>,
    /// Where links in a folder that is itself behind a link led. Each counts once: folders full of
    /// links to each other have more ways through them than anyone can go.
    entered: RefCell<HashSet<PathBuf>>,
}

/// Whether an entry of a folder is a link. That was read with the folder.
pub(super) fn is_link(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_symlink())
}

impl Way<'_> {
    pub(super) fn from(start: &Path) -> Self {
        Self {
            above: None,
            start: start.to_path_buf(),
            real: OnceCell::new(),
            entered: RefCell::default(),
        }
    }

    /// What `go` makes of `path`, which is next on this way. `None` if it is a link to a folder
    /// that the walk is in already.
    pub(super) fn go<T>(
        &self,
        path: &Path,
        is_link: bool,
        go: impl FnOnce(&Way<'_>) -> T,
    ) -> Option<T> {
        if !is_link || !path.is_dir() {
            return Some(go(self));
        }
        let real = fs::canonicalize(path).ok();
        let is_new = match &real {
            Some(real) if self.passes(real, path) => false,
            Some(real) => self.above.is_none() || self.enter(real),
            // Nobody can tell where it leads: one after the other is not followed.
            None => self.above.is_none(),
        };
        is_new.then(|| {
            go(&Way {
                above: Some(self),
                start: path.to_path_buf(),
                real: OnceCell::from(real),
                entered: RefCell::default(),
            })
        })
    }

    /// Whether the folder that really is at `folder` is on the way to the link at `link`.
    fn passes(&self, folder: &Path, link: &Path) -> bool {
        let (mut way, mut link) = (self, link);
        loop {
            let real = way
                .real
                .get_or_init(|| fs::canonicalize(&way.start).ok())
                .as_ref();
            let rest = link
                .parent()
                .and_then(|at| at.strip_prefix(&way.start).ok());
            if let (Some(real), Some(rest)) = (real, rest)
                && folder.starts_with(real)
                && real.join(rest).starts_with(folder)
            {
                return true;
            }
            let Some(above) = way.above else {
                return false;
            };
            (link, way) = (&way.start, above);
        }
    }

    /// Notes that the link to `real` is followed. `false` if one to there was, behind the same first
    /// link.
    fn enter(&self, real: &Path) -> bool {
        let mut first = self;
        while let Some(above) = first.above.filter(|above| above.above.is_some()) {
            first = above;
        }
        first.entered.borrow_mut().insert(real.to_path_buf())
    }
}
