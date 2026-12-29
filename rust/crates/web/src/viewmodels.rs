pub mod live;
pub mod navigation;
pub mod telemetry;

use crate::{
    models::{Server, Summary},
    services::{Failure, ServerClient},
};
use gloo_timers::future::TimeoutFuture;
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation};

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Empty,
    Loading,
    Ready(Summary),
    Refreshing(Summary),
    Stale(Summary),
    Unavailable,
    Denied,
}

impl Phase {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Empty => "No servers",
            Self::Ready(_) => "Running",
            Self::Loading => "Loading…",
            Self::Refreshing(_) => "Refreshing…",
            Self::Stale(_) => "Stale · Retrying in 5s",
            Self::Unavailable => "Unavailable · Retrying in 5s",
            Self::Denied => "Access denied",
        }
    }

    pub fn summary(&self) -> Option<&Summary> {
        match self {
            Self::Ready(data) | Self::Refreshing(data) | Self::Stale(data) => Some(data),
            _ => None,
        }
    }

    fn resolve(&self, server: Server, result: Result<Summary, Failure>) -> Self {
        match result {
            Ok(data) if data.server == server => Self::Ready(data),
            Ok(_) | Err(Failure::Denied) => Self::Denied,
            Err(Failure::Unavailable) => self
                .summary()
                .filter(|data| data.server == server)
                .cloned()
                .map_or(Self::Unavailable, Self::Stale),
        }
    }
}

// Re-selecting A after A → B still needs a fresh request identity.
#[derive(Clone, Copy, PartialEq)]
struct Request {
    server: Server,
    generation: u64,
}

#[derive(Clone, Copy)]
pub struct DashboardVm {
    pub servers: &'static [Server],
    request: RwSignal<Option<Request>>,
    phase: RwSignal<Phase>,
}

impl DashboardVm {
    fn initial(servers: &'static [Server]) -> Self {
        let first = servers.first().map(|&server| Request {
            server,
            generation: 0,
        });
        Self {
            servers,
            request: RwSignal::new(first),
            phase: RwSignal::new(if first.is_some() {
                Phase::Loading
            } else {
                Phase::Empty
            }),
        }
    }

    pub fn new(client: impl ServerClient) -> Self {
        let vm = Self::initial(client.servers());
        // The effect owns the pending fetch and retry timer. Switching servers
        // or unmounting the screen cancels both.
        Effect::new(move |_| {
            if let Some(request) = vm.request.get() {
                spawn_local_scoped_with_cancellation(async move {
                    loop {
                        let result = client.summary(request.server).await;
                        if !vm.accept(request, result) {
                            break;
                        }
                        TimeoutFuture::new(5000).await;
                    }
                });
            }
        });
        vm
    }

    pub fn phase(self) -> Phase {
        self.phase.get()
    }

    pub fn select(self, id: &str) {
        if let Some(&server) = self.servers.iter().find(|server| server.id == id) {
            self.begin(server, Phase::Loading);
        }
    }

    pub fn refresh(self) {
        if let Phase::Ready(data) = self.phase.get_untracked() {
            self.begin(data.server, Phase::Refreshing(data));
        }
    }

    fn begin(self, server: Server, phase: Phase) {
        self.phase.set(phase);
        self.request.update(|current| {
            let generation = current.map_or(0, |previous| previous.generation + 1);
            *current = Some(Request { server, generation });
        });
    }

    // Return true only when this same request should retry.
    fn accept(self, request: Request, result: Result<Summary, Failure>) -> bool {
        if self.request.get_untracked() != Some(request) {
            return false;
        }
        let current = self.phase.get_untracked();
        if matches!(current, Phase::Denied | Phase::Ready(_)) {
            return false;
        }
        let next = current.resolve(request.server, result);
        let retry = matches!(next, Phase::Stale(_) | Phase::Unavailable);
        self.phase.set(next);
        retry
    }
}

#[cfg(test)]
mod tests;
