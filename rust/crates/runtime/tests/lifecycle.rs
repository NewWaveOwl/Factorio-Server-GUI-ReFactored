use refactored_runtime::{Decision, Error, Evidence::*, Lifecycle, State};
use std::time::{Duration, Instant};

#[test]
fn reusing_an_instance_id_does_not_reuse_its_generation() {
    let previous = Lifecycle::stopped("A".into()).start().unwrap();
    let mut replacement = Lifecycle::stopped("A".into());
    let current = replacement.start().unwrap();
    assert_eq!(replacement.ready(&previous), Err(Error::Stale));
    assert_eq!(replacement.exited(&previous, false), Err(Error::Stale));
    replacement.ready(&current).unwrap();
}

#[test]
fn late_completion_is_invalid_even_before_timer_runs() {
    let mut server = Lifecycle::stopped("A".into());
    let game = server.start().unwrap();
    server.ready(&game).unwrap();
    let start = Instant::now();
    let end = start + Duration::from_secs(90);
    let first = server.request_stop(start).unwrap();
    assert_eq!(server.request_stop(start), Err(Error::Busy));
    assert_eq!(
        server.observe(&first, Acknowledged, start),
        Ok(Decision::Wait)
    );
    assert_eq!(
        server.observe(&first, CycleComplete, end),
        Err(Error::Timeout)
    );
    assert_eq!(server.state(), State::Running);
    let retry = server.request_stop(end).unwrap();
    assert_eq!(
        server.observe(&first, CycleComplete, end),
        Err(Error::Stale)
    );
    assert_eq!(server.cancel(&first), Err(Error::Stale));
    assert_eq!(
        server.observe(&retry, Acknowledged, end),
        Ok(Decision::Wait)
    );
    assert_eq!(
        server.observe(&retry, Acknowledged, end),
        Ok(Decision::Wait)
    );
    assert_eq!(
        server.tick(end + Duration::from_secs(90)),
        Err(Error::Timeout)
    );
    assert_eq!(server.state(), State::Running);
}

#[test]
fn failure_and_loss_of_ownership_never_authorize_quit_or_duplicate_start() {
    let mut server = Lifecycle::stopped("A".into());
    let game = server.start().unwrap();
    assert_eq!(server.start(), Err(Error::Busy));
    server.ready(&game).unwrap();
    let now = Instant::now();
    let stop = server.request_stop(now).unwrap();
    server.cancel(&stop).unwrap();
    assert_eq!(server.state(), State::Running);
    let retry = server.request_stop(now).unwrap();
    server.lost(&game).unwrap();
    assert_eq!(
        server.observe(&retry, CycleComplete, now),
        Err(Error::Stale)
    );
    assert_eq!(server.state(), State::Unknown);
    assert_eq!(server.start(), Err(Error::Busy));
    server.exited(&game, false).unwrap();
    assert_eq!(server.state(), State::Failed);
    let next = server.start().unwrap();
    assert_ne!(game, next);
    assert_eq!(server.ready(&game), Err(Error::Stale));
    assert_eq!(server.exited(&game, true), Err(Error::Stale));
    server.ready(&next).unwrap();
    assert_eq!(server.observe(&retry, Acknowledged, now), Err(Error::Stale));
    assert_eq!(server.state(), State::Running);
}
