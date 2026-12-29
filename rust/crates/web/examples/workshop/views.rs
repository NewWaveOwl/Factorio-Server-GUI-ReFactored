use super::{service, tools, viewmodel::WorkshopVm as Vm};
use leptos::prelude::*;
use serde_json::{Value, json};

pub fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
pub fn keys(v: &Value) -> Vec<String> {
    v.as_object()
        .map(|v| v.keys().cloned().collect())
        .unwrap_or_default()
}
pub fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().map(text).collect()
}
pub fn action(vm: Vm, label: &'static str, data: Value) -> impl IntoView {
    view! {<button on:click=move |_|vm.send(data.clone())>{label}</button>}
}
pub fn workshop(vm: Vm) -> impl IntoView {
    view! {
        <header><strong>"FACTORIO " <span>" / REFACTORED"</span></strong><small>"OFFLINE WORKSHOP"</small></header>
        <div class="feedback" role="status">
            {move ||if vm.busy.get(){format!("Working · {}",vm.progress.get())}else{vm.message.get()}}
            <button hidden=move ||!vm.busy.get() on:click=move |_|service::cancel()>"Cancel"</button>
        </div>
        <fieldset disabled=move ||vm.busy.get()>
        {move ||{
            let state=vm.state.get();
            let pending=vm.pending.get();
            if state.is_null(){return view!{
                <button on:click=move |_|vm.refresh(String::new())>"Retry loading servers"</button>
            }.into_any()}
            let id=pending.clone().unwrap_or_else(||text(&state["server"]));
            let active=id.clone();
            let pages=["Manifest","Library","Portal","Versions","Collections","Saves","Settings"];
            let toolbar=view!{
                <div class="bar"><h1>"Mods & versions"</h1>
                    <label>"Server " <select on:change=move |ev|vm.refresh(event_target_value(&ev))>
                    {strings(&state["servers"]).into_iter().map(|name|view!{<option selected=name==active>{name.clone()}</option>}).collect_view()}
                    </select></label>
                    <button on:click=move |_|vm.refresh(id.clone())>"Refresh"</button>
                </div>
            };
            if pending.is_some(){
                return view!{ {toolbar}<p>"Server details unavailable. Refresh or select another server."</p> }.into_any()
            }
            view!{
                {toolbar}
                <nav>{pages.into_iter().map(|p|view!{
                    <button class:active=move ||vm.page.get()==p on:click=move |_|{vm.page.set(p);vm.result.set(Value::Null)}>{p}</button>
                }).collect_view()}</nav>
                <main>
                <section>{move ||match vm.page.get(){
                    "Manifest"=>manifest(vm,&state).into_any(),
                    other=>tools::panel(vm,&state,other)
                }}</section>
                <aside>{preview(vm,&vm.state.get_untracked())}</aside>
                </main>
            }.into_any()
        }}
        </fieldset>
    }
}
fn pin(pin: &Value) -> String {
    if pin.is_null() {
        return "—".into();
    }
    format!(
        "{}{}",
        text(&pin["version"]),
        if pin["enabled"] == true {
            ""
        } else {
            " · off"
        }
    )
}
fn manifest(vm: Vm, state: &Value) -> impl IntoView {
    let installed = &state["installed"];
    let m = if state["desired"].is_object() {
        &state["desired"]
    } else {
        installed
    };
    let mut names = keys(&m["mods"]);
    names.extend(keys(&installed["mods"]));
    names.sort();
    names.dedup();
    let server = text(&state["server"]);
    view! {
        <h2>"Mod manifest"</h2>
        <div class="buttons">
            {action(vm,"Reset to installed",json!({"action":"reset"}))}
            {action(vm,"Clear mods",json!({"action":"clear"}))}
            <button on:click=move |_|vm.download("server",server.clone())>"Export installed"</button>
        </div>
        <div class="row labels"><span>"Mod"</span><span>"Installed"</span><span>"Desired"</span><span>"Stage"</span></div>
        {names.into_iter().map(|name|{
            let next=&m["mods"][&name];
            let enabled=next["enabled"]==true;
            let controls=(name!="base"&&!next.is_null()).then(||view!{
                {action(vm,if enabled{"Disable"}else{"Enable"},json!({"action":"toggle","name":name,"value":!enabled}))}
                {action(vm,"Remove",json!({"action":"remove","name":name}))}
            });
            view!{<div class="row"><b>{name.clone()}</b><code>{pin(&installed["mods"][&name])}</code><code>{pin(next)}</code><div>{controls}</div></div>}
        }).collect_view()}
    }
}
fn preview(vm: Vm, state: &Value) -> impl IntoView + use<> {
    let preview = &state["preview"];
    let current = text(&state["installed"]["version"]);
    let target = text(&state["desired"]["version"]);
    view! {
        <h2>"Review changes"</h2>
        <div class="body">
        <small>"FACTORIO"</small>
        <h3>{current}{(!target.is_empty()).then(||format!(" → {target}"))}</h3>
        <p>{format!("Generation {} · {} prototypes",state["generation"],state["catalog"]["prototypes"].as_u64().unwrap_or(0))}</p>
        {preview["changes"].as_array().into_iter().flatten().map(|c|view!{<p><b>{text(&c["name"])}</b><br/>{format!("{} → {}",pin(&c["from"]),pin(&c["to"]))}</p>}).collect_view()}
        {(preview["settings_changed"]==true).then_some("Settings changed · restart required")}
        {strings(&preview["issues"]).into_iter().map(|error|view!{<p class="issue">{error}</p>}).collect_view()}
        <div class="buttons">
        {action(vm,"Resolve locally",json!({"action":"resolve"}))}
        {action(vm,"Fetch missing",json!({"action":"sync_dependencies"}))}
        </div>
        <p>"Apply runs the pinned game and enabled mods in a copy. Only use trusted files."</p>
        <button class="primary" disabled=preview["can_apply"]!=true on:click=move |_|vm.act("apply")>"Apply & verify"</button>
        <button disabled=state["can_rollback"]!=true on:click=move |_|vm.act("rollback")>"Roll back"</button>
        </div>
    }
}
