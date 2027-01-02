use super::*;
mod slider;
use slider::bar;

fn title(name: &str) -> String {
    let mut label = name.replace(['-', '_'], " ");
    if let Some(first) = label.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    crate::i18n::game_label(name).unwrap_or(&label).to_owned()
}

fn number(g: Generator, key: &'static str, label: &'static str, max: u32) -> impl IntoView {
    view! {
        <label>{label}
            <input type="number" min="0" max=max required
                prop:value=move ||g.input.with(|v|v["draft"]["settings"][key].as_u64().map(|n|n.to_string()).unwrap_or_default())
                on:input=move |e|g.setting(key,event_target_value(&e).parse::<u32>().ok().filter(|n|*n<=max).into())/>
        </label>
    }
}

fn row(g: Generator, name: &str, rich: bool, defaults: &Value) -> impl IntoView + use<> {
    let tint = g.vm.map_catalog.with_untracked(|c| {
        let rgb = c["colors"][name].as_array()?;
        Some(format!(
            "color:rgb({},{},{})",
            rgb.first()?.as_u64()?,
            rgb.get(1)?.as_u64()?,
            rgb.get(2)?.as_u64()?
        ))
    });
    let key = StoredValue::new(name.to_owned());
    let base = StoredValue::new(defaults.clone());
    let read = move |field: &str| {
        g.input.with(|v| {
            key.with_value(|name| {
                v["draft"]["settings"]["autoplace_controls"][name][field]
                    .as_f64()
                    .or_else(|| base.with_value(|d| d[field].as_f64()))
                    .unwrap_or(1.)
            })
        })
    };
    let edit = move |field: &str, n: f64| {
        g.input.update(|v| {
            key.with_value(|name| {
                v["draft"]["settings"]["autoplace_controls"][name][field] = n.into();
            })
        });
    };
    let display = title(name);
    let slider = move |field: &'static str| {
        bar(
            g,
            "autoplace",
            format!("{name} {field}"),
            (0., 6.),
            "any",
            move || read(field),
            move |n| edit(field, n),
        )
    };
    view! {
        <div class="gen-row">
            <label><input type="checkbox" aria-label=localized!("Enable {name}","Включить {display}","启用 {display}") prop:checked=move ||{read("size")>0.}
                on:change=move |e|{
                    key.with_value(|name|g.invalid_numbers.update(|errors|{errors.remove(&format!("autoplace/{name} size"));}));
                    edit("size",if event_target_checked(&e){1.}else{0.})
                }/>{tint.map(|style|view!{<i class="ore" aria-hidden="true" style=style></i>})}{title(name)}</label>
            {slider("frequency")}{slider("size")}
            {rich.then(||slider("richness"))}
        </div>
    }
}

fn rows(
    g: Generator,
    tab: RwSignal<usize>,
    catalog: &Value,
    planet: &str,
    preset: &str,
) -> impl IntoView + use<> {
    let controls = &catalog["planets"][planet];
    let basic = &catalog["presets"][preset]["basic"]["autoplace_controls"];
    (0..3).map(|i|{
        let mut entries:Vec<_>=controls.as_object().into_iter().flatten().filter(|(name,rich)|{
            let section=match catalog["categories"][name].as_str(){
                Some("resource")=>0,Some("enemy")=>2,None if **rich==true=>0,_=>1
            };
            section==i
        }).collect();
        entries.sort_by_key(|(name,_)|catalog["order"][name].as_str().unwrap_or_default());
        let richness=entries.iter().any(|(_,rich)|**rich==true);
        let empty=entries.is_empty();
        view!{
            <section class="gen-grid" hidden=move ||tab.get()!=i class:third=richness>
                {if empty {view!{<p>{move ||tr("No adjustable controls in this category on this planet.")}</p>}.into_any()}else{
                    view!{
                        <div class="gen-row gen-head"><span></span><span>{move ||tr("Frequency")}</span><span>{move ||tr("Size")}</span>{richness.then_some(view!{<span>{move ||tr("Richness")}</span>})}</div>
                        {entries.into_iter().map(|(name,rich)|row(g,name,rich==true,&basic[name])).collect_view()}
                    }.into_any()
                }}
            </section>
        }
    }).collect_view()
}

fn rules(
    g: Generator,
    spec: &Value,
    group: &'static str,
    label: &str,
) -> Option<impl IntoView + use<>> {
    let fields = spec[group].as_object()?;
    let enabled = fields.get("enabled").and_then(Value::as_bool);
    let on = move || {
        g.input.with(|v| {
            v["rules"][group]["enabled"]
                .as_bool()
                .or(enabled)
                .unwrap_or(true)
        })
    };
    let set = move |key: &str, value: Value| g.input.update(|v| v["rules"][group][key] = value);
    let items=fields.iter().filter_map(|(name,d)|{
        let default=d["value"].as_f64()?;
        let key=StoredValue::new(name.clone());
        let read=move ||key.with_value(|k|g.input.with(|v|v["rules"][group][k].as_f64().unwrap_or(default)));
        let write=move |n:f64|key.with_value(|k|set(k,n.into()));
        let id=if d["scale"]==100.{format!("{name} (%)")}else{name.clone()};
        Some(view!{<div class="rule"><span>{slider::display_name(group,&id)}</span>{bar(g,group,id,(d["min"].as_f64()?,d["max"].as_f64()?),"1",read,write)}</div>})
    }).collect_view();
    Some(view! {
        <div class="rule-set">
            <label class="rule-title">{enabled.map(|_|view!{<input type="checkbox" prop:checked=on on:change=move |ev|{
                let prefix = format!("{group}/");
                g.invalid_numbers.update(|errors|errors.retain(|k,_|!k.starts_with(&prefix)));
                set("enabled",event_target_checked(&ev).into())
            }/>})}{label.to_owned()}</label>
            <fieldset disabled=move ||!on()>{items}</fieldset>
        </div>
    })
}

fn sections(g: Generator, tab: RwSignal<usize>) -> impl IntoView {
    let vm = g.vm;
    move || {
        vm.map_catalog.with(|catalog|{
        let planet=g.planet.get();
        let preset=g.preset.get();
        let spec=if preset.is_empty(){&catalog["rules"]}else{&catalog["presets"][&preset]["rules"]};
        let area=move ||g.input.with(|v|v["draft"]["settings"]["starting_area"].as_f64().unwrap_or(1.));
        view!{
            {rows(g,tab,catalog,&planet,&preset)}
            <div hidden=move ||tab.get()!=2>
                <div class="rule-set">
                    <label><input type="checkbox" prop:checked=move ||g.input.with(|v|v["draft"]["settings"]["peaceful_mode"]==true)
                        on:change=move |ev|g.setting("peaceful_mode",event_target_checked(&ev).into())/>{move ||tr("Peaceful mode")}</label>
                    <div class="rule"><span>{move ||tr("Starting area")}</span>{bar(g,"basic","Starting area".into(),(1./6.,6.),"any",area,move |v|g.setting("starting_area",v.into()))}</div>
                </div>
                {rules(g,spec,"enemy_expansion",tr("Enemy expansion"))}
                {rules(g,spec,"enemy_evolution",tr("Evolution"))}
            </div>
            <div hidden=move ||tab.get()!=3>
                <div class="rule-set bounds">
                    <h3>{move ||tr("Map dimensions")}</h3>
                    {number(g,"width",tr("Width"),2000000)}{number(g,"height",tr("Height"),2000000)}
                    <p>{move ||tr("Use 0 for unlimited dimensions or at least 64 tiles.")}</p>
                </div>
                {rules(g,spec,"difficulty_settings",tr("Technology"))}
                {rules(g,spec,"pollution",tr("Pollution"))}
            </div>
        }
    })
    }
}

pub(super) fn editor(g: Generator) -> impl IntoView {
    let tab = RwSignal::new(0usize);
    let vm = g.vm;
    let catalog = vm.map_catalog.get_untracked();
    let choices = |v: &Value| {
        v.as_object()
            .into_iter()
            .flatten()
            .map(|(key, _)| view! {<option value=key.clone()>{title(key)}</option>})
            .collect_view()
    };
    view! {
        <div class="gen-top">
            <label>{move ||tr("Preset")}<select aria-label=move ||tr("Preset") prop:value=move ||g.preset.get() on:change=move |ev|g.reset(&g.planet.get_untracked(),&event_target_value(&ev))>
                <option value="">{move ||tr("Default")}</option>{choices(&catalog["presets"])}
            </select></label>
            <label>{move ||tr("Planet")}<select aria-label=move ||tr("Planet") prop:value=move ||g.planet.get() on:change=move |ev|g.reset(&event_target_value(&ev),"")>
                {choices(&catalog["planets"])}
            </select></label>
            {number(g,"seed",tr("Seed"),u32::MAX)}
            <button type="button" class="plate" aria-label=move ||tr("Randomize") title=move ||tr("Randomize seed") on:click=move |_|g.randomize()>"⤨"</button>
        </div>
        {catalog["presets"]["space-exploration"].is_object().then(||view!{
            <p class="recommend" hidden=move ||!g.preset.get().is_empty()>{move ||tr("Space Exploration is installed. Choose its preset for the mod’s resource and enemy balance.")}</p>
        })}
        <div class="gen-tabs" role="group" aria-label=move ||tr("Generator settings")>
            {[tr("Resources"),tr("Terrain"),tr("Enemies"),tr("Advanced")].into_iter().enumerate().map(|(i,t)|view!{
                <button type="button" class="plate" aria-pressed=move ||(tab.get()==i).to_string() on:click=move |_|tab.set(i)>{t}</button>
            }).collect_view()}
        </div>
        {move ||g.invalid_numbers.with(|errors|errors.iter().next().map(|(key,error)|view!{
            <p class="number-error" role="alert">{slider::message(key,error)}</p>
        }))}
        <div class="settings-body">{sections(g,tab)}</div>
        <div class="gen-reset"><button type="button" class="plate" on:click=move |_|g.reset(&g.planet.get_untracked(),&g.preset.get_untracked())>{move ||tr("Reset settings")}</button></div>
    }
}
