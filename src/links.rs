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
    fn a_bare_address_resolves_against_its_terminals_machine() {
        let live = ["t7", "vps/t7", "box/t2"];
        assert_eq!(resolve_address("t7", "t1", live), Some("t7".into()), "here");
        assert_eq!(resolve_address("t7", "vps/t1", live), Some("vps/t7".into()), "on the same machine");
        assert_eq!(resolve_address("box/t2", "t1", live), Some("box/t2".into()), "a full address stays");
        assert_eq!(resolve_address("t9", "t1", live), None, "not a live terminal");
    }
}
