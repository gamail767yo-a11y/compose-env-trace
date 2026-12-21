//! Ordered declarations from the one-line subset of Docker Compose dotenv.
//!
//! Values are deliberately omitted from Debug output and diagnostics.
//! Multiline quotes, octal escapes, and non-portable names are rejected.
//! Reference: <https://docs.docker.com/compose/how-tos/environment-variables/variable-interpolation/#env-file-syntax>

use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    /// None is a bare name; Some("") is an explicit assignment to empty.
    pub value: Option<String>,
    pub line: usize,
    /// True for unquoted/double-quoted values, false for literal/raw/bare values.
    pub interpolate: bool,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("key", &self.key)
            .field("line", &self.line)
            .field("interpolate", &self.interpolate)
            .finish_non_exhaustive()
    }
}

fn diagnostic(code: &'static str, line: usize) -> String {
    format!("{code} (line {line})")
}

fn is_padding(c: char) -> bool {
    matches!(c, ' ' | '\t')
}

fn parse_quoted(value: &str, line: usize) -> Result<(String, bool), String> {
    // Caller checks that the first byte is an ASCII quote.
    let quote = value.as_bytes()[0] as char;
    let mut chars = value[1..].chars();
    let mut result = String::new();
    while let Some(c) = chars.next() {
        if c == quote {
            let trailing = chars.as_str().trim_start_matches(is_padding);
            if !trailing.is_empty() && !trailing.starts_with('#') {
                return Err(diagnostic("unexpected text after closing quote", line));
            }
            return Ok((result, quote == '"'));
        }
        if c != '\\' {
            result.push(c);
            continue;
        }
        let next = match chars.next() {
            Some(next) => next,
            None => break,
        };
        if next == quote {
            result.push(quote);
        } else if quote == '\'' {
            result.push('\\');
            result.push(next);
        } else {
            match next {
                'n' => result.push('\n'),
                't' => result.push('\t'),
                'r' => result.push('\r'),
                'a' => result.push('\x07'),
                'b' => result.push('\x08'),
                'f' => result.push('\x0c'),
                'v' => result.push('\x0b'),
                '\\' => result.push('\\'),
                // The interpolation layer interprets $$ as one literal dollar.
                '$' => result.push_str("$$"),
                '0' => return Err(diagnostic("unsupported octal escape", line)),
                other => {
                    result.push('\\');
                    result.push(other);
                }
            }
        }
    }
    Err(diagnostic("unterminated or multiline quote", line))
}

/// Parse source without I/O or expansion. Duplicates stay in declaration order.
///
/// Raw mode supports explicit KEY=value lines; all bytes after '=' are kept
/// literally except the line terminator. Bare names in raw format are not modeled.
pub fn parse_dotenv(text: &str, raw: bool) -> Result<Vec<Entry>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut entries = Vec::new();
    for (offset, source) in text.lines().enumerate() {
        let line = offset + 1;
        let mut source = source.trim_start_matches(is_padding);
        if source.is_empty() || source.starts_with('#') {
            continue;
        }
        if source.contains('\0') || source.contains('\r') {
            return Err(diagnostic("invalid control character", line));
        }
        if !raw {
            if let Some(rest) = source.strip_prefix("export") {
                if rest.starts_with(is_padding) {
                    source = rest.trim_start_matches(is_padding);
                }
            }
        }
        // Names are a portable ASCII subset; slicing at this byte count is safe.
        let name_len = source
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
            .count();
        let (name, rest) = source.split_at(name_len);
        if name.is_empty() || name.as_bytes()[0].is_ascii_digit() {
            return Err(diagnostic("unsupported variable name", line));
        }
        let (value, interpolate) = if raw {
            let value = rest
                .strip_prefix('=')
                .ok_or_else(|| diagnostic("raw mode requires KEY=value", line))?;
            (Some(value.to_owned()), false)
        } else {
            let rest = rest.trim_start_matches(is_padding);
            if rest.is_empty() {
                (None, false)
            } else {
                let value = rest
                    .strip_prefix('=')
                    .or_else(|| rest.strip_prefix(':'))
                    .ok_or_else(|| diagnostic("unsupported assignment", line))?
                    .trim_start_matches(is_padding);
                if value.starts_with('\'') || value.starts_with('"') {
                    let (parsed, interpolate) = parse_quoted(value, line)?;
                    (Some(parsed), interpolate)
                } else {
                    // Compose-go trims delimiter padding first, then removes ' #'.
                    // Thus KEY=#tag and KEY= #tag both denote literal '#tag'.
                    let (before, _) = value.split_once(" #").unwrap_or((value, ""));
                    (Some(before.trim_end_matches(is_padding).to_owned()), true)
                }
            }
        };
        entries.push(Entry {
            key: name.to_owned(),
            value,
            line,
            interpolate,
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_line_numbers_duplicates_and_bare_vs_empty() {
        let entries = parse_dotenv(
            "\u{feff} # comment\r\n\r\nexport X = café\r\n X:\r\nX",
            false,
        )
        .unwrap();
        let rows: Vec<_> = entries
            .iter()
            .map(|e| (e.key.as_str(), e.value.as_deref(), e.line, e.interpolate))
            .collect();
        assert_eq!(
            rows,
            [
                ("X", Some("café"), 3, true),
                ("X", Some(""), 4, true),
                ("X", None, 5, false)
            ]
        );
    }

    #[test]
    fn handles_hashes_and_equal_signs() {
        let entries = parse_dotenv(
            "A=a=b#c # comment\nB=#tag\nC= #tag\nD=\" # ok \" # trailing",
            false,
        )
        .unwrap();
        let values: Vec<_> = entries
            .iter()
            .map(|e| e.value.as_deref().unwrap())
            .collect();
        assert_eq!(values, ["a=b#c", "#tag", "#tag", " # ok "]);
    }

    #[test]
    fn quote_controls_interpolation_and_escapes() {
        let entries = parse_dotenv(
            r#"A='It\'s ${X} and \t'
B="a\tb\nc\rd\\e\"f\$VAR \q"
C=one\ttwo"#,
            false,
        )
        .unwrap();
        assert!(!entries[0].interpolate);
        assert_eq!(entries[0].value.as_deref(), Some(r"It's ${X} and \t"));
        assert!(entries[1].interpolate);
        assert_eq!(
            entries[1].value.as_deref(),
            Some("a\tb\nc\rd\\e\"f$$VAR \\q")
        );
        assert_eq!(entries[2].value.as_deref(), Some(r"one\ttwo"));
    }

    #[test]
    fn raw_is_not_default_format_with_interpolation_turned_off() {
        let entries = parse_dotenv("  # comment\r\n  A= \"${X}\" # keep \r\nB=", true).unwrap();
        assert!(!entries[0].interpolate);
        assert_eq!(entries[0].value.as_deref(), Some(" \"${X}\" # keep "));
        assert_eq!(entries[0].line, 2);
        assert_eq!(entries[1].value.as_deref(), Some(""));
        for unsupported in ["X", "export X=x", "X : x", "X = x"] {
            assert!(parse_dotenv(unsupported, true).is_err());
        }
    }

    #[test]
    fn rejects_unknown_syntax_without_leaking_original_line() {
        for text in [
            "=sensitive",
            "123=sensitive",
            "A B=sensitive",
            "A='sensitive",
            "A=\"sensitive\" extra",
            "A=\0sensitive",
            "A='sensitive\ncontinued'",
            r#"A="sensitive\0123""#,
        ] {
            let msg = parse_dotenv(&format!("# comment\n{text}"), false).unwrap_err();
            assert!(msg.contains("line 2"));
            assert!(!msg.contains("sensitive"));
        }
    }

    #[test]
    fn debug_does_not_expose_values() {
        let entries = parse_dotenv("TOKEN=sensitive", false).unwrap();
        assert!(!format!("{entries:?}").contains("sensitive"));
    }
}
