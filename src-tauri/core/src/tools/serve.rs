//! What the tool protocol serves: only the files of the session's own tool (and
//! the add-ons in its frame), under a policy that leaves the page no network.
//!
//! With no `connect-src` a page cannot `fetch` its own `.wasm`, so its bytes are
//! also served as a script module (`~wasm/<path>`), which `script-src` allows.

use std::fs;

use base64::Engine as _;

use super::{Entry, Tools};

const SDK: &str = include_str!("../../../../sdk/tekworks.js");
const SDK_PATH: &str = "~sdk/tekworks.js";
const WASM_PREFIX: &str = "~wasm/";

#[derive(Debug, Clone)]
pub struct FrameResponse {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

/// The policy of every response. Sources name this session's own folder, so a
/// page cannot load anything of another tool's even knowing where it is, and
/// `sandbox` keeps the origin opaque even if the page is ever loaded without
/// the frame's attribute.
fn policy(origin: &str, session: &str) -> String {
    let own = format!("{origin}/{session}/");

    format!(
        "default-src 'none'; script-src {own} 'wasm-unsafe-eval'; style-src {own} 'unsafe-inline'; \
         img-src {own} data: blob:; font-src {own} data:; media-src {own}; \
         connect-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; \
         object-src 'none'; manifest-src 'none'; base-uri 'none'; form-action 'none'; \
         webrtc 'block'; sandbox allow-scripts"
    )
}

fn content_type(path: &str) -> &'static str {
    let extension = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());

    match extension.as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn percent_decode(path: &str) -> Option<String> {
    let mut out = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();

    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }

    String::from_utf8(out).ok()
}

/// A module whose default export is `bytes`.
fn bytes_module(bytes: &[u8]) -> Vec<u8> {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);

    format!(
        "const s = atob(\"{data}\");\n\
         const b = new Uint8Array(s.length);\n\
         for (let i = 0; i < s.length; i++) b[i] = s.charCodeAt(i);\n\
         export default b;\n"
    )
    .into_bytes()
}

/// Add the SDK before anything of the tool's, and each add-on after it.
fn inject(html: &str, session: &str, addons: &[(String, Entry)]) -> String {
    let lower = html.to_ascii_lowercase();
    // After `<head>`, else after the doctype, else at the start.
    let after = |open: &str| {
        let at = lower
            .match_indices(open)
            .map(|(i, _)| i)
            .find(|i| lower[i + open.len()..].starts_with(['>', ' ', '\t', '\r', '\n']))?;
        Some(at + lower[at..].find('>')? + 1)
    };
    let head = after("<head").or_else(|| after("<!doctype")).unwrap_or(0);
    // `defer` runs in document order after the tool's own deferred and module
    // scripts, so the tool is there when an add-on arrives.
    let scripts: String = addons
        .iter()
        .filter_map(|(id, e)| {
            let entry = &e.manifest.addon.as_ref()?.entry;
            Some(format!(
                "<script defer src=\"/{session}/~addon/{id}/{}\"></script>",
                entry.replace('&', "&amp;").replace(' ', "%20")
            ))
        })
        .collect();
    let end = lower.rfind("</body>").unwrap_or(html.len()).max(head);
    let sdk = format!("<script src=\"/{session}/{SDK_PATH}\"></script>");

    format!(
        "{}{sdk}{}{scripts}{}",
        &html[..head],
        &html[head..end],
        &html[end..]
    )
}

impl Tools {
    /// Answer a request for `/<session>/<path>`.
    pub fn serve(&self, path: &str) -> FrameResponse {
        let mut parts = path.trim_start_matches('/').splitn(2, '/');
        let session = parts.next().unwrap_or("");
        let rest = parts.next().and_then(percent_decode).unwrap_or_default();
        // Only ever our own hex ids go into the policy.
        let known = session.len() == 32 && session.bytes().all(|b| b.is_ascii_hexdigit());
        let found = known.then(|| self.file(session, &rest)).flatten();
        let (status, kind, body) = match found {
            Some((kind, body)) => (200, kind, body),
            None => (404, "text/plain; charset=utf-8", b"Not found".to_vec()),
        };
        let csp = if known {
            policy(&self.frame_origin, session)
        } else {
            "default-src 'none'; sandbox".to_string()
        };

        FrameResponse {
            status,
            headers: vec![
                ("Content-Type", kind.to_string()),
                ("Content-Security-Policy", csp),
                ("X-Content-Type-Options", "nosniff".to_string()),
                ("Referrer-Policy", "no-referrer".to_string()),
                ("Cache-Control", "no-store".to_string()),
                // Module scripts and fonts are fetched in CORS mode from the
                // opaque origin. Reading them still needs the session id.
                ("Access-Control-Allow-Origin", "*".to_string()),
                ("X-DNS-Prefetch-Control", "off".to_string()),
            ],
            body,
        }
    }

    fn file(&self, session: &str, path: &str) -> Option<(&'static str, Vec<u8>)> {
        let (tool, addons) = self.session(session).ok()?;

        if path == SDK_PATH {
            let points: Vec<&str> = tool
                .manifest
                .extension_points
                .iter()
                .map(|p| p.id.as_str())
                .collect();
            let config = serde_json::json!({ "extensionPoints": points });
            let body = format!("window.__tekworks = {config};\n{SDK}");
            return Some((content_type(path), body.into_bytes()));
        }

        let (path, as_module) = match path.strip_prefix(WASM_PREFIX) {
            // Only ever a `.wasm` file: nothing else becomes a script this way.
            Some(rest) if content_type(rest) == "application/wasm" => (rest, true),
            Some(_) => return None,
            None => (path, false),
        };
        let (entry, path) = match path.strip_prefix("~addon/") {
            Some(rest) => {
                let (id, path) = rest.split_once('/')?;
                (&addons.iter().find(|(a, _)| a == id)?.1, path)
            }
            None => (&tool, path),
        };
        if !super::package::valid_path(path) || !(path.starts_with("ui/") || path == "icon.png") {
            return None;
        }

        let mut file = self.folder(entry);
        // Nothing we unpack is a link; refuse one that appeared since.
        for part in path.split('/') {
            file.push(part);
            if fs::symlink_metadata(&file).ok()?.file_type().is_symlink() {
                return None;
            }
        }
        if !file.is_file() {
            return None;
        }
        let mut body = fs::read(file).ok()?;

        if as_module {
            return Some(("text/javascript; charset=utf-8", bytes_module(&body)));
        }
        if tool.manifest.entry.as_deref() == Some(path) && entry.folder == tool.folder {
            body = inject(&String::from_utf8_lossy(&body), session, &addons).into_bytes();
        }

        Some((content_type(path), body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sdk_goes_first_and_cannot_be_misplaced() {
        let sdk = "<script src=\"/s/~sdk/tekworks.js\"></script>";

        assert_eq!(
            inject("<!doctype html><head></head><body>x</body>", "s", &[]),
            format!("<!doctype html><head>{sdk}</head><body>x</body>")
        );
        // `<header>` is not `<head>`.
        assert_eq!(
            inject("<!DOCTYPE html><header></header>", "s", &[]),
            format!("<!DOCTYPE html>{sdk}<header></header>")
        );
        assert_eq!(inject("hi", "s", &[]), format!("{sdk}hi"));
    }

    #[test]
    fn decoding_refuses_broken_escapes() {
        assert_eq!(percent_decode("ui/a%20b").as_deref(), Some("ui/a b"));
        assert_eq!(percent_decode("ui/%2e%2e/x").as_deref(), Some("ui/../x"));
        assert_eq!(percent_decode("ui/%"), None);
        assert_eq!(percent_decode("ui/%+1"), None);
    }
}
