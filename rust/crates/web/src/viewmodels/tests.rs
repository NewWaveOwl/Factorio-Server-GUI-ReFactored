use super::*;
use crate::services::{SampleClient, sample};

fn fixture(test: impl FnOnce(DashboardVm, Request)) {
    Owner::new().with(|| {
        let vm = DashboardVm::initial(SampleClient.servers());
        let first = vm.request.get_untracked().unwrap();
        test(vm, first);
    });
}

#[test]
fn empty_is_distinct_from_loading_and_unavailable() {
    Owner::new().with(|| {
        let vm = DashboardVm::initial(&[]);
        assert_eq!(vm.phase(), Phase::Empty);
        assert!(vm.request.get_untracked().is_none());
    });
    fixture(|vm, first| {
        assert_eq!(vm.phase(), Phase::Loading);
        assert!(vm.accept(first, Err(Failure::Unavailable)));
        assert_eq!(vm.phase(), Phase::Unavailable);
        assert!(!vm.accept(first, sample(first.server)));
        assert!(matches!(vm.phase(), Phase::Ready(_)));
    });
}

#[test]
fn late_replies_cannot_cross_selections_or_replace_a_newer_request() {
    fixture(|vm, first| {
        vm.select("valley");
        let second = vm.request.get_untracked().unwrap();
        vm.accept(second, sample(second.server));
        vm.accept(first, sample(first.server));
        assert_eq!(vm.phase().summary().unwrap().mod_count, 0);
        vm.select("orbit");
        assert!(vm.phase().summary().is_none());
        vm.accept(first, sample(first.server));
        assert_eq!(vm.phase(), Phase::Loading);
        let latest = vm.request.get_untracked().unwrap();
        vm.accept(latest, sample(latest.server));
        assert_eq!(vm.phase().summary().unwrap().mod_count, 30);
    });
}

#[test]
fn transient_failure_keeps_only_authorized_data_and_denial_stops_retries() {
    fixture(|vm, first| {
        vm.accept(first, sample(first.server));
        vm.refresh();
        let refresh = vm.request.get_untracked().unwrap();
        vm.refresh();
        assert!(vm.request.get_untracked() == Some(refresh));
        assert!(vm.accept(refresh, Err(Failure::Unavailable)));
        assert!(matches!(vm.phase(), Phase::Stale(_)));
        assert!(!vm.accept(refresh, Err(Failure::Denied)));
        assert!(!vm.accept(refresh, sample(refresh.server)));
        assert_eq!(vm.phase(), Phase::Denied);
        assert!(vm.phase().summary().is_none());
    });
}

#[test]
fn wrong_server_in_a_current_reply_fails_closed() {
    fixture(|vm, request| {
        vm.accept(request, sample(vm.servers[1]));
        assert_eq!(vm.phase(), Phase::Denied);
    });
}
