//! Archive browsing is read-only unless the host grants management access.
mod deletion;
use super::*;
use crate::viewmodels::telemetry::rows;

pub(super) fn mib(bytes: u64) -> String {
    format!("{:.2}", bytes as f64 / 1_048_576.)
}

pub(super) fn date(file: &Value) -> String {
    let Some(seconds) = file["modified"].as_f64() else {
        return "—".into();
    };
    let d = web_sys::js_sys::Date::new(&(seconds * 1000.).into());
    format!(
        "{}-{:02}-{:02}  {:02}:{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date(),
        d.get_hours(),
        d.get_minutes()
    )
}

struct Entry {
    name: String,
    description: String,
    value: String,
    detail: String,
    delete_id: Option<String>,
}

fn entries(server: &Value, kind: &str) -> Vec<Entry> {
    if kind == "mods" {
        return server["mods"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, v)| Entry {
                name: name.clone(),
                delete_id: None,
                description: tr("Enabled").into(),
                value: v.as_str().unwrap_or(tr("Unknown version")).into(),
                detail: format!("Factorio {}", text(server, "version")),
            })
            .collect();
    }
    let mut files = rows(&server[kind]).iter().collect::<Vec<_>>();
    files.sort_by_key(|f| {
        std::cmp::Reverse((f["modified"].as_i64(), f["modified_subsec_nanos"].as_u64()))
    });
    files
        .into_iter()
        .map(|f| Entry {
            name: text(f, "name"),
            delete_id: f["delete_id"].as_str().map(str::to_owned),
            description: date(f),
            value: localized!(
                "{} MiB",
                "{} МиБ",
                "{} MiB",
                mib(f["bytes"].as_u64().unwrap_or_default())
            ),
            detail: localized!(
                "{} · {} bytes",
                "{} · {} байт",
                "{} · {} 字节",
                if kind == "backups" {
                    tr("Backup").to_owned()
                } else if f["name"] == server["selected"] {
                    tr("Selected save").to_owned()
                } else {
                    localized!("Save", "Сохранение", "存档")
                },
                metric(f, "bytes")
            ),
        })
        .collect()
}

pub(super) fn page(vm: LiveVm, page: Page) -> impl IntoView {
    let fresh = RwSignal::new(false);
    let mods = page == Page::Mods;
    let kind = RwSignal::new(if mods { "mods" } else { "saves" });
    let deletion = deletion::Selection::new(vm, kind);
    let query = RwSignal::new(String::new());
    let selection = RwSignal::new(String::new());
    let icon = if mods { "PuzzlePiece" } else { "HardDrive" };
    let search = if mods {
        tr("Search enabled mods")
    } else {
        tr("Search archives")
    };
    view! {
        <div class="heading"><h1>{if mods{tr("Mod manager")}else{page.label()}}</h1>
            {move ||vm.snapshot.with(|data|(!mods && data["worlds"].is_object()).then(||view!{
                <div class="world-actions">
                    {(data["worlds"]["primary"]==true).then(||view!{<button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.design(true)>{move ||tr("+ Create server")}</button>})}
                    <button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.design(false)>{move ||tr("+ New map")}</button>
                    <button class="action" disabled=move ||vm.busy.get() on:click=move |_|fresh.set(!fresh.get_untracked())>{move ||tr("Regenerate world")}</button>
                </div>
            }))}
        </div>
        {move ||fresh.get().then(||regenerate(vm,fresh))}
        {(!mods && vm.snapshot.with_untracked(|s|s["worlds"].is_object())).then(||deletion.dialog())}
        <div class="library">
            <div class="catalog-tools">
                {(!mods).then(||view!{
                    {["saves","backups"].into_iter().map(|k|view!{
                        <button class="action" aria-pressed=move ||(k==kind.get()).to_string() on:click=move |_|{deletion.clear();selection.set(String::new());kind.set(k)}>
                            {move ||vm.snapshot.with(|d|format!("{} · {}",if k=="saves"{tr("Saves")}else{tr("Backups")},rows(&d["server"][k]).len()))}
                        </button>
                    }).collect_view()}
                })}
                <label><Icon name="MagnifyingGlass"/><input type="search" aria-label=search placeholder=search on:input=move |ev|{deletion.clear();query.set(event_target_value(&ev).to_lowercase())}/></label>
            </div>
            {move ||vm.snapshot.with(|data|{
                let server=&data["server"];
                let mut items=entries(server,kind.get());
                let total=items.len();
                query.with(|q|items.retain(|e|e.name.to_lowercase().contains(q)));
                let manage=!mods && data["worlds"].is_object();
                let name=selection.get();
                let selected=items.iter().find(|e|e.name==name)
                    .or_else(||items.iter().find(|e|kind.get()=="saves" && data["worlds"].is_object() && server["selected"]==e.name))
                    .or_else(||items.first());
                let current=selected.map(|e|e.name.clone());
                let info=selected.map(|e|view!{
                    <section class="panel inspector">
                        <h2><Icon name=icon/>{if mods{tr("Mod details")}else{tr("Archive details")}}</h2>
                        <h3>{e.name.clone()}</h3>
                        <p>{e.detail.clone()}</p>
                        <p>{e.description.clone()}</p>
                        <strong>{e.value.clone()}</strong>
                        {(kind.get()=="saves" && data["worlds"]["choices"].as_array().is_some_and(|a|a.iter().any(|v|v==&e.name))).then(||{
                            let name=e.name.clone();
                            if server["selected"]==name{
                                view!{<p class="current-world">{move ||tr("Active world")}</p>}.into_any()
                            }else{
                                view!{<button class="action choose" disabled=move ||vm.busy.get() on:click=move |_|{
                                    vm.show(Screen::SwitchWorld);
                                    vm.panel.set(json!({"name":name}));
                                }>{move ||tr("Switch world")}</button>}.into_any()
                            }
                        })}
                        {e.delete_id.as_ref().filter(|_|manage).map(|id|deletion.single(id.clone(),e.name.clone()))}
                    </section>
                });
                let empty=if total>0{tr("No matches")}else if mods && !server["mods"].is_object(){tr("Mod information unavailable")}else if mods{tr("No enabled mods")}else{tr("No archives in this category")};
                view!{
                    <section class="panel catalog">
                        <h2>{if mods{tr("Enabled mods")}else{tr("Archives")}}<small>{format!("{} / {total}",items.len())}</small></h2>
                        {manage.then(||deletion.tools(&items))}
                        {items.is_empty().then(||view!{<p>{empty}</p>})}
                        <ul>{items.into_iter().map(|e|{
                            let chosen=Some(&e.name)==current.as_ref();
                            let name=e.name.clone();
                            view!{<li class:marked-row=manage>
                                {manage.then(||deletion.checkbox(e.delete_id,e.name.clone()))}
                                <button aria-pressed=chosen.to_string() on:click=move |_|selection.set(name.clone())>
                                <Icon name=icon/><b>{e.name}</b><span>{e.description}</span><span>{e.value}</span>
                            </button></li>}
                        }).collect_view()}</ul>
                    </section>
                    {info}
                }
            })}
        </div>
    }
}

fn regenerate(vm: LiveVm, open: RwSignal<bool>) -> impl IntoView {
    let source = vm.status.with_untracked(|s| text(s, "selected"));
    let name = RwSignal::new(String::new());
    let same = RwSignal::new(false);
    let expected = source.clone();
    let unavailable = move || {
        vm.busy.get()
            || vm.status.with(|s| {
                s["selected"] != expected
                    || !s["pending"].is_null()
                    || !matches!(s["state"].as_str(), Some("running" | "stopped"))
            })
    };
    view! {
        <section class="panel">
            <h2>{move ||tr("Fresh world from the active save")}</h2>
            <p>{localized!("Keep the map settings from {source} and the server's enabled mods. Buildings and player progress start over. The new save is separate.","Сохранятся настройки карты из {source} и включённые моды. Постройки и прогресс игроков будут сброшены в новом отдельном сохранении.","沿用 {source} 的地图设置和服务器已启用的模组。建筑和玩家进度将从头开始，新世界会另存为独立存档。")}</p>
            <div class="world-actions">
                <label>{move ||tr("New world name")}<input maxlength="60" required placeholder=move ||tr("New frontier")
                    on:input=move |e| name.set(event_target_value(&e)) /></label>
                <label>{move ||tr("Map seed")}<select on:change=move |e|same.set(event_target_value(&e)=="same")>
                    <option value="new">{move ||tr("New random seed")}</option>
                    <option value="same">{move ||tr("Keep current seed")}</option>
                </select></label>
                <button class="action" disabled=move ||vm.busy.get() on:click=move |_|open.set(false)>{move ||tr("Cancel")}</button>
                <button class="action" disabled=move ||unavailable()||name.with(|n|n.trim().is_empty())
                    on:click=move |_|vm.world("regenerate",json!({"previous":source,"name":name.get_untracked().trim(),
                        "seed_mode":if same.get_untracked(){"same"}else{"new"}}))>{move ||tr("Create fresh world")}</button>
            </div>
            <p>{move ||tr("Use letters, numbers, spaces, hyphens or underscores. Save & stop before switching to the new world.")}</p>
        </section>
    }
}
