//! Process-level conformance of ordered Compose files; no containers are started.
use serde_json::Value;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PRIVATE: &str = "overlay-private-canary";
const FORWARD: &[&str] = &["base.yaml", "local.yaml"];
const REVERSE: &[&str] = &["local.yaml", "base.yaml"];

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/overlays")
}

fn command(binary: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(binary);
    command.current_dir(fixture_dir()).env_clear();
    for key in ["PATH", "HOME", "USERPROFILE", "SystemRoot", "TMPDIR"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
}

fn run(args: &[&str], files: &[&str]) -> Output {
    let mut cmd = command(env!("CARGO_BIN_EXE_compose-env-trace"));
    cmd.args(args);
    for file in files {
        cmd.args(["-f", file]);
    }
    let output = cmd.output().expect("run built binary");
    for stream in [&output.stdout, &output.stderr] {
        assert!(
            !String::from_utf8_lossy(stream).contains(PRIVATE),
            "a synthetic environment value was disclosed"
        );
    }
    output
}

fn trace(files: &[&str], key: &str) -> Value {
    let output = run(&["app", key, "--format", "json"], files);
    assert!(
        output.status.success(),
        "could not explain app.{key} in {files:?}"
    );
    serde_json::from_slice(&output.stdout).expect("decode trace JSON")
}

fn compose() -> Command {
    if let Some(executable) = std::env::var_os("COMPOSE_BIN") {
        command(executable)
    } else {
        let mut cmd = command("docker");
        cmd.arg("compose");
        cmd
    }
}

fn oracle(files: &[&str]) -> Value {
    let mut cmd = compose();
    cmd.args(["--project-name", "traceoverlayfixture"]);
    for file in files {
        cmd.args(["-f", file]);
    }
    let output = cmd
        .args(["config", "--format", "json"])
        .output()
        .expect("run Docker Compose");
    assert!(
        output.status.success(),
        "Compose rejected fixture using layers {files:?}"
    );
    serde_json::from_slice(&output.stdout).expect("decode Compose JSON")
}

fn state(config: &Value, key: &str) -> &'static str {
    let service = &config["services"]["app"];
    assert!(service.is_object(), "Compose omitted app");
    match service.get("environment").and_then(|v| v.get(key)) {
        None | Some(Value::Null) => "missing",
        Some(Value::String(s)) if s.is_empty() => "empty",
        Some(Value::String(_)) => "nonempty",
        _ => panic!("unexpected Compose environment value type"),
    }
}

#[test]
fn merge_preserves_per_key_states_and_winning_layer_locations() {
    for (files, change, unset, file_change) in [
        (FORWARD, "empty", "missing", "empty"),
        (REVERSE, "nonempty", "nonempty", "nonempty"),
    ] {
        for (key, state) in [
            ("BASE_ONLY", "nonempty"),
            ("OVERLAY_ONLY", "nonempty"),
            ("CHANGE", change),
            ("UNSET", unset),
            ("FILE_CHANGE", file_change),
            ("FILE_BASE_ONLY", "nonempty"),
            ("FILE_LOCAL_ONLY", "nonempty"),
        ] {
            assert_eq!(trace(files, key)["state"], state, "{files:?}: {key}");
        }
    }
    let report = trace(FORWARD, "CHANGE");
    let rows = report["stages"]["container"].as_array().unwrap();
    assert_eq!(rows[0]["selected"], true);
    assert_eq!(rows[0]["file"], "local.yaml");
    assert_eq!(rows[0]["line"], 7);
    let previous = rows
        .iter()
        .find(|r| r["file"] == "base.yaml")
        .expect("base declaration");
    assert_eq!(previous["selected"], false);
    assert_eq!(previous["line"], 8);

    let report = trace(FORWARD, "FILE_CHANGE");
    let rows = report["stages"]["container"].as_array().unwrap();
    assert_eq!(rows[0]["file"], "local.env");
    assert_eq!(rows[0]["line"], 1);
    assert_eq!(rows[0]["selected"], true);
}

#[test]
fn layer_without_app_preserves_it_and_nested_env_files_use_first_root() {
    let files = &["base.yaml", "unrelated.yaml", "nested/extra.yaml"];
    assert_eq!(trace(files, "CHANGE")["state"], "nonempty");
    assert_eq!(trace(files, "IGNORE")["state"], "missing");
    let report = trace(files, "ANCHOR");
    assert_eq!(report["state"], "nonempty");
    assert_eq!(report["stages"]["container"][0]["file"], "shared.env");
}

#[test]
fn policy_checks_use_the_same_layer_order() {
    for (files, code, passed, failed) in [(FORWARD, 0, 3, 0), (REVERSE, 1, 1, 2)] {
        let output = run(&["check", "policy.json", "--format", "json"], files);
        assert_eq!(output.status.code(), Some(code));
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            result["summary"],
            serde_json::json!({
                "passed": passed, "failed": failed, "errors": 0
            })
        );
    }
}

#[test]
fn shared_raw_env_file_paths_are_deduplicated_before_path_resolution() {
    let dup = &["base.yaml", "local.yaml", "duplicate.yaml"];
    assert_eq!(trace(dup, "FILE_CHANGE")["state"], "empty");
    let alias = &["base.yaml", "local.yaml", "alias.yaml"];
    let report = trace(alias, "FILE_CHANGE");
    assert_eq!(report["state"], "nonempty");
    assert_eq!(report["stages"]["container"][0]["file"], "base.env");
}

#[test]
fn unsupported_or_missing_layer_has_an_error_not_a_plausible_result() {
    let output = run(
        &["app", "CHANGE", "--format", "json"],
        &["base.yaml", "nonexistent.yaml"],
    );
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn merged_states_match_docker_compose() {
    if !compose()
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        assert!(
            std::env::var_os("CET_REQUIRE_DOCKER_COMPOSE").is_none(),
            "real Docker Compose is mandatory in this run"
        );
        eprintln!("SKIP overlay parity: Docker Compose unavailable");
        return;
    }
    let matrix = [
        FORWARD,
        REVERSE,
        &["base.yaml", "unrelated.yaml", "nested/extra.yaml"],
        &["base.yaml", "local.yaml", "duplicate.yaml"],
        &["base.yaml", "local.yaml", "alias.yaml"],
    ];
    for files in matrix {
        let rendered = oracle(files);
        for key in [
            "BASE_ONLY",
            "OVERLAY_ONLY",
            "CHANGE",
            "UNSET",
            "FILE_CHANGE",
            "FILE_BASE_ONLY",
            "FILE_LOCAL_ONLY",
            "ANCHOR",
            "IGNORE",
        ] {
            assert_eq!(
                trace(files, key)["state"],
                state(&rendered, key),
                "Compose disagrees on app.{key} in {files:?}"
            );
        }
    }
}
