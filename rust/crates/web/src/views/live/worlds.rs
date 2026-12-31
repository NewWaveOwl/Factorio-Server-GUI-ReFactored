mod controls;
mod preview;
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

fn create(g: Generator, fields: FormData) {
    if !g.fresh.get_untracked() {
        return;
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
        return;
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
    vm.world("create", data);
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

fn freeplay(g: Generator) -> impl IntoView {
    let vm = g.vm;
    view! {
        <div class="freeplay">
            <aside><h3>"Main game"</h3><strong>"◆  Freeplay"</strong>
                <p>"Scripted scenarios require a separate setup."</p></aside>
            <section>
                <h3>"Freeplay"</h3>
                <label>"Mod pack"<select aria-label="Mod pack" prop:value=move ||if g.vanilla.get(){"vanilla"}else if vm.pack.with(Value::is_object){"custom"}else{"current"}
                    on:change=move |ev|{
                        let choice=event_target_value(&ev);
                        if choice=="custom" {
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value(if g.vanilla.get_untracked(){"vanilla"}else if vm.pack.with_untracked(Value::is_object){"custom"}else{"current"});
                            g.editing.set(true)
                        }else{g.choose(choice=="vanilla",Value::Null)}
                    }>
                    <option value="current">"Current mods and settings"</option>
                    <option value="vanilla">"Vanilla (base game)"</option>
                    <option value="custom">"Custom selection"</option>
                </select></label>
                <button class="plate manage-pack" type="button" on:click=move |_|g.editing.set(true)>"Manage mods & DLC"</button>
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
    let step = RwSignal::new(if server { 0 } else { 1 });
    let form = NodeRef::<leptos::html::Form>::new();
    let ready = move || g.fresh.get() && vm.panel.with(|v| v["creatable"] == true);
    let submit = move |_| {
        if let Some(el) = form.get_untracked()
            && el.report_validity()
            && let Ok(fields) = FormData::new_with_form(&el)
        {
            create(g, fields);
        }
    };
    view! {
        <form class="generator" node_ref=form method="post" autocomplete="off" on:submit=move |ev|ev.prevent_default()>
            <div class="gen-title"><h2>{move ||match step.get(){0=>"Start a new game",1=>"Map generator",_=>"Server settings"}}</h2>
                <div class="ribs"></div>
                {server.then(||view!{<small>{move ||format!("{} / 3",step.get()+1)}</small>})}
            </div>
            {move ||g.editing.get().then(||super::mods::manager(vm,Some(g)))}
            <fieldset hidden=move ||g.editing.get() class="workspace" disabled=move ||vm.creating_world.get() class:compact=move ||!g.visible.get()>
                <div class="gen-editor">
                    <label class="world-name">{if server{"Server name"}else{"Map name"}}<input name="name" required maxlength="60" placeholder="Enter a name"/></label>
                    {server.then(||view!{
                        <div hidden=move ||step.get()!=0>{freeplay(g)}</div>
                        <fieldset disabled=move ||step.get()!=2 hidden=move ||step.get()!=2>{server_settings(vm)}</fieldset>
                    })}
                    <div class="gen-map" hidden=move ||step.get()!=1>
                        {move ||if g.planet.get().is_empty() || vm.map_catalog.with(Value::is_null){
                            view!{<p>{move ||if vm.busy.get(){"Reading the installed game and mods…"}else{"Map settings unavailable."}}</p>}.into_any()
                        }else{controls::editor(g).into_any()}}
                    </div>
                </div>
                {preview::pane(g)}
            </fieldset>
            <fieldset hidden=move ||g.editing.get() class="gen-actions" disabled=move ||vm.creating_world.get()>
                <button type="button" class="plate" disabled=move ||vm.busy.get() on:click=move |_|vm.show(Screen::Dashboard)>"Cancel"</button>
                {server.then(||view!{<button type="button" class="plate back" hidden=move ||step.get()==0 on:click=move |_|step.update(|s|*s-=1)>"Back"</button>})}
                <div class="ribs"></div>
                <button type="button" class="plate" on:click=move |_|g.visible.update(|v|*v = !*v)>
                    {move ||if g.visible.get(){"Close preview"}else{"Show preview"}}
                </button>
                {move ||if server && step.get()!=2{
                    view!{<button type="button" class="plate next" on:click=move |_|step.update(|s|*s+=1)>
                        {move ||if step.get()==0{"Continue"}else{"Next"}}
                    </button>}.into_any()
                }else{
                    view!{<button type="button" class="plate next" disabled=move ||!ready() on:click=submit>
                        {if server{"Create server"}else{"Create map"}}
                    </button>}.into_any()
                }}
            </fieldset>
            <small class="outcome">{if server{"Creates a stopped, private server with its own owner account."}else{"Adds a save without changing the active world."}}</small>
        </form>
    }
}
