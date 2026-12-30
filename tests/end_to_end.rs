//! Public CLI contract. The optional oracle renders configuration only.
use serde_json::Value;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static RUN: AtomicUsize = AtomicUsize::new(0);
const REDACTION_CANARY: &str = "marker-do-not-print";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let id = RUN.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("cet-fixture-{}-{id}", std::process::id()));
        fs::create_dir(&path).expect("could not create fresh fixture directory");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/precedence");
        for name in [
            "compose.yaml",
            "base.env",
            "overrides.env",
            "project.env",
            "flags-first.env",
            "flags-last.env",
        ] {
            let dest = if name == "project.env" { ".env" } else { name };
            fs::copy(source.join(name), path.join(dest)).expect("fixture copy failed");
        }
        Self(path)
    }

    fn cmd(&self, program: impl AsRef<OsStr>) -> Command {
        let mut cmd = Command::new(program);
        cmd.current_dir(&self.0).env_clear();
        // Keep the CLI's PATH and plugin discovery, but do not ingest real project
        // variables, Compose configuration or secrets into this synthetic input.
        for key in ["PATH", "HOME", "SystemRoot", "USERPROFILE", "TMPDIR"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.env("PASS_THROUGH", "pass-marker-do-not-print");
        cmd.env("CET_SWITCH", "");
        cmd
    }

    fn trace(&self, service: &str, key: &str, more: &[&str], format: &str) -> Output {
        self.trace_at("compose.yaml", service, key, more, format)
    }

    fn trace_at(
        &self,
        compose: &str,
        service: &str,
        key: &str,
        more: &[&str],
        format: &str,
    ) -> Output {
        self.cmd(env!("CARGO_BIN_EXE_compose-env-trace"))
            .args([service, key, "-f", compose, "--format", format])
            .args(more)
            .output()
            .expect("could not run built binary")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn check_redacted(output: &Output) {
    for bytes in [&output.stdout, &output.stderr] {
        assert!(
            !String::from_utf8_lossy(bytes).contains(REDACTION_CANARY),
            "a synthetic value was disclosed; do not dump the unredacted output"
        );
    }
}

fn trace_json(fix: &Fixture, service: &str, key: &str, more: &[&str]) -> Value {
    let output = fix.trace(service, key, more, "json");
    check_redacted(&output);
    assert_eq!(output.status.code(), Some(0), "could not explain {key}");
    let report: Value = serde_json::from_slice(&output.stdout).expect("invalid report JSON");
    assert_eq!(report.get("service").and_then(Value::as_str), Some(service));
    assert_eq!(report.get("key").and_then(Value::as_str), Some(key));
    assert!(report.get("schema_version").is_some(), "no schema version");
    assert!(report.get("stages").is_some(), "missing stages for {key}");
    report
}

const CASES: &[(&str, &str, &str)] = &[
    ("app", "ONLY_IN_FILE", "nonempty"),
    ("app", "LATER_FILE_WINS", "empty"),
    ("app", "BLANK_BEATS_FILE", "empty"),
    ("app", "NOT_FORWARDED", "missing"),
    ("app", "FROM_DEFAULTS", "nonempty"),
    ("app", "SHELL_BEATS_FILE", "empty"),
    ("app", "MISSING_REFERENCE", "empty"),
    ("app", "DIRECT", "nonempty"),
    ("app", "PASS_THROUGH", "nonempty"),
    ("app", "DEFAULT_EMPTY", "nonempty"),
    ("app", "DEFAULT_NONCOLON", "empty"),
    ("app", "CET_ONLY_INTERPOLATION", "missing"),
    ("app", "NOT_PRESENT_ANYWHERE", "missing"),
    ("app", "ESCAPED", "nonempty"),
    ("sequence", "DIRECT", "nonempty"),
    ("sequence", "PASS_THROUGH", "nonempty"),
    ("sequence", "BLANK_BEATS_FILE", "empty"),
];

#[test]
fn shipped_empty_override_quickstart() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/empty-override");
    for (file, state, source, gate_code) in [
        ("project.env", "empty", "not set (missing, value)", 1),
        (
            "project-present.env",
            "nonempty",
            "--env-file at project-present.env:2 (nonempty, value)",
            0,
        ),
    ] {
        for gated in [false, true] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_compose-env-trace"));
            cmd.current_dir(&dir)
                .env_remove("DB_HOST")
                .env_remove("COMPOSE_FILE")
                .env_remove("COMPOSE_ENV_FILES")
                .env_remove("COMPOSE_DISABLE_ENV_FILE");
            cmd.args(["web", "DB_HOST", "--env-file", file]);
            if gated {
                cmd.args(["--expect", "nonempty"]);
            }
            let output = cmd.output().expect("could not run the quickstart");
            for stream in [&output.stdout, &output.stderr] {
                let text = String::from_utf8_lossy(stream);
                assert!(
                    !text.contains("demo-host") && !text.contains("demo-database"),
                    "a quickstart value was disclosed for {file}"
                );
            }
            assert_eq!(
                output.status.code(),
                Some(if gated { gate_code } else { 0 }),
                "{file}, gated={gated}"
            );

            let report = String::from_utf8(output.stdout).expect("expected a UTF-8 report");
            for line in [
                format!("web.DB_HOST: {state}"),
                format!("  selected: service environment at compose.yaml:6 ({state})"),
                "  shadowed: service env_file at service.env:1 (nonempty)".into(),
                format!("  DB_HOST: {source}"),
            ] {
                assert!(
                    report.lines().any(|actual| actual == line),
                    "{file}, gated={gated}: missing {line}"
                );
            }
        }
    }
}

#[test]
fn states_and_provenance_are_explainable_without_values() {
    let fixture = Fixture::new();
    for &(service, key, want) in CASES {
        assert_eq!(
            trace_json(&fixture, service, key, &[])["state"],
            want,
            "{service}.{key}"
        );
    }
    // A key originating in a service env_file has to point back to that file.
    let r = trace_json(&fixture, "app", "ONLY_IN_FILE", &[]);
    assert!(r["stages"].to_string().contains("base.env"));
    let output = fixture.trace("app", "DIRECT", &[], "text");
    check_redacted(&output);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("compose.yaml") && text.contains("DIRECT"));
}

#[test]
fn interpolation_only_hint_distinguishes_inputs_from_service_declarations() {
    let fixture = Fixture::new();
    let hint = "available for Compose interpolation, but the service does not pass it through";
    let flags = ["--env-file", "flags-last.env"];
    for (key, options, expect_hint, state) in [
        ("CET_ONLY_INTERPOLATION", &[][..], true, "missing"), // .env
        ("CET_EMPTY", &[], true, "missing"),                  // explicitly empty .env
        ("CET_INPUT", &flags, true, "missing"),               // explicit CLI env file
        ("CET_SWITCH", &[], true, "missing"),                 // empty shell beats .env
        ("NOT_PRESENT_ANYWHERE", &[], false, "missing"),      // no interpolation input
        ("ONLY_IN_FILE", &[], false, "nonempty"),             // active service env_file
        ("BLANK_BEATS_FILE", &[], false, "empty"),            // explicit empty override
        ("NOT_FORWARDED", &[], false, "missing"),             // unset inline pass-through
        ("FROM_DEFAULTS", &[], false, "nonempty"),            // declared, uses .env
    ] {
        let output = fixture.trace("app", key, options, "text");
        assert!(output.status.success(), "{key}");
        check_redacted(&output);
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.starts_with(&format!("app.{key}: {state}\n")), "{key}");
        assert_eq!(text.contains(hint), expect_hint, "{key}");
        let report = trace_json(&fixture, "app", key, options);
        assert_eq!(report["state"], state, "{key}");
        assert!(!report.to_string().contains(hint));
        if expect_hint {
            assert_eq!(
                report["stages"]["interpolation"][0]["branch"],
                "not-injected"
            );
            assert_eq!(report["stages"]["container"], serde_json::json!([]));
        }
    }
}

#[test]
fn selects_both_the_declaration_and_its_interpolation_source() {
    let fixture = Fixture::new();
    let file = trace_json(&fixture, "app", "LATER_FILE_WINS", &[]);
    let rows = file["stages"]["container"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["selected"], true);
    assert_eq!(rows[0]["file"], "overrides.env");
    assert_eq!(rows[0]["line"], 1);
    assert_eq!(rows[1]["selected"], false);
    assert_eq!(rows[1]["file"], "base.env");
    assert_eq!(rows[1]["line"], 3);

    let shell = trace_json(&fixture, "app", "SHELL_BEATS_FILE", &[]);
    let declaration = &shell["stages"]["container"][0];
    assert_eq!(declaration["file"], "compose.yaml");
    assert_eq!(declaration["line"], 9);
    let input = &shell["stages"]["interpolation"][0];
    assert_eq!(input["source"], "shell");
    assert_eq!(input["key"], "CET_SWITCH");
    let shadowed = &input["shadowed"][0];
    assert_eq!(shadowed["file"], ".env");
    assert_eq!(shadowed["line"], 2);
}

#[test]
fn repeated_cli_env_files_respect_order_and_replace_default_dotenv() {
    let fixture = Fixture::new();
    for (flags, want) in [
        (
            vec![
                "--env-file",
                "flags-first.env",
                "--env-file",
                "flags-last.env",
            ],
            "empty",
        ),
        (
            vec![
                "--env-file",
                "flags-last.env",
                "--env-file",
                "flags-first.env",
            ],
            "nonempty",
        ),
    ] {
        assert_eq!(
            trace_json(&fixture, "app", "FROM_DEFAULTS", &flags)["state"],
            want
        );
    }
}

#[test]
fn expect_gate_reports_all_states_and_distinguishes_mismatch_from_invalid_use() {
    let fixture = Fixture::new();
    for (key, expected, wrong) in [
        ("DIRECT", "nonempty", "empty"),
        ("BLANK_BEATS_FILE", "empty", "missing"),
        ("NOT_PRESENT_ANYWHERE", "missing", "nonempty"),
    ] {
        let ordinary = trace_json(&fixture, "app", key, &[]);
        for (expectation, code) in [(expected, 0), (wrong, 1)] {
            let output = fixture.trace("app", key, &["--expect", expectation], "json");
            check_redacted(&output);
            assert_eq!(
                output.status.code(),
                Some(code),
                "{key}: expected {expectation}"
            );
            let report: Value = serde_json::from_slice(&output.stdout).expect("expect emits JSON");
            for field in ["schema_version", "service", "key", "state", "stages"] {
                assert_eq!(report[field], ordinary[field], "expect changed {field}");
            }
            assert_eq!(
                report["expectation"],
                serde_json::json!({"state": expectation, "matched": code == 0})
            );
        }
    }
    let output = fixture.trace("app", "DIRECT", &["--expect", "empty"], "text");
    check_redacted(&output);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("DIRECT"));

    for options in [
        &["--expect", "unexpected-marker-do-not-print"][..],
        &[
            "--expect",
            "nonempty",
            "--compare-env-file",
            "flags-first.env",
        ][..],
        &["--expect"][..],
    ] {
        let output = fixture.trace("app", "DIRECT", options, "json");
        check_redacted(&output);
        assert_eq!(output.status.code(), Some(2));
    }
}

fn compare_json(fixture: &Fixture, key: &str, flags: &[&str]) -> Value {
    let output = fixture.trace("app", key, flags, "json");
    check_redacted(&output);
    assert_eq!(output.status.code(), Some(0));
    let r: Value = serde_json::from_slice(&output.stdout).expect("invalid comparison JSON");
    assert_eq!(r["schema_version"], 1);
    assert_eq!(r["mode"], "compare");
    assert_eq!(r["service"], "app");
    assert_eq!(r["key"], key);
    r
}

#[test]
fn compare_keeps_baseline_separate_and_respects_order_of_both_env_file_lists() {
    let fixture = Fixture::new();
    let key = "FROM_DEFAULTS";
    let baseline = [
        "--env-file",
        "flags-last.env",
        "--env-file",
        "flags-first.env",
    ];
    let other = [
        "--env-file",
        "flags-first.env",
        "--env-file",
        "flags-last.env",
    ];
    let report = compare_json(
        &fixture,
        key,
        &[
            "--env-file",
            "flags-last.env",
            "--compare-env-file",
            "flags-first.env",
            "--env-file",
            "flags-first.env",
            "--compare-env-file",
            "flags-last.env",
        ],
    );
    assert_eq!(
        report["before"],
        trace_json(&fixture, "app", key, &baseline)
    );
    assert_eq!(report["after"], trace_json(&fixture, "app", key, &other));
    assert_eq!(report["before"]["state"], "nonempty");
    assert_eq!(report["after"]["state"], "empty");
    assert_eq!(report["changes"]["state"], true);
    assert_eq!(report["changes"]["container"], true);
    assert_eq!(report["changes"]["interpolation"], true);
}

#[test]
fn compare_detects_provenance_changes_even_if_the_state_is_unchanged() {
    let fixture = Fixture::new();
    let key = "FROM_DEFAULTS";
    let report = compare_json(&fixture, key, &["--compare-env-file", "flags-first.env"]);
    assert_eq!(report["before"], trace_json(&fixture, "app", key, &[]));
    assert_eq!(report["before"]["state"], "nonempty");
    assert_eq!(report["after"]["state"], "nonempty");
    assert_eq!(
        report["changes"],
        serde_json::json!({
            "state": false, "container": false, "interpolation": true
        })
    );

    let same = compare_json(
        &fixture,
        key,
        &[
            "--env-file",
            "flags-first.env",
            "--compare-env-file",
            "flags-first.env",
        ],
    );
    assert_eq!(same["before"], same["after"]);
    assert_eq!(
        same["changes"],
        serde_json::json!({
            "state": false, "container": false, "interpolation": false
        })
    );

    let text = fixture.trace(
        "app",
        key,
        &["--compare-env-file", "flags-first.env"],
        "text",
    );
    check_redacted(&text);
    assert!(text.status.success());
    assert!(String::from_utf8_lossy(&text.stdout).contains(key));
}

#[test]
fn comparison_gate_keeps_reports_and_distinguishes_change_from_error() {
    let fixture = Fixture::new();
    let key = "FROM_DEFAULTS";
    let changed = ["--compare-env-file", "flags-first.env"];
    let changed_gate = ["--compare-env-file", "flags-first.env", "--fail-on-change"];
    let same_gate = [
        "--env-file",
        "flags-first.env",
        "--compare-env-file",
        "flags-first.env",
        "--fail-on-change",
    ];
    for format in ["text", "json"] {
        let before = fixture.trace("app", key, &changed, format);
        let gated = fixture.trace("app", key, &changed_gate, format);
        let same = fixture.trace("app", key, &same_gate, format);
        for output in [&before, &gated, &same] {
            check_redacted(output);
        }
        assert_eq!(before.status.code(), Some(0));
        assert_eq!(gated.status.code(), Some(1));
        assert_eq!(same.status.code(), Some(0));
        assert_eq!(gated.stdout, before.stdout);
        let missing = fixture.trace(
            "app",
            key,
            &["--compare-env-file", "absent.env", "--fail-on-change"],
            format,
        );
        check_redacted(&missing);
        assert_eq!(missing.status.code(), Some(2));
    }
    let state_changed = fixture.trace(
        "app",
        key,
        &[
            "--env-file",
            "flags-first.env",
            "--compare-env-file",
            "flags-last.env",
            "--fail-on-change",
        ],
        "json",
    );
    check_redacted(&state_changed);
    assert_eq!(state_changed.status.code(), Some(1));
}

#[test]
fn comparison_gate_rejects_single_trace_and_repeated_flag() {
    let fixture = Fixture::new();
    for options in [
        vec!["--fail-on-change"],
        vec![
            "--compare-env-file",
            "flags-first.env",
            "--fail-on-change",
            "--fail-on-change",
        ],
        vec![
            "--compare-env-file",
            "flags-first.env",
            "--fail-on-change",
            "--expect",
            "nonempty",
        ],
    ] {
        let output = fixture.trace("app", "FROM_DEFAULTS", &options, "json");
        check_redacted(&output);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn invalid_inputs_are_errors_not_secret_echoes() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("compose.yaml"),
        "services:\n  app:\n    image: example.invalid/trace:never-run\n    environment: [syntax-marker-do-not-print,\n"
    ).unwrap();
    for format in ["json", "text"] {
        let output = fixture.trace("app", "DIRECT", &[], format);
        check_redacted(&output);
        assert_eq!(output.status.code(), Some(2));
    }
}

#[test]
fn required_interpolation_treats_its_error_message_as_private() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("compose.yaml"),
        "services:\n  app:\n    image: example.invalid/trace:never-run\n    environment:\n      DIRECT: \"${CET_ABSENT:?custom-marker-do-not-print}\"\n"
    ).unwrap();
    for format in ["text", "json"] {
        let output = fixture.trace("app", "DIRECT", &[], format);
        check_redacted(&output);
        assert_eq!(output.status.code(), Some(2));
    }
}

#[test]
fn invalid_cli_returns_usage_code() {
    let fixture = Fixture::new();
    let output = fixture
        .cmd(env!("CARGO_BIN_EXE_compose-env-trace"))
        .output()
        .unwrap();
    check_redacted(&output);
    assert_eq!(output.status.code(), Some(2));
}

// Accept a standalone Compose binary for config-only checks on hosts with no
// Docker client. Treat the override as one executable path, not a shell command.
fn compose_command(f: &Fixture) -> Command {
    if let Some(executable) = std::env::var_os("COMPOSE_BIN") {
        f.cmd(executable)
    } else {
        let mut cmd = f.cmd("docker");
        cmd.arg("compose");
        cmd
    }
}

fn docker_available(f: &Fixture) -> bool {
    compose_command(f)
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn oracle(fixture: &Fixture, path: &str, flags: &[&str]) -> Value {
    let output = compose_command(fixture)
        .args(["--project-name", "tracefixture", "-f", path])
        .args(flags)
        .args(["config", "--format", "json"])
        .output()
        .expect("Docker Compose command unavailable");
    // Compose's stdout intentionally contains synthetic test values. Never echo it.
    assert!(
        output.status.success(),
        "Compose config failed for synthetic fixture"
    );
    serde_json::from_slice(&output.stdout).expect("Compose config did not emit JSON")
}

fn oracle_state(service: &Value, key: &str) -> &'static str {
    assert!(service.is_object(), "service missing from Docker oracle");
    match service.get("environment").and_then(|e| e.get(key)) {
        None | Some(Value::Null) => "missing",
        Some(Value::String(s)) if s.is_empty() => "empty",
        Some(Value::String(_)) => "nonempty",
        _ => panic!("unexpected state from Docker Compose"),
    }
}

#[test]
fn rendered_states_match_real_compose_if_installed() {
    let fixture = Fixture::new();
    if !docker_available(&fixture) {
        assert!(
            std::env::var_os("CET_REQUIRE_DOCKER_COMPOSE").is_none(),
            "real Docker Compose is mandatory in this run"
        );
        eprintln!("SKIP Docker parity: docker compose version unavailable; run with CET_REQUIRE_DOCKER_COMPOSE=1 to require the oracle");
        return;
    }
    for flags in [
        &[][..],
        &[
            "--env-file",
            "flags-first.env",
            "--env-file",
            "flags-last.env",
        ][..],
        &[
            "--env-file",
            "flags-last.env",
            "--env-file",
            "flags-first.env",
        ][..],
    ] {
        let config = oracle(&fixture, "compose.yaml", flags);
        for &(service, key, _) in CASES {
            let docker = oracle_state(&config["services"][service], key);
            let result = trace_json(&fixture, service, key, flags);
            assert_eq!(
                result["state"], docker,
                "Compose disagrees on {service}.{key}"
            );
        }
    }
}

#[test]
fn explicit_file_anchors_implicit_dotenv_to_the_project_directory() {
    let fixture = Fixture::new();
    fs::write(
        fixture.0.join(".env"),
        "CET_MODE=\nCET_CWD_ONLY=cwd-marker-do-not-print\n",
    )
    .unwrap();
    fs::create_dir(fixture.0.join("project")).unwrap();
    fs::write(
        fixture.0.join("project/.env"),
        "CET_MODE=project-marker-do-not-print\n",
    )
    .unwrap();
    let path = "project/compose.yaml";
    fs::write(
        fixture.0.join(path),
        "services: {web: {image: 'example.invalid/trace:never-run', environment: [CET_MODE, CET_CWD_ONLY]}}\n",
    ).unwrap();
    let config = docker_available(&fixture).then(|| oracle(&fixture, path, &[]));
    for (key, state) in [("CET_MODE", "nonempty"), ("CET_CWD_ONLY", "missing")] {
        let output = fixture.trace_at(path, "web", key, &[], "json");
        check_redacted(&output);
        assert!(output.status.success());
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["state"], state, "wrong state for {key}");
        if let Some(config) = &config {
            assert_eq!(
                report["state"],
                oracle_state(&config["services"]["web"], key)
            );
        }
    }
}
