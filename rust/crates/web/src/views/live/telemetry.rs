use super::{Page, text};
use crate::viewmodels::telemetry::{Icons, Map, Series, rows};
use leptos::prelude::*;
use serde_json::Value;

fn title(area: &Value) -> String {
    format!("{} · {}", text(area, "surface"), text(area, "force"))
}

fn map(area: &Value, players: &Value, saved: bool) -> impl IntoView + use<> {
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
        <section class="panel telemetry">
            <h2>{heading}<small>{if saved {"Saved terrain".into()} else {format!("{} online",players.len())}}</small></h2>
            {(!players.is_empty() || terrain).then(||view!{
                <div class="scope-map">
                    {terrain.then(||view!{<svg viewBox=format!("0 0 {size} {size}") aria-label="Charted terrain samples">
                        <path fill="#706e49" d=land/><path fill="#306582" d=water/>
                        <path fill="#ffca63" d=logistics/><path fill="#ef8063" d=machines/><path fill="#92f2e8" d=power/>
                    </svg>})}
                    {markers}
                </div>
                {if size == 136 {view!{<p>"136 × 136 tiles around spawn"</p>
                    <div class="map-key"><span>"Logistics"</span><span>"Machines"</span><span>"Power"</span></div>}.into_any()}
                else {view!{<p>{if terrain {"136 × 136 tiles · sampled land and water"} else {"Position grid · terrain unavailable"}}</p>}.into_any()}}
            })}
            {(saved && !terrain).then(||view!{<p>"No charted terrain in this area"</p>})}
            {(!saved && players.is_empty()).then(||view!{<p>"No players online"</p>})}
            <ul>{players.into_iter().enumerate().map(|(i,p)|view!{
                <li><strong>{format!("{}  {}",i+1,p.name)}</strong>
                <small>{p.coordinates}{p.position.is_none().then_some(" · outside grid")}</small></li>
            }).collect_view()}</ul>
        </section>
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
        .map(|p| view!{<span class="pack">{icon(icons,"item",&text(p,"name"))}{format!("{} × {}", text(p,"name"), p["amount"])}</span>})
        .collect_view();
    view! {
        <section class="panel telemetry">
            <h2>"Research"<small>{text(r,"force")}</small></h2>
            {if current.is_empty(){view!{<p>"No active research"</p>}.into_any()}else{
                view!{
                    <div class="study"><strong>{icon(icons,"technology",&current)}{current}</strong><span>{format!("Level {} · {progress:.1}%",r["level"])}</span></div>
                    <progress aria-label="Research progress" max="100" value=progress></progress>
                    <p>{packs}</p>
                }.into_any()
            }}
            <h3>{format!("Research queue · {}",queue.len())}</h3>
            <ul>{queue.iter().enumerate().map(|(i,q)|view!{<li><span>{icon(icons,"technology",q.as_str().unwrap_or_default())}{format!("{}   {}",i+1,q.as_str().unwrap_or_default())}</span></li>}).collect_view()}</ul>
        </section>
    }
}

fn totals(area: &Value, icons: &Icons<'_>) -> impl IntoView + use<> {
    let flows = rows(&area["flows"]);
    let list = flows
        .iter()
        .map(|flow| {
            let name = text(flow, "name");
            let kind = text(flow, "kind");
            view! {
                <li class="flow totals">
                    <strong>{icon(icons,&kind,&name)}{name}</strong>
                    <span class="made">{flow["made"].as_f64().map(|n| n.to_string())}</span>
                    <span class="used">{flow["used"].as_f64().map(|n| n.to_string())}</span>
                </li>
            }
        })
        .collect_view();
    view! {
        <section class="panel telemetry wide">
            <h2>{title(area)}<small>"Cumulative totals"</small></h2>
            {if flows.is_empty() {view!{<p>"No production or consumption recorded"</p>}.into_any()} else {
                view!{
                    <div class="flow totals legend"><b>"Item or fluid"</b><b class="made">"Made"</b><b class="used">"Used"</b></div>
                    <ul>{list}</ul>
                }.into_any()
            }}
        </section>
    }
}

fn production(area: &Value, ticks: &Value, icons: &Icons<'_>) -> impl IntoView + use<> {
    let flows = rows(&area["flows"]);
    let heading = title(area);
    let list=flows.iter().map(|flow|{
        let Series{values:[made,used],paths:[produced,consumed]}=Series::new(flow,ticks);
        view!{
            <li class="flow">
                <div><strong>{icon(icons,&text(flow,"kind"),&text(flow,"name"))}{text(flow,"name")}</strong><p>{text(flow,"kind")}</p></div>
                <svg viewBox="0 0 120 32" aria-label="Rate history">
                    <path d=produced stroke="var(--green)"/><path d=consumed stroke="var(--gold)"/>
                </svg>
                <span class="made">{made}</span><span class="used">{used}</span>
            </li>
        }
    }).collect_view();
    view! {
        <section class="panel telemetry wide">
            <h2>{heading}<small>"Per game minute"</small></h2>
            {if flows.is_empty(){view!{<p>"No production or consumption recorded"</p>}.into_any()}else{
                view!{
                    <div class="flow legend"><b>"Prototype"</b><b>"Trend"</b><b class="made">"Made"</b><b class="used">"Used"</b></div>
                    <ul>{list}</ul><p>"Up to 10 game minutes · — needs two comparable readings"</p>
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
    view! {
        <h3>{label}</h3>
        {entries.is_empty().then(|| view!{<p>{if data.is_array() {"None recorded"} else {"Unavailable"}}</p>})}
        <ul>{entries.iter().map(|row| {
            let name = text(row,"name");
            let quality = row["quality"].as_str().map(|q|format!(" · {q}"));
            view!{<li><span>{icon(icons,kind,&name)}{name}{quality}</span><small>{row["count"].to_string()}</small></li>}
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
                    <h2>{surface}<small>"All forces"</small></h2>
                    {quantities("Remaining deposits",measured.map_or(&Value::Null,|a| &a["deposits"]),icons,"resource")}
                    <p>"Resource amounts across generated terrain, including uncharted areas."</p>
                </section>
            }
        });
        view!{
            <section class="panel telemetry">
                <h2>{title(area)}<small>"Items by quality"</small></h2>
                {quantities("Logistic network stock",&area["stock"],icons,"item")}
                <p>"Excludes storage outside the logistic networks. Fluid stock is unavailable."</p>
            </section>
            {deposits}
        }
    }).collect_view();
    view! {<p class="resource-note">"Quantities at the statistics tick. See "<a href="#production">"Production"</a>" for items and fluids made and used."</p>{panels}}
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
            .map(|area| map(area, &data["players"], age.is_some()))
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
            0..60 => "less than a minute ago".to_owned(),
            60..3600 => format!("{} min ago", seconds / 60),
            _ => format!("{} h {} min ago", seconds / 3600, seconds / 60 % 60),
        };
        if data["refreshing"] == true {
            format!("Previous save · {elapsed} · Reading the latest save…")
        } else {
            format!("Latest save · {elapsed} · Updates after each save")
        }
    });
    view!{
        <div class="telemetry-heading"><strong>{page.label()}</strong><small>{format!("World {} · Tick {tick}",text(data,"world"))}</small></div>
        {saved.map(|message|view!{<div class="saved-note">{message}</div>})}
        {panels}
    }.into_any()
}
