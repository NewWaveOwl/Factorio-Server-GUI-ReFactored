use gloo_net::http::{Request, Response};
use leptos::prelude::*;
use serde_json::Value;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{File, MessageEvent, WebSocket};

const ERR: &str = "Workshop unavailable. Reopen the local administrator link.";
fn key() -> String {
    window()
        .location()
        .hash()
        .unwrap_or_default()
        .trim_start_matches('#')
        .to_owned()
}
async fn read(response: Result<Response, gloo_net::Error>) -> Result<Value, String> {
    let response = response.map_err(|_| ERR)?;
    if !response.ok() {
        return Err(response.text().await.unwrap_or_else(|_| ERR.into()));
    }
    response.json().await.map_err(|_| ERR.into())
}
pub async fn view(mut server: String) -> Result<Value, String> {
    if server.is_empty() {
        let list = read(
            Request::get("/api/servers")
                .header("x-workshop", &key())
                .send()
                .await,
        )
        .await?;
        server = list[0].as_str().ok_or("No servers found")?.into();
    }
    let view = read(
        Request::get(&format!("/api/servers/{}", encode(&server)))
            .header("x-workshop", &key())
            .send()
            .await,
    )
    .await?;
    if view["server"] != server || !view["revision"].is_u64() {
        return Err("Received an unexpected server view. Refresh to retry.".into());
    }
    Ok(view)
}
pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                (b as char).to_string()
            } else {
                format!("%{b:02x}")
            }
        })
        .collect()
}
pub async fn command(body: &Value) -> Result<Value, String> {
    read(
        Request::post("/api/command")
            .header("x-workshop", &key())
            .json(body)
            .map_err(|_| ERR)?
            .send()
            .await,
    )
    .await
}
pub async fn upload(state: &Value, kind: &str, file: File) -> Result<Value, String> {
    let id = encode(state["server"].as_str().ok_or(ERR)?);
    let path = format!("/api/upload/{id}/{}/{}", state["revision"], encode(kind));
    read(
        Request::post(&path)
            .header("x-workshop", &key())
            .body(file)
            .map_err(|_| ERR)?
            .send()
            .await,
    )
    .await
}
pub async fn download(kind: &str, name: &str) -> Result<(), String> {
    let url = format!("/api/export/{kind}/{}", encode(name));
    let response = Request::get(&url)
        .header("x-workshop", &key())
        .send()
        .await
        .map_err(|_| ERR)?;
    if !response.ok() {
        return Err("Export failed".into());
    }
    let response: web_sys::Response = response.into();
    let blob = wasm_bindgen_futures::JsFuture::from(response.blob().map_err(|_| ERR)?)
        .await
        .map_err(|_| ERR)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob.unchecked_into()).map_err(|_| ERR)?;
    let a = document()
        .create_element("a")
        .map_err(|_| ERR)?
        .unchecked_into::<web_sys::HtmlAnchorElement>();
    a.set_href(&url);
    a.set_download("mods.zip");
    a.click();
    web_sys::Url::revoke_object_url(&url).map_err(|_| ERR)?;
    Ok(())
}
pub fn cancel() {
    wasm_bindgen_futures::spawn_local(async {
        let _ = Request::post("/api/cancel")
            .header("x-workshop", &key())
            .send()
            .await;
    });
}
pub fn events(progress: RwSignal<String>) {
    let host = window().location().host().unwrap_or_default();
    let Ok(socket) = WebSocket::new_with_str(&format!("ws://{host}/ws"), &key()) else {
        return;
    };
    let handler = Closure::<dyn Fn(MessageEvent)>::new(move |message: MessageEvent| {
        if let Some(text) = message.data().as_string()
            && let Ok(data) = serde_json::from_str::<Value>(&text)
        {
            let phase = data["phase"].as_str().unwrap_or_default();
            let bytes = data["bytes"].as_u64().unwrap_or(0);
            progress.set(if bytes > 0 {
                format!("{phase} · {} KiB", bytes / 1024)
            } else {
                phase.to_string()
            });
        }
    });
    socket.set_onmessage(Some(handler.as_ref().unchecked_ref()));
    handler.forget();
}
