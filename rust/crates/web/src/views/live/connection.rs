use super::*;
use web_sys::{HtmlDocument, HtmlTextAreaElement, js_sys::Reflect, wasm_bindgen::JsCast};

// The Clipboard API is normally absent on an HTTP VPN origin. Try copying a
// temporary selection in the click gesture, then offer selectable text.
fn copy_selection(value: &str) -> bool {
    let doc = document();
    let Some(doc) = doc.dyn_ref::<HtmlDocument>() else {
        return false;
    };
    let Some(body) = doc.body() else { return false };
    let Some(field) = doc
        .create_element("textarea")
        .ok()
        .and_then(|e| e.dyn_into::<HtmlTextAreaElement>().ok())
    else {
        return false;
    };
    field.set_value(value);
    field.set_read_only(true);
    field.set_class_name("clipboard-buffer");
    if body.append_child(&field).is_err() {
        return false;
    }
    field.select();
    let copied = doc.exec_command("copy").unwrap_or(false);
    field.remove();
    copied
}

pub(super) fn copy_button(label: String, value: String) -> impl IntoView {
    let feedback = RwSignal::new(None::<bool>);
    let payload = value.clone();
    let copy = move |_| {
        let nav = window().navigator();
        if Reflect::get(&nav, &"clipboard".into())
            .and_then(|api| Reflect::get(&api, &"writeText".into()))
            .is_ok_and(|method| method.is_function())
        {
            let promise = nav.clipboard().write_text(&payload);
            leptos::task::spawn_local_scoped_with_cancellation(async move {
                feedback.set(Some(
                    wasm_bindgen_futures::JsFuture::from(promise).await.is_ok(),
                ));
            });
        } else {
            feedback.set(Some(copy_selection(&payload)));
        }
    };
    view! {
        <button type="button" class="action" on:click=copy>{label}</button>
        {move ||feedback.get().map(|ok|if ok {
            view!{<small role="status">{move ||tr("Copied")}</small>}.into_any()
        } else {
            view!{<label class="copy-manually">{move ||tr("Select and copy manually")}
                <textarea readonly prop:value=value.clone() on:click=move |e|{event_target::<HtmlTextAreaElement>(&e).select()}></textarea>
            </label>}.into_any()
        })}
    }
}

pub(super) fn panel(data: &Value) -> Option<impl IntoView + use<>> {
    let server = &data["server"];
    let address = server["join_address"].as_str()?.to_owned();
    let version = text(server, "version");
    let name = text(server, "name");
    let network = text(data, "network");
    let mut lines = vec![format!("{name} · Factorio {version}")];
    if !network.is_empty() {
        lines.push(localized!(
            "Network: {network}",
            "Сеть · {network}",
            "网络 · {network}"
        ));
    }
    lines.push(localized!(
        "Multiplayer → Connect to address → {address}",
        "Сетевая игра → Подключиться по адресу → {address}",
        "多人游戏 → 通过地址连接 → {address}"
    ));
    let count = server["mods"]
        .as_object()
        .map(|mods| mods.keys().filter(|n| *n != "base").count());
    if let Some(n) = count {
        lines.push(localized!(
            "Enabled mods: {n}",
            "Включено модов · {n}",
            "已启用模组 · {n}"
        ))
    }
    if let Some(viewer) = data["viewer_link"].as_str() {
        lines.push(localized!(
            "Dashboard: {viewer}",
            "Панель · {viewer}",
            "控制台 · {viewer}"
        ))
    }
    Some(view! {
        <section class="join-panel" aria-label=move ||tr("Game connection")>
            <Icon name="NetworkWired"/>
            <div><small>{move ||tr("Server address · UDP")}</small><strong>{address.clone()}</strong></div>
            <div class="join-name"><b>{name}</b><small>{if network.is_empty(){format!("Factorio {version}")}else{format!("Factorio {version} · {network}")}}</small></div>
            <div class="join-world"><small>{move ||tr("Active world")}</small><b>{text(server,"selected")}</b></div>
            <div class="copy-tools">
                {copy_button(tr("Copy IP").into(),address)}
                {copy_button(tr("Copy invitation").into(),lines.join("\n"))}
            </div>
        </section>
    })
}
