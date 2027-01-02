//! Same-origin dashboard transport. Session credentials stay in HttpOnly cookies.
use futures::{FutureExt, StreamExt};
use gloo_net::{
    http::Request,
    websocket::{Message, futures::WebSocket},
};
use gloo_timers::future::TimeoutFuture;
use serde_json::{Value, json};

pub type Response = Result<Value, u16>;

pub fn trusted_vpn() -> bool {
    leptos::prelude::document()
        .document_element()
        .is_some_and(|root| root.has_attribute("data-trusted-vpn"))
}

fn api() -> &'static str {
    if trusted_vpn() {
        "/admin/api/v1"
    } else {
        "/api/v1"
    }
}

pub async fn call(instance: &str, action: &str, input: &Value) -> Response {
    let request = if action == "servers" {
        Request::get(&format!("{}/servers", api())).build()
    } else {
        Request::post(&format!("{}/{instance}/{action}", api()))
            .header("X-Refactored", "1")
            .json(input)
    }
    .map_err(|_| 0u16)?;
    let fetch = async {
        let response = request.send().await.map_err(|_| 0u16)?;
        // A rejected port leaves the reviewed preview valid. Keep other
        // conflicts on the normal invalidation path.
        if response.status() == 409 && action == "world" && input["operation"] == "create" {
            let body = response.json::<Value>().await.map_err(|_| 409u16)?;
            return if body["retry_port"] == true {
                Ok(json!({"retry_port":true}))
            } else {
                Err(409)
            };
        }
        if !response.ok() {
            return Err(response.status());
        }
        response.json().await.map_err(|_| 0u16)
    };
    let timeout = match action {
        "world" if input["background"] == true || input["operation"] == "discovery_result" => 15000,
        "world" => 360000,
        "portal" => 660000,
        _ => 15000,
    };
    futures::pin_mut!(fetch);
    futures::select! {
        response=fetch.fuse()=>response,
        _=TimeoutFuture::new(timeout).fuse()=>Err(0),
    }
}

// Stop when the receiver rejects the session, a sequence is missed or three
// heartbeats are absent. Only a full HTTP read can establish a new identity.
pub async fn stream(id: &str, mut receive: impl FnMut(&str, Value, Option<bool>) -> bool) {
    let location = leptos::prelude::window().location();
    let scheme = if location.protocol().as_deref() == Ok("https:") {
        "wss"
    } else {
        "ws"
    };
    let Ok(host) = location.host() else { return };
    let Ok(mut socket) = WebSocket::open(&format!("{scheme}://{host}{}/{id}/events", api())) else {
        return;
    };
    let mut sequence = 0;
    loop {
        let message = futures::select! {
            msg=socket.next().fuse()=>msg,
            _=TimeoutFuture::new(6500).fuse()=>return,
        };
        let Some(Ok(Message::Text(text))) = message else {
            return;
        };
        let Ok(mut event) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        sequence += 1;
        if event["schema"] != 1 || event["instance"] != id || event["sequence"] != json!(sequence) {
            return;
        }
        let status = event["status"].take();
        if !receive(
            event["session_id"].as_str().unwrap_or_default(),
            status,
            event["trusted_admin"].as_bool(),
        ) {
            return;
        }
    }
}
