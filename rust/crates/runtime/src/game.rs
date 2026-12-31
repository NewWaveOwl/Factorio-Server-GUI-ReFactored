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
    time::{Duration, Instant, SystemTime},
};

pub struct Game {
    started: Instant,
    launched: SystemTime,
    process: Process,
    lease: Option<Lease>,
    events: Receiver<Event>,
    logs: crate::logs::Logs,
    filter: crate::logs::Filter,
    tracker: Tracker,
    world: PathBuf,
    saves: Handle,
    owner: Handle,
    port: u16,
    password: String,
    life: Lifecycle,
    generation: Generation,
    loaded: bool,
}

pub struct Probe {
    pub launch: String,
    pub launched: SystemTime,
    port: u16,
    password: String,
    pub resources: Resources,
    pub uptime: Duration,
}

impl Probe {
    pub fn online(&self) -> Option<u32> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut console = Console::connect(self.port, &self.password, deadline).ok()?;
        let reply = console.query("/players online count", deadline).ok()?;
        let line = reply.lines().next()?.trim();
        line.parse()
            .ok()
            .or_else(|| line.split_once('(')?.1.split_once(')')?.0.parse().ok())
    }
}

fn invalid<T: std::fmt::Debug>(error: T) -> io::Error {
    io::Error::other(format!("{error:?}"))
}

impl Game {
    /// Launch only the world's explicit save. RCON is local and ephemeral.
    pub fn start(instance: &Instance) -> io::Result<Self> {
        Self::start_selected(instance, &crate::Selection::Named("World.zip".into()))
    }

    fn world_name(&self) -> String {
        self.world
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    pub(crate) fn selection(&self) -> crate::Selection {
        crate::Selection::Named(self.world_name())
    }

    pub fn start_selected(instance: &Instance, selection: &crate::Selection) -> io::Result<Self> {
        let world = instance.resolve(selection)?;
        let saves = Handle::from_path(world.parent().unwrap())?;
        let owner = regular(&world)?;
        save_archive::validate_publication(&world).map_err(io::Error::other)?;
        let password = nonce()?;
        let endpoint = match instance.endpoint {
            Some(addr) => addr,
            None => std::net::SocketAddrV4::new(
                Ipv4Addr::LOCALHOST,
                UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?
                    .local_addr()?
                    .port(),
            ),
        };
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let mut life = Lifecycle::stopped(instance.root.display().to_string());
        let generation = life.start().map_err(invalid)?;
        let mut command = instance.command();
        let admins = instance.root.join("server-adminlist.json");
        if admins.try_exists()? {
            regular(&admins)?;
            command.arg("--server-adminlist").arg(admins);
        }
        let reservation = Lease::reserve(instance, "start")?;
        // The previous process has exited and released the instance. Exclude
        // any script output it wrote while saving during a restart.
        let launched = SystemTime::now();
        let (mut lease, mut process) = reservation.spawn(
            command
                .args([
                    "--bind",
                    &endpoint.ip().to_string(),
                    "--port",
                    &endpoint.port().to_string(),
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
        let logs = crate::logs::Logs::default();
        let filter = crate::logs::Filter::new(&password, &instance.join_secret);
        let events = events::listen(
            process.child.stdout.take().unwrap(),
            logs.clone(),
            filter.clone(),
            world.clone(),
        );
        lease.record("starting", process.child.id())?;
        Ok(Self {
            started: Instant::now(),
            launched,
            process,
            lease: Some(lease),
            events,
            logs,
            filter,
            tracker: Tracker::default(),
            world,
            saves,
            owner,
            port,
            password,
            life,
            generation,
            loaded: false,
        })
    }

    pub(crate) fn launch_id(&self) -> Option<&str> {
        self.lease.as_ref().map(|l| l.id.as_str())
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

    pub(crate) fn probe(&self) -> io::Result<Probe> {
        Ok(Probe {
            launch: self
                .lease
                .as_ref()
                .ok_or(io::ErrorKind::NotConnected)?
                .id
                .clone(),
            launched: self.launched,
            port: self.port,
            password: self.password.clone(),
            resources: self.resources()?,
            uptime: self.started.elapsed(),
        })
    }

    pub fn poll(&mut self) -> io::Result<State> {
        if self.lease.is_some()
            && let Some(status) = self.process.poll()?
        {
            self.life
                .exited(&self.generation, status.success())
                .map_err(invalid)?;
            self.lease.take().unwrap().release()?;
        } else if matches!(self.life.state(), State::Starting | State::Running) {
            self.refresh_world()?;
        }
        Ok(self.life.state())
    }

    // Saving has its own event consumer. Status reads must never take its
    // completion or turn an ordinary autosave into a failed health check.
    fn refresh_world(&mut self) -> io::Result<()> {
        loop {
            match self.events.try_recv() {
                Ok(Event::Loaded(path)) if !self.loaded && path == self.world => self.loaded = true,
                Ok(Event::Loaded(_)) | Err(TryRecvError::Disconnected) => {
                    return self.invalidate_world();
                }
                Ok(event) => {
                    self.tracker.event(event, None)?;
                }
                Err(TryRecvError::Empty) => return Ok(()),
            }
        }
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
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            match Console::connect(self.port, &self.password, deadline) {
                Ok(mut console) => {
                    let probe = console.query("/players online count", deadline);
                    if self.poll()? != State::Starting {
                        return Err(io::Error::other("world changed during startup"));
                    }
                    probe?;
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
        self.query("/players online count")
    }

    pub fn logs(&self, tail: usize) -> crate::logs::LogCursor {
        self.logs.tail(tail)
    }

    pub(crate) fn query(&mut self, command: &str) -> io::Result<String> {
        if self.poll()? != State::Running {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut console = Console::connect(self.port, &self.password, deadline)?;
        if self.poll()? != State::Running {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let reply = console.query(command, deadline);
        if self.poll()? != State::Running {
            return Err(io::ErrorKind::NotConnected.into());
        }
        reply.map(|text| {
            text.lines()
                .map(|line| self.filter.line(line))
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    // Never let consuming a load event restore the previous world's authority.
    // Only a confirmed exit and a fresh generation can establish it again.
    fn invalidate_world(&mut self) -> io::Result<()> {
        self.loaded = false;
        self.life.lost(&self.generation).map_err(invalid)?;
        self.record("world-unconfirmed")
    }

    fn track(&mut self, event: Event, target: Option<&std::path::Path>) -> io::Result<bool> {
        if matches!(event, Event::Loaded(_)) {
            self.invalidate_world()?;
            return Err(io::Error::other("unexpected loaded world"));
        }
        self.tracker.event(event, target)
    }

    fn drain(&mut self, target: Option<&std::path::Path>) -> io::Result<()> {
        loop {
            match self.events.try_recv() {
                Ok(event) => {
                    self.track(event, target)?;
                    // A completed cycle cannot acquire a second start or finish.
                    if target.is_some() {
                        return Err(io::Error::other("contradictory save event"));
                    }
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

    /// Rotating saves can supply statistics, never publication authority.
    pub(crate) fn report_source(&self) -> io::Result<(String, Handle)> {
        let expected = self.tracker.replacement.as_ref().unwrap_or(&self.owner);
        let world = regular(&self.world)?;
        if &world != expected || Handle::from_path(self.world.parent().unwrap())? != self.saves {
            return Err(io::Error::other("world identity changed"));
        }
        if let Some((name, pinned)) = &self.tracker.rotation {
            let current = regular(&self.world.with_file_name(name))?;
            if &current != pinned {
                return Err(io::Error::other("autosave identity changed"));
            }
            return Ok((name.clone(), current));
        }
        Ok((self.world_name(), world))
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.request(true)
    }

    // Keep archive validation off the stdout reader and outside status polling.
    // Stage::new rechecks the pinned file after validation.
    fn accept_auto_save(&mut self) -> io::Result<()> {
        if let Some(file) = &self.tracker.replacement {
            let dir = self.world.parent().unwrap();
            if !dir.symlink_metadata()?.is_dir()
                || Handle::from_path(dir)? != self.saves
                || &regular(&self.world)? != file
            {
                return Err(io::Error::other("auto-save ownership changed"));
            }
            save_archive::validate_publication(&self.world).map_err(io::Error::other)?;
            self.owner = self.tracker.replacement.take().unwrap();
        }
        Ok(())
    }

    fn request(&mut self, stop: bool) -> io::Result<()> {
        if self.poll()? != State::Running {
            return Err(io::ErrorKind::NotConnected.into());
        }
        self.drain(None)?;
        self.accept_auto_save()?;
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
            if self.track(event, Some(&stage.target))? {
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
        self.drain(Some(&stage.target))?;
        self.record("publishing")?;
        self.owner = stage.publish(
            || console.query("/players online count", deadline).map(|_| ()),
            |target| {
                if self.poll()? != State::Saving || Instant::now() >= deadline {
                    return Err(io::Error::other("game or deadline changed"));
                }
                self.drain(Some(target))
            },
        )?;
        self.tracker.rotation = None;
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
