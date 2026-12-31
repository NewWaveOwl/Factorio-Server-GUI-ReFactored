use super::*;
use crate::dashboard::{access::Context, now};
use axum::extract::{
    Path as Param,
    ws::{Message, WebSocket, WebSocketUpgrade},
};
use std::time::Duration;

struct Subscription {
    shared: Arc<Shared>,
    peer: Peer,
    session: Option<String>,
    id: String,
}
impl Subscription {
    async fn check(&self) -> Result<(String, Option<bool>)> {
        let store = self.shared.store.lock().await;
        let server = store.instances.get(&self.id).ok_or(Error::DENIED)?;
        let Some(session) = &self.session else {
            let viewer = viewer::identity(server, &self.peer)?;
            let trusted = viewer::offers_http_admin(server, &self.shared);
            return Ok((viewer.session_id, Some(trusted)));
        };
        if !server.profile.policy.allows(&self.peer) {
            return Err(Error::DENIED);
        }
        let actor = server.profile.actor(&Context {
            id: &self.id,
            key: &store.key,
            session,
            peer: &self.peer,
            now: now(),
            data: &Value::Null,
            cookie: None,
            listeners: self.shared.listeners,
        })?;
        Ok((actor.session_id, None))
    }

    async fn stream(self, mut socket: WebSocket) {
        let mut updates = self.shared.changed.subscribe();
        let mut heartbeat = tokio::time::interval(Duration::from_secs(2));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut sequence = 0u64;
        loop {
            tokio::select! {
                _=heartbeat.tick()=>{},
                _=updates.changed()=>{},
                message=socket.recv()=>match message{
                    Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue,
                    _=>break,
                }
            }
            let Ok((session_id, trusted)) = self.check().await else {
                let _ = socket.send(Message::Close(None)).await;
                break;
            };
            sequence += 1;
            let mut event = json!({"schema":1,"instance":self.id,"session_id":session_id,"sequence":sequence,
                "status":self.shared.status(&self.id).await});
            if let Some(allowed) = trusted {
                event["trusted_admin"] = allowed.into();
            }
            let sent = tokio::time::timeout(
                Duration::from_secs(2),
                socket.send(Message::Text(event.to_string().into())),
            )
            .await;
            if !matches!(sent, Ok(Ok(()))) {
                break;
            }
        }
    }
}

pub(super) async fn subscribe(
    State(site): State<Site>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Param(id): Param<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    let peer = site.peer(remote);
    let sub = Subscription {
        session: (!site.viewer_only()).then(|| session(&headers, &peer)),
        peer,
        id,
        shared: site.shared,
    };
    sub.check().await?;
    Ok(ws
        .max_message_size(1024)
        .max_frame_size(1024)
        .on_upgrade(move |socket| sub.stream(socket)))
}
