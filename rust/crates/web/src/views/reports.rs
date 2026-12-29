use super::Sprite;
use crate::{components::Panel, models::Summary};
use leptos::prelude::*;

pub(super) fn production(data: &Summary) -> impl IntoView {
    let rates = data.details.production;
    let column = |title, output| {
        view! {
            <Panel title=title icon="ChartLine" caption="Packs / min">
                <ul>
                    {rates.is_empty().then(|| view! { <li>"Production data unavailable"</li> })}
                    {rates.iter().map(|rate| {
                        let value = if output { rate.produced } else { rate.consumed };
                        view! {
                            <li>
                                <Sprite name=format!("{}SciencePack",rate.pack)/>{rate.pack}
                                <code>{format!("{value:.1}/m")}</code>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </Panel>
        }
    };
    view! {
        <div class="heading"><h1>"Production statistics"</h1><span>"Last 10 min"</span></div>
        <div class="panels equal">{column("Production", true)}{column("Consumption", false)}</div>
    }
}

pub(super) fn research(data: &Summary) -> impl IntoView {
    let research = data.details.research.as_ref();
    view! {
        <div class="heading"><h1>"Research"</h1><a href="#production">"View production"</a></div>
        {match research {
            None => view! { <p class="empty">"Research data unavailable"</p> }.into_any(),
            Some(project) => view! {
                <div class="panels">
                    <Panel title="Current research" icon="Clock" caption="In progress">
                        <div class="project">
                            <Sprite name="WorkerRobotsSpeed"/>
                            <div>
                                <h3>{project.name}</h3>
                                <progress aria-label=project.name value=project.completed max=project.required></progress>
                                {format!("{} / {} units",project.completed,project.required)}
                            </div>
                        </div>
                    </Panel>
                    <Panel title="Research queue" icon="Clock" caption=format!("{} queued", project.queue.len())>
                        <ul>
                            {project.queue.iter().enumerate().map(|(i, name)| view! {
                                <li>{i+1}" · "{*name}</li>
                            }).collect_view()}
                        </ul>
                    </Panel>
                </div>
            }.into_any(),
        }}
    }
}

pub(super) fn mods(data: &Summary) -> impl IntoView {
    let mods = data.details.featured_mods;
    let pack = data.modpack;
    let version = data.version;
    view! {
        <div class="heading"><h1>"Mod manager"</h1><span>{data.mod_count}" installed"</span></div>
        <div class="panels">
            <Panel title="Installed mods" icon="ModDetails" caption=format!("Showing {} of {}",mods.len(),data.mod_count)>
                <ul>
                    {mods.is_empty().then(|| view! { <li>"No mods installed"</li> })}
                    {mods.iter().map(|item| view! {
                        <li class="mod-row">
                            <Sprite name=item.image/>{item.name}
                            <small>{item.category}</small><code>{item.version}</code>
                        </li>
                    }).collect_view()}
                </ul>
            </Panel>
            <Panel title="Mod pack" icon="ModDetails">
                <ul><li>{pack}</li><li>"Factorio"<code>{version}</code></li></ul>
            </Panel>
        </div>
    }
}

pub(super) fn saves(data: &Summary) -> impl IntoView {
    let name = data.server.name;
    let saved = data.saved;
    let size = data.save_mib;
    let details = data.details;
    view! {
        <div class="heading"><h1>"Saves & Backups"</h1></div>
        <div class="panels">
            <Panel title="Saves" icon="FileZipper1" caption=format!("Autosave every {} min",data.autosave_minutes)>
                <ul>
                    <li class="save current">{name}<small>{saved}</small><code>{size}" MiB"</code></li>
                    {details.saves.iter().map(|save| view! {
                        <li class="save">{save.name}<small>{save.age}</small><code>{save.size_mib}" MiB"</code></li>
                    }).collect_view()}
                </ul>
            </Panel>
            <Panel title="Backups" icon="ClockRotateLeft" caption=format!("{} available",details.backups.len())>
                <ul>
                    {details.backups.is_empty().then(|| view! { <li>"No backups available"</li> })}
                    {details.backups.iter().map(|name| view! { <li>{*name}</li> }).collect_view()}
                </ul>
            </Panel>
        </div>
    }
}
