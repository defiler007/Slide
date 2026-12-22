# Questions and known limitations

[简体中文](faq.zh-CN.md)

Things people ask about again and again. Each answer says what happens, why, and what to do. If yours
isn't here, [Discussions](https://github.com/defiler007/Slide/discussions) is the place for questions,
and Settings › About and updates › Report a problem opens a bug report with the details filled in.

## Opening folders and Win+E

### Win+E or the File Explorer icon on the taskbar still opens File Explorer

On some PCs, Windows sends Win+E and the taskbar's File Explorer icon straight to File Explorer,
without asking the setting Slide uses to take over (a change Windows has been rolling out since late
2026). Slide still catches Win+E there, but only while it runs: keep **Settings › General › Keep
running after closing windows** on. After you quit Slide from the notification area, Win+E opens File
Explorer again; that is expected on these PCs.

Slide doesn't work around the taskbar icon: unpin File Explorer from the taskbar and pin Slide
instead. Details:
[What Slide changes on your system](system-changes.md#open-folders-in-slide).

### Double-clicking a folder on the desktop flashes a File Explorer window

The desktop is part of File Explorer, and on some PCs it opens folders by itself instead of asking
which program should. Slide then sees the new File Explorer window, opens the folder and closes that
window, so it shows for a moment. Folders opened from other programs, shortcuts and Win+E go to Slide
directly. Tracked in [#1862](https://github.com/defiler007/Slide/issues/1862).

### Some folders still open in File Explorer while it has a window open

A tab add-on for File Explorer, such as QTTabBar, moves each new File Explorer window into a tab of
the window already open. Slide then never sees a new window to take the folder from, so the folder
stays in File Explorer. Without File Explorer windows open, or without the add-on, folders open in
Slide ([#1974](https://github.com/defiler007/Slide/issues/1974)).

The two features work against each other, so use one of them: turn off the add-on's option that
opens new windows as tabs (or uninstall the add-on), or turn off **Open folders in Slide** and keep
the add-on.

### This PC or Win+E opens my user folder, not the drives

Both open what **Settings › Tabs and windows › New windows open to** says. Pick Home there to see your
drives and favorites.

### Open and Save dialogs in other programs are still Windows' own

Replacing them needs code inside every other program, which Slide doesn't do by default. Why, and
where it stands: [Discussion #1288](https://github.com/defiler007/Slide/discussions/1288).

## Context menus

### Items other programs add to the context menu are slow, or say they timed out

Slide reads other programs' menu items in a separate process, so a slow or broken extension can't
freeze or crash Slide. The menu opens with the items it learned the last time for that kind of item,
and they work as soon as the extension has answered. Extensions that look things up first, such as
version control (TortoiseSVN) or cloud drives, can take seconds. If a menu keeps timing out, report it
with Report a problem.

## Search and views

### Search results are only shown as a list

Results from subfolders and the whole computer use the Details view for now. Icons and Photos views
for search results are tracked in [#1211](https://github.com/defiler007/Slide/issues/1211).

### Whole-computer search misses files changed while Slide was closed

Without the search service, Slide keeps the index current by watching folders while it runs, so
changes made while it was closed can be missing. Turn on **Settings › Search › Live updates
(background service)**: the service reads each NTFS drive's change journal, so the index is current
as soon as Slide starts. More: [The NTFS change journal](change-journal.md).

## Devices and networks

### A phone or camera won't take files

Slide copies to phones and e-book readers as File Explorer does, but some devices are read-only
over USB: iPhones, most cameras and locked memory cards. Slide doesn't offer what such a device
can't do. On an Android phone, pick **File transfer** in the USB notification after plugging it in;
the phone shows only some folders, or none, until it is unlocked.

## Installing and updating

### On Linux, Settings › About still shows the old version after an upgrade

Slide keeps running in the background after its windows close, so the old version stays in memory
until it quits. Within the hour Slide notices the new program and offers "Restart" in Settings ›
About; or run `slide --quit` and open Slide again.

### Where is the log if Slide won't start?

`%LOCALAPPDATA%\Slide\slide.log` on Windows, `~/.local/state/slide/slide.log` on Linux. Attach it to a bug
report.

### Is this download the real Slide?

Only the downloads listed in [Security › Official downloads](../SECURITY.md#official-downloads) are
Slide's. Copies elsewhere have been found with malware in them.
