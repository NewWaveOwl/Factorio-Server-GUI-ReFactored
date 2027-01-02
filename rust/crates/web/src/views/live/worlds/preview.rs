use super::*;

pub(super) fn pane(g: Generator) -> impl IntoView {
    let vm = g.vm;
    let zoom = RwSignal::new(false);
    let viewport = NodeRef::<leptos::html::Div>::new();
    let toggle = move |_| {
        let enlarged = !zoom.get_untracked();
        zoom.set(enlarged);
        if enlarged {
            request_animation_frame(move || {
                if let Some(el) = viewport.get_untracked() {
                    el.set_scroll_left((el.scroll_width() - el.client_width()) / 2);
                    el.set_scroll_top((el.scroll_height() - el.client_height()) / 2);
                }
            });
        }
    };
    let missing = move || vm.map_catalog.with(Value::is_null);
    let status = move || {
        if vm.busy.get() {
            if missing() {
                tr("Reading game data…")
            } else if vm.creating_world.get() {
                tr("Creating world…")
            } else {
                tr("Generating spawn preview…")
            }
        } else if missing() {
            tr("Discover map settings to continue.")
        } else if g.invalid_numbers.with(|errors| !errors.is_empty()) {
            tr("Check the highlighted map values")
        } else if g.fresh.get() {
            ""
        } else if g.auto.get() && vm.notice.with(String::is_empty) {
            tr("Waiting for changes…")
        } else {
            tr("Preview out of date")
        }
    };
    view! {
        <section class="spawn" class:collapsed=move ||!g.visible.get()>
            <div class="preview-tools">
                <strong>{move ||tr("Spawn preview")}</strong>
                <label><input type="checkbox" prop:checked=move ||g.auto.get() on:change=move |e|g.auto.set(event_target_checked(&e))/>{move ||tr("Auto-update")}</label>
                {move ||if missing(){
                    view!{<button type="button" class="plate" disabled=move ||g.discovering()||vm.busy.get() on:click=move |_|g.choose(g.vanilla.get_untracked(),vm.pack.get_untracked())>{move ||tr("Discover settings")}</button>}.into_any()
                }else{
                    view!{<button type="button" class="plate" aria-label=move ||tr("Preview map") title=move ||tr("Refresh preview") disabled=move ||vm.busy.get()||g.invalid_numbers.with(|e|!e.is_empty()) on:click=move |_|g.preview()>"⟳"</button>}.into_any()
                }}
            </div>
            <div class="spawn-view" node_ref=viewport class:zoomed=move ||zoom.get()>
                {move ||vm.panel.with(|v|v["image"].as_str().filter(|_|g.fresh.get()).map(|src|view!{
                    <button class="zoom-map" type="button" aria-label=move ||tr("Toggle map zoom") aria-pressed=move ||zoom.get().to_string()
                        on:click=toggle>
                        <img class="map-image" alt=move ||tr("Generated terrain preview") src=src.to_owned()/>
                        <i class="origin" title=move ||tr("Map origin (0, 0)")></i>
                    </button>
                }))}
            </div>
            <div class="render-state" role="status" hidden=move ||status().is_empty()>
                <span class:working=move ||vm.busy.get()>{status}</span>
            </div>
            <div class="map-caption">
                {move ||vm.panel.with(|v|if v["creatable"]==false && g.fresh.get(){tr("This planet supports preview only.")}else{tr("Map origin · 0, 0")})}
                <span>{move ||if zoom.get(){"2×"}else{"1×"}}</span>
            </div>
        </section>
    }
}
