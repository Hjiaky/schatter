//! HTTP surface: the WebSocket endpoint, a tiny info API and the web client,
//! which is compiled into the binary.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, put};
use rust_embed::RustEmbed;

use crate::app::App;

#[derive(RustEmbed)]
#[folder = "../client/dist"]
#[allow_missing = true]
struct Assets;

/// The build of the embedded web client, as the client itself knows it
/// (`client/vite.config.ts` writes both from one value).
pub fn client_build() -> Option<String> {
    let file = Assets::get("build.txt")?;
    Some(std::str::from_utf8(&file.data).ok()?.trim().to_owned())
}

/// The client talks to other Schatter servers too, hence `connect-src *`.
/// Scripts may only come from this binary, which protects the identity key
/// kept in the browser. `wasm-unsafe-eval` lets the page compile WebAssembly
/// (the voice detector of the gate, also from this binary); it does not allow
/// `eval` or any other way of turning text into script.
const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
                   img-src 'self' data: blob: https: http:; media-src 'self' blob: https: http:; connect-src *; \
                   base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

const CLIENT_MISSING: &str = "<!doctype html><meta charset=utf-8><title>Schatter</title>\
    <body style=\"font-family:system-ui;max-width:40em;margin:4em auto;padding:0 1em\">\
    <h1>Schatter server is running</h1>\
    <p>This binary was built without the web client. Build it with \
    <code>pnpm --dir client install &amp;&amp; pnpm --dir client build</code> \
    and rebuild the server.</p>";

/// Sent with every answer when the server holds a certificate a browser
/// trusts: a browser that has been here once never again tries the address
/// over plain HTTP. Not for subdomains, which may be anyone's; not with a
/// self-signed certificate, for which browsers ignore it anyway.
const HSTS: &str = "max-age=31536000";

async fn strict_transport(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static(HSTS),
    );
    response
}

pub fn router(app: Arc<App>) -> Router {
    use crate::config::TlsMode;
    let trusted_tls = matches!(app.cfg.tls_mode(), TlsMode::Files { .. } | TlsMode::Acme);
    let router = routes(app);
    if trusted_tls {
        router.layer(axum::middleware::map_response(strict_transport))
    } else {
        router
    }
}

fn routes(app: Arc<App>) -> Router {
    Router::new()
        .route("/ws", get(ws_upgrade))
        .route("/api/info", get(info))
        .route("/api/tls", get(vouch))
        .route("/api/avatar/{hash}", get(avatar))
        .route("/api/file/{hash}", get(avatar))
        .route("/f/{hash}/{name}", get(download))
        .route("/desktop/", get(desktop))
        .route("/desktop/{*file}", get(desktop))
        .route(
            "/api/upload/{ticket}",
            // The size of a piece is held to where it is read (`upload`).
            put(upload).options(upload_options),
        )
        .fallback(static_file)
        .layer(axum::middleware::from_fn_with_state(app.clone(), counted))
        .with_state(app)
}

/// Too many requests: said so that a page from another address can read
/// it, as it can read the answer it asked for.
fn too_many() -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            (header::RETRY_AFTER, "1"),
        ],
    )
        .into_response()
}

/// Counts each request against its address before anything is done for it
/// ([`crate::limits::HTTP_PER_MINUTE`]). Needs no login, so it has to hold
/// for whoever asks: a connection that is kept open can ask as often as
/// it likes, and several of the answers read the database.
async fn counted(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    // A piece of an upload is not counted here: it is read only for a
    // ticket a member was given, and what a member uploads has budgets of
    // its own. A large file is a great many pieces.
    let upload = request.uri().path().starts_with("/api/upload/");
    if app.cfg.counts_http() && !upload {
        // Behind a trusted proxy: who the proxy says is asking; a request
        // that does not say is counted as whoever sent it.
        let from = app
            .cfg
            .trust_proxy
            .then(|| forwarded_ip(request.headers()))
            .flatten()
            .unwrap_or_else(|| peer.ip().to_canonical());
        if !app.http.allow(from) {
            // Readable from another origin, like the answers it stands
            // in for: a page elsewhere is to see a refusal, not a
            // connection that failed.
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")],
                "Too many requests.",
            )
                .into_response();
        }
    }
    next.run(request).await
}

/// The client address a trusted reverse proxy reports: the last entry of
/// X-Forwarded-For, which is the one that proxy wrote itself. Entries
/// before it are whatever the client sent.
fn forwarded_ip(headers: &HeaderMap) -> Option<IpAddr> {
    let last = headers.get_all("x-forwarded-for").iter().next_back()?;
    // Only the last entry is read as text: a byte that is none in front of
    // it is the client's doing, and must not hide what the proxy wrote.
    let entry = last.as_bytes().rsplit(|b| *b == b',').next()?;
    let entry = std::str::from_utf8(entry).ok()?.trim();
    // Some proxies add the port: `203.0.113.7:4711`, `[2001:db8::1]:4711`.
    let ip = entry
        .parse::<IpAddr>()
        .or_else(|_| entry.parse::<SocketAddr>().map(|addr| addr.ip()))
        .ok()?;
    Some(ip.to_canonical())
}

async fn ws_upgrade(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    // Behind a trusted proxy: who the proxy says is connecting.
    let said = app
        .cfg
        .trust_proxy
        .then(|| forwarded_ip(&headers))
        .flatten();
    // The connection limit per address cannot be applied when the
    // connection is accepted then, so it is applied here. A request that
    // does not say whom it is for (it did not come through the proxy, or
    // the proxy does not set the header) is counted as whoever sent it:
    // leaving the header out must not be a way to go uncounted.
    let counted = app.cfg.trust_proxy.then(|| {
        said.unwrap_or_else(|| {
            static WARNED: std::sync::Once = std::sync::Once::new();
            WARNED.call_once(|| {
                tracing::warn!(
                    "--trust-proxy is set, but a connection came without a usable \
                     X-Forwarded-For header. Such connections are counted as {}, and bans \
                     of an address and the join limit per address cannot apply to them.",
                    peer.ip()
                );
            });
            peer.ip().to_canonical()
        })
    });
    // Who is connecting, as well as we know, for bans of an address and the
    // limit on joins: behind a proxy, only what the proxy said. Its own
    // address is nobody's, and banning it would ban everyone. An IPv6
    // address stands for its network, as where connections are counted: a
    // ban one could step around by taking the next of 2^64 addresses would
    // be none.
    let ip = match app.cfg.behind_proxy() {
        true => said,
        false => Some(peer.ip().to_canonical()),
    }
    .map(crate::limits::group);
    let admission = match (&app.ws_limits, counted) {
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
        // Room for a frame is made when one that size arrives, not for
        // every connection beforehand: by default each would hold 128 kB
        // from the moment it is opened, said `hello` or not.
        .read_buffer_size(8 * 1024)
        .write_buffer_size(8 * 1024)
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

#[derive(serde::Deserialize)]
struct NonceQuery {
    #[serde(default)]
    nonce: String,
}

/// The server's key vouches for the certificate it shows, over a number of
/// the client's, for apps that take that in place of an authority's word.
/// Where something else ends TLS there is nothing it could vouch for.
async fn vouch(State(app): State<Arc<App>>, Query(q): Query<NonceQuery>) -> Response {
    if !crate::auth::is_hex(&q.nonce, 64) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(certificate) = app.certificate.get() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let sig = app
        .key
        .sign(&schatter_proto::tls_payload(&q.nonce, &certificate));
    Json(serde_json::json!({ "server": app.key.id(), "sig": sig })).into_response()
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
struct KeyQuery {
    #[serde(default)]
    k: String,
}

/// Every refusal is the same bare 404: it must not tell whether a file exists.
/// A page from another address may read it, as it may read the file.
fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")],
    )
        .into_response()
}

/// The bytes of one `bytes=a-b`, `a-` or `-n` range; `None` for anything else
/// (several ranges, other units, nothing satisfiable), which gets the whole file.
fn byte_range(header: Option<&HeaderValue>, size: u64) -> Option<(u64, u64)> {
    let spec = header?.to_str().ok()?.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a, b) {
        ("", n) => (
            size.checked_sub(n.parse().ok().filter(|n| *n > 0)?)?,
            size - 1,
        ),
        (a, "") => (a.parse().ok()?, size.checked_sub(1)?),
        (a, b) => (
            a.parse().ok()?,
            b.parse::<u64>().ok()?.min(size.checked_sub(1)?),
        ),
    };
    (start <= end && end < size).then_some((start, end))
}

/// `name` as `filename*=` value: every byte outside the unreserved set is
/// escaped, so nothing in it can end the header or the parameter.
fn content_disposition(inline: bool, name: &str) -> String {
    let mut out = String::from(if inline { "inline" } else { "attachment" });
    if crate::ws::valid_file_name(name) {
        out.push_str("; filename*=UTF-8''");
        for b in name.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b'~' => {
                    out.push(b as char)
                }
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
    }
    out
}

/// How long a browser may keep a download. The bytes never change, but the
/// address holds a key that ends and access that can be taken away: a
/// browser on a shared computer keeps the file no longer than a key lives
/// after its last session (`app.rs`), not for a year.
const DOWNLOAD_CACHE_SECS: i64 = 600;

/// The name to save a download under: that of the newest attachment of
/// it the member may see (`seen` is newest first). A thumbnail has none
/// of its own, and is saved under no name.
fn stored_name(seen: &[(String, Option<String>)]) -> &str {
    seen.iter()
        .find_map(|(_, name)| name.as_deref())
        .unwrap_or("")
}

/// A file's bytes, for a member who may view a channel it is in. The key
/// names the member. The name in the address is not used: whoever made the
/// link chose it, and the save dialog gets the name the file was attached
/// under instead (see [`stored_name`]).
async fn download(
    State(app): State<Arc<App>>,
    path: Result<Path<(String, String)>, axum::extract::rejection::PathRejection>,
    query: Result<Query<KeyQuery>, axum::extract::rejection::QueryRejection>,
    headers: HeaderMap,
) -> Response {
    use crate::app::Perm;
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let (Ok(Path((hash, _))), Ok(Query(KeyQuery { k }))) = (path, query) else {
        return not_found();
    };
    if !crate::auth::is_hex(&hash, 64) {
        return not_found();
    }
    let Some(member) = app.key_owner(&k) else {
        return not_found();
    };
    // Each download is paid for by the member whose key it is: how often
    // they ask, and below, the bytes they are sent.
    let budgets = app.budgets(&member.id);
    if !budgets.downloads.take() {
        return too_many();
    }
    let seen: Vec<_> = app
        .db
        .attachments_of_blob(&hash)
        .unwrap_or_default()
        .into_iter()
        // A guest has no file of a message from before they came.
        .filter(|(channel, seq, _, _)| {
            (!app.is_guest(&member) || *seq > app.floor(&member))
                && app.allowed(&member, Perm::View, channel)
        })
        .collect();
    let may = !seen.is_empty();
    // A file that goes by itself is not kept by a browser for longer than
    // the last message with it keeps it.
    let kept = seen
        .iter()
        .map(|(_, _, _, expires)| expires.unwrap_or(i64::MAX))
        .max()
        .map_or(0, |last| last.saturating_sub(crate::db::now_ms()) / 1000)
        .clamp(0, DOWNLOAD_CACHE_SECS);
    let seen: Vec<_> = seen.into_iter().map(|(c, _, name, _)| (c, name)).collect();
    let name = stored_name(&seen);
    let Some((size, mime)) = app.db.blob(&hash).ok().flatten().filter(|_| may) else {
        return not_found();
    };
    let Ok(mut file) = tokio::fs::File::open(app.files.path(&hash)).await else {
        return not_found();
    };
    let size = size as u64;
    let range = byte_range(headers.get(header::RANGE), size);
    let (start, end) = range.unwrap_or((0, size.saturating_sub(1)));
    let len = if size == 0 { 0 } else { end - start + 1 };
    if start > 0 && file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return not_found();
    }
    // Chunks read from disk as the client takes them; never the whole file.
    // Each waits for its bytes in the member's budget: a member who keeps
    // fetching is slowed down, and a large file still arrives whole.
    let body = axum::body::Body::from_stream(futures_util::stream::unfold(
        (file, len, budgets),
        |(mut file, left, budgets)| async move {
            if left == 0 {
                return None;
            }
            let chunk = left.min(64 * 1024);
            budgets.download_bytes.acquire_n(chunk as f64).await;
            let mut buf = vec![0; chunk as usize];
            match file.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((
                        Ok::<_, std::io::Error>(Bytes::from(buf)),
                        (file, left - n as u64, budgets),
                    ))
                }
                Err(e) => Some((Err(e), (file, 0, budgets))),
            }
        },
    ));
    let mut response = Response::new(body);
    if range.is_some() {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        let h = response.headers_mut();
        if let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
            h.insert(header::CONTENT_RANGE, v);
        }
    }
    let h = response.headers_mut();
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&content_disposition(crate::media::inline(&mime), name)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(v) = HeaderValue::from_str(&format!("private, max-age={kept}")) {
        h.insert(header::CACHE_CONTROL, v);
    }
    // The address holds the member's key: nothing shown from here (a link
    // in a PDF, say) may pass it on.
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    // The page may come from another server's address; the key is the protection.
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    h.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("cross-origin"),
    );
    response
}

/// A desktop package the scan at start listed; nothing else is opened.
async fn desktop(State(app): State<Arc<App>>, path: Option<Path<String>>) -> Response {
    use tokio::io::AsyncReadExt;
    let name = path.map(|Path(n)| n).unwrap_or_default();
    let listed = app
        .desktop
        .iter()
        .chain(&app.native)
        .flat_map(|d| d.packages())
        .find(|p| p.file == name);
    let Some(package) = listed else {
        return not_found();
    };
    let path = app.cfg.data_dir.join("desktop").join(&package.file);
    // The scan listed this very file; a name swapped for a link or another
    // file since, or a file changed in place, is refused. Checked on the
    // open file, so nothing can change between the check and the read.
    let stamp = package.stamp;
    let opened = tokio::task::spawn_blocking(move || crate::desktop::open(&path, stamp)).await;
    let Ok(Some(file)) = opened else {
        return not_found();
    };
    let file = tokio::fs::File::from_std(file);
    // Chunks read from disk as the client takes them; never the whole file.
    let body =
        axum::body::Body::from_stream(futures_util::stream::unfold(file, |mut file| async {
            let mut buf = vec![0; 64 * 1024];
            match file.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok::<_, std::io::Error>(Bytes::from(buf)), file))
                }
                Err(e) => Some((Err(e), file)),
            }
        }));
    let mut response = Response::new(body);
    let h = response.headers_mut();
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(package.size));
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// How long one piece of an upload may take to arrive. Half a megabyte in
/// two minutes is 35 kbit/s.
const PIECE_WITHIN: std::time::Duration = std::time::Duration::from_secs(120);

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
    body: Body,
) -> Response {
    use crate::files::Piece;
    let cors = [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")];
    // The ticket before the body: anyone can send a request here, and only
    // who holds a ticket gets half a megabyte of memory for it.
    let reading = match app.tickets.reading(&ticket) {
        Some(Some(reading)) => reading,
        // One piece at a time: a second one is not even read.
        Some(None) => return (StatusCode::CONFLICT, cors).into_response(),
        None => {
            // Where abandoned uploads are noticed when no one begins another.
            app.tickets.expire(&app.files);
            return (StatusCode::NOT_FOUND, cors).into_response();
        }
    };
    // And not for as long as they like: a piece that trickles in holds
    // that memory and a connection.
    let read = axum::body::to_bytes(body, crate::proto::UPLOAD_CHUNK);
    let body = match tokio::time::timeout(PIECE_WITHIN, read).await {
        Ok(Ok(body)) => body,
        Ok(Err(_)) => return (StatusCode::PAYLOAD_TOO_LARGE, cors).into_response(),
        Err(_) => return (StatusCode::REQUEST_TIMEOUT, cors).into_response(),
    };
    // In a task of its own: a request is dropped when its client goes
    // away, and a piece that is half dealt with (written, but the file not
    // yet kept and recorded) would leave bytes on disk that nothing counts.
    let stored = tokio::spawn(async move {
        let _reading = reading;
        app.tickets
            .put(&app.files, &app.db, &ticket, at, &body)
            .await
    });
    match stored.await.unwrap_or(Piece::Unknown) {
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

/// Whether an unknown path is one of the server's own, under `/api/` or
/// `/f/`: a client asking for one that does not exist is told so, not
/// handed the app shell.
fn api_path(path: &str) -> bool {
    ["api", "f"]
        .iter()
        .any(|p| path == *p || path.strip_prefix(p).is_some_and(|r| r.starts_with('/')))
}

/// The page sent when the binary has no web client: static, and held to
/// as little as the page needs.
fn client_missing() -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; \
                 form-action 'none'; frame-ancestors 'none'",
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        CLIENT_MISSING,
    )
        .into_response()
}

async fn static_file(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if api_path(path) {
        return not_found();
    }
    let (path, file) = match Assets::get(path) {
        Some(file) if !path.is_empty() => (path, file),
        // Unknown paths fall back to the app shell.
        _ => match Assets::get("index.html") {
            Some(file) => ("index.html", file),
            None => return client_missing(),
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
    fn ranges_and_names() {
        let r = |s: &str| byte_range(Some(&HeaderValue::from_str(s).unwrap()), 100);
        assert_eq!(r("bytes=10-19"), Some((10, 19)));
        assert_eq!(r("bytes=90-"), Some((90, 99)));
        assert_eq!(r("bytes=-5"), Some((95, 99)));
        assert_eq!(r("bytes=90-500"), Some((90, 99)));
        for bad in [
            "bytes=1-2,5-6",
            "bytes=100-",
            "bytes=9-3",
            "bytes=-0",
            "items=1-2",
            "bytes=x-",
        ] {
            assert_eq!(r(bad), None, "{bad}");
        }
        assert_eq!(
            content_disposition(true, "größe.txt"),
            "inline; filename*=UTF-8''gr%C3%B6%C3%9Fe.txt"
        );
        assert_eq!(content_disposition(false, "a\r\nb"), "attachment");
        assert_eq!(
            content_disposition(false, "a\"b;c"),
            "attachment; filename*=UTF-8''a%22b%3Bc"
        );
    }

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
        // With the port some proxies add.
        headers.append("x-forwarded-for", "203.0.113.7:4711".parse().unwrap());
        assert_eq!(forwarded_ip(&headers), "203.0.113.7".parse().ok());
        headers.append("x-forwarded-for", "[2001:db8::1]:4711".parse().unwrap());
        assert_eq!(forwarded_ip(&headers), "2001:db8::1".parse().ok());
    }
}
