use super::*;
use crate::{
    components::{Accent, Meter},
    viewmodels::telemetry::rows,
};

fn usage(vm: LiveVm) -> impl IntoView {
    let ([cpu, memory], peak) = vm.trend.with(|t| t.paths());
    let available = cpu.contains('L') || memory.contains('L');
    view! {
        <section class="panel usage">
            <h2><Icon name="ChartLine"/>{move ||tr("Resource usage")}
                <small class="legend"><span>{if memory.is_empty(){tr("Memory").into()}else{localized!("Memory · peak {peak:.0} MiB","Память · пик {peak:.0} МиБ","内存 · 峰值 {peak:.0} MiB")}}</span><span>{move ||tr("CPU")}</span></small>
            </h2>
            <div class="trace">
                <div class="scale"><span>"100%"</span><span>"80%"</span><span>"60%"</span><span>"40%"</span><span>"20%"</span><span>"0%"</span></div>
                <svg viewBox="0 0 600 100" preserveAspectRatio="none" aria-label=move ||tr("CPU load and memory relative to session window peak")>
                    <path d=cpu stroke="var(--gold)"/><path d=memory stroke="var(--blue)"/>
                </svg>
                {(!available).then(||view!{<p>{move ||tr("Waiting for process readings")}</p>})}
                <div class="ticks"><span>{move ||tr("10 min")}</span><span>{move ||tr("8 min")}</span><span>{move ||tr("6 min")}</span><span>{move ||tr("4 min")}</span><span>{move ||tr("2 min")}</span><span>{move ||tr("Now")}</span></div>
            </div>
        </section>
    }
}

pub(super) fn heading(vm: LiveVm) -> impl IntoView {
    view! { {move ||vm.status.with(|status|view!{
        <div class="heading"><h1>{move ||tr("Server overview")}</h1>
            {(status["source"]=="host").then(||view!{<span role="status">{super::shell::result(status)}</span>})}
            {status["age"].as_u64().map(|age|view!{<span><Icon name="Clock"/>{localized!("Updated {age}s ago","Обновлено {age} с назад","{age} 秒前更新")}</span>})}
        </div>
    })} }
}

pub(super) fn page(vm: LiveVm, data: &Value, status: &Value) -> impl IntoView + use<> {
    let server = &data["server"];
    let selected = text(server, "selected");
    let saves = rows(&server["saves"]);
    let save = saves.iter().find(|f| f["name"] == selected).or_else(|| {
        saves
            .iter()
            .max_by_key(|s| (s["modified"].as_i64(), s["modified_subsec_nanos"].as_u64()))
    });
    let mib = save
        .and_then(|s| s["bytes"].as_u64())
        .map_or_else(|| "—".into(), library::mib);
    let mut files = ["saves", "backups"]
        .into_iter()
        .flat_map(|kind| rows(&server[kind]).iter().map(move |f| (kind, f)))
        .collect::<Vec<_>>();
    files.sort_by_key(|(_, f)| {
        std::cmp::Reverse((f["modified"].as_i64(), f["modified_subsec_nanos"].as_u64()))
    });
    let cpu = status["cpu_percent"].as_f64().map(|v| Meter {
        value: v as f32,
        limit: 100.,
        accent: Accent::Gold,
    });
    let ups = status["ups"].as_f64().map(|v| Meter {
        value: v as f32,
        limit: 60.,
        accent: Accent::Green,
    });
    let players = status["players"]
        .as_u64()
        .map(|n| n.to_string())
        .or_else(|| {
            status["telemetry"]["players"]
                .as_array()
                .map(|p| p.len().to_string())
        })
        .unwrap_or_else(|| "—".into());
    view! {
        <div class="metrics">
            <Metric label={tr("Players")} icon="Users" value=players unit=""/>
            <Metric label={tr("Updates per second")} icon="GaugeHigh1" value=metric(status,"ups") unit="UPS" meter=ups/>
            <Metric label={tr("CPU load")} icon="Microchip" value=metric(status,"cpu_percent") unit="%" meter=cpu/>
            <Metric label={tr("Memory")} icon="Memory" value=metric(status,"memory_mib") unit={tr("MiB")}/>
            <Metric label={tr("Save size")} icon="HardDrive1" value=mib unit={tr("MiB")} note=save.map(|s|if s["name"]==server["selected"]{tr("Selected").to_owned()}else{tr("Latest").into()})/>
        </div>
        { (status["source"]=="host" && status["state"]=="running").then(||view!{
            <div class="monitor-line">
                {status["uptime_seconds"].as_u64().map(|s|localized!("Uptime {}h {:02}m {:02}s","Время работы {} ч {:02} мин {:02} с","运行时间 {} 小时 {:02} 分 {:02} 秒",s/3600,s/60%60,s%60))}
                <span>{status["memory_limit_mib"].as_u64().filter(|v|*v!=0).map_or(tr("No memory cap").into(),|m|localized!("Limit {m} MiB","Лимит {m} МиБ","上限 {m} MiB"))}</span>
                <span>{if status["players"].is_number(){tr("RCON online")}else{tr("Waiting for player count")}}</span>
                <span>{if status["ups"].is_number(){tr("UPS from live game ticks")}else{tr("UPS needs two fresh telemetry readings")}}</span>
                {status["cpu_percent"].is_null().then_some(tr("Waiting for process samples"))}
            </div>
        })}
        <div class="overview">
            <div class="stack">
                {usage(vm)}
                <section class="panel activity">
                    <h2><Icon name="ClockRotateLeft"/>{move ||tr("Recent activity")}<a href=Page::Saves.server_href(&text(data,"instance"))>{move ||tr("View all")}</a></h2>
                    {files.is_empty().then(||view!{<p>{move ||tr("No saves or backups in this snapshot")}</p>})}
                    <ul>{files.into_iter().take(4).map(|(kind,file)|view!{
                        <li><Icon name=if kind=="saves"{"FloppyDisk"}else{"FileZipper1"}/><span>{text(file,"name")}</span><small>{library::date(file)}</small></li>
                    }).collect_view()}</ul>
                </section>
            </div>
            <div class="stack">{telemetry::preview(status, &text(data,"instance"))}</div>
        </div>
    }
}

pub(super) fn server_details(vm: LiveVm) -> impl IntoView {
    view! {
        <details class="server-details"><summary>{move ||tr("Server details")}</summary>
            <ul>{move || vm.snapshot.with(|data|vm.status.with(|status|{
                let server=&data["server"];
                let details = [
                    (tr("Selected save"), text(server,"selected")),
                    (tr("Discovered prototypes"), metric(server, "prototypes")),
                    (tr("Sharing interface"), text(data, "network")),
                    (tr("Source"), tr(&text(status,"source")).to_owned()),
                    (tr("Reading age (seconds)"), metric(status,"age")),
                ];

                details.into_iter().map(|(k,v)|view!{<li>{k}<small>{if v.is_empty(){"—".into()}else{v}}</small></li>}).collect_view()
            }))}</ul>
        </details>
    }
}
