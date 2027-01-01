use super::*;
mod packs;

pub(super) fn game(g: Generator) -> impl IntoView {
    let version =
        g.vm.snapshot
            .with_untracked(|s| text(&s["server"], "version"));
    let select = move |id: String| {
        if !id.is_empty() && g.planet.get_untracked() != "nauvis" {
            g.reset("nauvis", "")
        }
        g.scenario.set(id.clone());
        g.input.update(|v| {
            if let Some(o) = v.as_object_mut() {
                o.remove("exchange");
                o.insert("scenario".into(), id.into());
            }
        });
    };
    view! {
        <div class="mode-select"><aside>
            <h3>"Main game"</h3>
            <button type="button" class:chosen=move||g.scenario.with(String::is_empty) on:click=move |_|select(String::new())>"Freeplay"</button>
            <h3>"Scenarios"</h3>
            {move||g.vm.map_catalog.with(|v|v["scenarios"].as_array().into_iter().flatten().map(|r|{
                let id=text(r,"id");let key=id.clone();
                view!{<button type="button" class:chosen=move||g.scenario.get()==key disabled=r["multiplayer"]!=true
                    title=if r["multiplayer"]==true{id.clone()}else{"No declared multiplayer support".into()}
                    on:click=move |_|select(id.clone())>{text(r,"title")}</button>}
            }).collect_view())}
            {move||g.vm.map_catalog.with(Value::is_null).then(||view!{<p>"Reading scenarios from the selected pack…"</p>})}
        </aside><section>
            <h3>{format!("Factorio {version} · Multiplayer")}</h3>
            {move||{
                let id=g.scenario.get();
                let info=g.vm.map_catalog.with(|c|c["scenarios"].as_array()?.iter().find(|r|r["id"]==id).cloned());
                let (title,desc)=info.map_or(("Freeplay".into(),"Build a factory with your friends. Choose your mods, explore the terrain and set your own goals.".into()),|v|(text(&v,"title"),text(&v,"description")));
                view!{<h2>{title}</h2><p>{desc}</p><small>{id}</small>}
            }}
            <p>"Scenarios follow the enabled packages. Return here after changing mods to see new game types."</p>
        </section></div>
    }
}

pub(super) fn scenario(g: Generator) -> impl IntoView {
    view! {<section class="setup-card"><h2>{move||g.scenario.get()}</h2>
        <p>"The scenario controls terrain and spawn locations. Set teams, starting conditions and other scripted options in Factorio after joining."</p>
        <strong>{move||if g.fresh.get(){"Scenario save verified"}else if g.vm.busy.get(){"Preparing scenario…"}else{"Scenario needs verification"}}</strong>
        <button type="button" class="plate" disabled=move||g.vm.busy.get() on:click=move |_|g.preview()>"Verify scenario"</button>
    </section>}
}

pub(super) fn summary(g: Generator, data: Value) -> impl IntoView {
    let vm = g.vm;
    let ip = vm
        .snapshot
        .with_untracked(|s| text(&s["worlds"], "address"));
    let addr = format!(
        "{}:{}",
        ip.rsplit_once(':').map_or("", |p| p.0),
        data["port"]
    );
    let mode = if !g.scenario.with_untracked(String::is_empty) {
        g.scenario.get_untracked()
    } else if data["exchange"].is_string() {
        "Freeplay · Imported exchange string".into()
    } else {
        format!(
            "Freeplay · {} · Seed {}",
            text(&data["draft"], "planet"),
            data["draft"]["settings"]["seed"]
        )
    };
    let mods = active(g);
    let names = mods
        .as_object()
        .into_iter()
        .flat_map(|m| m.iter())
        .map(|(n, v)| format!("{} {}", n, v.as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join(", ");
    view! {<section class="setup-card review"><h2>{text(&data,"name")}</h2><h3>{mode}</h3>
        <p>{format!("Game address {addr} · UDP")}</p>
        <p>{format!("Players {} · Memory {} MiB · Owner {}",data["players"],data["memory"],text(&data,"username"))}</p>
        <p>"Zero means unlimited. The new server starts stopped with private dashboard access."</p>
        <h3>"Enabled packages"</h3><p>{names}</p>
        <p>{format!("{} startup overrides",vm.startup.with_untracked(|v|v.as_object().map_or(0,|m|m.len())))}</p>
        {vm.panel.with_untracked(|v|v["image"].as_str().map(|src|view!{<img alt="Reviewed terrain" src=src.to_owned()/>}))}
    </section>}
}

fn active(g: Generator) -> Value {
    if g.vanilla.get_untracked() {
        return g
            .vm
            .snapshot
            .with_untracked(|s| json!({"base":s["server"]["version"]}));
    }
    let pack = g.vm.pack.get_untracked();
    if pack.is_object() {
        pack
    } else {
        g.vm.snapshot
            .with_untracked(|s| s["server"]["mods"].clone())
    }
}

fn startup_row(row: &Value, edits: RwSignal<Value>, g: Generator) -> AnyView {
    let decl = &row["declaration"];
    let key = text(decl, "name");
    let kind = text(decl, "type");
    let val = &row["value"];
    let id = key.clone();
    let change = move |v: Value| {
        edits.update(|m| m[&id] = v);
        g.dirty.set(true)
    };
    let field = if let Some(choices) = decl["allowed_values"].as_array().filter(|c| !c.is_empty()) {
        view!{<select on:change=move|ev|change(serde_json::from_str(&event_target_value(&ev)).unwrap_or_default())>
            {choices.iter().map(|v|view!{<option selected=v==val value=v.to_string()>{v.as_str().map(str::to_owned).unwrap_or_else(||v.to_string())}</option>}).collect_view()}
        </select>}.into_any()
    } else {
        match kind.as_str(){
        "bool-setting"=>view!{<input type="checkbox" prop:checked=val.as_bool().unwrap_or(false)
            on:change=move|ev|change(event_target_checked(&ev).into())/>}.into_any(),
        "string-setting"=>view!{<input type="text" value=val.as_str().unwrap_or_default().to_owned()
            on:input=move|ev|change(event_target_value(&ev).into())/>}.into_any(),
        "int-setting"|"double-setting"=>view!{<input type="number" step=if kind=="int-setting"{"1"}else{"any"}
            value=val.to_string() on:input=move|ev|change(serde_json::from_str(&event_target_value(&ev)).unwrap_or_default())/>}.into_any(),
        _=>view!{<small>"Read only"</small>}.into_any()
    }
    };
    view! {<label>{key}{field}</label>}.into_any()
}

pub(super) fn confirm_reset(vm: LiveVm) -> bool {
    !vm.startup
        .with_untracked(|s| s.as_object().is_some_and(|m| !m.is_empty()))
        || window()
            .confirm_with_message(
                "Replace the applied startup overrides with the selected pack’s settings?",
            )
            .unwrap_or(false)
}

fn startup_review(g: Generator) -> Option<impl IntoView> {
    let vm = g.vm;
    let names = vm
        .panel
        .with(|p| p["incompatible_startup"].as_array().cloned())?;
    let label = names
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    Some(view! {
        <div class="pack-alert" role="alert">
            <strong>"Incompatible startup overrides"</strong>
            <p>{label}</p>
            <p>"Change the selection to keep these overrides or remove just the listed settings to continue."</p>
            <button type="button" class="plate" disabled=move||vm.busy.get() on:click=move |_|{
                vm.startup.update(|settings| {
                    if let Some(edits) = settings.as_object_mut() {
                        for key in names.iter().filter_map(Value::as_str) { edits.remove(key); }
                    }
                });
                g.choose(false,vm.pack.get_untracked());
            }>"Remove incompatible overrides"</button>
        </div>
    })
}

pub(super) fn settings(g: Generator) -> impl IntoView {
    let vm = g.vm;
    view! {
        {move||vm.map_catalog.with(|v|{
            let rows=v["startup"].as_array().filter(|r|!r.is_empty())?;
            let edits=RwSignal::new(vm.startup.get_untracked());
            Some(view!{<details class="setup-card"><summary>"Startup settings"</summary>
                {rows.iter().map(|row|startup_row(row,edits,g)).collect_view()}
                <button type="button" class="plate" disabled=move||vm.busy.get() on:click=move |_|{
                    g.choose(false,active(g));vm.startup.set(edits.get_untracked())
                }>"Apply startup settings"</button>
            </details>})
        })}
        {move||g.dirty.get().then_some("Apply startup settings to continue. Selecting another pack discards unapplied changes.")}
        {packs::collections(g)}
        {move||startup_review(g)}
        {move||(!g.discovering()&&!vm.busy.get()&&vm.map_catalog.with(Value::is_null)&&!vm.panel.with(|v|v["incompatible_startup"].is_array())).then(||view!{
            <button type="button" class="plate" on:click=move |_|g.choose(g.vanilla.get_untracked(),vm.pack.get_untracked())>"Retry discovery"</button>
            {vm.startup.with(|s|s.as_object().is_some_and(|v|!v.is_empty())).then(||view!{
                <button type="button" class="plate" on:click=move |_|{if confirm_reset(vm){vm.startup.set(Value::Null);g.choose(g.vanilla.get_untracked(),vm.pack.get_untracked())}}>"Retry without startup overrides"</button>
            })}
        })}
    }
}

pub(super) fn exchange(g: Generator) -> impl IntoView {
    let code = RwSignal::new(String::new());
    let vm = g.vm;
    view! {<details class="setup-card"><summary>"Map exchange string"</summary>
        <p>"Import replaces manual terrain and rule settings for preview and creation."</p>
        <textarea aria-label="Map exchange string" placeholder=">>>…<<<" on:input=move|ev|code.set(event_target_value(&ev).split_whitespace().collect())></textarea>
        <button type="button" class="plate" disabled=move||vm.busy.get()||g.input.with(Value::is_null) on:click=move |_|{
            let raw=code.get_untracked();
            if raw.len()>24000||!raw.starts_with(">>>")||!raw.ends_with("<<<"){vm.notice.set("Paste a complete Factorio exchange string.".into());return}
            g.reset("nauvis","");g.input.update(|v|v["exchange"]=raw.into());
        }>"Import string"</button>
        {move||if g.input.with(|v|v["exchange"].is_string()){
            view!{<strong>"Imported terrain"</strong><button type="button" class="plate" on:click=move |_|g.reset("nauvis","")>"Use manual settings"</button>}.into_any()
        }else{
            view!{<button type="button" class="plate" disabled=move||!g.fresh.get()||vm.panel.with(|v|v["creatable"]!=true)
                on:click=move |_|{let mut data=g.input.get_untracked();data["preview"]=vm.panel.with_untracked(|p|p["preview"].clone());vm.world("export",data)}>"Export preview string"</button>}.into_any()
        }}
        {move||(g.fresh.get()).then(||vm.panel.with(|v|v["exported"].as_str().map(|s|super::super::connection::copy_button("Copy exchange string".into(),s.into()))))}
    </details>}
}
