//! What runs in a terminal, as people see it: the agents the new-tab menu can
//! start, and their names, from the app's `programs.json` table. Pure data;
//! which of them is installed is asked of the machine that would run it.
//!
//! The app keeps a much larger table (icons, tiles, every program a terminal
//! might run). This window needs only the startable agents and a display name,
//! so the table is the one part of the app's data worth carrying.

/// One agent the new-tab menu can start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    /// The key the app's table knows it by (`claude`, `codex`, ...).
    pub key: &'static str,
    /// The name a person reads.
    pub name: &'static str,
    /// How to start it, as `terminal.run` takes an argv.
    pub run: &'static [&'static str],
}

/// The agents the menu offers, the ones people pick most first, as the app's
/// table orders them (`AGENTS_FIRST`).
pub const AGENTS: &[Agent] = &[
    Agent { key: "claude", name: "Claude Code", run: &["claude"] },
    Agent { key: "codex", name: "Codex", run: &["codex", "--no-daemon"] },
    Agent { key: "pi", name: "Pi", run: &["pi"] },
    Agent { key: "opencode", name: "OpenCode", run: &["opencode"] },
    Agent { key: "cursor", name: "Cursor", run: &["agent"] },
    Agent { key: "copilot", name: "Copilot", run: &["copilot"] },
    Agent { key: "amp", name: "Amp", run: &["amp"] },
    Agent { key: "gemini", name: "Gemini", run: &["gemini"] },
    Agent { key: "grok", name: "Grok", run: &["grok"] },
    Agent { key: "dsh-tui", name: "DeepSeek Harness", run: &["dsh-tui"] },
    Agent { key: "goose", name: "goose", run: &["goose"] },
    Agent { key: "antigravity", name: "Antigravity", run: &["agy"] },
    Agent { key: "kimi", name: "Kimi", run: &["kimi"] },
    Agent { key: "kiro", name: "Kiro", run: &["kiro-cli"] },
    Agent { key: "hermes", name: "Hermes", run: &["hermes"] },
    Agent { key: "qoder", name: "Qoder", run: &["qodercli"] },
    Agent { key: "crush", name: "Crush", run: &["crush"] },
    Agent { key: "omp", name: "oh-my-pi", run: &["omp"] },
    Agent { key: "pig", name: "PiG", run: &["pig"] },
];

impl Agent {
    /// The program the machine runs, for checking whether it is installed.
    pub fn program(&self) -> &'static str {
        self.run.first().copied().unwrap_or(self.key)
    }
}

/// The table's entry for a program name or agent key, for a display name:
/// `claude` and `claude-code` both read "Claude Code".
pub fn name_for(key: &str) -> Option<&'static str> {
    let lower = key.to_lowercase();
    AGENTS
        .iter()
        .find(|a| a.key == lower || a.program() == lower || a.name.to_lowercase() == lower)
        .map(|a| a.name)
}

/// The startable agents in menu order, each with whether the machine has it.
/// A program is installed when `sh -c 'command -v <program>'` finds it; the
/// check is handed in so it tests without a machine.
pub fn with_installed(has: impl Fn(&str) -> bool) -> Vec<(Agent, bool)> {
    AGENTS.iter().map(|a| (*a, has(a.program()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_startable_agent_has_a_key_a_name_and_a_program() {
        for agent in AGENTS {
            assert!(!agent.key.is_empty());
            assert!(!agent.name.is_empty());
            assert!(!agent.run.is_empty(), "{} runs something", agent.key);
            assert!(!agent.program().is_empty());
        }
        // The keys are unique, so a menu row is unambiguous.
        let mut keys: Vec<&str> = AGENTS.iter().map(|a| a.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), AGENTS.len());
    }

    #[test]
    fn the_people_pick_most_come_first() {
        assert_eq!(AGENTS.first().map(|a| a.key), Some("claude"));
        let keys: Vec<&str> = AGENTS.iter().map(|a| a.key).collect();
        let pos = |k: &str| keys.iter().position(|x| *x == k).unwrap();
        assert!(pos("claude") < pos("codex"));
        assert!(pos("codex") < pos("gemini"));
    }

    #[test]
    fn a_program_name_or_key_finds_its_name() {
        assert_eq!(name_for("claude"), Some("Claude Code"));
        assert_eq!(name_for("codex"), Some("Codex"));
        assert_eq!(name_for("agent"), Some("Cursor"), "the program Cursor runs");
        assert_eq!(name_for("CLAUDE"), Some("Claude Code"), "case does not matter");
        assert_eq!(name_for("nonesuch"), None);
    }

    #[test]
    fn installed_marks_which_the_machine_has() {
        let list = with_installed(|program| program == "claude" || program == "codex");
        let claude = list.iter().find(|(a, _)| a.key == "claude").unwrap();
        assert!(claude.1, "claude is installed");
        let gemini = list.iter().find(|(a, _)| a.key == "gemini").unwrap();
        assert!(!gemini.1, "gemini is not");
        assert_eq!(list.len(), AGENTS.len(), "every agent is offered");
    }
}
