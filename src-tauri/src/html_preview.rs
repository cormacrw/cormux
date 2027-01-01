//! HTML an agent shows from its reply (a fenced `html-preview` block), run live in a frame.
//!
//! The app's own CSP allows no frames and no inline script, and a `srcdoc` or `blob:` frame
//! would inherit it. So a preview is a document of its own, served on this scheme with a CSP
//! of its own: scripts run, but in a sandbox with an opaque origin, away from the app's IPC,
//! DOM and files. The app's `frame-src` names only this scheme, which also stops a preview
//! from navigating its frame anywhere else.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

use tauri::http::{Response, StatusCode, Uri, header};

pub const SCHEME: &str = "cormux-preview";

/// How many documents stay loadable. The webview asks again each time a preview mounts, so
/// this only has to cover what is on screen.
const KEPT: usize = 64;

/// Inline script and style, and anything over https. Not the app (`tauri:`, `ipc:`, `asset:`),
/// other previews, or plain http.
const CSP: &str = "default-src https: data: blob: 'unsafe-inline' 'unsafe-eval'; \
                   form-action 'none'; sandbox allow-scripts";

/// The documents the webview has asked to show, newest last.
#[derive(Default)]
pub struct HtmlPreviews(Mutex<VecDeque<(String, Arc<str>)>>);

impl HtmlPreviews {
    /// Keeps `html` loadable and returns its id, the same for the same document.
    fn keep(&self, html: String) -> String {
        let mut hasher = DefaultHasher::new();
        html.hash(&mut hasher);
        let id = format!("{:016x}", hasher.finish());
        let mut kept = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        kept.retain(|(known, _)| *known != id);
        kept.push_back((id.clone(), html.into()));
        if kept.len() > KEPT {
            kept.pop_front();
        }
        id
    }

    fn get(&self, id: &str) -> Option<Arc<str>> {
        let kept = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        kept.iter()
            .find(|(known, _)| known == id)
            .map(|(_, html)| html.clone())
    }
}

/// Keeps a preview document and returns the URL a sandboxed frame loads it from.
#[tauri::command]
#[specta::specta]
pub fn html_preview_url(html: String, previews: tauri::State<'_, HtmlPreviews>) -> String {
    format!("{SCHEME}://localhost/{}", previews.keep(html))
}

/// Answers a request on the preview scheme.
pub fn respond(previews: &HtmlPreviews, uri: &Uri) -> Response<Vec<u8>> {
    let found = previews.get(uri.path().trim_start_matches('/'));
    let (status, body) = match &found {
        Some(html) => (StatusCode::OK, html.as_bytes().to_vec()),
        None => (StatusCode::NOT_FOUND, Vec::new()),
    };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CONTENT_SECURITY_POLICY, CSP)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store")
        .body(body)
        .expect("static headers are valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(id: &str) -> Uri {
        format!("{SCHEME}://localhost/{id}").parse().unwrap()
    }

    #[test]
    fn a_kept_document_is_served_sandboxed() {
        let previews = HtmlPreviews::default();
        let id = previews.keep("<b>hi</b>".into());
        assert_eq!(previews.keep("<b>hi</b>".into()), id);

        let response = respond(&previews, &uri(&id));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.body(), b"<b>hi</b>");
        let csp = response.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(csp.contains("sandbox allow-scripts"));
        assert!(!csp.contains("allow-same-origin"));

        assert_eq!(
            respond(&previews, &uri("unknown")).status(),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn only_the_newest_documents_stay() {
        let previews = HtmlPreviews::default();
        let first = previews.keep("0".into());
        // Asked for again, so it is the newest and outlives the ones after it.
        let ids: Vec<String> = (1..KEPT).map(|n| previews.keep(n.to_string())).collect();
        previews.keep("0".into());
        previews.keep("one more".into());
        assert!(previews.get(&first).is_some());
        assert!(previews.get(&ids[0]).is_none());
        assert!(previews.get(&ids[1]).is_some());
    }

    #[test]
    fn the_app_frames_only_this_scheme() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        for key in ["csp", "devCsp"] {
            let csp = conf["app"]["security"][key].as_str().unwrap();
            assert!(csp.contains(&format!("frame-src {SCHEME}:;")), "{key}");
        }
    }
}
