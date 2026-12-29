//! Go checks these same fixtures against its running loopback handlers.
//! Keep legacy admin data out of the application's future viewer types.
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Game {
    id: String,
    name: String,
    version: String,
    port: u16,
    bind_ip: std::net::IpAddr,
    running: bool,
    ready: bool,
    memory_mib: u32,
    saves: Vec<Save>,
    selected: String,
    rules: Rules,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    name: String,
    last_mod: String,
    size: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    max_players: u16,
    auto_pause: bool,
    autosave_interval: u32,
    autosave_slots: u32,
    afk_autokick_interval: u32,
}

#[derive(Deserialize)]
struct StatusEvent {
    room_name: String,
    message: String,
}

// Only compare fields shared by the two endpoints. The full admin status
// also contains operational details, including the RCON port.
#[derive(Deserialize)]
struct Status {
    id: String,
    name: String,
    version: String,
    port: u16,
    bindip: std::net::IpAddr,
    running: bool,
    rcon_connected: bool,
    memory_mib: u32,
    savefile: String,
}

fn games() -> Vec<Game> {
    serde_json::from_str(include_str!("../../../tests/contracts/play-servers.json")).unwrap()
}

#[test]
fn stopped_games_keep_their_own_save_and_rules() {
    let games = games();
    assert_eq!(games.len(), 2);
    assert_ne!(games[0].id, games[1].id);
    assert_ne!(games[0].selected, games[1].selected);
    for game in games {
        assert!(!game.running && !game.ready);
        assert_eq!(game.saves.len(), 1);
        let save = &game.saves[0];
        assert_eq!(save.name, game.selected);
        assert_eq!(save.size, 7);
        assert_eq!(save.last_mod, "2024-01-01T00:00:00Z");
        let rules = game.rules;
        assert_eq!(rules.max_players, 8);
        assert!(rules.auto_pause);
        assert_eq!(rules.autosave_interval, 5);
        assert_eq!(rules.autosave_slots, 3);
        assert_eq!(rules.afk_autokick_interval, 0);
    }
}

#[test]
fn status_event_identifies_the_same_game_before_rcon_is_ready() {
    let event: StatusEvent =
        serde_json::from_str(include_str!("../../../tests/contracts/status-event.json")).unwrap();
    let status: Status = serde_json::from_str(&event.message).unwrap();
    assert_eq!(event.room_name, format!("servers:{}:status", status.id));
    let game = games()
        .into_iter()
        .find(|game| game.id == status.id)
        .unwrap();
    assert_eq!(game.name, status.name);
    assert_eq!(game.version, status.version);
    assert_eq!(game.port, status.port);
    assert_eq!(game.bind_ip, status.bindip);
    assert_eq!(game.memory_mib, status.memory_mib);
    assert_eq!(game.selected, status.savefile);
    assert!(!game.running && status.running);
    assert!(!status.rcon_connected);
}
