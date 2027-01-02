use super::{Icon, Page, text};
use crate::i18n::tr;
use crate::viewmodels::telemetry::{Icons, Map, Series, rows};
use leptos::prelude::*;
use serde_json::Value;

fn prototype(id: &str) -> String {
    crate::i18n::game_label(id).unwrap_or(id).to_owned()
}

fn title(area: &Value) -> String {
    format!(
        "{} · {}",
        prototype(&text(area, "surface")),
        text(area, "force")
    )
}

pub(super) fn preview(status: &Value, id: &str) -> AnyView {
    let href = Page::Map.server_href(id);
    let live = &status["telemetry"];
    let saved = live["schema"] != 1;
    let report = if saved { &status["saved_report"] } else { live };
    let players = &live["players"];
    let areas = rows(&report["areas"]);
    let focus = rows(players).first().and_then(|p| {
        areas
            .iter()
            .find(|a| p["surface"] == a["surface"] && p["force"] == a["force"])
    });
    if let Some(area) = focus.or_else(|| areas.first()) {
        return map(area, players, saved, Some(href)).into_any();
    }
    view!{
        <section class="panel map-panel"><h2><Icon name="Map"/>{move ||tr("Player map")}<a class="open-map" href=href>{move ||tr("Open map")}</a></h2>
            <div class="empty-map">{move ||tr("Terrain unavailable")}</div>
        </section>
        <section class="panel"><h2><Icon name="Users1"/>{move ||tr("Online players")}</h2><p>{move ||tr("Player details unavailable")}</p></section>
    }.into_any()
}

fn map(area: &Value, players: &Value, saved: bool, link: Option<String>) -> impl IntoView + use<> {
    let preview = link.is_some();
    let Map {
        land,
        water,
        buildings: [logistics, machines, power],
        size,
        players,
    } = Map::new(area, players);
    let terrain = !land.is_empty() || !water.is_empty();
    let heading = title(area);
    let markers = players
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            p.position.as_ref().map(|pos| {
                view! {
                    <b class="pin" style=pos.clone() title=p.name.clone()>{i+1}</b>
                }
            })
        })
        .collect_view();
    view! {
        <div class="telemetry map-layout" class:preview=preview>
            <section class="panel map-panel"><h2><Icon name="Map"/>{heading}
                {saved.then(||view!{<small>{move ||tr("Saved terrain")}</small>})}
                {link.map(|href|view!{<a class="open-map" href=href>{move ||tr("Open map")}</a>})}
            </h2>
            {(!players.is_empty() || terrain).then(||view!{
                <div class="scope-map">
                    {terrain.then(||view!{<svg viewBox=format!("0 0 {size} {size}") aria-label=move ||tr("Charted terrain samples")>
                        <path fill="#706e49" d=land/><path fill="#306582" d=water/>
                        <path fill="#ffca63" d=logistics/><path fill="#ef8063" d=machines/><path fill="#92f2e8" d=power/>
                    </svg>})}
                    {markers}
                </div>
                {(!preview).then(||if size == 136 {view!{<p>{move ||tr("136 × 136 tiles around spawn")}</p>
                    <div class="map-key"><span>{move ||tr("Logistics")}</span><span>{move ||tr("Machines")}</span><span>{move ||tr("Power")}</span></div>}.into_any()}
                else {view!{<p>{if terrain {tr("136 × 136 tiles · sampled land and water")} else {tr("Position grid · terrain unavailable")}}</p>}.into_any()})}
            })}
            {(saved && !terrain).then(||view!{<p>{move ||tr("No charted terrain in this area")}</p>})}
            </section><section class="panel roster"><h2><Icon name="Users1"/>{move ||tr("Online players")}<small>{(!saved).then(||localized!("{} online","В сети · {}","在线人数 · {}",players.len()))}</small></h2>
            {saved.then(||view!{<p>{move ||tr("Player details unavailable in saved terrain")}</p>})}
            {(!saved && players.is_empty()).then(||view!{<p>{move ||tr("No players online")}</p>})}
            <ul>{players.into_iter().enumerate().map(|(i,p)|view!{
                <li><Icon name="User"/><strong>{format!("{}  {}",i+1,p.name)}</strong>
                <small>{p.coordinates}{p.position.is_none().then_some(tr(" · outside grid"))}</small></li>
            }).collect_view()}</ul>
        </section></div>
    }
}

fn icon(icons: &Icons<'_>, kind: &str, name: &str) -> AnyView {
    match icons.src(kind, name) {
        Some(url) => {
            view! {<img class="prototype" width="24" height="24" loading="lazy" alt="" src=url/>}
                .into_any()
        }
        None => view! {<span class="prototype fallback" aria-hidden="true"></span>}.into_any(),
    }
}

fn research(r: &Value, icons: &Icons<'_>) -> impl IntoView + use<> {
    let current = text(r, "current");
    let progress = r["progress"].as_f64().unwrap_or_default() * 100.;
    let queue = rows(&r["queue"]);
    let packs = rows(&r["packs"])
        .iter()
        .map(|p| view!{<span class="pack">{icon(icons,"item",&text(p,"name"))}{format!("{} × {}", prototype(&text(p,"name")), p["amount"])}</span>})
        .collect_view();
    view! {
        <section class="panel telemetry wide science">
            <h2><span class="sprite" style="background-image:url(assets/Lab.png)"></span>{move ||tr("Research")}<small>{text(r,"force")}</small></h2>
            {if current.is_empty(){view!{<p>{move ||tr("No active research")}</p>}.into_any()}else{
                view!{
                    <div class="study"><strong>{icon(icons,"technology",&current)}{prototype(&current)}</strong><span>{localized!("Level {} · {progress:.1}%","Уровень {} · {progress:.1}%","等级 {} · {progress:.1}%",r["level"])}</span></div>
                    <progress aria-label=move ||tr("Research progress") max="100" value=progress></progress>
                    <p>{packs}</p>
                }.into_any()
            }}
            <h3>{localized!("Research queue · {}","Очередь исследований · {}","研究队列 · {}",queue.len())}</h3>
            <ul>{queue.iter().enumerate().map(|(i,q)|view!{<li><span>{icon(icons,"technology",q.as_str().unwrap_or_default())}{format!("{}   {}",i+1,prototype(q.as_str().unwrap_or_default()))}</span></li>}).collect_view()}</ul>
        </section>
    }
}

fn totals(area: &Value, icons: &Icons<'_>) -> impl IntoView + use<> {
    let flows = rows(&area["flows"]);
    let peak = flows
        .iter()
        .flat_map(|f| [f["made"].as_f64(), f["used"].as_f64()])
        .flatten()
        .fold(1., f64::max);
    let list = flows
        .iter()
        .map(|flow| {
            let name = text(flow, "name");
            let kind = text(flow, "kind");
            view! {
                <li class="flow totals">
                    <strong>{icon(icons,&kind,&name)}{prototype(&name)}</strong>
                    <span class="made" style=format!("--amount:{}%",100.*flow["made"].as_f64().unwrap_or_default()/peak)>{flow["made"].as_f64().map(|n| n.to_string())}</span>
                    <span class="used" style=format!("--amount:{}%",100.*flow["used"].as_f64().unwrap_or_default()/peak)>{flow["used"].as_f64().map(|n| n.to_string())}</span>
                </li>
            }
        })
        .collect_view();
    view! {
        <section class="panel telemetry wide">
            <h2>{title(area)}<small>{move ||tr("Cumulative totals")}</small></h2>
            {if flows.is_empty() {view!{<p>{move ||tr("No production or consumption recorded")}</p>}.into_any()} else {
                view!{
                    <div class="flow totals legend"><b>{move ||tr("Item or fluid")}</b><b class="made">{move ||tr("Made")}</b><b class="used">{move ||tr("Used")}</b></div>
                    <ul>{list}</ul>
                }.into_any()
            }}
        </section>
    }
}

// Plot the busiest flows on a shared scale. The table retains every row.
fn charts(flows: &[Value], ticks: &Value) -> AnyView {
    let mut ranked: Vec<_> = flows
        .iter()
        .filter(|f| {
            rows(&f["rates"])
                .iter()
                .flat_map(rows)
                .any(Value::is_number)
        })
        .collect();
    ranked.sort_by(|a, b| Series::peak(b).total_cmp(&Series::peak(a)));
    ranked.truncate(6);
    let Some(first) = ranked.first() else {
        return ().into_any();
    };
    let peak = Series::peak(first).max(1.);
    let colors = [
        "#ff6961", "#90db73", "#54cef5", "#e3a1ff", "#ffc362", "#fff",
    ];
    let lines = ranked
        .into_iter()
        .zip(colors)
        .map(|(f, color)| (text(f, "name"), color, Series::scaled(f, ticks, peak)))
        .collect::<Vec<_>>();
    view!{
        <div class="rate-charts">
            {[tr("Production"),tr("Consumption")].into_iter().enumerate().map(|(i,label)|view!{
                <div>
                    <h3>{label}<small>{localized!("0 – {peak:.1} / min","0 – {peak:.1} / мин","0 – {peak:.1} / 分钟")}</small></h3>
                    <svg viewBox="0 0 120 32" preserveAspectRatio="none" aria-label=label>
                        {lines.iter().map(|(_,color,series)|view!{<path d=series.paths[i].clone() stroke=*color/>}).collect_view()}
                    </svg>
                </div>
            }).collect_view()}
        </div>
        <div class="chart-key">{lines.into_iter().map(|(name,color,_)|view!{<span style:color=color>{prototype(&name)}</span>}).collect_view()}</div>
    }.into_any()
}

fn production(area: &Value, ticks: &Value, icons: &Icons<'_>) -> impl IntoView + use<> {
    let flows = rows(&area["flows"]);
    let heading = title(area);
    let list=flows.iter().map(|flow|{
        let Series{values:[made,used],paths:[produced,consumed]}=Series::new(flow,ticks);
        view!{
            <li class="flow">
                <div><strong>{icon(icons,&text(flow,"kind"),&text(flow,"name"))}{prototype(&text(flow,"name"))}</strong><p>{tr(&text(flow,"kind")).to_owned()}</p></div>
                <svg viewBox="0 0 120 32" aria-label=move ||tr("Rate history")>
                    <path d=produced stroke="var(--green)"/><path d=consumed stroke="var(--gold)"/>
                </svg>
                <span class="made">{made}</span><span class="used">{used}</span>
            </li>
        }
    }).collect_view();
    view! {
        <section class="panel telemetry wide">
            <h2>{heading}<small>{move ||tr("Per game minute")}</small></h2>
            {if flows.is_empty(){view!{<p>{move ||tr("No production or consumption recorded")}</p>}.into_any()}else{
                view!{
                    {charts(flows,ticks)}<div class="flow legend"><b>{move ||tr("Prototype")}</b><b>{move ||tr("Trend")}</b><b class="made">{move ||tr("Made")}</b><b class="used">{move ||tr("Used")}</b></div>
                    <ul>{list}</ul><p>{move ||tr("Up to 10 game minutes · — needs two comparable readings")}</p>
                }.into_any()
            }}
        </section>
    }
}

fn quantities(
    label: &'static str,
    data: &Value,
    icons: &Icons<'_>,
    kind: &str,
) -> impl IntoView + use<> {
    let entries = rows(data);
    let peak = entries
        .iter()
        .filter_map(|e| e["count"].as_f64())
        .fold(1., f64::max);
    view! {
        <h3>{label}</h3>
        {entries.is_empty().then(|| view!{<p>{if data.is_array() {tr("None recorded")} else {tr("Unavailable")}}</p>})}
        <ul>{entries.iter().map(|row| {
            let name = text(row,"name");
            let quality = row["quality"].as_str().map(|q|format!(" · {}",tr(q)));
            view!{<li class="quantity" style=format!("--amount:{}%",100.*row["count"].as_f64().unwrap_or_default()/peak)><span>{icon(icons,kind,&name)}{prototype(&name)}{quality}</span><small>{row["count"].to_string()}</small></li>}
        }).collect_view()}</ul>
    }
}

fn resources(areas: &Value, icons: &Icons<'_>) -> impl IntoView + use<> {
    let mut seen = std::collections::HashSet::new();
    let panels = rows(areas).iter().map(|area| {
        let surface = text(area,"surface");
        let deposits = seen.insert(surface.clone()).then(|| {
            let measured = rows(areas).iter().find(|a| a["surface"]==surface && a["deposits"].is_array());
            view!{
                <section class="panel telemetry">
                    <h2>{surface}<small>{move ||tr("All forces")}</small></h2>
                    {quantities(tr("Remaining deposits"),measured.map_or(&Value::Null,|a| &a["deposits"]),icons,"resource")}
                    <p>{move ||tr("Resource amounts across generated terrain, including uncharted areas.")}</p>
                </section>
            }
        });
        view!{
            <section class="panel telemetry">
                <h2>{title(area)}<small>{move ||tr("Items by quality")}</small></h2>
                {quantities(tr("Logistic network stock"),&area["stock"],icons,"item")}
                <p>{move ||tr("Excludes storage outside the logistic networks. Fluid stock is unavailable.")}</p>
            </section>
            {deposits}
        }
    }).collect_view();
    view! {<p class="resource-note">{move ||tr("Quantities at the statistics tick. See ")}<a href="#production">{move ||tr("Production")}</a>{move ||tr(" for items and fluids made and used.")}</p>{panels}}
}

pub(super) fn report(page: Page, data: &Value, snapshot: &Value, age: Option<u64>) -> AnyView {
    let icons = &Icons::new(snapshot, data);
    let panels = match page {
        Page::Resources => resources(&data["areas"], icons).into_any(),
        Page::Research => rows(&data["research"])
            .iter()
            .map(|r| research(r, icons))
            .collect_view()
            .into_any(),
        Page::Map => rows(&data["areas"])
            .iter()
            .map(|area| map(area, &data["players"], age.is_some(), None))
            .collect_view()
            .into_any(),
        Page::Production if age.is_some() => rows(&data["areas"])
            .iter()
            .map(|area| totals(area, icons))
            .collect_view()
            .into_any(),
        _ => rows(&data["areas"])
            .iter()
            .map(|area| production(area, &data["ticks"], icons))
            .collect_view()
            .into_any(),
    };
    let tick = if page == Page::Map {
        &data["tick"]
    } else {
        &data["stats_tick"]
    };
    let saved = age.map(|seconds| {
        let elapsed = match seconds {
            0..60 => tr("less than a minute ago").to_owned(),
            60..3600 => localized!("{} min ago", "{} мин назад", "{} 分钟前", seconds / 60),
            _ => localized!(
                "{} h {} min ago",
                "{} ч {} мин назад",
                "{} 小时 {} 分钟前",
                seconds / 3600,
                seconds / 60 % 60
            ),
        };
        if data["refreshing"] == true {
            localized!(
                "Previous save · {elapsed} · Reading the latest save…",
                "Предыдущее сохранение · {elapsed} · Чтение последнего сохранения…",
                "上次存档 · {elapsed} · 正在读取最新存档…"
            )
        } else {
            localized!(
                "Latest save · {elapsed} · Updates after each save",
                "Последнее сохранение · {elapsed} · Обновляется после сохранения",
                "最新存档 · {elapsed} · 每次保存后更新"
            )
        }
    });
    view!{
        <div class="telemetry-heading"><h1>{if page==Page::Production{tr("Production statistics")}else{page.label()}}</h1><small>{localized!("World {} · Tick {tick}","Мир {} · Такт {tick}","世界 {} · 游戏刻 {tick}",text(data,"world"))}</small></div>
        {saved.map(|message|view!{<div class="saved-note">{message}</div>})}
        {panels}
    }.into_any()
}
