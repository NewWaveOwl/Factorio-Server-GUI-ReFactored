use server_runtime::{Decision, Error, Evidence, Generation, Lifecycle, State};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdout, Command, Stdio},
    time::Instant,
};

// Only this test adapter owns an OS handle. There is no user-supplied executable.
struct Fixture {
    child: Child,
    output: BufReader<ChildStdout>,
    game: Generation,
}

impl Fixture {
    fn launch(server: &mut Lifecycle) -> Self {
        let game = server.start().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_scripted-game"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut fixture = Self {
            child,
            output,
            game,
        };
        fixture.expect("3.00 Loading map saves/Factory.zip: 12345 bytes.");
        server.ready(&fixture.game).unwrap();
        fixture
    }

    fn expect(&mut self, expected: &str) {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), expected);
    }

    fn send(&mut self, command: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{command}").unwrap();
    }

    fn evidence(&mut self, event: Evidence) {
        match event {
            Evidence::Acknowledged => {
                self.send("ack");
                self.expect("Saving the map");
            }
            Evidence::CycleComplete => {
                self.send("start saves/Factory.zip");
                self.expect("4.21 Info AppManager.cpp:437: Saving game as saves/Factory.zip");
                self.send("finish");
                self.expect("4.22 Info AppManagerStates.cpp:2146: Saving finished");
            }
        }
    }

    fn stop(mut self, server: &mut Lifecycle, ack_first: bool) {
        let stop = server.request_stop(Instant::now()).unwrap();
        let mut events = [Evidence::Acknowledged, Evidence::CycleComplete];
        if !ack_first {
            events.reverse();
        }
        self.evidence(events[0]);
        assert_eq!(
            server.observe(&stop, events[0], Instant::now()),
            Ok(Decision::Wait)
        );
        assert!(self.child.try_wait().unwrap().is_none());
        self.evidence(events[1]);
        assert_eq!(
            server.observe(&stop, events[1], Instant::now()),
            Ok(Decision::Publish)
        );
        assert_eq!(
            server.observe(&stop, events[1], Instant::now()),
            Err(Error::Stale)
        );
        assert_eq!(server.start(), Err(Error::Busy));
        assert_eq!(
            server.published(&stop, true, Instant::now()),
            Ok(Decision::Quit)
        );
        self.send("quit");
        let status = self.child.wait().unwrap();
        server.exited(&self.game, status.success()).unwrap();
        assert_eq!(server.state(), State::Stopped);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // EOF releases the fixture even if an assertion fails.
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

#[test]
fn one_hundred_cycles_with_both_arrival_orders() {
    let mut server = Lifecycle::stopped("A".into());
    for i in 0..100 {
        let fixture = Fixture::launch(&mut server);
        assert_eq!(server.start(), Err(Error::Busy));
        fixture.stop(&mut server, i % 2 == 0);
    }
}

#[test]
fn failure_and_interruption_are_isolated() {
    let mut a = Lifecycle::stopped("A".into());
    let mut b = Lifecycle::stopped("B".into());
    let mut first = Fixture::launch(&mut a);
    let second = Fixture::launch(&mut b);
    let now = Instant::now();
    let request = a.request_stop(now).unwrap();
    let other = b.request_stop(now).unwrap();
    assert_eq!(
        b.observe(&request, Evidence::Acknowledged, now),
        Err(Error::Stale)
    );
    b.cancel(&other).unwrap();
    first.send("fail");
    first.expect("4.22 Error ParallelScenarioSaver.cpp:158: Saving scenario failed");
    a.cancel(&request).unwrap();
    second.stop(&mut b, false);
    assert_eq!(a.state(), State::Running);
    assert!(first.child.try_wait().unwrap().is_none());
    first.send("interrupt");
    let status = first.child.wait().unwrap();
    a.exited(&first.game, status.success()).unwrap();
    assert_eq!(a.state(), State::Failed);
    assert_eq!(b.state(), State::Stopped);
}
