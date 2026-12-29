use super::map;
use crate::{
    components::{Accent, Icon, Meter, Metric, Panel},
    models::{Event, PlayerColor, Summary},
};
use leptos::prelude::*;

pub(super) fn overview(data: &Summary) -> impl IntoView {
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
            <div class="stack">
                {resource_history(data)}
                {activity(data)}
            </div>
            <div class="stack">
                {map::preview(data)}
                {map::players(data, None)}
            </div>
        </div>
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
                        _ => map::player_style(color).0,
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

fn resource_history(data: &Summary) -> impl IntoView {
    let available = data.details.has_resource_history;
    view! {
        <Panel title="Resource usage" icon="ChartLine" caption="Last 10 min">
            {if available {
                view! {
                    <div class="history">
                        <div class="legend"><span>"Memory"</span><span>"CPU"</span></div>
                        <div class="plot" role="img" aria-label="Sample history. Memory near 60 percent and CPU between 20 and 55 percent.">
                            <div class="scale"><span>"100%"</span><span>"80%"</span><span>"60%"</span><span>"40%"</span><span>"20%"</span><span>"0%"</span></div>
                        </div>
                        <div class="ticks"><span>"10m"</span><span>"5m"</span><span>"Now"</span></div>
                    </div>
                }.into_any()
            } else {
                view! { <p class="empty">"Resource history unavailable"</p> }.into_any()
            }}
        </Panel>
    }
}
