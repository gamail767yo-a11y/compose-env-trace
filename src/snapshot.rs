//! Offline comparison of redacted single-trace JSON. Only known metadata is
//! projected from a snapshot; other fields cannot affect or appear in a diff.

use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ROWS: usize = 8192;
const MAX_NAME_BYTES: usize = 1024;
const MAX_FILE_LABEL_BYTES: usize = 4096;
const BAD_SCHEMA: &str = "expected a valid v1 single-trace snapshot";
const BAD_FILE: &str = "expected a local regular snapshot file of at most 4 MiB";

#[derive(PartialEq, Eq)]
struct Source<'a> {
    source: &'a str,
    state: &'a str,
    file: Option<&'a str>,
    line: Option<u64>,
}

#[derive(PartialEq, Eq)]
struct Candidate<'a> {
    provenance: Source<'a>,
    selected: bool,
}

#[derive(PartialEq, Eq)]
struct Reference<'a> {
    provenance: Source<'a>,
    key: &'a str,
    branch: &'a str,
    shadowed: Vec<Source<'a>>,
}

struct Snapshot<'a> {
    service: &'a str,
    key: &'a str,
    state: &'a str,
    container: Vec<Candidate<'a>>,
    interpolation: Vec<Reference<'a>>,
}

fn read(path: &Path) -> Result<Value, &'static str> {
    let valid_path = path.to_str().is_some_and(|s| {
        !s.is_empty()
            && s != "-"
            && !s.contains("://")
            && !s.starts_with("//")
            && !s.starts_with("\\\\")
            && !s.chars().any(char::is_control)
    });
    if !valid_path {
        return Err(BAD_FILE);
    }
    // Inspect first so that a FIFO is rejected before opening it.
    let metadata = fs::symlink_metadata(path).map_err(|_| BAD_FILE)?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return Err(BAD_FILE);
    }
    let file = File::open(path).map_err(|_| BAD_FILE)?;
    let metadata = file.metadata().map_err(|_| BAD_FILE)?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return Err(BAD_FILE);
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| BAD_FILE)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(BAD_FILE);
    }
    serde_json::from_slice(&bytes).map_err(|_| "snapshot must contain valid JSON")
}

fn string<'a>(row: &'a Value, key: &str) -> Result<&'a str, &'static str> {
    row.get(key).and_then(Value::as_str).ok_or(BAD_SCHEMA)
}

fn rows(row: &Value) -> Result<&[Value], &'static str> {
    row.as_array()
        .filter(|items| items.len() <= MAX_ROWS)
        .map(Vec::as_slice)
        .ok_or(BAD_SCHEMA)
}

fn identifier(name: &str, service: bool) -> bool {
    let mut bytes = name.bytes();
    name.len() <= MAX_NAME_BYTES
        && bytes.next().is_some_and(|byte| {
            byte.is_ascii_alphabetic()
                || if service {
                    byte.is_ascii_digit()
                } else {
                    byte == b'_'
                }
        })
        && bytes.all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'_' || (service && matches!(byte, b'.' | b'-'))
        })
}

fn state(row: &Value) -> Result<&str, &'static str> {
    match string(row, "state")? {
        value @ ("missing" | "empty" | "nonempty") => Ok(value),
        _ => Err(BAD_SCHEMA),
    }
}

fn source(row: &Value) -> Result<Source<'_>, &'static str> {
    let source = string(row, "source")?;
    if !matches!(
        source,
        "environment"
            | "service-env-file"
            | "cli-env-file"
            | "pwd-dotenv"
            | "project-dotenv"
            | "shell"
            | "unset"
    ) {
        return Err(BAD_SCHEMA);
    }
    let file = row
        .get("file")
        .map(|value| {
            value
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= MAX_FILE_LABEL_BYTES
                        && (s == &"<source>"
                            || s.chars()
                                .all(|c| c.is_alphanumeric() || " /_.,-".contains(c)))
                })
                .ok_or(BAD_SCHEMA)
        })
        .transpose()?;
    let line = row
        .get("line")
        .map(|value| value.as_u64().filter(|n| *n > 0).ok_or(BAD_SCHEMA))
        .transpose()?;
    Ok(Source {
        source,
        state: state(row)?,
        file,
        line,
    })
}

fn candidate(row: &Value) -> Result<Candidate<'_>, &'static str> {
    Ok(Candidate {
        provenance: source(row)?,
        selected: row
            .get("selected")
            .and_then(Value::as_bool)
            .ok_or(BAD_SCHEMA)?,
    })
}

fn reference(row: &Value) -> Result<Reference<'_>, &'static str> {
    let key = string(row, "key")?;
    let branch = string(row, "branch")?;
    if !identifier(key, false)
        || !matches!(
            branch,
            "value"
                | "default"
                | "alternative"
                | "empty"
                | "required"
                | "pass-through"
                | "not-injected"
        )
    {
        return Err(BAD_SCHEMA);
    }
    let shadowed = row.get("shadowed").map(rows).transpose()?.unwrap_or(&[]);
    Ok(Reference {
        provenance: source(row)?,
        key,
        branch,
        shadowed: shadowed.iter().map(source).collect::<Result<_, _>>()?,
    })
}

fn parse(value: &Value) -> Result<Snapshot<'_>, &'static str> {
    if value.get("schema_version").and_then(Value::as_u64) != Some(1) || value.get("mode").is_some()
    {
        return Err(BAD_SCHEMA);
    }
    let service = string(value, "service")?;
    let key = string(value, "key")?;
    if !identifier(service, true) || !identifier(key, false) {
        return Err(BAD_SCHEMA);
    }
    let stages = value.get("stages").ok_or(BAD_SCHEMA)?;
    Ok(Snapshot {
        service,
        key,
        state: state(value)?,
        container: rows(stages.get("container").ok_or(BAD_SCHEMA)?)?
            .iter()
            .map(candidate)
            .collect::<Result<_, _>>()?,
        interpolation: rows(stages.get("interpolation").ok_or(BAD_SCHEMA)?)?
            .iter()
            .map(reference)
            .collect::<Result<_, _>>()?,
    })
}

fn diff(before: &Value, after: &Value) -> Result<Value, &'static str> {
    let before = parse(before)?;
    let after = parse(after)?;
    if before.service != after.service || before.key != after.key {
        return Err("snapshots must refer to the same service and variable");
    }

    Ok(json!({
        "schema_version": 1,
        "mode": "diff",
        "service": before.service,
        "key": before.key,
        "before_state": before.state,
        "after_state": after.state,
        "changes": {
            "state": before.state != after.state,
            "container": before.container != after.container,
            "interpolation": before.interpolation != after.interpolation,
        },
    }))
}

/// Compare two single-trace snapshots without accessing Compose or the shell.
/// A false change flag means only that the reported metadata matches, not the
/// underlying values. Error messages never include inputs or snapshot paths.
pub fn diff_snapshots(before: &Path, after: &Path) -> Result<Value, String> {
    Ok(diff(&read(before)?, &read(after)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({
            "schema_version": 1,
            "service": "web.1",
            "key": "RESULT",
            "state": "nonempty",
            "stages": {
                "container": [{"source": "environment", "state": "nonempty",
                               "file": "compose.yaml", "line": 4, "selected": true}],
                "interpolation": [{"source": "shell", "state": "nonempty",
                                   "key": "PREFIX", "branch": "value",
                                   "shadowed": [{"source": "pwd-dotenv", "state": "empty",
                                                 "file": ".env", "line": 1}]}],
            },
        })
    }

    #[test]
    fn identical_metadata_does_not_claim_value_equality() {
        let a = sample();
        let result = diff(&a, &a).unwrap();
        assert_eq!(
            result,
            json!({
                "schema_version": 1, "mode": "diff", "service": "web.1", "key": "RESULT",
                "before_state": "nonempty", "after_state": "nonempty",
                "changes": {"state": false, "container": false, "interpolation": false},
            })
        );
    }

    #[test]
    fn whitelisted_changes_are_independent() {
        let a = sample();
        let mut b = a.clone();
        b["stages"]["container"][0]["line"] = json!(5);
        assert_eq!(
            diff(&a, &b).unwrap()["changes"],
            json!({
                "state": false, "container": true, "interpolation": false,
            })
        );
        b["state"] = json!("empty");
        b["stages"]["interpolation"][0]["shadowed"][0]["state"] = json!("nonempty");
        assert_eq!(
            diff(&a, &b).unwrap()["changes"],
            json!({
                "state": true, "container": true, "interpolation": true,
            })
        );
    }

    #[test]
    fn unknown_fields_are_ignored_at_every_level_and_not_echoed() {
        let a = sample();
        let mut b = a.clone();
        b["value"] = json!("private canary");
        b["stages"]["note"] = json!("private canary");
        b["stages"]["container"][0]["value"] = json!("private canary");
        b["stages"]["interpolation"][0]["value"] = json!("private canary");
        b["stages"]["interpolation"][0]["shadowed"][0]["value"] = json!("private canary");
        let result = diff(&a, &b).unwrap();
        assert!(!result.to_string().contains("private canary"));
        assert!(!result.to_string().contains("compose.yaml"));
        assert_eq!(result, diff(&a, &a).unwrap());
    }

    #[test]
    fn wrong_version_mode_and_invalid_metadata_fail_closed() {
        let a = sample();
        let mut cases = vec![];
        for (field, wrong) in [
            ("schema_version", json!(2)),
            ("mode", json!("compare")),
            ("service", json!("invalid service")),
            ("key", json!("9INVALID")),
            ("state", json!("private value")),
        ] {
            let mut b = a.clone();
            b[field] = wrong;
            cases.push(b);
        }
        let mut b = a.clone();
        b["stages"]["container"][0]["selected"] = json!("true");
        cases.push(b);
        let mut b = a.clone();
        b["stages"]["interpolation"][0]["branch"] = json!("private value");
        cases.push(b);
        let mut b = a.clone();
        b["stages"]["container"] = json!(vec![Value::Null; MAX_ROWS + 1]);
        cases.push(b);

        for b in cases {
            assert_eq!(diff(&a, &b), Err(BAD_SCHEMA));
        }
    }

    #[test]
    fn identity_must_match() {
        let a = sample();
        let mut b = a.clone();
        b["key"] = json!("DIFFERENT");
        assert_eq!(
            diff(&a, &b),
            Err("snapshots must refer to the same service and variable")
        );
    }

    struct Files(std::path::PathBuf);

    impl Files {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "compose-snapshots-{}-{id}-{time}",
                std::process::id(),
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn accepts_json_regular_files_and_rejects_bad_files() {
        let files = Files::new();
        let before = files.0.join("before.json");
        let after = files.0.join("after.json");
        fs::write(&before, sample().to_string()).unwrap();
        fs::write(&after, sample().to_string()).unwrap();
        assert!(diff_snapshots(&before, &after).is_ok());
        assert_eq!(diff_snapshots(&before, &files.0), Err(BAD_FILE.into()));
        fs::write(&after, "private canary").unwrap();
        assert_eq!(
            diff_snapshots(&before, &after),
            Err("snapshot must contain valid JSON".into()),
        );
        File::create(&after)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert_eq!(diff_snapshots(&before, &after), Err(BAD_FILE.into()));
    }
}
