use crate::{
    components::{
        Accent, ActionButton, Brand, Icon, Meter, Metric, Panel, ServerPicker, StatusBadge,
    },
    models::{Event, PlayerColor, Summary},
    viewmodels::{DashboardVm, Phase},
};
use leptos::prelude::*;

pub fn overview(vm: DashboardVm) -> impl IntoView {
    let running = Signal::derive(move || matches!(vm.phase(), Phase::Ready(_)));
    view! {
        <header>
            <Brand/>
            <small class="sample">"SAMPLE DATA"</small>
        </header>
        <div class="toolbar">
            <ServerPicker servers=vm.servers on_select=Callback::new(move |id: String| vm.select(&id))/>
            <StatusBadge text=Signal::derive(move || vm.phase().status()) running=running/>
            <ActionButton label="Refresh" enabled=running on_press=Callback::new(move |_| vm.refresh())/>
            <span class="viewer"><Icon name="Eye"/>"Read only"</span>
        </div>
        <main>
            {move || {
                let phase = vm.phase();
                match phase.summary() {
                    Some(data) => dashboard(data).into_any(),
                    None => view! { <h1>{phase.status()}</h1> }.into_any(),
                }
            }}
        </main>
    }
}

fn dashboard(data: &Summary) -> impl IntoView {
    let count = data.players.len();
    view! {
        <div class="heading">
            <h1>"Server overview"</h1>
            <span><Icon name="Clock"/>"Uptime"<code>{data.uptime}</code></span>
        </div>
        <div class="metrics">
            <Metric label="Players" icon="Users" value=count.to_string()
                unit=format!("/ {}", data.capacity) meter=Meter { value: count as f32, limit: f32::from(data.capacity), accent: Accent::Green }/>
            <Metric label="Updates per second" icon="GaugeHigh1" value=format!("{:.1}",data.ups)
                unit="/ 60" meter=Meter { value: data.ups, limit: 60., accent: Accent::Green }/>
            <Metric label="CPU load" icon="Microchip" value=data.cpu_percent.to_string()
                unit="%" meter=Meter { value: f32::from(data.cpu_percent), limit: 100., accent: Accent::Gold }/>
            <Metric label="Memory" icon="Memory" value=format!("{:.1}",data.memory_gib)
                unit=format!("/ {} GiB",data.limit_gib) meter=Meter { value: data.memory_gib, limit: f32::from(data.limit_gib), accent: Accent::Blue }/>
            <Metric label="Save size" icon="HardDrive1" value=data.save_mib.to_string()
                unit="MiB" note=format!("Saved {}",data.saved)/>
        </div>
        <div class="panels">
            {activity(data)}
            {players(data)}
        </div>
        <footer>
            <Icon name="Server1"/>"Factorio "{data.version}
            <span>{data.modpack}</span><span>{data.mod_count}" mods"</span>
            <small class="sample">"SAMPLE DATA"</small>
            <Icon name="Clock1"/>"Snapshot"
        </footer>
    }
}

fn activity(data: &Summary) -> impl IntoView {
    let entries = data
        .activity
        .iter()
        .map(|entry| {
            let (icon, text) = match entry.event {
                Event::Autosave => ("FloppyDisk", "Autosave completed".to_owned()),
                Event::Joined(name, color) => {
                    let icon = match color {
                        PlayerColor::Green => "User",
                        PlayerColor::Purple => "User1",
                        _ => player_style(color).0,
                    };
                    (icon, format!("{name} joined the game"))
                }
            };
            view! { <li><Icon name=icon/>{text}<small>{entry.age}</small></li> }
        })
        .collect_view();
    view! {
        <Panel title="Recent activity" icon="ClockRotateLeft"
            caption=format!("Autosave every {} min", data.autosave_minutes)>
            <ul>{entries}</ul>
        </Panel>
    }
}

fn player_style(color: PlayerColor) -> (&'static str, Accent) {
    match color {
        PlayerColor::Gold => ("User2", Accent::Gold),
        PlayerColor::Blue => ("User3", Accent::Blue),
        PlayerColor::Purple => ("User4", Accent::Purple),
        PlayerColor::Green => ("User5", Accent::Green),
    }
}

fn players(data: &Summary) -> impl IntoView {
    let players = data.players;
    view! {
        <Panel title="Online players" icon="Users1" caption="Time online">
            <ul>
                {players.is_empty().then(|| view! { <li>"No players online"</li> })}
                {players.iter().map(|player| {
                    let (icon, accent) = player_style(player.color);
                    view! {
                        <li class="player" data-accent=accent.token()>
                            <Icon name=icon/><b>{player.name}</b>
                            <code>{format!("X {:>3}   Y {:>3}",player.x,player.y)}</code>
                            <time>{player.online}</time>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </Panel>
    }
}
