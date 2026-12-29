//! Viewer-only sample data. No administrative settings, credentials or commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Server {
    pub id: &'static str,
    pub name: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub server: Server,
    pub version: &'static str,
    pub modpack: &'static str,
    pub mod_count: u16,
    pub uptime: &'static str,
    pub players: &'static [Player],
    pub capacity: u16,
    pub ups: f32,
    pub cpu_percent: u8,
    pub memory_gib: f32,
    pub limit_gib: u16,
    pub save_mib: u32,
    pub saved: &'static str,
    pub autosave_minutes: u16,
    pub activity: &'static [Activity],
}

#[derive(Debug, PartialEq)]
pub struct Player {
    pub name: &'static str,
    pub color: PlayerColor,
    pub x: i32,
    pub y: i32,
    pub online: &'static str,
}

#[derive(Debug, PartialEq)]
pub struct Activity {
    pub event: Event,
    pub age: &'static str,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Autosave,
    Joined(&'static str, PlayerColor),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerColor {
    Gold,
    Blue,
    Green,
    Purple,
}
