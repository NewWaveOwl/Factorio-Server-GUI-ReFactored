use super::Sprite;
use crate::{
    components::{Accent, Icon, Panel},
    models::{Player, PlayerColor, Summary},
};
use leptos::prelude::*;

pub(super) fn player_style(color: PlayerColor) -> (&'static str, Accent) {
    match color {
        PlayerColor::Gold => ("User2", Accent::Gold),
        PlayerColor::Blue => ("User3", Accent::Blue),
        PlayerColor::Purple => ("User4", Accent::Purple),
        PlayerColor::Green => ("User5", Accent::Green),
    }
}

fn locate(player: &Player) -> String {
    format!("#map/{}", player.name)
}

pub(super) fn players(data: &Summary, selected: Option<&'static str>) -> impl IntoView {
    let players = data.players;
    view! {
        <Panel title="Online players" icon="Users1" caption="Time online">
            <ul>
                {players.is_empty().then(|| view! { <li>"No players online"</li> })}
                {players.iter().map(|player| {
                    let (icon, accent) = player_style(player.color);
                    view! {
                        <li class="player" data-accent=accent.token()>
                            <a href=locate(player) aria-current=(selected==Some(player.name)).then_some("true")>
                                <Icon name=icon/><b>{player.name}</b>
                                <code>{format!("X {:>3}   Y {:>3}",player.x,player.y)}</code>
                                <time>{player.online}</time><Icon name="Crosshairs"/>
                            </a>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </Panel>
    }
}

fn terrain(data: &Summary, selected: Option<&str>, compact: bool) -> impl IntoView {
    // The design fixture spans 512 tiles. Its preview crops the same square
    // terrain around spawn, so vertical positions use the visible height.
    let height = 512. * if compact { 228. / 514. } else { 636. / 944. };
    let markers = data.players.iter().map(|player| {
        let x = 50. + 100. * f64::from(player.x) / 512.;
        let y = 50. + 100. * f64::from(player.y) / height;
        let active = selected == Some(player.name);
        view! {
            <a class="marker" href=locate(player) data-accent=player_style(player.color).1.token()
                aria-label=format!("Locate {}", player.name) aria-current=active.then_some("true")
                style:left=format!("{x}%") style:top=format!("{y}%")>
                <span>{player.name}</span>
            </a>
        }
    }).collect_view();
    view! { <div class="terrain" class:compact=compact>{markers}</div> }
}

pub(super) fn preview(data: &Summary) -> impl IntoView {
    data.details.surface.map(|surface| {
        view! {
            <section class="panel" aria-label="Map preview">
                <h2>
                    <Sprite name="Nauvis"/>{surface}
                    <a class="open-map" href="#map"><Icon name="Map"/>"Open map"</a>
                </h2>
                {terrain(data, None, true)}
            </section>
        }
    })
}

pub(super) fn page(data: &Summary, name: Option<&str>) -> impl IntoView {
    let selected = match name {
        Some(name) => data.players.iter().find(|p| p.name == name),
        None => data.players.first(),
    };
    let current = selected.map(|p| p.name);
    view! {
        <div class="heading"><h1>"Player map"</h1><span>{data.details.surface}</span></div>
        <div class="panels">
            {data.details.surface.map(|_| terrain(data, current, false))
                .map(IntoAny::into_any)
                .unwrap_or_else(|| view! { <p class="empty">"Map unavailable for this server"</p> }.into_any())}
            <div class="stack">
                {players(data, current)}
                {(name.is_some() && selected.is_none()).then(|| view! {
                    <p class="empty">"Selected player unavailable"</p>
                })}
                {selected.map(|player| view! {
                    <Panel title=player.name icon="Crosshairs2" caption="Selected">
                        <ul>
                            <li>"Position"<code>{format!("{}, {}", player.x, player.y)}</code></li>
                            <li>"Time online"<time>{player.online}</time></li>
                        </ul>
                    </Panel>
                })}
            </div>
        </div>
    }
}
