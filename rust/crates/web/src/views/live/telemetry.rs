use super::{Page, text};
use crate::viewmodels::telemetry::{Map, Series, rows};
use leptos::prelude::*;
use serde_json::Value;

fn title(area: &Value) -> String {
    format!("{} · {}", text(area, "surface"), text(area, "force"))
}

fn map(area: &Value, players: &Value) -> impl IntoView + use<> {
    let Map {
        land,
        water,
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
            <h2>{heading}<small>{format!("{} online",players.len())}</small></h2>
            {(!players.is_empty() || terrain).then(||view!{
                <div class="scope-map">
                    {terrain.then(||view!{<svg viewBox="0 0 17 17" aria-label="Charted terrain samples">
                        <path fill="#706e49" d=land/><path fill="#306582" d=water/>
                    </svg>})}
                    {markers}
                </div>
                <p>{if terrain {"136 × 136 tiles · sampled land and water"} else {"Position grid · terrain unavailable"}}</p>
            })}
            {players.is_empty().then(||view!{<p>"No players online"</p>})}
            <ul>{players.into_iter().enumerate().map(|(i,p)|view!{
                <li><strong>{format!("{}  {}",i+1,p.name)}</strong>
                <small>{p.coordinates}{p.position.is_none().then_some(" · outside grid")}</small></li>
            }).collect_view()}</ul>
        </section>
    }
}

fn research(r: &Value) -> impl IntoView + use<> {
    let current = text(r, "current");
    let progress = r["progress"].as_f64().unwrap_or_default() * 100.;
    let queue = rows(&r["queue"]);
    let packs = rows(&r["packs"])
        .iter()
        .map(|p| format!("{} × {}", text(p, "name"), p["amount"]))
        .collect::<Vec<_>>()
        .join("  ·  ");
    view! {
        <section class="panel telemetry">
            <h2>"Research"<small>{text(r,"force")}</small></h2>
            {if current.is_empty(){view!{<p>"No active research"</p>}.into_any()}else{
                view!{
                    <div class="study"><strong>{current}</strong><span>{format!("Level {} · {progress:.1}%",r["level"])}</span></div>
                    <progress aria-label="Research progress" max="100" value=progress></progress>
                    <p>{packs}</p>
                }.into_any()
            }}
            <h3>{format!("Research queue · {}",queue.len())}</h3>
            <ul>{queue.iter().enumerate().map(|(i,q)|view!{<li>{format!("{}   {}",i+1,q.as_str().unwrap_or_default())}</li>}).collect_view()}</ul>
        </section>
    }
}

fn production(area: &Value, ticks: &Value) -> impl IntoView + use<> {
    let flows = rows(&area["flows"]);
    let heading = title(area);
    let list=flows.iter().map(|flow|{
        let Series{values:[made,used],paths:[produced,consumed]}=Series::new(flow,ticks);
        view!{
            <li class="flow">
                <div><strong>{text(flow,"name")}</strong><p>{text(flow,"kind")}</p></div>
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

fn quantities(label: &'static str, data: &Value) -> impl IntoView + use<> {
    let entries = rows(data);
    view! {
        <h3>{label}</h3>
        {entries.is_empty().then(|| view!{<p>{if data.is_array() {"None recorded"} else {"Unavailable"}}</p>})}
        <ul>{entries.iter().map(|row| {
            let name = text(row,"name");
            let quality = row["quality"].as_str().map(|q|format!(" · {q}"));
            view!{<li><span>{name}{quality}</span><small>{row["count"].to_string()}</small></li>}
        }).collect_view()}</ul>
    }
}

fn resources(areas: &Value) -> impl IntoView + use<> {
    let mut seen = std::collections::HashSet::new();
    let panels = rows(areas).iter().map(|area| {
        let surface = text(area,"surface");
        let deposits = seen.insert(surface.clone()).then(|| {
            let measured = rows(areas).iter().find(|a| a["surface"]==surface && a["deposits"].is_array());
            view!{
                <section class="panel telemetry">
                    <h2>{surface}<small>"All forces"</small></h2>
                    {quantities("Remaining deposits",measured.map_or(&Value::Null,|a| &a["deposits"]))}
                    <p>"Resource amounts across generated terrain, including uncharted areas."</p>
                </section>
            }
        });
        view!{
            <section class="panel telemetry">
                <h2>{title(area)}<small>"Items by quality"</small></h2>
                {quantities("Logistic network stock",&area["stock"])}
                <p>"Excludes storage outside the logistic networks. Fluid stock is unavailable."</p>
            </section>
            {deposits}
        }
    }).collect_view();
    view! {<p class="resource-note">"Current quantities at the statistics tick. For rates per game minute, see "<a href="#production">"Production"</a>"."</p>{panels}}
}

pub(super) fn report(page: Page, data: &Value) -> AnyView {
    let panels = match page {
        Page::Resources => resources(&data["areas"]).into_any(),
        Page::Research => rows(&data["research"])
            .iter()
            .map(research)
            .collect_view()
            .into_any(),
        Page::Map => rows(&data["areas"])
            .iter()
            .map(|area| map(area, &data["players"]))
            .collect_view()
            .into_any(),
        _ => rows(&data["areas"])
            .iter()
            .map(|area| production(area, &data["ticks"]))
            .collect_view()
            .into_any(),
    };
    let tick = if page == Page::Map {
        &data["tick"]
    } else {
        &data["stats_tick"]
    };
    view!{
        <div class="telemetry-heading"><strong>{page.label()}</strong><small>{format!("World {} · Tick {tick}",text(data,"world"))}</small></div>
        {panels}
    }.into_any()
}
