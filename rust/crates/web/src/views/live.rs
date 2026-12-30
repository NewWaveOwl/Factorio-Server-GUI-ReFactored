mod admin;
mod forms;
mod maintenance;
mod telemetry;

use super::{Brand, Page, Route, navigation};
use crate::components::Metric;
use crate::viewmodels::live::{LiveVm, Refresh, Screen};
use leptos::prelude::*;
use serde_json::{Value, json};

fn text(data: &Value, key: &str) -> String {
    data[key].as_str().unwrap_or_default().to_owned()
}

fn metric(data: &Value, key: &str) -> String {
    data[key]
        .as_number()
        .map_or_else(|| "—".into(), ToString::to_string)
}

fn report(
    page: Page,
    title: &'static str,
    mut rows: Vec<(String, String)>,
    empty: &'static str,
    preview: bool,
) -> impl IntoView {
    let total = rows.len();
    if preview {
        rows.truncate(6)
    }
    view! {
        <section class="panel">
            <h2>{title}
                {preview.then(||view!{<a href=page.href()>{format!("View all ({total})")}</a>})}
            </h2>
            {rows.is_empty().then(||view!{<p>{empty}</p>})}
            <ul>{rows.into_iter().map(|(name,value)|view!{<li>{name}<small>{value}</small></li>}).collect_view()}</ul>
        </section>
    }
}

fn details(page: Page, data: &Value, status: &Value) -> impl IntoView + use<> {
    if matches!(
        page,
        Page::Map | Page::Research | Page::Production | Page::Resources
    ) {
        if status["telemetry"]["schema"] == 1 {
            return telemetry::report(page, &status["telemetry"], data, None);
        }
        if status["saved_report"]["schema"] == 1 {
            let saved = &status["saved_report"];
            let age = status["sampled_ms"].as_u64().unwrap_or_default() / 1000;
            let age = age.saturating_sub(saved["saved_at"].as_u64().unwrap_or_default());
            return telemetry::report(page, saved, data, Some(age));
        }
    }
    let server = &data["server"];
    let rows = |page: Page| -> Vec<(String, String)> {
        match page {
            Page::Overview => [
                ("State", text(status, "state")),
                ("Source", text(status, "source")),
                ("Reading age (seconds)", metric(status, "age")),
                ("Discovered prototypes", metric(server, "prototypes")),
                ("Selected save", text(server, "selected")),
                ("Sharing interface", text(data, "network")),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), if v.is_empty() { "—".into() } else { v }))
            .collect(),
            Page::Mods => server["mods"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(name, v)| {
                    (
                        name.clone(),
                        v.as_str().unwrap_or("Unknown version").to_owned(),
                    )
                })
                .collect(),
            Page::Saves => ["saves", "backups"]
                .into_iter()
                .flat_map(|kind| {
                    server[kind]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(move |item| {
                            (
                                text(item, "name"),
                                format!("{} · {} bytes", kind, metric(item, "bytes")),
                            )
                        })
                })
                .collect(),
            _ => vec![],
        }
    };
    let empty = |page: Page| match page {
        Page::Mods if server["mods"].is_object() => "No enabled mods",
        Page::Mods => "Mod information unavailable",
        Page::Saves => "No saves or backups in this snapshot",
        _ if status["save_reader"] == "loading" => "Reading the latest save…",
        _ if status["save_reader"] == "unavailable" => {
            "Could not verify the latest save report. Retrying automatically."
        }
        _ => "No telemetry for this report. Waiting for a fresh game snapshot.",
    };
    view! {
        {(page==Page::Overview).then(||view!{
            <div class="metrics">
                <Metric label="Players" icon="Users" value=metric(status,"players") unit=""/>
                <Metric label="Updates per second" icon="GaugeHigh1" value=metric(status,"ups") unit="UPS"/>
                <Metric label="CPU load" icon="Microchip" value=metric(status,"cpu_percent") unit="%"/>
                <Metric label="Memory" icon="Memory" value=metric(status,"memory_mib") unit="MiB"/>
            </div>
        })}
        {report(page,page.label(),rows(page),empty(page),false)}
        {(page==Page::Overview).then(||view!{
            {report(Page::Mods,"Enabled mods",rows(Page::Mods),empty(Page::Mods),true)}
            {report(Page::Saves,"Saves & backups",rows(Page::Saves),empty(Page::Saves),true)}
        })}
    }.into_any()
}

fn game_button(vm: LiveVm, op: &'static str, label: &'static str) -> impl IntoView {
    let disabled = move || {
        vm.busy.get()
            || vm.status.with(|s| {
                !s["pending"].is_null()
                    || !matches!(
                        (op, s["state"].as_str()),
                        ("start", Some("stopped" | "failed"))
                            | ("retry", Some("starting"))
                            | (
                                "save" | "backup" | "restart" | "stop",
                                Some("running" | "starting")
                            )
                    )
            })
    };
    let submit = move |_| {
        let session = vm.snapshot.with_untracked(|v| v["session_id"].clone());
        let revision = vm.status.with_untracked(|v| v["revision"].clone());
        vm.submit(
            "control",
            json!({"operation":op,"session_id":session,"revision":revision}),
        );
    };
    view! { <button class="action" disabled=disabled on:click=submit>{label}</button> }
}

fn controls(vm: LiveVm) -> impl IntoView {
    let retry = Memo::new(move |_| {
        vm.status
            .with(|s| s["state"] == "starting" && s["pending"].is_null())
    });
    view! {
        <div class="tools">
            <strong>"Game controls"</strong>
            {move || if retry.get() {
                game_button(vm, "retry", "Retry connection")
            } else {
                game_button(vm, "start", "Start")
            }}
            {game_button(vm, "save", "Save")}
            {game_button(vm, "backup", "Back up")}
            {game_button(vm, "restart", "Save & restart")}
            {game_button(vm, "stop", "Save & stop")}
            <span role="status">{move || vm.status.with(|s|match s["pending"].as_str(){
                Some(op)=>format!("In progress · {op}"),
                None=>text(s,"result"),
            })}</span>
        </div>
    }
}

fn tools(vm: LiveVm, data: &Value, elevated: bool) -> impl IntoView + use<> {
    let hosted = elevated && vm.status.with_untracked(|s| s["source"] == "host");
    let guest = text(data, "user").is_empty();
    let selected = vm.language.get();
    let labels = &data["languages"][&selected]["labels"];
    let label = |key: &str, default: &str| labels[key].as_str().unwrap_or(default).to_owned();
    let users = label("users", "Users & access");
    let maintenance = label("maintenance", "Maintenance");
    let password = label("password", "Password");
    let role = text(data, "role");
    let interfaces = data["interfaces"].as_array().cloned().unwrap_or_default();
    let title = format!(
        "{} · {}",
        text(&data["server"], "name"),
        text(&data["server"], "version")
    );
    view! {
        <div class="tools">
            <strong>{title}</strong>
            <span>{role}</span>
            {(!interfaces.is_empty()).then(||view!{
                <select aria-label="Monitor interface locally" on:change=move |ev|vm.monitor.set(event_target_value(&ev))>
                    <option value="">"VPN monitor · display only"</option>
                    {interfaces.into_iter().map(|item|{
                        let label=format!("{} · {} · {}",text(&item,"name"),text(&item,"address"),if item["up"]==true{"Up"}else{"Down"});
                        view!{<option selected=vm.monitor.get_untracked()==label value=label.clone()>{label.clone()}</option>}
                    }).collect_view()}
                </select>
            })}
            <select aria-label="Language" on:change=move |ev|vm.language.set(event_target_value(&ev))>
                {data["languages"].as_object().into_iter().flatten().map(|(code,dict)|view!{
                    <option selected=code==&selected value=code.clone()>{text(dict,"name")}</option>
                }).collect_view()}
            </select>
            <button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Dashboard)>{label("dashboard","Dashboard")}</button>
            <button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Help)>{label("help","Help")}</button>
            {elevated.then(||view!{<button class="action" disabled=move ||vm.busy.get() on:click=move |_|{
                vm.show(Screen::Maintenance);vm.submit("diagnostics",json!({}));
            }>{maintenance}</button>})}
            {elevated.then(||view!{<button class="action" disabled=move ||vm.busy.get() on:click=move |_|{
                vm.show(Screen::Users);vm.submit("admin",json!({}));
            }>{users}</button>})}
            {guest.then(||view!{<button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Request)>"Request admin access"</button>})}
            {(!guest).then(||view!{<button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Password)>{password}</button>})}
            <button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.submit("logout",json!({}))>{label("logout","Sign out")}</button>
        </div>
        {hosted.then(||controls(vm))}
    }
}

fn signed_in(vm: LiveVm, route: ReadSignal<Route>, role: &str) -> impl IntoView + use<> {
    let elevated = matches!(role, "admin" | "owner");
    view! {
        {move ||vm.snapshot.with(|data|tools(vm,data,elevated))}
        {move ||match vm.screen.get(){
            Screen::Users if elevated=>view!{<div class="panels">{move ||if vm.panel.get().is_null(){
                view!{<p>"Loading accounts…"</p>}.into_any()
            }else{admin::users(vm).into_any()}}</div>}.into_any(),
            Screen::Help=>maintenance::help(elevated,vm.status.with_untracked(|s|s["source"]=="host")).into_any(),
            Screen::Maintenance if elevated=>maintenance::screen(vm).into_any(),
            Screen::Dashboard | Screen::Users | Screen::Maintenance=>view!{
                <div class="toolbar">{navigation(route)}</div>
                <div class="panels reports">{move ||vm.snapshot.with(|model|details(route.get().page,model,&vm.status.get()))}</div>
            }.into_any(),
            Screen::Request=>view!{<div class="panels">{move ||forms::request(vm)}</div>}.into_any(),
            Screen::Password=>view!{<div class="panels"><section class="panel">
                <h2>"Change password"</h2>
                <forms::Form vm=vm action="password" label="Change password">
                    {forms::password("current_password","Your password")}{forms::credentials(false)}
                </forms::Form>
            </section></div>}.into_any()
        }}
    }
}

pub fn dashboard() -> impl IntoView {
    let vm = LiveVm::new();
    let route = Route::observe();
    // Remount forms even when a new session has the same role and username.
    // Catalog and interface updates within one session keep existing drafts.
    let identity = Memo::new(move |_| {
        vm.snapshot.with(|v| {
            (!v.is_null()).then(|| {
                (
                    text(v, "instance"),
                    text(v, "session_id"),
                    text(v, "user"),
                    text(v, "role"),
                )
            })
        })
    });
    view! {
        <div class="live">
            <header><Brand/><small class="sample">{move ||vm.list.with(|list| match list["mode"].as_str(){
                Some("production")=>"PRODUCTION",
                Some("rehearsal")=>"REHEARSAL",
                Some("preview")=>"ISOLATED PREVIEW",
                _=>"MANAGER"
            })}</small></header>
            <div class="toolbar">
                <select aria-label="Server" disabled=move ||vm.busy.get()
                    on:change=move |ev|vm.select(event_target_value(&ev))>
                    {move ||vm.list.get()["servers"].as_array().into_iter().flatten().map(|s|{
                        let id=text(s,"id");
                        view!{<option value=id.clone() selected=vm.instance.get()==id>{text(s,"label")}</option>}
                    }).collect_view()}
                </select>
                {move ||identity.get().is_some().then(||view!{
                    <button class="action" aria-disabled=move ||(vm.refresh.get()!=Refresh::Idle).to_string()
                        on:click=move |_|vm.refresh_now()>"Refresh"</button>
                })}
                <span role="status">{move ||match vm.refresh.get(){
                    Refresh::Retrying=>"Stale · Retrying in 5s".to_owned(),
                    Refresh::Fetching=>"Refreshing…".to_owned(),
                    Refresh::Idle=>vm.notice.get(),
                }}</span>
            </div>
            <main>{move ||match identity.get(){
                Some((_,_,_,role))=>signed_in(vm,route,&role).into_any(),
                None=>view!{<div class="panels">{move ||if vm.refresh.get()==Refresh::Idle {
                    forms::login(vm).into_any()
                } else {
                    view!{<p>"Checking session…"</p>}.into_any()
                }}</div>}.into_any()
            }}</main>
        </div>
    }
}
