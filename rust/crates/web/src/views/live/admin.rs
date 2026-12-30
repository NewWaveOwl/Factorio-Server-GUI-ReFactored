use super::{forms::*, text};
use crate::viewmodels::live::LiveVm;
use leptos::prelude::*;
use serde_json::Value;

fn sharing(vm: LiveVm, data: &Value) -> impl IntoView + use<> {
    let policy = &data["policy"];
    let interfaces = data["interfaces"].as_array().cloned().unwrap_or_default();
    let tls = text(data, "tls");
    let options = interfaces
        .iter()
        .filter(|i| i["up"] == true && i["address"] == tls)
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
            <h2>"VPN monitor"</h2>
            <p>"Display only. Reachability is unknown until a peer connects."</p>
            <p>{move ||{let label=vm.monitor.get();if label.is_empty(){"Choose an interface in the header.".to_owned()}else{label}}}</p>
            <p>{if tls.is_empty(){"Local only. Configure HTTPS to enable sharing.".into()}else{format!("HTTPS destination {tls}")}}</p>
        </section>
        <section class="panel">
            <h2>"Server access"</h2>
            <p>{format!("Current sharing · {mode} {adapter} {range}")}</p>
            <p>{format!("Saving ends all {sessions} active sessions on this server.")}</p>
            <ul>{policy["clients"].as_array().into_iter().flatten().map(|client|view!{<li>{client.as_str().unwrap_or_default().to_owned()}</li>}).collect_view()}</ul>
            <Form vm=vm action="policy" label="Save access policy">
                <label>"Sharing"
                    <select name="mode">
                        <option value="keep">"Keep current network"</option>
                        <option value="private">"Local only"</option>
                        <option value="admins">"Administrators only"</option>
                        <option value="everyone">"Share with viewers"</option>
                    </select>
                </label>
                <label>"Sharing interface"
                    <select name="adapter">
                        {options.into_iter().map(|name|view!{<option>{name}</option>}).collect_view()}
                    </select>
                </label>
                <label>"Allowed peer range"<input name="range" placeholder="10.0.0.0/24"/></label>
                <label><input type="checkbox" name="confirm_sharing"/>"I verified this interface and peer range"</label>
                <label><input type="checkbox" name="two_factor" checked=second/>"Require authenticator for every account"</label>
                <p>{if enabled{"Viewer password enabled. Leave blank to keep it."}else{"Set an optional viewer password."}}</p>
                {credentials(true)}
                {enabled.then(||view!{<label><input type="checkbox" name="clear_viewer"/>"Remove viewer password"</label>})}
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
            <h2>{format!("Admin request · {name}")}</h2>
            {(!verified).then({
                let id=id.clone();
                move ||view!{
                    <Form vm=vm action="verify" label="Verify code">
                        <input type="hidden" name="request" value=id.clone()/>
                        <label>"Private handoff code"<input name="code" pattern="[0-9]{6}" required inputmode="numeric"/></label>
                    </Form>
                }
            })}
            <Form vm=vm action="decide" label="Submit decision">
                <input type="hidden" name="request" value=id.clone()/>
                <select name="decision" aria-label="Decision">
                    <option value="decline">"Decline"</option>
                    {verified.then(||view!{<option value="approve">"Approve admin"</option>})}
                </select>
                <label><input type="checkbox" name="identity_confirmed"/>"I confirmed the sender’s identity"</label>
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
            <h2>"Users"</h2>
            <p>{if data["two_factor"]==true{"Server 2FA enabled"}else{"Server 2FA disabled"}}</p>
            <ul>{users.iter().map(|a|view!{
                <li>{text(a,"name")}<small>{text(a,"role")}
                    {if a["banned"]==true{" · banned"}else if a["temporary"]==true{" · temporary"}else{""}}
                </small></li>
            }).collect_view()}</ul>
            <button class="action" disabled=move ||vm.busy.get() on:click=move |_|vm.submit("admin",serde_json::json!({}))>"Refresh users and requests"</button>
        </section>
        <section class="panel">
            <h2>"Manage account"</h2>
            <Form vm=vm action="member" label="Apply account change">
                {username()}
                <label>"Action"<select name="operation">
                    <option value="create">"Create with temporary password"</option>
                    <option value="role">"Change role"</option>
                    <option value="reset">"Reset temporary password"</option>
                    <option value="ban">"Ban"</option><option value="reinstate">"Reinstate"</option><option value="remove">"Remove"</option>
                </select></label>
                <label>"Role"<select name="role"><option>"viewer"</option><option>"admin"</option><option>"owner"</option></select></label>
                {credentials(true)}{password("current_password","Your password")}
            </Form>
        </section>
        {requests.iter().map(|r|review(vm,r)).collect_view()}
        {(!data["policy"].is_null()).then(||sharing(vm,&data))}
    }
}
