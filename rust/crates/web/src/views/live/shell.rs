use super::*;

fn game_button(
    vm: LiveVm,
    op: &'static str,
    label: &'static str,
    icon: &'static str,
) -> impl IntoView {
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
    view! { <button class="action" data-op=op aria-label=label title=label disabled=disabled on:click=submit><Icon name=icon/></button> }
}

fn controls(vm: LiveVm) -> impl IntoView {
    let retry = Memo::new(move |_| {
        vm.status
            .with(|s| s["state"] == "starting" && s["pending"].is_null())
    });
    view! {
        <div class="commands" role="group" aria-label="Game controls">
            {move || if retry.get() {
                game_button(vm, "retry", "Retry connection", "NetworkWired")
            } else {
                game_button(vm, "start", "Start", "Play")
            }}
            {game_button(vm, "save", "Save", "FloppyDisk")}
            {game_button(vm, "backup", "Back up", "FileZipper1")}
            {game_button(vm, "restart", "Save & restart", "ArrowsRotate")}
            {game_button(vm, "stop", "Save & stop", "Stop")}

        </div>
    }
}

fn label(vm: LiveVm, data: &Value, key: &str, fallback: &str) -> String {
    data["languages"][vm.language.get()]["labels"][key]
        .as_str()
        .unwrap_or(fallback)
        .to_owned()
}

pub(super) fn viewer_header(vm: LiveVm) -> impl IntoView {
    let link = move || {
        if vm.refresh.get() != Refresh::Idle || vm.snapshot.with(Value::is_null) {
            return None;
        }
        let id = vm.instance.get();
        vm.list.with(|list| {
            let row = list["servers"].as_array()?.iter().find(|s| s["id"]==id)?;
            let trusted = row["trusted_link"].is_string();
            let secure = row["admin_link"].as_str().filter(|s|s.starts_with("https://")).map(String::from);
            Some(view!{
                {trusted.then(||view!{
                    <a class="action" href=format!("/admin#server/{id}") rel="noreferrer">
                        <Icon name="ShieldHalved"/>"Admin sign in (HTTP)"
                    </a>
                })}
                {secure.map(|href|view!{
                    <a class="action" href=href rel="noreferrer" title="Verify the server certificate before signing in.">
                        <Icon name="ShieldHalved"/>"Admin sign in (HTTPS)"
                    </a>
                })}
            })
        })
    };
    view! { <div class="account"><span>"VPN viewer · Read only"</span>{link}</div> }
}

pub(super) fn account(vm: LiveVm, data: &Value, elevated: bool) -> impl IntoView + use<> {
    let guest = text(data, "user").is_empty();
    let interfaces = data["interfaces"].as_array().cloned().unwrap_or_default();
    let label = |key: &str, fallback: &str| label(vm, data, key, fallback);
    view! {
        <div class="account">
            {crate::services::backend::trusted_vpn().then(||view!{<span class="vpn-warning">"Trusted VPN · HTTP"</span>})}
            {(!interfaces.is_empty()).then(||view!{
                <div class="monitor"><Icon name="NetworkWired"/><select aria-label="Monitor interface locally" on:change=move |ev|vm.monitor.set(event_target_value(&ev))>
                    <option value="">"VPN monitor"</option>
                    {interfaces.into_iter().map(|item|{
                        let label=format!("{} · {} · {}",text(&item,"name"),text(&item,"address"),if item["up"]==true{"Up"}else{"Down"});
                        view!{<option selected=vm.monitor.get_untracked()==label value=label.clone()>{label.clone()}</option>}
                    }).collect_view()}
                </select></div>
            })}

            <button class="action" popovertarget="settings" disabled=move ||vm.busy.get()><Icon name="Gear"/>"Settings"</button>
            <div id="settings" popover="auto">
                <button class="action" popovertarget="settings" popovertargetaction="hide" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Help)>{label("help","Help")}</button>
                {(!guest).then(||view!{<button class="action" popovertarget="settings" popovertargetaction="hide" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Password)>{label("password","Password")}</button>})}
                {elevated.then(||view!{<button class="action" popovertarget="settings" popovertargetaction="hide" disabled=move ||vm.busy.get() on:click=move |_|{
                    vm.show(Screen::Maintenance);vm.submit("diagnostics",json!({}));
                }>{label("maintenance","Maintenance")}</button>})}
            </div>
            {elevated.then(||view!{<button class="action" disabled=move ||vm.busy.get() on:click=move |_|{
                vm.show(Screen::Users);vm.submit("admin",json!({}));
            }><Icon name="ShieldHalved"/>{label("users","Users & access")}</button>})}
            {guest.then(||view!{<button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Request)>"Request admin access"</button>})}
            <button class="action dark" disabled=move ||vm.busy.get() on:click=move |_|vm.submit("logout",json!({}))><Icon name="RightFromBracket"/>{label("logout","Sign out")}</button>
        </div>
    }
}

pub(super) fn result(s: &Value) -> String {
    match s["pending"].as_str() {
        Some("discover") => "Reading map settings…".into(),
        Some(op) => format!("In progress · {op}"),
        None => text(s, "result"),
    }
}

pub(super) fn toolbar(
    vm: LiveVm,
    route: ReadSignal<Route>,
    signed: bool,
    elevated: bool,
) -> impl IntoView {
    let hosted = Memo::new(move |_| {
        elevated
            && vm
                .status
                .with(|s| s["source"] == "host" && s["recovery_required"] != true)
    });
    view! {
        <div class="toolbar">
            <div class="server-picker"><Icon name="Server"/>
                <select aria-label="Server" disabled=move ||vm.busy.get()
                    on:change=move |ev|{
                        let id=event_target_value(&ev);
                        if id=="create-server"{
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value(&vm.instance.get_untracked());
                            vm.design(true)
                        }else{vm.select(id)}
                    }>
                    {move ||vm.unavailable().then(||view!{<option disabled selected value="">"Choose a server"</option>})}
                    {move ||vm.list.get()["servers"].as_array().into_iter().flatten().map(|s|{
                        let id=text(s,"id");
                        view!{<option value=id.clone() selected=vm.instance.get()==id>{text(s,"label")}</option>}
                    }).collect_view()}
                    {move ||vm.snapshot.with(|d|(d["worlds"]["primary"]==true).then(||view!{
                        <option value="create-server">"+ Create server"</option>
                    }))}
                </select>

                <Icon name="ChevronDown1"/>
            </div>
            {signed.then(||view!{
                <span class="status" class:running=move ||vm.status.with(|s|s["state"]=="running")>
                    {move ||vm.status.with(|s|text(s,"state"))}
                </span>
                {move ||if vm.screen.get()==Screen::Dashboard {
                    navigation(route, Some(vm.instance.get_untracked())).into_any()
                }else{
                    view!{<button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Dashboard)>
                        {move ||vm.snapshot.with(|d|label(vm,d,"dashboard","Dashboard"))}
                    </button>}.into_any()
                }}
                {move ||hosted.get().then(||controls(vm))}
            })}
        </div>
        <div class="notice" role="status">{move ||match vm.refresh.get(){
            Refresh::Retrying=>"Stale · Retrying in 5s".to_owned(),
            Refresh::Fetching=>"Refreshing…".to_owned(),
            Refresh::Idle=>vm.notice.get(),
        }}</div>
        {move ||vm.status.with(|s|(s["recovery_required"]==true).then(||view!{
            <div class="notice" role="alert">"Server unavailable. An administrator must check its files and process ownership before restarting the manager."</div>
        }))}
        {move ||vm.snapshot.with(|s|s["storage_errors"].as_array().into_iter().flatten()
            .filter_map(Value::as_str).map(|area|view!{
                <div class="notice" role="alert">{format!("Cannot list {area}. Check storage and refresh. Game controls remain available.")}</div>
            }).collect_view())}
        {move ||(hosted.get() && (vm.screen.get()!=Screen::Dashboard || route.get().page!=Page::Overview)).then(||view!{
            <div class="notice" role="status">{move ||vm.status.with(result)}</div>
        })}
    }
}

pub(super) fn footer(vm: LiveVm, data: &Value) -> impl IntoView + use<> {
    let selected = vm.language.get();
    let server = &data["server"];
    view! {
        <footer class="tools">
            <Icon name="Server1"/>
            <strong>{format!("{} · {}",text(server,"name"),text(server,"version"))}</strong>
            {server["mods"].as_object().map(|mods|view!{<span>{format!("{} {}",mods.len(),if mods.len()==1{"mod"}else{"mods"})}</span>})}
            <span>{text(data,"role")}</span>
            <small class="sample">{move ||vm.list.with(|list| match list["mode"].as_str(){
                Some("production")=>"PRODUCTION",
                Some("rehearsal")=>"REHEARSAL",
                Some("preview")=>"ISOLATED PREVIEW",
                _=>"MANAGER"
            })}</small>
            <select aria-label="Language" on:change=move |ev|vm.language.set(event_target_value(&ev))>
                {data["languages"].as_object().into_iter().flatten().map(|(code,dict)|view!{
                    <option selected=code==&selected value=code.clone()>{text(dict,"name")}</option>
                }).collect_view()}
            </select>

            <button class="action dark" aria-disabled=move ||(vm.refresh.get()!=Refresh::Idle).to_string()
                on:click=move |_|vm.refresh_now()><Icon name="ArrowsRotate"/>"Refresh"</button>
        </footer>
    }
}
