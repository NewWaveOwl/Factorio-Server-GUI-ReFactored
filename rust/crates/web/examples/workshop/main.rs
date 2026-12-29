mod service;
mod tools;
mod viewmodel;
mod views;
use leptos::prelude::*;
fn main() {
    leptos::mount::mount_to_body(|| {
        let vm = viewmodel::WorkshopVm::new();
        vm.refresh(String::new());
        service::events(vm.progress);
        view! {<div class="shell">{views::workshop(vm)}</div>}
    });
}
