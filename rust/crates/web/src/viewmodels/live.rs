pub mod generator;
mod trend;
use crate::services::backend;
use gloo_timers::future::TimeoutFuture;
use leptos::{
    prelude::*,
    task::{spawn_local, spawn_local_scoped_with_cancellation},
};
use serde_json::{Value, json};
use trend::Trend;

// Runtime player totals share the report's lifetime. A separate process
// feed may supply its own count even when the game exporter is unavailable.
fn clear_telemetry(status: &mut Value) {
    status["telemetry"] = Value::Null;
    if status["players_source"] == "telemetry" {
        status["players"] = Value::Null;
        status["players_source"] = Value::Null;
    }
}

fn client_ms() -> u64 {
    window().performance().expect("Performance API").now() as u64
}

fn lifetime(sampled: u64, remaining: u64, now: u64) -> u32 {
    if remaining > 6000 {
        return 0;
    }
    remaining.saturating_sub(now.saturating_sub(sampled)) as u32
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Screen {
    #[default]
    Dashboard,
    Users,
    Maintenance,
    MapDesigner,
    NewServer,
    SwitchWorld,
    Help,
    Request,
    Password,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Refresh {
    #[default]
    Idle,
    Fetching,
    Retrying,
}

#[derive(Clone, Copy)]
pub struct LiveVm {
    pub viewer_only: bool,
    pub list: RwSignal<Value>,
    pub instance: RwSignal<String>,
    pub snapshot: RwSignal<Value>,
    pub status: RwSignal<Value>,
    pub trend: RwSignal<Trend>,
    pub map_catalog: RwSignal<Value>,
    pub panel: RwSignal<Value>,
    pub screen: RwSignal<Screen>,
    pub notice: RwSignal<String>,
    pub refresh: RwSignal<Refresh>,
    pub busy: RwSignal<bool>,
    pub creating_world: RwSignal<bool>,
    pub challenge: RwSignal<Value>,
    pub language: RwSignal<String>,
    pub monitor: RwSignal<String>,
    epoch: RwSignal<u64>,
    clock_offset: RwSignal<Option<u64>>,
    last_reading: RwSignal<Option<(u64, u64)>>,
    subscription: RwSignal<Option<(String, u64)>>,
}

impl LiveVm {
    pub fn new() -> Self {
        let vm = Self {
            viewer_only: document()
                .document_element()
                .is_some_and(|root| root.has_attribute("data-vpn-viewer")),
            list: RwSignal::new(Value::Null),
            instance: RwSignal::new(String::new()),
            snapshot: RwSignal::new(Value::Null),
            status: RwSignal::new(Value::Null),
            trend: RwSignal::new(Trend::default()),
            map_catalog: RwSignal::new(Value::Null),
            panel: RwSignal::new(Value::Null),
            screen: RwSignal::new(Screen::Dashboard),
            notice: RwSignal::new(String::new()),
            refresh: RwSignal::new(Refresh::Idle),
            busy: RwSignal::new(false),
            creating_world: RwSignal::new(false),
            challenge: RwSignal::new(Value::Null),
            language: RwSignal::new("en".into()),
            monitor: RwSignal::new(String::new()),
            epoch: RwSignal::new(0),
            clock_offset: RwSignal::new(None),
            last_reading: RwSignal::new(None),
            subscription: RwSignal::new(None),
        };
        Effect::new(move |_| {
            if let Some((id, generation)) = vm.subscription.get() {
                spawn_local_scoped_with_cancellation(
                    async move { vm.listen(id, generation).await },
                );
            }
        });
        vm.directory();
        vm
    }

    pub fn directory(self) {
        let epoch = self.epoch.get_untracked();
        spawn_local(async move {
            loop {
                let response = backend::call("", "servers", &Value::Null).await;
                if !self.current(epoch) {
                    return;
                }
                if (self.viewer_only || backend::trusted_vpn())
                    && matches!(response, Err(401 | 403))
                {
                    self.list.set(json!({"servers":[]}));
                    self.notice.set(
                        if self.viewer_only {
                            "Viewer access is disabled or unavailable on this network."
                        } else {
                            "Trusted VPN admin access is disabled or unavailable on this network."
                        }
                        .into(),
                    );
                    break;
                }
                if let Ok(data) = response
                    && data["schema"] == 1
                    && data["servers"].is_array()
                {
                    if self
                        .notice
                        .get_untracked()
                        .starts_with("Server list unavailable")
                    {
                        self.notice.set(String::new())
                    }
                    let mut selected = self.instance.get_untracked();
                    if selected.is_empty()
                        && let Ok(hash) = window().location().hash()
                        && let Some(id) = hash.strip_prefix("#server/")
                    {
                        selected = id.to_owned();
                    }
                    let servers = data["servers"].as_array().cloned().unwrap_or_default();
                    let next = servers
                        .iter()
                        .find(|s| s["id"] == selected)
                        .or(servers.first())
                        .and_then(|s| s["id"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    self.list.set(data);
                    self.instance.set(next);
                    if self.viewer_only && !self.instance.with_untracked(String::is_empty) {
                        self.refresh_now();
                    }
                    break;
                }
                self.notice
                    .set("Server list unavailable. Retrying in five seconds.".into());
                TimeoutFuture::new(5000).await;
            }
        });
    }

    fn current(self, epoch: u64) -> bool {
        self.epoch.try_get_untracked() == Some(epoch)
    }

    fn clear(self) {
        self.epoch.update(|n| *n += 1);
        self.subscription.set(None);
        self.refresh.set(Refresh::Idle);
        self.snapshot.set(Value::Null);
        self.clock_offset.set(None);
        self.last_reading.set(None);
        self.trend.set(Trend::default());
        self.status.set(Value::Null);
        self.challenge.set(Value::Null);
        self.monitor.set(String::new());
        self.language.set("en".into());
        self.creating_world.set(false);
        self.busy.set(false);
        self.show(Screen::Dashboard);
    }

    pub fn show(self, screen: Screen) {
        if self.busy.get_untracked() {
            return;
        }
        self.notice.set(String::new());
        self.panel.set(Value::Null);
        self.map_catalog.set(Value::Null);
        self.screen.set(screen);
    }

    pub fn select(self, id: String) {
        let previous = self.instance.get_untracked();
        self.clear();
        self.instance.set(id);
        if self.viewer_only {
            self.refresh_now();
            return;
        }
        spawn_local(async move {
            let _ = backend::call(&previous, "logout", &json!({})).await;
        });
    }

    fn accept(self, id: &str, mut value: Value, started: u64) -> bool {
        if value["schema"] != 1
            || value["instance"] != id
            || value["session_id"].as_str().is_none_or(str::is_empty)
            || !value["user"].is_string()
            || !matches!(value["role"].as_str(), Some("admin" | "owner" | "viewer"))
            || (self.viewer_only && value["role"] != "viewer")
            || !value["server"].is_object()
            || !value["status"].is_object()
        {
            return false;
        }
        // Another tab can replace the shared cookie. Retire the previous
        // identity and its outstanding requests before publishing the new one.
        let changed = self.snapshot.with_untracked(|old| {
            !old.is_null()
                && (old["session_id"] != value["session_id"]
                    || old["user"] != value["user"]
                    || old["role"] != value["role"])
        });
        if changed {
            self.clear();
        }
        // The snapshot was sampled after the request started. This bounds
        // server time from above without trusting the browser's wall clock.
        // Keep the tightest bound so a slow refresh cannot shorten later readings.
        if let Some(sampled) = value["status"]["sampled_ms"].as_u64() {
            let bound = sampled.saturating_sub(started);
            self.clock_offset
                .update(|old| *old = Some(old.map_or(bound, |v| v.min(bound))));
        }
        self.publish_status(value["status"].take());
        if self.snapshot.with_untracked(|previous| previous != &value) {
            self.snapshot.set(value);
        }
        if self.subscription.with_untracked(Option::is_none) {
            self.challenge.set(Value::Null);
            self.subscription
                .set(Some((id.to_owned(), self.epoch.get_untracked())));
        }
        true
    }

    fn publish_status(self, mut status: Value) {
        // A delayed HTTP response may predate the socket's latest status,
        // including when the earlier snapshot had no telemetry at all.
        let sampled = status["sampled_ms"].as_u64();
        if sampled < self.status.with_untracked(|s| s["sampled_ms"].as_u64()) {
            return;
        }
        let report = &status["telemetry"];
        if !report.is_null() {
            let key = report["generation"]
                .as_u64()
                .zip(report["sequence"].as_u64());
            if key.is_some() && key < self.last_reading.get_untracked() {
                return;
            }
            if !self.track_reading(key, sampled, report["remaining_ms"].as_u64()) {
                clear_telemetry(&mut status);
            }
        }
        self.trend.update(|trend| trend.record(&status));
        self.status.set(status);
    }

    // Only the first delivery can arm a timer. Old sessions and heartbeats
    // must never extend the lifetime of private positions.
    fn track_reading(
        self,
        key: Option<(u64, u64)>,
        sampled: Option<u64>,
        remaining: Option<u64>,
    ) -> bool {
        let (Some(key), Some(sampled), Some(remaining), Some(offset)) =
            (key, sampled, remaining, self.clock_offset.get_untracked())
        else {
            return false;
        };
        let ms = lifetime(sampled, remaining, client_ms().saturating_add(offset));
        if ms == 0 {
            return false;
        }
        if self.last_reading.get_untracked() == Some(key) {
            return self.status.with_untracked(|s| !s["telemetry"].is_null());
        }
        let epoch = self.epoch.get_untracked();
        self.last_reading.set(Some(key));
        spawn_local(async move {
            TimeoutFuture::new(ms).await;
            if self.current(epoch) && self.last_reading.get_untracked() == Some(key) {
                self.status.update(clear_telemetry);
            }
        });
        true
    }

    async fn listen(self, id: String, epoch: u64) {
        while self.current(epoch) {
            backend::stream(&id, |session_id, status| {
                if !self.current(epoch) {
                    return false;
                }
                // The handshake may have used a cookie issued after the last
                // snapshot. Clear private state even if the next read fails.
                if self
                    .snapshot
                    .with_untracked(|s| s["session_id"] != session_id)
                {
                    self.clear();
                    self.refresh_now();
                    return false;
                }
                self.publish_status(status);
                true
            })
            .await;
            if !self.current(epoch) {
                return;
            }
            self.trend.set(Trend::default());
            self.status.update(|status| {
                status["state"] = json!("stale");
                status["saved_report"] = Value::Null;
                clear_telemetry(status);
            });
            self.reload(&id, epoch).await;
            // A manual retry may already own the snapshot request.
            loop {
                TimeoutFuture::new(1000).await;
                if !self.current(epoch) || self.refresh.get_untracked() == Refresh::Idle {
                    break;
                }
            }
        }
    }

    pub fn refresh_now(self) {
        let epoch = self.epoch.get_untracked();
        let id = self.instance.get_untracked();
        spawn_local(async move { self.reload(&id, epoch).await });
    }

    // Manual and stream recovery share one in-flight read, including its retry delay.
    async fn reload(self, id: &str, epoch: u64) {
        if !self.current(epoch) || self.refresh.get_untracked() != Refresh::Idle {
            return;
        }
        self.refresh.set(Refresh::Fetching);
        while self.current(epoch) {
            let started = client_ms();
            let result = backend::call(id, "snapshot", &json!({})).await;
            if !self.current(epoch) {
                return;
            }
            match result {
                Ok(value) => {
                    if !self.accept(id, value, started) {
                        self.denied();
                        return;
                    }
                    break;
                }
                Err(401 | 403) => {
                    self.denied();
                    return;
                }
                Err(0 | 408 | 409 | 429 | 500..=599) => {
                    self.refresh.set(Refresh::Retrying);
                    TimeoutFuture::new(5000).await;
                }
                Err(_) => {
                    self.notice.set("Unable to refresh this server.".into());
                    break;
                }
            }
        }
        if self.current(epoch) {
            self.refresh.set(Refresh::Idle)
        }
    }

    async fn update_policy(self, id: &str, epoch: u64) {
        let Ok(data) = backend::call("", "servers", &Value::Null).await else {
            return;
        };
        if !self.current(epoch) || data["schema"] != 1 {
            return;
        }
        let Some(servers) = data["servers"].as_array() else {
            return;
        };
        if !servers.iter().any(|s| s["id"] == id) {
            self.denied();
        } else if self.list.with_untracked(|old| old != &data) {
            self.list.set(data);
        }
    }

    fn denied(self) {
        self.clear();
        if backend::trusted_vpn() {
            self.list.set(Value::Null);
        }
        if self.viewer_only {
            self.list.set(Value::Null);
            self.notice
                .set("Viewer access ended. Checking network permissions…".into());
            self.directory();
            return;
        }
        self.notice.set("Access ended. Sign in again.".into());
        self.directory();
    }

    pub fn upload_language(self, file: web_sys::File, password: String) {
        let name = file.name();
        let Some(code) = name
            .strip_suffix(".json")
            .filter(|_| file.size() <= 65536.0)
        else {
            self.notice
                .set("Choose a language JSON file up to 64 KiB.".into());
            return;
        };
        let code = code.to_ascii_lowercase();
        let epoch = self.epoch.get_untracked();
        self.busy.set(true);
        spawn_local(async move {
            let data = wasm_bindgen_futures::JsFuture::from(file.text())
                .await
                .ok()
                .and_then(|v| v.as_string())
                .and_then(|s| serde_json::from_str::<Value>(&s).ok());
            if !self.current(epoch) {
                return;
            }
            self.busy.set(false);
            if let Some(dictionary) = data {
                self.submit(
                    "locale",
                    json!({"code":code,"dictionary":dictionary,"current_password":password}),
                );
            } else {
                self.notice.set("Could not read a JSON dictionary.".into());
            }
        });
    }

    pub fn world(self, operation: &str, mut input: Value) {
        input["operation"] = operation.into();
        input["new_server"] = (self.screen.get_untracked() == Screen::NewServer).into();
        input["session_id"] = self.snapshot.with_untracked(|s| s["session_id"].clone());
        input["revision"] = self.status.with_untracked(|s| s["revision"].clone());
        self.submit("world", input);
    }

    pub fn design(self, new_server: bool) {
        if self.busy.get_untracked() {
            return;
        }
        self.show(if new_server {
            Screen::NewServer
        } else {
            Screen::MapDesigner
        });
        self.world("discover", json!({}));
    }

    fn world_result(self, value: Value) {
        if value["created_server"] == true {
            self.select(value["instance"].as_str().unwrap_or_default().to_owned());
            self.directory();
            self.notice
                .set("Server created. Sign in with its new owner account to start it.".into());
            return;
        }
        if value["catalog"].is_object() {
            self.map_catalog.set(value["catalog"].clone());
        } else if value["preview"].is_string() {
            self.panel.set(value);
        } else {
            self.show(Screen::Dashboard);
            let _ = window().location().set_hash("#saves");
            let message = if let Some(name) = value["created"].as_str() {
                format!("Created {name}. Select it to switch worlds.")
            } else {
                "Backup verified. World selected. Press Start when ready.".to_owned()
            };
            self.notice.set(message);
        }
        self.refresh_now();
    }

    pub fn submit(self, action: &'static str, mut data: Value) {
        if self.viewer_only || self.busy.get_untracked() {
            return;
        }
        let id = self.instance.get_untracked();
        let epoch = self.epoch.get_untracked();
        let screen = self.screen.get_untracked();
        if action == "login" {
            data["challenge"] = self.challenge.get_untracked()["challenge"].clone()
        }
        self.creating_world
            .set(action == "world" && data["operation"] == "create");
        self.busy.set(true);
        self.notice.set(String::new());
        spawn_local(async move {
            let mut started = client_ms();
            let mut response = backend::call(&id, action, &data).await;
            if !self.current(epoch) {
                return;
            }
            if let Ok(value) = &response {
                if value["signed_in"] == true {
                    started = client_ms();
                    response = backend::call(&id, "snapshot", &json!({})).await;
                } else if matches!(action, "member" | "verify" | "decide") {
                    response = backend::call(&id, "admin", &json!({})).await;
                }
            }
            // A different browser may have changed this server's sign-in policy.
            if (action == "login" && response.as_ref().is_ok_and(|v| v["server"].is_null()))
                || (matches!(action, "login" | "view" | "setup") && matches!(response, Err(403)))
            {
                self.update_policy(&id, epoch).await;
            }
            if !self.current(epoch) {
                return;
            }
            // Finishing a world job rotates the revision. The next automatic
            // preview must not reuse the revision from the preceding job.
            if action == "world"
                && matches!(data["operation"].as_str(), Some("preview" | "discover"))
            {
                let sampled = client_ms();
                let snapshot = backend::call(&id, "snapshot", &json!({})).await;
                if !self.current(epoch) {
                    return;
                }
                if let Ok(snapshot) = snapshot
                    && !self.accept(&id, snapshot, sampled)
                {
                    self.denied();
                    return;
                }
                if !self.current(epoch) {
                    return;
                }
            }
            self.creating_world.set(false);
            self.busy.set(false);
            // The session epoch scopes requests to an identity. Within that
            // identity, only the initiating screen owns its panel response.
            if self.screen.get_untracked() != screen {
                return;
            }
            match response {
                Ok(value)
                    if value["sign_in_again"] == true
                        || action == "setup"
                        || action == "logout" =>
                {
                    self.clear();
                    self.directory();
                    self.notice
                        .set("Session closed. Sign in to continue.".into());
                }
                Ok(value) if !value["server"].is_null() => {
                    if !self.accept(&id, value, started) {
                        self.denied()
                    }
                }
                Ok(value) if action == "login" => {
                    if value["otp_required"] == true {
                        if self.challenge.with_untracked(|c| c["enroll"].is_null()) {
                            self.challenge.set(value);
                        }
                        self.notice
                            .set("Enter the current authenticator code.".into());
                    } else {
                        self.challenge.set(value);
                    }
                }
                Ok(value) if action == "world" => self.world_result(value),
                Err(status) if action == "world" => {
                    let settings_error = status == 400
                        && data["operation"] == "create"
                        && data["new_server"] == true;
                    if data["operation"] != "switch" && !settings_error {
                        self.panel.set(Value::Null);
                    }
                    if status == 409 && data["operation"] != "switch" {
                        self.map_catalog.set(Value::Null);
                    }
                    self.notice.set(match status{
                        409=>"Game or selection changed, name or port already in use, or preview expired. Check the selection and rediscover map settings.",
                        403=>"Only administrators can manage worlds. Check your session.",
                        400=>"Check the world settings, memory limit, name, passwords and game installation.",
                        413=>"Too many custom control settings for one request.",
                        _=>"Game job could not be confirmed. Check the server and save lists before retrying.",
                    }.into());
                    self.refresh_now();
                }
                Ok(_) if action == "control" => self.refresh_now(),
                Err(409) if action == "control" && data["operation"] == "retry" => {
                    self.notice
                        .set("Connection retry declined. Check the current game status.".into());
                    self.refresh_now();
                }
                Ok(_) if action == "locale" => {
                    self.notice
                        .set("Language saved. Choose it in the language menu.".into());
                    self.refresh_now();
                }
                Ok(value) => self.panel.set(value),
                Err(401 | 403) if action == "track" => {
                    self.show(Screen::Dashboard);
                    self.notice
                        .set("No request available for this session.".into());
                    self.refresh_now();
                }
                Err(401 | 403) if matches!(action, "admin" | "logout") => self.denied(),
                Err(status) => self.notice.set(
                    match status {
                        403 => "Access denied. Check your credentials, verification code and role.",
                        400 if action=="policy" => "Check the VPN interface, allowed range and confirmations. HTTP viewing requires removing the viewer password.",
                        400 => "Check your inputs, password confirmation and server policy.",
                        429 => "Too many attempts. Try again in a minute.",
                        _ => "Request failed. Refresh before retrying.",
                    }
                    .into(),
                ),
            }
        });
    }
}

#[test]
fn delivery_spends_the_original_lifetime() {
    assert_eq!(lifetime(10_000, 4400, 13_800), 600);
    assert_eq!(lifetime(10_000, 4400, 14_400), 0);
    assert_eq!(lifetime(10_000, 4400, 14_401), 0);
    assert_eq!(lifetime(10_000, 4400, 9999), 4400);
    assert_eq!(lifetime(10_000, 6001, 10_000), 0);
}

#[test]
fn expiry_clears_only_metrics_from_the_game_report() {
    let mut runtime = json!({"players":1,"players_source":"telemetry","memory_mib":512,
        "state":"running","telemetry":{"players":[{}]}});
    clear_telemetry(&mut runtime);
    assert!(runtime["telemetry"].is_null());
    assert!(runtime["players"].is_null());
    assert_eq!(runtime["memory_mib"], 512);
    assert_eq!(runtime["state"], "running");

    let mut feed = json!({"source":"go-preview","players":7,"telemetry":{"players":[{}]}});
    clear_telemetry(&mut feed);
    assert!(feed["telemetry"].is_null());
    assert_eq!(feed["players"], 7);
}
