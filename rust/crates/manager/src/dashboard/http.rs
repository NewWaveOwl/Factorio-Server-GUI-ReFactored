mod actions;
mod socket;

use super::{Error, HELP, Result, feed::Feed, network::Peer, store::Store};
use axum::{
    Json, Router,
    body::Body,
    extract::{ConnectInfo, DefaultBodyLimit, Request, State},
    http::{HeaderMap, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::OsString,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::{Mutex, watch};

#[derive(Clone)]
struct Site {
    shared: Arc<Shared>,
    address: SocketAddr,
}
struct Shared {
    host: Option<Arc<super::host::Host>>,
    store: Mutex<Store>,
    reports: super::reports::Reports,
    feed: Option<PathBuf>,
    feeds: Mutex<HashMap<String, Feed>>,
    rates: Mutex<HashMap<(IpAddr, String), (u64, u32)>>,
    changed: watch::Sender<u64>,
    tls: Option<IpAddr>,
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (
            StatusCode::from_u16(self.0).unwrap(),
            Json(json!({"error":self.1})),
        )
            .into_response()
    }
}

impl Site {
    fn peer(&self, remote: SocketAddr) -> Peer {
        Peer {
            source: remote.ip(),
            destination: self.address.ip(),
        }
    }

    fn router(self) -> Router {
        Router::new()
            .route("/api/locales/{code}", get(actions::builtin))
            .route(
                "/api/v1/{instance}/locale",
                post(actions::upload).layer(DefaultBodyLimit::max(96 * 1024)),
            )
            .route("/api/v1/servers", get(actions::servers))
            .route("/api/v1/{instance}/icons/{index}", get(actions::icon))
            .route("/api/v1/{instance}/events", get(socket::subscribe))
            .route("/api/v1/{instance}/{action}", post(actions::act))
            .fallback(get(assets))
            .layer(DefaultBodyLimit::max(8192))
            .layer(middleware::from_fn_with_state(self.clone(), guard))
            .with_state(self)
    }
}

async fn guard(State(site): State<Site>, req: Request, next: Next) -> Result<Response> {
    let headers = req.headers();
    let address = site.address.to_string();
    let scheme = if site.address.ip().is_loopback() {
        "http"
    } else {
        "https"
    };
    let authority = if (scheme == "https" && site.address.port() == 443)
        || (scheme == "http" && site.address.port() == 80)
    {
        site.address.ip().to_string()
    } else {
        address
    };
    let expected = format!("{scheme}://{authority}");
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .or_else(|| req.uri().authority().map(|a| a.as_str()));
    let origin = headers.get(header::ORIGIN).and_then(|h| h.to_str().ok());
    let post = req.method() == axum::http::Method::POST;
    let upgrade = req.uri().path().ends_with("/events");
    if host != Some(authority.as_str())
        || ((post || upgrade || origin.is_some()) && origin != Some(expected.as_str()))
        || (post && headers.get("x-refactored").is_none_or(|h| h != "1"))
        || req.uri().query().is_some()
    {
        return Err(Error::DENIED);
    }
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert("referrer-policy", "no-referrer".parse().unwrap());
    Ok(response)
}

fn embedded(path: &str) -> Option<(&'static str, &'static [u8])> {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"))
}
async fn assets(uri: Uri) -> Response {
    let path = match uri.path() {
        "/" | "/play" | "/servers" => "index.html",
        value => value.trim_start_matches('/'),
    };
    let Some((mime, bytes)) = embedded(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let headers = [(header::CONTENT_TYPE, mime)];
    if path != "index.html" {
        return (headers, Body::from(bytes)).into_response();
    }
    let nonce = super::crypto::token();
    let page = String::from_utf8_lossy(bytes)
        .replace("<html lang", "<html data-manager lang")
        .replace("<script type", &format!("<script nonce=\"{nonce}\" type"));
    let policy = format!(
        "default-src 'self'; script-src 'self' 'nonce-{nonce}' 'wasm-unsafe-eval'; \
        img-src 'self' data:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'"
    );
    (headers, [("content-security-policy", policy)], page).into_response()
}

fn session(headers: &HeaderMap) -> String {
    let cookie = headers
        .get(header::COOKIE)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| {
            s.split(';')
                .find_map(|s| s.trim().strip_prefix("refactored="))
        })
        .unwrap_or_default();
    super::crypto::digest(cookie)
}

pub(super) async fn serve(
    store: Store,
    dir: &Path,
    port: u16,
    options: &[OsString],
    host: Option<Arc<super::host::Host>>,
) -> Result<Value> {
    let (feed, options) = match options {
        [flag, dir, rest @ ..] if flag == "--feed" => {
            (Some(crate::tree::source(Path::new(dir))?), rest)
        }
        _ => (None, options),
    };
    let (reports, options) = super::reports::Reports::start(&store, dir, options).await?;
    let tls = match options {
        [] => None,
        [flag, addr, cert, key] if flag == "--https" => {
            let addr: SocketAddr = addr
                .to_str()
                .and_then(|s| s.parse().ok())
                .ok_or(Error::invalid(HELP))?;
            if !addr.is_ipv4()
                || addr.ip().is_loopback()
                || addr.ip().is_unspecified()
                || addr.port() == 0
            {
                return Err(Error::invalid(
                    "Specify an individual VPN IPv4 address and port",
                ));
            }
            let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key).await?;
            // Fail before game autostart if the VPN address or port is unavailable.
            let listener = tokio::net::TcpListener::bind(addr).await?.into_std()?;
            Some((addr, axum_server::from_tcp_rustls(listener, config)?))
        }
        _ => return Err(Error::invalid(HELP)),
    };
    let local = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let address = local.local_addr()?;
    if let Some(game) = &host {
        game.begin();
    }
    let shared = Arc::new(Shared {
        host,
        store: Mutex::new(store),
        feed,
        reports,
        feeds: Mutex::default(),
        rates: Mutex::default(),
        changed: watch::channel(0).0,
        tls: tls.as_ref().map(|(a, _)| a.ip()),
    });
    let router = Site {
        address,
        shared: shared.clone(),
    }
    .router();
    let server = axum::serve(
        local,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    );
    println!("http://{address}");
    if let Some((addr, listener)) = tls {
        let remote = Site {
            address: addr,
            shared,
        }
        .router();
        let vpn = listener.serve(remote.into_make_service_with_connect_info::<SocketAddr>());
        tokio::select! {r=server=>r?,r=vpn=>r?}
    } else {
        server.await?
    }
    Ok(Value::Null)
}
