//! Tool and server names as words, for every adapter.

/// An identifier as a short sentence: `Web fetch` for `WebFetch`, `List pull requests` for
/// `list_pull_requests`. Text that isn't one identifier (a path, a title) is left alone.
pub fn humanize(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let identifier = chars.first().is_some_and(char::is_ascii_alphabetic)
        && chars
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-');
    if !identifier {
        return text.to_string();
    }
    let mut spaced = String::new();
    for (index, &c) in chars.iter().enumerate() {
        let previous = index.checked_sub(1).map(|at| chars[at]);
        let next = chars.get(index + 1);
        let lower_then_upper = previous
            .is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit())
            && c.is_ascii_uppercase();
        let acronym_then_word = previous.is_some_and(|p| p.is_ascii_uppercase())
            && c.is_ascii_uppercase()
            && next.is_some_and(char::is_ascii_lowercase);
        if lower_then_upper || acronym_then_word {
            spaced.push(' ');
        }
        spaced.push(c);
    }
    let words: Vec<String> = spaced
        .split([' ', '_', '-'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let acronym = word.len() >= 2
                && word
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
            if acronym {
                word.to_string()
            } else {
                word.to_lowercase()
            }
        })
        .collect();
    let mut sentence = words.join(" ");
    if let Some(first) = sentence.get(..1) {
        sentence = first.to_uppercase() + &sentence[1..];
    }
    sentence
}

/// The end of what a tool printed. The end is what's kept, and every tool result is stored with
/// the thread, so it's capped.
pub fn output_tail(text: &str) -> Option<String> {
    const LIMIT: usize = 8 * 1024;
    let text = text.trim_end();
    if text.is_empty() {
        return None;
    }
    let mut start = text.len().saturating_sub(LIMIT);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    Some(text[start..].to_string())
}
