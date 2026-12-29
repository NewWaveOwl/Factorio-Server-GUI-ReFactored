use leptos::prelude::*;

#[component]
pub fn Icon(name: &'static str) -> impl IntoView {
    view! { <img alt="" src=format!("assets/{name}.svg")/> }
}

#[component]
pub fn Metric(
    label: &'static str,
    icon: &'static str,
    #[prop(into)] value: String,
    #[prop(into)] unit: String,
    #[prop(optional)] fraction: Option<f32>,
    #[prop(optional)] note: Option<String>,
) -> impl IntoView {
    view! {
        <section class="metric">
            <h2><Icon name=icon/>{label}</h2>
            <div class="value">
                <strong>{value}</strong>{unit}
                {note.map(|text| view! { <small>{text}</small> })}
            </div>
            {fraction.map(|ratio| view! {
                <div aria-hidden="true" class="track">
                    <div style:width=format!("{}%", ratio.clamp(0., 1.) * 100.)></div>
                </div>
            })}
        </section>
    }
}
