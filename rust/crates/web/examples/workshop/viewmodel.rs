use super::service;
use leptos::prelude::*;
use serde_json::{Value, json};
use wasm_bindgen_futures::spawn_local;

#[derive(Clone, Copy)]
pub struct WorkshopVm {
    pub state: RwSignal<Value>,
    // A failed switch keeps the requested ID selected but never authorizes
    // commands using the previous server's revision.
    pub pending: RwSignal<Option<String>>,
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
            pending: RwSignal::new(None),
            progress: RwSignal::new(String::new()),
            message: RwSignal::new(String::new()),
            busy: RwSignal::new(false),
            page: RwSignal::new("Manifest"),
            result: RwSignal::new(Value::Null),
        }
    }
    pub fn refresh(self, id: String) {
        if self.busy.get_untracked() {
            return;
        }
        self.result.set(Value::Null);
        self.pending.set(Some(id.clone()));
        self.run(async move { self.load(id).await });
    }
    async fn load(self, id: String) -> Result<(), String> {
        match service::view(id.clone()).await {
            Ok(view) => {
                self.state.set(view);
                self.pending.set(None);
                Ok(())
            }
            Err(error) => {
                self.pending.set(Some(id));
                Err(error)
            }
        }
    }
    fn loaded(self) -> Option<Value> {
        if self.pending.get_untracked().is_some() {
            return None;
        }
        let state = self.state.get_untracked();
        state.is_object().then_some(state)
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
        let Some(state) = self.loaded() else { return };
        body["server"] = state["server"].clone();
        body["revision"] = state["revision"].clone();
        self.run(async move {
            let response = service::command(&body).await?;
            let action = body["action"].as_str().unwrap_or("");
            if matches!(action, "settings" | "save" | "portal" | "channels") {
                self.result.set(response);
            } else {
                self.result.set(Value::Null);
                self.load(state["server"].as_str().unwrap_or("").into())
                    .await?;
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
        let Some(state) = self.loaded() else { return };
        self.run(async move {
            service::upload(&state, &kind, file).await?;
            self.load(state["server"].as_str().unwrap_or("").into())
                .await?;
            self.message.set("Upload complete".into());
            Ok(())
        });
    }
    pub fn download(self, kind: &'static str, name: String) {
        self.run(async move { service::download(kind, &name).await })
    }
}
