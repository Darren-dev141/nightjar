//! What a link to a game (`rubylight_protocol::play_uri`) does on this device.
//!
//! Any web page or message can open one, so a link never starts, wakes, pairs or changes anything:
//! at most it moves this app to the game's page, and that page asks the PC for nothing until the
//! player does something. Starting is the player's own press on Play there, with the PIN lock and
//! the questions about a running game that every start has.

/// How long the page a link opened takes no press: one meant for what was there before must not
/// land on Play. As long as Pair stays off on a pairing link's question.
pub const PRESS_GUARD_MS: u64 = 1000;

/// The PC a link names, as this device knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pc {
    /// Not on this device.
    Unknown,
    /// Found or added, but not paired.
    NotPaired,
    Paired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The game's page with Play in focus; it asks the PC for nothing by itself.
    ShowGame,
    /// Home, with a line that this device does not know the game on that PC.
    NoGame,
    /// The list of PCs, with a line that the PC is not paired.
    NotPaired,
    /// Add PC, with a line that the PC is not on this device.
    AddPc,
}

impl Action {
    /// The name the Android app knows it by.
    pub fn id(self) -> &'static str {
        match self {
            Self::ShowGame => "game",
            Self::NoGame => "no_game",
            Self::NotPaired => "not_paired",
            Self::AddPc => "add_pc",
        }
    }
}

/// `listed`: the game is in what this device last read of the PC. Reading it now would ask the PC,
/// which a link may not do.
pub fn decide(pc: Pc, listed: bool) -> Action {
    match pc {
        Pc::Unknown => Action::AddPc,
        Pc::NotPaired => Action::NotPaired,
        Pc::Paired if listed => Action::ShowGame,
        Pc::Paired => Action::NoGame,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_leads_to_the_nearest_page_there_is() {
        for (pc, listed, action) in [
            (Pc::Paired, true, Action::ShowGame),
            (Pc::Paired, false, Action::NoGame),
            (Pc::NotPaired, true, Action::NotPaired),
            (Pc::NotPaired, false, Action::NotPaired),
            (Pc::Unknown, true, Action::AddPc),
            (Pc::Unknown, false, Action::AddPc),
        ] {
            assert_eq!(decide(pc, listed), action, "{pc:?} {listed}");
        }
    }
}
