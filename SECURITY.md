# Security

Please don't report security problems in public issues.

Report them privately through GitHub instead: on the
[Security tab](https://github.com/defiler007/Slide/security) choose **Report a vulnerability**.
Include the Slide version (Settings › About), your Windows version and the steps to reproduce.
You'll get an answer within a few days, and a fix in a release as soon as possible.

Only the latest release is supported.

## Official downloads

Slide is published only on [GitHub Releases](https://github.com/defiler007/Slide/releases) from
this repository and on [igtoolbox.com](https://igtoolbox.com). It is a modified distribution of [Arke](https://github.com/Koimsurai/Arke), not
the official Koimsurai release. Other sites and repositories that offer Slide aren't run from
here, and their packages don't match these releases. The ones at
`arke-explorer.com` and `github.com/arke-file-explorer`
[contain malware](https://github.com/defiler007/Slide/issues/1034) aimed at the upstream project. Check a download against the SHA-256 on its release page, and don't run a
copy that asks for administrator rights the first time it starts: Slide never does.
If you find a site like this, please report it on the
[Security tab](https://github.com/defiler007/Slide/security).

## What Slide does that matters for security

- It sends no telemetry.
- It changes the system only for what you turn on or install, and
  [What Slide changes on your system](docs/system-changes.md) lists all of it: the folder handler
  for your account ("Open folders in Slide", backed up first and put back when you turn it off or
  run `slide --restore-explorer`), and with administrator approval its COM class for all users, the
  search service, and what an all-users install writes.
- It contacts GitHub about once an hour to check for updates. With "Update automatically" on (the
  default) a new version downloads in the background and goes in when Slide isn't in use; turned
  off, only when you say so. Slide installs only downloads signed with its own key.
- The context menu extensions of other programs run in a separate `--shell-host` process, not in
  Slide. Opening a file goes through Windows (`ShellExecuteEx`) from Slide's own process, which can
  load other programs' extensions there.
- The optional search service runs as a Windows service with administrator rights. It reads the
  file system's master file table and change journal, never file contents, and answers only the
  user who is signed in, over a local named pipe.
- Passwords for SFTP and WebDAV locations are stored in Windows Credential Manager, and only
  when you tick "Remember". SFTP host keys are checked against `%APPDATA%\Slide\known_hosts`.
- Releases come with a SHA-256 checksum. The builds aren't code-signed yet.
