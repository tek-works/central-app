//! What engines need from the operating system: a login item for running in
//! the background, and the optional capture setup. The app never runs an
//! engine with administrator rights; capture setup is one short script, shown
//! to the member, that grants the narrow right and nothing else.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use super::LaunchFile;
use super::Spec;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureState {
    /// Not set up.
    None,
    /// Set up for the installed engine.
    Current,
    /// Set up for an older engine; it must be done again.
    Outdated,
    /// The member does it themselves (Npcap).
    Manual,
}

/// What the app's own prompt says before it asks for administrator rights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapturePrompt {
    pub platform: &'static str,
    pub title: String,
    pub changes: Vec<String>,
    pub undo: String,
    /// The app can do it; otherwise there is only the link.
    pub can_run: bool,
    pub link: Option<String>,
    /// Windows: whether Npcap is there.
    pub installed: Option<bool>,
}

pub trait System: Send + Sync {
    /// Whether this tool has a login item.
    fn login_exists(&self, tool_id: &str) -> bool;
    /// Write and enable it. `program` is what it runs.
    fn login_set(&self, spec: &Spec, program: &Path, endpoint: &str) -> AppResult<()>;
    /// Disable and delete it, stopping what it started.
    fn login_remove(&self, tool_id: &str) -> AppResult<()>;
    /// Ask the service manager to start it now. `false`: nothing did, so the
    /// app starts the engine itself.
    fn login_start(&self, tool_id: &str) -> bool;
    /// Have the service manager stop what it runs, whether or not it answers.
    fn login_stop(&self, tool_id: &str);

    fn capture_state(&self, tool_id: &str, sha256: &str) -> CaptureState;
    /// Whether anything is there to remove. Cheap: nothing is hashed.
    fn capture_installed(&self, tool_id: &str) -> bool;
    /// A separate copy that has the capture rights, if this system uses one.
    fn capture_binary(&self, tool_id: &str) -> Option<PathBuf>;
    fn capture_prompt(&self, tool_id: &str, name: &str) -> CapturePrompt;
    /// Waits for the member to answer the system's own password prompt.
    fn capture_setup(&self, spec: &Spec) -> AppResult<()>;
    fn capture_remove(&self, tool_id: &str) -> AppResult<()>;
}

pub const NPCAP: &str = "https://npcap.com/";

/// The real one.
pub struct Platform {
    /// Separates the login items of an app pointed at another server.
    pub scope: Option<String>,
}

/// A failure the member is shown, unlike an internal one.
fn failed(message: impl Into<String>) -> AppError {
    let message = message.into();
    tracing::warn!("{message}");
    AppError::new("system_error", message)
}

fn run(command: &mut Command) -> AppResult<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let out = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| AppError::internal(format!("{:?}: {e}", command.get_program())))?;
    if out.status.success() {
        return Ok(());
    }
    let said: String = String::from_utf8_lossy(&out.stderr)
        .trim()
        .chars()
        .take(300)
        .collect();

    Err(failed(if said.is_empty() {
        format!("{:?} failed ({})", command.get_program(), out.status)
    } else {
        said
    }))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn home() -> AppResult<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .ok_or_else(|| AppError::internal("no home folder"))
}

#[cfg(target_os = "macos")]
fn output(program: &str, args: &[&str]) -> AppResult<String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| AppError::internal(format!("{program}: {e}")))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Paths go into unit files and property lists; a line break would add lines.
fn one_line(text: &str) -> AppResult<&str> {
    if text.chars().any(char::is_control) {
        return Err(failed("A path holds control characters."));
    }
    Ok(text)
}

// ---------------------------------------------------------------- Linux

#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
fn unit_name(tool_id: &str, scope: Option<&str>) -> String {
    match scope {
        Some(scope) => format!("tekworks-engine-{tool_id}-{scope}.service"),
        None => format!("tekworks-engine-{tool_id}.service"),
    }
}

/// One argument of `ExecStart=`: quoted, with the specifiers and variables
/// systemd would expand written literally.
fn unit_quote(text: &str) -> AppResult<String> {
    let escaped = one_line(text)?
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    Ok(format!("\"{escaped}\""))
}

/// `app` is this app's own program: once it is gone, nothing is started.
pub fn systemd_unit(spec: &Spec, program: &Path, endpoint: &str, app: &Path) -> AppResult<String> {
    // The rest of the line, as it is, except for specifiers.
    let app = one_line(&app.to_string_lossy())?.replace('%', "%%");
    let program = program.to_string_lossy();
    // systemd expands nothing in the program's own path, so `$$` would be
    // taken as written.
    if program.contains('$') {
        return Err(failed("The engine's path contains `$`."));
    }
    let mut line = vec![unit_quote(&program)?];
    for arg in spec.serve_args(endpoint) {
        line.push(unit_quote(&arg)?);
    }
    let name: String = spec
        .name
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('%', "%%");

    Ok(format!(
        "# Written by TekWorks Central. Turn it off in the tool's settings.\n\
         [Unit]\n\
         Description=TekWorks Central engine: {name}\n\
         ConditionPathExists={app}\n\
         StartLimitIntervalSec=300\n\
         StartLimitBurst=5\n\n\
         [Service]\n\
         Type=exec\n\
         ExecStart={}\n\
         Restart=on-failure\n\
         RestartSec=5\n\n\
         [Install]\n\
         WantedBy=default.target\n",
        line.join(" ")
    ))
}

/// Where the copy with capture rights goes.
pub const LINUX_CAPTURE_BASE: &str = "/usr/local/lib/tekworks";
// The last one is where NixOS keeps what the others hold elsewhere.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const LINUX_ROOT_PATH: &str = "/usr/sbin:/usr/bin:/sbin:/bin:/run/current-system/sw/bin";
/// Printed first by the setup script: tells its failures from pkexec's own.
const STARTED: &str = "tekworks-capture: started";

const CHECK_ID: &str = r#"id=$1
case $id in ''|-*|*[!abcdefghijklmnopqrstuvwxyz0123456789-]*) exit 64 ;; esac
[ "${#id}" -le 48 ] || exit 64
"#;

/// Run as root through `pkexec /bin/sh -c`. Arguments: tool id, SHA-256,
/// user id, group id. The engine arrives on stdin, opened by the member's own process:
/// root never opens a path the member can change, and it is the copy root
/// holds that is hashed and then given the rights.
pub fn linux_setup_script(base: &str, path: &str) -> String {
    format!(
        r#"set -eu
umask 077
PATH='{path}'
LC_ALL=C
export PATH LC_ALL
echo '{STARTED}' >&2
[ "$#" -eq 4 ] || exit 64
{CHECK_ID}want=$2
uid=$3
gid=$4
case $want in *[!0123456789abcdef]*) exit 64 ;; esac
[ "${{#want}}" -eq 64 ] || exit 64
for number in "$uid" "$gid"; do
  case $number in ''|*[!0123456789]*) exit 64 ;; esac
  [ "${{#number}}" -le 10 ] || exit 64
done
command -v setcap >/dev/null 2>&1 || {{
  echo 'setcap is not installed (package libcap2-bin or libcap).' >&2
  exit 69
}}
# A group of the member's own, or one that others are in too?
user=$(getent passwd "$uid" | cut -d: -f1)
[ -n "$user" ] || exit 67
entry=$(getent group "$gid" || true)
own=yes
[ "${{entry%%:*}}" = "$user" ] || own=no
case ${{entry##*:}} in ''|"$user") ;; *) own=no ;; esac
others=$(getent passwd | awk -F: -v g="$gid" -v u="$uid" '$4 == g && $3 != u')
[ -z "$others" ] || own=no
if [ "$own" = no ] && ! command -v setfacl >/dev/null 2>&1; then
  echo 'Your primary group is shared with other accounts: install setfacl (package acl) and try again.' >&2
  exit 69
fi
base='{base}'
for dir in "$base" "$base/engines" "$base/engines/$uid" "$base/engines/$uid/$id"; do
  if [ -L "$dir" ]; then
    echo 'A link is in the way of the capture folder.' >&2
    exit 73
  fi
  [ -d "$dir" ] || mkdir "$dir"
  chown 0:0 "$dir"
  chmod 755 "$dir"
done
dir=$base/engines/$uid/$id
new=$(mktemp "$dir/.new.XXXXXXXX")
trap 'rm -f "$new"' EXIT
trap 'exit 1' HUP INT TERM
head -c 67108865 >"$new"
sum=$(sha256sum <"$new")
[ "${{sum%% *}}" = "$want" ] || {{
  echo 'The copy does not match the installed engine.' >&2
  exit 65
}}
if [ "$own" = yes ]; then
  chown "0:$gid" "$new"
  chmod 750 "$new"
else
  chown 0:0 "$new"
  chmod 700 "$new"
  setfacl -m "u:$uid:r-x" "$new"
fi
setcap cap_net_raw+ep "$new"
mv -f "$new" "$dir/engine"
trap - EXIT
"#
    )
}

/// Arguments: tool id, user id.
pub fn linux_remove_script(base: &str, path: &str) -> String {
    format!(
        r#"set -eu
PATH='{path}'
LC_ALL=C
export PATH LC_ALL
[ "$#" -eq 2 ] || exit 64
{CHECK_ID}uid=$2
case $uid in ''|*[!0123456789]*) exit 64 ;; esac
base='{base}'
dir=$base/engines/$uid/$id
rm -f "$dir/engine" "$dir"/.new.*
rmdir "$dir" "$base/engines/$uid" "$base/engines" "$base" 2>/dev/null || true
"#
    )
}

// ---------------------------------------------------------------- macOS

#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn agent_label(tool_id: &str, scope: Option<&str>) -> String {
    match scope {
        Some(scope) => format!("net.tekworks.engine.{tool_id}.{scope}"),
        None => format!("net.tekworks.engine.{tool_id}"),
    }
}

fn xml(text: &str) -> AppResult<String> {
    Ok(one_line(text)?
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;"))
}

/// launchd has no condition on a file, so a line of shell looks for the app
/// first. Everything reaches it as arguments, nothing as source.
pub const MAC_IF_APP: &str = r#"[ -e "$0" ] || exit 0; exec "$@""#;

pub fn launch_agent(
    label: &str,
    spec: &Spec,
    program: &Path,
    endpoint: &str,
    app: &Path,
) -> AppResult<String> {
    let mut arguments = String::new();
    let mut line = vec![
        "/bin/sh".to_string(),
        "-c".to_string(),
        MAC_IF_APP.to_string(),
        app.to_string_lossy().into_owned(),
        program.to_string_lossy().into_owned(),
    ];
    line.extend(spec.serve_args(endpoint));
    for arg in line {
        arguments.push_str(&format!("    <string>{}</string>\n", xml(&arg)?));
    }

    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{}</string>
  <key>ProgramArguments</key>
  <array>
{arguments}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>ThrottleInterval</key>
  <integer>30</integer>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
</dict>
</plist>
"#,
        xml(label)?
    ))
}

const MAC_DAEMON: &str = "/Library/LaunchDaemons/net.tekworks.capture-bpf.plist";
const MAC_GROUP: &str = "tekworks-capture";

/// Run as root. Argument: the member's short user name.
pub const MAC_SETUP_SCRIPT: &str = r#"set -eu
umask 022
PATH=/usr/bin:/bin:/usr/sbin:/sbin
LC_ALL=C
export PATH LC_ALL
[ "$#" -eq 1 ] || exit 64
user=$1
case $user in ''|-*|*[!A-Za-z0-9._-]*) echo 'Unusable user name.' >&2; exit 64 ;; esac
id -u "$user" >/dev/null
dseditgroup -o read tekworks-capture >/dev/null 2>&1 || dseditgroup -o create tekworks-capture
dseditgroup -o edit -a "$user" -t user tekworks-capture
new=$(mktemp /Library/LaunchDaemons/.net.tekworks.XXXXXXXX)
trap 'rm -f "$new"' EXIT
cat >"$new" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>net.tekworks.capture-bpf</string>
  <key>ProgramArguments</key>
  <array>
    <string>/bin/sh</string>
    <string>-c</string>
    <string>i=0; while [ $i -lt 32 ]; do (: &lt; /dev/bpf$i) 2&gt;/dev/null; i=$((i+1)); done; /usr/bin/chgrp tekworks-capture /dev/bpf* &amp;&amp; /bin/chmod g+rw /dev/bpf*</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
PLIST
chown root:wheel "$new"
chmod 644 "$new"
mv -f "$new" /Library/LaunchDaemons/net.tekworks.capture-bpf.plist
trap - EXIT
launchctl bootout system/net.tekworks.capture-bpf 2>/dev/null || true
launchctl bootstrap system /Library/LaunchDaemons/net.tekworks.capture-bpf.plist
"#;

/// Run as root. Takes the same argument, and ignores it.
pub const MAC_REMOVE_SCRIPT: &str = r#"set -eu
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
launchctl bootout system/net.tekworks.capture-bpf 2>/dev/null || true
rm -f /Library/LaunchDaemons/net.tekworks.capture-bpf.plist
# Only what was given to this group: other programs share these devices.
find /dev -maxdepth 1 -name 'bpf*' -group tekworks-capture \
  -exec chmod g-rw {} \; -exec chgrp wheel {} \; 2>/dev/null || true
dseditgroup -o delete tekworks-capture 2>/dev/null || true
"#;

/// The script and its argument are handed to `osascript` as arguments and
/// quoted by AppleScript itself; nothing is spliced into source text.
#[cfg(target_os = "macos")]
fn mac_as_root(script: &str) -> AppResult<()> {
    let user = output("/usr/bin/id", &["-un"])?;
    run(Command::new("/usr/bin/osascript").args([
        "-e",
        "on run argv",
        "-e",
        r#"do shell script "/bin/sh -c " & quoted form of (item 1 of argv) & " tekworks-capture " & quoted form of (item 2 of argv) with administrator privileges"#,
        "-e",
        "end run",
        script,
        &user,
    ]))
    .map_err(|e| {
        if e.message.contains("-128") {
            AppError::new("cancelled", "Cancelled.")
        } else {
            e
        }
    })
}

/// This process's user and group, without `id`: NixOS has no `/usr/bin/id`.
#[cfg(target_os = "linux")]
fn user_ids() -> Option<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    let own = std::fs::metadata("/proc/self").ok()?;
    Some((own.uid(), own.gid()))
}

#[cfg(target_os = "linux")]
fn pkexec(script: &str, args: &[&str], stdin: Stdio) -> AppResult<()> {
    let program = ["/usr/bin/pkexec", "/run/wrappers/bin/pkexec"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .ok_or_else(|| failed("pkexec (polkit) is not installed, so this cannot be set up."))?;
    let out = Command::new(program)
        .args(["/bin/sh", "-c", script, "tekworks-capture"])
        .args(args)
        .stdin(stdin)
        .output()
        .map_err(|e| AppError::internal(format!("pkexec: {e}")))?;
    match out.status.code() {
        Some(0) => Ok(()),
        Some(126) => Err(AppError::new("cancelled", "Cancelled.")),
        Some(127) if !String::from_utf8_lossy(&out.stderr).contains(STARTED) => Err(AppError::new(
            "permission_denied",
            "Administrator rights were not granted.",
        )),
        _ => {
            let said = String::from_utf8_lossy(&out.stderr);
            let line = said.lines().rev().find(|l| !l.trim().is_empty());
            Err(failed(
                line.unwrap_or("The setup did not finish.")
                    .chars()
                    .take(300)
                    .collect::<String>(),
            ))
        }
    }
}

// ---------------------------------------------------------------- Windows

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg_attr(not(any(test, windows)), allow(dead_code))]
fn run_value(tool_id: &str, scope: Option<&str>) -> String {
    match scope {
        Some(scope) => format!("TekWorks engine {tool_id} {scope}"),
        None => format!("TekWorks engine {tool_id}"),
    }
}

#[cfg(windows)]
fn reg() -> Command {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Command::new(PathBuf::from(root).join(r"System32\reg.exe"))
}

fn npcap_installed() -> bool {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .is_some_and(|root| root.join(r"System32\Npcap\wpcap.dll").is_file())
}

pub fn capture_prompt(tool_id: &str, name: &str, os: &str) -> CapturePrompt {
    let title = format!("Let {name} capture packets");
    match os {
        "linux" => CapturePrompt {
            platform: "linux",
            title,
            changes: vec![
                format!(
                    "Copies the tool's engine to \
                     {LINUX_CAPTURE_BASE}/engines/<your user id>/{tool_id}/engine, owned by \
                     root and runnable only by you."
                ),
                "Gives that copy one capability, cap_net_raw: it may capture and craft \
                 network packets. It does not run as root and cannot change the network's \
                 settings."
                    .to_string(),
                "Your system asks for an administrator password. After the tool is updated, \
                 this must be done again."
                    .to_string(),
            ],
            undo: "\"Remove capture setup\" in the tool's settings deletes the copy.".to_string(),
            can_run: true,
            link: None,
            installed: None,
        },
        "macos" => CapturePrompt {
            platform: "macos",
            title,
            changes: vec![
                format!("Creates the group {MAC_GROUP} and adds your account to it."),
                format!(
                    "Installs {MAC_DAEMON}, which at each start of the Mac lets that group \
                     read and write the capture devices (/dev/bpf*)."
                ),
                "Any program you run can then capture packets on this Mac, not only this tool."
                    .to_string(),
                "macOS asks for an administrator password. You may have to sign out and in \
                 again."
                    .to_string(),
            ],
            undo: "\"Remove capture setup\" removes the group and the daemon for the whole \
                   Mac: every tool and program that relied on them stops capturing."
                .to_string(),
            can_run: true,
            link: None,
            installed: None,
        },
        "windows" => CapturePrompt {
            platform: "windows",
            title,
            changes: vec![
                "Packet capture on Windows needs the Npcap driver, which you install yourself."
                    .to_string(),
                "The app does not install or change anything.".to_string(),
            ],
            undo: "Uninstall Npcap from Windows settings.".to_string(),
            can_run: false,
            link: Some(NPCAP.to_string()),
            installed: Some(npcap_installed()),
        },
        _ => CapturePrompt {
            platform: "other",
            title,
            changes: vec!["Packet capture cannot be set up on this system.".to_string()],
            undo: String::new(),
            can_run: false,
            link: None,
            installed: None,
        },
    }
}

impl Platform {
    #[cfg(target_os = "linux")]
    fn unit_path(&self, tool_id: &str) -> AppResult<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map_or_else(|| home().map(|h| h.join(".config")), Ok)?;
        Ok(config
            .join("systemd/user")
            .join(unit_name(tool_id, self.scope.as_deref())))
    }

    #[cfg(target_os = "macos")]
    fn agent_path(&self, tool_id: &str) -> AppResult<PathBuf> {
        Ok(home()?.join("Library/LaunchAgents").join(format!(
            "{}.plist",
            agent_label(tool_id, self.scope.as_deref())
        )))
    }

    #[cfg(target_os = "macos")]
    fn domain() -> AppResult<String> {
        Ok(format!("gui/{}", output("/usr/bin/id", &["-u"])?))
    }
}

/// Where this app is, for login items to look for.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn app_program() -> AppResult<PathBuf> {
    let exe = std::env::current_exe()?;
    // An AppImage runs from a mount that goes away; its file is what stays.
    let inside = std::env::var_os("APPDIR").is_some_and(|dir| exe.starts_with(dir));
    if let Some(image) = std::env::var_os("APPIMAGE").filter(|_| inside) {
        return Ok(image.into());
    }
    // What Linux calls a program replaced while it runs.
    let text = exe.to_string_lossy();
    Ok(match text.strip_suffix(" (deleted)") {
        Some(path) => path.into(),
        None => exe,
    })
}

#[cfg(target_os = "linux")]
fn systemctl(args: &[&str]) -> AppResult<()> {
    run(Command::new("systemctl").arg("--user").args(args))
}

impl System for Platform {
    #[cfg(target_os = "linux")]
    fn login_exists(&self, tool_id: &str) -> bool {
        self.unit_path(tool_id).is_ok_and(|p| p.exists())
    }

    #[cfg(target_os = "linux")]
    fn login_set(&self, spec: &Spec, program: &Path, endpoint: &str) -> AppResult<()> {
        let path = self.unit_path(&spec.tool_id)?;
        let unit = systemd_unit(spec, program, endpoint, &app_program()?)?;
        let name = unit_name(&spec.tool_id, self.scope.as_deref());
        crate::fsx::write_private(&path, unit.as_bytes())?;
        let enabled = systemctl(&["daemon-reload"]).and_then(|()| systemctl(&["enable", &name]));
        if let Err(e) = enabled {
            let _ = std::fs::remove_file(&path);
            return Err(failed(format!(
                "Running in the background needs a systemd user session: {}",
                e.message
            )));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn login_remove(&self, tool_id: &str) -> AppResult<()> {
        let path = self.unit_path(tool_id)?;
        if !path.exists() {
            return Ok(());
        }
        let name = unit_name(tool_id, self.scope.as_deref());
        if let Err(e) = systemctl(&["disable", "--now", &name]) {
            tracing::warn!("systemctl disable {name}: {e}");
        }
        std::fs::remove_file(&path)?;
        let _ = systemctl(&["daemon-reload"]);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn login_start(&self, tool_id: &str) -> bool {
        let name = unit_name(tool_id, self.scope.as_deref());
        if !self.login_exists(tool_id) {
            return false;
        }
        // Asked for by hand: the limit on restarts starts over.
        let _ = systemctl(&["reset-failed", &name]);
        systemctl(&["start", &name]).is_ok()
    }

    #[cfg(target_os = "linux")]
    fn login_stop(&self, tool_id: &str) {
        if self.login_exists(tool_id) {
            let _ = systemctl(&["stop", &unit_name(tool_id, self.scope.as_deref())]);
        }
    }

    #[cfg(target_os = "macos")]
    fn login_exists(&self, tool_id: &str) -> bool {
        self.agent_path(tool_id).is_ok_and(|p| p.exists())
    }

    #[cfg(target_os = "macos")]
    fn login_set(&self, spec: &Spec, program: &Path, endpoint: &str) -> AppResult<()> {
        let label = agent_label(&spec.tool_id, self.scope.as_deref());
        let path = self.agent_path(&spec.tool_id)?;
        let plist = launch_agent(&label, spec, program, endpoint, &app_program()?)?;
        let domain = Self::domain()?;
        let _ = run(Command::new("/bin/launchctl").args(["bootout", &format!("{domain}/{label}")]));
        crate::fsx::write_private(&path, plist.as_bytes())?;
        run(Command::new("/bin/launchctl")
            .arg("bootstrap")
            .arg(&domain)
            .arg(&path))
    }

    #[cfg(target_os = "macos")]
    fn login_remove(&self, tool_id: &str) -> AppResult<()> {
        let path = self.agent_path(tool_id)?;
        if !path.exists() {
            return Ok(());
        }
        let label = agent_label(tool_id, self.scope.as_deref());
        let target = format!("{}/{label}", Self::domain()?);
        let _ = run(Command::new("/bin/launchctl").args(["bootout", &target]));
        std::fs::remove_file(&path)?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn login_start(&self, tool_id: &str) -> bool {
        let label = agent_label(tool_id, self.scope.as_deref());
        self.login_exists(tool_id)
            && Self::domain().is_ok_and(|domain| {
                run(Command::new("/bin/launchctl")
                    .args(["kickstart", &format!("{domain}/{label}")]))
                .is_ok()
            })
    }

    #[cfg(target_os = "macos")]
    fn login_stop(&self, tool_id: &str) {
        let label = agent_label(tool_id, self.scope.as_deref());
        if self.login_exists(tool_id)
            && let Ok(domain) = Self::domain()
        {
            let target = format!("{domain}/{label}");
            let _ = run(Command::new("/bin/launchctl").args(["bootout", &target]));
        }
    }

    #[cfg(windows)]
    fn login_exists(&self, tool_id: &str) -> bool {
        let name = run_value(tool_id, self.scope.as_deref());
        run(reg().args(["query", RUN_KEY, "/v", &name])).is_ok()
    }

    #[cfg(windows)]
    fn login_set(&self, spec: &Spec, program: &Path, _endpoint: &str) -> AppResult<()> {
        let launch = LaunchFile {
            tool_id: spec.tool_id.clone(),
            program: program.to_path_buf(),
            sha256: spec.sha256.clone(),
        };
        let file = spec.data_dir.join("launch.json");
        crate::fsx::write_private(&file, &serde_json::to_vec(&launch)?)?;
        let app = std::env::current_exe()?;
        let value = format!(
            "\"{}\" --start-engine \"{}\"",
            app.display(),
            file.display()
        );
        if value.len() > 260 {
            return Err(failed("The paths are too long for a Windows login item."));
        }
        let name = run_value(&spec.tool_id, self.scope.as_deref());
        run(reg().args([
            "add", RUN_KEY, "/v", &name, "/t", "REG_SZ", "/d", &value, "/f",
        ]))
    }

    #[cfg(windows)]
    fn login_remove(&self, tool_id: &str) -> AppResult<()> {
        if !self.login_exists(tool_id) {
            return Ok(());
        }
        let name = run_value(tool_id, self.scope.as_deref());
        run(reg().args(["delete", RUN_KEY, "/v", &name, "/f"]))
    }

    #[cfg(windows)]
    fn login_start(&self, _tool_id: &str) -> bool {
        false
    }

    /// A `Run` value only starts things; there is nothing to ask.
    #[cfg(windows)]
    fn login_stop(&self, _tool_id: &str) {}

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    fn login_exists(&self, _: &str) -> bool {
        false
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    fn login_set(&self, _: &Spec, _: &Path, _: &str) -> AppResult<()> {
        Err(AppError::internal("Not supported on this system."))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    fn login_remove(&self, _: &str) -> AppResult<()> {
        Ok(())
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    fn login_start(&self, _: &str) -> bool {
        false
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    fn login_stop(&self, _: &str) {}

    fn capture_state(&self, tool_id: &str, sha256: &str) -> CaptureState {
        if cfg!(target_os = "linux") {
            let Some(copy) = self.capture_binary(tool_id) else {
                return CaptureState::None;
            };
            match super::file_sha256(&copy) {
                Ok(found) if found == sha256 => CaptureState::Current,
                Ok(_) => CaptureState::Outdated,
                Err(_) => CaptureState::None,
            }
        } else if cfg!(target_os = "macos") {
            #[cfg(target_os = "macos")]
            if Path::new(MAC_DAEMON).exists()
                && output("/usr/bin/id", &["-Gn"])
                    .is_ok_and(|groups| groups.split_whitespace().any(|g| g == MAC_GROUP))
            {
                return CaptureState::Current;
            }
            CaptureState::None
        } else {
            CaptureState::Manual
        }
    }

    fn capture_installed(&self, tool_id: &str) -> bool {
        if cfg!(target_os = "macos") {
            Path::new(MAC_DAEMON).exists()
        } else {
            self.capture_binary(tool_id).is_some()
        }
    }

    fn capture_binary(&self, tool_id: &str) -> Option<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let copy = Path::new(LINUX_CAPTURE_BASE)
                .join("engines")
                .join(user_ids()?.0.to_string())
                .join(tool_id)
                .join("engine");
            copy.is_file().then_some(copy)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = tool_id;
            None
        }
    }

    fn capture_prompt(&self, tool_id: &str, name: &str) -> CapturePrompt {
        capture_prompt(tool_id, name, std::env::consts::OS)
    }

    #[cfg(target_os = "linux")]
    fn capture_setup(&self, spec: &Spec) -> AppResult<()> {
        // Opened here, as the member; root only ever reads the descriptor.
        let engine = std::fs::File::open(&spec.binary)?;
        let (uid, gid) = user_ids().ok_or_else(|| AppError::internal("no user id"))?;
        let (uid, gid) = (uid.to_string(), gid.to_string());
        pkexec(
            &linux_setup_script(LINUX_CAPTURE_BASE, LINUX_ROOT_PATH),
            &[&spec.tool_id, &spec.sha256, &uid, &gid],
            engine.into(),
        )
    }

    #[cfg(target_os = "linux")]
    fn capture_remove(&self, tool_id: &str) -> AppResult<()> {
        pkexec(
            &linux_remove_script(LINUX_CAPTURE_BASE, LINUX_ROOT_PATH),
            &[
                tool_id,
                &user_ids()
                    .ok_or_else(|| AppError::internal("no user id"))?
                    .0
                    .to_string(),
            ],
            Stdio::null(),
        )
    }

    #[cfg(target_os = "macos")]
    fn capture_setup(&self, _spec: &Spec) -> AppResult<()> {
        mac_as_root(MAC_SETUP_SCRIPT)
    }

    #[cfg(target_os = "macos")]
    fn capture_remove(&self, _tool_id: &str) -> AppResult<()> {
        mac_as_root(MAC_REMOVE_SCRIPT)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn capture_setup(&self, _spec: &Spec) -> AppResult<()> {
        Err(AppError::invalid("Install Npcap to capture on Windows."))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn capture_remove(&self, _tool_id: &str) -> AppResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::sha256_hex;
    use super::*;

    fn spec(data: &str) -> Spec {
        Spec {
            tool_id: "traffic-watch".to_string(),
            name: "Traffic\nWatch 100%".to_string(),
            binary: PathBuf::from("/a/engine"),
            sha256: sha256_hex(b""),
            data_dir: PathBuf::from(data),
            background: true,
            capture: true,
        }
    }

    #[test]
    fn unit_files_cannot_be_added_to() {
        let unit = systemd_unit(
            &spec(r#"/h/a "b" \c %h $HOME"#),
            Path::new("/p q/engine"),
            "/s",
            Path::new("/opt/Central 100%/app"),
        )
        .unwrap();
        // Nothing starts once the app is gone, and a broken engine is given up on.
        assert!(
            unit.contains("\nConditionPathExists=/opt/Central 100%%/app\n"),
            "{unit}"
        );
        for line in [
            "StartLimitIntervalSec=300",
            "StartLimitBurst=5",
            "Type=exec",
        ] {
            assert!(unit.contains(&format!("\n{line}\n")), "{unit}");
        }
        let app = Path::new("/app");
        assert!(systemd_unit(&spec("/h"), Path::new("/e"), "/s", Path::new("/a\nb")).is_err());
        assert!(
            unit.contains(
                r#"ExecStart="/p q/engine" "serve" "--data-dir" "/h/a \"b\" \\c %%h $$HOME""#
            ),
            "{unit}"
        );
        assert!(unit.contains("Description=TekWorks Central engine: TrafficWatch 100%%\n"));
        assert!(systemd_unit(&spec("/h\nExecStart=/bin/sh"), Path::new("/e"), "/s", app).is_err());
        assert!(systemd_unit(&spec("/h"), Path::new("/$x/e"), "/s", app).is_err());
        assert_eq!(unit_name("a", Some("dev")), "tekworks-engine-a-dev.service");
    }

    #[test]
    fn launch_agents_escape_paths() {
        let app = Path::new("/Applications/A.app/Contents/MacOS/a");
        let plist = launch_agent("l", &spec("/a<&>"), Path::new("/e"), "/s", app).unwrap();
        assert!(plist.contains("<string>/bin/sh</string>"));
        assert!(plist.contains("<string>[ -e \"$0\" ] || exit 0; exec \"$@\"</string>"));
        assert!(plist.contains("<string>/a&lt;&amp;&gt;</string>"));
        assert!(!plist.contains("--exit-with-stdin"));
        assert_eq!(agent_label("a", None), "net.tekworks.engine.a");
        assert_eq!(run_value("a", None), "TekWorks engine a");
    }

    /// The LaunchAgent's line of shell, which any `sh` can show.
    #[cfg(unix)]
    #[test]
    fn nothing_starts_without_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("the app");
        let run = || {
            let out = Command::new("/bin/sh")
                .args(["-c", MAC_IF_APP])
                .arg(&app)
                .args(["/bin/sh", "-c", "echo \"$1\"", "x", "a b; $HOME"])
                .output()
                .unwrap();
            assert!(out.status.success());
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(run(), "");
        std::fs::write(&app, "").unwrap();
        assert_eq!(run(), "a b; $HOME\n");
    }

    #[test]
    fn every_platform_says_what_changes() {
        for os in ["linux", "macos", "windows"] {
            let prompt = capture_prompt("traffic-watch", "Traffic Watch", os);
            assert!(!prompt.changes.is_empty() && !prompt.undo.is_empty());
            assert_eq!(prompt.can_run, os != "windows");
        }
    }

    /// The root script, run unprivileged against a temporary folder with
    /// `setcap` and `chown` replaced by stubs that only record their call.
    #[cfg(target_os = "linux")]
    mod script {
        use super::super::super::sha256_hex;
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        struct Rig {
            dir: tempfile::TempDir,
        }

        impl Rig {
            fn new() -> Self {
                let dir = tempfile::tempdir().unwrap();
                std::fs::create_dir(dir.path().join("bin")).unwrap();
                std::fs::create_dir(dir.path().join("lib")).unwrap();
                for stub in ["setcap", "chown", "setfacl"] {
                    let path = dir.path().join("bin").join(stub);
                    let log = dir.path().join("log");
                    std::fs::write(
                        &path,
                        format!("#!/bin/sh\necho \"{stub} $*\" >>'{}'\n", log.display()),
                    )
                    .unwrap();
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                        .unwrap();
                }
                let rig = Self { dir };
                rig.group("member", "");
                rig
            }

            /// The account database: user 1000, whose group is `name`.
            fn group(&self, name: &str, members: &str) {
                let path = self.dir.path().join("bin/getent");
                std::fs::write(
                    &path,
                    format!(
                        "#!/bin/sh\ncase $1 in\n\
                         passwd) echo 'member:x:1000:1000::/home/member:/bin/sh' ;;\n\
                         group) echo '{name}:x:1000:{members}' ;;\nesac\n"
                    ),
                )
                .unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }

            fn base(&self) -> String {
                self.dir.path().join("lib/tekworks").display().to_string()
            }

            fn path(&self) -> String {
                format!("{}:/usr/bin:/bin", self.dir.path().join("bin").display())
            }

            fn run(&self, script: &str, args: &[&str], input: &[u8]) -> bool {
                use std::io::Write;
                let mut child = Command::new("/bin/sh")
                    .args(["-c", script, "tekworks-capture"])
                    .args(args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                let _ = child.stdin.take().unwrap().write_all(input);
                child.wait().unwrap().success()
            }

            fn log(&self) -> String {
                std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
            }
        }

        #[test]
        fn only_a_copy_with_the_right_hash_gets_rights() {
            let rig = Rig::new();
            let script = linux_setup_script(&rig.base(), &rig.path());
            let sha = sha256_hex(b"engine");
            let copy = PathBuf::from(rig.base()).join("engines/1000/tw/engine");
            let args = ["tw", &sha, "1000", "1000"];

            assert!(!rig.run(&script, &args, b"another"));
            assert!(!copy.exists());
            assert!(!rig.log().contains("setcap"));
            let left: Vec<_> = std::fs::read_dir(copy.parent().unwrap()).unwrap().collect();
            assert!(left.is_empty(), "{left:?}");

            assert!(rig.run(&script, &args, b"engine"));
            assert_eq!(std::fs::read(&copy).unwrap(), b"engine");
            let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
            assert_eq!(mode & 0o7777, 0o750);
            let log = rig.log();
            assert!(log.contains("setcap cap_net_raw+ep"), "{log}");
            assert!(!log.contains("net_admin"), "{log}");
            // Ownership changes before the rights, since changing it clears them.
            assert!(log.rfind("chown 0:1000").unwrap() < log.rfind("setcap").unwrap());

            assert!(!log.contains("setfacl"), "{log}");

            let remove = linux_remove_script(&rig.base(), &rig.path());
            assert!(rig.run(&remove, &["tw", "1000"], b""));
            assert!(!Path::new(&rig.base()).exists());
        }

        #[test]
        fn a_shared_group_gets_nothing() {
            for (name, members) in [("users", ""), ("member", "someone")] {
                let rig = Rig::new();
                rig.group(name, members);
                let script = linux_setup_script(&rig.base(), &rig.path());
                let sha = sha256_hex(b"engine");
                assert!(rig.run(&script, &["tw", &sha, "1000", "1000"], b"engine"));
                let copy = PathBuf::from(rig.base()).join("engines/1000/tw/engine");
                let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
                assert_eq!(mode & 0o7777, 0o700);
                let log = rig.log();
                assert!(log.contains("setfacl -m u:1000:r-x"), "{log}");
                assert!(!log.contains("chown 0:1000"), "{log}");
            }
        }

        #[test]
        fn hostile_arguments_and_links_are_refused() {
            let rig = Rig::new();
            let script = linux_setup_script(&rig.base(), &rig.path());
            let sha = sha256_hex(b"engine");
            for args in [
                ["../x", sha.as_str(), "1000", "1000"],
                ["a/b", sha.as_str(), "1000", "1000"],
                ["-x", sha.as_str(), "1000", "1000"],
                ["a b", sha.as_str(), "1000", "1000"],
                ["$(id)", sha.as_str(), "1000", "1000"],
                ["", sha.as_str(), "1000", "1000"],
                ["tw", "abc", "1000", "1000"],
                ["tw", &sha.to_uppercase(), "1000", "1000"],
                ["tw", sha.as_str(), "1000", "1000:0"],
                ["tw", sha.as_str(), "1000", "root"],
                ["tw", sha.as_str(), "../0", "1000"],
                ["tw", sha.as_str(), "4242x", "1000"],
            ] {
                assert!(!rig.run(&script, &args, b"engine"), "{args:?}");
            }
            assert!(!Path::new(&rig.base()).exists());
            let remove = linux_remove_script(&rig.base(), &rig.path());
            assert!(!rig.run(&remove, &["../x", "1000"], b""));
            assert!(!rig.run(&remove, &["tw", "../.."], b""));

            let elsewhere = rig.dir.path().join("elsewhere");
            std::fs::create_dir(&elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, rig.base()).unwrap();
            assert!(!rig.run(&script, &["tw", &sha, "1000", "1000"], b"engine"));
            assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none());
        }

        #[test]
        fn the_mac_scripts_are_valid_shell() {
            for script in [MAC_SETUP_SCRIPT, MAC_REMOVE_SCRIPT] {
                let ok = Command::new("/bin/sh").args(["-n", "-c", script]).status();
                assert!(ok.unwrap().success());
            }
        }
    }
}
