//! Reading `.env` files: which file names count, and how their contents parse.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvKind {
    /// Holds real values, e.g. `.env` or `.env.local`.
    Real,
    /// Committed list of keys, e.g. `.env.example`.
    Template,
}

const TEMPLATE_WORDS: [&str; 5] = ["example", "sample", "template", "dist", "defaults"];
/// Editor leftovers, and dotenv's vault, which is already encrypted.
const IGNORED_WORDS: [&str; 7] = ["swp", "swo", "swx", "tmp", "lock", "vault", "crswap"];

/// `None` when the name is not an env file. `.envrc` is a shell script, so it is left out.
pub fn classify(file_name: &str) -> Option<EnvKind> {
    if file_name == ".env" {
        return Some(EnvKind::Real);
    }
    let rest = file_name.strip_prefix(".env.")?;
    if rest.is_empty() || rest.ends_with('~') {
        return None;
    }
    let mut words = rest.split('.').map(str::to_ascii_lowercase);
    if words.clone().any(|w| IGNORED_WORDS.contains(&w.as_str())) {
        return None;
    }
    if words.any(|w| TEMPLATE_WORDS.contains(&w.as_str())) {
        return Some(EnvKind::Template);
    }
    Some(EnvKind::Real)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub value: String,
}

/// Parses env text. A repeated key keeps its first position and its last value.
pub fn parse(text: &str) -> Vec<Entry> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries: Vec<Entry> = Vec::new();
    let mut rest = text;

    while !rest.is_empty() {
        let (line, after_line) = split_line(rest);
        let Some((key, raw_value)) = split_assignment(line) else {
            rest = after_line;
            continue;
        };

        let quote = raw_value
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'));
        let quoted = quote.and_then(|q| {
            // A quoted value may run over several lines, so search from here to the end of the file.
            let start = offset_in(rest, raw_value) + 1;
            read_quoted(&rest[start..], q).map(|(value, used)| (value, start + used))
        });

        let value = match quoted {
            Some((value, end)) => {
                rest = split_line(&rest[end..]).1;
                value
            }
            None => {
                rest = after_line;
                strip_comment(raw_value).to_string()
            }
        };

        match entries.iter_mut().find(|e| e.key == key) {
            Some(entry) => entry.value = value,
            None => entries.push(Entry {
                key: key.to_string(),
                value,
            }),
        }
    }
    entries
}

/// Env text that reads back as exactly these values.
pub fn write(entries: &[Entry]) -> String {
    let lines = entries
        .iter()
        .map(|e| format!("{}={}\n", e.key, quoted(&e.value)));
    lines.collect()
}

/// Escapes only as a last resort, because not every tool understands them.
fn quoted(value: &str) -> String {
    let is_special =
        |c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '`' | '#' | '$' | '\\');
    if !value.contains(is_special) {
        return value.to_string();
    }
    let reads_back = |text: &String| parse(&format!("K={text}")).iter().any(|e| e.value == value);
    let mut simple = ['\'', '"', '`']
        .map(|q| format!("{q}{value}{q}"))
        .into_iter();
    simple.find(reads_back).unwrap_or_else(|| {
        let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{}\"", escaped.replace('$', "\\$"))
    })
}

fn split_line(text: &str) -> (&str, &str) {
    match text.find('\n') {
        Some(i) => (text[..i].trim_end_matches('\r'), &text[i + 1..]),
        None => (text, ""),
    }
}

fn split_assignment(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    let line = match line.strip_prefix("export") {
        Some(after) if after.starts_with([' ', '\t']) => after.trim_start(),
        _ => line,
    };
    let (key, value) = line.split_once('=')?;
    let key = key.trim_end();
    let valid = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    if !valid {
        return None;
    }
    // Keep one leading space so that `KEY= # note` still reads as a comment.
    let trimmed = value.trim_start();
    if trimmed.starts_with('#') && trimmed.len() < value.len() {
        return Some((key, ""));
    }
    Some((key, trimmed))
}

/// Returns the value and how many bytes were used, closing quote included.
fn read_quoted(text: &str, quote: char) -> Option<(String, usize)> {
    let mut value = String::new();
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        if c == quote {
            return Some((value, i + c.len_utf8()));
        }
        if c == '\\' && quote == '"' {
            match chars.next() {
                Some((_, 'n')) => value.push('\n'),
                Some((_, 'r')) => value.push('\r'),
                Some((_, 't')) => value.push('\t'),
                Some((_, next @ ('"' | '\\' | '$'))) => value.push(next),
                Some((_, next)) => {
                    value.push('\\');
                    value.push(next);
                }
                None => return None,
            }
            continue;
        }
        value.push(c);
    }
    None
}

/// `#` starts a comment only after whitespace, so `COLOR=#fff` and URL fragments survive.
fn strip_comment(value: &str) -> &str {
    let mut previous_is_space = false;
    for (i, c) in value.char_indices() {
        if c == '#' && previous_is_space {
            return value[..i].trim_end();
        }
        previous_is_space = c.is_whitespace();
    }
    value.trim_end()
}

fn offset_in(outer: &str, inner: &str) -> usize {
    inner.as_ptr() as usize - outer.as_ptr() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(text: &str) -> Vec<(String, String)> {
        parse(text).into_iter().map(|e| (e.key, e.value)).collect()
    }
    fn one(text: &str) -> String {
        let entries = parse(text);
        assert_eq!(entries.len(), 1, "{entries:?}");
        entries[0].value.clone()
    }

    #[test]
    fn recognises_env_file_names() {
        for name in [
            ".env",
            ".env.local",
            ".env.production",
            ".env.production.local",
        ] {
            assert_eq!(classify(name), Some(EnvKind::Real), "{name}");
        }
        for name in [
            ".env.example",
            ".env.sample",
            ".env.local.example",
            ".env.dist",
        ] {
            assert_eq!(classify(name), Some(EnvKind::Template), "{name}");
        }
        for name in [
            ".envrc",
            "env",
            ".env.swp",
            ".env.vault",
            ".env.local~",
            ".env.",
            "a.env",
        ] {
            assert_eq!(classify(name), None, "{name}");
        }
    }

    #[test]
    fn parses_plain_lines_comments_and_export() {
        let text = "# header\n\nA=1\n  B = two words  \nexport C=3\r\nnot a line\n1 2=3\nD=\n";
        let expected = [("A", "1"), ("B", "two words"), ("C", "3"), ("D", "")];
        assert_eq!(
            pairs(text),
            expected.map(|(k, v)| (k.to_string(), v.to_string()))
        );
    }

    #[test]
    fn keeps_hash_unless_it_is_a_comment() {
        assert_eq!(one("A=value # note"), "value");
        assert_eq!(one("A= # note"), "");
        assert_eq!(one("A=#fff"), "#fff");
        assert_eq!(one("A=https://x.test/#top"), "https://x.test/#top");
        assert_eq!(one("A=\"a # b\" # note"), "a # b");
    }

    #[test]
    fn handles_quotes_and_multiline_values() {
        assert_eq!(one(r#"A="line\nnext \"q\"""#), "line\nnext \"q\"");
        assert_eq!(one(r"A='raw\n'"), r"raw\n");
        let text = "KEY=\"-----BEGIN\nabc=\n-----END\"\nNEXT=1";
        assert_eq!(
            pairs(text),
            [
                ("KEY".to_string(), "-----BEGIN\nabc=\n-----END".to_string()),
                ("NEXT".to_string(), "1".to_string())
            ]
        );
    }

    #[test]
    fn unclosed_quote_does_not_swallow_the_rest() {
        assert_eq!(
            pairs("A=\"oops\nB=2"),
            [
                ("A".to_string(), "\"oops".to_string()),
                ("B".to_string(), "2".to_string())
            ]
        );
    }

    #[test]
    fn last_duplicate_wins_and_values_keep_equals_signs() {
        assert_eq!(
            pairs("A=1\nB=x=y==\nA=3"),
            [
                ("A".to_string(), "3".to_string()),
                ("B".to_string(), "x=y==".to_string())
            ]
        );
    }

    #[test]
    fn written_values_read_back_the_same() {
        let values = [
            "",
            "plain",
            "postgres://a:b@host/db?x=1&y=2",
            "two words",
            " spaces around ",
            "#fff # not a comment",
            "it's",
            "say \"hi\"",
            "it's \"both\"",
            "'\"` $HOME \\n",
            "ends with \\",
            "-----BEGIN\nabc=\n-----END\n",
            "tab\tand\r\nwindows",
            "$PRICE",
            "☕",
        ];
        let entry = |(i, value): (usize, &&str)| Entry {
            key: format!("K{i}"),
            value: value.to_string(),
        };
        let entries: Vec<Entry> = values.iter().enumerate().map(entry).collect();
        assert_eq!(parse(&write(&entries)), entries);
        assert_eq!(quoted("two words"), "'two words'");
        assert_eq!(quoted("a=b"), "a=b");
    }

    #[test]
    fn accepts_bom_and_non_ascii_values() {
        assert_eq!(one("\u{feff}A=\"héllo ☕\""), "héllo ☕");
    }
}
