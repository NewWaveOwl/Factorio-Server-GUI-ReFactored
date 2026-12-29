//! Same-origin dashboard transport. Session credentials stay in HttpOnly cookies.
use futures::{FutureExt, StreamExt};
use gloo_net::{
    http::Request,
    websocket::{Message, futures::WebSocket},
};
use gloo_timers::future::TimeoutFuture;
use serde_json::{Value, json};

pub type Response = Result<Value, u16>;

pub async fn call(instance: &str, action: &str, input: &Value) -> Response {
    let request = if action == "servers" {
        Request::get("/api/v1/servers").build()
    } else {
        Request::post(&format!("/api/v1/{instance}/{action}"))
            .header("X-Refactored", "1")
            .json(input)
    }
    .map_err(|_| 0u16)?;
    let fetch = async {
        let response = request.send().await.map_err(|_| 0u16)?;
        if !response.ok() {
            return Err(response.status());
        }
        response.json().await.map_err(|_| 0u16)
    };
    futures::pin_mut!(fetch);
    futures::select! {
        response=fetch.fuse()=>response,
        _=TimeoutFuture::new(15000).fuse()=>Err(0),
    }
}

// A missed sequence or three absent heartbeats requires a complete HTTP snapshot.
pub async fn stream(id: &str, mut receive: impl FnMut(Value)) {
    let location = leptos::prelude::window().location();
    let scheme = if location.protocol().as_deref() == Ok("https:") {
        "wss"
    } else {
        "ws"
    };
    let Ok(host) = location.host() else { return };
    let Ok(mut socket) = WebSocket::open(&format!("{scheme}://{host}/api/v1/{id}/events")) else {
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
        let Ok(event) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        sequence += 1;
        if event["schema"] != 1 || event["instance"] != id || event["sequence"] != json!(sequence) {
            return;
        }
        receive(event["status"].clone());
    }
}
