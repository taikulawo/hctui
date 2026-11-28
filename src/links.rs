//! Links in terminal text: a terminal address (`t7`, `vps/t7`) or a URL under
//! the pointer, for a ctrl-click to peek or open. Pure text scanning, so it
//! tests without a terminal; opening is the only IO.

/// The address-shaped word at byte `at` in `text`, as a terminal address may
/// be written: letters, digits, `-`, `_`, `/` and `.`, with surrounding dots
/// trimmed. None when `at` isn't inside such a word.
pub fn word(text: &str, at: usize) -> Option<std::ops::Range<usize>> {
    let allowed = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '/' | '.');
    if !text.get(at..)?.chars().next().is_some_and(allowed) {
        return None;
    }
    let start = text[..at].char_indices().rev().find(|(_, c)| !allowed(*c)).map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[at..].char_indices().find(|(_, c)| !allowed(*c)).map_or(text.len(), |(i, _)| at + i);
    let raw = &text[start..end];
    let lead = raw.len() - raw.trim_start_matches('.').len();
    let trimmed = raw.trim_matches('.');
    if trimmed.is_empty() {
        return None;
    }
    Some(start + lead..start + lead + trimmed.len())
}

/// The URL at byte `at`, if the text there is one: a scheme this window opens,
/// then no spaces, with trailing punctuation trimmed.
pub fn url(text: &str, at: usize) -> Option<std::ops::Range<usize>> {
    const SCHEMES: &[&str] = &["https://", "http://", "mailto:", "ftp://", "file://", "ssh://", "git://"];
    let is_link = |c: char| !c.is_whitespace() && !matches!(c, '<' | '>' | '"' | '`');
    if !text.get(at..)?.chars().next().is_some_and(is_link) {
        return None;
    }
    let start = text[..at].char_indices().rev().find(|(_, c)| !is_link(*c)).map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[at..].char_indices().find(|(_, c)| !is_link(*c)).map_or(text.len(), |(i, _)| at + i);
    let candidate = &text[start..end];
    let scheme_len = SCHEMES.iter().find(|s| candidate.starts_with(**s))?.len();
    // A URL with no host after its scheme isn't one.
    if candidate.len() <= scheme_len {
        return None;
    }
    // Trim trailing punctuation a sentence leaves on a link.
    let trimmed = candidate.trim_end_matches(['.', ',', ';', ':', ')', ']', '}']);
    if trimmed.len() <= scheme_len {
        return None;
    }
    Some(start..start + trimmed.len())
}

/// The file path at byte `at`: a run with a `/` or a known extension, so a
/// plain word isn't taken for one. `src/main.rs`, `./notes.md`, `/etc/hosts`
/// and `a/b` all qualify. None otherwise.
pub fn path(text: &str, at: usize) -> Option<std::ops::Range<usize>> {
    const EXTENSIONS: &[&str] = &[
        "rs", "md", "toml", "json", "yaml", "yml", "js", "ts", "tsx", "jsx", "py", "go", "c", "h", "cc", "cpp", "hpp", "sh",
        "fish", "zsh", "bash", "html", "css", "scss", "sql", "lock", "txt", "log", "conf", "ini", "cfg", "env", "gitignore",
        "png", "jpg", "jpeg", "gif", "svg", "pdf", "zip", "tar", "gz",
    ];
    let is_path = |c: char| !c.is_whitespace() && !matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':' | '<' | '>');
    if !text.get(at..)?.chars().next().is_some_and(is_path) {
        return None;
    }
    let start = text[..at].char_indices().rev().find(|(_, c)| !is_path(*c)).map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[at..].char_indices().find(|(_, c)| !is_path(*c)).map_or(text.len(), |(i, _)| at + i);
    // A URL is not a path, even though it has slashes and dots: its run
    // starts after the scheme's `:` with `//`.
    let run = &text[start..end];
    if run.starts_with("//") || run.contains("://") {
        return None;
    }
    // Trailing punctuation a sentence leaves on a path, and a `:12` line suffix.
    let mut raw = &text[start..end];
    raw = raw.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    if let Some((before, after)) = raw.rsplit_once(':')
        && after.chars().all(|c| c.is_ascii_digit())
        && !after.is_empty()
    {
        raw = before;
    }
    let trimmed = raw.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    let extension = trimmed.rsplit_once('.').map(|(_, e)| e).filter(|e| EXTENSIONS.contains(e));
    let has_slash = trimmed.contains('/');
    if trimmed.is_empty() || !(has_slash || extension.is_some()) {
        return None;
    }
    Some(start..start + trimmed.len())
}

/// A bare address resolves against the terminal it was clicked in: `t7` on
/// `vps` is `vps/t7`, while `vps/t7` stays itself. Returns the address when a
/// live terminal has it.
pub fn resolve_address<'a>(word: &str, source: &str, live: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let address = if word.contains('/') {
        word.to_owned()
    } else {
        match source.split_once('/') {
            Some((machine, _)) => format!("{machine}/{word}"),
            None => word.to_owned(),
        }
    };
    live.into_iter().any(|a| a == address).then_some(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_the_address_shaped_run_under_the_pointer() {
        let text = "see vps/t7 for it";
        let at = text.find("vps").unwrap();
        assert_eq!(&text[word(text, at).unwrap()], "vps/t7");
        // Surrounding dots are trimmed.
        let dotted = "run .t3. now";
        let at = dotted.find("t3").unwrap();
        assert_eq!(&dotted[word(dotted, at).unwrap()], "t3");
        // A space is not part of a word.
        assert_eq!(word("hello world", 0), Some(0..5));
        assert_eq!(word("hello world", 5), None, "the space is not in a word");
    }

    #[test]
    fn a_url_is_found_with_its_scheme_and_trailing_punctuation_trimmed() {
        let text = "see https://example.com/x, then more";
        let at = text.find("example").unwrap();
        assert_eq!(&text[url(text, at).unwrap()], "https://example.com/x");
        assert_eq!(url("not a url", 0), None);
        assert_eq!(url("https://", 0), None, "a scheme with no host is not a URL");
    }

    #[test]
    fn a_file_path_is_found_by_its_slash_or_its_extension() {
        let text = "opened src/main.rs and notes.md, see /etc/hosts";
        let at = text.find("main").unwrap();
        assert_eq!(&text[path(text, at).unwrap()], "src/main.rs");
        let at = text.find("notes").unwrap();
        assert_eq!(&text[path(text, at).unwrap()], "notes.md");
        let at = text.find("etc").unwrap();
        assert_eq!(&text[path(text, at).unwrap()], "/etc/hosts");
        // A plain word, a sentence's punctuation, and a line suffix.
        assert_eq!(path("hello world", 0), None);
        assert_eq!(&text[path(text, text.find("notes").unwrap()).unwrap()], "notes.md", "the comma is trimmed");
        let line = "at src/lib.rs:42 there";
        let at = line.find("lib").unwrap();
        assert_eq!(&line[path(line, at).unwrap()], "src/lib.rs", "a :line suffix is left off");
        assert_eq!(path("https://example.com", 8), None, "a URL is not a path");
    }

    #[test]
    fn a_bare_address_resolves_against_its_terminals_machine() {
        let live = ["t7", "vps/t7", "box/t2"];
        assert_eq!(resolve_address("t7", "t1", live), Some("t7".into()), "here");
        assert_eq!(resolve_address("t7", "vps/t1", live), Some("vps/t7".into()), "on the same machine");
        assert_eq!(resolve_address("box/t2", "t1", live), Some("box/t2".into()), "a full address stays");
        assert_eq!(resolve_address("t9", "t1", live), None, "not a live terminal");
    }
}
