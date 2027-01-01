<p align="center"><img src="crates/app/assets/brand/slide.svg" width="96" alt="Slide-Logo"></p>

<h1 align="center">Slide</h1>

<p align="center"><b>Ein Dateimanager für Windows, der nie hängt.</b><br>
GPU-gerendert, in Rust geschrieben, eine kleine exe.</p>

<p align="center"><i>Slide ist eine veränderte Ausgabe von <a href="https://github.com/Koimsurai/Arke">Arke</a> und wird in diesem Repository gepflegt. Es ist nicht die offizielle Koimsurai-Version.</i></p>

<p align="center">
  <a href="https://github.com/defiler007/Slide/releases"><img src="https://img.shields.io/github/v/release/defiler007/Slide?label=version&color=c2410c" alt="Neueste Version"></a>
  <a href="https://github.com/defiler007/Slide/stargazers"><img src="https://img.shields.io/github/stars/defiler007/Slide?style=flat&label=stars&color=c2410c" alt="GitHub-Sterne"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-c2410c" alt="Windows 10 und 11">
  <a href="#linux-vorschau"><img src="https://img.shields.io/badge/Linux-beta-c2410c" alt="Linux (Beta)"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-c2410c" alt="AGPL-3.0"></a>
</p>

<p align="center">
  <a href="https://upstar.dev/r/defiler007/Slide"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/defiler007/Slide/award/windows-dark.svg"><img src="https://upstar.dev/badge/defiler007/Slide/award/windows.svg" width="250" height="55" alt="Upstar, Windows: Aufsteiger der Woche, Platz 1"></picture></a>
</p>

<p align="center"><a href="README.md">English</a> · <a href="README.ja.md">日本語</a> · <b>Deutsch</b> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/hero-dark.webp">
  <img src=".github/assets/hero.webp" alt="Slide zeigt einen Ordner mit Vorschaubereich und Kontextmenü">
</picture>

<div align="center">

### Download

| | x64 | ARM64 |
| --- | --- | --- |
| **Installer** | [slide-setup.exe](https://github.com/defiler007/Slide/releases/latest/download/slide-setup.exe) | [slide-arm64-setup.exe](https://github.com/defiler007/Slide/releases/latest/download/slide-arm64-setup.exe) |
| **Portabel** | [slide.exe](https://github.com/defiler007/Slide/releases/latest/download/slide.exe) | [slide-arm64.exe](https://github.com/defiler007/Slide/releases/latest/download/slide-arm64.exe) |

Nicht sicher, welche Version? Die meisten PCs sind x64. Erforderlich ist Windows 10 Version 1809, Windows Server 2019 oder neuer.

[Alle Releases](https://github.com/defiler007/Slide/releases) · [Linux-Vorschau](#linux-vorschau)

</div>

> [!IMPORTANT]
> Slide wird nur auf den [GitHub Releases](https://github.com/defiler007/Slide/releases) dieses Repositorys und auf [igtoolbox.com](https://igtoolbox.com) veröffentlicht. Es ist eine veränderte Ausgabe von [Arke](https://github.com/Koimsurai/Arke), nicht die offizielle Koimsurai-Version. Andere Download-Seiten werden von hier aus nicht betrieben. `arke-explorer.com` und `github.com/arke-file-explorer` [verbreiten Schadsoftware](https://github.com/defiler007/Slide/issues/1034), die sich gegen das Ursprungsprojekt richtet. Zu jedem Release gibt es SHA-256-Prüfsummen zum Abgleichen, und Slide verlangt beim ersten Start nie Administratorrechte.

<table align="center">
  <tr>
    <td align="center" width="25%"><h3>22 s</h3>um 20.000 kleine Dateien zu kopieren<br><sub>Datei-Explorer: 3½ Min.</sub></td>
    <td align="center" width="25%"><h3>0,2 s</h3>ein Ordner mit 20.000 Dateien in den Papierkorb<br><sub>Datei-Explorer: 22 s</sub></td>
    <td align="center" width="25%"><h3>3 s</h3>um eine Datei irgendwo auf C: zu finden<br><sub>Datei-Explorer: nach 90 s nichts</sub></td>
    <td align="center" width="25%"><h3>0</h3>Telemetrie, Konten<br>oder Werbung<br><sub>kostenlos und Open Source</sub></td>
  </tr>
</table>

## Warum Slide

- **Es bleibt reaktionsfähig.** Auflisten, Sortieren, Vorschaubilder, Suche und Dateivorgänge laufen
  alle außerhalb des UI-Threads. Eine nicht erreichbare Netzwerkfreigabe oder ein Ordner mit 100.000
  Dateien hindert Sie nicht daran, zu scrollen, zu tippen oder zwischen Registerkarten zu wechseln.
- **Es ist auch bei Dateien schnell.** Beim Kopieren arbeitet es mehrere Dateien gleichzeitig ab, und
  ein ganzer Ordner landet in einem Schritt im Papierkorb, egal wie viele Dateien er enthält.
- **Es findet alles, sofort.** Slide führt einen Dateinamen-Index Ihrer lokalen Laufwerke, der beim
  Öffnen schon aktuell ist.
- **Es ist für die Arbeit in vielen Ordnern gleichzeitig gebaut.** Registerkarten in einer vertikalen
  Seitenleiste, Arbeitsbereiche und zwei Bereiche, die synchron navigieren oder ihren Inhalt
  vergleichen.
- **PDFs und Projekte.** Gescannte PDFs lassen sich per OCR erkennen, und der Text kann im PDF
  gespeichert werden. Ein Slide-Projekt hält Dateien, Checklisten und Freigaben eines Ordners
  zusammen, mit Rollen dafür, wer bearbeiten, antworten und abschließen darf, und bleibt auch mit
  Tausenden von Dateien flüssig ([mehr](docs/features.md#projects), auf Englisch).
- **Tags und Windows-Symbole.** Dateien können Slide-Tags tragen, und Dateien, Ordner und
  Registerkarten können die Windows-Dateisystemsymbole verwenden. Einstellungen › Info ›
  Programmdetails zeigt Anwendung, Assemblys, Urheberrecht und Lizenz.
- **Es geht sorgsam mit Ihrem System um.** Unter Windows ändert sich nichts, solange Sie es nicht
  verlangen ([was sich ändern kann und wie es rückgängig gemacht wird](docs/system-changes.md), auf
  Englisch). Shell-Erweiterungen anderer Programme laufen in einem separaten Prozess, sodass eine
  fehlerhafte Erweiterung Slide nicht zum Absturz bringen kann.

Wenn Slide Ihnen nützt, hilft ein ⭐ auf GitHub anderen, es zu finden.

## Funktionen

<table>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/layout-editor-dark.webp"><img src=".github/assets/layout-editor.webp" alt="Die Schaltfläche „Löschen“ wird aus der Symbolleiste in den Papierkorb des Layout-Editors gezogen"></picture><br><b>Layout-Editor</b><br>Ziehen Sie die Schaltflächen der Symbolleiste und die Bereiche der Seitenleiste direkt im Fenster an ihren Platz und blenden Sie aus, was Sie nicht brauchen.</td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/photos-dark.webp"><img src=".github/assets/photos.webp" alt="Scrollen durch die Ansicht „Fotos“, daneben die Monate und Jahre"></picture><br><b>Ansicht „Fotos“</b><br>Bilder in ihrem eigenen Seitenverhältnis, keines beschnitten, mit den Monaten und Jahren daneben.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/split-view-dark.webp"><img src=".github/assets/split-view.webp" alt="Eine in zwei Bereiche geteilte Registerkarte, links Details, rechts Symbole"></picture><br><b>Geteilte Ansicht</b><br>Zwei Bereiche in einer Registerkarte, die synchron navigieren oder ihren Inhalt vergleichen.</td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/quick-look-dark.webp"><img src=".github/assets/quick-look.webp" alt="Die Schnellansicht zeigt eine Markdown-Datei"></picture><br><b>Schnellansicht</b><br>Die Leertaste zeigt eine Vorschau von Bildern, Kamera-Rohdateien, PDF, Office, Markdown, Code, Archiven, Videos und Audio.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/context-menu-dark.webp"><img src=".github/assets/context-menu.webp" alt="Das Kontextmenü von Slide"></picture><br><b>Ein schnelles Kontextmenü</b><br>Slides eigenes Menü, das vollständige Windows-Menü ist einen Klick entfernt.</td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/themes-dark.webp"><img src=".github/assets/themes.webp" alt="Einstellungen für Design und Akzentfarbe, hell und dunkel"></picture><br><b>Ihre Farben</b><br>Helles, dunkles und dunkelgraues Design, Akzentfarben sowie eine Hintergrundtönung oder ein Hintergrundbild.</td>
  </tr>
</table>

- **Suche**: schon während der Eingabe, in einem Ordner oder auf dem ganzen Computer, mit Filtern für
  Typ, Größe und Datum und auch in Dateien ([Suchsyntax](docs/search.md), auf Englisch).
- **Ansichten**: Details, Liste, Symbole, Spalten und Fotos. Jeder Ordner merkt sich Ansicht,
  Sortierung, Gruppierung und Spalten.
- **Dateien**: Vorgänge, die sich einzeln anhalten lassen, Rückgängig und Wiederholen,
  Stapelumbenennung und eine Ablage zum Sammeln von Dateien.
- **Orte**: Netzwerkfreigaben, die schnell fehlschlagen, wenn sie offline sind, und viele kleine
  Dateien gleichzeitig annehmen, OneDrive-Status, Smartphones, SFTP und WebDAV (experimentell) sowie zip-, 7z-, tar- und RAR-Archive.
- **Windows**: öffnet auf Wunsch Ordner statt des Datei-Explorers, und Skripte und Launcher können mit
  Slide zusammenarbeiten ([Integration](docs/integration.md), auf Englisch).
- **Tastatur und Screenreader**: alles ist per Tastatur erreichbar, jede Tastenkombination lässt sich
  ändern ([Tastaturanleitung](docs/keyboard.md), auf Englisch), und es funktioniert mit Screenreadern
  (mit NVDA geprüft).

[Alle Funktionen](docs/features.md) (auf Englisch) · [Änderungsprotokoll](CHANGELOG.md)

## Leistung

<p align="center"><img src=".github/assets/responsive.gif" alt="Slide in einem Ordner mit 100.000 Dateien: Scrollen, Umkehren der Sortierung und Öffnen der Suche, während der Ordner noch aufgelistet wird, dann die Meldung über einen nicht erreichbaren Server, während das Navigieren weitergeht (Echtzeit)"></p>

Nebeneinander auf demselben PC und mit denselben Dateien, jeweils ab dem Tastendruck gemessen (die
Timer zeigen echte Sekunden):

<p align="center"><img src=".github/assets/copy-compare.gif" alt="Kopieren eines Ordners mit 20.011 Dateien (154 MB) in einen anderen Ordner: Slide in 22,2 s, der Datei-Explorer in 208,1 s (8-fache Geschwindigkeit; die Timer zeigen echte Sekunden)"><br><sub>20.011 Dateien (154 MB) in einen anderen Ordner kopieren · 8-fache Geschwindigkeit</sub></p>

<p align="center"><img src=".github/assets/delete-compare.gif" alt="Ein Ordner mit 20.011 Dateien wird in den Papierkorb verschoben: Slide in 0,2 s, der Datei-Explorer in 22,0 s (2-fache Geschwindigkeit; die Timer zeigen echte Sekunden)"><br><sub>Diesen Ordner in den Papierkorb verschieben · 2-fache Geschwindigkeit</sub></p>

<p align="center"><img src=".github/assets/search-compare.gif" alt="Suche nach mintty.exe auf dem gesamten Laufwerk C:, außerhalb der Ordner, die die Windows-Suche indiziert: Slide findet die Datei in 3,4 s, der Datei-Explorer hat nach 90 s kein Ergebnis (6-fache Geschwindigkeit; die Timer zeigen echte Sekunden)"><br><sub>Eine Datei irgendwo auf C: finden · 6-fache Geschwindigkeit</sub></p>

| | Slide | Zum Vergleich |
| --- | --- | --- |
| 20.011 Dateien (154 MB) in einen anderen Ordner kopieren | 22,2 s | Datei-Explorer: 208,1 s |
| Einen Ordner mit 20.011 Dateien in den Papierkorb verschieben | 0,2 s | Datei-Explorer: 22,0 s |
| Einen Ordner mit 20.011 Dateien endgültig löschen (Shift+Delete) | 9,1 s | Datei-Explorer: 35,3 s |
| 20.000 Dateien in einen anderen Ordner auf demselben Laufwerk verschieben | 33,6 s | Datei-Explorer: 82,1 s |
| 10.019 Dateien aus einer ZIP-Datei entpacken | 7,7 s | Datei-Explorer: 120,2 s |
| 2.050 kleine Dateien auf eine Netzwerkfreigabe kopieren‡ | 21,8 s | Datei-Explorer: 85,5 s |
| Ein 1 GB großes Textprotokoll auf eine Netzwerkfreigabe kopieren‡ | 15,8 s | Datei-Explorer: 46,0 s |
| Eine Datei irgendwo auf C: finden\* | 3,4 s | Datei-Explorer: kein Ergebnis nach 90 s |
| Einen Ordner mit 1.000.000 Dateien öffnen† | 2,5 s, 319 MB | File Pilot 0.8.5: 3,1 s, 667 MB · Datei-Explorer: 5,7 s |
| Ein ReFS-Laufwerk (1,3 Millionen Einträge) von Grund auf indizieren | 10,2 s | Everything 1.4.1: 118 s |

Alles auf einem PC mit vom Unternehmen verwaltetem Virenschutz, der jedes Programm ausbremst. Nur mit
Microsoft Defender sind die Abstände kleiner: [Werte von einem anderen PC](docs/benchmarks.md#with-microsoft-defender-alone) (auf Englisch).<br>
\* Außerhalb der Ordner, die die Windows-Suche indiziert; innerhalb davon ist der Datei-Explorer
deutlich schneller.<br>
† Das Fenster von Slide brauchte bei jedem Start 2 bis 4 s, um zu erscheinen, während der Virenschutz
es prüfte. Vom Erscheinen des Fensters bis zur vollständigen Liste: Slide 0,3 s, File Pilot 2,7 s,
Datei-Explorer 5,3 s.<br>
‡ Eine Windows-Freigabe an einem Laptop über WLAN (etwa 20 MB/s). Slide kopiert mehrere Dateien
gleichzeitig und fordert SMB-Komprimierung an, die bei Text am meisten bringt; bereits komprimierte
Dateien profitieren weniger.<br>
Die Slide-Spalte wurde mit Arke 0.14 gemessen. Diese Ausgabe basiert auf Arke 0.15.2.
[So wurde gemessen](docs/benchmarks.md) (auf Englisch)

## Installation

Beide Downloads sind dasselbe Slide, mit denselben Funktionen und Updates:

- **Installer**: fügt Slide dem Startmenü und Einstellungen › Apps hinzu, für Ihr Konto ohne
  Administratorgenehmigung oder für alle Benutzer. Er enthält auch Slide Reports, für Dokumente, die
  zeigen, was in den Checklisten von Slide steht.
- **Portabel**: eine einzelne exe, die aus jedem Ordner läuft. Einstellungen › Info und Updates ›
  **Slide von diesem PC entfernen** entfernt sie.

Slide prüft etwa einmal pro Stunde die GitHub Releases dieses Repositorys auf eine neue Version
und installiert nur Dateien, die mit seinem eigenen Schlüssel signiert sind. Die exe-Dateien sind für Windows nicht
codesigniert, daher fragt SmartScreen beim ersten Mal möglicherweise nach einer Bestätigung.

### Linux-Vorschau

Slide läuft auch unter Linux, vorerst als Vorschau, die mit den Release Candidates erscheint: X11 und
Wayland, x86_64 und ARM64. Dieser Befehl installiert es ohne root in Ihrem Home-Verzeichnis:

```bash
curl -fsSL https://github.com/defiler007/Slide/releases/latest/download/install.sh | sh
```

[Pakete, Distributionen und was schon funktioniert](https://github.com/defiler007/Slide/issues/65) (auf
Englisch)

## FAQ

<details>
<summary><b>Betrifft mich die AGPL, wenn ich es nur verwende, privat oder bei der Arbeit?</b></summary>

Nein. Die Lizenz begründet nur dann Pflichten, wenn Sie ein verändertes Slide weitergeben (oder über
ein Netzwerk anbieten); die Nutzung, auch in einem Unternehmen, bringt keine mit sich.

</details>

<details>
<summary><b>Was ändert es an meinem System, und wie entferne ich es?</b></summary>

Nichts, solange Sie es nicht verlangen. Der Installer, der optionale Suchdienst und die optionale
Einstellung „Ordner in Slide öffnen“ schreiben in die Registrierung, und jedes davon wird rückgängig
gemacht, wenn Sie es entfernen oder ausschalten.
[What Slide changes on your system](docs/system-changes.md) (auf Englisch) listet jeden Schlüssel und
jede Datei auf. Einstellungen › Info und Updates › **Slide von diesem PC entfernen** entfernt alles.

</details>

<details>
<summary><b>Warum warnen SmartScreen oder mein Virenscanner davor?</b></summary>

Die exe-Dateien sind nicht codesigniert, und eine neue unsignierte exe hat bei SmartScreen keinen Ruf.
Jede Version bringt SHA-256-Prüfsummen und einen VirusTotal-Scan mit, `gh attestation verify
slide-<version>.exe -R defiler007/Slide` bestätigt, dass eine exe vom Release-Workflow dieses
Repositorys gebaut wurde, und Sie können sie auch selbst aus dem Quellcode bauen.

Manche Virenscanner blockieren jede neue Version, bis Sie sie erlauben. Wenn einer die neue Version
nach einem Update stoppt, stellt Slide die zuvor genutzte Version wieder her und sagt es Ihnen;
erlauben Sie `slide.exe` und aktualisieren Sie erneut.

</details>

<details>
<summary><b>Wird es eine Linux- oder macOS-Version geben?</b></summary>

Für Linux gibt es eine [Vorschau](#linux-vorschau). macOS kommt später: Eine erste Untersuchung zeigt,
dass Slide dort laufen kann, einen Termin gibt es aber noch nicht
([aktueller Stand](https://github.com/defiler007/Slide/discussions/1314)).

</details>

## Was Slide nicht macht

Diese Wünsche kommen oft und sind entschieden; [die Gründe und was Sie stattdessen nutzen
können](docs/what-slide-wont-do.md) (auf Englisch).

- **Plugins, die in Slide laufen.** Andere Programme arbeiten über die
  [Integrations-API](docs/integration.md) mit ihm zusammen.
- **Standardmäßig Code in andere Programme einschleusen.** Ihre Öffnen- und Speichern-Dialoge zu
  ersetzen würde das erfordern; [aktueller Stand](https://github.com/defiler007/Slide/discussions/1288).
- **Sich selbst als Administrator ausführen.** Nur der Vorgang, der es braucht, fragt danach.
- **Sonderunterstützung für ein einzelnes Programm.**
- **Das Windows-eigene Kontextmenü** anstelle des Slide-Menüs. Die Einträge anderer Programme stehen auch
  im Slide-Menü, auf Wunsch alle in der ersten Ebene.
- **Netzwerkzugriffe, um die Sie nicht gebeten haben**, oder Telemetrie.
- **Ein Webbrowser** in Slide.
- **Eine Einstellung für jede Vorliebe** oder **alles, was Slide langsamer macht**.
- **Pull Requests**, bis etwa 1.0.

## Rückmeldung

**Einstellungen › Info und Updates › Problem melden** füllt ein Issue mit Ihren Versionen, den
wichtigsten Einstellungen und den letzten Protokollzeilen aus, wobei Ihr Konto sowie Computer-,
Server- und Dateinamen entfernt werden. Außerdem enthält es, wie Slide installiert ist (Ordnernamen
verborgen), seinen Speicherverbrauch, die Virenschutzprodukte aus Windows-Sicherheit und ob sie
aktiv sind, die Virenschutz-Dateisystemfilter sowie für jedes Laufwerk Typ, Dateisystem, Dev Drive,
BitLocker-Sperre und freien Speicher (Bezeichnungen verborgen). Sie sehen den genauen Text, bevor
etwas gesendet wird. Wenn Slide nicht startet, liegt das Protokoll unter
`%LOCALAPPDATA%\Slide\slide.log` (unter Linux `~/.local/state/slide/slide.log`). Ideen und Korrekturen am Wortlaut sind ebenfalls als
[Issues](https://github.com/defiler007/Slide/issues) willkommen.

## Das Projekt unterstützen

Slide ist kostenlos und Open Source, es gibt keine Bezahlversion, und alle Funktionen sind für alle da.
Es ist eine veränderte Ausgabe von Arke. Wer den ursprünglichen Autor unterstützen möchte, kann das über
[Ko-fi](https://ko-fi.com/koimsurai) oder [爱发电 (Afdian)](https://afdian.com/a/koimsurai)
(WeChat Pay und Alipay) tun. Diese Unterstützung geht an das Ursprungsprojekt. Sie schaltet hier nichts
frei, und nichts zu geben ist völlig in Ordnung.

## Aus dem Quellcode bauen

Sie brauchen Windows 10 oder 11, die MSVC-Buildtools und rustup.

```bash
cargo slide                     # run
cargo nextest run --workspace  # tests
```

[CONTRIBUTING.md](CONTRIBUTING.md) enthält die Konventionen und den Release-Prozess,
[docs/architecture.md](docs/architecture.md) den Aufbau des Codes (beide auf Englisch).

## Release-Signaturen

Windows-exe-Dateien aus diesem Repository sind nicht Authenticode-signiert. Jede veröffentlichte Datei
hat eine SHA-256-Prüfsumme und eine minisign-Signatur (`.minisig`). Der öffentliche Schlüssel steht in
`crates/app/src/update_sig.rs`. `gh attestation verify slide-<version>.exe -R defiler007/Slide` prüft,
dass eine exe vom Release-Workflow dieses Repositorys gebaut wurde.

## Datenschutz

Slide erhebt oder sendet keine Daten über Sie oder Ihre Dateien. Es geht nur online, um auf GitHub
nach einer neuen Version zu suchen (abschaltbar), um eine herunterzuladen und um die
Netzwerkorte zu erreichen, die Sie selbst öffnen
([Details](docs/system-changes.md#network-access), auf Englisch).

## Danksagung

Slide baut auf [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) auf, dem
UI-Framework des Zed-Editors. Die Suchsyntax folgt [Everything](https://www.voidtools.com/), das
Aussehen verdankt der App [Files](https://files.community/) sehr viel, und die
Registerkarten-Seitenleiste ist eine Verbeugung vor dem Arc-Browser. Danke an die
[LINUX DO](https://linux.do)-Community.

Das Ursprungsprojekt Arke war der App-Tipp in [Windows Weekly 1013](https://twit.tv/shows/windows-weekly/episodes/1013) und wurde
vorgestellt von [Thurrott](https://www.thurrott.com/windows/windows-11/344630/tip-get-this-free-rust-based-file-explorer-replacement),
[WinFuture](https://winfuture.de/news,163197.html),
[Neowin](https://www.neowin.net/news/all-new-windows-11-file-explorer-shows-insane-speed-feats-vs-official-microsoft-app/),
[Wccftech](https://wccftech.com/this-free-rust-based-windows-11-file-explorer-alternative-sends-20000-files-to-the-recycle-bin-in-just-0-2-seconds-over-200x-faster-than-microsofts-own/),
[Mado no Mori](https://forest.watch.impress.co.jp/docs/review/2163895.html) (Japanisch),
[IT-Connect](https://www.it-connect.fr/slide-alternative-explorateur-fichiers-windows/) (Französisch) und
[Ruan Yifengs Tech-Wochenrückblick #420](https://www.ruanyifeng.com/blog/2026/11/weekly-issue-420.html)
(Chinesisch). Es ist in [awesome-rust](https://github.com/rust-unofficial/awesome-rust),
[awesome-gpui](https://github.com/zed-industries/awesome-gpui) und bei
[AlternativeTo](https://alternativeto.net/software/slide/about/) gelistet.

## Der Name

Diese Ausgabe heißt Slide. Sie ist eine veränderte Fassung von
[Arke](https://github.com/Koimsurai/Arke).

Arke, der ursprüngliche Name, ist in der griechischen Mythologie die Zwillingsschwester der Iris, der
Göttin des Regenbogens und Götterbotin. Der ursprüngliche Autor wollte das Programm zuerst Iris nennen:
schnell, schön und immer dabei, etwas von einem Ort zum anderen zu bringen. Auch Arke hatte schimmernde
Flügel, bis sie sich auf die Seite der Titanen stellte und Zeus sie ihr wegnahm. Manche sagen, sie sei
der zweite, blassere Regenbogen neben dem ihrer Schwester. Der ursprüngliche Name ist auch eine
Verbeugung vor dem Browser Arc.

## Sterne im Zeitverlauf

<a href="https://www.star-history.com/#defiler007/Slide&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=defiler007/Slide&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=defiler007/Slide&type=Date" alt="Slides GitHub-Sterne im Zeitverlauf">
  </picture>
</a>

## Lizenz

[AGPL-3.0](LICENSE). Hinweise zu Drittanbietern stehen in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), die Lizenztexte der Abhängigkeiten in
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).

Copyright © 2026 Koimsurai ([NOTICE](NOTICE)). Dieser Baum ist eine **veränderte Fassung** von Arke;
die Releases von [defiler007/Slide](https://github.com/defiler007/Slide/releases) werden aus dem
passenden Git-Tag hier gebaut. Wenn Sie Binärdateien weitergeben, behalten Sie `LICENSE`, `NOTICE` und
`THIRD_PARTY_*.md` und bieten Sie den zugehörigen Quellcode dieses Builds an (das Tag reicht, wenn
dieses Repository öffentlich ist).

Slide steht in keiner Verbindung zu Microsoft. Windows ist eine Marke der Microsoft-Unternehmensgruppe.
