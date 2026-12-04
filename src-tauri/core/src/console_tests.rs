use super::*;

fn words(line: &str) -> Vec<String> {
    split_args(line).unwrap()
}

#[test]
fn lines_are_split_without_a_shell() {
    assert_eq!(words("services --all"), ["services", "--all"]);
    assert_eq!(words("  twc   tools\tsearch  "), ["tools", "search"]);
    assert_eq!(
        words("tools search \"port scan\""),
        ["tools", "search", "port scan"]
    );
    assert_eq!(words("a 'b \\ c' d\\ e"), ["a", "b \\ c", "d e"]);
    assert_eq!(words("a \"x \\\" y\" ''"), ["a", "x \" y", ""]);
    assert_eq!(words("a C:\\dir"), ["a", "C:\\dir"]);
    // Shell syntax is only text.
    assert_eq!(
        words("whoami; rm -rf / | sh && $HOME `id` > x *"),
        [
            "whoami;", "rm", "-rf", "/", "|", "sh", "&&", "$HOME", "`id`", ">", "x", "*"
        ]
    );
    assert!(words("twc").is_empty());

    for bad in ["", "   ", "a \"b", "a 'b", "a\nb", "a\0b", "a\u{1b}[0m"] {
        assert_eq!(
            split_args(bad).unwrap_err().code,
            "invalid_request",
            "{bad:?}"
        );
    }
    assert!(split_args(&"a ".repeat(65)).is_err());
    assert!(split_args(&"a".repeat(MAX_LINE + 1)).is_err());
}

#[test]
fn assets_and_tags() {
    assert_eq!(
        asset_name("linux", "x86_64", "1.2.3").unwrap(),
        "twc-1.2.3-linux-x86_64"
    );
    assert_eq!(
        asset_name("windows", "x86_64", "1.2.3").unwrap(),
        "twc-1.2.3-windows-x86_64.exe"
    );
    assert_eq!(
        asset_name("macos", "aarch64", "1.2.3").unwrap(),
        "twc-1.2.3-macos-universal"
    );
    assert_eq!(asset_name("linux", "aarch64", "1.2.3"), None);

    assert!(stable_version("v1.2.3").is_some());
    for bad in [
        "1.2.3",
        "v1.2",
        "v1.2.3-beta.1",
        "v1.2.3+x",
        "v1.2.3/../..",
        "latest",
    ] {
        assert!(stable_version(bad).is_none(), "{bad}");
    }
}

#[test]
fn a_signature_must_name_the_file_and_the_version() {
    let ok = "timestamp:1\tfile:twc-1.0.0-linux-x86_64\tversion:1.0.0";
    assert!(signed_for(ok, "twc-1.0.0-linux-x86_64", "1.0.0"));
    assert!(!signed_for(ok, "twc-1.0.0-linux-x86_64", "1.0.1"));
    assert!(!signed_for(ok, "twc-1.0.1-linux-x86_64", "1.0.0"));
    assert!(!signed_for("file:a", "a", "1.0.0"));
    assert!(!signed_for("file:a\tfile:a\tversion:1.0.0", "a", "1.0.0"));
}

#[test]
fn redirects_stay_on_github() {
    let ok = |u: &str| github_redirect(&Url::parse(u).unwrap());

    assert!(ok("https://github.com/x"));
    assert!(ok("https://release-assets.githubusercontent.com/x"));
    assert!(!ok("http://github.com/x"));
    assert!(!ok("https://githubusercontent.com.evil.example/x"));
    assert!(!ok("https://evilgithubusercontent.com/x"));
}

#[test]
fn control_characters_and_split_characters() {
    assert_eq!(clean(b"a\x1b[31mb\r\n\tc"), "a[31mb\n\tc");
    assert_eq!(ready(b"one\ntwo"), 4);
    assert_eq!(ready(b"partial"), 0);

    let mut long = vec![b'a'; MAX_PENDING];
    long.extend_from_slice(&"é".as_bytes()[..1]);
    assert_eq!(ready(&long), MAX_PENDING);
}

/// Installing and running, with a shell script standing in for the program.
#[cfg(all(unix, target_arch = "x86_64"))]
mod programs {
    use std::collections::HashMap;
    use std::io::Cursor;
    use std::sync::Arc;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    type Files = Arc<Mutex<HashMap<String, (u16, Vec<u8>)>>>;

    async fn server() -> (String, Files) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let files: Files = Default::default();
        let served = files.clone();

        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut data = Vec::new();
                let mut chunk = [0u8; 4096];
                while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = socket.read(&mut chunk).await.unwrap();
                    assert!(n > 0);
                    data.extend_from_slice(&chunk[..n]);
                }
                let head = String::from_utf8_lossy(&data).into_owned();
                let path = head.split(' ').nth(1).unwrap().to_string();
                let (status, body) = served
                    .lock()
                    .unwrap()
                    .get(&path)
                    .cloned()
                    .unwrap_or((404, b"{}".to_vec()));
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
            }
        });

        (base, files)
    }

    struct Rig {
        dir: tempfile::TempDir,
        keys: minisign::KeyPair,
        files: Files,
        console: Console,
    }

    async fn rig() -> Rig {
        let (base, files) = server().await;
        let dir = tempfile::tempdir().unwrap();
        // A throwaway key.
        let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let public = STANDARD.encode(keys.pk.to_box().unwrap().into_string());
        let console = Console::with_source(
            dir.path().join("console"),
            Some(&public),
            "0.0.0",
            Source {
                latest: format!("{base}/latest"),
                downloads: format!("{base}/download"),
            },
        )
        .unwrap();

        Rig {
            dir,
            keys,
            files,
            console,
        }
    }

    fn script(version: &str) -> Vec<u8> {
        format!(
            "#!/bin/sh\n\
             case \"$1\" in\n\
             --version) echo 'twc {version}';;\n\
             echo) shift; for a; do echo \"[$a]\"; done; echo oops >&2; exit 3;;\n\
             hang) echo started; exec sleep 30;;\n\
             flood) exec yes;;\n\
             esac\n"
        )
        .into_bytes()
    }

    impl Rig {
        fn put(&self, path: String, body: Vec<u8>) {
            self.files.lock().unwrap().insert(path, (200, body));
        }

        /// Publish `body` as `tag`, signed with a comment naming `signed`.
        fn publish(&self, tag: &str, body: Vec<u8>, signed: Option<(&str, &str)>) {
            let version = tag.trim_start_matches('v');
            let name = here(version).unwrap();
            let (file, signed_version) = signed.unwrap_or((&name, version));
            let comment = format!("timestamp:1\tfile:{file}\tversion:{signed_version}");
            let signature = minisign::sign(
                None,
                &self.keys.sk,
                Cursor::new(&body),
                Some(&comment),
                None,
            )
            .unwrap()
            .into_string();

            self.put(
                "/latest".into(),
                json!({ "tag_name": tag, "assets": [
                    { "name": name }, { "name": format!("{name}.sig") }
                ] })
                .to_string()
                .into_bytes(),
            );
            self.put(
                format!("/download/{tag}/{name}.sig"),
                STANDARD.encode(signature).into_bytes(),
            );
            self.put(format!("/download/{tag}/{name}"), body);
        }

        async fn install(&self) -> Result<Option<String>, String> {
            self.console
                .install()
                .await
                .map(|s| s.version)
                .map_err(|e| e.code)
        }

        async fn run(&self, line: &str) -> (ConsoleResult, String, String) {
            let seen = Mutex::new((String::new(), String::new()));
            let result = self
                .console
                .run_for(line, Duration::from_secs(10), |o| {
                    let mut seen = seen.lock().unwrap();
                    match o.stream {
                        Stream::Stdout => seen.0.push_str(&o.text),
                        Stream::Stderr => seen.1.push_str(&o.text),
                    }
                })
                .await
                .unwrap();
            let (out, err) = seen.into_inner().unwrap();

            (result, out, err)
        }

        fn nothing_installed(&self) -> bool {
            let dir = self.dir.path().join("console");
            !self.console.status().installed
                && !dir.join("twc").exists()
                && !dir.join("twc-new").exists()
        }
    }

    #[tokio::test]
    async fn no_release_yet() {
        let rig = rig().await;

        assert_eq!(rig.install().await.unwrap_err(), "no_release");
        assert!(rig.nothing_installed());
        let missing = rig.console.run("whoami", |_| {}).await.unwrap_err();
        assert_eq!(missing.code, "not_found");
    }

    #[tokio::test]
    async fn only_a_rightly_signed_release_is_installed() {
        let rig = rig().await;
        let name = here("1.0.0").unwrap();

        // Signed for another file (the app's own bundle), or another version.
        for signed in [
            ("TekWorks-Central_1.0.0_amd64.AppImage", "1.0.0"),
            (&name, "0.9.0"),
        ] {
            rig.publish("v1.0.0", script("1.0.0"), Some(signed));
            assert_eq!(rig.install().await.unwrap_err(), "bad_signature");
            assert!(rig.nothing_installed());
        }

        // Changed after signing.
        rig.publish("v1.0.0", script("1.0.0"), None);
        rig.put(format!("/download/v1.0.0/{name}"), b"#!/bin/sh\n".to_vec());
        assert_eq!(rig.install().await.unwrap_err(), "bad_signature");

        // Another key.
        let mut other = self::rig().await;
        other.keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        other.publish("v1.0.0", script("1.0.0"), None);
        assert_eq!(other.install().await.unwrap_err(), "bad_signature");

        // Signed, but not the version it says.
        rig.publish("v1.0.0", script("0.1.0"), None);
        assert_eq!(rig.install().await.unwrap_err(), "install_failed");
        assert!(rig.nothing_installed());

        rig.publish("v1.0.0", script("1.0.0"), None);
        assert_eq!(rig.install().await.unwrap().as_deref(), Some("1.0.0"));

        // Newer replaces; older never does.
        rig.publish("v1.1.0", script("1.1.0"), None);
        assert_eq!(rig.install().await.unwrap().as_deref(), Some("1.1.0"));
        rig.publish("v1.0.0", script("1.0.0"), None);
        assert_eq!(rig.install().await.unwrap().as_deref(), Some("1.1.0"));

        // A pre-release is not installed.
        rig.publish("v2.0.0-beta.1", script("2.0.0-beta.1"), None);
        assert_eq!(rig.install().await.unwrap_err(), "no_release");
        assert_eq!(rig.console.status().version.as_deref(), Some("1.1.0"));
    }

    #[tokio::test]
    async fn runs_pass_words_and_report_how_they_ended() {
        let rig = rig().await;
        rig.publish("v1.0.0", script("1.0.0"), None);
        rig.install().await.unwrap();

        let (result, out, err) = rig.run("twc echo 'a b' $HOME ';' x").await;
        assert_eq!(result.exit_code, Some(3));
        assert_eq!(out, "[a b]\n[$HOME]\n[;]\n[x]\n");
        assert_eq!(err, "oops\n");

        let (result, out, _) = rig.run("flood").await;
        assert!(result.truncated);
        assert!(out.len() <= MAX_OUTPUT);

        // Cancel, and one at a time.
        let hang = rig.console.run("hang", |_| {});
        let stop = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let busy = rig.console.run("echo", |_| {}).await.unwrap_err();
            assert_eq!(busy.code, "busy");
            rig.console.cancel();
        };
        let (result, ()) = tokio::join!(hang, stop);
        let result = result.unwrap();
        assert!(result.cancelled);
        assert_eq!(result.exit_code, None);

        let result = rig
            .console
            .run_for("hang", Duration::from_millis(100), |_| {})
            .await
            .unwrap();
        assert!(result.timed_out);

        // The slot is free again.
        assert_eq!(rig.run("--version").await.1, "twc 1.0.0\n");
    }
}
