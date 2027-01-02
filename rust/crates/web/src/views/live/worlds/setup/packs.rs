use super::*;

fn storage(g: Generator) -> Option<(web_sys::Storage, String)> {
    let key = format!(
        "fsm.packs.{}.{}",
        g.vm.instance.get_untracked(),
        g.vm.snapshot.with_untracked(|s| text(s, "user"))
    );
    Some((window().local_storage().ok()??, key))
}

fn saved(g: Generator) -> Value {
    storage(g)
        .and_then(|(store, key)| store.get_item(&key).ok().flatten())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn load(g: Generator, v: Value) {
    let version =
        g.vm.snapshot
            .with_untracked(|s| s["server"]["version"].clone());
    if v["version"] != version
        || v["schema"] != 1
        || !v["pack"].is_object()
        || !v["startup"].is_null() && !v["startup"].is_object()
    {
        g.vm.notice
            .set("Choose a valid pack for this Factorio version.".into());
        return;
    }
    if g.vm.startup.get_untracked() != v["startup"] && !confirm_reset(g.vm) {
        return;
    }
    g.choose(false, v["pack"].clone());
    g.vm.startup.set(v["startup"].clone());
}

pub(super) fn collections(g: Generator) -> impl IntoView {
    let list = RwSignal::new(saved(g));
    let label = RwSignal::new(String::new());
    let raw = RwSignal::new(String::new());
    let snapshot = move || {
        json!({"schema":1,"version":g.vm.snapshot.with_untracked(|s|s["server"]["version"].clone()),
        "pack":active(g),"startup":g.vm.startup.get_untracked()})
    };
    let update = move |name: String, value: Option<Value>| {
        let mut all = list.get_untracked();
        if let Some(v) = value {
            if name.trim().is_empty() || name.len() > 80 || all[&name].is_object() {
                g.vm.notice.set("Choose a new pack name.".into());
                return;
            }
            all[&name] = v;
        } else if let Some(m) = all.as_object_mut() {
            m.remove(&name);
        }
        if storage(g).is_some_and(|(store, key)| store.set_item(&key, &all.to_string()).is_ok()) {
            list.set(all);
            g.vm.notice.set("Mod packs updated in this browser.".into())
        } else {
            g.vm.notice
                .set("Browser storage unavailable. Export the manifest instead.".into())
        }
    };
    view! {<details class="setup-card"><summary>{move ||tr("Mod packs")}</summary>
        <p>{move ||tr("Save enabled versions and applied startup overrides in this browser. Manifests exclude mod files and credentials.")}</p>
        <label>{move ||tr("Pack name")}<input maxlength="80" on:input=move |e|label.set(event_target_value(&e)) /></label>
        <button type="button" class="plate" on:click=move |_|update(label.get_untracked().trim().into(),Some(snapshot()))>{move ||tr("Save pack")}</button>
        {move||list.with(|all|all.as_object().into_iter().flatten().map(|(name,value)|{
            let v=value.clone();let id=name.clone();
            view!{<div class="pack-tools"><b>{name.clone()}</b>
                <button type="button" class="plate" on:click=move |_|load(g,v.clone())>{move ||tr("Load")}</button>
                <button type="button" class="plate" on:click=move |_|update(id.clone(),None)>{move ||tr("Remove")}</button></div>}
        }).collect_view())}
        <textarea aria-label=move ||tr("Pack manifest") maxlength="64000" prop:value=move||raw.get() on:input=move |e|raw.set(event_target_value(&e))></textarea>
        <button type="button" class="plate" on:click=move |_|raw.set(snapshot().to_string())>{move ||tr("Export pack")}</button>
        <button type="button" class="plate" on:click=move |_|load(g,serde_json::from_str(&raw.get_untracked()).unwrap_or_default())>{move ||tr("Import pack")}</button>
    </details>}
}
