<p align="center"><img src="crates/app/assets/brand/slide.svg" width="96" alt="Slide logo"></p>

<h1 align="center">Slide</h1>

<p align="center"><b>A file explorer for Windows that never freezes.</b><br>
GPU-rendered, written in Rust, one small exe.</p>

<p align="center"><i>Slide is a modified distribution of <a href="https://github.com/Koimsurai/Arke">Arke</a>, maintained in this repository. It is not the official Koimsurai release.</i></p>

<p align="center">
  <a href="https://github.com/defiler007/Slide/releases"><img src="https://img.shields.io/github/v/release/defiler007/Slide?label=version&color=c2410c" alt="Latest release"></a>
  <a href="https://github.com/defiler007/Slide/stargazers"><img src="https://img.shields.io/github/stars/defiler007/Slide?style=flat&label=stars&color=c2410c" alt="GitHub stars"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-c2410c" alt="Windows 10 and 11">
  <a href="#linux-preview"><img src="https://img.shields.io/badge/Linux-beta-c2410c" alt="Linux beta"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-c2410c" alt="AGPL-3.0"></a>
</p>

<p align="center">
  <a href="https://upstar.dev/r/defiler007/Slide"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/defiler007/Slide/award/windows-dark.svg"><img src="https://upstar.dev/badge/defiler007/Slide/award/windows.svg" width="250" height="55" alt="Upstar, Windows: #1 riser of the week"></picture></a>
</p>

<p align="center"><b>English</b> · <a href="README.ja.md">日本語</a> · <a href="README.de.md">Deutsch</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/hero-dark.webp">
  <img src=".github/assets/hero.webp" alt="Slide showing a folder with the preview pane and its context menu">
</picture>

<div align="center">

### Download

| | x64 | ARM64 |
| --- | --- | --- |
| **Installer** | [slide-setup.exe](https://github.com/defiler007/Slide/releases/latest/download/slide-setup.exe) | [slide-arm64-setup.exe](https://github.com/defiler007/Slide/releases/latest/download/slide-arm64-setup.exe) |
| **Portable** | [slide.exe](https://github.com/defiler007/Slide/releases/latest/download/slide.exe) | [slide-arm64.exe](https://github.com/defiler007/Slide/releases/latest/download/slide-arm64.exe) |

Not sure which one? Most PCs are x64. Needs Windows 10 version 1809, Windows Server 2019 or later.

[All releases](https://github.com/defiler007/Slide/releases) · [Linux preview](#linux-preview)

</div>

> [!IMPORTANT]
> Slide is published only on [GitHub Releases](https://github.com/defiler007/Slide/releases) from this repository and on [igtoolbox.com](https://igtoolbox.com). It is a modified distribution of [Arke](https://github.com/Koimsurai/Arke), not the official Koimsurai release. Other download sites are not run from here. `arke-explorer.com` and `github.com/arke-file-explorer` [serve malware](https://github.com/defiler007/Slide/issues/1034) aimed at the upstream project. Every release lists SHA-256 checksums to check against, and Slide never asks for administrator rights when it first starts.

<table align="center">
  <tr>
    <td align="center" width="25%"><h3>22 s</h3>to copy 20,000 small files<br><sub>File Explorer: 3½ min</sub></td>
    <td align="center" width="25%"><h3>0.2 s</h3>a folder of 20,000 files to the Recycle Bin<br><sub>File Explorer: 22 s</sub></td>
    <td align="center" width="25%"><h3>3 s</h3>to find a file anywhere on C:<br><sub>File Explorer: nothing after 90 s</sub></td>
    <td align="center" width="25%"><h3>0</h3>telemetry, accounts<br>or ads<br><sub>free and open source</sub></td>
  </tr>
</table>

## Why Slide

- **It stays responsive.** Listing, sorting, thumbnails, search and file operations all run off the UI
  thread. An offline network share or a folder with 100,000 files doesn't stop you from scrolling,
  typing or switching tabs.
- **It's quick with files too.** Copies run several files at once, and a whole folder goes to the
  Recycle Bin in one step, however many files it holds.
- **It finds anything, instantly.** Slide keeps a file name index of your local drives, current the
  moment you open it.
- **It's built for many folders at once.** Tabs in a vertical sidebar, workspaces, and two panes that
  browse in sync or compare their contents.
- **PDFs and archives.** PDF tabs have a ribbon for page, zoom, rotation, search and review. Scanned
  PDFs can be recognized with OCR and the text saved in the PDF. Zip, 7z and RAR archives open as
  folders.
- **Projects with checklists.** A Slide project keeps a folder's files, checklists and sign-offs
  together, with roles for who may edit, answer and complete. It stays smooth with thousands of files
  ([more](docs/features.md#projects)).
- **Tags and Windows icons.** Files and folders can have tags with an emoji and a color, and files,
  folders and tabs can use the Windows file system icons. Settings › About and updates › Program
  details shows the application, assemblies, copyrights and license.
- **It's safe with your system.** Nothing in Windows changes unless you ask for it ([what can change,
  and how it is undone](docs/system-changes.md)). Shell extensions from other programs run in a
  separate process, so a buggy one can't take Slide down.

If Slide is useful to you, a ⭐ on GitHub helps other people find it.

## Features

<table>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/layout-editor-dark.webp"><img src=".github/assets/layout-editor.webp" alt="Dragging the Delete button from the toolbar into the layout editor's bin"></picture><br><b>Layout editor</b><br>Drag the toolbar's buttons and the sidebar's sections right on the window, and hide what you don't use.</td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/photos-dark.webp"><img src=".github/assets/photos.webp" alt="Scrolling through the Photos view, the months and years beside it"></picture><br><b>Photos view</b><br>Pictures at their own shapes, none cropped, with the months and years beside them.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/split-view-dark.webp"><img src=".github/assets/split-view.webp" alt="A tab split into two panes, details on the left and icons on the right"></picture><br><b>Split view</b><br>Two panes in a tab that browse in sync or compare their contents.</td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/quick-look-dark.webp"><img src=".github/assets/quick-look.webp" alt="Quick Look showing a Markdown file"></picture><br><b>Quick Look</b><br>Space previews images, camera raw files, PDF, Office, Markdown, code, archives, videos and audio.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/context-menu-dark.webp"><img src=".github/assets/context-menu.webp" alt="Slide's context menu"></picture><br><b>A fast context menu</b><br>Slide's own, with the full Windows menu one click away.</td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/themes-dark.webp"><img src=".github/assets/themes.webp" alt="Theme and accent color settings, light and dark"></picture><br><b>Your colors</b><br>Light, dark and dark gray themes, accent colors, and a background tint or image.</td>
  </tr>
</table>

- **Search**: as you type, in a folder or the whole computer, with filters for type, size, date and
  tags, and inside files ([search syntax](docs/search.md)).
- **Views**: Details, List, icons, columns and Photos. Each folder remembers its view, sorting, grouping
  and columns.
- **Files**: jobs you can pause one by one, undo and redo, batch rename, and a shelf for collecting
  files.
- **Places**: network shares that fail fast when offline and take many small files at once, OneDrive
  status, phones, SFTP, WebDAV and FTP (experimental), and zip, 7z, tar and RAR archives.
- **Projects**: checklists with answers, comments, rules and sign-offs beside the files they are about,
  shared by a team through an ordinary folder.
- **Windows**: optionally opens folders instead of File Explorer, and scripts and launchers can talk to
  it ([integration](docs/integration.md)).
- **Keyboard and screen readers**: everything can be reached from the keyboard, every shortcut can be
  changed ([keyboard guide](docs/keyboard.md)), and it works with screen readers (checked with NVDA).

[All features](docs/features.md) · [Questions and known limitations](docs/faq.md) · [All documentation](docs/README.md) · [Changelog](CHANGELOG.md)

## Performance

<p align="center"><img src=".github/assets/responsive.gif" alt="Slide on a folder of 100,000 files: scrolling, reversing the sort and opening search while it lists them, then reporting an offline server while browsing goes on (real time)"></p>

Side by side on the same PC and the same files, each timed from the key press (the timers show real
seconds):

<p align="center"><img src=".github/assets/copy-compare.gif" alt="Copying a folder of 20,011 files (154 MB) into another folder: Slide in 22.2 s, File Explorer in 208.1 s (8× speed; the timers show real seconds)"><br><sub>Copying 20,011 files (154 MB) into another folder · 8× speed</sub></p>

<p align="center"><img src=".github/assets/delete-compare.gif" alt="Sending a folder of 20,011 files to the Recycle Bin: Slide in 0.2 s, File Explorer in 22.0 s (2× speed; the timers show real seconds)"><br><sub>Sending that folder to the Recycle Bin · 2× speed</sub></p>

<p align="center"><img src=".github/assets/search-compare.gif" alt="Searching all of C: for mintty.exe, outside the folders Windows Search indexes: Slide finds it in 3.4 s, File Explorer has no result after 90 s (6× speed; the timers show real seconds)"><br><sub>Finding one file anywhere on C: · 6× speed</sub></p>

The Slide column was measured on Arke 0.14. This distribution is based on Arke 0.15.2.
[How this was measured](docs/benchmarks.md).

| | Slide | For comparison |
| --- | --- | --- |
| Copy 20,011 files (154 MB) into another folder | 22.2 s | File Explorer: 208.1 s |
| Send a folder of 20,011 files to the Recycle Bin | 0.2 s | File Explorer: 22.0 s |
| Delete a folder of 20,011 files permanently (Shift+Delete) | 9.1 s | File Explorer: 35.3 s |
| Move 20,000 files into another folder on the same drive | 33.6 s | File Explorer: 82.1 s |
| Extract 10,019 files from a ZIP | 7.7 s | File Explorer: 120.2 s |
| Copy 2,050 small files to a network share‡ | 21.8 s | File Explorer: 85.5 s |
| Copy a 1 GB text log to a network share‡ | 15.8 s | File Explorer: 46.0 s |
| Find one file anywhere on C:\* | 3.4 s | File Explorer: no result after 90 s |
| Open a folder with 1,000,000 files† | 2.5 s, 319 MB | File Pilot 0.8.5: 3.1 s, 667 MB · File Explorer: 5.7 s |
| Index a ReFS drive (1.3 million items) from scratch | 10.2 s | Everything 1.4.1: 118 s |

All on one PC with company-managed antivirus, which slows every program down. With Microsoft Defender
alone the gaps are smaller: [numbers from another PC](docs/benchmarks.md#with-microsoft-defender-alone).<br>
\* Outside the folders Windows Search indexes; inside them, File Explorer is much faster.<br>
† The window took 2 to 4 s to appear at each start while the antivirus checked it. From the
window appearing to the full list: Slide 0.3 s, File Pilot 2.7 s, File Explorer 5.3 s.<br>
‡ A Windows share on a laptop over Wi-Fi (about 20 MB/s). Slide copies several files at once and asks
for SMB compression, which helps text most; already compressed files gain less.<br>

## Install

Both downloads are the same Slide, with the same features and updates:

- **Installer**: adds Slide to Settings › Apps, for your account without administrator approval, or
  for all users. It also has Slide Reports, for documents that show what is in Slide's checklists.
  You choose which shortcuts Slide, Slide Projects (the start page with your recent projects) and
  Slide Reports get in the Start menu and on the desktop.
- **Portable**: a single exe that runs from any folder. Settings › About and updates › **Remove Slide
  from this PC** removes it.

Slide checks this repository's GitHub Releases for a new version about once an hour and installs only
files signed with its own key. The exes aren't code-signed for Windows, so SmartScreen may ask for
confirmation the first time.

### Linux preview

Slide runs on Linux too, as a preview that comes with the release candidates for now: X11 and Wayland,
x86_64 and ARM64. This installs it in your home folder, without root:

```bash
curl -fsSL https://github.com/defiler007/Slide/releases/latest/download/install.sh | sh
```

[Packages, distributions and what works so far](https://github.com/defiler007/Slide/issues/65)

## FAQ

<details>
<summary><b>Does AGPL affect me if I just use it, at home or at work?</b></summary>

No. The license only adds obligations when you distribute a modified Slide (or offer it over a
network); using it, including inside a company, carries none.

</details>

<details>
<summary><b>What does it change on my system, and how do I remove it?</b></summary>

Nothing unless you ask. The installer, the optional search service and the optional "Open folders in
Slide" setting write to the registry, and each is undone when you remove it or turn it off.
[What Slide changes on your system](docs/system-changes.md) lists every key and file. Settings › About
and updates › **Remove Slide from this PC** removes it all.

</details>

<details>
<summary><b>Why does SmartScreen or my antivirus warn about it?</b></summary>

The exes aren't code-signed, and a new unsigned exe has no reputation with SmartScreen. Each release
comes with SHA-256 checksums and a VirusTotal scan, `gh attestation verify slide-<version>.exe -R
defiler007/Slide` confirms that an exe was built by this repository's release workflow, and you can
build it from source yourself.

Some antivirus software blocks each new version until you allow it. If it stops the new version after
an update, Slide puts the version you had back and says so; allow `slide.exe` and update again.

</details>

<details>
<summary><b>Will there be a Linux or macOS version?</b></summary>

Linux is in [preview](#linux-preview). macOS comes later: a first round of research shows Slide can run
there, but there is no date yet ([where it stands](https://github.com/defiler007/Slide/discussions/1314)).

</details>

## What Slide won't do

These come up often and are settled; [the reasons and what to use instead](docs/what-slide-wont-do.md).

- **Plugins that run inside Slide.** Other programs work with it through the
  [integration API](docs/integration.md).
- **Put code into other programs by default.** Replacing their Open and Save dialogs would need it;
  [where that stands](https://github.com/defiler007/Slide/discussions/1288).
- **Run as administrator on its own.** Only the operation that needs it asks.
- **Special support for a single program.**
- **Windows' own context menu** in place of Slide's. Other programs' items are in Slide's menu too, all in
  the first level if you like.
- **Network access you didn't ask for**, or telemetry.
- **A web browser** inside Slide.
- **A setting for every preference**, or **anything that makes Slide slower**.
- **Pull requests**, until around 1.0.

## Feedback

**Settings › About and updates › Report a problem** fills in an issue with your versions, the main
settings and the latest log lines, with your account, computer, server and file names taken out. On
Windows it also says how Slide is installed (folder names hidden) and its memory use, the antivirus
products Windows Security lists and whether they are on, the antivirus file system filters, and each
drive's type, file system, Dev Drive, BitLocker lock and free space (labels hidden). You see the exact
text before anything is sent. If Slide won't start, the log is `%LOCALAPPDATA%\Slide\slide.log` (on
Linux, `~/.local/state/slide/slide.log`). Ideas and wording corrections are welcome as
[issues](https://github.com/defiler007/Slide/issues) too. Without a GitHub account, write to
[support@igtoolbox.com](mailto:support@igtoolbox.com).

## Supporting the project

Slide is free and open source, with no paid version, and every feature is for everyone. It is a
modified distribution of Arke. If you'd like to support the upstream author, you can on
[Ko-fi](https://ko-fi.com/koimsurai) or, with WeChat Pay or Alipay, on
[爱发电 (Afdian)](https://afdian.com/a/koimsurai).
That support goes to the upstream project. It unlocks nothing here, and not supporting is completely fine.

## Building from source

You need Windows 10 or 11, the MSVC build tools and rustup.

```bash
cargo slide                     # run
cargo nextest run --workspace  # tests
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the conventions and the release process,
[docs/architecture.md](docs/architecture.md) how the code is laid out.

## Release signatures

Windows exes from this repository are not Authenticode-signed. Each published file has a SHA-256
checksum and a minisign signature (`.minisig`). The public key is in `crates/app/src/update_sig.rs`.
`gh attestation verify slide-<version>.exe -R defiler007/Slide` checks that an exe was built by this
repository's release workflow.

## Privacy

Slide doesn't collect or send any data about you or your files. It goes online only to check GitHub for
a new version (can be turned off), to download one, and to reach the network locations you open
yourself ([details](docs/system-changes.md#network-access)).

## Acknowledgements

Slide is built on [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui), the UI framework
of the Zed editor. The search syntax follows [Everything](https://www.voidtools.com/), the look owes a
lot to the [Files](https://files.community/) app, and the tab sidebar is a nod to the Arc browser.
Thanks to the [LINUX DO](https://linux.do) community.

The upstream project, Arke, was the app pick of [Windows Weekly 1013](https://twit.tv/shows/windows-weekly/episodes/1013) and has
been covered by [Thurrott](https://www.thurrott.com/windows/windows-11/344630/tip-get-this-free-rust-based-file-explorer-replacement),
[Neowin](https://www.neowin.net/news/all-new-windows-11-file-explorer-shows-insane-speed-feats-vs-official-microsoft-app/),
[Wccftech](https://wccftech.com/this-free-rust-based-windows-11-file-explorer-alternative-sends-20000-files-to-the-recycle-bin-in-just-0-2-seconds-over-200x-faster-than-microsofts-own/),
[Mado no Mori](https://forest.watch.impress.co.jp/docs/review/2163895.html) (Japanese),
[WinFuture](https://winfuture.de/news,163197.html) (German),
[IT-Connect](https://www.it-connect.fr/slide-alternative-explorateur-fichiers-windows/) (French) and
[Ruan Yifeng's tech weekly #420](https://www.ruanyifeng.com/blog/2026/11/weekly-issue-420.html) (Chinese).
It is listed in [awesome-rust](https://github.com/rust-unofficial/awesome-rust),
[awesome-gpui](https://github.com/zed-industries/awesome-gpui) and on
[AlternativeTo](https://alternativeto.net/software/slide/about/).

## The name

This distribution is called Slide. It is a modified version of
[Arke](https://github.com/Koimsurai/Arke).

Arke (AR-kee), the upstream name, is the twin sister of Iris, the Greek goddess of the rainbow and
messenger of the gods. The upstream author first wanted to call it Iris: fast, beautiful, and always
carrying things from one place to another. Arke had shimmering wings too, until she sided with the
Titans and Zeus took them away. Some say she is the second, fainter rainbow beside her sister's. The
upstream name is also a nod to the Arc browser.

## Star history

<a href="https://www.star-history.com/#defiler007/Slide&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=defiler007/Slide&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=defiler007/Slide&type=Date" alt="Slide's GitHub stars over time">
  </picture>
</a>

## License

[AGPL-3.0](LICENSE). Third-party notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), the
dependencies' license texts in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

Copyright © 2026 Koimsurai ([NOTICE](NOTICE)). This tree is a **modified version** of Arke;
releases from [defiler007/Slide](https://github.com/defiler007/Slide/releases) are built from the
matching Git tag here. If you redistribute binaries, keep `LICENSE`, `NOTICE`, and
`THIRD_PARTY_*.md`, and offer corresponding source for that build (the tag is enough when this
repository is public).

Slide is not affiliated with Microsoft. Windows is a trademark of the Microsoft group of companies.
