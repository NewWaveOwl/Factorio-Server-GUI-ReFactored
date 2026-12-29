use super::service;
use leptos::prelude::*;
use serde_json::{Value, json};
use wasm_bindgen_futures::spawn_local;

#[derive(Clone, Copy)]
pub struct WorkshopVm {
    pub state: RwSignal<Value>,
    pub progress: RwSignal<String>,
    pub message: RwSignal<String>,
    pub busy: RwSignal<bool>,
    pub page: RwSignal<&'static str>,
    pub result: RwSignal<Value>,
}
impl WorkshopVm {
    pub fn new() -> Self {
        Self {
            state: RwSignal::new(Value::Null),
            progress: RwSignal::new(String::new()),
            message: RwSignal::new(String::new()),
            busy: RwSignal::new(false),
            page: RwSignal::new("Manifest"),
            result: RwSignal::new(Value::Null),
        }
    }
    pub fn refresh(self, id: String) {
        self.result.set(Value::Null);
        self.run(async move { service::view(id).await.map(|v| self.state.set(v)) });
    }
    fn run(self, job: impl Future<Output = Result<(), String>> + 'static) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(String::new());
        spawn_local(async move {
            if let Err(e) = job.await {
                self.message.set(e)
            }
            self.busy.set(false)
        });
    }
    pub fn send(self, mut body: Value) {
        let state = self.state.get_untracked();
        body["server"] = state["server"].clone();
        body["revision"] = state["revision"].clone();
        self.run(async move {
            let response = service::command(&body).await?;
            let action = body["action"].as_str().unwrap_or("");
            if matches!(action, "settings" | "save" | "portal" | "channels") {
                self.result.set(response);
            } else {
                self.result.set(Value::Null);
                self.state
                    .set(service::view(state["server"].as_str().unwrap_or("").into()).await?);
                self.message.set(
                    match action {
                        "apply" => "Applied and verified",
                        "rollback" => "Previous configuration restored",
                        "setting" => "Setting staged. Apply to refresh the catalog.",
                        _ => "Updated",
                    }
                    .into(),
                );
            }
            Ok(())
        });
    }
    pub fn act(self, action: &str) {
        self.send(json!({"action":action}))
    }
    pub fn upload(self, kind: String, file: web_sys::File) {
        let state = self.state.get_untracked();
        self.run(async move {
            service::upload(&state, &kind, file).await?;
            self.state
                .set(service::view(state["server"].as_str().unwrap_or("").into()).await?);
            self.message.set("Upload complete".into());
            Ok(())
        });
    }
    pub fn download(self, kind: &'static str, name: String) {
        self.run(async move { service::download(kind, &name).await })
    }
}
