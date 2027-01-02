//! Ephemeral draft scoped to this editor and the session that opened it.
use super::*;
use crate::i18n::tr;
use std::collections::BTreeMap;

pub fn title(row: &Value) -> &str {
    let label = row["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| row["name"].as_str().unwrap_or_default());
    match row["name"].as_str() {
        Some("base" | "quality" | "elevated-rails") => tr(label),
        _ => label,
    }
}

#[derive(Clone, Copy)]
pub struct Pack {
    vm: LiveVm,
    pub items: RwSignal<BTreeMap<String, Vec<Value>>>,
    pub original: RwSignal<Value>,
    pub draft: RwSignal<Value>,
    pub pending: RwSignal<Value>,
    pub loading: RwSignal<bool>,
    pub error: RwSignal<String>,
    pub focus: RwSignal<String>,
    pub query: RwSignal<String>,
    pub filter: RwSignal<String>,
    pub primary: bool,
    pub portal: RwSignal<Value>,
}

impl Pack {
    pub fn new(vm: LiveVm, vanilla: bool) -> Self {
        let this = Self {
            vm,
            portal: RwSignal::new(Value::Null),
            items: RwSignal::new(BTreeMap::new()),
            original: RwSignal::new(Value::Null),
            draft: RwSignal::new(Value::Null),
            pending: RwSignal::new(Value::Null),
            loading: RwSignal::new(false),
            error: RwSignal::new(String::new()),
            focus: RwSignal::new(String::new()),
            query: RwSignal::new(String::new()),
            filter: RwSignal::new("all".into()),
            primary: vm
                .snapshot
                .with_untracked(|s| s["worlds"]["primary"] == true),
        };
        let pins = vm.pack.get_untracked();
        let op = if vanilla {
            "base"
        } else if pins.is_object() {
            "inspect"
        } else {
            "current"
        };
        this.send(json!({"operation":op,"inventory":true,"pack":pins}));
        this
    }

    pub fn blocked(self) -> bool {
        self.loading.get() || !self.pending.with(Value::is_null)
    }

    pub fn ready(self) -> bool {
        !self.blocked()
            && self.error.with(String::is_empty)
            && self.draft.with(|d| {
                d["issues"].as_array().is_some_and(Vec::is_empty) && d["pack"].is_object()
            })
    }

    pub fn change(self, op: &str, name: &str, version: &str) {
        if self.blocked() {
            return;
        }
        let original = self
            .original
            .with_untracked(|selection| selection["pack"][name].clone());
        let version = if !self.primary && op == "enable" {
            let Some(pin) = original.as_str() else { return };
            pin
        } else {
            version
        };
        self.send(json!({"operation":op,"name":name,"version":version,
            "pack":self.draft.with_untracked(|d|d["pack"].clone())}));
    }

    pub fn bulk(self, action: &str, visible: Vec<String>) {
        if !self.primary || self.blocked() || visible.is_empty() {
            return;
        }
        self.send(json!({"operation":"bulk","action":action,"visible":visible,
            "pack":self.draft.with_untracked(|d|d["pack"].clone())}));
    }

    pub fn send(self, mut data: Value) {
        if self.loading.get_untracked() || !self.vm.selected_server() {
            return;
        }
        let id = self.vm.instance.get_untracked();
        let epoch = self.vm.epoch.get_untracked();
        data["session_id"] = self.vm.snapshot.with_untracked(|s| s["session_id"].clone());
        self.loading.set(true);
        self.error.set(String::new());
        spawn_local_scoped_with_cancellation(async move {
            let reply = backend::call(&id, "pack", &data).await;
            if !self.vm.current(epoch) || self.loading.try_set(false).is_some() {
                return;
            }
            match reply {
                Ok(mut value) if value["pack"].is_object() && value["issues"].is_array()=>{
                    if data["operation"] == "current" {
                        self.original.set(json!({"pack":value["pack"],"mod_fingerprint":value["mod_fingerprint"],"can_restore":value["can_restore"]}));
                    }
                    if let Some(rows)=value["items"].take().as_array(){
                        let mut groups:BTreeMap<String,Vec<Value>>=BTreeMap::new();
                        for row in rows {
                            if let Some(name)=row["name"].as_str(){
                                groups.entry(name.into()).or_default().push(row.clone());
                            }
                        }
                        self.focus.set("base".into());
                        self.items.set(groups);
                    }
                    // Surface additional switches before applying them to the draft.
                    let cascade=matches!(data["operation"].as_str(),Some("disable"|"enable")) &&
                        changes(&data["pack"],&value["pack"]).len()>1;
                    if cascade || value["review"]==true {self.pending.set(value)} else {self.draft.set(value)}
                }
                Err(401|403)=>self.vm.denied(),
                _=>self.error.set("Cannot read or validate this mod selection. Check installed packages and retry.".into()),
            }
        });
    }

    pub fn portal_request(self, mut data: Value) {
        if !self.primary || self.blocked() {
            return;
        }
        let vm = self.vm;
        let epoch = vm.epoch.get_untracked();
        let id = vm.instance.get_untracked();
        data["session_id"] = vm.snapshot.with_untracked(|s| s["session_id"].clone());
        self.portal
            .set(json!({"message":"Contacting the Factorio Mod Portal…"}));
        self.loading.set(true);
        spawn_local_scoped_with_cancellation(async move {
            let result = backend::call(&id, "portal", &data).await;
            if !vm.current(epoch) || self.loading.try_set(false).is_some() {
                return;
            }
            match result {
                Ok(v) if v["downloaded"].is_string()=>{
                    self.portal.set(json!({"message":"Download verified. Select the package or version in the draft below."}));
                    self.send(json!({"operation":"inspect","inventory":true,"pack":self.draft.with_untracked(|v|v["pack"].clone())}));
                }
                Ok(v)=>self.portal.set(v),
                Err(_)=>self.portal.set(json!({"message":"Portal request failed. Check the mod ID, account, version and server connectivity."}))
            }
        });
    }

    pub fn release(self, name: &str) -> Option<Value> {
        let mut pin = self.draft.with(|v| v["pack"][name].clone());
        // Child servers can undo a removal only at the originally enabled version.
        if !self.primary && pin.is_null() {
            pin = self
                .original
                .with(|selection| selection["pack"][name].clone());
        }
        self.items.with(|items| {
            let choices = items.get(name)?;
            choices
                .iter()
                .find(|r| r["version"] == pin)
                .or_else(|| choices.last())
                .cloned()
        })
    }

    pub fn has_dlc(self) -> bool {
        self.items.with(|items| {
            items
                .iter()
                .any(|(id, rows)| id != "base" && rows[0]["bundled"] == true)
        })
    }

    pub fn visible(self) -> Vec<String> {
        let search = self.query.get();
        let filter = self.filter.get();
        let mut names = self.items.with(|items| {
            items
                .keys()
                .filter(|name| {
                    let row = &items[*name][0];
                    let enabled = self.draft.with(|d| d["pack"][*name].is_string());
                    let show = match filter.as_str() {
                        "active" => enabled,
                        "disabled" => !enabled,
                        "bundled" => row["bundled"] == true,
                        "community" => row["bundled"] != true,
                        _ => true,
                    };
                    show && (name.to_lowercase().contains(&search)
                        || items[*name].iter().any(|r| {
                            title(r).to_lowercase().contains(&search)
                                || ["title", "author"].iter().any(|k| {
                                    r[k].as_str()
                                        .is_some_and(|s| s.to_lowercase().contains(&search))
                                })
                        }))
                })
                .cloned()
                .collect::<Vec<_>>()
        });
        names.sort_by_key(|name| {
            (
                name != "base",
                self.items.with(|items| items[name][0]["bundled"] != true),
                name.to_lowercase(),
            )
        });
        names
    }
}

pub fn changes(before: &Value, after: &Value) -> Vec<String> {
    let mut list = Vec::new();
    for (pins, other, label) in [
        (before, after, tr("Disable")),
        (after, before, tr("Enable")),
    ] {
        for (name, v) in pins.as_object().into_iter().flatten() {
            if other[name] != *v {
                list.push(format!("{label} {name} {}", v.as_str().unwrap_or_default()))
            }
        }
    }
    list
}
