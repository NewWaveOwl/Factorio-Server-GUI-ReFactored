use super::*;

pub(super) fn panel(vm: LiveVm, p: Pack) -> Option<impl IntoView> {
    if !p.primary
        || !vm.list.with_untracked(|v| v["local"] == true)
        || !vm.snapshot.with_untracked(|v| v["portal_allowed"] == true)
    {
        return None;
    }
    let search = RwSignal::new(String::new());
    let selected = RwSignal::new(Value::Null);
    let login = NodeRef::<leptos::html::Input>::new();
    let token = NodeRef::<leptos::html::Input>::new();
    let lookup = move |op: &str| {
        selected.set(Value::Null);
        p.portal_request(json!({"operation":op,"name":search.get_untracked()}))
    };
    let download = move |_| {
        if let (Some(user), Some(secret)) = (login.get_untracked(), token.get_untracked()) {
            let mut data = selected.get_untracked();
            data["username"] = user.value().into();
            data["token"] = secret.value().into();
            secret.set_value("");
            selected.set(Value::Null);
            p.portal_request(data)
        }
    };
    view!{<details class="setup-card"><summary>{move ||tr("Mod Portal · Explore & updates")}</summary>
        <p>{move ||tr("Checking updates shares installed community mod names with mods.factorio.com. Downloads are staged for new servers only.")}</p>
        <div class="pack-tools"><input aria-label=move ||tr("Portal mod ID") placeholder=move ||tr("Exact mod ID or leave blank to browse") on:input=move |e|search.set(event_target_value(&e))/>
            <button type="button" class="action" disabled=move||p.blocked() on:click=move |_|lookup("explore")>{move ||tr("Explore")}</button>
            <button type="button" class="action" disabled=move||p.blocked() on:click=move |_|lookup("updates")>{move ||tr("Check updates")}</button>
        </div>
        {move||p.portal.with(|v|{
            if v["results"].as_array().is_some_and(Vec::is_empty){return view!{<p>{move ||tr("No compatible releases found.")}</p>}.into_any()}
            view!{<div class="portal-results">{tr(&text(v,"message")).to_owned()}
                {v["results"].as_array().into_iter().flatten().map(|row|{
                    let id=text(row,"name");let ver=text(row,"version");
                    let command=json!({"name":id,"version":ver,"operation":"download","trust":true});
                    view!{<div><b>{format!("{} · {id} {ver}",text(row,"title"))}</b>
                        <p>{text(row,"summary")}</p>
                        <button type="button" class="action" disabled=move||p.items.with(|items|items.get(&id).is_some_and(|rs|rs.iter().any(|r|r["version"]==ver)))
                            on:click=move |_|selected.set(command.clone())>{move ||tr("Stage release")}</button></div>}
                }).collect_view()}</div>}.into_any()
        })}
        {move||selected.with(|v|v.is_object().then(||view!{
            <p>{localized!("Trust {} {}? Mods run as code on this server. The token is used for this download only.","Доверяете {} {}? Моды выполняют код на сервере. Токен используется только для этой загрузки.","信任 {} {} 吗？模组会在此服务器上执行代码。令牌仅用于本次下载。",text(v,"name"),text(v,"version"))}</p>
            <label>{move ||tr("Factorio username")}<input node_ref=login autocomplete="off"/></label>
            <label>{move ||tr("Portal token")}<input type="password" node_ref=token autocomplete="off"/></label>
            <button type="button" class="action" on:click=download>{move ||tr("Trust & download")}</button>
            <button type="button" class="action" on:click=move |_|selected.set(Value::Null)>{move ||tr("Dismiss")}</button>
        }))}
    </details>}.into()
}
