#!/bin/sh
# Installs Arke for the current user, without root:
#
#   curl -fsSL https://github.com/defiler007/Slide/releases/latest/download/install.sh | sh
#
# - the program in ~/.local/slide.app, started by ~/.local/bin/slide
# - Arke in the application menu: its entry and icons under ~/.local/share
#
# Run it again to update or repair; Arke also updates itself from the same tarball (Settings ›
# Updates). `sh install.sh --uninstall` takes all of it away again (settings stay).
#
# ARKE_VERSION=0.13.0-rc.1  install that release instead of the newest one with Linux files
# ARKE_BUNDLE_PATH=<file>   install this tarball (slide-<version>-linux-<arch>.tar.gz) instead of
#                           downloading one
#
# Modelled on Zed's script/install.sh.
set -eu

repo=defiler007/Slide
app_id=io.github.defiler007.Slide

main() {
    if [ "$(uname -s)" != Linux ]; then
        fail "this installer is for Linux; for Windows see https://github.com/$repo#download"
    fi
    [ -n "${HOME:-}" ] || fail "HOME is not set"
    local_dir="$HOME/.local"
    app="$local_dir/slide.app"
    bin_dir="$local_dir/bin"
    data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
    case "$data_home" in /*) ;; *) data_home="$HOME/.local/share" ;; esac
    entry="$data_home/applications/$app_id.desktop"

    case "${1:-}" in
        --uninstall)
            uninstall
            return
            ;;
        --package)
            fail "Slide has no package repository of its own, so nothing was installed: download the .deb, .rpm or Arch package from https://github.com/$repo/releases and install it with your package manager, or run this without --package to install for yourself"
            ;;
        "") ;;
        *) fail "unknown option $1 (there is only --uninstall)" ;;
    esac

    case "$(uname -m)" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail "Slide isn't built for $(uname -m) yet (x86_64 and aarch64 are)" ;;
    esac

    mkdir -p "$local_dir"
    # Unpacked next to where it goes, so putting it in place is a rename, not a copy.
    work=$(mktemp -d "$local_dir/.slide-install.XXXXXX")
    trap 'rm -rf "$work"' EXIT INT TERM

    if [ -n "${ARKE_BUNDLE_PATH:-}" ]; then
        tarball=$ARKE_BUNDLE_PATH
        [ -f "$tarball" ] || fail "$tarball not found"
    else
        tarball="$work/slide.tar.gz"
        download_release
    fi

    mkdir "$work/unpacked"
    tar -xzf "$tarball" -C "$work/unpacked"
    [ -x "$work/unpacked/slide.app/bin/slide" ] || fail "$tarball has no slide.app/bin/slide"

    # The new copy goes in by two renames; the old one (Arke may be running from it) goes after.
    if [ -e "$app" ]; then
        mv "$app" "$work/previous"
    fi
    if ! mv "$work/unpacked/slide.app" "$app"; then
        [ -e "$work/previous" ] && mv "$work/previous" "$app"
        fail "could not put Slide in $app"
    fi

    mkdir -p "$bin_dir"
    ln -sfn "$app/bin/slide" "$bin_dir/slide"
    install_menu_entry

    if version=$("$app/bin/slide" --version 2>/dev/null); then
        echo "Installed Slide ${version#slide } in $app"
    else
        echo "Installed Slide in $app, but it doesn't start here yet: it needs libraries every" >&2
        echo "desktop has (xcb, xkbcommon, xkbcommon-x11; see" >&2
        echo "https://github.com/$repo/blob/main/packaging/linux/README.md)." >&2
    fi
    case ":${PATH:-}:" in
        *":$bin_dir:"*) echo "Start it from the application menu, or run: slide" ;;
        *)
            echo "Start it from the application menu, or run: $bin_dir/slide"
            echo "($bin_dir isn't on your PATH; add it there to run plain \`slide\`.)"
            ;;
    esac
}

fail() {
    echo "install.sh: $*" >&2
    exit 1
}

# Downloads the tarball for this machine and checks it against its published SHA-256.
download_release() {
    if [ -n "${ARKE_VERSION:-}" ]; then
        version=${ARKE_VERSION#v}
    else
        version=$(newest_linux_release) || fail "found no release with Linux files for $arch"
    fi
    url="https://github.com/$repo/releases/download/v$version/slide-$version-linux-$arch.tar.gz"
    echo "Downloading $url"
    fetch "$url" "$tarball"
    fetch "$url.sha256" "$work/slide.tar.gz.sha256"
    expected=$(cut -d ' ' -f 1 <"$work/slide.tar.gz.sha256")
    [ "$expected" = "$(sha256_of "$tarball")" ] || fail "the download doesn't match its SHA-256 (try again)"
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        fail "no sha256sum or shasum to check the download with"
    fi
}

# The newest stable release with this machine's tarball, or the newest RC with it while no stable
# release has one: until Linux leaves preview, stable releases are for Windows alone
# (packaging/linux/README.md). The API lists the releases newest first, on one line.
newest_linux_release() {
    fetch "https://api.github.com/repos/$repo/releases?per_page=100" "$work/releases.json"
    found=$(tr ',' '\n' <"$work/releases.json" |
        sed -n "s|.*/releases/download/v\([^/\"]*\)/slide-\1-linux-$arch\.tar\.gz\".*|\1|p")
    stable=$(printf '%s\n' "$found" | grep -v -e - | head -n 1)
    rc=$(printf '%s\n' "$found" | grep -e '-rc\.[0-9][0-9]*$' | head -n 1)
    if [ -n "$stable" ]; then
        echo "$stable"
    elif [ -n "$rc" ]; then
        echo "Linux is in preview: installing the release candidate $rc" >&2
        echo "$rc"
    else
        return 1
    fi
}

fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --proto '=https' --tlsv1.2 -o "$2" "$1" || fail "downloading $1 failed"
    elif command -v wget >/dev/null 2>&1; then
        wget -q --https-only -O "$2" "$1" || fail "downloading $1 failed"
    else
        fail "curl or wget is needed to download Slide"
    fi
}

# The menu entry Arke ships (`slide --desktop-entry`, Exec=slide) with the full path to this copy,
# since ~/.local/bin is often not on the PATH a desktop session starts programs with; the icons
# where the icon theme looks for the user's own.
install_menu_entry() {
    for icon in "$app"/share/icons/hicolor/*/apps/"$app_id".*; do
        [ -f "$icon" ] || continue
        relative=${icon#"$app/share/"}
        mkdir -p "$(dirname "$data_home/$relative")"
        cp -f "$icon" "$data_home/$relative"
    done
    mkdir -p "$data_home/applications"
    program=$(exec_word "$app/bin/slide")
    while IFS= read -r line || [ -n "$line" ]; do
        case "$line" in
            "Exec=slide" | "Exec=slide "*) printf 'Exec=%s%s\n' "$program" "${line#Exec=slide}" ;;
            *) printf '%s\n' "$line" ;;
        esac
    done <"$app/share/applications/$app_id.desktop" >"$entry.tmp"
    mv "$entry.tmp" "$entry"
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$data_home/applications" >/dev/null 2>&1 || true
    fi
    refresh_icon_cache
}

# Brings the cache of the user's icons up to date where there is one: a desktop that is running
# reads the icons from it alone, so it doesn't see the ones just copied or removed (#1704). Where
# there is none it reads the folders, and making one here would go stale with the next program's
# icons. `-t`: the user's folder has no index.theme of its own.
refresh_icon_cache() {
    if [ -f "$data_home/icons/hicolor/icon-theme.cache" ] &&
        command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$data_home/icons/hicolor" >/dev/null 2>&1 || true
    fi
}

# A path as one word of an Exec line (Desktop Entry spec): quoted when it has a character the
# spec reserves, `%` doubled, and the backslashes of the quoting escaped once more for the file.
exec_word() {
    case "$1" in
        *[!A-Za-z0-9_./+@-]*)
            printf '"%s"' "$(printf '%s' "$1" | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')"
            ;;
        *) printf '%s' "$1" ;;
    esac
}

uninstall() {
    if [ -L "$bin_dir/slide" ] && [ "$(readlink "$bin_dir/slide")" = "$app/bin/slide" ]; then
        rm -f "$bin_dir/slide"
    fi
    rm -f "$entry"
    rm -f "$data_home"/icons/hicolor/*/apps/"$app_id".*
    rm -rf "$app"
    if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$data_home/applications" ]; then
        update-desktop-database "$data_home/applications" >/dev/null 2>&1 || true
    fi
    refresh_icon_cache
    echo "Removed Slide from $app (your settings in ~/.config/slide stay)"
}

main "$@"
