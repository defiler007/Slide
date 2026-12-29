// From WordCraft (https://github.com/storytold/wordcraft), MIT OR Apache-2.0: see LICENSES.
// Changed for Slide Reports.

//! A window that can't start, or stops, says why instead of the app quitting silently.
//!
//! Without a usable GPU, graphics driver or desktop (a broken or very old driver, a remote or
//! virtual machine, a program started by a service or a test harness), the window's surface
//! can't be configured and eframe returns an error. WordCraft used to log it and exit with no
//! window, which looks like "the app doesn't open".
//! winget-pkgs validation starts installed programs without a desktop, so a version that fails
//! like this never reaches WinGet.
//!
//! Now the reason also goes to an error dialog, as FilmCraft does since 0.14.0. The dialog keeps
//! the process alive until it is dismissed; the exit code afterwards is still the error's.

/// What the dialog and the log say. Any error `run_native` returns lands here. One from the app's
/// own start-up (`AppCreation`, e.g. a runtime that can't be installed) says only that it couldn't
/// start. One from winit, the windowing layer (on Linux, for example, no display session),
/// says the window couldn't start or stopped, without driver advice, which can't help there. Any
/// other comes from graphics, possibly after the window was up, so graphics is named as the likely
/// cause, not the certain one.
pub(crate) fn message(error: &eframe::Error) -> String {
    match error {
        eframe::Error::AppCreation(_) => format!("WordCraft could not start: {error}"),
        eframe::Error::Winit(_) | eframe::Error::WinitEventLoop(_) => {
            format!("WordCraft's window could not start or stopped with an error: {error}")
        }
        _ => format!(
            "WordCraft's window could not start or stopped with an error: {error}\n\nIf this keeps happening, updating the graphics driver often fixes it."
        ),
    }
}

/// Logs the failure and shows it in a dialog, which stays until the user closes it.
pub(crate) fn report(error: &eframe::Error) {
    let message = message(error);
    log::error!("{message}");
    let _ = rfd::MessageDialog::new()
        .set_title("WordCraft")
        .set_description(&message)
        .set_level(rfd::MessageLevel::Error)
        .show();
}
