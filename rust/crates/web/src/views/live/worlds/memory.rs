use super::*;

pub(super) fn editor(vm: LiveVm) -> impl IntoView {
    let limits = vm
        .snapshot
        .with_untracked(|s| s["worlds"]["memory"].clone());
    if limits["supported"] == false {
        return view! {
            <input name="memory" type="hidden" value="0"/>
            <p>{move ||tr("Memory is unlimited on this host. Per-server limits require 64-bit Windows.")}</p>
        }
        .into_any();
    }
    let min = limits["min_mib"].as_u64().unwrap_or(512);
    let max = limits["max_mib"].as_u64().unwrap_or_default();
    let total = limits["total_mib"].as_u64().unwrap_or_default();
    if max < min || max > total {
        return view! {
            <p role="alert">{move ||tr("No usable memory limit reported. Check the server PC and refresh.")}</p>
        }
        .into_any();
    }

    let amount = RwSignal::new(max.to_string());
    let selected = move || amount.with(|s| s.parse::<u64>().ok());
    let valid = move || selected().is_some_and(|n| (min..=max).contains(&n));
    let presets = [1, 2, 3, 4, 5, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128]
        .into_iter()
        .map(|gib| gib * 1024u64)
        .filter(|&n| n >= min && n < max)
        .chain([max]);
    view! {
        <section class="ram-limit">
            <div class="ram-title">
                <h3>{move ||tr("Server memory")}</h3>
                <span>{move ||localized!("Host RAM {total} MiB · Maximum {max} MiB","Память компьютера {total} МиБ · Максимум {max} МиБ","主机内存 {total} MiB · 上限 {max} MiB")}</span>
            </div>
            <div class="ram-options">
                <div role="group" aria-label=move ||tr("Memory presets")>
                    {presets.map(|mib| {
                        let label = move || if mib == max { tr("Max").to_owned() } else { localized!("{} GiB","{} ГиБ","{} GiB", mib/1024) };
                        view! {
                            <button type="button" class="plate" aria-pressed=move ||(selected()==Some(mib)).to_string()
                                on:click=move |_|amount.set(mib.to_string())>{label}</button>
                        }
                    }).collect_view()}
                </div>
                <label>{move ||tr("Memory (MiB)")}<input type="number" name="memory" min=min max=max required
                    aria-describedby="ram-help" aria-invalid=move ||(!valid()).to_string()
                    prop:value=move ||amount.get() on:input=move |ev|amount.set(event_target_value(&ev)) /></label>
            </div>
            <p id="ram-help" aria-live="polite" class:invalid=move ||!valid()>{move ||if valid() {
                localized!("Choose a preset or enter {min}–{max} MiB. All servers share the host’s RAM.","Выберите вариант или введите {min}–{max} МиБ. Память компьютера общая для всех серверов.","请选择预设或输入 {min}–{max} MiB。所有服务器共享主机内存。")
            } else {
                localized!("Enter a whole number from {min} to {max} MiB.","Введите целое число от {min} до {max} МиБ.","请输入 {min} 到 {max} 之间的整数，单位 MiB。")
            }}</p>
        </section>
    }.into_any()
}
