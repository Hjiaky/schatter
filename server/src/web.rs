//! HTTP surface: the WebSocket endpoint, a tiny info API and the web client,
//! which is compiled into the binary.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, put};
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
                   img-src 'self' data: blob: https: http:; media-src 'self' blob:; connect-src *; \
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
        .route("/api/avatar/{hash}", get(avatar))
        .route("/api/file/{hash}", get(avatar))
        .route(
            "/api/upload/{ticket}",
            put(upload)
                .options(upload_options)
                .layer(DefaultBodyLimit::max(crate::proto::UPLOAD_CHUNK)),
        )
        .fallback(static_file)
        .with_state(app)
}

/// The client address a trusted reverse proxy reports: the last entry of
/// X-Forwarded-For, which is the one that proxy wrote itself. Entries
/// before it are whatever the client sent.
fn forwarded_ip(headers: &HeaderMap) -> Option<IpAddr> {
    let last = headers.get_all("x-forwarded-for").iter().next_back()?;
    let entry = last.to_str().ok()?.rsplit(',').next()?.trim();
    Some(entry.parse::<IpAddr>().ok()?.to_canonical())
}

async fn ws_upgrade(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    // Behind a proxy the connection limit per address cannot be applied
    // when the connection is accepted, so it is applied here. A request
    // without the header did not come through the proxy and is not counted.
    let forwarded = forwarded_ip(&headers).filter(|_| app.cfg.trust_proxy);
    // Who is connecting, as well as we know: behind a proxy that is not
    // trusted to say, nobody in particular.
    let ip = match app.cfg.behind_proxy() {
        true => forwarded,
        false => Some(peer.ip().to_canonical()),
    };
    let admission = match (&app.ws_limits, forwarded) {
        (Some(limits), Some(ip)) => match limits.admit(ip) {
            Some(admission) => Some(admission),
            None => return StatusCode::TOO_MANY_REQUESTS.into_response(),
        },
        _ => None,
    };
    // No Origin check on purpose: there are no cookies or ambient credentials.
    // A connection is only as powerful as the key that signs the handshake.
    ws.max_message_size(crate::proto::MAX_FRAME_LEN)
        .max_frame_size(crate::proto::MAX_FRAME_LEN)
        .on_upgrade(move |socket| async move {
            crate::ws::handle(app, socket, ip).await;
            drop(admission);
        })
}

async fn info(State(app): State<Arc<App>>) -> Response {
    (
        [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")],
        Json(app.server_info()),
    )
        .into_response()
}

/// An uploaded file (a picture, a sound of the soundboard), named by the
/// hash of its content: whoever asks has to have been told the hash, and
/// what it names never changes. Only pictures and sounds of known formats
/// are ever stored (`ws.rs`, `media.rs`), and none is served as a document.
async fn avatar(State(app): State<Arc<App>>, Path(hash): Path<String>) -> Response {
    let found = if crate::auth::is_hex(&hash, 64) {
        app.db.avatar(&hash).ok().flatten()
    } else {
        None
    };
    let Some((mime, data)) = found else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut response = data.into_response();
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&mime) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // The client shows pictures and fetches sounds of every server it is
    // connected to, from whatever address it was loaded. Nothing here depends
    // on who asks.
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("cross-origin"),
    );
    response
}

#[derive(serde::Deserialize)]
struct At {
    at: u64,
}

/// One piece of an upload. The ticket in the address is the only credential,
/// so any origin may send it.
async fn upload(
    State(app): State<Arc<App>>,
    Path(ticket): Path<String>,
    Query(At { at }): Query<At>,
    body: Bytes,
) -> Response {
    use crate::files::Piece;
    let cors = [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")];
    match app
        .tickets
        .put(&app.files, &app.db, &ticket, at, &body)
        .await
    {
        Piece::Stored => (StatusCode::NO_CONTENT, cors).into_response(),
        Piece::Done => (StatusCode::CREATED, cors).into_response(),
        Piece::WrongOffset(at) => (
            StatusCode::CONFLICT,
            cors,
            Json(serde_json::json!({ "at": at })),
        )
            .into_response(),
        Piece::Mismatch => (StatusCode::UNPROCESSABLE_ENTITY, cors).into_response(),
        Piece::Unknown => (StatusCode::NOT_FOUND, cors).into_response(),
    }
}

async fn upload_options() -> Response {
    (
        StatusCode::NO_CONTENT,
        [
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            (header::ACCESS_CONTROL_ALLOW_METHODS, "PUT, OPTIONS"),
            (header::ACCESS_CONTROL_ALLOW_HEADERS, "content-type"),
            (header::ACCESS_CONTROL_MAX_AGE, "86400"),
        ],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_address_is_the_one_the_proxy_wrote() {
        let mut headers = HeaderMap::new();
        assert_eq!(forwarded_ip(&headers), None);
        // The client claimed 1.1.1.1; the proxy appended who really connected.
        headers.append("x-forwarded-for", "1.1.1.1, 203.0.113.7".parse().unwrap());
        assert_eq!(forwarded_ip(&headers), "203.0.113.7".parse().ok());
        // A second header line comes after the first.
        headers.append("x-forwarded-for", "2001:db8::1".parse().unwrap());
        assert_eq!(forwarded_ip(&headers), "2001:db8::1".parse().ok());
        headers.append("x-forwarded-for", "not an address".parse().unwrap());
        assert_eq!(forwarded_ip(&headers), None);
    }
}
