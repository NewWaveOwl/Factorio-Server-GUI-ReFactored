use super::*;

pub(super) fn help(admin: bool, hosted: bool) -> impl IntoView {
    view! {<div class="panels">
        <section class="panel">
            <h2>"Using the dashboard"</h2>
            <p>"Choose a server first. Switching servers signs you out of the previous server. Your permissions and language choices belong to the selected server."</p>
            <p>"The overview lists the imported saves, backups and mods. Live health comes from the manager feed. Stale means a new reading has not arrived. Check the host before restarting a game."</p>
        </section>
        <section class="panel">
            <h2>"Missing live reports"</h2>
            <p>"Map, research and production require the optional exporter and an active game. Pausing the game can expire these reports. Production rates count items or fluids per game minute."</p>
            <p>"For access problems, contact the owner with the server label and time. Keep passwords, setup keys and verification codes private."</p>
        </section>
        {admin.then(||view!{
            <section class="panel">
                <h2>"Administrator tools"</h2>
                <p>"Manage accounts and requests in Users & access. Configure VPN sharing on the host. Check Maintenance for recent actions and the running build."</p>
                {hosted.then(||view!{
                    <p>"Game controls affect the selected game. Back up saves the world and makes a separate verified copy. Wait for completion before issuing another command."</p>
                })}
                {(!hosted).then(||view!{<p>"Use the host commands for offline changes. The workshop verifies mods and versions in a disposable copy. The worlds command manages saves and backups. This preview cannot control a live game."</p>})}
            </section>
            {hosted.then(||view!{<section class="panel">
                <h2>"Game recovery"</h2>
                <p>"Use Save & stop and confirm the game has exited before stopping the manager. Keep a copy of the full host directory. Follow CUTOVER.md to test the newest world in isolation before rollback."</p>
            </section>})}
            {(!hosted).then(||view!{<section class="panel">
                <h2>"Upgrade and recovery"</h2>
                <p>"Stop the dashboard. Keep the old executable and private state together. Run the new executable with the following arguments and check sign-in before switching over."</p>
                <p><code>"dashboard upgrade STATE NEW_STATE"</code></p>
                <p>"To roll back, stop the new dashboard and restart the old executable on its original state. Keep any newer changes for review."</p>
            </section>})}
        })}
    </div>}
}

pub(super) fn screen(vm: LiveVm) -> impl IntoView {
    let file = NodeRef::<leptos::html::Input>::new();
    let password = NodeRef::<leptos::html::Input>::new();
    view! {<div class="panels">
        <section class="panel">
            <h2>"Diagnostics"</h2>
            {move ||vm.panel.with(diagnostics)}
            <button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.submit("diagnostics",json!({}))>"Refresh diagnostics"</button>
        </section>
        {move ||vm.snapshot.with(|data|recovery(&data["server"]))}
        <section class="panel">
            <h2>"Language files"<a href="/api/locales/template" download="en.json">"Download template"</a></h2>
            <p>"Save a translated copy as fr.json or pt-br.json. Set _lang_name and translate the refactored navigation labels. Missing labels use English."</p>
            <p>"Uploading replaces this server’s file for that language. Built-in languages are protected. Limit 12 files, 64 KiB each."</p>
            <form method="post" on:submit=move |ev|{
                ev.prevent_default();
                if let Some(upload)=file.get().and_then(|el|el.files()).and_then(|files|files.get(0))
                    && let Some(input)=password.get(){
                    vm.upload_language(upload,input.value());
                    input.set_value("");
                }
            }>
                <label>"Language JSON"<input node_ref=file type="file" required accept=".json"/></label>
                <label>"Your password"<input node_ref=password type="password" required autocomplete="current-password"/></label>
                <button class="action" disabled=move ||vm.busy.get() type="submit">"Upload language"</button>
            </form>
        </section>
    </div>}
}

fn recovery(server: &Value) -> AnyView {
    let selected = text(server, "selected");
    let saves = server["saves"].as_array().map_or(&[][..], Vec::as_slice);
    let backups = server["backups"].as_array().map_or(&[][..], Vec::as_slice);
    let latest = |rows: &[Value]| {
        rows.first()
            .map(|row| text(row, "name"))
            .unwrap_or_else(|| "None recorded".into())
    };
    let missing = !selected.is_empty()
        && selected != "Load Latest"
        && !saves.iter().any(|row| row["name"] == selected);
    view!{
        <section class="panel">
            <h2>"Recovery review"</h2>
            <p>"Imported snapshot · confirm current files on the host before an upgrade."</p>
            <ul>
                <li>"Selected save"<small>{if selected.is_empty(){"Unspecified".into()}else{selected}}</small></li>
                <li>"Newest save"<small>{latest(saves)}</small></li>
                <li>"Newest backup"<small>{latest(backups)}</small></li>
                <li>"Discovered prototypes"<small>{metric(server,"prototypes")}</small></li>
            </ul>
            {missing.then(||view!{<p role="alert">"The selected save is missing from this snapshot."</p>})}
            <p>{if backups.is_empty(){"No backup is listed. Ask the host operator to create a private backup and rehearse a restore."}
                else{"A listed backup still needs a restore test. Rehearse it with the same Factorio version, mods and startup settings."}}</p>
        </section>
    }.into_any()
}

fn diagnostics(data: &Value) -> AnyView {
    if !data["events"].is_array() {
        return view! {<p>"Waiting for diagnostics…"</p>}.into_any();
    }
    view!{
        <ul>
            <li>"Build"<small>{format!("{} · {}",text(data,"version"),text(data,"revision"))}</small></li>
            <li>"Platform"<small>{format!("{} · {}",text(data,"os"),text(data,"arch"))}</small></li>
            <li>"Game feed"<small>{text(data,"state")}</small></li>
            <li>"Telemetry"<small>{if data["telemetry"]==true{"Receiving"}else{"Unavailable"}}</small></li>
        </ul>
        <h2>"Recent actions"</h2>
        <p>"Newest first · HTTP result codes for this server"</p>
        <ul>{data["events"].as_array().into_iter().flatten().map(|event|view!{
            <li>{text(event,"action")}<small>{metric(event,"outcome")}</small></li>
        }).collect_view()}</ul>
    }.into_any()
}
