#!/bin/sh
# Tests scripts/install.sh in a temporary HOME against a release server on this
# computer. Nothing is installed on the system: root, apt and systemd are
# stand-ins that record what they were asked.
#
#   scripts/test-install.sh            needs python3, curl, `npm ci` and minisign
#   TW_MINISIGN=/path/to/minisign scripts/test-install.sh
#   SH='busybox sh' scripts/test-install.sh
set -eu

repo=$(cd "$(dirname "$0")/.." && pwd)
run_sh=${SH:-sh}
minisign=${TW_MINISIGN:-$(command -v minisign || true)}
[ -x "$minisign" ] || { echo "minisign is needed (set TW_MINISIGN)" >&2; exit 1; }
work=$(mktemp -d "${TMPDIR:-/tmp}/tw-install-test.XXXXXXXX")
server=
cleanup() {
    [ -z "$server" ] || kill "$server" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

fail() {
    echo "FAIL: $*" >&2
    [ ! -f "$work/out" ] || cat "$work/out" >&2
    exit 1
}
check() { "$@" || fail "$*"; }
said() { grep -q -- "$1" "$work/out" || fail "output lacks: $1"; }

# A throwaway key, never the release key.
tauri="node $repo/node_modules/@tauri-apps/cli/tauri.js"
$tauri signer generate --ci -p '' -w "$work/key" >/dev/null
pubkey=$(cat "$work/key.pub")

releases=$work/www/releases/download

release() { # version
    dir=$releases/v$1
    mkdir -p "$dir" "$work/sign"
    for pair in "amd64.AppImage" "amd64.deb"; do
        built="TekWorks Central_$1_$pair"
        served="TekWorks-Central_$1_$pair"
        printf '#!/bin/sh\n# %s %s\n' "$pair" "$1" >"$work/sign/$built"
        TAURI_SIGNING_PRIVATE_KEY_PATH="$work/key" TAURI_SIGNING_PRIVATE_KEY_PASSWORD='' \
            $tauri signer sign --app-version "$1" "$work/sign/$built" >/dev/null
        cp "$work/sign/$built" "$dir/$served"
        cp "$work/sign/$built.sig" "$dir/$served.sig"
    done
    (cd "$dir" && sha256sum TekWorks* >SHA256SUMS)
    printf '%s' "$1" >"$work/www/latest"
}

cat >"$work/server.py" <<'PY'
import http.server, os, sys
root = sys.argv[1]
class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=root, **k)
    def log_message(self, *a):
        pass
    def do_HEAD(self):
        self.do_GET(head=True)
    def do_GET(self, head=False):
        if self.path == "/releases/latest":
            self.send_response(302)
            self.send_header("location", "/releases/tag/v" + open(os.path.join(root, "latest")).read())
            self.end_headers()
        elif self.path.startswith("/releases/tag/"):
            self.send_response(200)
            self.send_header("content-length", "0")
            self.end_headers()
        elif head:
            super().do_HEAD()
        else:
            super().do_GET()
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
print(server.server_address[1], flush=True)
server.serve_forever()
PY
mkdir -p "$work/www"
python3 -I "$work/server.py" "$work/www" >"$work/port" &
server=$!
i=0
while [ ! -s "$work/port" ]; do
    i=$((i + 1))
    [ "$i" -lt 100 ] || fail "no server"
    sleep 0.1
done
base="http://127.0.0.1:$(cat "$work/port")"

# Stand-ins. Each records its call.
bin=$work/bin
mkdir -p "$bin" "$work/debian/etc" "$work/debian/run/systemd/system" "$work/fedora/etc"
printf 'ID=ubuntu\nID_LIKE=debian\n' >"$work/debian/etc/os-release"
printf 'ID=fedora\n' >"$work/fedora/etc/os-release"
stub() {
    printf '#!/bin/sh\n%s\n' "$2" >"$bin/$1"
    chmod 755 "$bin/$1"
}
log=$work/calls
stub systemctl "echo \"systemctl \$*\" >>'$log'"
stub sudo "echo sudo >>'$log'; exec \"\$@\""
stub apt-get "echo \"apt-get \$*\" >>'$log'"
stub dpkg-deb 'echo tek-works-central'
stub dpkg-query "cat '$work/dpkg-version'"
stub update-desktop-database ':'

run() { # os args...
    os=$1
    shift
    : >"$log"
    env -i PATH="$bin:/usr/bin:/bin" HOME="$work/home" TMPDIR="$work" \
        TW_ROOT="$work/$os" TW_BASE_URL="$base" TW_PUBKEY="$pubkey" \
        TW_MINISIGN="$minisign" TW_MACHINE="${machine:-x86_64}" \
        TW_SYSTEM_DIR="$work/system" TW_SYSTEM_UNITS="$work/system-units" \
        TW_TESTING="${testing-1}" \
        $run_sh "$repo/scripts/install.sh" "$@" >"$work/out" 2>&1
}
home=$work/home
app=$home/.local/share/tekworks-central/TekWorks-Central.AppImage
mkdir -p "$home" "$work/system-units"

release 0.3.0

# --- dry run changes nothing
check run fedora --dry-run
said 'plan: kind=appimage'
said 'plan: version=0.3.0'
check test ! -e "$app"
check run debian --dry-run
said 'plan: kind=deb'

# --- AppImage install, with its timer
check run fedora --yes
said 'Signature and checksum verified'
check cmp -s "$app" "$releases/v0.3.0/TekWorks-Central_0.3.0_amd64.AppImage"
check test -x "$app"
check test "$(readlink "$home/.local/bin/tekworks-central")" = "$app"
check grep -q 'x-scheme-handler/tekworks' "$home/.local/share/applications/tekworks-central.desktop"
check test -f "$home/.config/systemd/user/tekworks-central-update.timer"
check grep -q 'enable --now tekworks-central-update.timer' "$log"

update() {
    env -i PATH="$bin:/usr/bin:/bin" HOME="$home" TMPDIR="$work" TW_MACHINE=x86_64 \
        $run_sh "$home/.local/share/tekworks-central/update.sh" update >"$work/out" 2>&1
}

# --- the timer's command: nothing newer, then an update
check update
said 'is up to date'
release 0.4.0
check update
said 'Updated TekWorks Central 0.3.0 to 0.4.0'
check cmp -s "$app" "$releases/v0.4.0/TekWorks-Central_0.4.0_amd64.AppImage"
check grep -q '^version=0.4.0' "$home/.local/share/tekworks-central/install.conf"

# --- never a downgrade: the server offers less, or the app updated itself
printf '0.3.0' >"$work/www/latest"
check update
said 'is up to date'
mkdir -p "$home/.local/share/net.tekworks.desktop"
printf '{"last_version":"0.9.0","dismissed":null}' >"$home/.local/share/net.tekworks.desktop/update.json"
release 0.5.0
check update
said '0.9.0 is up to date'
rm "$home/.local/share/net.tekworks.desktop/update.json"

# --- tampering: wrong checksum, wrong key, a signature for something else
before=$(sha256sum "$app")
five=$releases/v0.5.0
name=TekWorks-Central_0.5.0_amd64.AppImage
cp -r "$five" "$work/good"
echo evil >>"$five/$name"
update && fail "accepted a wrong checksum"
said 'checksum mismatch'
(cd "$five" && sha256sum TekWorks* >SHA256SUMS)
update && fail "accepted a wrong signature"
said 'does not verify'
cp "$releases/v0.4.0/TekWorks-Central_0.4.0_amd64.AppImage" "$five/$name"
cp "$releases/v0.4.0/TekWorks-Central_0.4.0_amd64.AppImage.sig" "$five/$name.sig"
(cd "$five" && sha256sum TekWorks* >SHA256SUMS)
update && fail "accepted another version's signature"
said 'signature is for'
cp "$releases/v0.5.0/TekWorks-Central_0.5.0_amd64.deb" "$five/$name"
cp "$releases/v0.5.0/TekWorks-Central_0.5.0_amd64.deb.sig" "$five/$name.sig"
(cd "$five" && sha256sum TekWorks* >SHA256SUMS)
update && fail "accepted another kind's signature"
rm "$five/$name.sig"
(cd "$five" && sha256sum TekWorks* >SHA256SUMS)
update && fail "accepted a release without a signature"
check test "$before" = "$(sha256sum "$app")"
rm -rf "$five"
mv "$work/good" "$five"

# --- uninstall keeps data, takes the timer and engine login items
mkdir -p "$home/.local/share/net.tekworks.desktop" "$home/.config/systemd/user"
: >"$home/.config/systemd/user/tekworks-engine-x.service"
check run fedora --uninstall
check test ! -e "$app"
check test ! -e "$home/.config/systemd/user/tekworks-central-update.timer"
check test ! -e "$home/.config/systemd/user/tekworks-engine-x.service"
# Reloaded after the last unit file went.
check test "$(tail -n 1 "$log")" = "systemctl --user daemon-reload"
check test ! -e "$home/.local/share/applications/tekworks-central.desktop"
check test -d "$home/.local/share/net.tekworks.desktop"
run fedora --uninstall && fail "uninstalled twice"

# --- no auto update; a release without a build for this computer
check run fedora --yes --no-auto-update --version v0.4.0
check test ! -e "$home/.config/systemd/user/tekworks-central-update.timer"
check cmp -s "$app" "$releases/v0.4.0/TekWorks-Central_0.4.0_amd64.AppImage"
check run fedora --uninstall --purge
check test ! -e "$home/.local/share/net.tekworks.desktop"
# --- a pre-release whose name holds a hyphen
release 0.5.0-rc-1
check run fedora --yes --version v0.5.0-rc-1
check cmp -s "$app" "$releases/v0.5.0-rc-1/TekWorks-Central_0.5.0-rc-1_amd64.AppImage"
check run fedora --uninstall
printf '0.5.0' >"$work/www/latest"

machine=aarch64
run fedora --yes && fail "installed for a computer with no build"
said 'has no TekWorks-Central_0.5.0_aarch64.AppImage'
machine=riscv64
run fedora --yes && fail "installed on riscv64"
said 'not built for riscv64'
machine=x86_64

# --- test variables never reach what root keeps
testing=
run debian --yes && fail "installed a package with test variables"
said 'are for tests'
check test ! -e "$work/system/update.sh"
unset testing

# --- a first package install that fails leaves no updater behind
stub apt-get "echo \"apt-get \$*\" >>'$log'; exit 100"
run debian --yes && fail "reported success though apt failed"
check test ! -e "$work/system/update.sh"
check test ! -e "$work/system/install.conf"
stub apt-get "echo \"apt-get \$*\" >>'$log'"

# --- Debian: one root command, a root-owned updater and timer
check run debian --yes
check grep -q "^apt-get install -y $work.*/TekWorks-Central_0.5.0_amd64.deb" "$log"
check test "$(grep -c '^sudo' "$log")" = 1
check grep -q '^kind=deb' "$work/system/install.conf"
check grep -q '^package=tek-works-central' "$work/system/install.conf"
check test -x "$work/system/update.sh"
check test -f "$work/system-units/tekworks-central-update.timer"
check grep -q "ExecStart=/bin/sh \"$work/system/update.sh\" update" "$work/system-units/tekworks-central-update.service"
printf '0.5.0' >"$work/dpkg-version"
release 0.6.0
stub id 'echo 0'
: >"$log"
env -i PATH="$bin:/usr/bin:/bin" TMPDIR="$work" TW_MACHINE=x86_64 \
    $run_sh "$work/system/update.sh" update >"$work/out" 2>&1 || fail "root update"
rm "$bin/id"
said 'Updated TekWorks Central 0.5.0 to 0.6.0'
check grep -q 'TekWorks-Central_0.6.0_amd64.deb' "$log"

check run debian --uninstall --yes
check grep -q '^apt-get remove -y tek-works-central' "$log"
check test ! -e "$work/system/update.sh"
check test ! -e "$work/system-units/tekworks-central-update.timer"

echo "install.sh: all checks passed ($run_sh)"
