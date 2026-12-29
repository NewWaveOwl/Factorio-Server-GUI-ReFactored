use super::*;
use axum::{
    Json, Router,
    body::Body,
    extract::{Path as Route, State as Context, WebSocketUpgrade, ws::Message},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::io::Write;
use tokio::sync::Mutex;
use tokio_util::io::ReaderStream;

type Failure = (StatusCode, &'static str);
type Reply = Result<Response, Failure>;
fn fail(e: &'static str) -> Failure {
    (StatusCode::BAD_REQUEST, e)
}
#[derive(Clone)]
struct App {
    worker: Arc<Workshop>,
    admin: String,
    host: String,
    gate: Arc<Mutex<()>>,
}
impl App {
    fn host(&self, h: &HeaderMap) -> Result<(), Failure> {
        if h.get(header::HOST).is_none_or(|v| v != self.host.as_str())
            || h.get(header::ORIGIN)
                .is_some_and(|v| v != &format!("http://{}", self.host))
        {
            return Err((StatusCode::FORBIDDEN, "local origin required"));
        }
        Ok(())
    }
    fn authorize(&self, h: &HeaderMap) -> Result<(), Failure> {
        self.host(h)?;
        if h.get("x-workshop")
            .is_some_and(|v| v == self.admin.as_str())
        {
            Ok(())
        } else {
            Err((
                StatusCode::UNAUTHORIZED,
                "local administrator token required",
            ))
        }
    }
    fn begin(&self) -> Result<tokio::sync::OwnedMutexGuard<()>, Failure> {
        let guard = self
            .gate
            .clone()
            .try_lock_owned()
            .map_err(|_| (StatusCode::CONFLICT, BUSY))?;
        if self.worker.root.join("pending.json").exists() {
            return Err(fail("restart to recover transaction"));
        }
        self.worker.cancel.send_replace(false);
        Ok(guard)
    }
    fn done(&self) {
        self.worker.progress.send_replace(json!({"phase":"idle"}));
    }
}
async fn command(
    Context(app): Context<App>,
    h: HeaderMap,
    Json(request): Json<commands::Request>,
) -> Reply {
    app.authorize(&h)?;
    let guard = app.begin()?;
    // Finish commit or recovery even when the browser disconnects.
    tokio::spawn(async move {
        let _guard = guard;
        let result = app.worker.command(request).await;
        app.done();
        result.map(|v| Json(v).into_response()).map_err(fail)
    })
    .await
    .map_err(|_| fail(IO))?
}
async fn upload(
    Context(app): Context<App>,
    h: HeaderMap,
    Route((id, rev, kind)): Route<(String, u64, String)>,
    body: Body,
) -> Reply {
    use futures_util::StreamExt;
    app.authorize(&h)?;
    let _guard = app.begin()?;
    let mut tmp = tempfile::NamedTempFile::new_in(&app.worker.root).map_err(|_| fail(IO))?;
    let mut stream = body.into_data_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|_| fail(IO))?;
        total += bytes.len() as u64;
        if total > 4 << 30 {
            return Err(fail("upload exceeds size limit"));
        }
        app.worker.event(&id, "uploading", total).map_err(fail)?;
        tmp.write_all(&bytes).map_err(|_| fail(IO))?;
    }
    let result = app.worker.upload(&id, rev, &kind, tmp.path());
    app.done();
    result.map(|v| Json(v).into_response()).map_err(fail)
}
async fn cancel(Context(app): Context<App>, h: HeaderMap) -> Reply {
    app.authorize(&h)?;
    app.worker.cancel.send_replace(true);
    Ok(StatusCode::ACCEPTED.into_response())
}
async fn snapshot(Context(app): Context<App>, h: HeaderMap, Route(id): Route<String>) -> Reply {
    app.authorize(&h)?;
    let state = app.worker.read().map_err(fail)?;
    Ok(Json(app.worker.view(&state, &id).map_err(fail)?).into_response())
}
async fn servers(Context(app): Context<App>, h: HeaderMap) -> Reply {
    app.authorize(&h)?;
    let state = app.worker.read().map_err(fail)?;
    Ok(Json(json!(state.servers.keys().collect::<Vec<_>>())).into_response())
}
async fn summary(Context(app): Context<App>, h: HeaderMap, Route(id): Route<String>) -> Reply {
    if app.authorize(&h).is_err() {
        app.host(&h)?;
        let viewers = app.worker.viewers.lock().map_err(|_| fail(IO))?;
        if viewers
            .get(&id)
            .is_none_or(|key| h.get("x-workshop").is_none_or(|v| v != key.as_str()))
        {
            return Err((StatusCode::UNAUTHORIZED, "viewer token required"));
        }
    }
    let state = app.worker.read().map_err(fail)?;
    Ok(Json(app.worker.summary(&state, &id).map_err(fail)?).into_response())
}
async fn progress(Context(app): Context<App>, h: HeaderMap, ws: WebSocketUpgrade) -> Reply {
    app.host(&h)?;
    if h.get(header::SEC_WEBSOCKET_PROTOCOL)
        .is_none_or(|v| v != app.admin.as_str())
    {
        return Err((StatusCode::UNAUTHORIZED, BAD));
    }
    let mut events = app.worker.progress.subscribe();
    Ok(ws
        .protocols([app.admin])
        .on_upgrade(move |mut socket| async move {
            loop {
                let data = events.borrow_and_update().to_string();
                if socket.send(Message::Text(data.into())).await.is_err() {
                    break;
                }
                tokio::select! {
                    r=events.changed()=>if r.is_err(){break},
                    _=socket.recv()=>break,
                }
            }
        }))
}
async fn export(
    Context(app): Context<App>,
    h: HeaderMap,
    Route((kind, name)): Route<(String, String)>,
) -> Reply {
    app.authorize(&h)?;
    let state = app.worker.read().map_err(fail)?;
    let m = match kind.as_str() {
        "pack" => state.packs.get(&name).ok_or(fail(BAD))?,
        "server" => &state.server(&name).map_err(fail)?.installed,
        _ => return Err(fail(BAD)),
    };
    let files = state.export_files(m).map_err(fail)?;
    download(&app.worker, &state, m, &files)
}
fn download(w: &Workshop, state: &State, m: &Manifest, files: &Map<String>) -> Reply {
    let file = w.export(state, m, files).map_err(fail)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip"),
            (header::CONTENT_DISPOSITION, "attachment; filename=mods.zip"),
        ],
        Body::from_stream(ReaderStream::new(tokio::fs::File::from_std(file))),
    )
        .into_response())
}
async fn share(Context(app): Context<App>, h: HeaderMap, Route(key): Route<String>) -> Reply {
    app.host(&h)?;
    let state = app.worker.read().map_err(fail)?;
    let (m, share) = state
        .shared_packs
        .iter()
        .find(|(_, share)| share.key == key)
        .and_then(|(name, share)| state.packs.get(name).map(|m| (m, share)))
        .ok_or((StatusCode::NOT_FOUND, "unknown share"))?;
    download(&app.worker, &state, m, &share.files)
}
async fn ui(uri: axum::http::Uri) -> Reply {
    macro_rules! asset {
        ($name:literal) => {
            include_bytes!(concat!(env!("OUT_DIR"), "/", $name)).as_slice()
        };
    }
    let (mime, data) = match uri.path() {
        "/" => ("text/html; charset=utf-8", asset!("index.html")),
        "/workshop.css" => ("text/css", asset!("workshop.css")),
        "/workshop.js" => ("text/javascript", asset!("workshop.js")),
        "/workshop_bg.wasm" => ("application/wasm", asset!("workshop_bg.wasm")),
        _ => return Err((StatusCode::NOT_FOUND, BAD)),
    };
    if data.is_empty() {
        return Err((
            StatusCode::NOT_FOUND,
            "API build. Run python crates/web/workshop/build.py for the embedded UI.",
        ));
    }
    Ok(([(header::CONTENT_TYPE, mime)], data).into_response())
}

async fn protect_response(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    headers.insert(header::X_FRAME_OPTIONS, "DENY".parse().unwrap());
    headers.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    let csp = concat!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; ",
        "connect-src 'self' ws://127.0.0.1:*; frame-ancestors 'none'; base-uri 'none'"
    );
    headers.insert(header::CONTENT_SECURITY_POLICY, csp.parse().unwrap());
    response
}

pub(super) async fn run(worker: Arc<Workshop>) -> Check<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| IO)?;
    let host = listener.local_addr().map_err(|_| IO)?.to_string();
    let admin = token()?;
    let app = App {
        worker,
        admin: admin.clone(),
        host: host.clone(),
        gate: Default::default(),
    };
    let router = Router::new()
        .route("/api/servers", get(servers))
        .route("/api/servers/{id}", get(snapshot))
        .route("/api/summary/{id}", get(summary))
        .route("/api/command", post(command))
        .route("/api/cancel", post(cancel))
        .route("/api/upload/{id}/{revision}/{kind}", post(upload))
        .route("/api/export/{kind}/{name}", get(export))
        .route("/share/{key}", get(share))
        .route("/ws", get(progress))
        .fallback(get(ui))
        .with_state(app)
        .layer(axum::middleware::map_response(protect_response));
    println!("http://{host}/#{admin}");
    axum::serve(listener, router).await.map_err(|_| IO)
}
