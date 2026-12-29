//! Local administrator commands. The wire client stays private so operational
//! commands cannot skip lifecycle validation or target a different instance.
use crate::game::Game;
use std::io;

impl Game {
    pub fn console(&mut self, input: &str) -> io::Result<String> {
        if input.len() > 1024 || input.chars().any(char::is_control) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let cmd = input.trim();
        match cmd {
            "/save" | "/server-save" => {
                self.save()?;
                Ok("Save published".into())
            }
            "/players"
            | "/players online"
            | "/players online count"
            | "/time"
            | "/evolution"
            | "/seed" => self.query(cmd),
            _ if cmd
                .strip_prefix("/shout ")
                .is_some_and(|msg| !msg.trim().is_empty()) =>
            {
                self.query(cmd)
            }
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unsupported console command",
            )),
        }
    }
}
