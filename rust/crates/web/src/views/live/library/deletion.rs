use super::*;
use std::collections::BTreeMap;

const LIMIT: usize = 150;

#[derive(Clone, Copy)]
pub(super) struct Selection {
    vm: LiveVm,
    kind: RwSignal<&'static str>,
    checked: RwSignal<BTreeMap<String, String>>,
    dialog: NodeRef<leptos::html::Dialog>,
}

impl Selection {
    pub fn new(vm: LiveVm, kind: RwSignal<&'static str>) -> Self {
        Self {
            vm,
            kind,
            checked: RwSignal::new(BTreeMap::new()),
            dialog: NodeRef::new(),
        }
    }

    pub fn clear(self) {
        self.checked.update(BTreeMap::clear);
    }

    fn stop_first(self) -> bool {
        self.kind.get() == "saves"
            && !self
                .vm
                .status
                .with(|s| matches!(s["state"].as_str(), Some("stopped" | "failed")))
    }

    fn blocked(self) -> bool {
        self.vm.busy.get() || self.stop_first() || self.vm.status.with(|s| !s["pending"].is_null())
    }

    fn review(self) {
        if let Some(dialog) = self.dialog.get_untracked() {
            let _ = dialog.show_modal();
        }
    }

    pub fn checkbox(self, id: Option<String>, name: String) -> impl IntoView {
        let label = localized!("Select {name}", "Выбрать {name}", "选择 {name}");
        let locked = id.is_none();
        let key = StoredValue::new(id.unwrap_or_default());
        let checked = move || key.with_value(|k| self.checked.with(|set| set.contains_key(k)));
        view! {
            <input type="checkbox" aria-label=label prop:checked=checked
                disabled=move ||locked || self.vm.busy.get() || (!checked() && self.checked.with(|set|set.len()>=LIMIT))
                on:change=move |ev| self.checked.update(|set|{
                    if event_target_checked(&ev) && set.len()<LIMIT {
                        set.insert(key.get_value(),name.clone());
                    } else {
                        set.remove(&key.get_value());
                    }
                })/>
        }
    }

    pub fn tools(self, items: &[Entry]) -> impl IntoView + use<> {
        let candidates: Vec<_> = items
            .iter()
            .filter_map(|e| Some((e.delete_id.clone()?, e.name.clone())))
            .collect();
        let label = if candidates.len() > LIMIT {
            tr("Select first 150")
        } else {
            tr("Select all visible")
        };
        let empty = candidates.is_empty();
        view! {
            <div class="archive-tools">
                <button class="action" disabled=move ||empty || self.vm.busy.get()
                    on:click=move |_|self.checked.set(candidates.iter().take(LIMIT).cloned().collect())>{label}</button>
                <button class="action dark" disabled=move ||self.checked.with(BTreeMap::is_empty)
                    on:click=move |_|self.clear()>{move ||tr("Clear selection")}</button>
                <button class="action archive-delete" disabled=move ||self.blocked() || self.checked.with(BTreeMap::is_empty)
                    on:click=move |_| self.review()>{move ||format!("{} ({})",tr("Delete selected"),self.checked.with(BTreeMap::len))}</button>
                {move ||self.stop_first().then(||view!{<small>{tr("Save & stop before deleting saves. The active world is protected.")}</small>})}
            </div>
        }
    }

    pub fn single(self, id: String, name: String) -> impl IntoView {
        view! {
            <button class="action archive-delete" hidden=move ||!self.checked.with(BTreeMap::is_empty)
                disabled=move ||self.blocked()
                on:click=move |_|{
                    self.checked.set(BTreeMap::from([(id.clone(),name.clone())]));
                    self.review();
                }>{move ||if self.kind.get()=="saves"{tr("Delete save")}else{tr("Delete backup")}}</button>
        }
    }

    pub fn dialog(self) -> impl IntoView {
        let close = move || {
            if let Some(dialog) = self.dialog.get_untracked() {
                dialog.close()
            }
        };
        let confirm = move |_| {
            if self.blocked() {
                return;
            }
            let ids = self
                .checked
                .with_untracked(|set| set.keys().cloned().collect::<Vec<_>>());
            if ids.is_empty() {
                return;
            }
            let operation = if self.kind.get_untracked() == "saves" {
                "delete-saves"
            } else {
                "delete-backups"
            };
            self.vm
                .world(operation, json!({"confirmed":true,"ids":ids}));
            close();
            self.clear();
        };
        view! {
            <dialog node_ref=self.dialog class="archive-confirm" aria-labelledby="delete-heading">
                <h2 id="delete-heading">{move ||tr("Permanently delete these files?")}</h2>
                <strong>{move ||self.vm.snapshot.with(|s|format!("{} · {} ({})",text(&s["server"],"name"),
                    if self.kind.get()=="saves"{tr("Saves")}else{tr("Backups")},self.checked.with(BTreeMap::len)))}</strong>
                <ul>{move ||self.checked.with(|set|set.values().map(|name|view!{<li>{name.clone()}</li>}).collect_view())}</ul>
                <p>{move ||tr("These files will be removed from the server. This cannot be undone.")}</p>
                <div class="world-actions">
                    <button class="action" autofocus on:click=move |_|close()>{move ||tr("Cancel")}</button>
                    <button class="action archive-delete" disabled=move ||self.blocked()||self.checked.with(BTreeMap::is_empty)
                        on:click=confirm>{move ||tr("Delete permanently")}</button>
                </div>
            </dialog>
        }
    }
}
