use super::*;
use crate::viewmodels::live::generator::InvalidNumber;

// Names in the error map must survive a language change, including during an incomplete edit.
pub(super) fn display_name(group: &str, id: &str) -> String {
    if group == "autoplace" {
        if crate::i18n::language().is_some()
            && let Some((name, field)) = id.rsplit_once(' ')
        {
            return format!("{} · {}", super::title(name), tr(field));
        }
        return id.into();
    }
    if group == "basic" {
        return tr(id).into();
    }
    if let Some(name) = id.strip_suffix(" (%)") {
        return format!("{} (%)", super::title(name));
    }
    let mut name = super::title(id);
    if id.contains("cooldown") {
        name.push_str(tr(" (min)"));
    }
    name
}

pub(super) fn message(key: &str, error: &InvalidNumber) -> String {
    let (group, id) = key.split_once('/').unwrap_or(("", key));
    let label = display_name(group, id);
    let kind = if error.whole {
        tr("a whole number")
    } else {
        tr("a number")
    };
    let (min, max) = (error.min, error.max);
    localized!(
        "{label} requires {kind} from {min} to {max}.",
        "{label} · введите {kind} от {min} до {max}.",
        "{label} 需要输入{kind}，范围为 {min} 至 {max}。"
    )
}

fn accepted(raw: &str, min: f64, max: f64, whole: bool) -> Option<f64> {
    let n = raw.parse::<f64>().ok()?;
    ((min..=max).contains(&n) && (!whole || n.fract() == 0.)).then_some(n)
}

pub(super) fn bar(
    g: Generator,
    group: &'static str,
    label: String,
    (min, max): (f64, f64),
    step: &'static str,
    read: impl Fn() -> f64 + Copy + Send + Sync + 'static,
    write: impl Fn(f64) + Copy + 'static,
) -> impl IntoView {
    let key = StoredValue::new(format!("{group}/{label}"));
    let label = display_name(group, &label);
    let whole = step == "1";
    let typed = RwSignal::new(None::<f64>);
    let invalid =
        move || key.with_value(|k| g.invalid_numbers.with(|errors| errors.contains_key(k)));
    // Avoid resetting the caret while typing, or writing rounded preset values
    // back into the sparse overrides when another control changes.
    let display = Memo::new(move |_| {
        if let Some(raw) =
            key.with_value(|k| g.invalid_numbers.with(|e| e.get(k).map(|v| v.raw.clone())))
        {
            return raw;
        }
        let n = read();
        // A mod can supply a value outside the editable range. Its precise
        // value extends the native input bound, but a rounded value may not fit.
        let rounded = (n * 1000.).round() / 1000.;
        if typed.get() == Some(n) || !(min..=max).contains(&n) || !(min..=max).contains(&rounded) {
            n.to_string()
        } else {
            rounded.to_string()
        }
    });
    let change = move |raw: String, from_number: bool| {
        if let Some(n) = accepted(&raw, min, max, whole) {
            typed.set(from_number.then_some(n));
            if key.with_value(|k| g.invalid_numbers.with_untracked(|e| e.contains_key(k))) {
                key.with_value(|k| {
                    g.invalid_numbers.update(|errors| {
                        errors.remove(k);
                    })
                });
            }
            write(n);
        } else {
            key.with_value(|k| {
                g.invalid_numbers.update(|errors| {
                    errors.insert(
                        k.clone(),
                        InvalidNumber {
                            raw,
                            whole,
                            min,
                            max,
                        },
                    );
                })
            });
        }
    };
    let numeric = localized!("{label} value", "Значение · {label}", "{label} 数值");
    view! {
        <div class="slider">
            <input type="range" aria-label=label min=min max=max step=step prop:value=move ||read().to_string()
                style=move ||format!("--fill:{}%",((read()-min)/(max-min)*100.).clamp(0.,100.))
                on:input=move |e|change(event_target_value(&e),false)/>
            <input class="slider-value" type="number" aria-label=numeric
                disabled=move ||g.step.get()!=2
                inputmode=if whole {"numeric"} else {"decimal"}
                min=move ||min.min(read()) max=move ||max.max(read())
                step=move ||if whole && read().fract()==0. {"1"}else{"any"}
                aria-invalid=move ||invalid().to_string()
                prop:value=move ||display.get()
                on:input=move |e|change(event_target_value(&e),true)/>
        </div>
    }
}

#[test]
fn typed_numbers_follow_generator_limits() {
    assert_eq!(accepted("1.074", 0., 6., false), Some(1.074));
    assert_eq!(accepted("0", 0., 6., false), Some(0.));
    assert_eq!(
        accepted("0.16666666666666666", 1. / 6., 6., false),
        Some(1. / 6.)
    );
    assert_eq!(accepted("1000", 1., 1000., true), Some(1000.));
    for raw in ["", "NaN", "-1", "6.01", "inf"] {
        assert!(accepted(raw, 0., 6., false).is_none());
    }
    assert!(accepted("1.5", 1., 1000., true).is_none());
}
