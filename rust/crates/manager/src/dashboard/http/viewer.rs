//! Stateless access for the explicitly shared VPN viewer. No cookies are
//! accepted or issued. Every snapshot and socket heartbeat checks admission.
use super::*;
use crate::dashboard::{access::Actor, catalog::Instance};
use axum::extract::Path as Param;

pub(super) fn allowed(server: &Instance, peer: &Peer) -> bool {
    let profile = &server.profile;
    !peer.local()
        && profile.setup.is_none()
        && profile.policy.shares_viewer()
        && profile.policy.viewer.is_none()
        && profile.policy.allows(peer)
}

// The directory and subsequent viewer heartbeats must agree about this link.
pub(super) fn offers_http_admin(server: &Instance, shared: &Shared) -> bool {
    server.profile.policy.mode == "trusted-vpn"
        && shared.listeners.trusted
        && shared.listeners.viewer.is_some()
}

pub(super) fn identity(server: &Instance, peer: &Peer) -> Result<Actor> {
    if !allowed(server, peer) {
        return Err(Error::DENIED);
    }
    Ok(Actor {
        name: String::new(),
        role: "viewer".into(),
        // A display identity for matching socket updates, never a credential.
        session_id: "vpn-viewer".into(),
    })
}

pub(super) async fn snapshot(
    State(site): State<Site>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Param(id): Param<String>,
    Json(data): Json<Value>,
) -> Result<Json<Value>> {
    if !data.as_object().is_some_and(|o| o.is_empty()) {
        return Err(Error::DENIED);
    }
    let peer = site.peer(remote);
    let shared = &site.shared;
    shared.limit(&peer, "snapshot").await?;
    let store = shared.store.lock().await;
    let server = store.instances.get(&id).ok_or(Error::DENIED)?;
    let actor = identity(server, &peer)?;
    Ok(Json(shared.snapshot(&id, server, &peer, actor).await))
}
