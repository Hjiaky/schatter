//! HTTP surface: the WebSocket endpoint, a tiny info API and the web client,
//! which is compiled into the binary.

use std::sync::Arc;

use axum::Router;
use axum::extract::{State, WebSocketUpgrade};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::get;
use rust_embed::RustEmbed;

use crate::app::App;

#[derive(RustEmbed)]
#[folder = "../client/dist"]
#[allow_missing = true]
struct Assets;

/// The client talks to other Schatter servers too, hence `connect-src *`.
/// Scripts may only come from this binary, which protects the identity key
/// kept in the browser.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
                   img-src 'self' data: blob:; media-src 'self' blob:; connect-src *; \
                   base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

const CLIENT_MISSING: &str = "<!doctype html><meta charset=utf-8><title>Schatter</title>\
    <body style=\"font-family:system-ui;max-width:40em;margin:4em auto;padding:0 1em\">\
    <h1>Schatter server is running</h1>\
    <p>This binary was built without the web client. Build it with \
    <code>pnpm --dir client install &amp;&amp; pnpm --dir client build</code> \
    and rebuild the server.</p>";

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/ws", get(ws_upgrade))
        .route("/api/info", get(info))
        .fallback(static_file)
        .with_state(app)
}

async fn ws_upgrade(State(app): State<Arc<App>>, ws: WebSocketUpgrade) -> Response {
    // No Origin check on purpose: there are no cookies or ambient credentials.
    // A connection is only as powerful as the key that signs the handshake.
    ws.max_message_size(128 * 1024)
        .max_frame_size(128 * 1024)
        .on_upgrade(move |socket| crate::ws::handle(app, socket))
}

async fn info(State(app): State<Arc<App>>) -> Response {
    (
        [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")],
        Json(app.server_info()),
    )
        .into_response()
}

async fn static_file(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let (path, file) = match Assets::get(path) {
        Some(file) if !path.is_empty() => (path, file),
        // Unknown paths fall back to the app shell.
        _ => match Assets::get("index.html") {
            Some(file) => ("index.html", file),
            None => {
                return (
                    StatusCode::OK,
                    [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                    CLIENT_MISSING,
                )
                    .into_response();
            }
        },
    };

    let mime = mime_guess::from_path(path).first_or_octet_stream();
    // Vite fingerprints everything under assets/, so it can be cached forever.
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut response = file.data.into_owned().into_response();
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(mime.as_ref()) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}
