mod components;
mod models;
mod services;
mod viewmodels;
mod views;

fn main() {
    leptos::mount::mount_to_body(|| {
        views::overview(viewmodels::DashboardVm::new(services::SampleClient))
    });
}
