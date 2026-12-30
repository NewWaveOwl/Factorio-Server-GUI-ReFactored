mod controls;

pub use controls::{ActionButton, ServerPicker, StatusBadge};
use leptos::prelude::*;

/// The same semantic accent drives the label or meter regardless of grid order.
#[derive(Clone, Copy)]
pub enum Accent {
    Gold,
    Blue,
    Purple,
    Green,
}

impl Accent {
    pub fn token(self) -> &'static str {
        match self {
            Self::Gold => "gold",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Green => "green",
        }
    }
}

#[component]
pub fn Brand() -> impl IntoView {
    view! {
        <span class="brand">
            <span class="logo"><Icon name="07ServerRack"/><Icon name="ReMonitorFlat"/></span>
            "Factorio Server ReFactored"
            <span class="steel"><Icon name="RibbedSteel"/></span>
        </span>
    }
}

#[component]
pub fn Panel(
    title: &'static str,
    icon: &'static str,
    #[prop(optional, into)] caption: Option<String>,
    children: Children,
) -> impl IntoView {
    view! {
        <section class="panel" aria-label=title>
            <h2><Icon name=icon/>{title}
                {caption.map(|text| view! { <small>{text}</small> })}
            </h2>
            {children()}
        </section>
    }
}

#[component]
pub fn Icon(name: &'static str) -> impl IntoView {
    view! { <img alt="" src=format!("assets/{name}.svg")/> }
}

pub struct Meter {
    pub value: f32,
    pub limit: f32,
    pub accent: Accent,
}

impl Meter {
    fn percent(&self) -> Option<f32> {
        if !self.value.is_finite() || !self.limit.is_finite() || self.limit <= 0. {
            return None;
        }
        Some((self.value / self.limit).clamp(0., 1.) * 100.)
    }
}

#[component]
pub fn Metric(
    label: &'static str,
    icon: &'static str,
    #[prop(into)] value: String,
    #[prop(into)] unit: String,
    #[prop(default=None,into)] meter: Option<Meter>,
    #[prop(default=None,into)] note: Option<String>,
) -> impl IntoView {
    view! {
        <section class="metric" aria-label=label>
            <h2><Icon name=icon/>{label}</h2>
            <div class="value">
                <strong>{value}</strong>{unit}
                {note.map(|text| view! { <small>{text}</small> })}
            </div>
            {meter.and_then(|meter| {
                let percent = meter.percent()?;
                Some(view! {
                    <div aria-hidden="true" class="track" data-accent=meter.accent.token()>
                        <div style:width=format!("{percent}%")></div>
                    </div>
                })
            })}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_omits_unknown_limits_and_clamps_only_the_visual_fill() {
        let fill = |value, limit| {
            Meter {
                value,
                limit,
                accent: Accent::Gold,
            }
            .percent()
        };
        assert_eq!(fill(1., 0.), None);
        assert_eq!(fill(f32::NAN, 10.), None);
        assert_eq!(fill(1., 4.), Some(25.));
        assert_eq!(fill(-1., 4.), Some(0.));
        assert_eq!(fill(8., 4.), Some(100.));
    }
}
