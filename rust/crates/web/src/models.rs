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
    pub details: &'static Details,
}

#[derive(Debug, PartialEq)]
pub struct Details {
    pub has_resource_history: bool,
    pub surface: Option<&'static str>,
    pub production: &'static [Rate],
    pub research: Option<Research>,
    pub featured_mods: &'static [InstalledMod],
    pub saves: &'static [Save],
    pub backups: &'static [&'static str],
}

#[derive(Debug, PartialEq)]
pub struct Rate {
    pub pack: &'static str,
    pub produced: f32,
    pub consumed: f32,
}

#[derive(Debug, PartialEq)]
pub struct Research {
    pub name: &'static str,
    pub completed: u32,
    pub required: u32,
    pub queue: &'static [&'static str],
}

#[derive(Debug, PartialEq)]
pub struct InstalledMod {
    pub name: &'static str,
    pub version: &'static str,
    pub category: &'static str,
    pub image: &'static str,
}

#[derive(Debug, PartialEq)]
pub struct Save {
    pub name: &'static str,
    pub age: &'static str,
    pub size_mib: u32,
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
