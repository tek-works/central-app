#!/bin/sh
# TekWorks Central - Linux installer.
#
#   curl -fsSL https://raw.githubusercontent.com/tek-works/central-app/main/scripts/install.sh | sh
#   curl -fsSL ... | sh -s -- --yes
#
# It detects the distribution and architecture, takes the release artifact that
# fits (the .deb on Debian and its relatives, else the AppImage under ~/.local),
# checks it against the release's SHA256SUMS and its minisign signature, and
# sets up a daily systemd timer that updates the same way. Running it again
# updates; --uninstall removes what it installed.
#
# Written to be piped into a shell: POSIX sh; everything happens in `main`,
# called on the last line, so a truncated download runs nothing; nothing changes
# until the download is verified; it asks before it uses administrator rights;
# and commands it runs get /dev/null as stdin.

usage() {
    cat <<'USAGE'
TekWorks Central installer for Linux

usage: install.sh [options]

  --yes, -y          do not ask (administrator commands may still ask a password)
  --dry-run, -n      say what would happen and change nothing
  --version vX.Y.Z   install that release instead of the latest
  --appimage         use the AppImage even where a .deb would fit
  --no-auto-update   do not set up the daily update
  --update           update now (the same as running the installer again)
  --uninstall        remove what this installer wrote
  --purge            with --uninstall: also delete the app's settings and data
  --help

environment, for testing and mirrors:
  TW_BASE_URL    instead of https://github.com/tek-works/central-app
                 (https, or http on 127.0.0.1 or localhost)
  TW_PUBKEY      instead of the release key (base64 of a minisign public key file)
  TW_MINISIGN    the minisign program
  TW_ROOT        a directory that stands for / when detecting the system
  TW_TESTING=1   needed to install the package with TW_PUBKEY or an http address
USAGE
}

REPOSITORY=https://github.com/tek-works/central-app
# src-tauri/updater.pub: the public half of the key releases are signed with.
PUBKEY=dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEQyNzgwNEQ1RDI2RTY1NEIKUldSTFpXN1MxUVI0MHVQTk1FWFpTdEVNSStMVFdwMnhzbmpHTGhaTVVRM1Z6TWdEeUZNS3dRQmQK

say() { printf '%s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
# One machine-readable line per decision; scripts/test-install.sh reads these.
plan() { printf 'plan: %s=%s\n' "$1" "$2"; }
have() { command -v "$1" >/dev/null 2>&1; }

# The part that downloads, verifies and updates. It is saved next to the install
# and run by the timer, so installing and updating are the same code.
write_core() {
    core_text >"$1"
}

core_text() {
    cat <<'CORE'
#!/bin/sh
# TekWorks Central updater, written by install.sh. Do not edit: run the
# installer again.
#
#   update.sh latest                    the newest release's version
#   update.sh fetch VERSION KIND DIR    download and verify into DIR
#   update.sh adopt VERSION FILE SHA    (as root) install a downloaded .deb
#   update.sh update                    install a newer release, if there is one
set -eu
umask 022
LC_ALL=C
export LC_ALL

die() { printf 'error: %s\n' "$*" >&2; exit 1; }
say() { printf '%s\n' "$*"; }
have() { command -v "$1" >/dev/null 2>&1; }

here=$(cd "$(dirname "$0")" && pwd)
conf=${TW_CONF:-$here/install.conf}

# A value of install.conf. The file is read, never run.
get() { sed -n "s/^$1=//p" "$conf" 2>/dev/null | head -n 1; }

base=$(get base)
pubkey=$(get pubkey)
minisign=$(get minisign)
[ -n "$base" ] || die "no release address in $conf"
case $base in
    https://*) proto='=https' ;;
    http://127.0.0.1[:/]* | http://localhost[:/]*) proto='=https,http' ;;
    *) die "the release address must be https: $base" ;;
esac

download() { # url file
    if have curl; then
        curl -fsSL --proto "$proto" --proto-redir "$proto" --retry 2 \
            --connect-timeout 20 --max-filesize 536870912 -o "$2" "$1" </dev/null
    elif have wget; then
        if [ "$proto" = '=https' ] && wget --help 2>&1 | grep -q -- --https-only; then
            wget -q --https-only -T 20 -O "$2" "$1" </dev/null
        else
            wget -q -T 20 -O "$2" "$1" </dev/null
        fi
    else
        die "neither curl nor wget is installed"
    fi
}

# X.Y.Z with an optional pre-release, nothing else: it becomes part of paths.
valid_version() {
    printf '%s\n' "$1" | grep -Eq '^[0-9]{1,6}\.[0-9]{1,6}\.[0-9]{1,6}(-[0-9A-Za-z.-]{1,32})?$'
}

# Whether $1 is newer than $2. A pre-release is older than its release.
newer() {
    awk -v a="$1" -v b="$2" 'BEGIN {
        split(a, x, "-"); split(b, y, "-")
        split(x[1], m, "."); split(y[1], n, ".")
        for (i = 1; i <= 3; i++) {
            if (m[i] + 0 > n[i] + 0) exit 0
            if (m[i] + 0 < n[i] + 0) exit 1
        }
        if (index(a, "-") == 0 && index(b, "-") > 0) exit 0
        exit 1
    }'
}

latest() {
    url=$base/releases/latest
    if have curl; then
        found=$(curl -fsSL --proto "$proto" --proto-redir "$proto" --connect-timeout 20 \
            -o /dev/null -w '%{url_effective}' "$url" </dev/null) || die "could not reach $url"
    elif have wget; then
        found=$(wget -S --max-redirect=5 -T 20 -O /dev/null "$url" 2>&1 </dev/null |
            sed -n 's/^ *Location: *\([^ ]*\).*/\1/p' | tail -n 1) || die "could not reach $url"
    else
        die "neither curl nor wget is installed"
    fi
    case $found in
        */releases/tag/v*) found=${found##*/releases/tag/v} ;;
        *) die "there is no published release at $url" ;;
    esac
    valid_version "$found" || die "unexpected release name: $found"
    printf '%s\n' "$found"
}

asset_name() { # version kind
    machine=${TW_MACHINE:-$(uname -m)}
    case $machine in
        x86_64 | amd64) appimage=amd64 deb=amd64 ;;
        aarch64 | arm64) appimage=aarch64 deb=arm64 ;;
        *) die "TekWorks Central is not built for $machine" ;;
    esac
    case $2 in
        appimage) printf 'TekWorks-Central_%s_%s.AppImage\n' "$1" "$appimage" ;;
        deb) printf 'TekWorks-Central_%s_%s.deb\n' "$1" "$deb" ;;
        *) die "unknown kind $2" ;;
    esac
}

# The signature must verify, and its signed comment must name this app's bundle
# of this kind at this version: the same key signs other programs.
check_signature() { # file sig version kind
    work=$(dirname "$1")
    base64 -d <"$2" >"$work/signature" 2>/dev/null || die "the signature file is not valid"
    printf '%s' "$pubkey" | base64 -d >"$work/release.pub" 2>/dev/null || die "the release key is not valid"
    said=$("$minisign" -V -p "$work/release.pub" -x "$work/signature" -m "$1" 2>&1 </dev/null) ||
        die "the signature does not verify against the TekWorks release key"
    rm -f "$work/signature" "$work/release.pub"
    comment=$(printf '%s\n' "$said" | sed -n 's/^Trusted comment: //p' | head -n 1)
    tab=$(printf '\t')
    file=$(printf '%s\n' "$comment" | tr "$tab" '\n' | sed -n 's/^file://p' | head -n 1 | tr ' ' '-')
    signed=$(printf '%s\n' "$comment" | tr "$tab" '\n' | sed -n 's/^version://p' | head -n 1)
    case $4 in
        appimage) ending=.AppImage ;;
        *) ending=.deb ;;
    esac
    case $file in
        TekWorks-Central_"$3"_*"$ending") ;;
        *) die "the signature is for something else ($file)" ;;
    esac
    [ "$signed" = "$3" ] || die "the signature is for version $signed, not $3"
}

# Prints "SHA-256 path" of the verified file. REQUIRE_SIGNATURE=1: refuse without minisign.
fetch() { # version kind dir
    valid_version "$1" || die "not a version: $1"
    asset=$(asset_name "$1" "$2")
    from=$base/releases/download/v$1
    download "$from/SHA256SUMS" "$3/SHA256SUMS" || die "release v$1 has no SHA256SUMS"
    want=$(awk -v a="$asset" '$2 == a || $2 == "*" a { print $1 }' "$3/SHA256SUMS" | head -n 1)
    [ -n "$want" ] || die "release v$1 has no $asset (the installer needs 0.2.0 or newer, built for this computer)"
    download "$from/$asset" "$3/$asset" || die "could not download $asset"
    got=$(sha256sum "$3/$asset" | cut -d' ' -f1)
    [ "$got" = "$want" ] || die "checksum mismatch for $asset. Nothing was installed."
    if [ -n "$minisign" ] && [ -x "$minisign" ]; then
        download "$from/$asset.sig" "$3/$asset.sig" || die "release v$1 has no signature for $asset"
        check_signature "$3/$asset" "$3/$asset.sig" "$1" "$2"
        say "Signature and checksum verified." >&2
    elif [ "${REQUIRE_SIGNATURE:-0}" = 1 ]; then
        die "minisign is needed to verify an update"
    else
        say "Checksum verified. The signature was NOT checked: minisign is not installed." >&2
    fi
    printf '%s %s\n' "$got" "$3/$asset"
}

# The version installed now, as far as can be told.
installed_version() {
    version=$(get version)
    if [ "$(get kind)" = deb ]; then
        found=$(dpkg-query -W -f='${Version}' "$(get package)" 2>/dev/null) && version=$found
    else
        # The app can also replace its own AppImage; it notes what it last ran.
        memory=$(get memory)
        ran=$(sed -n 's/.*"last_version":"\([0-9A-Za-z.-]*\)".*/\1/p' "$memory" 2>/dev/null | head -n 1)
        if [ -n "$ran" ] && valid_version "$ran" && newer "$ran" "$version"; then
            version=$ran
        fi
    fi
    printf '%s\n' "$version"
}

set_version() {
    sed "s/^version=.*/version=$1/" "$conf" >"$conf.new" && mv -f "$conf.new" "$conf"
}

update() {
    kind=$(get kind)
    current=$(installed_version)
    valid_version "$current" || die "cannot tell which version is installed"
    wanted=$(latest)
    # Never a downgrade, whatever the address answers.
    if ! newer "$wanted" "$current"; then
        say "TekWorks Central $current is up to date."
        return 0
    fi
    work=$(mktemp -d "${TMPDIR:-/tmp}/tekworks-update.XXXXXXXX")
    trap 'rm -rf "$work"' EXIT
    trap 'exit 1' HUP INT TERM
    REQUIRE_SIGNATURE=1
    fetched=$(fetch "$wanted" "$kind" "$work") || exit 1
    file=${fetched#* }
    case $kind in
        appimage)
            target=$(get path)
            [ -f "$target" ] || die "$target is gone; run the installer again"
            cp "$file" "$target.new"
            chmod 755 "$target.new"
            # A running copy keeps the old file until it is restarted.
            mv -f "$target.new" "$target"
            ;;
        deb)
            [ "$(id -u)" = 0 ] || die "updating the package needs root"
            chmod 755 "$work"
            apt-get install -y --no-install-recommends "$file" </dev/null
            ;;
        *) die "unknown kind of install" ;;
    esac
    set_version "$wanted"
    say "Updated TekWorks Central $current to $wanted."
}

# Install a .deb somebody else downloaded. Their folder is not trusted: the file
# is copied to one of root's own and checked there.
adopt() { # version file sha
    valid_version "$1" || die "not a version: $1"
    [ "$(get kind)" = deb ] || die "only a package install is adopted"
    work=$(mktemp -d "${TMPDIR:-/tmp}/tekworks-adopt.XXXXXXXX")
    trap 'rm -rf "$work"' EXIT
    trap 'exit 1' HUP INT TERM
    copy=$work/$(asset_name "$1" deb)
    cp "$2" "$copy"
    got=$(sha256sum "$copy" | cut -d' ' -f1)
    [ "$got" = "$3" ] || die "the package changed after it was checked. Nothing was installed."
    if [ -n "$minisign" ] && [ -x "$minisign" ]; then
        cp "$2.sig" "$work/sig"
        check_signature "$copy" "$work/sig" "$1" deb
    fi
    chmod 755 "$work"
    chmod 644 "$copy"
    apt-get install -y "$copy" </dev/null
}

case ${1:-} in
    adopt) adopt "$2" "$3" "$4" ;;
    latest) latest ;;
    fetch) fetch "$2" "$3" "$4" ;;
    update) update ;;
    *) die "usage: update.sh latest | fetch VERSION KIND DIR | adopt VERSION FILE SHA | update" ;;
esac
CORE
}

# ------------------------------------------------------------------ Detection

os_field() {
    [ -r "$root/etc/os-release" ] || return 0
    sed -n "s/^$1=//p" "$root/etc/os-release" | head -n 1 | tr -d "\"'"
}

detect() {
    [ "$(uname -s)" = Linux ] || die "this installer is for Linux; see the releases page for other systems"
    machine=${TW_MACHINE:-$(uname -m)}
    case $machine in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) die "TekWorks Central is not built for $machine" ;;
    esac
    distro=$(os_field ID)
    like=$(os_field ID_LIKE)
    case " $distro $like " in
        *' debian '* | *' ubuntu '*) family=debian ;;
        *' fedora '* | *' rhel '* | *' centos '*) family=fedora ;;
        *' arch '*) family=arch ;;
        *' suse '* | *' opensuse '*) family=suse ;;
        *' nixos '*) family=nixos ;;
        *' alpine '*) die "this system uses musl; TekWorks Central is built for glibc" ;;
        *) family=other ;;
    esac
    immutable=no
    if [ -e "$root/run/ostree-booted" ] || [ "$distro" = steamos ] || [ "$family" = nixos ]; then
        immutable=yes
    fi
    kind=appimage
    if [ "$family" = debian ] && [ "$immutable" = no ] && [ "$force_appimage" = 0 ] &&
        have apt-get && have dpkg-deb; then
        kind=deb
    fi
    escalate=none
    if [ "$(id -u)" = 0 ]; then
        escalate=root
    else
        for tool in sudo doas pkexec; do
            if have "$tool"; then
                escalate=$tool
                break
            fi
        done
    fi
    if [ "$kind" = deb ] && [ "$escalate" = none ]; then
        warn "no way to get administrator rights; installing the AppImage for you alone"
        kind=appimage
    fi
    systemd_user=no
    if have systemctl && systemctl --user show-environment >/dev/null 2>&1 </dev/null; then
        systemd_user=yes
    fi
    systemd_system=no
    [ -d "$root/run/systemd/system" ] && have systemctl && systemd_system=yes
    fuse=no
    if [ -e "$root/dev/fuse" ]; then
        for dir in /lib /lib64 /usr/lib /usr/lib64 /lib/"$machine"-linux-gnu /usr/lib/"$machine"-linux-gnu; do
            [ -e "$root$dir/libfuse.so.2" ] && fuse=yes
        done
    fi
}

# ------------------------------------------------------------------ Asking

confirm() {
    [ "$yes" = 1 ] && return 0
    ( : </dev/tty ) 2>/dev/null || return 1
    printf '%s [y/N] ' "$1" >/dev/tty
    answer=
    read -r answer </dev/tty || return 1
    case $answer in y | Y | yes | Yes | YES) return 0 ;; *) return 1 ;; esac
}

# Run as root, after the person has seen and accepted the command.
as_root() {
    case $escalate in
        root) "$@" </dev/null ;;
        sudo | doas | pkexec) "$escalate" "$@" </dev/null ;;
        *) return 1 ;;
    esac
}

find_minisign() {
    if [ -n "${TW_MINISIGN:-}" ]; then
        minisign=$TW_MINISIGN
    else
        minisign=$(command -v minisign 2>/dev/null || true)
    fi
}

offer_minisign() {
    [ -z "$minisign" ] || return 0
    case $family in
        debian) set -- apt-get install -y minisign ;;
        fedora) set -- dnf install -y minisign ;;
        arch) set -- pacman -S --needed --noconfirm minisign ;;
        suse) set -- zypper --non-interactive install minisign ;;
        *) set -- ;;
    esac
    say "minisign is not installed. It verifies the signature of what is downloaded,"
    say "and automatic updates are only set up with it."
    if [ $# -gt 0 ] && [ "$escalate" != none ] && [ "$immutable" = no ]; then
        if confirm "Install it now ($escalate $*)?"; then
            as_root "$@" || warn "could not install minisign"
            find_minisign
        fi
    fi
}

# ------------------------------------------------------------------ Layout

layout() {
    [ -n "${HOME:-}" ] || die "HOME is not set"
    data_home=${XDG_DATA_HOME:-$HOME/.local/share}
    config_home=${XDG_CONFIG_HOME:-$HOME/.config}
    app_dir=$data_home/tekworks-central
    app=$app_dir/TekWorks-Central.AppImage
    bin=$HOME/.local/bin/tekworks-central
    desktop=$data_home/applications/tekworks-central.desktop
    icon=$data_home/icons/hicolor/128x128/apps/tekworks-central.png
    units=$config_home/systemd/user
    # The deb's updater is root's: nothing of it may be the user's to change.
    system_dir=${TW_SYSTEM_DIR:-/usr/local/lib/tekworks-central}
    system_units=${TW_SYSTEM_UNITS:-/etc/systemd/system}
    memory=$data_home/net.tekworks.desktop/update.json
}

conf_text() { # kind version package
    printf 'kind=%s\n' "$1"
    printf 'version=%s\n' "$2"
    printf 'package=%s\n' "$3"
    printf 'base=%s\n' "$base"
    printf 'pubkey=%s\n' "$pubkey"
    printf 'minisign=%s\n' "$minisign"
    if [ "$1" = appimage ]; then
        printf 'path=%s\n' "$app"
        printf 'memory=%s\n' "$memory"
    fi
}

# A quoted argument of a desktop entry's Exec key.
exec_quote() {
    printf '"%s"' "$(printf '%s' "$1" | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')"
}

# The same for a systemd unit's ExecStart=.
unit_quote() {
    printf '"%s"' "$(printf '%s' "$1" | sed -e 's/[\\"]/\\&/g' -e 's/%/%%/g' -e 's/\$/$$/g')"
}

service_text() { # script
    cat <<UNIT
[Unit]
Description=Update TekWorks Central
Wants=network-online.target
After=network-online.target

[Service]
Type=oneshot
ExecStart=/bin/sh $(unit_quote "$1") update
UNIT
}

timer_text() {
    cat <<'UNIT'
[Unit]
Description=Look for a new TekWorks Central daily

[Timer]
OnStartupSec=10min
OnUnitActiveSec=1d
RandomizedDelaySec=1h
Persistent=true

[Install]
WantedBy=timers.target
UNIT
}

# ------------------------------------------------------------------ AppImage

install_icon() {
    (
        cd "$tmp" || exit 1
        "$app" --appimage-extract 'usr/share/icons/hicolor/128x128/apps/*.png' >/dev/null 2>&1 </dev/null
    ) || return 0
    for found in "$tmp"/squashfs-root/usr/share/icons/hicolor/128x128/apps/*.png; do
        [ -f "$found" ] || continue
        mkdir -p "$(dirname "$icon")"
        cp "$found" "$icon"
        chmod 644 "$icon"
        break
    done
}

install_appimage() { # file version
    mkdir -p "$app_dir" "$(dirname "$bin")" "$(dirname "$desktop")"
    cp "$1" "$app.new"
    chmod 755 "$app.new"
    mv -f "$app.new" "$app"
    ln -sfn "$app" "$bin"
    run=$(exec_quote "$app")
    if [ "$fuse" = no ]; then
        warn "FUSE 2 (libfuse.so.2) is missing; the app will unpack itself at each start."
        run="env APPIMAGE_EXTRACT_AND_RUN=1 $run"
    fi
    install_icon
    cat >"$desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=TekWorks Central
Comment=Network and security tools
Exec=$run %u
Icon=tekworks-central
Categories=Network;
MimeType=x-scheme-handler/tekworks;
Terminal=false
ENTRY
    write_core "$app_dir/update.sh"
    chmod 755 "$app_dir/update.sh"
    conf_text appimage "$2" "" >"$app_dir/install.conf"
    have update-desktop-database &&
        update-desktop-database "$(dirname "$desktop")" >/dev/null 2>&1 </dev/null
    say "Installed $app"
    case ":${PATH:-}:" in
        *":$HOME/.local/bin:"*) ;;
        *) say "Note: $HOME/.local/bin is not on your PATH; start the app from your launcher." ;;
    esac
    [ "$family" = nixos ] && warn "on NixOS, start it with appimage-run or enable programs.appimage"

    if [ "$auto_update" = 0 ]; then
        remove_user_timer
        say "Automatic updating is off, as asked."
    elif [ -z "$minisign" ]; then
        say "Automatic updating is NOT set up: install minisign and run this again."
    elif [ "$systemd_user" = no ]; then
        say "Automatic updating is NOT set up: there is no systemd user session."
        say "Update with: sh $app_dir/update.sh update"
    else
        mkdir -p "$units"
        service_text "$app_dir/update.sh" >"$units/tekworks-central-update.service"
        timer_text >"$units/tekworks-central-update.timer"
        systemctl --user daemon-reload </dev/null &&
            systemctl --user enable --now tekworks-central-update.timer </dev/null ||
            warn "could not enable the update timer"
        say "It updates itself daily (systemctl --user status tekworks-central-update.timer)."
    fi
}

remove_user_timer() {
    [ -e "$units/tekworks-central-update.timer" ] || return 0
    [ "$systemd_user" = yes ] &&
        systemctl --user disable --now tekworks-central-update.timer >/dev/null 2>&1 </dev/null
    rm -f "$units/tekworks-central-update.timer" "$units/tekworks-central-update.service"
    [ "$systemd_user" = yes ] && systemctl --user daemon-reload >/dev/null 2>&1 </dev/null
    return 0
}

# ------------------------------------------------------------------ Debian

# Everything done as root, in one command: one question, one password. What root
# keeps (the updater, its settings, the units) is passed as arguments, never
# through files the user could swap meanwhile.
ROOT_INSTALL='set -eu
umask 022
dir=$1 units=$2 updater=$3 conf=$4 version=$5 file=$6 sha=$7 timer=$8 service=$9
shift 9
had=0
[ -f "$dir/install.conf" ] && had=1
mkdir -p "$dir"
chmod 755 "$dir"
rm -f "$dir/update.sh" "$dir/install.conf"
printf "%s\n" "$updater" >"$dir/update.sh"
printf "%s\n" "$conf" >"$dir/install.conf"
chmod 755 "$dir/update.sh"
chmod 644 "$dir/install.conf"
if ! sh "$dir/update.sh" adopt "$version" "$file" "$sha"; then
    # A first install that failed leaves nothing of the updater behind.
    if [ "$had" = 0 ]; then
        rm -f "$dir/update.sh" "$dir/install.conf"
        rmdir "$dir" || true
    fi
    exit 1
fi
if [ "$timer" = 1 ]; then
    printf "%s\n" "$service" >"$units/tekworks-central-update.service"
    printf "%s\n" "$1" >"$units/tekworks-central-update.timer"
    systemctl daemon-reload
    systemctl enable --now tekworks-central-update.timer
elif [ -e "$units/tekworks-central-update.timer" ]; then
    systemctl disable --now tekworks-central-update.timer || true
    rm -f "$units/tekworks-central-update.timer" "$units/tekworks-central-update.service"
    systemctl daemon-reload || true
fi'

# Root runs minisign later, so it must be one only root can change.
system_program() { # path
    resolved=$(readlink -f "$1") || return 1
    case $resolved in /usr/* | /bin/* | /nix/store/*) ;; *) return 1 ;; esac
    [ "$(stat -c %u "$resolved")" = 0 ] && [ -z "$(find "$resolved" -perm -020 -o -perm -002)" ]
}

install_deb() { # file version sha
    package=$(dpkg-deb -f "$1" Package </dev/null) || die "the package is not readable"
    case $package in
        '' | -* | *[!a-z0-9.+-]*) die "unexpected package name: $package" ;;
    esac

    # What root keeps must not come from variables meant for tests.
    if [ "${TW_TESTING:-}" != 1 ]; then
        [ -z "${TW_PUBKEY:-}${TW_SYSTEM_DIR:-}${TW_SYSTEM_UNITS:-}" ] ||
            die "TW_PUBKEY, TW_SYSTEM_DIR and TW_SYSTEM_UNITS are for tests; the package is not installed with them"
        case $base in
            https://*) ;;
            *) die "the package is only installed from an https address" ;;
        esac
        if [ -n "$minisign" ] && ! system_program "$minisign"; then
            warn "$minisign is not a system program; it will not be used as root."
            minisign=
        fi
    fi
    if [ "$auto_update" = 0 ]; then
        timer=0
        say "Automatic updating is off, as asked."
    elif [ -z "$minisign" ]; then
        timer=0
        say "Automatic updating is NOT set up: install minisign and run this again."
    elif [ "$systemd_system" = no ]; then
        timer=0
        say "Automatic updating is NOT set up: systemd is not running."
    else
        say "Automatic updating adds a daily root timer that installs newer signed releases."
        if confirm "Set it up?"; then timer=1; else timer=0; fi
    fi

    say "Administrator rights are needed to install the package $package with apt-get"
    say "and to keep its updater in $system_dir."
    confirm "Install it?" || die "not installed; --appimage installs for you alone"
    updater=$(core_text)
    chmod 755 "$tmp" "$tmp/get"
    as_root sh -c "$ROOT_INSTALL" tekworks-install \
        "$system_dir" "$system_units" "$updater" "$(conf_text deb "$2" "$package")" \
        "$2" "$1" "$3" "$timer" "$(service_text "$system_dir/update.sh")" "$(timer_text)" ||
        die "the package was not installed"
    say "Installed the package $package $2."
    [ "$timer" = 1 ] &&
        say "It updates itself daily (systemctl status tekworks-central-update.timer)."
    return 0
}

# ------------------------------------------------------------------ Uninstall

# Login items of tools that ran in the background; they point into app data.
remove_engine_logins() {
    for unit in "$units"/tekworks-engine-*.service; do
        [ -f "$unit" ] || continue
        name=${unit##*/}
        [ "$systemd_user" = yes ] &&
            systemctl --user disable --now "$name" >/dev/null 2>&1 </dev/null
        rm -f "$unit"
        say "Removed the background item $name"
    done
}

uninstall() {
    found=0
    if [ -f "$system_dir/install.conf" ]; then
        found=1
        package=$(sed -n 's/^package=//p' "$system_dir/install.conf" | head -n 1)
        case $package in
            '' | -* | *[!a-z0-9.+-]*) die "unexpected package name in $system_dir/install.conf" ;;
        esac
        say "Administrator rights are needed to remove the package $package and its updater."
        confirm "Remove them?" || die "nothing was removed"
        if [ -e "$system_units/tekworks-central-update.timer" ]; then
            as_root systemctl disable --now tekworks-central-update.timer || true
            as_root rm -f "$system_units/tekworks-central-update.timer" \
                "$system_units/tekworks-central-update.service"
            as_root systemctl daemon-reload || true
        fi
        as_root apt-get remove -y "$package" || die "apt-get could not remove $package"
        as_root rm -f "$system_dir/update.sh" "$system_dir/install.conf"
        as_root rmdir "$system_dir" || true
    fi
    if [ -f "$app_dir/install.conf" ]; then
        found=1
        remove_user_timer
        [ -L "$bin" ] && [ "$(readlink "$bin")" = "$app" ] && rm -f "$bin"
        rm -f "$desktop" "$icon" "$app" "$app_dir/update.sh" "$app_dir/install.conf"
        rmdir "$app_dir" 2>/dev/null || true
        say "Removed $app"
    fi
    [ "$found" = 1 ] || die "this installer has not installed TekWorks Central here"
    remove_engine_logins
    # systemd forgets the units whose files are gone.
    [ "$systemd_user" = yes ] && systemctl --user daemon-reload >/dev/null 2>&1 </dev/null
    if [ "$purge" = 1 ]; then
        rm -rf "$data_home/net.tekworks.desktop" "$config_home/net.tekworks.desktop" \
            "${XDG_CACHE_HOME:-$HOME/.cache}/net.tekworks.desktop"
        say "Deleted the app's settings and data. A sign-in kept in your keyring stays there."
    else
        say "Your settings and data are kept (--uninstall --purge deletes them)."
    fi
    if [ -d "$root/usr/local/lib/tekworks/engines" ]; then
        say "A tool's capture setup is still in /usr/local/lib/tekworks/engines;"
        say "remove it with: sudo rm -r /usr/local/lib/tekworks"
    fi
}

# ------------------------------------------------------------------ Main

cleanup() {
    [ -z "${tmp:-}" ] || rm -rf "$tmp"
}

main() {
    set -u
    umask 022
    mode=install yes=0 dry=0 purge=0 force_appimage=0 auto_update=1 version=
    root=${TW_ROOT:-}
    base=${TW_BASE_URL:-$REPOSITORY}
    pubkey=${TW_PUBKEY:-$PUBKEY}
    tmp=
    while [ $# -gt 0 ]; do
        case $1 in
            --yes | -y) yes=1 ;;
            --dry-run | -n) dry=1 ;;
            --version)
                [ $# -ge 2 ] || die "--version needs vX.Y.Z"
                version=${2#v}
                shift
                ;;
            --version=*)
                version=${1#--version=}
                version=${version#v}
                ;;
            --appimage) force_appimage=1 ;;
            --no-auto-update) auto_update=0 ;;
            --update) mode=install ;;
            --uninstall) mode=uninstall ;;
            --purge) purge=1 ;;
            --help | -h)
                usage
                return 0
                ;;
            *) die "unknown option $1 (--help)" ;;
        esac
        shift
    done
    case $base in
        https://* | http://127.0.0.1[:/]* | http://localhost[:/]*) ;;
        *) die "TW_BASE_URL must be https (or http on this computer)" ;;
    esac
    case $base$pubkey in
        *'
'*) die "TW_BASE_URL and TW_PUBKEY are single lines" ;;
    esac

    detect
    layout
    find_minisign

    if [ "$mode" = uninstall ]; then
        [ "$dry" = 1 ] && { plan mode uninstall; return 0; }
        uninstall
        return 0
    fi

    # A package this installer put there is updated as a package.
    [ -f "$system_dir/install.conf" ] && [ "$force_appimage" = 0 ] && kind=deb

    plan mode install
    plan arch "$arch"
    plan distro "${distro:-unknown}"
    plan family "$family"
    plan immutable "$immutable"
    plan kind "$kind"
    plan escalate "$escalate"
    plan fuse "$fuse"
    plan minisign "${minisign:-none}"
    have sha256sum || die "sha256sum is not installed"
    have curl || have wget || die "curl or wget is needed"

    trap cleanup EXIT
    trap 'exit 1' HUP INT TERM
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/tekworks-install.XXXXXXXX") || die "no temporary folder"

    write_core "$tmp/core.sh"
    conf_text "$kind" 0.0.0 "" >"$tmp/install.conf"
    if [ -z "$version" ]; then
        version=$(sh "$tmp/core.sh" latest) || exit 1
    fi
    plan version "$version"
    if [ "$dry" = 1 ]; then
        say "Nothing was changed."
        return 0
    fi

    offer_minisign
    conf_text "$kind" 0.0.0 "" >"$tmp/install.conf"

    # Never put an older release over a newer one without being asked to.
    old_conf=$app_dir/install.conf
    [ "$kind" = deb ] && old_conf=$system_dir/install.conf
    if [ -f "$old_conf" ]; then
        old=$(sed -n 's/^version=//p' "$old_conf" | head -n 1)
        say "Installed before: $old. Release to install: $version."
        if [ "$old" != "$version" ] && ! is_newer "$version" "$old"; then
            confirm "That is older than what is installed. Go back to $version?" ||
                die "nothing was changed"
        fi
    fi

    say "Downloading TekWorks Central $version..."
    mkdir "$tmp/get"
    fetched=$(sh "$tmp/core.sh" fetch "$version" "$kind" "$tmp/get") || exit 1
    sha=${fetched%% *}
    file=${fetched#* }
    case $kind in
        deb) install_deb "$file" "$version" "$sha" ;;
        *) install_appimage "$file" "$version" ;;
    esac
    say "Done."
}

is_newer() {
    awk -v a="$1" -v b="$2" 'BEGIN {
        split(a, x, "-"); split(b, y, "-")
        split(x[1], m, "."); split(y[1], n, ".")
        for (i = 1; i <= 3; i++) {
            if (m[i] + 0 > n[i] + 0) exit 0
            if (m[i] + 0 < n[i] + 0) exit 1
        }
        exit !(index(a, "-") == 0 && index(b, "-") > 0)
    }'
}

main "$@"
