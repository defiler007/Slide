; Arke's installer (Inno Setup 6.7.4 or later; 6.6 brought dark mode).
;
;   iscc /DAppVersion=0.4.0 /DArch=x64 /DSourceExe=..\dist\slide-0.4.0.exe
;     /DReportsExe=<slide-reports.exe> /DReportsLicenses=<its license texts> /O..\dist installer\slide.iss
;
; `cargo xtask build` runs this when Inno Setup is installed. It installs for the current user by
; default (%LOCALAPPDATA%\Programs\Slide, no administrator approval); the first dialog also offers
; "all users" (Program Files). Besides the files it only writes the uninstall entry Windows lists
; under Settings > Apps, the file types, and for all users Arke's COM class (see [Registry]). The
; search service is a task, off unless it is ticked: `slide.exe --add-search-service` asks Windows for
; approval and installs it, as the button in Settings > Search does.
;
; Slide Reports (reports/) goes in beside slide.exe, where Slide looks for it. One that is open keeps
; the file it started from, as Slide does, and is never closed: it may hold work that isn't saved.
;
; Arke's own updater runs a newer setup with /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
; /NOREDIRECTIONGUARD, and /LAUNCH to start Arke again when it is done (with /BACKGROUND: in the
; background, no window). Without /LAUNCH (Arke was quit) nothing starts; the next start is the new
; version.
;
; RedirectionGuard (#406): Inno Setup 6.7.0 and later turn on this Windows mitigation for Setup,
; and a process with it can't follow junctions a standard user made (Scoop's `current`: os error
; 448). 6.7.0 to 6.7.3 pass it on to the Arke started by [Run], and so does 6.7.4 when Setup didn't
; have to ask for elevation, as in a per-user install; Arke then starts itself again through the
; desktop shell (crates/app/src/platform/windows/redirection_guard.rs). An update is per-user and
; silent, so the updater turns the mitigation off for it (/NOREDIRECTIONGUARD); an install started
; by hand keeps it.
; Uninstalling runs `slide.exe --uninstall --quiet` first, which undoes what Arke changed itself
; (the search service, "Open folders in Arke", saved passwords, its data folders). Settings are
; kept or removed as asked; /KEEPSETTINGS or /REMOVESETTINGS answer for the in-app "Remove Arke".
;
; The program file goes in as slide.exe.new, is started once to see that it runs, and takes the name
; slide.exe by two renames, the old one becoming slide.exe.kept (`PutNewIn`). Left to Inno Setup, the
; old file is deleted before the new one takes its name, and rolling back doesn't bring it back, so
; a rename that failed left no Arke at all (#1723); and whatever runs from slide.exe had to be ended
; first, with the windows of the programs in Arke's menu helper (#1739). A running program can be
; renamed, and goes on with the file it started from.
; When an update fails, the old version is there or goes back, and is started again. If no slide.exe
; can be had at all (something refuses the name, #3043), folders are handed back to File Explorer and
; the old version runs as slide.exe.kept until it can take its name back. Setup's log is kept as
; setup-failed.log beside Arke's own log, and the download's signature is renamed to .failed: no
; Arke runs a download without its signature, and one that knows the mark doesn't put that version
; in by itself again (crates/app/src/update.rs, `failed_setups`).

; 6.7.0 to 6.7.3 pass RedirectionGuard on to the programs [Run] starts (see above).
#if Ver < EncodeVer(6,7,4)
  #error Inno Setup 6.7.4 or later is needed (6.7.0 to 6.7.3 pass RedirectionGuard on to Arke, #406)
#endif

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif
; Previews only: /DWizardMode=light or dark; releases follow Windows (dynamic).
#ifndef WizardMode
  #define WizardMode "dynamic"
#endif
#ifndef SourceExe
  #error Pass /DSourceExe=<path to slide.exe>
#endif
#ifndef ReportsExe
  #error Pass /DReportsExe=<path to slide-reports.exe>
#endif
#ifndef ReportsLicenses
  #error Pass /DReportsLicenses=<path to the license texts of slide-reports.exe>
#endif
#if Arch == "arm64"
  #define ArchSuffix "-arm64"
  #define ArchAllowed "arm64"
#else
  #define ArchSuffix ""
  #define ArchAllowed "x64compatible"
#endif

; Slide's classes for the files of projects (.slide) and libraries (.slidelib) and for reports
; (.slidereport): the types in crates/core/src/file_type.rs.
#define ProjectClass "Slide.Project"
#define LibraryClass "Slide.Library"
#define ReportClass "Slide.Report"

; Slide up to 0.20.0 was installed under Arke's id, and with an Arke on the PC the two took each
; other's place. Setup knows an older Slide by that id and takes its place (`OldFolder`): it stays in
; its folder and for whom it was installed, and the old entry goes once the new one is there. Its
; uninstall log can't be gone on with under another id, so the new uninstaller is unins001.exe then.
; An Arke's entry is left alone.
[Setup]
AppId={{C34FE0C9-0C0C-45F7-B75A-601A000B2719}
AppName=Slide
AppVersion={#AppVersion}
AppVerName=Slide {#AppVersion}
AppPublisher=Slide contributors
AppPublisherURL=https://igtoolbox.com
AppSupportURL=https://igtoolbox.com
AppContact=support@igtoolbox.com
AppUpdatesURL=https://github.com/defiler007/Slide/releases
VersionInfoVersion={#Copy(AppVersion, 1, Pos("-", AppVersion + "-") - 1)}
VersionInfoProductName=Slide
VersionInfoDescription=Slide setup
DefaultDirName={code:DefaultFolder}
DisableProgramGroupPage=yes
DisableReadyPage=yes
; Setup tells File Explorer about the file types when it is done.
ChangesAssociations=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed={#ArchAllowed}
ArchitecturesInstallIn64BitMode={#ArchAllowed}
MinVersion=10.0.17763
OutputBaseFilename=slide-{#AppVersion}{#ArchSuffix}-setup
SetupIconFile=..\crates\app\assets\brand\slide.ico
UninstallDisplayIcon={app}\slide.exe
UninstallDisplayName=Slide
WizardStyle=modern {#WizardMode}
WizardSizePercent=100
WizardImageFile=wizard-100.bmp,wizard-125.bmp,wizard-150.bmp,wizard-175.bmp,wizard-200.bmp
WizardSmallImageFile=wizard-small-100.bmp,wizard-small-125.bmp,wizard-small-150.bmp,wizard-small-175.bmp,wizard-small-200.bmp
; Dynamic mode takes separate images for dark; the transparent ones work on both backgrounds.
WizardImageFileDynamicDark=wizard-100.bmp,wizard-125.bmp,wizard-150.bmp,wizard-175.bmp,wizard-200.bmp
WizardSmallImageFileDynamicDark=wizard-small-100.bmp,wizard-small-125.bmp,wizard-small-150.bmp,wizard-small-175.bmp,wizard-small-200.bmp
WizardImageAlphaFormat=defined
WizardImageStretch=no
WizardImageBackColor=$fbfbfb
WizardImageBackColorDynamicDark=$272727
Compression=lzma2/max
SolidCompression=yes
; Arke is asked to quit first (PrepareToInstall). Nothing else is closed: see above.
CloseApplications=no
RestartApplications=no
; A log in the temp folder every time: an update runs unseen, and its log says why it failed.
SetupLogging=yes

; Every language of the app that this Inno Setup has a translation for. Some ship as unofficial
; translations, and which ones differ between versions, so each is added only when its file is
; there. The names are the language codes of the app, lower case without the dash (`ptbr`).
#define ZhTw FileExists(CompilerPath + "Languages\ChineseTraditional.isl")
#define ZhCn FileExists(CompilerPath + "Languages\ChineseSimplified.isl")
#define LangJa FileExists(CompilerPath + "Languages\Japanese.isl")
#define LangDe FileExists(CompilerPath + "Languages\German.isl")
#define LangEs FileExists(CompilerPath + "Languages\Spanish.isl")
#define LangPtBr FileExists(CompilerPath + "Languages\BrazilianPortuguese.isl")
#define LangRu FileExists(CompilerPath + "Languages\Russian.isl")
#define LangFr FileExists(CompilerPath + "Languages\French.isl")
#define LangKo FileExists(CompilerPath + "Languages\Korean.isl")
#define LangTh FileExists(CompilerPath + "Languages\Thai.isl")
#define LangVi FileExists(CompilerPath + "Languages\Vietnamese.isl")
#define LangIt FileExists(CompilerPath + "Languages\Italian.isl")
#define LangPl FileExists(CompilerPath + "Languages\Polish.isl")
#define LangUk FileExists(CompilerPath + "Languages\Ukrainian.isl")
#define LangSk FileExists(CompilerPath + "Languages\Slovak.isl")
#define LangCs FileExists(CompilerPath + "Languages\Czech.isl")

; A release build sets ARKE_REQUIRE_ALL_LANGUAGES (the install-inno-setup action does), and then a
; language whose file is missing stops the build instead of being left out of the installer (#2301).
; A local build without it still skips what its Inno Setup lacks.
#define Strict (GetEnv("ARKE_REQUIRE_ALL_LANGUAGES") != "")
#if Strict
#if !ZhTw
#error Languages\ChineseTraditional.isl is missing from Inno Setup
#endif
#if !ZhCn
#error Languages\ChineseSimplified.isl is missing from Inno Setup
#endif
#if !LangJa
#error Languages\Japanese.isl is missing from Inno Setup
#endif
#if !LangDe
#error Languages\German.isl is missing from Inno Setup
#endif
#if !LangEs
#error Languages\Spanish.isl is missing from Inno Setup
#endif
#if !LangPtBr
#error Languages\BrazilianPortuguese.isl is missing from Inno Setup
#endif
#if !LangRu
#error Languages\Russian.isl is missing from Inno Setup
#endif
#if !LangFr
#error Languages\French.isl is missing from Inno Setup
#endif
#if !LangKo
#error Languages\Korean.isl is missing from Inno Setup
#endif
#if !LangTh
#error Languages\Thai.isl is missing from Inno Setup
#endif
#if !LangVi
#error Languages\Vietnamese.isl is missing from Inno Setup
#endif
#if !LangIt
#error Languages\Italian.isl is missing from Inno Setup
#endif
#if !LangPl
#error Languages\Polish.isl is missing from Inno Setup
#endif
#if !LangUk
#error Languages\Ukrainian.isl is missing from Inno Setup
#endif
#if !LangSk
#error Languages\Slovak.isl is missing from Inno Setup
#endif
#if !LangCs
#error Languages\Czech.isl is missing from Inno Setup
#endif
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
#if ZhTw
Name: "zhtw"; MessagesFile: "compiler:Languages\ChineseTraditional.isl"
#endif
#if ZhCn
Name: "zhcn"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#endif
#if LangJa
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
#endif
#if LangDe
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
#endif
#if LangEs
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
#endif
#if LangPtBr
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
#endif
#if LangRu
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
#endif
#if LangFr
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
#endif
#if LangKo
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
#endif
#if LangTh
Name: "th"; MessagesFile: "compiler:Languages\Thai.isl"
#endif
#if LangVi
Name: "vi"; MessagesFile: "compiler:Languages\Vietnamese.isl"
#endif
#if LangIt
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
#endif
#if LangPl
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
#endif
#if LangUk
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"
#endif
#if LangSk
Name: "sk"; MessagesFile: "compiler:Languages\Slovak.isl"
#endif
#if LangCs
Name: "cs"; MessagesFile: "compiler:Languages\Czech.isl"
#endif

[Messages]
; Where Slide is from and who helps with it, at the bottom of every page, in every language.
BeveledLabel=igtoolbox.com  |  support@igtoolbox.com
; The tasks page starts the install (no Ready page), and its button says so.
en.SelectTasksLabel2=Select the additional tasks you would like Setup to perform while installing [name], then click Install.
#if Arch == "arm64"
; What Setup says on a PC `ArchitecturesAllowed` leaves out (a Windows too old has a message of its
; own). Its usual text blames the version of Windows (#1507).
en.WindowsVersionNotSupported=This is the ARM64 version of Slide, for Windows PCs with an ARM processor. This PC needs the other one: slide-setup.exe, on the same download page.
#if ZhTw
zhtw.WindowsVersionNotSupported=這是 Slide 的 ARM64 版，給使用 ARM 處理器的 Windows 電腦。這台電腦要用另一個安裝檔：同一個下載頁的 slide-setup.exe。
#endif
#if ZhCn
zhcn.WindowsVersionNotSupported=这是 Slide 的 ARM64 版，给使用 ARM 处理器的 Windows 电脑。这台电脑要用另一个安装包：同一个下载页的 slide-setup.exe。
#endif
#if LangJa
ja.WindowsVersionNotSupported=これは ARM64 版の Slide です。ARM プロセッサを搭載した Windows PC 用です。この PC には別のインストーラー slide-setup.exe が必要です。同じダウンロードページにあります。
#endif
#if LangDe
de.WindowsVersionNotSupported=Dies ist die ARM64-Version von Slide für Windows-PCs mit ARM-Prozessor. Dieser PC benötigt die andere Version: slide-setup.exe auf derselben Download-Seite.
#endif
#if LangEs
es.WindowsVersionNotSupported=Esta es la versión ARM64 de Slide, para PC con Windows y procesador ARM. Este PC necesita la otra: slide-setup.exe, en la misma página de descarga.
#endif
#if LangPtBr
ptbr.WindowsVersionNotSupported=Esta é a versão ARM64 do Slide, para PCs com Windows e processador ARM. Este PC precisa da outra: slide-setup.exe, na mesma página de download.
#endif
#if LangRu
ru.WindowsVersionNotSupported=Это версия Slide для ARM64, предназначенная для компьютеров Windows с процессором ARM. Для этого компьютера нужна другая версия: slide-setup.exe на той же странице загрузки.
#endif
#if LangFr
fr.WindowsVersionNotSupported=Ceci est la version ARM64 de Slide, pour les PC Windows à processeur ARM. Ce PC a besoin de l'autre version : slide-setup.exe, sur la même page de téléchargement.
#endif
#if LangKo
ko.WindowsVersionNotSupported=이 설치 파일은 ARM 프로세서를 사용하는 Windows PC용 Slide ARM64 버전입니다. 이 PC에는 같은 다운로드 페이지에 있는 다른 설치 파일인 slide-setup.exe가 필요합니다.
#endif
#if LangTh
th.WindowsVersionNotSupported=นี่คือ Slide รุ่น ARM64 สำหรับพีซี Windows ที่ใช้โปรเซสเซอร์ ARM พีซีเครื่องนี้ต้องใช้อีกรุ่นหนึ่ง คือ slide-setup.exe ในหน้าดาวน์โหลดเดียวกัน
#endif
#if LangVi
vi.WindowsVersionNotSupported=Đây là bản ARM64 của Slide, dành cho PC Windows dùng bộ xử lý ARM. PC này cần bản còn lại: slide-setup.exe, trên cùng trang tải xuống.
#endif
#if LangIt
it.WindowsVersionNotSupported=Questa è la versione ARM64 di Slide, per PC Windows con processore ARM. Questo PC richiede l'altra versione: slide-setup.exe, nella stessa pagina di download.
#endif
#if LangPl
pl.WindowsVersionNotSupported=To jest wersja ARM64 programu Slide, przeznaczona dla komputerów z systemem Windows i procesorem ARM. Ten komputer wymaga drugiej wersji: slide-setup.exe, na tej samej stronie pobierania.
#endif
#if LangUk
uk.WindowsVersionNotSupported=Це версія Slide для ARM64, призначена для комп'ютерів Windows із процесором ARM. Цьому комп'ютеру потрібна інша версія: slide-setup.exe на тій самій сторінці завантаження.
#endif
#if LangSk
sk.WindowsVersionNotSupported=Toto je verzia Slide pre ARM64, určená pre počítače s Windows a procesorom ARM. Tento počítač potrebuje druhú verziu: slide-setup.exe na tej istej stránke na stiahnutie.
#endif
#if LangCs
cs.WindowsVersionNotSupported=Toto je verze Slide pro ARM64, určená pro počítače s Windows a procesorem ARM. Tento počítač potřebuje druhou verzi: slide-setup.exe na stejné stránce ke stažení.
#endif
#endif

[CustomMessages]
en.KeepSettings=Keep your Slide settings, pinned folders and workspaces for next time?
en.OnlyForYou=Slide is already installed for your account only, and Setup will update it there. To install it for all users, cancel and uninstall it first.
#if ZhTw
zhtw.KeepSettings=要保留 Slide 的設定、釘選的資料夾和工作區，下次安裝時繼續使用嗎？
zhtw.OnlyForYou=Slide 已經安裝，只供你的帳戶使用，安裝程式會在原處更新。要為所有使用者安裝，請取消並先解除安裝。
#endif
#if ZhCn
zhcn.KeepSettings=要保留 Slide 的设置、固定的文件夹和工作区，下次安装时继续使用吗？
zhcn.OnlyForYou=Slide 已经安装，只供你的账户使用，安装程序会在原处更新。要为所有用户安装，请取消并先卸载。
#endif
#if LangJa
ja.KeepSettings=次回のために、Slide の設定、ピン留めしたフォルダー、ワークスペースを保持しますか？
ja.OnlyForYou=Slide はすでにこのアカウント専用にインストールされているため、そこで更新します。すべてのユーザー用にインストールするには、キャンセルして先にアンインストールしてください。
#endif
#if LangDe
de.KeepSettings=Sollen Ihre Slide-Einstellungen, angehefteten Ordner und Arbeitsbereiche für das nächste Mal behalten werden?
de.OnlyForYou=Slide ist bereits nur für Ihr Konto installiert und wird dort aktualisiert. Um es für alle Benutzer zu installieren, brechen Sie ab und deinstallieren Sie es zuerst.
#endif
#if LangEs
es.KeepSettings=¿Quieres conservar la configuración de Slide, las carpetas ancladas y los espacios de trabajo para la próxima vez?
es.OnlyForYou=Slide ya está instalado solo para tu cuenta y se actualizará ahí. Para instalarlo para todos los usuarios, cancela y desinstálalo primero.
#endif
#if LangPtBr
ptbr.KeepSettings=Manter as configurações do Slide, as pastas fixadas e os espaços de trabalho para a próxima vez?
ptbr.OnlyForYou=O Slide já está instalado apenas para a sua conta e será atualizado nela. Para instalá-lo para todos os usuários, cancele e desinstale-o primeiro.
#endif
#if LangRu
ru.KeepSettings=Сохранить параметры Slide, закреплённые папки и рабочие области для следующего раза?
ru.OnlyForYou=Slide уже установлен только для вашей учётной записи и будет обновлён там. Чтобы установить его для всех пользователей, нажмите «Отмена» и сначала удалите его.
#endif
#if LangFr
fr.KeepSettings=Conserver les paramètres de Slide, les dossiers épinglés et les espaces de travail pour la prochaine fois ?
fr.OnlyForYou=Slide est déjà installé pour votre compte uniquement et y sera mis à jour. Pour l'installer pour tous les utilisateurs, annulez et désinstallez-le d'abord.
#endif
#if LangKo
ko.KeepSettings=다음에 사용할 수 있도록 Slide 설정, 고정한 폴더, 작업 영역을 보관하시겠습니까?
ko.OnlyForYou=Slide가 이미 내 계정에만 설치되어 있어 그 자리에서 업데이트합니다. 모든 사용자용으로 설치하려면 취소하고 먼저 제거하세요.
#endif
#if LangTh
th.KeepSettings=เก็บการตั้งค่า Slide โฟลเดอร์ที่ปักหมุด และพื้นที่ทำงานไว้สำหรับครั้งถัดไปหรือไม่
th.OnlyForYou=Slide ติดตั้งไว้แล้วสำหรับบัญชีของคุณเท่านั้น และจะอัปเดตที่เดิม หากต้องการติดตั้งสำหรับผู้ใช้ทุกคน ให้ยกเลิกแล้วถอนการติดตั้งก่อน
#endif
#if LangVi
vi.KeepSettings=Giữ lại cài đặt Slide, các thư mục đã ghim và không gian làm việc cho lần sau?
vi.OnlyForYou=Slide đã được cài đặt chỉ cho tài khoản của bạn và sẽ được cập nhật tại đó. Để cài đặt cho mọi người dùng, hãy hủy và gỡ cài đặt trước.
#endif
#if LangIt
it.KeepSettings=Mantenere le impostazioni di Slide, le cartelle fissate e le aree di lavoro per la prossima volta?
it.OnlyForYou=Slide è già installato solo per il tuo account e verrà aggiornato lì. Per installarlo per tutti gli utenti, annulla e disinstallalo prima.
#endif
#if LangPl
pl.KeepSettings=Zachować ustawienia Slide, przypięte foldery i obszary robocze na następny raz?
pl.OnlyForYou=Slide jest już zainstalowany tylko dla Twojego konta i tam zostanie zaktualizowany. Aby zainstalować go dla wszystkich użytkowników, anuluj i najpierw go odinstaluj.
#endif
#if LangUk
uk.KeepSettings=Зберегти параметри Slide, закріплені папки та робочі області на наступний раз?
uk.OnlyForYou=Slide уже встановлено лише для вашого облікового запису, і його буде оновлено там. Щоб установити його для всіх користувачів, скасуйте й спочатку видаліть його.
#endif
#if LangSk
sk.KeepSettings=Ponechať nastavenia Slide, pripnuté priečinky a pracovné priestory na budúce?
sk.OnlyForYou=Slide je už nainštalovaný len pre váš účet a aktualizuje sa tam. Ak ho chcete nainštalovať pre všetkých používateľov, zrušte inštaláciu a najprv ho odinštalujte.
#endif
#if LangCs
cs.KeepSettings=Ponechat nastavení Slide, připnuté složky a pracovní prostory pro příště?
cs.OnlyForYou=Slide je už nainstalován jen pro váš účet a aktualizuje se tam. Chcete-li ho nainstalovat pro všechny uživatele, zrušte instalaci a nejprve ho odinstalujte.
#endif

; The task that installs the search service and turns on the search it is for.
en.SearchTask=Index file names to find files anywhere on this PC in an instant (asks for administrator approval)
en.AddingSearch=Setting up the search of this PC...
#if ZhTw
zhtw.SearchTask=為檔名建立索引，立即找到這台電腦上任何位置的檔案（會要求系統管理員同意）
zhtw.AddingSearch=正在設定這台電腦的搜尋...
#endif
#if ZhCn
zhcn.SearchTask=为文件名建立索引，立即找到这台电脑上任何位置的文件（会请求管理员批准）
zhcn.AddingSearch=正在设置这台电脑的搜索...
#endif
#if LangJa
ja.SearchTask=ファイル名のインデックスを作成し、この PC のどこにあるファイルもすぐに検索する (管理者の承認が必要です)
ja.AddingSearch=この PC の検索を設定しています...
#endif
#if LangDe
de.SearchTask=Dateinamen indizieren, um Dateien überall auf diesem PC sofort zu finden (erfordert Administratorgenehmigung)
de.AddingSearch=Die Suche auf diesem PC wird eingerichtet...
#endif
#if LangEs
es.SearchTask=Indexar los nombres de archivo para encontrar al instante archivos en cualquier lugar de este equipo (requiere aprobación de administrador)
es.AddingSearch=Configurando la búsqueda en este equipo...
#endif
#if LangPtBr
ptbr.SearchTask=Indexar os nomes de arquivos para encontrar arquivos em qualquer lugar deste computador na hora (requer aprovação de administrador)
ptbr.AddingSearch=Configurando a pesquisa neste computador...
#endif
#if LangRu
ru.SearchTask=Индексировать имена файлов, чтобы мгновенно находить файлы в любом месте этого компьютера (требуется разрешение администратора)
ru.AddingSearch=Настройка поиска на этом компьютере...
#endif
#if LangFr
fr.SearchTask=Indexer les noms de fichiers pour trouver instantanément des fichiers partout sur ce PC (nécessite l'approbation d'un administrateur)
fr.AddingSearch=Configuration de la recherche sur ce PC...
#endif
#if LangKo
ko.SearchTask=파일 이름을 색인하여 이 PC 어디에 있는 파일이든 바로 찾기(관리자 승인 필요)
ko.AddingSearch=이 PC의 검색을 설정하는 중...
#endif
#if LangTh
th.SearchTask=ทำดัชนีชื่อไฟล์เพื่อค้นหาไฟล์ได้ทันทีไม่ว่าอยู่ที่ใดในพีซีเครื่องนี้ (ต้องได้รับอนุมัติจากผู้ดูแลระบบ)
th.AddingSearch=กำลังตั้งค่าการค้นหาในพีซีเครื่องนี้...
#endif
#if LangVi
vi.SearchTask=Lập chỉ mục tên tệp để tìm ngay tệp ở bất kỳ đâu trên PC này (cần quản trị viên phê duyệt)
vi.AddingSearch=Đang thiết lập tìm kiếm trên PC này...
#endif
#if LangIt
it.SearchTask=Indicizza i nomi dei file per trovare subito i file ovunque in questo PC (richiede l'approvazione di un amministratore)
it.AddingSearch=Configurazione della ricerca in questo PC...
#endif
#if LangPl
pl.SearchTask=Indeksuj nazwy plików, aby od razu znajdować pliki w dowolnym miejscu na tym komputerze (wymaga zgody administratora)
pl.AddingSearch=Konfigurowanie wyszukiwania na tym komputerze...
#endif
#if LangUk
uk.SearchTask=Індексувати імена файлів, щоб миттєво знаходити файли будь-де на цьому комп'ютері (потрібне підтвердження адміністратора)
uk.AddingSearch=Налаштування пошуку на цьому комп'ютері...
#endif
#if LangSk
sk.SearchTask=Indexovať názvy súborov a okamžite nájsť súbory kdekoľvek v tomto počítači (vyžaduje schválenie správcom)
sk.AddingSearch=Nastavuje sa vyhľadávanie v tomto počítači...
#endif
#if LangCs
cs.SearchTask=Indexovat názvy souborů a okamžitě najít soubory kdekoli v tomto počítači (vyžaduje schválení správce)
cs.AddingSearch=Nastavuje se hledání v tomto počítači...
#endif

; The tasks that make a shortcut in the Start menu; Inno Setup only has words for the desktop.
en.StartIcon=Create a Start menu shortcut
#if ZhTw
zhtw.StartIcon=建立「開始」功能表捷徑
#endif
#if ZhCn
zhcn.StartIcon=创建“开始”菜单快捷方式
#endif
#if LangJa
ja.StartIcon=スタート メニューにショートカットを作成する
#endif
#if LangDe
de.StartIcon=Verknüpfung im Startmenü erstellen
#endif
#if LangEs
es.StartIcon=Crear un acceso directo en el menú Inicio
#endif
#if LangPtBr
ptbr.StartIcon=Criar um atalho no menu Iniciar
#endif
#if LangRu
ru.StartIcon=Создать ярлык в меню «Пуск»
#endif
#if LangFr
fr.StartIcon=Créer un raccourci dans le menu Démarrer
#endif
#if LangKo
ko.StartIcon=시작 메뉴에 바로 가기 만들기
#endif
#if LangTh
th.StartIcon=สร้างทางลัดในเมนูเริ่ม
#endif
#if LangVi
vi.StartIcon=Tạo lối tắt trong menu Start
#endif
#if LangIt
it.StartIcon=Crea un collegamento nel menu Start
#endif
#if LangPl
pl.StartIcon=Utwórz skrót w menu Start
#endif
#if LangUk
uk.StartIcon=Створити ярлик у меню «Пуск»
#endif
#if LangSk
sk.StartIcon=Vytvoriť odkaz v ponuke Štart
#endif
#if LangCs
cs.StartIcon=Vytvořit zástupce v nabídce Start
#endif

[Tasks]
; On a first install only, as the shortcuts: later it is turned on and off under Settings > Search.
Name: "searchservice"; Description: "{cm:SearchTask}"; Flags: unchecked; Check: OffersSlide
; Shortcuts are made on a first install only (`Updating`, #1712): Setup would otherwise tick these
; again as the last install left them and bring back a shortcut the user deleted or moved. Those of
; Slide Projects and Slide Reports, which are as old as each other, are also asked for on the update
; that brings them to a Slide without them; one that runs unseen takes them as they are here.
Name: "starticon"; Description: "{cm:StartIcon}"; GroupDescription: "Slide"; Check: OffersSlide
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "Slide"; Flags: unchecked; Check: OffersSlide
Name: "projectsstarticon"; Description: "{cm:StartIcon}"; GroupDescription: "Slide Projects"; Check: OffersReports
Name: "projectsdesktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "Slide Projects"; Flags: unchecked; Check: OffersReports
Name: "reportsstarticon"; Description: "{cm:StartIcon}"; GroupDescription: "Slide Reports"; Check: OffersReports
Name: "reportsdesktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "Slide Reports"; Flags: unchecked; Check: OffersReports

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "slide.exe.new"; Flags: ignoreversion; AfterInstall: PutNewIn
; After Slide: it stays the old one where Slide does.
Source: "{#ReportsExe}"; DestDir: "{app}"; DestName: "slide-reports.exe.new"; Flags: ignoreversion; AfterInstall: PutReportsIn
Source: "{#ReportsLicenses}"; DestDir: "{app}"; DestName: "slide-reports-licenses.md"; Flags: ignoreversion

[UninstallDelete]
; Setup only knows slide.exe.new and slide-reports.exe.new.
Type: files; Name: "{app}\slide.exe"
Type: files; Name: "{app}\slide.exe.kept*"
Type: files; Name: "{app}\slide-reports.exe"
Type: files; Name: "{app}\slide-reports.exe.kept*"
; Made by the setup of an older Slide, whose uninstall log is gone.
Type: files; Name: "{autoprograms}\Slide.lnk"
Type: files; Name: "{autodesktop}\Slide.lnk"
Type: dirifempty; Name: "{app}"

[Icons]
; The installed copy's AppUserModelID (`crates/platform/src/windows/app_id.rs`): pinned from
; these, Arke shares the taskbar button of its windows (#589).
; An update makes none (`Updating`): one the user deleted stays deleted, one they moved stays where
; it is, and one that is there isn't touched (it points at the same slide.exe).
Name: "{autoprograms}\Slide"; Filename: "{app}\slide.exe"; AppUserModelID: "defiler007.Slide"; Tasks: starticon; Check: IsFirstInstall
Name: "{autodesktop}\Slide"; Filename: "{app}\slide.exe"; AppUserModelID: "defiler007.Slide"; Tasks: desktopicon; Check: IsFirstInstall
; Slide on the start page of its projects, with the second icon of slide.exe. It has no id of its own:
; with Slide's, Windows could take it for the shortcut of Slide's windows.
Name: "{autoprograms}\Slide Projects"; Filename: "{app}\slide.exe"; Parameters: "--projects"; IconFilename: "{app}\slide.exe"; IconIndex: 1; Tasks: projectsstarticon; Check: BringsProjects
Name: "{autodesktop}\Slide Projects"; Filename: "{app}\slide.exe"; Parameters: "--projects"; IconFilename: "{app}\slide.exe"; IconIndex: 1; Tasks: projectsdesktopicon; Check: BringsProjects
; Also on the update that brings Slide Reports to a Slide without it. Its id is `APP_ID` in
; reports/app/src/main.rs.
Name: "{autoprograms}\Slide Reports"; Filename: "{app}\slide-reports.exe"; AppUserModelID: "slide.reports"; Tasks: reportsstarticon; Check: BringsReports
Name: "{autodesktop}\Slide Reports"; Filename: "{app}\slide-reports.exe"; AppUserModelID: "slide.reports"; Tasks: reportsdesktopicon; Check: BringsReports

[Registry]
; All users only (#451): "Open folders in Arke" points folders at Arke's COM class from HKCU, but a
; program running as administrator doesn't read per-user COM classes, so it got "Class not
; registered". The class in HKLM lets it reach Arke; RunAs "Interactive User" makes COM start
; slide.exe as the signed-in user, never as administrator. On its own (the setting off) nothing uses
; it. No uninstall flags: another copy of Slide may have taken the class since, so `ForgetComClass`
; looks whose it is before it deletes. Up to 0.20.0 the class had the id of Arke's (`OldComClass`).
Root: HKLM; Subkey: "Software\Classes\CLSID\{{B5D0C3A1-6E54-4F0B-9B7A-2C1E8D7F4A63}"; ValueType: string; ValueName: ""; ValueData: "Slide"; Check: IsAdminInstallMode
Root: HKLM; Subkey: "Software\Classes\CLSID\{{B5D0C3A1-6E54-4F0B-9B7A-2C1E8D7F4A63}"; ValueType: string; ValueName: "AppID"; ValueData: "{{B5D0C3A1-6E54-4F0B-9B7A-2C1E8D7F4A63}"; Check: IsAdminInstallMode
Root: HKLM; Subkey: "Software\Classes\CLSID\{{B5D0C3A1-6E54-4F0B-9B7A-2C1E8D7F4A63}\LocalServer32"; ValueType: string; ValueName: ""; ValueData: """{app}\slide.exe"""; Check: IsAdminInstallMode
Root: HKLM; Subkey: "Software\Classes\AppID\{{B5D0C3A1-6E54-4F0B-9B7A-2C1E8D7F4A63}"; ValueType: string; ValueName: "RunAs"; ValueData: "Interactive User"; Check: IsAdminInstallMode
; The .slide, .slidelib and .slidereport file types (crates/core/src/file_type.rs), for this user or for
; all users: the files show their icon and open with Slide, a report with Slide Reports. Not on an update that has the type: one, which runs
; unseen, must not bring back what the user turned off under Settings > Slide projects. Slide
; itself keeps the type right after that, at each start: it repairs it, adds it after an update
; from a version without it, and takes it away again when settings kept from an earlier install
; have it off. Another program that has such files keeps them (`TypeIsFree`).
; No uninstall flags: another copy of Slide or another program may have taken the type since, so
; `ForgetFileType` looks before it deletes.
Root: HKA; Subkey: "Software\Classes\{#ProjectClass}"; ValueType: string; ValueName: ""; ValueData: "Slide project"; Check: RegistersProjectType
Root: HKA; Subkey: "Software\Classes\{#ProjectClass}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\slide.exe"",-2"; Check: RegistersProjectType
Root: HKA; Subkey: "Software\Classes\{#ProjectClass}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\slide.exe"" ""%1"""; Check: RegistersProjectType
Root: HKA; Subkey: "Software\Classes\.slide"; ValueType: string; ValueName: ""; ValueData: "{#ProjectClass}"; Check: RegistersProjectType and TypeIsFree('.slide', '{#ProjectClass}')
Root: HKA; Subkey: "Software\Classes\{#LibraryClass}"; ValueType: string; ValueName: ""; ValueData: "Slide library"; Check: RegistersLibraryType
Root: HKA; Subkey: "Software\Classes\{#LibraryClass}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\slide.exe"",-3"; Check: RegistersLibraryType
Root: HKA; Subkey: "Software\Classes\{#LibraryClass}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\slide.exe"" ""%1"""; Check: RegistersLibraryType
Root: HKA; Subkey: "Software\Classes\.slidelib"; ValueType: string; ValueName: ""; ValueData: "{#LibraryClass}"; Check: RegistersLibraryType and TypeIsFree('.slidelib', '{#LibraryClass}')
Root: HKA; Subkey: "Software\Classes\{#ReportClass}"; ValueType: string; ValueName: ""; ValueData: "Slide report"; Check: RegistersReportType
Root: HKA; Subkey: "Software\Classes\{#ReportClass}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\slide.exe"",-4"; Check: RegistersReportType
Root: HKA; Subkey: "Software\Classes\{#ReportClass}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\slide-reports.exe"" ""%1"""; Check: RegistersReportType
Root: HKA; Subkey: "Software\Classes\.slidereport"; ValueType: string; ValueName: ""; ValueData: "{#ReportClass}"; Check: RegistersReportType and TypeIsFree('.slidereport', '{#ReportClass}')

[Run]
; Before Slide starts, which looks for the service. As the user: it is installed for them.
Filename: "{app}\slide.exe"; Parameters: "--add-search-service"; StatusMsg: "{cm:AddingSearch}"; Tasks: searchservice; Check: AddsSearch; Flags: runasoriginaluser
; Each Arke started here says so (`--from-setup`, and 0 in `--after-update 0`): it starts itself
; again through the desktop shell, or the programs it opens stay tied to Setup (#414).
Filename: "{app}\slide.exe"; Parameters: "--from-setup"; Description: "{cm:LaunchProgram,Slide}"; Flags: nowait postinstall skipifsilent runasoriginaluser
; After an update Arke reopens the tabs that were open (`--after-update`; 0: the old process is
; already gone, there is nothing to wait for).
Filename: "{app}\slide.exe"; Parameters: "--after-update 0"; Check: LaunchAfterUpdate; Flags: nowait runasoriginaluser
; Updated while Arke ran in the background with no window open: back in the background.
Filename: "{app}\slide.exe"; Parameters: "--from-setup --background"; Check: LaunchInBackground; Flags: nowait runasoriginaluser

[Code]
const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{C34FE0C9-0C0C-45F7-B75A-601A000B2719}_is1';
  { Arke's, which Slide had as well up to 0.20.0. }
  OldKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{3593FF9D-559F-4CAF-98F5-21A310C846D4}_is1';
  { Setup's exit code when the old version is back although the files went in. }
  ExitPutBack = 100;
  { Slide's COM class, and the id it had up to 0.20.0, which is Arke's. }
  ComClass = '{B5D0C3A1-6E54-4F0B-9B7A-2C1E8D7F4A63}';
  OldComClass = '{8F3B6C21-4E7A-4D2B-9C5E-A1D04F7E3340}';

var
  KeepSettings: Boolean;
  { The program file, the name the old one gets, and the version Windows lists for it. }
  Exe, Kept, KeptVersion: String;
  { The new program file is in place and starts. }
  Installed: Boolean;
  { [Run] starts whatever slide.exe is there, the old one too. }
  StartedByRun: Boolean;
  { An Arke of this install mode is there already (set before anything is installed: Setup writes
    its own entry at the end). }
  Updating: Boolean;
  { That one is a Slide with the old id. }
  TakesOver: Boolean;
  { There was an entry with the new id before this setup. }
  HadEntry: Boolean;
  { Setup registered the COM class for all users under its own id before: each account's Slide had
    the time since to let go of the old one. }
  HadComClass: Boolean;
  { Setup registers the .slide file type, .slidelib and .slidereport: on a first install, and for all
    users also on an update from a version without it, or each account would register its own, which no
    uninstaller of another account finds. }
  NewProjectType, NewLibraryType, NewReportType: Boolean;
  { There was no Slide Reports beside this Slide. }
  NewReports: Boolean;

function HasParam(Name: String): Boolean;
begin
  Result := Pos(Uppercase(Name), Uppercase(GetCmdTail)) > 0;
end;

{ The folder of a Slide installed with the old id, for this user (HKCU) or for all (HKLM); empty when
  there is none. An Arke's folder has no slide.exe. There may be an entry with the new id as well: of
  an update that broke off, or from before someone went back to an older Slide. }
function OldFolder(Root: Integer): String;
begin
  if not RegQueryStringValue(Root, OldKey, 'InstallLocation', Result) then
    Result := '';
  if Result = '' then
    Exit;
  Result := RemoveBackslashUnlessRoot(Result);
  if not FileExists(Result + '\slide.exe') and not FileExists(Result + '\slide.exe.kept') then
    Result := '';
end;

{ Slide Reports, beside `Exe`. }
function Reports: String;
begin
  Result := ExtractFilePath(Exe) + 'slide-reports.exe';
end;

{ For DefaultDirName. }
function DefaultFolder(Param: String): String;
begin
  Result := OldFolder(HKA);
  if Result = '' then
    Result := ExpandConstant('{autopf}\Slide');
end;

procedure ExitProcess(Code: Cardinal);
external 'ExitProcess@kernel32.dll stdcall setuponly';

{ With another id Setup doesn't see by itself for whom the Slide there is installed, and an update for
  others would become a second Slide: it starts itself again for the same as that one, and ends as the
  new start does. }
function InitializeSetup: Boolean;
var
  I, Code: Integer;
  Command: String;
  Started: Boolean;
begin
  Result := True;
  Command := AddQuotes(ExpandConstant('{srcexe}'));
  if IsAdminInstallMode then
  begin
    if (OldFolder(HKCU) = '') or (OldFolder(HKLM) <> '') or RegKeyExists(HKLM, UninstallKey) then
      Exit;
    Result := False;
    Log('Slide is installed for this user only');
    { Unseen, for all users was asked for by a switch: nothing else is done in its place. }
    if WizardSilent or (MsgBox(CustomMessage('OnlyForYou'), mbInformation, MB_OKCANCEL) <> IDOK) then
      Exit;
    Started := ExecAsOriginalUser('>', Command + ' /CURRENTUSER /LANG=' + ActiveLanguage, '',
      SW_SHOWNORMAL, ewWaitUntilTerminated, Code);
  end
  else
  begin
    if RegKeyExists(HKCU, UninstallKey) or (OldFolder(HKCU) <> '') or (OldFolder(HKLM) = '') then
      Exit;
    Result := False;
    Command := Command + ' /ALLUSERS';
    { Without what Setup passes on to itself. }
    for I := 1 to ParamCount do
      if (Pos('/SL5=', Uppercase(ParamStr(I))) <> 1) and (CompareText(ParamStr(I), '/CURRENTUSER') <> 0) then
        Command := Command + ' ' + AddQuotes(ParamStr(I));
    Log('Slide is installed for all users: ' + Command);
    Started := Exec('>', Command, '', SW_SHOWNORMAL, ewWaitUntilTerminated, Code);
  end;
  if Started then
    ExitProcess(Code);
  Log(Format('Setup does not start again: %d, %s', [Code, SysErrorMessage(Code)]));
end;

{ For [Icons]: a Check names a function. }
function IsFirstInstall: Boolean;
begin
  Result := not Updating;
end;

{ For [Registry]. }
function RegistersProjectType: Boolean;
begin
  { Not when the old program file was put back: it has no icon for it and no setting. }
  Result := NewProjectType and Installed;
end;

{ For [Registry]. }
function RegistersLibraryType: Boolean;
begin
  Result := NewLibraryType and Installed;
end;

{ For [Registry]. }
function RegistersReportType: Boolean;
begin
  Result := NewReportType and Installed and FileExists(Reports);
end;

{ For [Icons]. }
function BringsReports: Boolean;
begin
  Result := NewReports and FileExists(Reports);
end;

{ For [Icons]. }
function BringsProjects: Boolean;
begin
  Result := IsFirstInstall or BringsReports;
end;

{ For [Run]: the tasks of the first install come back on an update. }
function AddsSearch: Boolean;
begin
  Result := Installed and not Updating;
end;

{ For [Registry]: no other program opens files with the extension Ext, Slide's class for which is
  Ours. For all users only what is there for all of them counts, which this account's own choice
  would hide in HKCR. }
function TypeIsFree(Ext, Ours: String): Boolean;
var
  Owner: String;
  Found: Boolean;
begin
  if IsAdminInstallMode then
    Found := RegQueryStringValue(HKLM, 'Software\Classes\' + Ext, '', Owner)
  else
    Found := RegQueryStringValue(HKCR, Ext, '', Owner);
  Result := not Found or (Owner = '') or (CompareText(Owner, Ours) = 0)
    or not RegKeyExists(HKCR, Owner);
end;

{ For [Tasks], which are listed before `Updating` is known. }
function OffersSlide: Boolean;
begin
  Result := not RegKeyExists(HKA, UninstallKey) and (OldFolder(HKA) = '');
end;

{ For [Tasks]. }
function OffersReports: Boolean;
begin
  Result := OffersSlide or not FileExists(AddBackslash(WizardDirValue) + 'slide-reports.exe');
end;

{ An update has nothing to ask on the tasks page, unless it brings Slide Reports: the tasks are for a
  first install only. The page would offer the boxes ticked as the last install left them (#1712).
  Nor does it ask for the folder: Setup itself leaves that page out only when the id is the same. }
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = wpSelectTasks) and not OffersReports
    or (PageID = wpSelectDir) and (OldFolder(HKA) <> '');
end;

{ Arke's updater passes /LAUNCH so the new version starts when the silent update is done. }
function LaunchAfterUpdate: Boolean;
begin
  Result := WizardSilent and HasParam('/LAUNCH') and not HasParam('/BACKGROUND');
end;

{ /LAUNCH /BACKGROUND: Arke ran in the background with no window, and goes back to that. }
function LaunchInBackground: Boolean;
begin
  Result := WizardSilent and HasParam('/LAUNCH') and HasParam('/BACKGROUND');
end;

{ Without the Ready page, the page before it starts the install: say so on its button. }
procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

{ What RenameFile does, which doesn't say why it failed. }
function MoveFile(From, Target: String): Integer;
external 'MoveFileW@kernel32.dll stdcall setuponly';

{ Renames a file, trying for up to 10 s: security software may have it open for a moment. The log
  says what Windows answered the last time it refused (#3043). }
function RenamePatiently(From, Target: String): Boolean;
var
  I: Integer;
  Error: Cardinal;
begin
  Error := 0;
  for I := 1 to 20 do
  begin
    Result := MoveFile(From, Target) <> 0;
    if Result then
      Break;
    Error := DLLGetLastError;
    Sleep(500);
  end;
  Log(Format('%s to %s: %d', [ExtractFileName(From), ExtractFileName(Target), Ord(Result)]));
  if Error <> 0 then
    Log(Format('  refused with error %d, %s', [Error, SysErrorMessage(Error)]));
end;

{ Gives `From` the name `Target`, which is free. What keeps a file from being renamed may still let
  it be read: then a copy gets the name. }
function Become(From, Target: String): Boolean;
begin
  Result := RenamePatiently(From, Target);
  if Result then
    Exit;
  Result := FileCopy(From, Target, True);
  Log(Format('%s copied to %s: %d', [ExtractFileName(From), ExtractFileName(Target), Ord(Result)]));
  if Result then
    DeleteFile(From);
end;

{ Frees the name `Name` (slide.exe.kept). What an update before left there is deleted, or moved aside
  while something still runs from it; the next Arke that starts deletes those too
  (crates/app/src/update.rs, `clean_up_old`). }
procedure FreeKept(Name: String);
var
  I: Integer;
begin
  for I := 1 to 99 do
    DeleteFile(Name + IntToStr(I));
  if not FileExists(Name) or DeleteFile(Name) then
    Exit;
  for I := 1 to 99 do
    if not FileExists(Name + IntToStr(I)) and RenameFile(Name, Name + IntToStr(I)) then
      Break;
end;

{ Puts the old program file back when there is none. Returns whether there is one now. }
function PutOldBack: Boolean;
begin
  Result := FileExists(Exe) or (FileExists(Kept) and Become(Kept, Exe));
end;

{ Deletes `Key`\command when it starts this program file, and the keys above it once they are
  empty (an empty one hides Windows' own), up to but not including `Top`. }
function HandBack(Key, Top: String): Boolean;
var
  Command: String;
begin
  Result := False;
  if not RegQueryStringValue(HKCU, Key + '\command', '', Command) then
    Exit;
  if Pos(Lowercase('"' + Exe + '"'), Lowercase(Command)) <> 1 then
    Exit;
  Result := True;
  RegDeleteKeyIncludingSubkeys(HKCU, Key + '\command');
  while (CompareText(Key, Top) <> 0) and RegDeleteKeyIfEmpty(HKCU, Key) do
    Key := ExtractFileDir(Key);
  Log('Handed back to File Explorer: ' + Key);
end;

{ Removes the copy of Windows' "Open in new window" that Slide gives a place Win+E opens
  (home_specs in crates/core/src/folder_handler.rs), when it is still exactly that. Anything else
  in the key leaves all of it: it runs File Explorer as it is, and a key with no command would not
  (#2539). }
procedure HandBackHome(Clsid: String);
var
  Key, Text: String;
  Flags: Cardinal;
  Values, Keys: TArrayOfString;
begin
  Key := 'Software\Classes\CLSID\' + Clsid + '\shell\opennewwindow';
  if not RegGetValueNames(HKCU, Key, Values) or (GetArrayLength(Values) <> 3) then
    Exit;
  if not RegGetSubkeyNames(HKCU, Key, Keys) or (GetArrayLength(Keys) <> 1) then
    Exit;
  if not RegQueryDWordValue(HKCU, Key, 'LaunchExplorerFlags', Flags) or (Flags <> 1) then
    Exit;
  if not RegQueryStringValue(HKCU, Key, 'OnlyInBrowserWindow', Text) or (Text <> '') then
    Exit;
  if not RegQueryStringValue(HKCU, Key, 'MultiSelectModel', Text) or (Text <> 'Document') then
    Exit;
  if not RegGetValueNames(HKCU, Key + '\command', Values) or (GetArrayLength(Values) <> 1) then
    Exit;
  if not RegGetSubkeyNames(HKCU, Key + '\command', Keys) or (GetArrayLength(Keys) <> 0) then
    Exit;
  if not RegQueryStringValue(HKCU, Key + '\command', 'DelegateExecute', Text)
    or (CompareText(Text, '{11dbb47c-a525-400b-9e80-a54615a090c0}') <> 0) then
    Exit;
  RegDeleteKeyIncludingSubkeys(HKCU, Key);
  repeat
    Key := ExtractFileDir(Key);
  until (CompareText(Key, 'Software\Classes\CLSID') = 0) or not RegDeleteKeyIfEmpty(HKCU, Key);
end;

{ No Arke is left to open folders with: File Explorer opens them again, and Win+E. What
  `slide --restore-explorer` does, for when there is no program to run
  (crates/core/src/folder_handler.rs). The setting and Arke's own record of what was there before
  stay, so an Arke installed later takes folders over again. }
procedure HandFoldersBack;
var
  Opened, NewWindow: Boolean;
begin
  Opened := HandBack('Software\Classes\Folder\shell\open', 'Software\Classes\Folder');
  HandBack('Software\Classes\Folder\shell\explore', 'Software\Classes\Folder');
  NewWindow := HandBack('Software\Classes\Folder\shell\opennewwindow', 'Software\Classes\Folder');
  HandBack('Software\Classes\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow',
    'Software\Classes\CLSID');
  { These name no program: only beside verbs that were this install's, as another install may
    still want them. }
  if not (Opened or NewWindow) then
    Exit;
  HandBackHome('{679f85cb-0220-4080-b29b-5540cc05aab6}');
  HandBackHome('{f874310e-b6b7-47dc-bc84-b9e6b38f5903}');
  HandBackHome('{20D04FE0-3AEA-1069-A2D8-08002B30309D}');
end;

{ Removes a file type Setup registered, while it still starts this program file or the Slide Reports
  beside it. The account's own was removed by `slide.exe --uninstall`; this is for all users', and for
  when there is no program to run. }
procedure ForgetFileType(Ours, Ext: String);
var
  Command, Owner: String;
begin
  if not RegQueryStringValue(HKA, 'Software\Classes\' + Ours + '\shell\open\command', '', Command) then
    Exit;
  if (Pos(Lowercase('"' + Exe + '"'), Lowercase(Command)) <> 1)
    and (Pos(Lowercase('"' + Reports + '"'), Lowercase(Command)) <> 1) then
    Exit;
  RegDeleteKeyIncludingSubkeys(HKA, 'Software\Classes\' + Ours);
  RegDeleteValue(HKA, 'Software\Classes\' + Ext + '\OpenWithProgids', Ours);
  RegDeleteKeyIfEmpty(HKA, 'Software\Classes\' + Ext + '\OpenWithProgids');
  if RegQueryStringValue(HKA, 'Software\Classes\' + Ext, '', Owner)
    and (CompareText(Owner, Ours) = 0) then
    RegDeleteValue(HKA, 'Software\Classes\' + Ext, '');
  RegDeleteKeyIfEmpty(HKA, 'Software\Classes\' + Ext);
end;

{ Removes the COM class `Id` for all users, while it still starts this program file: Arke's goes by
  the old id. }
procedure ForgetComClass(Id: String);
var
  Command: String;
begin
  if not IsAdminInstallMode then
    Exit;
  if not RegQueryStringValue(HKLM, 'Software\Classes\CLSID\' + Id + '\LocalServer32', '', Command) then
    Exit;
  if Pos(Lowercase('"' + Exe + '"'), Lowercase(Command)) <> 1 then
    Exit;
  RegDeleteKeyIncludingSubkeys(HKLM, 'Software\Classes\CLSID\' + Id);
  RegDeleteKeyIncludingSubkeys(HKLM, 'Software\Classes\AppID\' + Id);
end;

{ Removes the entry `Key` and its uninstaller, which isn't run: it would undo what stays. Only while
  the uninstaller of `Other` is there, so that one of the two always is. }
procedure ForgetEntry(Key, Other: String);
var
  Gone, Stays: String;
begin
  if not RegQueryStringValue(HKA, Other, 'UninstallString', Stays)
    or not FileExists(RemoveQuotes(Stays)) then
    Exit;
  if RegQueryStringValue(HKA, Key, 'UninstallString', Gone) then
  begin
    Gone := RemoveQuotes(Gone);
    if (CompareText(ExtractFileDir(Gone), ExpandConstant('{app}')) = 0)
      and (CompareText(Gone, RemoveQuotes(Stays)) <> 0) then
    begin
      DeleteFile(Gone);
      DeleteFile(ChangeFileExt(Gone, '.dat'));
      DeleteFile(ChangeFileExt(Gone, '.msg'));
    end;
  end;
  RegDeleteKeyIncludingSubkeys(HKA, Key);
  Log('Removed the entry ' + Key);
end;

{ The Slide with the old id is back: it knows itself as installed by its own uninstaller, and the next
  setup takes its place as this one was to. What this one added goes again. }
procedure ForgetNewEntry;
begin
  ForgetEntry(UninstallKey, OldKey);
  ForgetComClass(ComClass);
  if not NewReports then
    Exit;
  ForgetFileType('{#ReportClass}', '.slidereport');
  DeleteFile(ExpandConstant('{autoprograms}\Slide Projects.lnk'));
  DeleteFile(ExpandConstant('{autodesktop}\Slide Projects.lnk'));
  DeleteFile(ExpandConstant('{autoprograms}\Slide Reports.lnk'));
  DeleteFile(ExpandConstant('{autodesktop}\Slide Reports.lnk'));
  DeleteFile(ExpandConstant('{app}\slide-reports-licenses.md'));
  DeleteFile(Reports);
end;

{ Ask a running Arke to quit. Nothing happens when none is running. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  Exe := ExpandConstant('{app}\slide.exe');
  Kept := Exe + '.kept';
  TakesOver := CompareText(OldFolder(HKA), ExpandConstant('{app}')) = 0;
  HadEntry := RegKeyExists(HKA, UninstallKey);
  Updating := TakesOver or HadEntry;
  HadComClass := RegKeyExists(HKLM, 'Software\Classes\CLSID\' + ComClass);
  NewProjectType := not Updating or (IsAdminInstallMode
    and not RegKeyExists(HKLM, 'Software\Classes\{#ProjectClass}'));
  NewLibraryType := not Updating or (IsAdminInstallMode
    and not RegKeyExists(HKLM, 'Software\Classes\{#LibraryClass}'));
  NewReportType := not Updating or (IsAdminInstallMode
    and not RegKeyExists(HKLM, 'Software\Classes\{#ReportClass}'));
  NewReports := not FileExists(Reports);
  if not RegQueryStringValue(HKA, UninstallKey, 'DisplayVersion', KeptVersion)
    and not (TakesOver and RegQueryStringValue(HKA, OldKey, 'DisplayVersion', KeptVersion)) then
    KeptVersion := '';
  if FileExists(Exe) then
  begin
    { Returns once Arke is gone (up to 10 s). What still runs keeps the old file. }
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end
  else if FileExists(Kept) then
    { The last update left Arke running under this name (AfterFailure). }
    Exec(Kept, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

{ The new program file is there as slide.exe.new (before [Run]): it takes the place of the old one if
  it starts, which security software may prevent. On a first install there is nothing to lose. }
procedure PutNewIn;
var
  New: String;
  Code: Integer;
begin
  StartedByRun := True;
  New := Exe + '.new';
  if Exec(New, '--version', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0)
    or not FileExists(Exe) and not FileExists(Kept) then
  begin
    if not FileExists(Exe) then
      Installed := Become(New, Exe)
    else
    begin
      FreeKept(Kept);
      Installed := RenamePatiently(Exe, Kept) and Become(New, Exe);
    end;
  end
  else
    Log(Format('The new version does not start: %d', [Code]));
  if Installed then
    Exit;
  PutOldBack;
  DeleteFile(New);
  { By hand: the last page says Arke was installed. }
  if not WizardSilent then
    MsgBox(SetupMessage(msgSetupAborted), mbError, MB_OK);
end;

{ Slide Reports is there as slide-reports.exe.new: it takes the place of the old one, which goes on
  running when it is open. Slide works without it, so nothing here fails the install. }
procedure PutReportsIn;
var
  New, Old: String;
begin
  New := Reports + '.new';
  Old := Reports + '.kept';
  if Installed then
  begin
    if FileExists(Reports) then
    begin
      FreeKept(Old);
      RenamePatiently(Reports, Old);
    end;
    if not FileExists(Reports) and not Become(New, Reports) and FileExists(Old) then
      Become(Old, Reports);
    { Stays while it is open. }
    if FileExists(Reports) then
      DeleteFile(Old);
  end;
  if FileExists(New) then
  begin
    Log('The new Slide Reports did not go in');
    DeleteFile(New);
  end;
end;

{ What is done after a failure, with the old version back or not. }
procedure AfterFailure(Back: Boolean);
var
  Code: Integer;
  Source, Arguments: String;
  KeptRuns: Boolean;
begin
  { The old version has no name to be started by, but is there: it is started as it is, and takes
    its name back once it can (`take_name_back` in Arke). }
  KeptRuns := not Back and FileExists(Kept);
  { Arke would find the download again and put it in by itself, over and over. The file itself is
    in use while Setup runs. }
  Source := ExpandConstant('{srcexe}');
  if Pos('\slide\updates\', Lowercase(Source)) > 0 then
  begin
    DeleteFile(Source + '.failed');
    RenameFile(Source + '.minisig', Source + '.failed');
  end;
  { Windows' list of apps got the new version's number when the files went in. If they did not, an
    older Slide still has only the old entry. }
  if (Back or KeptRuns) and (KeptVersion <> '') and RegKeyExists(HKA, UninstallKey) then
    RegWriteStringValue(HKA, UninstallKey, 'DisplayVersion', KeptVersion);
  if not Back then
  begin
    HandFoldersBack;
    ForgetComClass(ComClass);
    ForgetComClass(OldComClass);
    ForgetFileType('{#ProjectClass}', '.slide');
    ForgetFileType('{#LibraryClass}', '.slidelib');
    ForgetFileType('{#ReportClass}', '.slidereport');
  end;
  if KeptRuns or (not StartedByRun and Back and WizardSilent and HasParam('/LAUNCH')) then
  begin
    Arguments := '--after-update 0';
    if HasParam('/BACKGROUND') then
      Arguments := '--from-setup --background';
    if KeptRuns then
    begin
      if not ExecAsOriginalUser(Kept, Arguments, '', SW_SHOWNORMAL, ewNoWait, Code) then
        Log(Format('slide.exe.kept does not start: %d', [Code]));
    end
    else
      ExecAsOriginalUser(Exe, Arguments, '', SW_SHOWNORMAL, ewNoWait, Code);
  end;
  Log(Format('Slide was not installed. The version from before is there: %d, as slide.exe.kept: %d', [Ord(Back), Ord(KeptRuns)]));
  if DirExists(ExpandConstant('{localappdata}\Slide')) then
    FileCopy(ExpandConstant('{log}'), ExpandConstant('{localappdata}\Slide\setup-failed.log'), False);
end;

{ The last thing Setup does, after a failure and a cancel too. }
procedure DeinitializeSetup;
var
  Back: Boolean;
begin
  if Exe = '' then
    Exit;
  { Looked at again: the new one may be gone by now, before or after [Run] tried to start it. }
  if not FileExists(Exe) then
  begin
    Installed := False;
    StartedByRun := False;
  end;
  Back := PutOldBack;
  { Stays while something still runs from it. }
  if Installed and Back then
    DeleteFile(Kept);
  if not Installed or not Back then
    AfterFailure(Back);
  { Where an Arke is in the same folder the old entry is its as well, and stays. }
  if TakesOver and Installed and Back then
  begin
    if not FileExists(ExpandConstant('{app}\arke.exe')) then
      ForgetEntry(OldKey, UninstallKey);
  end
  else if TakesOver and not HadEntry then
    ForgetNewEntry;
  { Not on the update that brings the new class: until Slide has started in an account, folders there
    are registered to the old one. }
  if Installed and Back and HadComClass then
    ForgetComClass(OldComClass);
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := 0;
  if not Installed or not FileExists(Exe) then
    Result := ExitPutBack;
end;

{ Whether Slide Reports is open: a file a program runs from can't be opened for writing. One that was
  open during an update runs from slide-reports.exe.kept, or .kept1 and so on. }
function ReportsRuns: Boolean;
var
  Folder: String;
  Found: TFindRec;
begin
  Folder := ExpandConstant('{app}\');
  Result := False;
  if not FindFirst(Folder + 'slide-reports.exe*', Found) then
    Exit;
  try
    repeat
      try
        TFileStream.Create(Folder + Found.Name, fmOpenReadWrite or fmShareDenyNone).Free;
      except
        Result := True;
      end;
    until Result or not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

{ Slide Reports may hold work that isn't saved: the user closes it. }
function InitializeUninstall: Boolean;
begin
  Result := True;
  if not HasParam('/SUPPRESSMSGBOXES') then
    while Result and ReportsRuns do
      Result := MsgBox(FmtMessage(SetupMessage(msgUninstallAppRunningError), ['Slide Reports']),
        mbError, MB_OKCANCEL) = IDOK;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Params: String;
  Code, I: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    if HasParam('/KEEPSETTINGS') then
      KeepSettings := True
    else if HasParam('/REMOVESETTINGS') then
      KeepSettings := False
    else if UninstallSilent then
      KeepSettings := True
    else
      KeepSettings := MsgBox(CustomMessage('KeepSettings'), mbConfirmation, MB_YESNO) = IDYES;
    Params := '--uninstall --quiet';
    if KeepSettings then
      Params := Params + ' --keep-settings';
    Exec(ExpandConstant('{app}\slide.exe'), Params, '', SW_HIDE, ewWaitUntilTerminated, Code);
    { Arke has quit, but Windows may hold its exe a moment longer: wait until it can go. }
    for I := 1 to 30 do
    begin
      if not FileExists(ExpandConstant('{app}\slide.exe')) then
        Break;
      if DeleteFile(ExpandConstant('{app}\slide.exe')) then
        Break;
      Sleep(500);
    end;
  end;
  { There was no slide.exe to undo it (#1723): folders would stay with a program that is gone. }
  if CurUninstallStep = usPostUninstall then
  begin
    Exe := ExpandConstant('{app}\slide.exe');
    if not FileExists(Exe) then
    begin
      HandFoldersBack;
      ForgetComClass(ComClass);
      ForgetComClass(OldComClass);
      ForgetFileType('{#ProjectClass}', '.slide');
      ForgetFileType('{#LibraryClass}', '.slidelib');
      ForgetFileType('{#ReportClass}', '.slidereport');
    end;
  end;
end;
