mod portal;
use super::*;
use crate::viewmodels::live::{
    generator::Generator,
    pack::{Pack, changes},
};

fn art(row: &Value) -> AnyView {
    match row["thumbnail"].as_str() {
        Some(data) => view! {<img alt="" src=format!("data:image/png;base64,{data}")/>}.into_any(),
        None => view! {<Icon name="PuzzlePiece"/>}.into_any(),
    }
}

fn title(row: &Value) -> String {
    let label = row["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| row["name"].as_str().unwrap_or_default());
    match row["name"].as_str() {
        Some("base" | "quality" | "elevated-rails") => tr(label).into(),
        _ => label.into(),
    }
}

fn entry(p: Pack, name: String) -> impl IntoView {
    let row = p.release(&name).unwrap();
    let version = text(&row, "version");
    let enabled = p.draft.with(|d| d["pack"][&name].is_string());
    let base = name == "base";
    let chosen = name.clone();
    let original_name = name.clone();
    let toggle = name.clone();
    let pin = version.clone();
    let status = if base {
        tr("Required")
    } else if enabled {
        tr("Enabled")
    } else {
        tr("Disabled")
    };
    view! {
        <div class="mod-entry" class:chosen=move ||p.focus.with(|id|id==&chosen)>
            <input type="checkbox" aria-label=localized!("Enable {name}","Включить {name}","启用 {name}") prop:checked=enabled
                disabled=move ||base||p.blocked()||(!p.primary && !p.original.with(|pins|pins["pack"][&original_name].is_string()))
                on:change=move |ev|{
                    event_target::<web_sys::HtmlInputElement>(&ev).set_checked(enabled);
                    p.focus.set(toggle.clone());
                    p.change(if enabled{"disable"}else{"enable"},&toggle,&pin)
                }/>
            <button type="button" class="mod-pick" title=name.clone() on:click=move |_|p.focus.set(name.clone())>
                {art(&row)}<b>{title(&row)}</b>
                <span class:active=enabled>{status}</span><span>{version}</span>
            </button>
        </div>
    }
}

fn details(p: Pack, name: String) -> Option<impl IntoView> {
    let row = p.release(&name)?;
    let version = text(&row, "version");
    let versions = p.items.with(|items| {
        items[&name]
            .iter()
            .map(|r| text(r, "version"))
            .collect::<Vec<_>>()
    });
    let multiple = versions.len() > 1;
    let enabled = p.draft.with(|d| d["pack"][&name].is_string());
    let id = name.clone();
    let deps = row["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let rule = d.as_str()?.trim();
            let kind = if rule.starts_with('!') {
                tr("Conflict")
            } else if rule.starts_with('+') {
                tr("Recommended")
            } else if rule.starts_with('?') || rule.starts_with("(?)") {
                tr("Optional")
            } else {
                tr("Required")
            };
            let label = rule
                .trim_start_matches("(?)")
                .trim_start_matches(['!', '?', '+', '~'])
                .trim()
                .to_owned();
            Some(view! {<li><small>{kind}</small>{label}</li>})
        })
        .collect_view();
    Some(view! {
        <aside class="mod-info">
            <h3>{move ||tr("Mod details")}</h3>
            <div class="mod-identity">{art(&row)}<div><strong>{title(&row)}</strong><small>{name}</small></div></div>
            <p>{text(&row,"description")}</p>
            <p>{text(&row,"author")}</p>
            <p>{if row["bundled"]==true{tr("Bundled with Factorio")}else{tr("Community mod")}}
                {row["factorio_version"].as_str().filter(|v|!v.is_empty()).map(|v|format!(" · Factorio {v}"))}</p>
            <label>{move ||tr("Version")}<select aria-label=move ||tr("Mod version") disabled=move ||!p.primary||!multiple||!enabled||p.blocked()
                on:change=move |e|p.change("enable",&id,&event_target_value(&e))>
                {versions.into_iter().map(|v|view!{<option value=v.clone() selected=v==version>{v.clone()}</option>}).collect_view()}
            </select></label>
            <h3>{move ||tr("Dependencies")}</h3>
            <ul>{deps}</ul>
            {row["dependencies"].as_array().is_none_or(Vec::is_empty).then(||view!{<p>{move ||tr("None listed")}</p>})}
        </aside>
    })
}

fn issue_label(value: &str) -> String {
    if let Some(version) = value.strip_prefix("install Factorio ") {
        return localized!(
            "install Factorio {version}",
            "Установите Factorio {version}",
            "请安装 Factorio {version}"
        );
    }
    if let Some(package) = value.strip_prefix("missing ") {
        return localized!(
            "missing {package}",
            "Отсутствует {package}",
            "缺少 {package}"
        );
    }
    if let Some((name, rule)) = value.split_once(" requires ") {
        return localized!(
            "{name} requires {rule}",
            "Для {name} требуется {rule}",
            "{name} 需要 {rule}"
        );
    }
    if let Some((name, other)) = value.split_once(" conflicts with ") {
        return localized!(
            "{name} conflicts with {other}",
            "{name} несовместим с {other}",
            "{name} 与 {other} 冲突"
        );
    }
    if let Some((name, version)) = value.split_once(" targets Factorio ") {
        return localized!(
            "{name} targets Factorio {version}",
            "{name} рассчитан на Factorio {version}",
            "{name} 适用于 Factorio {version}"
        );
    }
    tr(value).to_owned()
}

fn review(p: Pack) -> AnyView {
    if !p.error.get().is_empty() {
        return view! {<p class="pack-alert" role="alert">{tr(&p.error.get()).to_owned()}</p>}
            .into_any();
    }
    let draft = p.draft.get();
    let next = p.pending.get();
    if !next.is_null() {
        let diff = changes(&draft["pack"], &next["pack"]);
        return view!{<div class="pack-alert">
            <strong>{if next["review"]==true {tr("Review additional package changes")} else {tr("Review dependency changes")}}</strong>
            {diff.into_iter().map(|change|view!{<div>{change}</div>}).collect_view()}
            <button type="button" class="action" on:click=move |_|p.pending.set(Value::Null)>{move ||tr("Keep selection")}</button>
            <button type="button" class="action confirm-pack" on:click=move |_|{p.draft.set(p.pending.get_untracked());p.pending.set(Value::Null)}>{move ||tr("Apply to draft")}</button>
        </div>}.into_any();
    }
    view! {<div>{draft["issues"].as_array().into_iter().flatten().map(|issue|view!{
        <p class="pack-alert" role="alert">{issue_label(issue.as_str().unwrap_or_default())}</p>
    }).collect_view()}</div>}
    .into_any()
}

pub(super) fn manager(vm: LiveVm, editor: Option<Generator>) -> impl IntoView {
    let p = Pack::new(vm, editor.is_some_and(|g| g.vanilla.get_untracked()));
    let filter = editor
        .and_then(|g| g.editing.get_untracked())
        .unwrap_or("all");
    p.filter.set(filter.into());
    let dlc = move || p.filter.with(|s| s == "bundled");
    let confirm = move |_| {
        let pack = p.draft.with_untracked(|v| v["pack"].clone());
        if let Some(g) = editor {
            g.choose(false, pack)
        } else {
            vm.design_with(true, pack)
        }
    };
    let visible = Memo::new(move |_| p.visible());
    let targets = Memo::new(move |_| {
        visible
            .get()
            .into_iter()
            .filter(|id| id != "base")
            .collect::<Vec<_>>()
    });
    let version = vm
        .snapshot
        .with_untracked(|d| text(&d["server"], "version"));
    view! {
        <section class="pack-editor">
            <div class="heading"><h1>{move ||tr("Mod manager")}</h1><strong>{format!("Factorio {version}")}</strong></div>
            {portal::panel(vm,p)}
            <div class="pack-tools">
                <input type="search" aria-label=move ||tr("Search installed mods") placeholder=move ||tr("Search installed mods") on:input=move |ev|p.query.set(event_target_value(&ev).to_lowercase())/>
                <select aria-label=move ||tr("Filter mods") on:change=move |ev|p.filter.set(event_target_value(&ev))>
                    <option value="all" selected=filter=="all">{move ||tr("All installed")}</option><option value="bundled" selected=filter=="bundled">{move ||tr("Base & DLC")}</option>
                    <option value="community">{move ||tr("Community mods")}</option><option value="active">{move ||tr("Enabled")}</option><option value="disabled">{move ||tr("Disabled")}</option>
                </select>
                {p.primary.then(||view!{
                    { [("reset","Reset"),("enable","Enable all"),("disable","Disable all")].into_iter().map(|(op,label)|view!{
                        <button type="button" class="action" title=move ||tr("Apply to visible packages only") hidden=move ||dlc() && op!="reset"
                            disabled=move ||p.blocked()||targets.with(Vec::is_empty)
                            on:click=move |_|p.bulk(op,targets.get_untracked())>{move ||tr(label)}</button>
                    }).collect_view() }
                })}
            </div>
            {move || {
                let note = if p.draft.with(|d|d["expansion_unavailable"]==true) {
                    tr(super::worlds::DLC_UNAVAILABLE)
                } else if p.items.with(|items|items.is_empty()) {
                    return None;
                } else if !p.has_dlc() {
                    tr("No DLC available. The host can supply a matching expansion installation with --expansion when starting the dashboard.")
                } else if dlc() {
                    tr("Choose individual packages. Required dependencies will be shown for approval. Players need the expansion to join a game using its content.")
                } else {
                    return None;
                };
                Some(view!{<div class="dlc-note">{note}</div>})
            }}
            <div class="mod-grid">
                <section class="mod-catalog">
                    <h3>{move ||tr("Installed mods")}<span>{move ||if p.loading.get(){tr("Checking…").to_owned()}else{
                        localized!("{} / {} enabled","Включено {} из {}","已启用 {} / {}",p.draft.with(|d|d["pack"].as_object().map_or(0,|m|m.len())),p.items.with(|i|i.len()))
                    }}</span></h3>
                    <div class="mod-rows">
                        {move ||{
                            let mut bundled=None;
                            visible.get().into_iter().map(|name|{
                                let group=p.items.with_untracked(|m|m[&name][0]["bundled"]==true);
                                let heading=(bundled!=Some(group)).then(||{
                                    let label=if !group {
                                        tr("Community mods")
                                    }else if p.has_dlc(){
                                        tr("Base game & installed DLC")
                                    }else{
                                        tr("Base game · No DLC installed")
                                    };
                                    view!{<h4>{label}</h4>}
                                });
                                bundled=Some(group);
                                view!{ {heading}{entry(p,name)} }
                            }).collect_view()
                        }}
                        {move ||(visible.with(Vec::is_empty)&&!p.loading.get()).then(||view!{<p>{move ||tr("No matching packages")}</p>})}
                    </div>
                </section>
                {move ||{
                    let names=visible.get();
                    let selected=p.focus.get();
                    (if names.contains(&selected){Some(selected)}else{names.first().cloned()}).and_then(|n|details(p,n))
                }}
            </div>
            {move ||review(p)}
            {(editor.is_none()).then(||maintenance(vm,p))}
            <div class="pack-actions">
                <small>{move ||if editor.is_some(){tr("Review the draft for the new server.")}else if p.primary{tr("Use this draft for a new server.")}else{tr("Uncheck enabled mods to remove them from this server.")}}</small>
                {editor.map(|g|view!{<button type="button" class="action" on:click=move |_|g.editing.set(None)>{move ||tr("Cancel")}</button>})}
                {p.primary.then(||view!{<button type="button" class="action confirm-pack" disabled=move ||!p.ready()||vm.creating_world.get() on:click=confirm>
                    {move ||if editor.is_some(){tr("Confirm selection")}else{tr("Create server with these mods")}}
                </button>})}
            </div>
        </section>
    }
}

fn maintenance(vm: LiveVm, p: Pack) -> impl IntoView {
    let selected = vm.status.with_untracked(|s| text(s, "selected"));
    let stopped = move || {
        vm.status.with(|s| {
            matches!(s["state"].as_str(), Some("stopped" | "failed")) && s["pending"].is_null()
        })
    };
    let review = RwSignal::new(Value::Null);
    view! {
        <section class="panel">
            <h2>{move ||tr("Active server")}</h2>
            <p>{move ||if stopped(){tr("Review changes before starting the game.")}else{tr("Use Save & stop before applying changes.")}}</p>
            {move ||{
                let draft = p.draft.get();
                let baseline = p.original.get();
                let diff = changes(&baseline["pack"],&draft["pack"]);
                let removals = draft["pack"].as_object().is_some_and(|next|
                    baseline["pack"].as_object().is_some_and(|old|next.len()<old.len() &&
                        next.iter().all(|(id,version)|old.get(id)==Some(version))));
                let restore = baseline["can_restore"]==true;
                let fingerprint = baseline["mod_fingerprint"].as_str().unwrap_or_default().to_owned();
                let restore_key = fingerprint.clone();
                let missing = fingerprint.is_empty();
                let locked = move ||missing ||vm.busy.get() || !stopped() || p.blocked();
                view!{
                    <div class="world-actions">
                        <button class="action" disabled=move ||locked()||!p.ready()||!removals
                            on:click=move |_|review.set(json!({"mod_fingerprint":fingerprint,"pack":draft["pack"],"changes":diff}))>{move ||tr("Review removals")}</button>
                        {restore.then(||view!{<button class="action" disabled=locked
                            on:click=move |_|review.set(json!({"restore":true,"mod_fingerprint":restore_key}))>{move ||tr("Review previous mod list")}</button>})}
                    </div>
                    {(!removals).then(||view!{<small>{move ||tr("To disable mods here, uncheck enabled mods without adding or upgrading packages.")}</small>})}
                }
            }}
            {move ||{
                let plan = review.get();
                let restore = plan["restore"]==true;
                let previous = selected.clone();
                let stale = vm.status.with(|s| s["selected"]!=previous) ||
                    (!restore && p.draft.with(|d|d["pack"]!=plan["pack"]));
                plan.is_object().then(||view!{
                    <h3>{if restore{tr("Restore the previous mod list?")}else{tr("Disable these mods?")}}</h3>
                    <ul>{plan["changes"].as_array().into_iter().flatten().map(|line|view!{<li>{line.as_str().unwrap_or_default().to_owned()}</li>}).collect_view()}</ul>
                    <p>{localized!("The manager backs up {previous} first. Removing mods can delete items and buildings when you next save. Restoring the mod list alone cannot recover lost progress.","Сначала менеджер сделает копию {previous}. После отключения модов при следующем сохранении могут исчезнуть предметы и постройки. Возврата списка модов недостаточно для восстановления прогресса.","管理器会先备份 {previous}。移除模组可能导致物品和建筑在下次保存时丢失。仅恢复模组列表无法找回丢失的进度。")}</p>
                    <div class="world-actions">
                        <button class="action" disabled=move ||vm.busy.get() on:click=move |_|review.set(Value::Null)>{move ||tr("Cancel")}</button>
                        <button class="action" disabled=move ||stale||vm.busy.get()||!stopped()||p.blocked()
                            on:click=move |_|{
                                let mut request=json!({"confirm":true,"previous":previous,"mod_fingerprint":plan["mod_fingerprint"]});
                                if !restore {request["pack"]=plan["pack"].clone();}
                                vm.world(if restore{"restore-mods"}else{"disable-mods"},request)
                            }>{if restore{tr("Back up & restore mods")}else{tr("Back up & disable mods")}}</button>
                    </div>
                })
            }}
        </section>
    }
}
