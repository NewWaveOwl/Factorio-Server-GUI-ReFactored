mod map;
mod overview;
mod reports;

use crate::{
    components::{ActionButton, Brand, Icon, ServerPicker, StatusBadge},
    models::Summary,
    viewmodels::{
        DashboardVm, Phase,
        navigation::{Page, Route},
    },
};
use leptos::prelude::*;

// Figma uses the left square of each bundled sprite strip.
#[component]
fn Sprite(#[prop(into)] name: String) -> impl IntoView {
    view! { <span class="sprite" aria-hidden="true" style:background-image=format!("url(assets/{name}.png)")></span> }
}

pub mod live;
fn navigation(route: ReadSignal<Route>, server: Option<String>) -> impl IntoView {
    view! {
        <nav aria-label=move ||crate::i18n::tr("Dashboard")>
            {Page::ALL.into_iter().map(|page| {
                let icon = match page {
                    Page::Overview => "GaugeHigh",
                    Page::Map => "MapLocationDot",
                    Page::Production => "ChartColumn",
                    Page::Resources => "HardDrive",
                    Page::Research => "Lab",
                    Page::Mods => "PuzzlePiece",
                    Page::Saves => "HardDrive",
                };
                view! {
                    <a href=server.as_deref().map_or_else(||page.href().to_owned(), |id|page.server_href(id))
                        aria-current=move || route.with(|current| (current.page == page).then_some("page"))>
                        {if page == Page::Research {
                            view! { <Sprite name=icon/> }.into_any()
                        } else {
                            view! { <Icon name=icon/> }.into_any()
                        }}
                        {move ||page.label()}
                    </a>
                }
            }).collect_view()}
        </nav>
    }
}

pub fn viewer(vm: DashboardVm) -> impl IntoView {
    let route = Route::observe();
    let running = Signal::derive(move || matches!(vm.phase(), Phase::Ready(_)));
    view! {
        <header>
            <Brand/>
            <small class="sample">"SAMPLE DATA"</small>
        </header>
        <div class="toolbar">
            <ServerPicker servers=vm.servers on_select=Callback::new(move |id: String| {
                vm.select(&id);
                if route.with_untracked(|r| r.player.is_some()) {
                    let _ = window().location().set_hash(Page::Map.href());
                }
            })/>
            <StatusBadge text=Signal::derive(move || vm.phase().status()) running=running/>
            <ActionButton label="Refresh" enabled=running on_press=Callback::new(move |_| vm.refresh())/>
            {navigation(route,None)}
            <span class="viewer"><Icon name="Eye"/>"Read only"</span>
        </div>
        <main>
            {move || {
                let phase = vm.phase();
                match phase.summary() {
                    Some(data) => dashboard(data, &route.get()).into_any(),
                    None => view! { <h1>{phase.status()}</h1> }.into_any(),
                }
            }}
        </main>
    }
}

fn dashboard(data: &Summary, route: &Route) -> impl IntoView {
    let content = match route.page {
        Page::Overview => overview::overview(data).into_any(),
        Page::Map => map::page(data, route.player.as_deref()).into_any(),
        Page::Production => reports::production(data).into_any(),
        Page::Resources => view!{<div class="heading"><h1>"Resources"</h1></div><p class="empty">"Open a live dashboard to view measured stock and deposits."</p>}.into_any(),
        Page::Research => reports::research(data).into_any(),
        Page::Mods => reports::mods(data).into_any(),
        Page::Saves => reports::saves(data).into_any(),
    };
    view! {
        {content}
        <footer>
            <Icon name="Server1"/>"Factorio "{data.version}
            <span>{data.modpack}</span><span>{data.mod_count}" mods"</span>
            <small class="sample">"SAMPLE DATA"</small>
            <Icon name="Clock1"/>"Snapshot"
        </footer>
    }
}
