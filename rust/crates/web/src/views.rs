use crate::{
    components::{Icon, Metric},
    models::{Event, PlayerColor, Summary},
    viewmodels::{DashboardVm, Phase},
};
use leptos::prelude::*;

pub fn overview(vm: DashboardVm) -> impl IntoView {
    view! {
        <header>
            <span class="logo"><Icon name="07ServerRack"/><Icon name="ReMonitorFlat"/></span>
            "Factorio Server ReFactored"
            <span class="steel"><Icon name="RibbedSteel"/></span>
            <small class="sample">"SAMPLE DATA"</small>
        </header>
        <div class="toolbar">
            <label>
                <Icon name="Server"/>
                <select aria-label="Server" disabled=vm.servers.is_empty()
                    on:change=move |ev| vm.select(&event_target_value(&ev))>
                    {vm.servers.iter().map(|server| view! {
                        <option value=server.id>{server.name}</option>
                    }).collect_view()}
                </select>
                <Icon name="ChevronDown1"/>
            </label>
            <span role="status" class:running=move || matches!(vm.phase(), Phase::Ready(_))>
                {move || vm.phase().status()}
            </span>
            <button aria-disabled=move || (!matches!(vm.phase(), Phase::Ready(_))).to_string()
                on:click=move |_| vm.refresh()>"Refresh"</button>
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
                unit=format!("/ {}", data.capacity) fraction=count as f32 / f32::from(data.capacity)/>
            <Metric label="Updates per second" icon="GaugeHigh1" value=format!("{:.1}",data.ups)
                unit="/ 60" fraction=data.ups / 60.0/>
            <Metric label="CPU load" icon="Microchip" value=data.cpu_percent.to_string()
                unit="%" fraction=f32::from(data.cpu_percent) / 100.0/>
            <Metric label="Memory" icon="Memory" value=format!("{:.1}",data.memory_gib)
                unit=format!("/ {} GiB",data.limit_gib) fraction=data.memory_gib / f32::from(data.limit_gib)/>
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
    view! {
        <section>
            <h2><Icon name="ClockRotateLeft"/>"Recent activity"</h2>
            <ul>
                {data.activity.iter().map(|entry| {
                    let (icon, text) = match entry.event {
                        Event::Autosave => ("FloppyDisk", "Autosave completed".to_owned()),
                        Event::Joined(name, ref color) => {
                            let icon = match color {
                                PlayerColor::Green => "User",
                                PlayerColor::Purple => "User1",
                            };
                            (icon, format!("{name} joined the game"))
                        }
                    };
                    view! { <li><Icon name=icon/>{text}<small>{entry.age}</small></li> }
                }).collect_view()}
            </ul>
        </section>
    }
}

fn players(data: &Summary) -> impl IntoView {
    view! {
        <section>
            <h2><Icon name="Users1"/>"Online players"<small>"Time online"</small></h2>
            <ul>
                {data.players.is_empty().then(|| view! { <li>"No players online"</li> })}
                {data.players.iter().enumerate().map(|(index, player)| {
                    let icon = ["User2","User3","User4","User5"][index % 4];
                    view! {
                        <li class="player">
                            <Icon name=icon/><b>{player.name}</b>
                            <code>{format!("X {:>3}   Y {:>3}",player.x,player.y)}</code>
                            <time>{player.online}</time>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </section>
    }
}
