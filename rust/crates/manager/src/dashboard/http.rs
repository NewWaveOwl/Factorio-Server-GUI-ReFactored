mod actions;
mod listen;
mod socket;
mod viewer;
pub(super) use listen::serve;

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
    http_admin: bool,
}
struct Shared {
    host: Option<Arc<super::host::Host>>,
    store: Mutex<Store>,
    reports: super::reports::Reports,
    feed: Option<PathBuf>,
    feeds: Mutex<HashMap<String, Feed>>,
    rates: Mutex<HashMap<(IpAddr, String), (u64, u32)>>,
    changed: watch::Sender<u64>,
    listeners: super::network::Listeners,
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let mut body = json!({"error":self.1});
        if self == Error::PORT_BUSY {
            body["retry_port"] = true.into();
        }
        (StatusCode::from_u16(self.0).unwrap(), Json(body)).into_response()
    }
}

impl Site {
    fn peer(&self, remote: SocketAddr) -> Peer {
        Peer {
            source: remote.ip(),
            destination: self.address.ip(),
            http_admin: self.http_admin,
        }
    }

    fn viewer_only(&self) -> bool {
        !self.http_admin && self.shared.listeners.viewer == Some(self.address)
    }

    fn router(self) -> Router {
        if self.viewer_only() && self.shared.listeners.trusted {
            let admin = Site {
                http_admin: true,
                ..self.clone()
            };
            self.routes().nest("/admin", admin.routes())
        } else {
            self.routes()
        }
    }

    fn routes(self) -> Router {
        let router = Router::new()
            .route("/api/locales/{code}", get(actions::builtin))
            .route("/api/v1/servers", get(actions::servers))
            .route("/api/v1/{instance}/events", get(socket::subscribe));
        // No cookie authentication, credential submission or administrative
        // dispatcher is installed on the viewer routes.
        let router = if self.viewer_only() {
            router.route("/api/v1/{instance}/snapshot", post(viewer::snapshot))
        } else {
            router
                .route(
                    "/api/v1/{instance}/locale",
                    post(actions::upload).layer(DefaultBodyLimit::max(96 * 1024)),
                )
                .route("/api/v1/{instance}/icons/{index}", get(actions::icon))
                .route("/api/v1/{instance}/{action}", post(actions::act))
        };
        router
            .fallback(get(assets))
            .layer(DefaultBodyLimit::max(8192))
            .layer(middleware::from_fn_with_state(self.clone(), guard))
            .with_state(self)
    }
}

async fn guard(State(site): State<Site>, req: Request, next: Next) -> Result<Response> {
    let headers = req.headers();
    let address = site.address.to_string();
    let scheme = if site.address.ip().is_loopback() || site.viewer_only() || site.http_admin {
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
    if site.viewer_only() || site.http_admin {
        let remote = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .ok_or(Error::DENIED)?;
        let peer = site.peer(remote.0);
        if !site
            .shared
            .store
            .lock()
            .await
            .instances
            .values()
            .any(|s| viewer::allowed(s, &peer))
        {
            return Err(Error::DENIED);
        }
        if site.viewer_only() && post && !req.uri().path().ends_with("/snapshot") {
            return Err(Error::DENIED);
        }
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
async fn assets(State(site): State<Site>, uri: Uri) -> Response {
    let path = match uri.path() {
        "/" | "/play" | "/servers" => "index.html",
        "/favicon.ico" => "assets/ReMonitorFlat.svg",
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
    let mark = if site.viewer_only() {
        "<html data-manager data-vpn-viewer lang"
    } else if site.http_admin {
        "<html data-manager data-trusted-vpn lang"
    } else {
        "<html data-manager lang"
    };
    let page = String::from_utf8_lossy(bytes)
        .replace("<html lang", mark)
        .replace("<script type", &format!("<script nonce=\"{nonce}\" type"));
    let policy = format!(
        "default-src 'self'; script-src 'self' 'nonce-{nonce}' 'wasm-unsafe-eval'; \
        img-src 'self' data:; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'"
    );
    let policy = if site.viewer_only() {
        policy.replace("form-action 'self'", "form-action 'none'")
    } else {
        policy
    };
    (headers, [("content-security-policy", policy)], page).into_response()
}

fn session(headers: &HeaderMap, peer: &Peer) -> String {
    let prefix = if peer.http_admin {
        "refactored_vpn="
    } else {
        "refactored="
    };
    let cookie = headers
        .get(header::COOKIE)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split(';').find_map(|s| s.trim().strip_prefix(prefix)))
        .unwrap_or_default();
    peer.session_key(cookie)
}
