// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Slide Reports, the program beside Slide that writes documents fed by the checklists of a
//! project. Inside, a report is a Word document.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// What the name of a new report ends in.
pub(crate) const EXTENSION: &str = ".slidereport";

/// An empty report, as Slide Reports itself writes one.
pub(crate) const BLANK: &[u8] = include_bytes!("../assets/blank.report.docx");

/// What the program's file is called.
pub(crate) const PROGRAM_NAME: &str = if cfg!(windows) {
    "slide-reports.exe"
} else {
    "slide-reports"
};

/// Where the program is, if it came with this Slide.
static PROGRAM: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
    let slide = std::env::current_exe().ok()?;
    program_beside(slide.parent()?)
});

fn program_beside(dir: &Path) -> Option<PathBuf> {
    Some(dir.join(PROGRAM_NAME)).filter(|path| path.is_file())
}

/// Whether the program is there.
pub(crate) fn is_here() -> bool {
    PROGRAM.is_some()
}

/// Whether `path` is named like a report.
pub(crate) fn is_report(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| arke_core::path::report_ending(name).is_some())
}

/// Opens `path` with the program if it is a report. `None` if it is something else, or if the
/// program is not there or does not start: whatever opens documents has it then.
pub(crate) fn open(path: &Path) -> Option<()> {
    let program = PROGRAM.as_ref().filter(|_| is_report(path))?;
    match std::process::Command::new(program).arg(path).spawn() {
        Ok(_) => Some(()),
        Err(error) => {
            log::warn!("Slide Reports does not start: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_told_by_their_names() {
        assert!(is_report(Path::new("a/Memo.SlideReport")));
        assert!(is_report(Path::new("a/Memo.report.docx")));
        assert!(is_report(Path::new("Memo.Report.odt")));
        assert!(!is_report(Path::new("Memo.docx")));
        assert!(!is_report(Path::new("report.docx")));
        assert!(is_report(Path::new(&format!("x{EXTENSION}"))));
        // A plain document is none of its business, wherever it is.
        assert_eq!(open(Path::new("Memo.docx")), None);
    }

    #[test]
    fn the_program_is_the_one_beside_slide() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(program_beside(dir.path()), None);
        std::fs::write(dir.path().join(PROGRAM_NAME), "").unwrap();
        assert_eq!(
            program_beside(dir.path()),
            Some(dir.path().join(PROGRAM_NAME))
        );
    }
}
