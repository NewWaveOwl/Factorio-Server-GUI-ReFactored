use super::*;

#[derive(Clone, Copy)]
pub struct Generator {
    pub vm: LiveVm,
    pub input: RwSignal<Value>,
    pub vanilla: RwSignal<bool>,
    pub editing: RwSignal<bool>,
    pub dirty: RwSignal<bool>,
    pub step: RwSignal<usize>,
    pub scenario: RwSignal<String>,
    queued: RwSignal<bool>,
    pub auto: RwSignal<bool>,
    pub visible: RwSignal<bool>,
    pub preset: Memo<String>,
    pub planet: Memo<String>,
    requested: RwSignal<Value>,
    pub fresh: Memo<bool>,
}

fn initial(planet: &str, seed: u32, vanilla: bool) -> Value {
    json!({"vanilla":vanilla, "draft":{"planet":planet,"settings":{
        "seed":seed,"width":0,"height":0,"starting_area":1,"peaceful_mode":false,
        "autoplace_controls":{}
    }}})
}

fn seed() -> u32 {
    (web_sys::js_sys::Math::random() * 4294967296.) as u32
}

impl Generator {
    pub fn new(vm: LiveVm) -> Self {
        let input = RwSignal::new(Value::Null);
        let requested = RwSignal::new(Value::Null);
        let queued = RwSignal::new(false);
        let this = Self {
            vm,
            input,
            requested,
            vanilla: RwSignal::new(false),
            editing: RwSignal::new(false),
            dirty: RwSignal::new(false),
            step: RwSignal::new(if vm.screen.get_untracked() == Screen::NewServer {
                0
            } else {
                2
            }),
            scenario: RwSignal::new(String::new()),
            queued,
            auto: RwSignal::new(true),
            visible: RwSignal::new(true),
            preset: Memo::new(move |_| {
                input.with(|v| v["preset"].as_str().unwrap_or_default().to_owned())
            }),
            planet: Memo::new(move |_| {
                input.with(|v| v["draft"]["planet"].as_str().unwrap_or_default().to_owned())
            }),
            fresh: Memo::new(move |_| {
                !vm.busy.get()
                    && !queued.get()
                    && vm.panel.with(|v| v["preview"].is_string())
                    && input.with(|v| requested.with(|r| v == r))
            }),
        };
        Effect::new(move |_| {
            let planet = vm.map_catalog.with(|c| {
                let list = c["planets"].as_object()?;
                if list.contains_key("nauvis") {
                    Some("nauvis".to_owned())
                } else {
                    list.keys().next().cloned()
                }
            });
            if let Some(planet) = planet {
                let mut value = input.get_untracked();
                if value["draft"]["planet"] != planet
                    || value["vanilla"] != this.vanilla.get_untracked()
                {
                    value = initial(&planet, seed(), this.vanilla.get_untracked());
                }
                let id = this.scenario.get_untracked();
                if !id.is_empty() {
                    if vm.map_catalog.with_untracked(|v| {
                        v["scenarios"].as_array().is_some_and(|rows| {
                            rows.iter()
                                .any(|r| r["id"] == id && r["multiplayer"] == true)
                        })
                    }) {
                        value["scenario"] = id.into();
                    } else {
                        vm.notice.set("Selected scenario unavailable with this pack. Choose a game type again.".into());
                        this.scenario.set(String::new());
                        this.step.set(0);
                    }
                }
                requested.set(Value::Null);
                input.set(value);
            }
        });
        // A new pack can be chosen while the engine is busy. Only the latest
        // choice starts another discovery, after the previous job releases its slot.
        Effect::new(move |_| {
            if queued.get() && !vm.busy.get() {
                queued.set(false);
                vm.map_catalog.set(Value::Null);
                vm.panel.set(Value::Null);
                input.set(Value::Null);
                vm.world("discover", json!({"vanilla":this.vanilla.get_untracked()}));
            }
        });
        // One engine job per host. Coalesce slider drags, including edits that
        // arrive while the engine is still rendering the preceding draft.
        Effect::new(move |_| {
            if this.step.get() != 2
                || !this.auto.get()
                || this.editing.get()
                || queued.get()
                || vm.busy.get()
                || vm.map_catalog.with(Value::is_null)
            {
                return;
            }
            let draft = input.get();
            if draft.is_null() || requested.with_untracked(|v| v == &draft) {
                return;
            }
            spawn_local_scoped_with_cancellation(async move {
                TimeoutFuture::new(650).await;
                this.preview();
            });
        });
        this
    }

    pub fn preview(self) {
        if self.editing.get_untracked()
            || self.queued.get_untracked()
            || self.vm.busy.get_untracked()
            || self.vm.map_catalog.with_untracked(Value::is_null)
        {
            return;
        }
        let data = self.input.get_untracked();
        let settings = &data["draft"]["settings"];
        if settings["seed"].as_u64().is_none()
            || ["width", "height"].iter().any(|k| {
                (!data["preset"].is_string() || data["custom"][k] == true)
                    && !matches!(settings[k].as_u64(), Some(0 | 64..=2_000_000))
            })
        {
            self.vm
                .notice
                .set("Enter a valid seed and dimensions of zero or at least 64 tiles.".into());
            return;
        }
        self.requested.set(data.clone());
        self.vm.world("preview", data);
    }

    pub fn choose(self, vanilla: bool, pack: Value) {
        self.editing.set(false);
        self.dirty.set(false);
        if self.vm.pack.get_untracked() != pack {
            self.vm.startup.set(Value::Null)
        }
        self.vm.pack.set(pack);
        self.vanilla.set(vanilla);
        self.vm.map_catalog.set(Value::Null);
        self.vm.panel.set(Value::Null);
        self.queued.set(true);
    }

    pub fn randomize(self) {
        self.setting("seed", seed().into());
    }
    pub fn setting(self, key: &str, value: Value) {
        self.input.update(|v| {
            v["draft"]["settings"][key] = value;
            if key != "seed" {
                v["custom"][key] = true.into();
            }
        });
    }

    pub fn reset(self, planet: &str, preset: &str) {
        let current = self.input.get_untracked();
        let mut data = initial(
            planet,
            current["draft"]["settings"]["seed"]
                .as_u64()
                .map(|v| v as u32)
                .unwrap_or_else(seed),
            self.vanilla.get_untracked(),
        );
        if !preset.is_empty() {
            data["preset"] = preset.into();
            self.vm.map_catalog.with_untracked(|c| {
                let defaults = &c["presets"][preset]["basic"];
                for key in ["width", "height", "starting_area", "peaceful_mode"] {
                    if defaults[key].is_number() || defaults[key].is_boolean() {
                        data["draft"]["settings"][key] = defaults[key].clone();
                    }
                }
            });
        }
        self.input.set(data);
    }
}
