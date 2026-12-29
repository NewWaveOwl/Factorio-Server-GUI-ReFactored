use super::{viewmodel::WorkshopVm as Vm, views::*};
use leptos::prelude::*;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;

fn upload(vm: Vm, label: &'static str, kind: RwSignal<String>) -> impl IntoView {
    view! {<label>{label}<input type="file" on:change=move |event|{
        let input=event_target::<web_sys::HtmlInputElement>(&event);
        if let Some(file)=input.files().and_then(|files|files.get(0)){
            vm.upload(kind.get_untracked(),file)
        }
    }/></label>}
}
pub fn panel(vm: Vm, state: &Value, page: &str) -> AnyView {
    match page{
        "Library"=>{
            let mut library=state["library"].clone();
            let version=state["desired"]["version"].as_str().unwrap_or_else(||state["installed"]["version"].as_str().unwrap_or_default());
            for k in keys(&state["versions"][version]){
                library[&k]=state["versions"][version][&k].clone();
            }
            view!{
                <h2>"Shared library"</h2>
                <div class="body">{upload(vm,"Import ZIP",RwSignal::new("mod".into()))}</div>
                {keys(&library).into_iter().map(|key|{
                    let info=&library[&key];
                    view!{<article><b>{format!("{} · {}",text(&info["name"]),text(&info["version"]))}</b>
                        <p>{strings(&info["dependencies"]).join(", ")}</p>
                        {action(vm,"Stage",json!({"action":"pin","name":info["name"],"version":info["version"]}))}
                        {key.contains('@').then(||action(vm,"Delete asset",json!({"action":"delete_asset","name":key})))}
                    </article>}
                }).collect_view()}
            }.into_any()
        }
        "Versions"=>versions(vm,state).into_any(),
        "Collections"=>collections(vm,state).into_any(),
        "Portal"=>portal(vm,state).into_any(),
        "Saves"=>view!{
            <h2>"Reconstruct from a save"</h2>
            <p>"Stage exact game and mod versions. Retain current startup settings."</p>
            {strings(&state["saves"]).into_iter().map(|name|view!{
                <article><b>{name.clone()}</b>
                {action(vm,"Inspect",json!({"action":"save","name":name}))}
                {action(vm,"Sync to draft",json!({"action":"sync_save","name":name}))}</article>
            }).collect_view()}
            {move ||{let result=vm.result.get();keys(&result["mods"]).into_iter().map(|k|view!{<p>{format!("{} · {}",k,text(&result["mods"][&k]["version"]))}</p>}).collect_view()}}
        }.into_any(),
        _=>settings(vm).into_any()
    }
}
fn versions(vm: Vm, state: &Value) -> impl IntoView {
    let v = RwSignal::new(String::new());
    view! {
        <h2>"Factorio versions"</h2>
        <div class="body">
        <input placeholder="Exact version" on:input=move|ev|v.set(event_target_value(&ev))/>
        <button on:click=move |_|vm.send(json!({"action":"download_game","version":v.get_untracked()}))>"Cache Linux headless"</button>
        {upload(vm,"Cache a manual ZIP or tar.xz for the entered version",v)}
        {action(vm,"Check channels",json!({"action":"channels"}))}
        {move ||{
            let data=vm.result.get();
            ["stable","experimental"].into_iter().filter_map(|channel|{
                let version=data[channel]["headless"].as_str()?;
                Some(view!{<p>{format!("{channel} · {version}")}
                    {action(vm,"Select installed",json!({"action":"select_version","version":version,"channel":channel}))}
                </p>})
            }).collect_view()
        }}
        </div>
        {strings(&state["downloads"]).into_iter().map(|version|view!{
            <article>{format!("Cached · {version}")}
            {action(vm,"Install",json!({"action":"install","version":version}))}
            {action(vm,"Clear cache",json!({"action":"clear_download","version":version}))}</article>
        }).collect_view()}
        {keys(&state["versions"]).into_iter().map(|version|view!{
            <article>{format!("Installed · {version}")}
            {action(vm,"Pin version",json!({"action":"select_version","version":version,"channel":"pinned"}))}
            {action(vm,"Uninstall",json!({"action":"uninstall","version":version}))}</article>
        }).collect_view()}
    }
}
fn collections(vm: Vm, state: &Value) -> impl IntoView {
    let name = RwSignal::new(String::new());
    view! {
        <h2>"Presets & packs"</h2>
        <p>"Load, edit the draft, then save under the same name to replace a collection. Saving revokes existing links."</p>
        <div class="buttons">
        <input placeholder="Collection name" on:input=move|ev|name.set(event_target_value(&ev))/>
        {["preset","pack"].into_iter().map(|kind|view!{
            <button on:click=move |_|vm.send(json!({"action":format!("save_{kind}"),"name":name.get_untracked()}))>{format!("Save {kind}")}</button>
        }).collect_view()}
        </div>
        {["preset","pack"].into_iter().map(|kind|{
            let list=&state[format!("{kind}s")];
            keys(list).into_iter().map(|k|{
                let key=k.clone();
                let share=text(&state["shares"][&k]);
                view!{<article><b>{format!("{kind} · {k}")}</b>
                    <p>{keys(&list[&k]["mods"]).join(", ")}</p>
                    {action(vm,"Load",json!({"action":format!("load_{kind}"),"name":k}))}
                    {action(vm,"Delete",json!({"action":format!("delete_{kind}"),"name":k}))}
                    {(kind=="pack").then(||view!{
                        <button on:click=move |_|vm.download("pack",key.clone())>"Export"</button>
                        {if share.is_empty(){action(vm,"Enable local link",json!({"action":"share","name":k})).into_any()}
                        else{view!{<a href=format!("/share/{share}")>"Download link"</a>{action(vm,"Revoke",json!({"action":"revoke","name":k}))}}.into_any()}}
                    })}
                </article>}
            }).collect_view()
        }).collect_view()}
    }
}
fn portal(vm: Vm, state: &Value) -> impl IntoView {
    let user = RwSignal::new(String::new());
    let secret = NodeRef::<leptos::html::Input>::new();
    let query = RwSignal::new(String::new());
    view! {
        <h2>"Factorio Mod Portal"</h2>
        <div class="body">
        {if state["logged_in"]==true{action(vm,"Log out",json!({"action":"logout"})).into_any()}
        else{view!{
            <input placeholder="Username" on:input=move|ev|user.set(event_target_value(&ev))/>
            <input placeholder="Service token" type="password" node_ref=secret/>
            <button on:click=move |_|if let Some(field)=secret.get_untracked(){
                vm.send(json!({"action":"login","name":user.get_untracked(),"value":field.value()}));field.set_value("");
            }>"Log in"</button>
        }.into_any()}}
        <p>"Credentials stay in memory for this session."</p>
        <input placeholder="Exact mod name" on:input=move |ev|query.set(event_target_value(&ev))/>
        <button on:click=move |_|vm.send(json!({"action":"portal","name":query.get_untracked()}))>"Find releases"</button>
        </div>
        {move||{
            let result=vm.result.get();
            let list=result["results"].as_array().into_iter().flatten().map(|item|
                view!{<article>{text(&item["name"])}{action(vm,"Releases",json!({"action":"portal","name":item["name"]}))}</article>}
            ).collect_view();
            view!{<p>{text(&result["title"])}</p>{list}
                {result["releases"].as_array().into_iter().flatten().rev().map(|r|view!{
                    <article>{format!("{} · Factorio {}",text(&r["version"]),text(&r["info_json"]["factorio_version"]))}
                    {action(vm,"Download & stage",json!({"action":"portal_pin","name":result["name"],"version":r["version"]}))}</article>
                }).collect_view()}
            }
        }}
    }
}
fn settings(vm: Vm) -> impl IntoView {
    view! {
        <h2>"Mod settings"</h2>
        <div class="body">{upload(vm,"Replace mod-settings.dat",RwSignal::new("settings".into()))}
        {action(vm,"Read declared settings",json!({"action":"settings"}))}</div>
        {move||vm.result.get().as_array().into_iter().flatten().map(|row|{
            let decl=&row["declaration"];
            let kind=text(&decl["type"]);
            let name=text(&decl["name"]);
            let scope=text(&decl["setting_type"]);
            let value=&row["value"];
            let current=value.as_str().map(String::from).unwrap_or_else(||value.to_string());
            let widget=match kind.as_str(){
                "bool-setting"=>"checkbox","int-setting"|"double-setting"=>"number",
                "string-setting"=>"text",_=>"hidden"
            };
            view!{<article>
                <small>{scope.clone()}</small><b>{name.clone()}</b>
                <p>{format!("Default {} · {}",decl["default_value"],decl["allowed_values"].as_array().map(|a|json!(a).to_string()).unwrap_or_default())}</p>
                {(widget=="hidden").then_some("Read only")}
                <input type=widget checked=value==true value=current
                    min=decl["minimum_value"].as_f64() max=decl["maximum_value"].as_f64()
                    on:change=move |ev|{
                        let input=ev.target().unwrap().unchecked_into::<web_sys::HtmlInputElement>();
                        let v=match widget{"checkbox"=>json!(input.checked()),"number"=>serde_json::from_str(&input.value()).unwrap_or(Value::Null),_=>json!(input.value())};
                        vm.send(json!({"action":"setting","name":name,"scope":scope,"value":v}))
                    }/>
            </article>}
        }).collect_view()}
    }
}
