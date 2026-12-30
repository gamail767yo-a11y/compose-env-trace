mod dotenv;
mod expand;
mod manifest;
mod policy;
mod snapshot;
mod trace;

use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

const HELP: &str = "Explain Docker Compose environment variable precedence without showing values.

USAGE
  compose-env-trace SERVICE KEY [-f FILE]... [--env-file FILE]... [--format text|json]
  compose-env-trace trace SERVICE KEY [OPTIONS]
  compose-env-trace check POLICY [-f FILE]... [--env-file FILE]... [--format text|json]
  compose-env-trace check-workspace POLICY [CHECK OPTIONS] (confine reads to current directory)\n  compose-env-trace diff BEFORE AFTER [--fail-on-change] [--format text|json]

OPTIONS
  -f, --file FILE     Local Compose file; repeat for ordered overrides
                       (default: ./compose.yaml only)
  --env-file FILE     Interpolation file; repeat in Compose order
  --compare-env-file FILE  Compare with another ordered set of env files
  --expect STATE      Require missing, empty, or nonempty; useful in CI
  --fail-on-change    Exit 1 on comparison or diff metadata changes
  --format FORMAT     text (default) or json
  -h, --help          Show help
  -V, --version       Show version

The tool checks Compose configuration only, not a running container or image ENV.
Exit 0: report produced and checks met.
Exit 1: an expectation failed, or comparison/diff found changes with --fail-on-change.
Exit 2: invalid input or unsupported configuration.
";

#[derive(Default)]
struct Args {
    service: String,
    key: String,
    files: Vec<PathBuf>,
    env_files: Vec<PathBuf>,
    comparison: Vec<PathBuf>,
    expected: Option<String>,
    fail_on_change: bool,
    json: bool,
}

enum Request {
    Help,
    Version,
    Trace(Args),
}

enum Command {
    Single(Request),
    Check {
        workspace_only: bool,
        policy: PathBuf,
        args: Args,
    },
    Diff {
        before: PathBuf,
        after: PathBuf,
        json: bool,
        fail_on_change: bool,
    },
}

fn command(args: Vec<String>) -> Result<Command, &'static str> {
    let mut args = args.into_iter();
    let Some(action) = args.next() else {
        return parse([]).map(Command::Single);
    };
    match action.as_str() {
        "trace" => parse(args).map(Command::Single),
        "check" | "check-workspace" => {
            let policy = args
                .next()
                .filter(|s| !s.is_empty())
                .ok_or("check requires a policy file")?;
            if matches!(policy.as_str(), "-h" | "--help") {
                return Ok(Command::Single(Request::Help));
            }
            let request = parse(
                ["policy".to_string(), "CHECK".to_string()]
                    .into_iter()
                    .chain(args),
            )?;
            let Request::Trace(args) = request else {
                return Ok(Command::Single(request));
            };
            if args.expected.is_some() || !args.comparison.is_empty() || args.fail_on_change {
                return Err("check uses expected states from the policy; comparison flags apply only to trace");
            }
            Ok(Command::Check {
                workspace_only: action == "check-workspace",
                policy: policy.into(),
                args,
            })
        }
        "diff" => {
            let before = args
                .next()
                .filter(|s| !s.is_empty())
                .ok_or("diff requires two report files")?;
            if matches!(before.as_str(), "-h" | "--help") {
                return Ok(Command::Single(Request::Help));
            }
            let after = args
                .next()
                .filter(|s| !s.is_empty())
                .ok_or("diff requires two report files")?;
            let mut json = false;
            let mut format_set = false;
            let mut fail_on_change = false;
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--format" if !format_set => {
                        format_set = true;
                        json = match args.next().as_deref() {
                            Some("text") => false,
                            Some("json") => true,
                            _ => return Err("format must be text or json"),
                        };
                    }
                    "--fail-on-change" if !fail_on_change => fail_on_change = true,
                    "-h" | "--help" => return Ok(Command::Single(Request::Help)),
                    _ => return Err("unknown or repeated diff option; use --help"),
                }
            }
            Ok(Command::Diff {
                before: before.into(),
                after: after.into(),
                json,
                fail_on_change,
            })
        }
        _ => parse(std::iter::once(action).chain(args)).map(Command::Single),
    }
}

fn valid_key(key: &str) -> bool {
    let mut bytes = key.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn valid_service(service: &str) -> bool {
    let mut bytes = service.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphanumeric())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn parse(args: impl IntoIterator<Item = String>) -> Result<Request, &'static str> {
    let mut it = args.into_iter();
    let mut out = Args::default();
    let mut positionals = Vec::new();
    let mut options = true;
    let mut format_set = false;

    while let Some(arg) = it.next() {
        if options && arg == "--" {
            options = false;
            continue;
        }
        if options {
            match arg.as_str() {
                "-h" | "--help" => return Ok(Request::Help),
                "-V" | "--version" => return Ok(Request::Version),
                "-f" | "--file" => {
                    if out.files.len() == 16 {
                        return Err("at most 16 explicit Compose files are supported");
                    }
                    let file = it
                        .next()
                        .filter(|s| !s.is_empty())
                        .ok_or("missing Compose file")?;
                    out.files.push(PathBuf::from(file));
                    continue;
                }
                "--env-file" => {
                    let file = it
                        .next()
                        .filter(|s| !s.is_empty())
                        .ok_or("missing environment file")?;
                    out.env_files.push(PathBuf::from(file));
                    continue;
                }
                "--compare-env-file" => {
                    let file = it
                        .next()
                        .filter(|s| !s.is_empty())
                        .ok_or("missing comparison environment file")?;
                    out.comparison.push(PathBuf::from(file));
                    continue;
                }
                "--fail-on-change" => {
                    if out.fail_on_change {
                        return Err("fail-on-change was provided twice");
                    }
                    out.fail_on_change = true;
                    continue;
                }
                "--expect" => {
                    if out.expected.is_some() {
                        return Err("expected state was provided twice");
                    }
                    let state = it.next().ok_or("missing expected state")?;
                    if !matches!(state.as_str(), "missing" | "empty" | "nonempty") {
                        return Err("expected state must be missing, empty, or nonempty");
                    }
                    out.expected = Some(state);
                    continue;
                }
                "--format" => {
                    if format_set {
                        return Err("format was provided twice");
                    }
                    format_set = true;
                    out.json = match it.next().as_deref() {
                        Some("text") => false,
                        Some("json") => true,
                        _ => return Err("format must be text or json"),
                    };
                    continue;
                }
                _ if arg.starts_with('-') => return Err("unknown option; use --help"),
                _ => {}
            }
        }
        positionals.push(arg);
    }
    if positionals.len() != 2 {
        return Err("expected exactly one service and one variable name; use --help");
    }
    if !out.comparison.is_empty() && out.expected.is_some() {
        return Err("--expect and --compare-env-file cannot be used together");
    }
    if out.fail_on_change && out.comparison.is_empty() {
        return Err("--fail-on-change requires --compare-env-file or diff");
    }
    out.key = positionals.pop().ok_or("missing variable name")?;
    out.service = positionals.pop().ok_or("missing service")?;
    if !valid_key(&out.key) {
        return Err("invalid environment variable name");
    }
    if !valid_service(&out.service) {
        return Err("invalid Compose service name");
    }
    Ok(Request::Trace(out))
}

fn field<'a>(object: &'a Value, name: &str) -> &'a str {
    object
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or("unknown")
}

fn label(source: &str) -> &str {
    match source {
        "environment" => "service environment",
        "service-env-file" => "service env_file",
        "cli-env-file" => "--env-file",
        "pwd-dotenv" => "working-directory .env",
        "project-dotenv" => "project .env",
        "shell" => "shell",
        "unset" => "not set",
        other => other,
    }
}

fn location(value: &Value) -> String {
    match (
        value.get("file").and_then(Value::as_str),
        value.get("line").and_then(Value::as_u64),
    ) {
        (Some(file), Some(line)) => format!(" at {file}:{line}"),
        (Some(file), None) => format!(" at {file}"),
        _ => String::new(),
    }
}

fn render_text(report: &Value, out: &mut dyn Write) -> io::Result<()> {
    writeln!(
        out,
        "{}.{}: {}",
        field(report, "service"),
        field(report, "key"),
        field(report, "state")
    )?;
    let stages = report.get("stages").unwrap_or(&Value::Null);
    writeln!(out, "\nContainer environment:")?;
    let candidates = stages.get("container").and_then(Value::as_array);
    let references = stages.get("interpolation").and_then(Value::as_array);
    if candidates.is_none_or(Vec::is_empty) {
        writeln!(
            out,
            "  Not declared in the supported Compose configuration."
        )?;
        // The first row is the requested key's lookup; later rows may be
        // dependencies. Explain only the positive, undeclared-input case.
        if references.and_then(|rows| rows.first()).is_some_and(|row| {
            field(row, "branch") == "not-injected"
                && matches!(field(row, "state"), "empty" | "nonempty")
        }) {
            writeln!(out, "  This key is available for Compose interpolation, but the service does not pass it through environment or env_file.")?;
        }
    }
    for c in candidates.into_iter().flatten() {
        let outcome = if c.get("selected").and_then(Value::as_bool) == Some(true) {
            "selected"
        } else {
            "shadowed"
        };
        writeln!(
            out,
            "  {outcome}: {}{} ({})",
            label(field(c, "source")),
            location(c),
            field(c, "state")
        )?;
    }
    writeln!(out, "\nInterpolation and inherited values:")?;
    if references.is_none_or(Vec::is_empty) {
        writeln!(out, "  No substitution was needed for this variable.")?;
    }
    for r in references.into_iter().flatten() {
        writeln!(
            out,
            "  {}: {}{} ({}, {})",
            field(r, "key"),
            label(field(r, "source")),
            location(r),
            field(r, "state"),
            field(r, "branch")
        )?;
        if let Some(shadowed) = r.get("shadowed").and_then(Value::as_array) {
            for source in shadowed {
                writeln!(
                    out,
                    "    shadowed: {}{} ({})",
                    label(field(source, "source")),
                    location(source),
                    field(source, "state")
                )?;
            }
        }
    }
    writeln!(
        out,
        "\nValues hidden. Image ENV and runtime overrides are not evaluated."
    )
}

fn comparison(before: Value, after: Value) -> Value {
    let changes = serde_json::json!({
        "state": before["state"] != after["state"],
        "container": before["stages"]["container"] != after["stages"]["container"],
        "interpolation": before["stages"]["interpolation"] != after["stages"]["interpolation"],
    });
    serde_json::json!({
        "schema_version": 1, "mode": "compare",
        "service": before["service"], "key": before["key"],
        "before": before, "after": after, "changes": changes
    })
}

fn report_changed(report: &Value) -> bool {
    ["state", "container", "interpolation"]
        .into_iter()
        .any(|f| report["changes"][f].as_bool() == Some(true))
}

fn render_comparison(report: &Value, out: &mut dyn Write) -> io::Result<()> {
    let before = &report["before"];
    let after = &report["after"];
    writeln!(
        out,
        "{}.{}: {} -> {}",
        field(report, "service"),
        field(report, "key"),
        field(before, "state"),
        field(after, "state")
    )?;
    let changes = &report["changes"];
    for (key, label) in [
        ("state", "State"),
        ("container", "Container sources"),
        ("interpolation", "Interpolation sources"),
    ] {
        let result = if changes[key].as_bool() == Some(true) {
            "changed"
        } else {
            "unchanged"
        };
        writeln!(out, "  {label}: {result}")?;
    }
    writeln!(out, "\n--- Baseline ---")?;
    render_text(before, out)?;
    writeln!(out, "\n--- Comparison ---")?;
    render_text(after, out)?;
    writeln!(
        out,
        "\nOnly states and source metadata are compared, not values. The shell is shared."
    )
}

fn json_report(out: &mut dyn Write, report: &Value) -> Result<(), &'static str> {
    serde_json::to_writer_pretty(&mut *out, report).map_err(|_| "could not write JSON output")?;
    writeln!(out).map_err(|_| "could not write output")
}

fn shell_env() -> BTreeMap<String, String> {
    env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

fn print_check(out: &mut dyn Write, report: &Value) -> io::Result<()> {
    let summary = &report["summary"];
    writeln!(
        out,
        "Policy: {} passed, {} failed, {} unresolved",
        summary["passed"], summary["failed"], summary["errors"]
    )?;
    for row in report["checks"].as_array().into_iter().flatten() {
        if row.get("error").is_some() {
            writeln!(
                out,
                "  ERROR {}.{}: could not resolve configuration",
                field(row, "service"),
                field(row, "key")
            )?;
            continue;
        }
        let result = if row["matched"].as_bool() == Some(true) {
            "PASS"
        } else {
            "FAIL"
        };
        let resolved = &row["report"];
        let winner = resolved["stages"]["container"]
            .as_array()
            .and_then(|entries| {
                entries
                    .iter()
                    .find(|node| node["selected"].as_bool() == Some(true))
            });
        let origin = winner
            .map(|node| format!("; {}{}", label(field(node, "source")), location(node)))
            .unwrap_or_default();
        writeln!(
            out,
            "  {result} {}.{}: {} (expected {}){origin}",
            field(row, "service"),
            field(row, "key"),
            field(row, "state"),
            field(row, "expected")
        )?;
    }
    writeln!(out, "Values hidden.")
}

fn print_diff(out: &mut dyn Write, report: &Value) -> io::Result<()> {
    writeln!(
        out,
        "{}.{}: {} -> {}",
        field(report, "service"),
        field(report, "key"),
        field(report, "before_state"),
        field(report, "after_state")
    )?;
    for (key, name) in [
        ("state", "State"),
        ("container", "Container sources"),
        ("interpolation", "Interpolation sources"),
    ] {
        let changed = report["changes"][key].as_bool() == Some(true);
        writeln!(
            out,
            "  {name}: {}",
            if changed { "changed" } else { "unchanged" }
        )?;
    }
    writeln!(out, "Compared report states and origins, not values.")
}

fn compose_files(files: Vec<PathBuf>) -> Vec<PathBuf> {
    if files.is_empty() {
        vec![PathBuf::from("compose.yaml")]
    } else {
        files
    }
}

fn run() -> Result<ExitCode, String> {
    let args = env::args_os()
        .skip(1)
        .map(|s| s.into_string())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "arguments must be valid UTF-8")?;
    let mut output = io::stdout().lock();
    let mut exit = ExitCode::SUCCESS;
    let request = match command(args)? {
        Command::Single(request) => request,
        Command::Check {
            policy: path,
            args,
            workspace_only,
        } => {
            let cwd = env::current_dir().map_err(|_| "could not identify working directory")?;
            if workspace_only {
                trace::confine_reads_to(&cwd)?;
            }
            let files = compose_files(args.files);
            let report = policy::check_policy(&path, &files, &args.env_files, &shell_env(), &cwd)?;
            if args.json {
                json_report(&mut output, &report)?;
            } else {
                print_check(&mut output, &report).map_err(|_| "could not write output")?;
            }
            let code = if report["summary"]["errors"].as_u64().unwrap_or(0) > 0 {
                2
            } else if report["summary"]["failed"].as_u64().unwrap_or(0) > 0 {
                1
            } else {
                0
            };
            return Ok(ExitCode::from(code));
        }
        Command::Diff {
            before,
            after,
            json,
            fail_on_change,
        } => {
            let report = snapshot::diff_snapshots(&before, &after)?;
            if json {
                json_report(&mut output, &report)?;
            } else {
                print_diff(&mut output, &report).map_err(|_| "could not write output")?;
            }
            let changed = report_changed(&report);
            return Ok(ExitCode::from(u8::from(fail_on_change && changed)));
        }
    };
    match request {
        Request::Help => write!(output, "{HELP}").map_err(|_| "could not write output")?,
        Request::Version => writeln!(output, "compose-env-trace {}", env!("CARGO_PKG_VERSION"))
            .map_err(|_| "could not write output")?,
        Request::Trace(args) => {
            let cwd = env::current_dir().map_err(|_| "could not identify working directory")?;
            let shell = env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
                .collect::<BTreeMap<_, _>>();
            let files = compose_files(args.files);
            let mut report = trace::trace_layers(
                &files,
                &args.service,
                &args.key,
                &args.env_files,
                &shell,
                &cwd,
            )?;
            let comparing = !args.comparison.is_empty();
            if comparing {
                let after = trace::trace_layers(
                    &files,
                    &args.service,
                    &args.key,
                    &args.comparison,
                    &shell,
                    &cwd,
                )?;
                report = comparison(report, after);
                if args.fail_on_change && report_changed(&report) {
                    exit = ExitCode::from(1);
                }
            }
            if let Some(expected) = args.expected {
                let matches = field(&report, "state") == expected;
                report["expectation"] = serde_json::json!({"state":expected,"matched":matches});
                if !matches {
                    exit = ExitCode::from(1);
                }
            }
            if args.json {
                serde_json::to_writer_pretty(&mut output, &report)
                    .map_err(|_| "could not write JSON output")?;
                writeln!(output).map_err(|_| "could not write output")?;
            } else if comparing {
                render_comparison(&report, &mut output).map_err(|_| "could not write output")?;
            } else {
                render_text(&report, &mut output).map_err(|_| "could not write output")?;
                if let Some(check) = report.get("expectation") {
                    let verdict = if check["matched"].as_bool() == Some(true) {
                        "met"
                    } else {
                        "not met"
                    };
                    writeln!(output, "Expected {}: {verdict}.", field(check, "state"))
                        .map_err(|_| "could not write output")?;
                }
            }
        }
    }
    Ok(exit)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("compose-env-trace: {error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;
    fn parse_args(args: &[&str]) -> Result<Request, &'static str> {
        parse(args.iter().map(ToString::to_string))
    }

    #[test]
    fn accepts_repeatable_env_files_and_compose_layers() {
        let Request::Trace(a) = parse_args(&[
            "-f",
            "local.yaml",
            "-f",
            "override.yaml",
            "api",
            "_HOST",
            "--env-file",
            "a",
            "--env-file",
            "b",
        ])
        .unwrap() else {
            panic!("expected trace");
        };
        assert_eq!(a.env_files, [PathBuf::from("a"), PathBuf::from("b")]);
        assert_eq!(
            a.files,
            [PathBuf::from("local.yaml"), PathBuf::from("override.yaml")]
        );
    }

    #[test]
    fn errors_do_not_echo_unknown_arguments() {
        assert_eq!(
            parse_args(&["--token=not-for-the-output"]).err(),
            Some("unknown option; use --help")
        );
        assert!(!valid_key("x=hidden"));
    }
}
