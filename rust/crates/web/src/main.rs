#[macro_use]
mod i18n;
mod components;
mod models;
mod services;
mod viewmodels;
mod views;

fn main() {
    if leptos::prelude::document()
        .document_element()
        .is_some_and(|el| el.has_attribute("data-manager"))
    {
        leptos::mount::mount_to_body(views::live::dashboard);
        return;
    }
    leptos::mount::mount_to_body(|| {
        views::viewer(viewmodels::DashboardVm::new(services::SampleClient))
    });
}
