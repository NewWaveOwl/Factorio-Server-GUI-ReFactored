use super::Icon;
use crate::models::Server;
use leptos::prelude::*;

#[component]
pub fn ServerPicker(servers: &'static [Server], on_select: Callback<String>) -> impl IntoView {
    view! {
        <label class="server-picker">
            <Icon name="Server"/>
            <select aria-label="Server" disabled=servers.is_empty()
                on:change=move |ev| on_select.run(event_target_value(&ev))>
                {servers.iter().map(|server| view! {
                    <option value=server.id>{server.name}</option>
                }).collect_view()}
            </select>
            <Icon name="ChevronDown1"/>
        </label>
    }
}

#[component]
pub fn StatusBadge(text: Signal<&'static str>, running: Signal<bool>) -> impl IntoView {
    view! {
        <span class="status" role="status" class:running=move || running.get()>
            {move || text.get()}
        </span>
    }
}

#[component]
pub fn ActionButton(
    label: &'static str,
    enabled: Signal<bool>,
    on_press: Callback<()>,
) -> impl IntoView {
    // Native disabled would drop keyboard focus. Guard every activation here
    // because aria-disabled describes state without suppressing click events.
    view! {
        <button class="action" type="button"
            aria-disabled=move || (!enabled.get()).to_string()
            on:click=move |_| {
                if enabled.get_untracked() { on_press.run(()); }
            }>
            {label}
        </button>
    }
}
