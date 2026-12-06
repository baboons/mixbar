//! Music players that auto-pause can control, driven through AppleScript.
//!
//! Every script first checks `application id "…" is running`, so a player is never launched
//! just because Mixbar asked about it.

use std::process::Command;

use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialect {
    /// `player state` is `playing`/`paused`, with `play` and `pause` commands (Spotify, Music, Swinsian).
    PlayerState,
    /// VLC: boolean `playing`, `play` toggles.
    Vlc,
    /// VOX: integer `player state` (1 = playing, 0 = paused), `playpause` toggles.
    Vox,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Player {
    pub bundle_id: &'static str,
    pub name: &'static str,
    dialect: Dialect,
}

pub const PLAYERS: &[Player] = &[
    Player { bundle_id: "com.spotify.client", name: "Spotify", dialect: Dialect::PlayerState },
    Player { bundle_id: "com.apple.Music", name: "Music", dialect: Dialect::PlayerState },
    Player { bundle_id: "org.videolan.vlc", name: "VLC", dialect: Dialect::Vlc },
    Player { bundle_id: "com.swinsian.Swinsian", name: "Swinsian", dialect: Dialect::PlayerState },
    Player { bundle_id: "com.coppertino.Vox", name: "VOX", dialect: Dialect::Vox },
];

pub fn find(query: &str) -> Option<&'static Player> {
    let q = query.trim();
    PLAYERS.iter().find(|p| p.bundle_id.eq_ignore_ascii_case(q) || p.name.eq_ignore_ascii_case(q)).or_else(|| {
        let lower = q.to_lowercase();
        if lower == "apple music" || lower == "itunes" { PLAYERS.iter().find(|p| p.name == "Music") } else { None }
    })
}

fn run(script: &str) -> Result<String> {
    let out = Command::new("/usr/bin/osascript").arg("-e").arg(script).output()?;
    if !out.status.success() {
        bail!("osascript: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

impl Player {
    fn script(&self, body: &str) -> String {
        format!(
            "if application id \"{id}\" is running then\n\
             \ttell application id \"{id}\"\n{body}\n\tend tell\n\
             end if\n\
             return \"no\"",
            id = self.bundle_id
        )
    }

    fn pause_body(&self) -> &'static str {
        match self.dialect {
            Dialect::PlayerState => "if player state is playing then\npause\nreturn \"yes\"\nend if",
            Dialect::Vlc => "if playing then\nplay\nreturn \"yes\"\nend if",
            Dialect::Vox => "if player state is 1 then\npause\nreturn \"yes\"\nend if",
        }
    }

    fn resume_body(&self) -> &'static str {
        match self.dialect {
            Dialect::PlayerState => "if player state is paused then\nplay\nreturn \"yes\"\nend if",
            Dialect::Vlc => "if not playing then\nplay\nreturn \"yes\"\nend if",
            Dialect::Vox => "if player state is 0 then\nplaypause\nreturn \"yes\"\nend if",
        }
    }

    /// Checked separately because a script that `tell`s an app which is not installed fails to
    /// compile (its terminology can't be loaded) instead of taking the `is running` branch.
    fn is_running(&self) -> bool {
        run(&format!("application id \"{}\" is running", self.bundle_id)).is_ok_and(|s| s == "true")
    }

    /// Pauses the player if it is playing. Returns whether it did.
    pub fn pause_if_playing(&self) -> Result<bool> {
        if !self.is_running() {
            return Ok(false);
        }
        Ok(run(&self.script(self.pause_body()))? == "yes")
    }

    /// Resumes the player if it is paused. Returns whether it did.
    pub fn resume_if_paused(&self) -> Result<bool> {
        if !self.is_running() {
            return Ok(false);
        }
        Ok(run(&self.script(self.resume_body()))? == "yes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_by_name_or_id() {
        assert_eq!(find("spotify").unwrap().bundle_id, "com.spotify.client");
        assert_eq!(find("com.apple.Music").unwrap().name, "Music");
        assert_eq!(find("Apple Music").unwrap().name, "Music");
        assert!(find("winamp").is_none());
    }

    #[test]
    fn scripts_guard_on_running() {
        let s = find("Spotify").unwrap().script("pause");
        assert!(s.starts_with("if application id \"com.spotify.client\" is running then"));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod live_tests {
    use super::*;

    /// Talks to osascript but never launches anything: no player is running in CI, and every
    /// script bails out before addressing a player that isn't running (or isn't installed).
    #[test]
    #[ignore = "spawns osascript; run with --ignored"]
    fn scripts_are_noops_when_players_are_not_running() {
        for p in PLAYERS {
            if p.is_running() {
                continue;
            }
            assert!(!p.pause_if_playing().unwrap(), "{}", p.name);
            assert!(!p.resume_if_paused().unwrap(), "{}", p.name);
        }
    }
}
