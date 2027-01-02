mod controls;
mod preview;
mod setup;
use super::*;
use crate::viewmodels::live::generator::Generator;
use web_sys::FormData;

fn server_settings(vm: LiveVm) -> impl IntoView {
    let endpoint = vm
        .snapshot
        .with_untracked(|s| text(&s["worlds"], "address"));
    let address = endpoint.rsplit_once(':').map_or("", |(ip, _)| ip);
    let next = vm
        .snapshot
        .with_untracked(|s| s["worlds"]["next_port"].as_u64().unwrap_or(34197));
    view! {
        <section class="connection">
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

fn validated(g: Generator, fields: FormData) -> Option<Value> {
    if !g.fresh.get_untracked() {
        return None;
    }
    let vm = g.vm;
    let mut data = g.input.get_untracked();
    data["name"] = fields.get("name").as_string().into();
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
        return None;
    }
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
            return None;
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
            return None;
        }
    }
    Some(data)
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

pub(super) const DLC_UNAVAILABLE: &str = "Expansion installation unavailable. You can still use the primary installation. Check the expansion folder and restart the manager to restore DLC options.";

fn content(g: Generator) -> impl IntoView {
    let vm = g.vm;
    view! {
        <div class="freeplay">
            <aside><h3>"Installed content"</h3><strong>"Mods & DLC"</strong>
                <p>"Start with the current mods or the base game, then choose individual expansions."</p>
                <button class="plate manage-pack" type="button" on:click=move |_|g.editing.set(Some("bundled"))>"Choose DLC"</button></aside>
            <section>
                <h3>"Game content"</h3>
                {move||vm.snapshot.with(|s|s["worlds"]["expansion_unavailable"]==true).then(||view!{<div class="dlc-note" role="alert">{DLC_UNAVAILABLE}</div>})}
                <label>"Mod pack"<select aria-label="Mod pack" prop:value=move ||if g.vanilla.get(){"vanilla"}else if vm.pack.with(Value::is_object){"custom"}else{"current"}
                    on:change=move |ev|{
                        let choice=event_target_value(&ev);
                        if choice=="custom" || !setup::confirm_reset(vm) {
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value(if g.vanilla.get_untracked(){"vanilla"}else if vm.pack.with_untracked(Value::is_object){"custom"}else{"current"});
                            if choice=="custom" {g.editing.set(Some("all"))}
                        }else{g.choose(choice=="vanilla",Value::Null)}
                    }>
                    <option value="current">"Current mods and settings"</option>
                    <option value="vanilla">"Vanilla (base game)"</option>
                    <option value="custom">"Custom selection"</option>
                </select></label>
                <button class="plate manage-pack" type="button" on:click=move |_|g.editing.set(Some("all"))>"Manage mods & DLC"</button>
                <p>{move || if g.vanilla.get(){"Only the base game will be enabled."}else if vm.pack.with(Value::is_object){"Custom selection with the current startup settings."}else{"Copy the current mods and startup settings to a separate server."}}</p>
                <div class="pack-list">{move || if g.vanilla.get(){vec!["base".to_string()]}else{
                    let names=|mods:&Value|mods.as_object().into_iter().flat_map(|m|m.keys().cloned()).collect::<Vec<_>>();
                    if vm.pack.with(Value::is_object){vm.pack.with(names)}else{vm.snapshot.with(|s|names(&s["server"]["mods"]))}
                }.into_iter().map(|name|view!{<div>{name}</div>}).collect_view()}</div>
            </section>
        </div>
    }
}

pub(super) fn designer(vm: LiveVm) -> impl IntoView {
    let server = vm.screen.get_untracked() == Screen::NewServer;
    let g = Generator::new(vm);
    let step = g.step;
    let elapsed = g.elapsed();
    let form = NodeRef::<leptos::html::Form>::new();
    let review = RwSignal::new(Value::Null);
    let ready = move || g.fresh.get() && vm.panel.with(|v| v["creatable"] == true);
    let check = move || {
        let el = form.get_untracked()?;
        if !el.report_validity() {
            return None;
        }
        validated(g, FormData::new_with_form(&el).ok()?)
    };
    let advance = move |_| {
        let pos = step.get_untracked();
        if pos == 0 && !form.get_untracked().is_some_and(|el| el.report_validity()) {
            return;
        }
        if pos == 3 {
            let Some(mut data) = check() else { return };
            for key in ["password", "confirm", "game_password"] {
                data.as_object_mut().unwrap().remove(key);
            }
            review.set(data);
        }
        vm.notice.set(String::new());
        step.set(pos + 1)
    };
    let submit = move |_| {
        if let Some(data) = check() {
            vm.world("create", data)
        }
    };
    let map = move || step.get() == 2 && g.scenario.with(String::is_empty);
    let titles = [
        "Start a new game",
        "Mods & DLC",
        "Map generator",
        "Server settings",
        "Review & create",
    ];
    view! {
        <form class="generator" node_ref=form method="post" autocomplete="off" on:submit=move |e|e.prevent_default()>
            <div class="gen-title"><h2>{move||if step.get()==2&&!g.scenario.with(String::is_empty){"Scenario setup"}else{titles[step.get()]}}</h2>
                <div class="ribs"></div>{server.then(||view!{<small>{move||format!("{} / 5",step.get()+1)}</small>})}
            </div>
            {server.then(||view!{<div class="wizard-track">{["Game","Mods & DLC","Map","Server","Review"].into_iter().enumerate().map(|(i,title)|view!{
                <span class:current=move||step.get()==i>{format!("{}  {title}",i+1)}</span>
            }).collect_view()}</div>})}
            {move||g.editing.get().map(|_|super::mods::manager(vm,Some(g)))}
            <fieldset hidden=move||g.editing.get().is_some() class="workspace" disabled=move||vm.creating_world.get() class:compact=move||!map()||!g.visible.get()>
                <div class="gen-editor">
                    <div hidden=move||step.get()==4><label class="world-name">{if server{"Server name"}else{"Map name"}}<input name="name" required maxlength="60" placeholder="Enter a name"/></label></div>
                    {server.then(||view!{
                        <div hidden=move||step.get()!=0>{setup::game(g)}</div>
                        <div hidden=move||step.get()!=1>{content(g)}{setup::settings(g)}</div>
                        <div hidden=move||step.get()!=2||g.scenario.with(String::is_empty)>{setup::scenario(g)}</div>
                        <fieldset disabled=move||step.get()<3 hidden=move||step.get()!=3>{server_settings(vm)}</fieldset>
                        <div hidden=move||step.get()!=4>{move||setup::summary(g,review.get())}</div>
                    })}
                    <fieldset class="gen-map" hidden=move||!map() disabled=move||!map()>
                        {setup::exchange(g)}
                        <div hidden=move||g.input.with(|v|v["exchange"].is_string())>
                            {move||if g.planet.get().is_empty()||vm.map_catalog.with(Value::is_null){
                                view!{<p>{move||if vm.busy.get(){"Reading the installed game and mods…"}else{"Map settings unavailable."}}</p>}.into_any()
                            }else{controls::editor(g).into_any()}}
                        </div>
                    </fieldset>
                </div>
                <div hidden=move||!map()||!g.visible.get()>{preview::pane(g)}</div>
            </fieldset>
            <div class="discovery" hidden=move||!g.discovering()||g.editing.get().is_some()>
                <div><strong role="status">{move||g.discovery_label()}</strong><time>{elapsed}</time></div>
                <div class="discovery-track" role="progressbar" aria-label="Preparing map settings"></div>
                {move||(step.get()==1).then_some("Next will unlock when the map settings are ready.")}
            </div>
            <fieldset hidden=move||g.editing.get().is_some() class="gen-actions" disabled=move||vm.creating_world.get()>
                <button type="button" class="plate" disabled=move||vm.busy.get() on:click=move |_|vm.show(Screen::Dashboard)>"Cancel"</button>
                {server.then(||view!{<button type="button" class="plate back" hidden=move||step.get()==0 on:click=move |_|step.update(|s|*s=s.saturating_sub(1))>"Back"</button>})}
                <div class="ribs"></div>
                <button type="button" class="plate" hidden=move||!map() on:click=move |_|g.visible.update(|v|*v = !*v)>
                    {move||if g.visible.get(){"Close preview"}else{"Show preview"}}
                </button>
                {move||if server&&step.get()!=4{
                    view!{<button type="button" class="plate next" disabled=move||match step.get(){1=>g.dirty.get()||g.discovering()||vm.busy.get()||vm.map_catalog.with(Value::is_null),2|3=>!ready(),_=>false} on:click=advance>
                        {move||match step.get(){0=>"Continue",3=>"Review",_=>"Next"}}
                    </button>}.into_any()
                }else{
                    view!{<button type="button" class="plate next" disabled=move||!ready() on:click=submit>
                        {if server{"Create server"}else{"Create map"}}
                    </button>}.into_any()
                }}
            </fieldset>
            <small class="outcome">{move||if vm.creating_world.get(){"Creating and verifying your world…"}else if server{"Creates a stopped, private server with its own owner account."}else{"Adds a save without changing the active world."}}</small>
        </form>
    }
}
