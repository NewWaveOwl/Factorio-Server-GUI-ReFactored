use super::*;
use web_sys::FormData;

fn controls(vm: LiveVm, planet: RwSignal<String>) -> impl IntoView {
    view! {
        <h3>"Autoplace controls"</h3>
        <div class="autoplace">
            <b>"Resource"</b><b>"Frequency"</b><b>"Size"</b><b>"Richness"</b>
            {move ||vm.map_catalog.with(|c|{
                let area=planet.get();
                c["planets"][&area].as_object().into_iter().flatten().enumerate().map(|(i,(name,richness))|{
                    let field=|key:&str|view!{
                        <input type="number" name=format!("a{i}-{key}") aria-label=format!("{name} {key}") min="0" max="6" step="0.01" placeholder="Default"/>
                    };
                    view!{
                        <span>{name.clone()}</span>{field("frequency")}{field("size")}
                        {if richness==true{field("richness").into_any()}else{view!{<span>"—"</span>}.into_any()}}
                    }
                }).collect_view()
            })}
        </div>
        <p>"Leave a row blank for game defaults. A custom row uses 1 for any blank frequency or size."</p>
    }
}

fn request(data: &FormData, catalog: &Value, planet: &str, vanilla: bool) -> Value {
    let text = |key: &str| data.get(key).as_string().unwrap_or_default();
    let number = |key: &str| text(key).parse::<u32>().ok();
    let mut controls = json!({});
    for (i, (name, richness)) in catalog["planets"][planet]
        .as_object()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let field = |k: &str| text(&format!("a{i}-{k}")).parse::<f64>().ok();
        let (frequency, size, rich) = (field("frequency"), field("size"), field("richness"));
        if frequency.is_some() || size.is_some() || rich.is_some() {
            controls[name] = json!({"frequency":frequency.unwrap_or(1.),"size":size.unwrap_or(1.)});
            if richness == true
                && let Some(value) = rich
            {
                controls[name]["richness"] = value.into();
            }
        }
    }
    json!({"name":text("name"),"vanilla":vanilla,
        "draft":{"planet":planet,"settings":{
            "seed":number("seed"),"width":number("width"),"height":number("height"),
            "starting_area":text("starting_area").parse::<f64>().ok(),
            "peaceful_mode":data.has("peaceful"),"autoplace_controls":controls
        }}
    })
}

fn server_settings(vm: LiveVm) -> impl IntoView {
    let endpoint = vm
        .snapshot
        .with_untracked(|s| text(&s["worlds"], "address"));
    let address = endpoint.rsplit_once(':').map_or("", |(ip, _)| ip);
    let next = vm
        .snapshot
        .with_untracked(|s| s["worlds"]["next_port"].as_u64().unwrap_or(34197));
    view! {
        <section class="panel connection">
            <h2><Icon name="Server"/>"Server settings"</h2>
            <p>{format!("Uses the current Factorio version and interface ({address}). Choose an unused UDP port. Rehearsals remain local.")}</p>
            <div class="dimensions">
                <label>"Game port"<input type="number" name="port" min="1024" max="65535" required value=next/></label>
                <label>"Max players"<input type="number" name="players" min="0" max="65535" required value="12"/></label>
                <label>"Memory (MiB)"<input type="number" name="memory" min="0" required value="0"/></label>
            </div>
            <p>"Zero means unlimited. Memory limits require 512–1048576 MiB on 64-bit Windows. Use a different password for joining the game."</p>
            <label>"Game password"<input name="game_password" type="password" minlength="8" maxlength="128" autocomplete="new-password" required/></label>
            <label>"Owner username"<input name="username" required maxlength="128" autocomplete="off"/></label>
            {super::forms::credentials(false)}
        </section>
    }
}

fn submit(vm: LiveVm, fields: FormData, planet: &str, vanilla: bool, create: bool) {
    let mut data = vm
        .map_catalog
        .with_untracked(|c| request(&fields, c, planet, vanilla));
    if data["name"].as_str().is_none_or(|s| {
        s.is_empty()
            || s.len() > 60
            || s != s.trim()
            || !s
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
    }) {
        vm.notice
            .set("Enter a name using letters, numbers, spaces, - or _ (up to 60 bytes).".into());
        return;
    }
    if create {
        data["preview"] = vm.panel.with_untracked(|p| p["preview"].clone());
        if vm.screen.get_untracked() == Screen::NewServer {
            for key in ["username", "confirm", "game_password", "new_password"] {
                let target = if key == "new_password" {
                    "password"
                } else {
                    key
                };
                data[target] = fields.get(key).as_string().into();
            }
            if data["password"] != data["confirm"] || data["password"] == data["game_password"] {
                vm.notice
                    .set("Confirm the owner password and choose a different game password.".into());
                return;
            }
            for key in ["port", "memory", "players"] {
                data[key] = fields
                    .get(key)
                    .as_string()
                    .and_then(|s| s.parse::<u32>().ok())
                    .into();
            }
            if !matches!(data["memory"].as_u64(), Some(0 | 512..=1_048_576)) {
                vm.notice
                    .set("Use 0 for unlimited memory or 512–1048576 MiB.".into());
                return;
            }
        }
    }
    vm.world(if create { "create" } else { "preview" }, data);
}

fn seed() -> u32 {
    (web_sys::js_sys::Math::random() * 4294967296.) as u32
}

pub(super) fn designer(vm: LiveVm) -> impl IntoView {
    let server = vm.screen.get_untracked() == Screen::NewServer;
    let planet = RwSignal::new(String::new());
    let vanilla = RwSignal::new(false);
    let random = RwSignal::new(seed());
    let form = NodeRef::<leptos::html::Form>::new();
    let job = move |create: bool| {
        let Some(form) = form.get_untracked() else {
            return;
        };
        if create && !form.report_validity() {
            return;
        }
        if let Ok(fields) = FormData::new_with_form(&form) {
            submit(
                vm,
                fields,
                &planet.get_untracked(),
                vanilla.get_untracked(),
                create,
            );
        }
    };
    let discover = move || {
        vm.map_catalog.set(Value::Null);
        vm.panel.set(Value::Null);
        vm.world("discover", json!({"vanilla":vanilla.get_untracked()}));
    };
    view! {
        <form class="panels designer" node_ref=form method="post" autocomplete="off" on:submit=move |ev|ev.prevent_default()>
            <fieldset disabled=move ||vm.busy.get() on:input=move |_|vm.panel.set(Value::Null)>
                <section class="panel">
                    <h2><Icon name="Map"/>{if server{"Create server"}else{"New map"}}</h2>
                    <label>{if server{"Server name"}else{"Map name"}}<input name="name" required maxlength="60"/></label>
                    {server.then(||view!{
                        <label>"Mod pack"<select on:change=move |ev|{
                            vanilla.set(event_target_value(&ev)=="vanilla"); discover();
                        }>
                            <option value="current">"Current mods and settings"</option>
                            <option value="vanilla">"Vanilla (base game)"</option>
                        </select></label>
                    })}
                    {move ||vm.map_catalog.with(|c|{
                        let planets=c["planets"].as_object()?;
                        let first=if planets.contains_key("nauvis"){"nauvis"}else{planets.keys().next()?};
                        planet.set(first.to_owned());
                        Some(view!{
                            <label>"Planet"<select aria-label="Planet" on:change=move |ev|{
                                vm.panel.set(Value::Null);planet.set(event_target_value(&ev));
                            }>
                                {planets.keys().map(|p|view!{<option value=p.clone() selected=p==first>{p.clone()}</option>}).collect_view()}
                            </select></label>
                        })
                    })}
                    <div class="seed"><label>"Seed"<input name="seed" type="number" required min="0" max="4294967295" prop:value=move ||random.get()/></label>
                        <button type="button" class="action" on:click=move |_|{random.set(seed());vm.panel.set(Value::Null)}>"Randomize"</button>
                    </div>
                    <div class="dimensions">
                        <label>"Width"<input name="width" type="number" required min="0" max="2000000" value="0"/></label>
                        <label>"Height"<input name="height" type="number" required min="0" max="2000000" value="0"/></label>
                        <label>"Starting area"<input name="starting_area" type="number" required min="0.17" max="6" step="0.01" value="1"/></label>
                    </div>
                    <p>"Use 0 for unlimited dimensions or at least 64 tiles."</p>
                    <label><input type="checkbox" name="peaceful"/>"Peaceful mode"</label>
                    {controls(vm,planet)}
                </section>
            </fieldset>
            <div class="stack">
                <section class="panel world-preview">
                    <h2><Icon name="Map"/>"Map preview"</h2>
                    {move ||vm.panel.with(|p| if let Some(image)=p["image"].as_str(){
                        view!{<img class="map-image" alt="Generated terrain preview" src=image.to_owned()/>}.into_any()
                    }else{
                        view!{<div class="map-empty">{move ||if vm.busy.get(){"Working…"}else{"Preview your settings before creating the world."}}</div>}.into_any()
                    })}
                    {move || if vm.map_catalog.with(|c|c.is_null()){
                        view!{<button type="button" class="action" disabled=move ||vm.busy.get() on:click=move |_|discover()>"Discover settings"</button>}.into_any()
                    }else{
                        view!{<button type="button" class="action" disabled=move ||vm.busy.get() on:click=move |_|job(false)>"Preview map"</button>}.into_any()
                    }}
                    {move ||vm.panel.with(|v|(v["creatable"]==false).then(||view!{<p>"This planet supports preview only."</p>}))}
                </section>
                {server.then(||server_settings(vm))}
                <div class="world-actions">
                    <button type="button" class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Dashboard)>"Cancel"</button>
                    <button type="button" class="action" disabled=move ||vm.busy.get() || vm.panel.with(|p|p["creatable"]!=true)
                        on:click=move |_|job(true)>{if server{"Create server"}else{"Create map"}}</button>
                </div>
                <p>{if server{"Creates a separate, stopped server. Sign in with its owner account to start it."}else{"Adds a save without changing the active world."}}</p>
            </div>
        </form>
    }
}

pub(super) fn switch(vm: LiveVm) -> impl IntoView {
    let target = vm.panel.with_untracked(|p| text(p, "name"));
    let current = vm.status.with_untracked(|s| text(s, "selected"));
    let stopped = move || {
        vm.status.with(|s| {
            matches!(s["state"].as_str(), Some("stopped" | "failed")) && s["pending"].is_null()
        })
    };
    view! {
        <div class="panels"><section class="panel">
            <h2>"Switch active world"</h2>
            <p>"Current world · "{current.clone()}</p><h3>{target.clone()}</h3>
            <p>{move ||if stopped(){"The manager will back up the current save before switching. Both worlds will remain available."}
                else{"Use Save & stop in the toolbar first. Wait for the game to stop before switching."}}</p>
            <div class="world-actions">
                <button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Dashboard)>"Cancel"</button>
                <button class="action" disabled=move ||vm.busy.get()||!stopped() on:click=move |_|vm.world("switch",json!({"name":target,"previous":current}))>"Back up & switch"</button>
            </div>
        </section></div>
    }
}
