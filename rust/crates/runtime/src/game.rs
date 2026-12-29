//! Serialized, handle-based control for one local game generation.
use crate::{
    Decision, Evidence, Generation, Lifecycle, SaveRequest, State,
    events::{self, Event, Tracker},
    instance::{Instance, Lease},
    process::{Process, Resources},
    publication::{Stage, nonce, regular},
    rcon::Console,
};
use same_file::Handle;
use std::{
    io,
    net::{Ipv4Addr, TcpListener, UdpSocket},
    path::PathBuf,
    process::Stdio,
    sync::mpsc::{Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

pub struct Game {
    process: Process,
    lease: Option<Lease>,
    events: Receiver<Event>,
    tracker: Tracker,
    world: PathBuf,
    owner: Handle,
    port: u16,
    password: String,
    life: Lifecycle,
    generation: Generation,
    loaded: bool,
}

fn invalid<T: std::fmt::Debug>(error: T) -> io::Error {
    io::Error::other(format!("{error:?}"))
}

impl Game {
    /// Launch only the world's explicit save. Ports are local and ephemeral.
    pub fn start(instance: &Instance) -> io::Result<Self> {
        let world = instance.world();
        let owner = regular(&world)?;
        save_archive::validate_publication(&world).map_err(io::Error::other)?;
        let password = nonce()?;
        let game_port = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let mut life = Lifecycle::stopped(instance.root.display().to_string());
        let generation = life.start().map_err(invalid)?;
        let mut lease = Lease::reserve(instance, "start")?;
        let mut process = Process::spawn(
            instance
                .command()
                .args([
                    "--bind",
                    "127.0.0.1",
                    "--port",
                    &game_port.to_string(),
                    "--rcon-bind",
                    &format!("127.0.0.1:{port}"),
                    "--rcon-password",
                    &password,
                    "--server-settings",
                ])
                .arg(instance.root.join("server-settings.json"))
                .arg("--start-server")
                .arg(&world)
                .stdout(Stdio::piped()),
            instance.cap_mib,
        )?;
        let events = events::listen(process.child.stdout.take().unwrap());
        lease.record("starting", process.child.id())?;
        Ok(Self {
            process,
            lease: Some(lease),
            events,
            tracker: Tracker::default(),
            world,
            owner,
            port,
            password,
            life,
            generation,
            loaded: false,
        })
    }

    fn record(&mut self, phase: &str) -> io::Result<()> {
        self.lease
            .as_mut()
            .ok_or(io::ErrorKind::NotConnected)?
            .record(phase, self.process.child.id())
    }

    pub fn resources(&self) -> io::Result<Resources> {
        self.process.resources()
    }

    pub fn poll(&mut self) -> io::Result<State> {
        if self.lease.is_some()
            && let Some(status) = self.process.poll()?
        {
            self.life
                .exited(&self.generation, status.success())
                .map_err(invalid)?;
            self.lease.take().unwrap().release()?;
        }
        Ok(self.life.state())
    }

    pub fn wait_ready(&mut self, timeout: Duration) -> io::Result<()> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            match self.poll()? {
                State::Starting => (),
                State::Running => return Ok(()),
                _ => return Err(io::Error::other("startup failed")),
            }
            if !self.loaded {
                match self.events.recv_timeout(Duration::from_millis(100)) {
                    Ok(Event::Loaded(path)) if path == self.world => self.loaded = true,
                    Ok(Event::Loaded(_)) => {
                        return Err(io::Error::other("unexpected loaded world"));
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        self.poll()?;
                        return Err(io::Error::other("missing startup stream"));
                    }
                    _ => continue,
                }
            }
            match Console::connect(self.port, &self.password, deadline) {
                Ok(mut console) => {
                    console.query("/players online count", deadline)?;
                    self.life.ready(&self.generation).map_err(invalid)?;
                    return self.record("running");
                }
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                    thread::sleep(Duration::from_millis(100))
                }
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    /// Typed query only. Console text cannot bypass the save reservation.
    pub fn players(&mut self) -> io::Result<String> {
        if self.poll()? != State::Running {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        Console::connect(self.port, &self.password, deadline)?
            .query("/players online count", deadline)
    }

    fn drain(&mut self) -> io::Result<()> {
        loop {
            match self.events.try_recv() {
                Ok(event) => {
                    self.tracker.event(event, None)?;
                }
                Err(TryRecvError::Empty) if self.tracker.idle() => return Ok(()),
                Err(TryRecvError::Empty) => return Err(io::Error::other("save in progress")),
                Err(TryRecvError::Disconnected) => {
                    return Err(io::Error::other("lost engine events"));
                }
            }
        }
    }

    pub fn save(&mut self) -> io::Result<()> {
        self.request(false)
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.request(true)
    }

    fn request(&mut self, stop: bool) -> io::Result<()> {
        if self.poll()? != State::Running {
            return Err(io::ErrorKind::NotConnected.into());
        }
        self.drain()?;
        let stage = Stage::new(&self.world, &self.owner)?;
        let now = Instant::now();
        let request = self.life.request_stop(now).map_err(invalid)?;
        let result = self.confirm(&request, stage, stop, now + Duration::from_secs(90));
        if result.is_err() && self.life.cancel(&request).is_ok() {
            self.record("save-unconfirmed")?;
        }
        result
    }

    fn confirm(
        &mut self,
        request: &SaveRequest,
        stage: Stage,
        stop: bool,
        deadline: Instant,
    ) -> io::Result<()> {
        self.record(&format!("save {}", stage.relative))?;
        // One authenticated connection per operation. Never reuse a late reply.
        let mut console = Console::connect(self.port, &self.password, deadline)?;
        let ack = console.query(&format!("/server-save {}", stage.relative), deadline)?;
        if !matches!(ack.trim(), "Saving the map") && !ack.trim().starts_with("Saving map to ") {
            return Err(io::Error::other("save command rejected"));
        }
        self.life
            .observe(request, Evidence::Acknowledged, Instant::now())
            .map_err(invalid)?;
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())
                .ok_or(io::ErrorKind::TimedOut)?;
            let event = self.events.recv_timeout(left).map_err(invalid)?;
            if self.tracker.event(event, Some(&stage.target))? {
                break;
            }
        }
        if self
            .life
            .observe(request, Evidence::CycleComplete, Instant::now())
            .map_err(invalid)?
            != Decision::Publish
        {
            return Err(io::Error::other("save incomplete"));
        }
        self.record("publishing")?;
        self.owner = stage.publish(|| {
            self.drain()?;
            console.query("/players online count", deadline)?;
            if self.poll()? != State::Saving || Instant::now() >= deadline {
                return Err(io::Error::other("game or deadline changed"));
            }
            Ok(())
        })?;
        self.record(if stop { "published-quit" } else { "published" })?;
        if self
            .life
            .published(request, stop, Instant::now())
            .map_err(invalid)?
            == Decision::Quit
            && let Err(error) = console.quit(deadline)
        {
            self.life.lost(&self.generation).map_err(invalid)?;
            self.record("quit-unconfirmed")?;
            return Err(error);
        }
        Ok(())
    }

    pub fn wait_stopped(&mut self, timeout: Duration) -> io::Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.poll()? {
                State::Stopped => return Ok(()),
                State::Stopping if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(50))
                }
                State::Stopping => return Err(io::ErrorKind::TimedOut.into()),
                _ => return Err(io::Error::other("no confirmed stop")),
            }
        }
    }
}
