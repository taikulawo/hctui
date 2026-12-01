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
/// Which programs exist is asked of the target machine's login/interactive
/// shell (`check_argv`), handed in here so it tests without a machine.
pub fn with_installed(has: impl Fn(&str) -> bool) -> Vec<(Agent, bool)> {
    AGENTS.iter().map(|a| (*a, has(a.program()))).collect()
}

/// Sentinel printed at the end of a login-shell `check_argv` probe so callers
/// can distinguish a completed check from a shell failure or startup noise.
const CHECK_COMPLETE: &str = "herdr-check-complete";
const HAS_PREFIX: &str = "herdr-has:";

/// Builds a `machine.exec` argv that probes which of `commands` exist on the
/// target machine's login/interactive shell PATH (finding tools installed via
/// nvm, fish, zsh, bash, homebrew, mise, etc., even when `herdr-core` started
/// with a minimal daemon PATH).
pub fn check_argv(commands: &[String]) -> Vec<String> {
    let posix = "for c; do unalias -- \"$c\" 2>/dev/null; command -v \"$c\" >/dev/null 2>&1 && printf 'herdr-has:%s\\n' \"$c\"; done; printf '\\nherdr-check-complete\\n'";
    let fish = "for c in $argv[2..]; command -v $c >/dev/null 2>&1; and printf 'herdr-has:%s\\n' $c; end; printf '\\nherdr-check-complete\\n'";
    in_shell(posix, fish, posix, commands.to_vec())
}

/// Parses stdout from `check_argv`. Returns `None` if the completion sentinel
/// was not observed (so the caller can keep all agents offered instead of
/// marking every agent uninstalled).
pub fn parse_installed(output: &str) -> Option<std::collections::BTreeSet<String>> {
    if !output.lines().any(|line| line.trim() == CHECK_COMPLETE) {
        return None;
    }
    let found = output
        .split(HAS_PREFIX)
        .skip(1)
        .filter_map(|s| s.split_whitespace().next())
        .map(str::to_owned)
        .collect();
    Some(found)
}

/// Wraps an agent command so it starts through the target machine's
/// login/interactive shell, inheriting the same PATH/environment `check_argv`
/// observed.
pub fn launch_argv(command: Vec<String>) -> Vec<String> {
    in_shell("\"$@\"", "command $argv[2..]", "\"$@\"", command)
}

/// Unwraps a shell-wrapped agent launch (ours or herdr-app's) back to the
/// program name it runs, so `Terminal::from_record` identifies the agent
/// before OSC 7501 arrives.
pub fn unwrap_launch_argv(argv: &[String]) -> Option<&str> {
    if argv.len() <= 4 {
        return None;
    }
    let head = argv[0].rsplit('/').next().unwrap_or(&argv[0]);
    let is_shell = matches!(head, "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish");
    let flag_c = argv[1].starts_with('-') && argv[1].ends_with('c');
    let body = argv[2].as_str();
    let wraps = body.contains("\"$@\"") || body.contains("command $argv[2..]");
    if is_shell && flag_c && wraps {
        let cmd = argv[4].as_str();
        Some(cmd.rsplit('/').next().unwrap_or(cmd))
    } else {
        None
    }
}

/// Runs a fixed probe or launch script inside the target machine's login and
/// interactive shell (`$SHELL`, falling back to `getent passwd` then `/bin/sh`).
/// Arguments stay in `argv[4..]` so they are never interpolated as shell source.
fn in_shell(posix: &str, fish: &str, fallback: &str, args: Vec<String>) -> Vec<String> {
    let quote = |s: &str| s.replace('\'', "'\\''");
    let script = format!(
        r#"shell=${{SHELL:-}}
if [ -z "$shell" ] || [ ! -x "$shell" ]; then
  shell=$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f7)
fi
[ -n "$shell" ] && [ -x "$shell" ] || shell=/bin/sh
case "${{shell##*/}}" in
  fish) exec "$shell" -lic '{}' "$shell" "$@" ;;
  sh|bash|zsh|dash|ksh) exec "$shell" -lic '{}' "$shell" "$@" ;;
  *) exec sh -c '{}' sh "$@" ;;
esac"#,
        quote(fish),
        quote(posix),
        quote(fallback),
    );
    let mut argv = vec!["sh".into(), "-c".into(), script, "sh".into()];
    argv.extend(args);
    argv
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

    #[test]
    fn parse_installed_handles_rc_noise_and_requires_sentinel() {
        assert_eq!(parse_installed("claude\ncodex\n"), None, "missing sentinel fails open");
        let noisy = "welcome greeting without newlineherdr-has:claude\nherdr-has:codex\n\nherdr-check-complete\n";
        let found = parse_installed(noisy).expect("sentinel present");
        assert!(found.contains("claude"));
        assert!(found.contains("codex"));
        assert!(!found.contains("gemini"));
    }

    #[test]
    fn unwrap_launch_argv_recovers_agent_from_shell_wrappers() {
        let ours = launch_argv(vec!["claude".into()]);
        assert_eq!(unwrap_launch_argv(&ours), Some("claude"));
        let fish = vec![
            "/usr/local/bin/fish".into(),
            "-lic".into(),
            "command $argv[2..]; exec $argv[1] -li".into(),
            "/usr/local/bin/fish".into(),
            "codex".into(),
            "--no-daemon".into(),
        ];
        assert_eq!(unwrap_launch_argv(&fish), Some("codex"));
        let plain = vec!["sh".into(), "-c".into(), "echo hi".into()];
        assert_eq!(unwrap_launch_argv(&plain), None);
    }

    #[cfg(unix)]
    #[test]
    fn check_and_launch_find_agent_added_only_by_login_shell_profile() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::{Command, Stdio};

        let home = std::env::temp_dir().join(format!("herdr-tui-programs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let nvm_bin = home.join("nvm/v24/bin");
        std::fs::create_dir_all(&nvm_bin).unwrap();
        let fake_claude = nvm_bin.join("claude");
        std::fs::write(&fake_claude, "#!/bin/sh\nprintf 'ran-claude:%s\\n' \"$*\"\n").unwrap();
        std::fs::set_permissions(&fake_claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(
            home.join(".bash_profile"),
            "export PATH=\"$HOME/nvm/v24/bin:$PATH\"\nprintf 'greeting without newline'\n",
        )
        .unwrap();
        std::fs::write(home.join(".bashrc"), "export PATH=\"$HOME/nvm/v24/bin:$PATH\"\n").unwrap();

        let argv = check_argv(&["claude".into(), "definitely_missing_agent_xyz".into()]);
        let out = Command::new(&argv[0])
            .args(&argv[1..])
            .env_clear()
            .env("HOME", &home)
            .env("SHELL", "/bin/bash")
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "check exited cleanly: {}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let found = parse_installed(&stdout).expect("completion sentinel");
        assert!(found.contains("claude"), "login shell PATH found claude: {stdout:?}");
        assert!(!found.contains("definitely_missing_agent_xyz"));

        let launch = launch_argv(vec!["claude".into(), "--version".into()]);
        let out = Command::new(&launch[0])
            .args(&launch[1..])
            .env_clear()
            .env("HOME", &home)
            .env("SHELL", "/bin/bash")
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "launch exited cleanly: {}", String::from_utf8_lossy(&out.stderr));
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("ran-claude:--version"),
            "launch ran claude from login shell PATH"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
