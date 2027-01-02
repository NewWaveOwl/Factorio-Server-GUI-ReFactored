use crate::i18n::tr;
use crate::viewmodels::live::LiveVm;
use leptos::prelude::*;
use serde_json::{Value, json};

#[component]
pub(super) fn Form(
    vm: LiveVm,
    action: &'static str,
    label: &'static str,
    children: Children,
) -> impl IntoView {
    view! {
        <form method="post" autocomplete="off" on:submit=move |ev|{
            ev.prevent_default();
            let form=event_target::<web_sys::HtmlFormElement>(&ev);
            let Ok(data)=web_sys::FormData::new_with_form(&form) else{return};
            let mut input=json!({});
            for field in ["setup_key","username","password","new_password","confirm","otp","request","code",
                "current_password","decision","role","operation","mode","adapter","range"]{
                if let Some(value)=data.get(field).as_string(){input[field]=Value::String(value)}
            }
            for field in ["identity_confirmed","confirm_sharing","confirm_http_admin","clear_viewer","two_factor"]{
                if data.has(field) || (action=="policy" && field=="two_factor"){
                    input[field]=Value::Bool(data.has(field))
                }
            }
            if action=="policy" && input["mode"]=="keep"{input.as_object_mut().unwrap().remove("mode");}
            vm.submit(action,input);
        }>
            {children()}
            <button class="action" type="submit" disabled=move ||vm.busy.get()>{move ||tr(label)}</button>
        </form>
    }
}

pub(super) fn username() -> impl IntoView {
    view! {<label>{move ||tr("Username")}<input required name="username" maxlength="128" autocomplete="username"/></label>}
}

pub(super) fn password(name: &'static str, label: &'static str) -> impl IntoView {
    view! {<label>{move ||tr(label)}<input type="password" name=name required autocomplete="current-password"/></label>}
}

pub(super) fn credentials(optional: bool) -> impl IntoView {
    view! {
        <label>{move ||tr("New password")}<input type="password" name="new_password" minlength="8" required=!optional autocomplete="new-password"/></label>
        <label>{move ||tr("Confirm password")}<input type="password" name="confirm" minlength="8" required=!optional autocomplete="new-password"/></label>
    }
}

pub(super) fn login(vm: LiveVm) -> impl IntoView {
    let selected = vm.instance.get();
    let directory = vm.list.get();
    let servers = directory["servers"].as_array();
    let server = servers.and_then(|list| list.iter().find(|s| s["id"] == selected));
    let Some(server) = server else {
        return view!{<p class="empty">{if servers.is_some(){tr("No servers available")}else{tr("Loading server list…")}}</p>}.into_any();
    };
    if server["setup"] == true {
        return view! {
            <section class="panel">
                <h2>{move ||tr("Create first owner")}</h2>
                <Form vm=vm action="setup" label="Create owner">
                    {password("setup_key","Local setup key")}{username()}{credentials(false)}
                </Form>
            </section>
        }
        .into_any();
    }
    let challenge = vm.challenge.get();
    let enroll = challenge["enroll"].as_str().map(String::from);
    let password_required = server["viewer_password"] == true;
    let challenged = enroll.is_some() || challenge["otp_required"] == true;
    let two_factor = server["two_factor"] == true || challenged;
    let temporary = challenge["change_required"] == true;
    view!{
        <section class="panel">
            <h2>{move ||tr("Manager sign in")}</h2>
            {crate::services::backend::trusted_vpn().then(||view!{
                <p class="vpn-warning">{move ||tr("Trusted VPN · HTTP. Your password and session rely on the VPN for protection. Check the server address and your VPN connection before signing in.")}</p>
            })}
            <Form vm=vm action="login" label="Sign in">
                {username()}{password("password","Password")}
                {enroll.map(|key| view!{<p>{move ||tr("Add this key to your authenticator, then sign in again with its code.")}</p><code>{key}</code>})}
                {two_factor.then(move ||view!{<label>{move ||tr("Authenticator code")}<input inputmode="numeric" name="otp" required=challenged pattern="[0-9]{6}" autocomplete="one-time-code"/></label>})}
                {temporary.then(||view!{<p>{move ||tr("Change the temporary password to continue.")}</p>{credentials(false)}})}
                {(!challenge.is_null()).then(move ||view!{<button type="button" class="action" on:click=move |_|vm.challenge.set(Value::Null)>{move ||tr("Restart sign in")}</button>})}
            </Form>
        </section>
        {(server["viewer"]==true).then(move ||view!{
            <section class="panel">
                <h2>{move ||tr("Read-only access")}</h2>
                <Form vm=vm action="view" label="Open viewer">
                    {password_required.then(||password("password","Viewer password"))}
                    <p>{move ||tr("Browse this server or request administrator access.")}</p>
                </Form>
            </section>
        })}
    }.into_any()
}

pub(super) fn request(vm: LiveVm) -> impl IntoView {
    let response = vm.panel.get();
    let code = response["code"].as_str().map(String::from);
    let status = response["status"].as_str().map(String::from);
    view! {
        <section class="panel">
            <h2>{move ||tr("Request admin access")}</h2>
            <Form vm=vm action="request" label="Send request">
                {username()}{credentials(false)}
            </Form>
        </section>
        <section class="panel">
            <h2>{move ||tr("Request status")}</h2>
            {code.map(|c|view!{<p>{move ||tr("Privately give this code to an administrator within 15 minutes. It appears only once.")}</p><code>{c}</code>})}
            {status.map(|s|view!{<p>{tr(&s).to_owned()}</p>})}
            <Form vm=vm action="track" label="Check status"><p>{move ||tr("After approval, sign out and sign in with your new account.")}</p></Form>
        </section>
    }
}
