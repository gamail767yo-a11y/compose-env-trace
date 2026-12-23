//! A strict, bounded list of CI assertions against one Compose configuration.
use crate::{trace::prepare_service, valid_key, valid_service};
use serde::{
    de::{value::MapAccessDeserializer, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::{self, File},
    io::Read,
    marker::PhantomData,
    path::{Path, PathBuf},
};

const MAX_BYTES: u64 = 64 * 1024;
const MAX_CHECKS: usize = 128;
const MAX_NAME_BYTES: usize = 128;

// Serde's derived struct visitor also accepts positional arrays. Dispatch
// only map input so that both policy and check records must be JSON objects.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        input.deserialize_map(ObjectVisitor(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    schema_version: u32,
    checks: Vec<Object<Check>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    service: String,
    key: String,
    expect: State,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Missing,
    Empty,
    Nonempty,
}

impl State {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Empty => "empty",
            Self::Nonempty => "nonempty",
        }
    }
}

fn read_policy(path: &Path, cwd: &Path) -> Result<Policy, String> {
    if !path.to_str().is_some_and(|s| {
        !s.is_empty()
            && s != "-"
            && !s.contains("://")
            && !s.starts_with("//")
            && !s.starts_with("\\\\")
            && !s.chars().any(char::is_control)
    }) {
        return Err("policy must be a local regular file".into());
    }
    let path = crate::trace::checked_path(&cwd.join(path), false)?.ok_or("missing policy")?;
    let meta = fs::metadata(&path).map_err(|_| "could not read policy file")?;
    if !meta.is_file() {
        return Err("policy must be a local regular file".into());
    }
    if meta.len() > MAX_BYTES {
        return Err("policy must be at most 64 KiB".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| "could not read policy file")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("policy must be at most 64 KiB".into());
    }
    let Object(policy): Object<Policy> = serde_json::from_slice(&bytes).map_err(|_| {
        "invalid policy JSON: expected schema_version and checks with service, key, and expect"
    })?;
    if policy.schema_version != 1 {
        return Err("unsupported policy schema_version; use 1".into());
    }
    if !(1..=MAX_CHECKS).contains(&policy.checks.len()) {
        return Err("policy must contain 1 to 128 checks".into());
    }
    let mut seen = BTreeSet::new();
    for Object(row) in &policy.checks {
        if row.service.len() > MAX_NAME_BYTES
            || row.key.len() > MAX_NAME_BYTES
            || !valid_service(&row.service)
            || !valid_key(&row.key)
        {
            return Err("invalid service or variable name in policy".into());
        }
        if !seen.insert((row.service.as_str(), row.key.as_str())) {
            return Err("policy contains a duplicate service/variable pair".into());
        }
    }
    Ok(policy)
}

/// Report every assertion in policy order. A malformed policy is a top-level error;
/// a valid assertion that cannot be resolved due to configuration is recorded
/// as an error rather than a failed (or successful) expectation.
pub fn check_policy(
    policy: &Path,
    compose: &[PathBuf],
    env_files: &[PathBuf],
    environ: &BTreeMap<String, String>,
    cwd: &Path,
) -> Result<Value, String> {
    let policy = read_policy(policy, cwd)?;
    let mut passed = 0;
    let mut failed = 0;
    let mut errors = 0;
    let mut checks = vec![Value::Null; policy.checks.len()];
    // Prepare only one service at a time. Rows may be interleaved; their output
    // slots preserve policy order. Inputs are not retained across invocations.
    // Policies contain at most 128 rows. A bounded scan of the remaining
    // names avoids an auxiliary index and never retains a second service graph.
    for (first, Object(first_row)) in policy.checks.iter().enumerate() {
        if !checks[first].is_null() {
            continue;
        }
        let prepared = prepare_service(compose, &first_row.service, env_files, environ, cwd).ok();
        for (index, Object(row)) in policy.checks.iter().enumerate().skip(first) {
            if row.service != first_row.service {
                continue;
            }
            let expected = row.expect.as_str();
            let report = prepared.as_ref().and_then(|p| p.report(&row.key).ok());
            checks[index] = match report {
                Some(report) => {
                    let state = report
                        .get("state")
                        .and_then(Value::as_str)
                        .filter(|s| matches!(*s, "missing" | "empty" | "nonempty"))
                        .ok_or("trace returned an invalid state")?;
                    let matched = state == expected;
                    if matched {
                        passed += 1;
                    } else {
                        failed += 1;
                    }
                    json!({"service":row.service, "key":row.key, "expected":expected,
                    "state":state, "matched":matched, "report":report})
                }
                None => {
                    errors += 1;
                    json!({"service":row.service,"key":row.key,"expected":expected,
                    "error":"could not resolve check; run a single trace to inspect configuration"})
                }
            };
        }
    }
    Ok(json!({"schema_version":1,"mode":"check",
        "summary":{"passed":passed,"failed":failed,"errors":errors},"checks":checks}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    const SECRET: &str = "policy-secret-do-not-echo";

    struct Fixture(PathBuf);
    impl Fixture {
        fn new(policy: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "cet-policy-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            fs::write(path.join("check.json"), policy).unwrap();
            fs::write(path.join("compose.yaml"),
                "services:\n  web:\n    image: busybox\n    environment:\n      TOKEN: policy-secret-do-not-echo\n      BLANK: ''\n").unwrap();
            Self(path)
        }

        fn run(&self) -> Result<Value, String> {
            check_policy(
                Path::new("check.json"),
                &[PathBuf::from("compose.yaml")],
                &[],
                &BTreeMap::new(),
                &self.0,
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn evaluates_all_checks_in_order_and_redacts_values() {
        let f = Fixture::new(
            r#"{"schema_version":1,"checks":[
            {"service":"web","key":"TOKEN","expect":"nonempty"},
            {"service":"unknown","key":"TOKEN","expect":"missing"},
            {"service":"web","key":"BLANK","expect":"nonempty"},
            {"service":"web","key":"UNSET","expect":"missing"}
        ]}"#,
        );
        let got = f.run().unwrap();
        assert_eq!(got["mode"], "check");
        assert_eq!(got["summary"], json!({"passed":2,"failed":1,"errors":1}));
        let checks = got["checks"].as_array().unwrap();
        assert_eq!(checks[0]["matched"], true);
        assert_eq!(checks[0]["report"]["stages"]["container"][0]["line"], 5);
        assert!(checks[1].get("error").is_some());
        assert!(checks[1].get("report").is_none());
        assert!(checks[1].get("state").is_none());
        assert_eq!(checks[2]["matched"], false);
        assert_eq!(checks[2]["state"], "empty");
        assert_eq!(checks[3]["state"], "missing");
        assert!(!got.to_string().contains(SECRET));
    }
    #[test]
    fn refuses_malformed_unknown_or_duplicate_keys_without_echoing_them() {
        for body in [
            r#"[1,[["web","TOKEN","nonempty"]]]"#,
            r#"{"schema_version":1,"checks":[["web","TOKEN","nonempty"]]}"#,
            r#"{"schema_version":1,"checks":[{"service":"web","key":"DUP","expect":"missing"},{"service":"web","key":"DUP","expect":"empty"}]}"#,
            r#"{"schema_version":1,"checks":[],"policy-secret-do-not-echo":1}"#,
            r#"{"schema_version":1,"checks":[{"service":"policy-secret-do-not-echo","service":"web","key":"TOKEN","expect":"nonempty"}]}"#,
            r#"{"schema_version":1,"checks":[{"service":"web","key":"TOKEN","expect":"policy-secret-do-not-echo"}]}"#,
            r#"{"schema_version":1,"checks":[{"service":"web","key":"TOKEN","expect":"nonempty","value":"policy-secret-do-not-echo"}]}"#,
            r#"{"schema_version":1,"checks":[{"service":"web","key":"TOKEN=policy-secret-do-not-echo","expect":"nonempty"}]}"#,
            r#"{"schema_version":1,"schema_version":1,"checks":[{"service":"web","key":"TOKEN","expect":"empty"}]}"#,
        ] {
            let err = Fixture::new(body).run().unwrap_err();
            assert!(!err.contains(SECRET));
        }
    }
    #[test]
    fn rejects_wrong_version_and_empty_or_oversized_policies() {
        for body in [
            "{\"schema_version\":2,\"checks\":[]}".into(),
            "{\"schema_version\":1,\"checks\":[]}".into(),
            " ".repeat(MAX_BYTES as usize + 1),
            json!({"schema_version":1,"checks": (0..129).map(|i|json!({
                "service":"web","key":format!("V_{i}"),"expect":"missing"
            })).collect::<Vec<_>>()})
            .to_string(),
        ] {
            assert!(Fixture::new(&body).run().is_err());
        }
    }
}
