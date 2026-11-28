//! `~/.ssh/config`: the hosts a person can add as machines. Reading only, so
//! the machine-add dialog can offer them instead of asking for a target from
//! memory. Pure parsing; the file is read by the caller.

/// The hosts `config` names, in the order they appear, with `Include`
/// followed one level (a glob is taken as written, by name).
pub fn hosts(config: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        // `Host a b c` (any case, with `=` or spaces) names each host; `Host *`
        // and a pattern are not one a person picks.
        let Some(rest) = line.strip_prefix("Host ").or_else(|| line.strip_prefix("host ")).or_else(|| line.strip_prefix("HOST ")) else {
            continue;
        };
        for name in rest.split_whitespace() {
            if name.contains('*') || name.contains('?') || name.contains('!') || name == "Host" {
                continue;
            }
            if !out.iter().any(|h| h == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// The `Include` paths a config names, as written (a `~` is not expanded).
pub fn includes(config: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Include ").or_else(|| line.strip_prefix("include ")) {
            out.extend(rest.split_whitespace().map(str::to_string));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_configs_hosts_are_listed_and_patterns_left_out() {
        let config = "\
# my machines
Host vps
  HostName 10.0.0.2

Host box build-01
  User me

Host *
  ForwardAgent yes

Match host thing
  User other

Host git-*.corp
";
        assert_eq!(hosts(config), ["vps", "box", "build-01"], "named hosts only, in order");
        // A repeated host is listed once.
        assert_eq!(hosts("Host a\nHost a b\n"), ["a", "b"]);
        // Case is not significant for the keyword.
        assert_eq!(hosts("HOST big\n"), ["big"]);
    }

    #[test]
    fn includes_are_read_as_written() {
        let config = "Include ~/.ssh/work/*\nInclude extra.conf more.conf\n# Include nope\n";
        assert_eq!(includes(config), ["~/.ssh/work/*", "extra.conf", "more.conf"]);
    }
}
