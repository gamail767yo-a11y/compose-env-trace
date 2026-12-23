//! Process-level coverage for the portable policy check and offline report diff.
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static CASE: AtomicUsize = AtomicUsize::new(0);
const PRIVATE: &str = "PRIVATE_MARKER_DO_NOT_PRINT";
const COMPOSE: &str = r#"services:
  app:
    image: example.invalid/trace:never-run
    environment:
      ZETA: PRIVATE_MARKER_DO_NOT_PRINT-inline
      EMPTY: ""
      FROM_CONFIG: "${CET_V02_SEED}"
"#;

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let seq = CASE.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "compose-env-trace-v02-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir(&root).expect("create fixture directory");
        let project = Self(root);
        project.write("compose.yaml", COMPOSE);
        project.write(".env", "CET_V02_SEED=PRIVATE_MARKER_DO_NOT_PRINT-dotenv\n");
        project.write(
            "first.env",
            "CET_V02_SEED=PRIVATE_MARKER_DO_NOT_PRINT-first\n",
        );
        project.write(
            "second.env",
            "CET_V02_SEED=PRIVATE_MARKER_DO_NOT_PRINT-second\n",
        );
        project.write("empty.env", "CET_V02_SEED=\n");
        project
    }

    fn write(&self, path: &str, payload: impl AsRef<[u8]>) {
        fs::write(self.0.join(path), payload).expect("write fixture");
    }

    fn write_json(&self, path: &str, v: &Value) {
        self.write(path, serde_json::to_vec(v).expect("encode fixture JSON"));
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_compose-env-trace"));
        command.current_dir(&self.0).args(args).env_clear();
        // Windows needs its root directory for process initialization.
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", system_root);
        }
        let output = command.output().expect("run CLI");
        for bytes in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(bytes).contains(PRIVATE),
                "unredacted fixture content in stdout or stderr"
            );
        }
        output
    }

    fn run_json(&self, args: &[&str], code: i32) -> Value {
        let output = self.run(args);
        assert_eq!(
            output.status.code(),
            Some(code),
            "CLI returned wrong status"
        );
        serde_json::from_slice(&output.stdout).expect("CLI did not emit valid JSON")
    }

    fn trace(&self, key: &str, env_file: Option<&str>) -> Value {
        let mut args = vec!["app", key, "--format", "json"];
        if let Some(path) = env_file {
            args.extend(["--env-file", path]);
        }
        self.run_json(&args, 0)
    }

    fn policy(&self, checks: Value) {
        self.write_json("policy.json", &json!({"schema_version":1, "checks":checks}));
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn interleaved_services_match_single_traces_even_with_an_unresolvable_service() {
    let p = Project::new();
    p.write(
        "compose.yaml",
        format!("{COMPOSE}  other:\n    environment:\n      ZETA: ''\n      EXTRA: local\n"),
    );
    let rows = [
        ("other", "ZETA", "empty"),
        ("unknown", "A", "missing"),
        ("app", "ZETA", "nonempty"),
        ("other", "EXTRA", "nonempty"),
        ("app", "FROM_CONFIG", "empty"),
        ("unknown", "B", "missing"),
    ];
    p.policy(json!(rows
        .iter()
        .map(|(service, key, expect)| json!({ "service":service,"key":key,"expect":expect }))
        .collect::<Vec<_>>()));
    let got = p.run_json(&["check", "policy.json", "--format", "json"], 2);
    assert_eq!(got["summary"], json!({"passed":3,"failed":1,"errors":2}));
    for (i, (service, key, _)) in rows.iter().enumerate() {
        let check = &got["checks"][i];
        assert_eq!(
            (check["service"].as_str(), check["key"].as_str()),
            (Some(*service), Some(*key))
        );
        if *service == "unknown" {
            assert!(check.get("error").is_some() && check.get("report").is_none());
        } else {
            assert_eq!(
                check["report"],
                p.run_json(&[service, key, "--format", "json"], 0)
            );
        }
    }
}

#[test]
fn check_passes_all_states_in_manifest_order_with_explicit_env_files() {
    let p = Project::new();
    p.policy(json!([
        {"service":"app","key":"ZETA","expect":"nonempty"},
        {"service":"app","key":"FROM_CONFIG","expect":"empty"},
        {"service":"app","key":"ABSENT","expect":"missing"}
    ]));
    let args = [
        "check",
        "policy.json",
        "-f",
        "compose.yaml",
        "--env-file",
        "first.env",
        "--env-file",
        "empty.env",
    ];
    let mut json_args = args.to_vec();
    json_args.extend(["--format", "json"]);
    let report = p.run_json(&json_args, 0);
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["mode"], "check");
    assert_eq!(report["summary"], json!({"passed":3,"failed":0,"errors":0}));
    let rows = report["checks"].as_array().expect("ordered check rows");
    assert_eq!(rows.len(), 3);
    for (row, (key, state)) in rows.iter().zip([
        ("ZETA", "nonempty"),
        ("FROM_CONFIG", "empty"),
        ("ABSENT", "missing"),
    ]) {
        assert_eq!(row["service"], "app");
        assert_eq!(row["key"], key);
        assert_eq!(row["expected"], state);
        assert_eq!(row["state"], state);
        assert_eq!(row["matched"], true);
        assert_eq!(row["report"]["service"], "app");
        assert_eq!(row["report"]["key"], key);
        assert_eq!(row["report"]["state"], state);
        assert!(row["report"]["stages"].is_object());
    }
    let text = p.run(&args);
    assert_eq!(text.status.code(), Some(0));
    let text = String::from_utf8(text.stdout).expect("UTF-8 text");
    assert!(text.contains("ZETA") && text.contains("FROM_CONFIG") && text.contains("ABSENT"));
}

#[test]
fn check_distinguishes_state_mismatch_from_resolution_error() {
    let p = Project::new();
    p.policy(json!([
        {"service":"app","key":"ZETA","expect":"empty"},
        {"service":"app","key":"ABSENT","expect":"missing"}
    ]));
    let args = ["check", "policy.json", "--format", "json"];
    let blocked = p.run_json(&args, 1);
    assert_eq!(
        blocked["summary"],
        json!({"passed":1,"failed":1,"errors":0})
    );
    assert_eq!(blocked["checks"][0]["state"], "nonempty");
    assert_eq!(blocked["checks"][0]["expected"], "empty");
    assert_eq!(blocked["checks"][0]["matched"], false);

    p.policy(json!([
        {"service":"app","key":"ZETA","expect":"empty"},
        {"service":"unknown","key":"ANY","expect":"missing"},
        {"service":"app","key":"ABSENT","expect":"missing"}
    ]));
    let errored = p.run_json(&args, 2);
    assert_eq!(
        errored["summary"],
        json!({"passed":1,"failed":1,"errors":1})
    );
    assert_eq!(errored["checks"][0]["matched"], false);
    let err = &errored["checks"][1];
    assert_eq!(err["service"], "unknown");
    assert_eq!(err["key"], "ANY");
    assert_eq!(err["expected"], "missing");
    assert!(err.get("error").is_some(), "no resolution error emitted");
    assert!(err.get("report").is_none(), "error masqueraded as result");
    assert_eq!(errored["checks"][2]["matched"], true);
}

#[test]
fn check_never_echoes_invalid_policies_or_duplicate_rules() {
    let p = Project::new();
    let valid = json!({"service":"app","key":"ZETA","expect":"nonempty"});
    let mismatch = json!({"service":"app","key":"ZETA","expect":"empty"});
    let invalid_expected = json!({"service":"app","key":"ZETA","expect":PRIVATE});
    for bad in [
        json!({"schema_version":2, "checks":[valid.clone()]}),
        json!({"schema_version":1, "checks":[valid.clone(), valid.clone()]}),
        json!({"schema_version":1, "checks":[valid.clone(), mismatch]}),
        json!({"schema_version":1, "checks":[invalid_expected]}),
        json!({"schema_version":1, "checks":"PRIVATE_MARKER_DO_NOT_PRINT"}),
    ] {
        p.write_json("policy.json", &bad);
        assert_eq!(p.run(&["check", "policy.json"]).status.code(), Some(2));
    }
    p.write(
        "policy.json",
        r#"{"private":"PRIVATE_MARKER_DO_NOT_PRINT","checks": ["#,
    );
    assert_eq!(p.run(&["check", "policy.json"]).status.code(), Some(2));
}

#[test]
fn diff_reports_state_and_provenance_after_original_project_is_gone() {
    let p = Project::new();
    p.write_json("before.json", &p.trace("FROM_CONFIG", Some("first.env")));
    p.write_json("after.json", &p.trace("FROM_CONFIG", Some("empty.env")));
    fs::remove_file(p.0.join("compose.yaml")).expect("remove temporary fixture Compose input");
    let r = p.run_json(
        &["diff", "before.json", "after.json", "--format", "json"],
        0,
    );
    assert_eq!(
        r,
        json!({
            "schema_version":1,"mode":"diff","service":"app","key":"FROM_CONFIG",
            "before_state":"nonempty","after_state":"empty",
            "changes":{"state":true,"container":true,"interpolation":true}
        })
    );
    let fail = p.run_json(
        &[
            "diff",
            "before.json",
            "after.json",
            "--fail-on-change",
            "--format",
            "json",
        ],
        1,
    );
    assert_eq!(fail, r, "should still get a report with failure status");
    let text = p.run(&["diff", "before.json", "after.json"]);
    assert_eq!(text.status.code(), Some(0));
    let text = String::from_utf8(text.stdout).expect("UTF-8 text");
    assert!(text.contains("nonempty") && text.contains("empty"));
}

#[test]
fn diff_treats_provenance_change_as_a_change_even_if_state_is_equal() {
    let p = Project::new();
    p.write_json("before.json", &p.trace("FROM_CONFIG", Some("first.env")));
    p.write_json("after.json", &p.trace("FROM_CONFIG", Some("second.env")));
    let report = p.run_json(
        &[
            "diff",
            "before.json",
            "after.json",
            "--fail-on-change",
            "--format",
            "json",
        ],
        1,
    );
    assert_eq!(report["before_state"], "nonempty");
    assert_eq!(report["after_state"], "nonempty");
    assert_eq!(
        report["changes"],
        json!({"state":false,"container":false,"interpolation":true})
    );
}

#[test]
fn diff_ignores_unknown_fields_in_untrusted_reports_without_printing_them() {
    let p = Project::new();
    let baseline = p.trace("FROM_CONFIG", None);
    let mut decorated = baseline.clone();
    decorated["annotation"] = json!(PRIVATE);
    decorated["stages"]["third-party"] = json!([PRIVATE, {"value":PRIVATE}]);
    decorated["stages"]["container"][0]["value"] = json!(PRIVATE);
    decorated["stages"]["interpolation"][0]["notes"] = json!({"private-value":PRIVATE});
    p.write_json("before.json", &baseline);
    p.write_json("after.json", &decorated);
    let report = p.run_json(
        &[
            "diff",
            "before.json",
            "after.json",
            "--fail-on-change",
            "--format",
            "json",
        ],
        0,
    );
    assert_eq!(
        report["changes"],
        json!({"state":false,"container":false,"interpolation":false})
    );
    assert!(report.get("annotation").is_none());
}

#[test]
fn diff_rejects_different_target_or_invalid_known_fields_without_echo() {
    let p = Project::new();
    let baseline = p.trace("FROM_CONFIG", None);
    p.write_json("before.json", &baseline);
    let mut other_service = baseline.clone();
    other_service["service"] = json!("different");
    let mut other_version = baseline.clone();
    other_version["schema_version"] = json!(2);
    let mut bad_state = baseline.clone();
    bad_state["state"] = json!(PRIVATE);
    let mut bad_stages = baseline.clone();
    bad_stages["stages"]["container"] = json!(PRIVATE);
    for input in [
        p.trace("ZETA", None),
        other_service,
        other_version,
        bad_state,
        bad_stages,
    ] {
        p.write_json("after.json", &input);
        assert_eq!(
            p.run(&["diff", "before.json", "after.json"]).status.code(),
            Some(2)
        );
    }
    p.write("after.json", format!("{{{PRIVATE}"));
    assert_eq!(
        p.run(&["diff", "before.json", "after.json"]).status.code(),
        Some(2)
    );
}
