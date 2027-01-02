use super::{forms::*, text};
use crate::i18n::tr;
use crate::viewmodels::live::LiveVm;
use leptos::prelude::*;
use serde_json::Value;

fn share_link(label: &'static str, url: String) -> impl IntoView {
    let copy = super::connection::copy_button(
        localized!("Copy {label}", "Копировать · {label}", "复制{label}"),
        url.clone(),
    );
    view! {
        <div class="share-link">
            <input aria-label=label readonly value=url on:click=move |e|{event_target::<web_sys::HtmlInputElement>(&e).select()}/>
            {copy}
        </div>
    }
}

fn sharing(vm: LiveVm, data: &Value) -> impl IntoView + use<> {
    let policy = &data["policy"];
    let interfaces = data["interfaces"].as_array().cloned().unwrap_or_default();
    let ip = text(data, "vpn_ip");
    let viewer = text(data, "viewer_link");
    let trusted = text(data, "trusted_link");
    let has_trusted = !trusted.is_empty();
    let selecting_trusted = RwSignal::new(false);
    let admin = text(data, "admin_link");
    let has_viewer = !viewer.is_empty();
    let has_https = !admin.is_empty();
    let options = interfaces
        .iter()
        .filter(|i| i["up"] == true && i["address"] == ip)
        .map(|i| text(i, "name"))
        .collect::<Vec<_>>();
    let enabled = policy["viewer_password"] == true;
    let second = data["two_factor"] == true;
    let adapter = text(policy, "adapter");
    let range = text(policy, "range");
    let sessions = policy["active_sessions"].to_string();
    let mode = text(policy, "mode");
    view! {
        <section class="panel">
            <h2>{move ||tr("VPN monitor")}</h2>
            <p>{move ||tr("Display only. Reachability is unknown until a peer connects.")}</p>
            <p>{move ||{let label=vm.monitor.get();if label.is_empty(){tr("Choose an interface in the header.").to_owned()}else{label}}}</p>
            <p>{if ip.is_empty(){tr("Local only. Configure a VPN listener to enable sharing.").into()}else{localized!("VPN address · {ip}","Адрес VPN · {ip}","VPN 地址 · {ip}")}}</p>
            {(has_viewer && matches!(mode.as_str(),"vpn-viewer"|"trusted-vpn")).then(||share_link(tr("viewer link"),viewer))}
            {(has_trusted && mode=="trusted-vpn").then(||share_link(tr("HTTP admin link"),trusted))}
            {(has_https && mode!="private").then(||share_link(if has_trusted {tr("HTTPS admin link")}else{tr("admin link")},admin))}
            {(has_viewer && !has_https && !(has_trusted && mode=="trusted-vpn")).then(||view!{<p>{move ||tr("Admin sign-in is currently local only.")}</p>})}
        </section>
        <section class="panel">
            <h2>{move ||tr("Server access")}</h2>
            <p>{let mode=tr(&mode);localized!("Current sharing · {mode} {adapter} {range}","Общий доступ · {mode} {adapter} {range}","当前共享 · {mode} {adapter} {range}")}</p>
            <p>{localized!("Saving ends all {sessions} active sessions on this server.","При сохранении завершатся все активные сеансы на сервере ({sessions}).","保存将终止此服务器上的全部 {sessions} 个活动会话。")}</p>
            <ul>{policy["clients"].as_array().into_iter().flatten().map(|client|view!{<li>{client.as_str().unwrap_or_default().to_owned()}</li>}).collect_view()}</ul>
            <Form vm=vm action="policy" label="Save access policy">
                <label>{move ||tr("Sharing")}
                    <select name="mode" on:change=move |ev|selecting_trusted.set(event_target_value(&ev)=="trusted-vpn")>
                        <option value="keep">{move ||tr("Keep current network")}</option>
                        <option value="private">{move ||tr("Local only")}</option>
                        {has_https.then(||view!{
                            <option value="admins">{move ||tr("Administrators only")}</option>
                            <option value="everyone">{move ||tr("Share with viewers")}</option>
                        })}
                        {has_viewer.then(||view!{<option value="vpn-viewer">{move ||tr("VPN viewer · HTTP without certificates")}</option>})}
                        {has_trusted.then(||view!{<option value="trusted-vpn">{move ||tr("Trusted VPN · HTTP viewer and admin sign-in")}</option>})}
                    </select>
                </label>
                <label>{move ||tr("Sharing interface")}
                    <select name="adapter">
                        {options.into_iter().map(|name|view!{<option>{name}</option>}).collect_view()}
                    </select>
                </label>
                <label>{move ||tr("Allowed peer range")}<input name="range" placeholder="10.0.0.0/24"/></label>
                {has_viewer.then(||view!{<p>{move ||tr("HTTP shares reports and player positions with everyone in the allowed range. It has no password or HTTPS protection. Use only on a trusted VPN.")}</p>})}
                {move ||selecting_trusted.get().then(||view!{
                    <label class="vpn-warning"><input type="checkbox" name="confirm_http_admin" required/>
                        {move ||tr("I accept that HTTP admin passwords and sessions rely on the VPN alone for protection.")}
                    </label>
                })}
                <label><input type="checkbox" name="confirm_sharing"/>{move ||tr("I verified this interface and peer range")}</label>
                <label><input type="checkbox" name="two_factor" checked=second/>{move ||tr("Require authenticator for every account")}</label>
                <p>{if enabled{tr("Viewer password enabled. Leave blank to keep it.")}else{tr("Set an optional viewer password.")}}</p>
                {credentials(true)}
                {enabled.then(||view!{<label><input type="checkbox" name="clear_viewer"/>{move ||tr("Remove viewer password")}</label>})}
                {password("current_password","Your password")}
            </Form>
        </section>
    }
}

fn review(vm: LiveVm, r: &Value) -> impl IntoView + use<> {
    let id = text(r, "id");
    let verified = r["status"] == "verified";
    let name = text(r, "name");
    view! {
        <section class="panel">
            <h2>{localized!("Admin request · {name}","Запрос прав администратора · {name}","管理员权限申请 · {name}")}</h2>
            {(!verified).then({
                let id=id.clone();
                move ||view!{
                    <Form vm=vm action="verify" label="Verify code">
                        <input type="hidden" name="request" value=id.clone()/>
                        <label>{move ||tr("Private handoff code")}<input name="code" pattern="[0-9]{6}" required inputmode="numeric"/></label>
                    </Form>
                }
            })}
            <Form vm=vm action="decide" label="Submit decision">
                <input type="hidden" name="request" value=id.clone()/>
                <select name="decision" aria-label=move ||tr("Decision")>
                    <option value="decline">{move ||tr("Decline")}</option>
                    {verified.then(||view!{<option value="approve">{move ||tr("Approve admin")}</option>})}
                </select>
                <label><input type="checkbox" name="identity_confirmed"/>{move ||tr("I confirmed the sender’s identity")}</label>
                {password("current_password","Your password")}
            </Form>
        </section>
    }
}

pub(super) fn users(vm: LiveVm) -> impl IntoView {
    let data = vm.panel.get();
    let users = data["users"].as_array().cloned().unwrap_or_default();
    let requests = data["requests"].as_array().cloned().unwrap_or_default();
    view! {
        <section class="panel">
            <h2>{move ||tr("Users")}</h2>
            <p>{if data["two_factor"]==true{tr("Server 2FA enabled")}else{tr("Server 2FA disabled")}}</p>
            <ul>{users.iter().map(|a|view!{
                <li>{text(a,"name")}<small>{tr(&text(a,"role")).to_owned()}
                    {if a["banned"]==true{tr(" · banned")}else if a["temporary"]==true{tr(" · temporary")}else{""}}
                </small></li>
            }).collect_view()}</ul>
            <button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.submit("admin",serde_json::json!({}))>{move ||tr("Refresh users and requests")}</button>
        </section>
        <section class="panel">
            <h2>{move ||tr("Manage account")}</h2>
            <Form vm=vm action="member" label="Apply account change">
                {username()}
                <label>{move ||tr("Action")}<select name="operation">
                    <option value="create">{move ||tr("Create with temporary password")}</option>
                    <option value="role">{move ||tr("Change role")}</option>
                    <option value="reset">{move ||tr("Reset temporary password")}</option>
                    <option value="ban">{move ||tr("Ban")}</option><option value="reinstate">{move ||tr("Reinstate")}</option><option value="remove">{move ||tr("Remove")}</option>
                </select></label>
                <label>{move ||tr("Role")}<select name="role"><option value="viewer">{move ||tr("viewer")}</option><option value="admin">{move ||tr("admin")}</option><option value="owner">{move ||tr("owner")}</option></select></label>
                {credentials(true)}{password("current_password","Your password")}
            </Form>
        </section>
        {requests.iter().map(|r|review(vm,r)).collect_view()}
        {(!data["policy"].is_null()).then(||sharing(vm,&data))}
    }
}
