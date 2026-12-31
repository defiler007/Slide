//! The file types Save As offers, in the order the dialog lists them.

use craft::host::FileFilter;

/// The extension of Slide Reports' own files, which are `.docx` files by another name.
pub(crate) const REPORT: &str = "slidereport";

/// The extensions Save As offers: a report, and every format the engine saves, with the suggested name's own
/// format first. A picker makes a filter's first extension the dialog's default, which the
/// panels append to a file name typed without one; with no filter at all the name came back bare
/// and the save failed, since the format is chosen by extension (#689).
fn save_exts(name: &str) -> Vec<String> {
    let suggested = std::path::Path::new(name)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase)
        // A .markdown file is under Markdown's one entry in the list.
        .map(|e| if e == "markdown" { "md".to_string() } else { e })
        .filter(|e| e == REPORT || wordcraft_engine::io::SAVE_EXTS.contains(&e.as_str()))
        .unwrap_or_else(|| "docx".to_string());
    let mut exts: Vec<String> = Vec::with_capacity(wordcraft_engine::io::SAVE_EXTS.len());
    exts.push(suggested.clone());
    exts.extend(std::iter::once(&REPORT).chain(wordcraft_engine::io::SAVE_EXTS).filter(|e| **e != suggested).map(|e| (*e).to_string()));
    exts
}

/// The "Save as type" list (#1399): one named entry per format, the suggested one first (see
/// [`save_exts`] for why the order matters). Markdown's entry also takes `.markdown`.
pub fn save_filters(name: &str) -> Vec<FileFilter> {
    save_exts(name)
        .into_iter()
        .map(|e| {
            let label = format!("{} (*.{e})", format_name(&e));
            if e == "md" { FileFilter::new(label, &["md", "markdown"]) } else { FileFilter::new(label, &[e.as_str()]) }
        })
        .collect()
}

/// A readable name for a save format's extension.
fn format_name(ext: &str) -> String {
    match ext {
        REPORT => "Slide Report".into(),
        "docx" => "Word Document".into(),
        "docm" => "Word Macro-Enabled Document".into(),
        "dotx" => "Word Template".into(),
        "dotm" => "Word Macro-Enabled Template".into(),
        "pdf" => "PDF".into(),
        "txt" => "Plain Text".into(),
        "md" => "Markdown".into(),
        "html" => "Web Page".into(),
        "rtf" => "Rich Text Format".into(),
        "odt" => "OpenDocument Text".into(),
        "ott" => "OpenDocument Text Template".into(),
        "fodt" => "Flat OpenDocument Text".into(),
        "tex" => "LaTeX".into(),
        "png" => "PNG Image".into(),
        "json" => "JSON".into(),
        "xml" => "XML".into(),
        other => other.to_ascii_uppercase(),
    }
}
