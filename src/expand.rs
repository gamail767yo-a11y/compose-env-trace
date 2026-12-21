//! Value interpolation for one Compose scalar. The caller provides all lookups;
//! nothing in this module executes commands, reads a shell, or logs a value.

/// A lookup that actually happened. No resolved value or fallback text is kept.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ref {
    pub key: String,
    /// `missing`, `empty`, or `nonempty`.
    pub state: &'static str,
    /// `value`, `default`, `alternative`, `empty` (alternative not taken),
    /// or `required` (lookup passed a required check).
    pub branch: &'static str,
}

const MAX_BYTES: usize = 1 << 20;
const MAX_DEPTH: usize = 32;
const MAX_REFS: usize = 4096;

fn name_start(b: u8) -> bool {
    b == b'_' || b.is_ascii_alphabetic()
}

fn name_continue(b: u8) -> bool {
    name_start(b) || b.is_ascii_digit()
}

/// Identify the matching brace before choosing an operand. Looking up names in
/// the operand here would incorrectly read dependencies of unselected branches.
fn closing_brace(word: &[u8], depth: usize) -> Result<usize, &'static str> {
    let mut nesting = 1;
    for (offset, b) in word.iter().enumerate() {
        match *b {
            b'{' => {
                nesting += 1;
                if depth + nesting > MAX_DEPTH {
                    return Err("interpolation nesting limit exceeded");
                }
            }
            b'}' => {
                nesting -= 1;
                if nesting == 0 {
                    return Ok(offset);
                }
            }
            _ => {}
        }
    }
    Err("unclosed braced interpolation")
}

struct Expansion<F> {
    lookup: F,
    out: String,
    refs: Vec<Ref>,
}

impl<F: Fn(&str) -> Option<String>> Expansion<F> {
    fn append(&mut self, piece: &str) -> Result<(), &'static str> {
        if piece.len() > MAX_BYTES - self.out.len() {
            return Err("expanded value exceeds size limit");
        }
        self.out.push_str(piece);
        Ok(())
    }

    fn scan(&mut self, text: &str, depth: usize) -> Result<(), &'static str> {
        let b = text.as_bytes();
        let mut pos = 0;
        while let Some(offset) = text[pos..].find('$') {
            self.append(&text[pos..pos + offset])?;
            pos += offset + 1;
            if b.get(pos) == Some(&b'$') {
                self.append("$")?;
                pos += 1;
                continue;
            }

            let braced = b.get(pos) == Some(&b'{');
            let start = pos + usize::from(braced);
            if !b.get(start).copied().is_some_and(name_start) {
                if braced {
                    return Err("invalid braced variable name");
                }
                self.append("$")?;
                continue;
            }
            pos = start + 1;
            while b.get(pos).copied().is_some_and(name_continue) {
                pos += 1;
            }
            let key = &text[start..pos];
            let mut op = None;
            let mut nonempty = false;
            let mut operand = "";
            if braced {
                match b.get(pos) {
                    None => return Err("unclosed braced interpolation"),
                    Some(b'}') => pos += 1,
                    _ => {
                        nonempty = b.get(pos) == Some(&b':');
                        pos += usize::from(nonempty);
                        op = b.get(pos).copied();
                        if !matches!(op, Some(b'-' | b'+' | b'?')) {
                            return Err("unsupported interpolation operator");
                        }
                        pos += 1;
                        let end = pos + closing_brace(&b[pos..], depth)?;
                        operand = &text[pos..end];
                        pos = end + 1;
                    }
                }
            }

            if self.refs.len() >= MAX_REFS {
                return Err("interpolation reference limit exceeded");
            }
            let value = (self.lookup)(key);
            let state = match value.as_deref() {
                None => "missing",
                Some("") => "empty",
                Some(_) => "nonempty",
            };
            let present = value.is_some() && (!nonempty || state == "nonempty");
            let branch = match op {
                Some(b'-') if !present => "default",
                Some(b'+') if present => "alternative",
                Some(b'+') => "empty",
                Some(b'?') if !present => {
                    // Never resolve or echo a custom error message: it can contain a secret.
                    return Err("required interpolation variable is unavailable");
                }
                Some(b'?') => "required",
                _ => "value",
            };
            self.refs.push(Ref {
                key: key.to_owned(),
                state,
                branch,
            });
            match branch {
                "default" | "alternative" => self.scan(operand, depth + 1)?,
                "empty" => {}
                _ => self.append(value.as_deref().unwrap_or(""))?,
            }
        }
        self.append(&text[pos..])
    }
}

/// Evaluate a Compose scalar once, returning its private value and the ordered
/// lookup trace. `None` means unset; `Some("")` means set but empty.
/// Display only trace metadata, never the first item of the result.
pub fn expand(
    value: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<(String, Vec<Ref>), String> {
    if value.len() > MAX_BYTES {
        return Err("interpolation input exceeds size limit".to_owned());
    }
    let mut e = Expansion {
        lookup,
        out: String::new(),
        refs: vec![],
    };
    e.scan(value, 0)?;
    Ok((e.out, e.refs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(name: &str) -> Option<String> {
        match name {
            "SET" => Some("private value".into()),
            "EMPTY" => Some(String::new()),
            "INDIRECT" => Some("$SET".into()),
            _ => None,
        }
    }

    #[test]
    fn literal_dollars_ascii_names_and_unicode() {
        let (out, refs) = expand("цена $$5, ${SET}💡 $EMPTY! $9 $é $ ${MISSING}", lookup).unwrap();
        assert_eq!(out, "цена $5, private value💡 ! $9 $é $ ");
        let states: Vec<_> = refs
            .iter()
            .map(|r| (r.key.as_str(), r.state, r.branch))
            .collect();
        assert_eq!(
            states,
            [
                ("SET", "nonempty", "value"),
                ("EMPTY", "empty", "value"),
                ("MISSING", "missing", "value"),
            ]
        );
    }

    #[test]
    fn fallback_matrix() {
        let names = ["MISSING", "EMPTY", "SET"];
        for (op, expected) in [
            ("-", ["word", "", "private value"]),
            (":-", ["word", "word", "private value"]),
            ("+", ["", "word", "word"]),
            (":+", ["", "", "word"]),
        ] {
            for (name, expected) in names.into_iter().zip(expected) {
                let template = format!("${{{name}{op}word}}");
                assert_eq!(expand(&template, lookup).unwrap().0, expected);
            }
        }
    }

    #[test]
    fn required_operators_and_static_errors() {
        assert_eq!(
            expand("${EMPTY?x}", lookup).unwrap().1[0].branch,
            "required"
        );
        for value in ["${EMPTY:?supersecret}", "${MISSING?supersecret}"] {
            assert_eq!(
                expand(value, lookup).unwrap_err(),
                "required interpolation variable is unavailable"
            );
        }
        assert_eq!(
            expand("${SET:?message}", lookup).unwrap().0,
            "private value"
        );
    }

    #[test]
    fn only_selected_nested_branches_are_traced() {
        let (out, refs) = expand(
            "${MISSING:-${SET:+x$EMPTY}} ${SET:-${MISSING:?secret}}",
            lookup,
        )
        .unwrap();
        assert_eq!(out, "x private value");
        let branches: Vec<_> = refs.iter().map(|r| r.branch).collect();
        assert_eq!(branches, ["default", "alternative", "value", "value"]);
        assert_eq!(
            expand("${EMPTY:+$SET}", lookup).unwrap().1[0].branch,
            "empty"
        );
        assert!(!format!("{refs:?}").contains("private value"));
    }

    #[test]
    fn escaped_text_and_dollars_in_fetched_values_are_literal() {
        let (out, refs) = expand("${MISSING:-$${SET}} $$SET $INDIRECT", lookup).unwrap();
        assert_eq!(out, "${SET} $SET $SET");
        assert_eq!(refs.len(), 2);
        assert_eq!(
            expand("${SET:-$${SET}}", lookup).unwrap().0,
            "private value"
        );
    }

    #[test]
    fn invalid_or_unsupported_syntax_does_not_echo_raw_input() {
        for text in [
            "${",
            "${}",
            "${3private}",
            "${X/private/word}",
            "${X:-private",
        ] {
            let err = expand(text, lookup).unwrap_err();
            assert!(!err.contains("private"));
        }
    }

    #[test]
    fn sizes_nesting_and_number_of_references_are_bounded() {
        let deep = "${X:-".repeat(MAX_DEPTH + 1) + &"}".repeat(MAX_DEPTH + 1);
        assert!(expand(&deep, lookup).is_err());
        assert!(expand(&"a".repeat(MAX_BYTES + 1), lookup).is_err());
        assert!(expand("$X$X", |_| Some("z".repeat(MAX_BYTES))).is_err());
        assert!(expand(&"$X ".repeat(MAX_REFS + 1), lookup).is_err());
    }
}
