//! Mosh support: target parsing, command construction, and CLI argument
//! parsing.
//!
//! Mosh speaks SSP (a terminal-state sync protocol over UDP) and requires a
//! PTY on both ends, so it cannot carry `herdr-core`'s raw framed pipe.
//! `hctui` uses mosh where it fits:
//! - CLI `hctui --mosh <target>` attaches over mosh to `hctui` running on the
//!   remote host (talking locally to that host's `herdr-core`).
//! - Inside the TUI, `machine.mosh` opens a local terminal managed by
//!   `herdr-core` running `mosh <target>`.

/// A parsed destination for `mosh`, accepting the same target shapes people
/// pass to `ssh` and `hc machine add` (`vps`, `user@host`, `user@host:2222`,
/// `ssh://user@host:2222`, `mosh://user@host:2222`, `[::1]:2222`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoshTarget {
    /// Destination passed to `mosh` (`[user@]host`, no scheme, no `:port`).
    pub destination: String,
    /// Optional SSH port for `mosh --ssh="ssh -p <port>"`.
    pub ssh_port: Option<u16>,
    /// Short display label (the host part) for tab titles.
    pub label: String,
}

/// Parses a remote target into the pieces `mosh` expects.
pub fn parse_target(raw: &str) -> Result<MoshTarget, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("a mosh target cannot be empty".into());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("bad mosh target {trimmed:?}: expected a single host target"));
    }

    let body = if let Some(rest) = trimmed.strip_prefix("ssh://").or_else(|| trimmed.strip_prefix("mosh://")) {
        rest.strip_suffix('/').unwrap_or(rest)
    } else if trimmed.contains("://") {
        return Err(format!("bad mosh target {trimmed:?}: only ssh:// or mosh:// URLs are supported"));
    } else {
        trimmed
    };

    if body.is_empty() || body.contains('/') {
        return Err(format!("bad mosh target {trimmed:?}"));
    }

    let (user, host_part) = match body.rsplit_once('@') {
        Some((user, host)) => {
            if user.is_empty() || user.starts_with('-') {
                return Err(format!("bad mosh target {trimmed:?}"));
            }
            (Some(user), host)
        }
        None => (None, body),
    };

    let (host, ssh_port) = parse_host_port(host_part, trimmed)?;
    if host.is_empty() || host.starts_with('-') {
        return Err(format!("bad mosh target {trimmed:?}"));
    }

    let destination = match user {
        Some(u) => format!("{u}@{host}"),
        None => host.to_string(),
    };

    Ok(MoshTarget { destination, ssh_port, label: host.to_string() })
}

fn parse_host_port<'a>(host_part: &'a str, raw: &str) -> Result<(&'a str, Option<u16>), String> {
    if let Some(rest) = host_part.strip_prefix('[') {
        let Some((addr, after)) = rest.split_once(']') else {
            return Err(format!("bad mosh target {raw:?}: unclosed IPv6 bracket"));
        };
        if addr.is_empty() {
            return Err(format!("bad mosh target {raw:?}: empty host"));
        }
        if after.is_empty() {
            return Ok((addr, None));
        }
        let Some(port_str) = after.strip_prefix(':') else {
            return Err(format!("bad mosh target {raw:?}"));
        };
        return Ok((addr, Some(parse_port(port_str, raw)?)));
    }

    match host_part.match_indices(':').count() {
        0 => Ok((host_part, None)),
        1 => {
            let (host, port_str) = host_part.split_once(':').unwrap();
            if host.is_empty() {
                return Err(format!("bad mosh target {raw:?}: empty host"));
            }
            Ok((host, Some(parse_port(port_str, raw)?)))
        }
        // Bare IPv6 address without port (e.g. `2001:db8::1`).
        _ => Ok((host_part, None)),
    }
}

fn parse_port(port_str: &str, raw: &str) -> Result<u16, String> {
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("bad port in mosh target {raw:?}"));
    }
    let port: u16 = port_str.parse().map_err(|_| format!("bad port in mosh target {raw:?}"))?;
    if port == 0 {
        return Err(format!("bad port in mosh target {raw:?}"));
    }
    Ok(port)
}

/// Validates a `herdr-core` session name passed via `--session`.
pub fn check_session(name: &str) -> Result<&str, String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !valid {
        return Err(format!("bad session name {name:?}: use letters, digits, '-', '_' or '.'"));
    }
    Ok(name)
}

/// The `mosh` executable to launch: `$HCTUI_MOSH` when set, else `"mosh"`.
pub fn program() -> String {
    std::env::var("HCTUI_MOSH").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "mosh".into())
}

/// Builds the full `mosh` argv. Always places `--` before the destination so
/// neither the target nor any remote command flags are parsed as `mosh` options.
pub fn build_argv(bin: &str, target: &MoshTarget, extra_mosh_args: &[String], remote_cmd: &[String]) -> Vec<String> {
    let mut argv = vec![bin.to_string()];
    let has_ssh_override = extra_mosh_args.iter().any(|a| a == "--ssh" || a.starts_with("--ssh="));
    if let Some(port) = target.ssh_port
        && !has_ssh_override
    {
        argv.push(format!("--ssh=ssh -p {port}"));
    }
    argv.extend(extra_mosh_args.iter().cloned());
    argv.push("--".into());
    argv.push(target.destination.clone());
    argv.extend(remote_cmd.iter().cloned());
    argv
}

/// Remote POSIX script launched under `mosh-server` by `hctui --mosh <target>`.
/// Contains no single quotes or backslashes so `mosh`'s single-quote escaping
/// stays identical across `sh`, `bash`, `zsh`, `fish` and `csh` login shells.
const REMOTE_HCTUI_SCRIPT: &str = "\
if [ -n \"$1\" ]; then HC_SESSION=\"$1\"; export HC_SESSION; fi; \
for d in \"$HOME/.local/bin\" \"$HOME/.cargo/bin\" /opt/homebrew/bin /usr/local/bin; do \
case \":$PATH:\" in *\":$d:\"*) ;; *) [ -d \"$d\" ] && PATH=\"$PATH:$d\" ;; esac; \
done; export PATH; \
p=$(command -v hctui || command -v herdr-tui || true); \
if [ -z \"$p\" ]; then echo \"hctui is not installed on this machine\" >&2; exit 127; fi; \
exec \"$p\"";

/// The remote command `hctui --mosh <target>` passes to `mosh` so it starts
/// `hctui` (falling back to `herdr-tui`) on the remote host.
pub fn remote_hctui_argv(session: Option<&str>) -> Result<Vec<String>, String> {
    let mut argv = vec!["sh".into(), "-lc".into(), REMOTE_HCTUI_SCRIPT.into(), "hctui-mosh".into()];
    if let Some(s) = session {
        argv.push(check_session(s)?.to_string());
    }
    Ok(argv)
}

/// Parsed command-line mode for the `hctui` binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Local { session: Option<String> },
    Mosh { target: MoshTarget, session: Option<String>, extra_args: Vec<String> },
    Help,
    Version,
    Commands,
}

/// Parses `hctui`'s CLI arguments (excluding `argv[0]`).
pub fn parse_cli(args: &[String]) -> Result<Mode, String> {
    let mut mosh_target: Option<MoshTarget> = None;
    let mut session: Option<String> = None;
    let mut extra_args: Vec<String> = Vec::new();
    let mut i = 0;

    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(Mode::Help),
            "-V" | "--version" => return Ok(Mode::Version),
            "--commands" => return Ok(Mode::Commands),
            "--" => {
                extra_args.extend(args[i + 1..].iter().cloned());
                break;
            }
            "--mosh" => {
                if mosh_target.is_some() {
                    return Err("--mosh was given more than once".into());
                }
                i += 1;
                let raw =
                    args.get(i).ok_or("--mosh needs a target (user@host[:port], or a Host from ~/.ssh/config)")?;
                mosh_target = Some(parse_target(raw)?);
            }
            _ if arg.starts_with("--mosh=") => {
                if mosh_target.is_some() {
                    return Err("--mosh was given more than once".into());
                }
                mosh_target = Some(parse_target(&arg["--mosh=".len()..])?);
            }
            "--session" => {
                i += 1;
                let raw = args.get(i).ok_or("--session needs a name")?;
                session = Some(check_session(raw)?.to_string());
            }
            _ if arg.starts_with("--session=") => {
                session = Some(check_session(&arg["--session=".len()..])?.to_string());
            }
            other => {
                return Err(format!("unknown argument {other:?} (try `hctui --help`)"));
            }
        }
        i += 1;
    }

    match mosh_target {
        Some(target) => Ok(Mode::Mosh { target, session, extra_args }),
        None if !extra_args.is_empty() => Err("extra mosh arguments after `--` require --mosh <target>".into()),
        None => Ok(Mode::Local { session }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_string()).collect()
    }

    #[test]
    fn targets_parse_hosts_ports_schemes_and_ipv6() {
        assert_eq!(
            parse_target("vps").unwrap(),
            MoshTarget { destination: "vps".into(), ssh_port: None, label: "vps".into() }
        );
        assert_eq!(
            parse_target("me@10.0.0.7").unwrap(),
            MoshTarget { destination: "me@10.0.0.7".into(), ssh_port: None, label: "10.0.0.7".into() }
        );
        assert_eq!(
            parse_target("me@10.0.0.7:2222").unwrap(),
            MoshTarget { destination: "me@10.0.0.7".into(), ssh_port: Some(2222), label: "10.0.0.7".into() }
        );
        assert_eq!(
            parse_target("ssh://me@10.0.0.7:2222").unwrap(),
            MoshTarget { destination: "me@10.0.0.7".into(), ssh_port: Some(2222), label: "10.0.0.7".into() }
        );
        assert_eq!(
            parse_target("mosh://box.lan:2200").unwrap(),
            MoshTarget { destination: "box.lan".into(), ssh_port: Some(2200), label: "box.lan".into() }
        );
        assert_eq!(
            parse_target("ssh://me@[2001:db8::1]:2222").unwrap(),
            MoshTarget { destination: "me@2001:db8::1".into(), ssh_port: Some(2222), label: "2001:db8::1".into() }
        );
        assert_eq!(
            parse_target("2001:db8::1").unwrap(),
            MoshTarget { destination: "2001:db8::1".into(), ssh_port: None, label: "2001:db8::1".into() }
        );

        for bad in [
            "",
            "   ",
            "-oProxyCommand=x",
            "host extra",
            "me@host:0",
            "me@host:99999",
            "me@host:abc",
            "http://host",
            "@host",
            "[::1",
            "ssh://host/path",
        ] {
            assert!(parse_target(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn build_argv_adds_ssh_port_unless_overridden_and_guards_with_double_dash() {
        let target = parse_target("me@10.0.0.7:2222").unwrap();
        assert_eq!(
            build_argv("mosh", &target, &s(&["--predict=never"]), &s(&["sh", "-lc", "true"])),
            s(&["mosh", "--ssh=ssh -p 2222", "--predict=never", "--", "me@10.0.0.7", "sh", "-lc", "true"])
        );

        // An explicit --ssh option from the caller wins over the parsed port.
        assert_eq!(
            build_argv("mosh", &target, &s(&["--ssh=ssh -p 2200 -i key"]), &[]),
            s(&["mosh", "--ssh=ssh -p 2200 -i key", "--", "me@10.0.0.7"])
        );
    }

    #[test]
    fn remote_script_contains_no_single_quotes_or_backslashes_for_cross_shell_safety() {
        assert!(!REMOTE_HCTUI_SCRIPT.contains('\''), "must stay clean under mosh's shell_quote");
        assert!(!REMOTE_HCTUI_SCRIPT.contains('\\'), "must stay clean under fish single-quote rules");
        let argv = remote_hctui_argv(Some("work")).unwrap();
        assert_eq!(argv.first().map(String::as_str), Some("sh"));
        assert_eq!(argv.last().map(String::as_str), Some("work"));
        assert!(remote_hctui_argv(Some("bad name")).is_err());
        assert!(remote_hctui_argv(Some("-bad")).is_err());
    }

    #[test]
    fn parse_cli_handles_local_mosh_session_extra_args_and_errors() {
        assert_eq!(parse_cli(&[]).unwrap(), Mode::Local { session: None });
        assert_eq!(parse_cli(&s(&["--help"])).unwrap(), Mode::Help);
        assert_eq!(parse_cli(&s(&["-V"])).unwrap(), Mode::Version);
        assert_eq!(parse_cli(&s(&["--commands"])).unwrap(), Mode::Commands);
        assert_eq!(parse_cli(&s(&["--session", "scratch"])).unwrap(), Mode::Local { session: Some("scratch".into()) });
        assert_eq!(
            parse_cli(&s(&["--mosh", "me@10.0.0.7:2222", "--session=work", "--", "-p", "60010"])).unwrap(),
            Mode::Mosh {
                target: MoshTarget {
                    destination: "me@10.0.0.7".into(),
                    ssh_port: Some(2222),
                    label: "10.0.0.7".into()
                },
                session: Some("work".into()),
                extra_args: s(&["-p", "60010"]),
            }
        );

        assert!(parse_cli(&s(&["--mosh"])).is_err());
        assert!(parse_cli(&s(&["--mosh", "-p"])).is_err());
        assert!(parse_cli(&s(&["--", "-p", "60010"])).is_err());
        assert!(parse_cli(&s(&["--bogus"])).is_err());
    }
}
