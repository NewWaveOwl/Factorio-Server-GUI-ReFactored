pub mod backend;
mod samples;
use crate::models::{Activity, Event, Player, PlayerColor, Server, Summary};
use gloo_timers::future::TimeoutFuture;

#[derive(Clone, Copy)]
pub enum Failure {
    Unavailable,
    Denied,
}

pub trait ServerClient: Copy + Send + Sync + 'static {
    fn servers(self) -> &'static [Server];
    async fn summary(self, server: Server) -> Result<Summary, Failure>;
}

#[derive(Clone, Copy)]
pub struct SampleClient;

const ORBIT: Server = Server {
    id: "orbit",
    name: "Orbit Works",
};
const VALLEY: Server = Server {
    id: "valley",
    name: "Iron Valley",
};

impl ServerClient for SampleClient {
    fn servers(self) -> &'static [Server] {
        &[ORBIT, VALLEY]
    }

    async fn summary(self, server: Server) -> Result<Summary, Failure> {
        if !self.servers().contains(&server) {
            return Err(Failure::Denied);
        }
        // Different latencies make rapid selection changes reproducible.
        TimeoutFuture::new(if server == ORBIT { 450 } else { 100 }).await;
        sample(server)
    }
}

pub(super) fn sample(server: Server) -> Result<Summary, Failure> {
    match server {
        ORBIT => Ok(Summary {
            details: &samples::ORBIT,
            server,
            version: "2.1.28",
            modpack: "Space Exploration + Krastorio 2",
            mod_count: 30,
            uptime: "3d  07h  42m",
            capacity: 12,
            ups: 60.0,
            cpu_percent: 28,
            memory_gib: 3.8,
            limit_gib: 6,
            save_mib: 182,
            saved: "2m ago",
            autosave_minutes: 5,
            players: &[
                Player {
                    name: "Mira",
                    color: PlayerColor::Gold,
                    x: 48,
                    y: -32,
                    online: "2h 14m",
                },
                Player {
                    name: "Atlas",
                    color: PlayerColor::Blue,
                    x: -94,
                    y: -75,
                    online: "1h 52m",
                },
                Player {
                    name: "Vega",
                    color: PlayerColor::Purple,
                    x: 121,
                    y: 67,
                    online: "47m",
                },
                Player {
                    name: "Flint",
                    color: PlayerColor::Green,
                    x: -58,
                    y: 81,
                    online: "28m",
                },
            ],
            activity: &[
                Activity {
                    event: Event::Autosave,
                    age: "2 min ago",
                },
                Activity {
                    event: Event::Autosave,
                    age: "7 min ago",
                },
                Activity {
                    event: Event::Joined("Flint", PlayerColor::Green),
                    age: "28 min ago",
                },
                Activity {
                    event: Event::Joined("Vega", PlayerColor::Purple),
                    age: "47 min ago",
                },
            ],
        }),
        VALLEY => Ok(Summary {
            details: &samples::VALLEY,
            server,
            version: "2.1.28",
            modpack: "Vanilla",
            mod_count: 0,
            uptime: "0d  01h  08m",
            capacity: 8,
            ups: 59.9,
            cpu_percent: 11,
            memory_gib: 1.2,
            limit_gib: 4,
            save_mib: 46,
            saved: "1m ago",
            autosave_minutes: 10,
            players: &[],
            activity: &[Activity {
                event: Event::Autosave,
                age: "1 min ago",
            }],
        }),
        _ => Err(Failure::Unavailable),
    }
}
