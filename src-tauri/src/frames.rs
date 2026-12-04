//! Tool frames: the protocol they are served from, and keeping them away from
//! the app. docs/tools.md, "The sandbox".
//!
//! What stands between a tool's script and the app:
//! 1. `sandbox="allow-scripts"` (and the same in the response's CSP): an opaque
//!    origin, no storage, no popups, no top navigation.
//! 2. The response's CSP: no network, no frames, only the session's own files.
//! 3. The app's CSP `frame-src`: the frame can navigate to this protocol only.
//! 4. Tauri's invoke key, which only the top frame is given.
//! 5. Linux: the `ipc` script message handler is removed, because WebKitGTK
//!    offers it to every frame and cannot say which one called.
//! 6. Linux: preconnect and friends, which no CSP governs, are switched off.
//! 7. A tool page is never the top document, where it would be given what the
//!    app is given.
//!
//! Known gap: a `<link rel="dns-prefetch">` added by script still makes the
//! engine look the name up, so host names can carry data out. No CSP, setting or
//! feature switch stops it (`webkit_settings_set_enable_dns_prefetching` is
//! deprecated and does nothing). docs/tools.md, "The sandbox".

use tauri::http::{Method, Request, Response};
use tauri::{Runtime, UriSchemeContext, UriSchemeResponder, Url};

use crate::state::AppState;

pub const SCHEME: &str = "twtool";

/// The protocol's origin as this platform's webview spells it.
pub fn origin() -> &'static str {
    if cfg!(any(windows, target_os = "android")) {
        "http://twtool.localhost"
    } else {
        "twtool://localhost"
    }
}

pub fn is_tool_url(url: &Url) -> bool {
    url.scheme() == SCHEME || url.host_str() == Some("twtool.localhost")
}

pub fn serve<R: Runtime>(
    context: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    use tauri::Manager;

    let main = context.webview_label() == "main";
    let app = context.app_handle().clone();

    tauri::async_runtime::spawn_blocking(move || {
        let found = (main && request.method() == Method::GET)
            .then(|| app.try_state::<AppState>())
            .flatten()
            .map(|state| state.tools.serve(request.uri().path()));
        let mut response = Response::builder().status(found.as_ref().map_or(404, |f| f.status));
        let mut body = Vec::new();

        if let Some(found) = found {
            for (name, value) in found.headers {
                #[cfg(feature = "frame-probe")]
                if crate::probe::control() && name == "Content-Security-Policy" {
                    continue;
                }
                response = response.header(name, value);
            }
            body = found.body;
        }

        responder.respond(response.body(body).unwrap_or_default());
    });
}

/// Engine features that open connections no CSP governs.
#[cfg(target_os = "linux")]
const OFF: &[&str] = &[
    "LinkPreconnect",
    "LinkPreconnectEarlyHints",
    "LinkPrefetch",
    "LinkPreload",
    "SpeculationRulesPrefetch",
];

/// Linux: take away the message handler that every frame can see (the app's own
/// calls go over the `ipc:` protocol, which needs the invoke key and an
/// origin), switch off what reaches the network outside any CSP, and never let a
/// tool page become the top document.
///
/// `failed` is told if any of it could not be done; tools must not be opened
/// then.
#[cfg(target_os = "linux")]
pub fn harden(
    window: &tauri::WebviewWindow,
    failed: impl FnOnce() + Send + 'static,
) -> tauri::Result<()> {
    window.with_webview(|webview| {
        use webkit2gtk::glib::prelude::Cast;
        use webkit2gtk::{
            PolicyDecisionExt, PolicyDecisionType, ResponsePolicyDecision,
            ResponsePolicyDecisionExt, SettingsExt, URIRequestExt, UserContentManagerExt,
            WebViewExt,
        };

        let view = webview.inner();
        let manager = view.user_content_manager();
        let settings = WebViewExt::settings(&view);
        let (Some(manager), Some(settings)) = (manager, settings) else {
            tracing::error!("the webview cannot be hardened: tools are unavailable");
            return failed();
        };

        manager.unregister_script_message_handler("ipc");
        settings.set_enable_webrtc(false);
        settings.set_enable_media_stream(false);
        settings.set_enable_hyperlink_auditing(false);
        if !disable_features(&settings) {
            tracing::error!("link preconnect cannot be turned off: tools are unavailable");
            failed();
        }

        // Frames load; the same page as the main document is refused before it
        // is shown, so none of its script ever runs with the app's privileges.
        view.connect_decide_policy(|_, decision, kind| {
            let top_tool = kind == PolicyDecisionType::Response
                && decision
                    .downcast_ref::<ResponsePolicyDecision>()
                    .is_some_and(|response| {
                        response.is_main_frame_main_resource()
                            && response
                                .request()
                                .and_then(|r| r.uri())
                                .is_some_and(|uri| uri.starts_with("twtool:"))
                    });
            if top_tool {
                decision.ignore();
            }
            top_tool
        });
    })
}

/// Whether preconnect, which matters most, is now off.
#[cfg(target_os = "linux")]
fn disable_features(settings: &webkit2gtk::Settings) -> bool {
    use std::ffi::CStr;
    use webkit2gtk::glib::translate::ToGlibPtr;
    use webkit2gtk_sys as sys;

    let mut preconnect_off = false;
    // SAFETY: plain calls on a live settings object; the list is ours until
    // unref, and each identifier is a C string owned by its feature.
    unsafe {
        let raw: *mut sys::WebKitSettings = settings.to_glib_none().0;
        let list = sys::webkit_settings_get_all_features();
        for i in 0..sys::webkit_feature_list_get_length(list) {
            let feature = sys::webkit_feature_list_get(list, i);
            let name = CStr::from_ptr(sys::webkit_feature_get_identifier(feature));
            if let Ok(name) = name.to_str()
                && OFF.contains(&name)
            {
                sys::webkit_settings_set_feature_enabled(raw, feature, 0);
                if name == "LinkPreconnect" {
                    preconnect_off = sys::webkit_settings_get_feature_enabled(raw, feature) == 0;
                }
            }
        }
        sys::webkit_feature_list_unref(list);
    }

    preconnect_off
}

#[cfg(not(target_os = "linux"))]
pub fn harden(
    _window: &tauri::WebviewWindow,
    _failed: impl FnOnce() + Send + 'static,
) -> tauri::Result<()> {
    Ok(())
}
