//! Trace a selected service declaration without Docker or a shell.
//!
//! An arena holds provenance, not plaintext. Interpolation predicates only test
//! set/unset/empty, so a nonempty source can be replaced by a constant marker.
//! File names are never constructed from expanded values.
use crate::{
    dotenv::parse_dotenv,
    expand::expand,
    manifest::{parse_service_optional, EnvFile},
};
use serde_json::{json, Value};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf, Prefix};

type Scope = BTreeMap<String, Vec<usize>>;
const MAX_COMPOSE_LAYERS: usize = 16;
const MAX_SERVICE_ENV_FILES: usize = 128;
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const SPECIAL: &[&str] = &[
    "COMPOSE_FILE",
    "COMPOSE_ENV_FILES",
    "COMPOSE_DISABLE_ENV_FILE",
];

#[derive(Clone, Copy, PartialEq)]
enum State {
    Missing,
    Empty,
    Nonempty,
}

impl State {
    fn of(v: &str) -> Self {
        if v.is_empty() {
            Self::Empty
        } else {
            Self::Nonempty
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Empty => "empty",
            Self::Nonempty => "nonempty",
        }
    }
    fn marker(self) -> Option<String> {
        match self {
            Self::Missing => None,
            Self::Empty => Some(String::new()),
            Self::Nonempty => Some("x".into()),
        }
    }
}

struct Ref {
    key: String,
    branch: &'static str,
    // Indices in precedence order. The first is the lookup winner.
    candidates: Vec<usize>,
}
struct Node {
    source: &'static str,
    location: Option<(String, usize)>,
    state: State,
    inputs: Vec<Ref>,
}

fn lookup(scopes: &[&Scope], k: &str) -> Vec<usize> {
    scopes
        .iter()
        .filter_map(|s| s.get(k))
        .flat_map(|entries| entries.iter().rev().copied())
        .collect()
}

fn safe_name(s: &str, service: bool) -> bool {
    let mut bytes = s.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_' || (service && b.is_ascii_digit()))
        && bytes.all(|b| {
            b.is_ascii_alphanumeric() || b == b'_' || (service && matches!(b, b'.' | b'-'))
        })
}

fn label(path: &Path, root: &Path) -> String {
    let relative = path.strip_prefix(root).ok().filter(|p| {
        p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    });
    let candidate = relative
        .or_else(|| path.file_name().map(Path::new))
        .and_then(Path::to_str)
        .unwrap_or("");
    // Native Windows paths use backslashes; report the same relative path
    // spelling used by the fixtures and Linux reports.
    #[cfg(windows)]
    let normalized = candidate.replace('\\', "/");
    #[cfg(windows)]
    let candidate = normalized.as_str();
    if !candidate.is_empty()
        && candidate
            .chars()
            .all(|c| c.is_alphanumeric() || " /_.,-".contains(c))
    {
        candidate.to_owned()
    } else {
        "<source>".into()
    }
}

fn local(path: &Path) -> bool {
    // Windows canonicalize uses a verbatim drive prefix (\\?\C:\).
    // Accept this specific local drive form, but never UNC/device prefixes.
    let prefix = match path.components().next() {
        Some(Component::Prefix(p)) => Some(p.kind()),
        _ => None,
    };
    if prefix.is_some()
        && (!matches!(prefix, Some(Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || !path.is_absolute())
    {
        return false;
    }
    path.to_str().is_some_and(|s| {
        !s.is_empty()
            && s != "-"
            && !s.contains("://")
            && !s.starts_with("//")
            && (!s.starts_with("\\\\") || matches!(prefix, Some(Prefix::VerbatimDisk(_))))
            && !s.chars().any(char::is_control)
    })
}

#[cfg(all(test, windows))]
#[test]
fn windows_paths_keep_local_drives_and_reject_network_or_device_names() {
    assert!(local(Path::new(r"C:\work\compose.yaml")));
    assert!(local(Path::new(r"\\?\C:\work\compose.yaml")));
    for path in [
        r"\\host\share\compose.yaml",
        r"\\?\UNC\host\share\compose.yaml",
        r"\\.\PhysicalDrive0",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1\compose.yaml",
        r"C:relative.yaml",
    ] {
        assert!(!local(Path::new(path)), "unexpectedly accepted {path}");
    }
    assert_eq!(
        label(
            Path::new(r"C:\work\nested\shared.env"),
            Path::new(r"C:\work"),
        ),
        "nested/shared.env"
    );
}

// Local CI mode, set only by the explicit check-workspace subcommand.
static READ_ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn confine_reads_to(root: &Path) -> Result<(), String> {
    let root = fs::canonicalize(root).map_err(|_| "workspace is unavailable")?;
    READ_ROOT
        .set(root)
        .map_err(|_| "workspace already set".into())
}

pub fn checked_path(path: &Path, optional: bool) -> Result<Option<PathBuf>, String> {
    let Some(root) = READ_ROOT.get() else {
        return Ok(Some(path.to_owned()));
    };
    let resolved = match fs::canonicalize(path) {
        Ok(resolved) => resolved,
        Err(error) if optional && error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("input is unavailable in the workspace".into()),
    };
    let relative = resolved
        .strip_prefix(root)
        .map_err(|_| "input is outside the workspace")?;
    if relative
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
    {
        return Err("Git metadata is not a configuration input".into());
    }
    Ok(Some(resolved))
}

fn read(path: &Path, base: &Path, required: bool) -> Result<Option<String>, String> {
    if !local(path) {
        return Err("only local regular files are supported".into());
    }
    let display = label(path, base);
    let Some(path) = checked_path(path, !required)? else {
        return Ok(None);
    };
    match fs::metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound && !required => return Ok(None),
        Err(_) => return Err(format!("cannot read source: {display}")),
        Ok(m) if !m.is_file() || m.len() > MAX_BYTES => {
            return Err(format!(
                "expected a regular file of at most 4 MiB: {display}"
            ))
        }
        Ok(_) => {}
    }
    let mut text = String::new();
    File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|_| format!("cannot read UTF-8 source: {display}"))?;
    if text.len() as u64 > MAX_BYTES {
        return Err("source exceeds 4 MiB".into());
    }
    Ok(Some(text))
}

fn reference(key: &str, branch: &'static str, scopes: &[&Scope]) -> Result<Ref, String> {
    let candidates = lookup(scopes, key);
    if candidates.is_empty() && key == "COMPOSE_PROJECT_NAME" {
        return Err(
            "implicit COMPOSE_PROJECT_NAME is outside this trace; supply it explicitly".into(),
        );
    }
    Ok(Ref {
        key: key.to_owned(),
        branch,
        candidates,
    })
}

fn evaluate(
    nodes: &[Node],
    key: &str,
    value: Option<&str>,
    interpolate: bool,
    scopes: &[&Scope],
) -> Result<(State, Vec<Ref>), String> {
    let Some(value) = value else {
        let r = reference(key, "pass-through", scopes)?;
        let state = r
            .candidates
            .first()
            .map_or(State::Missing, |&i| nodes[i].state);
        return Ok((state, vec![r]));
    };
    if !interpolate || !value.contains('$') {
        return Ok((State::of(value), vec![]));
    }
    let (result, seen) = expand(value, |k| {
        lookup(scopes, k)
            .first()
            .and_then(|&i| nodes[i].state.marker())
    })?;
    let refs = seen
        .into_iter()
        .map(|r| reference(&r.key, r.branch, scopes))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((State::of(&result), refs))
}

fn insert(nodes: &mut Vec<Node>, scope: &mut Scope, key: String, node: Node) -> Result<(), String> {
    let ids = scope.entry(key).or_default();
    if ids.len() >= 256 || nodes.len() >= 65536 {
        return Err("source exceeds supported declaration count".into());
    }
    ids.push(nodes.len());
    nodes.push(node);
    Ok(())
}

struct DotFile<'a> {
    path: &'a Path,
    source: &'static str,
    required: bool,
    raw: bool,
}

fn load(
    f: DotFile<'_>,
    project_dir: &Path,
    nodes: &mut Vec<Node>,
    higher: &[&Scope],
    target: &mut Scope,
) -> Result<(), String> {
    let Some(text) = read(f.path, project_dir, f.required)? else {
        return Ok(());
    };
    let file = label(f.path, project_dir);
    let entries = parse_dotenv(&text, f.raw).map_err(|e| format!("{file}: {e}"))?;
    for e in entries {
        if f.source != "service-env-file" && SPECIAL.contains(&e.key.as_str()) {
            return Err(format!(
                "{file}:{}: implicit Compose file/env discovery is unsupported",
                e.line
            ));
        }
        let mut scopes = higher.to_vec();
        scopes.push(target);
        // Bare entries in dotenv differ from YAML pass-through in how Compose
        // versions resolve prior assignments. Do not invent an attribution.
        if e.value.is_none() {
            return Err(format!(
                "{file}:{}: bare dotenv keys are unsupported; use KEY= or explicit interpolation",
                e.line
            ));
        }
        let (state, inputs) = evaluate(nodes, &e.key, e.value.as_deref(), e.interpolate, &scopes)
            .map_err(|e2| format!("{file}:{}: {e2}", e.line))?;
        insert(
            nodes,
            target,
            e.key,
            Node {
                source: f.source,
                location: Some((file.clone(), e.line)),
                state,
                inputs,
            },
        )?;
    }
    Ok(())
}

fn describe(node: &Node) -> Value {
    let mut value = json!({"source":node.source,"state":node.state.name()});
    if let Some((path, line)) = &node.location {
        value["file"] = json!(path);
        value["line"] = json!(line);
    }
    value
}

fn rows(nodes: &[Node], start: &[Ref]) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    let mut visited = BTreeSet::new();
    let mut todo: Vec<_> = start.iter().rev().collect();
    while let Some(r) = todo.pop() {
        let mut row = if let Some(&i) = r.candidates.first() {
            if visited.insert(i) {
                todo.extend(nodes[i].inputs.iter().rev());
            }
            describe(&nodes[i])
        } else {
            json!({"source":"unset","state":"missing"})
        };
        row["key"] = json!(r.key);
        row["branch"] = json!(r.branch);
        if r.candidates.len() > 1 {
            row["shadowed"] = Value::Array(
                r.candidates[1..]
                    .iter()
                    .map(|&i| describe(&nodes[i]))
                    .collect(),
            );
        }
        out.push(row);
        if out.len() > 8192 {
            return Err("trace dependency graph exceeds supported size".into());
        }
    }
    Ok(out)
}

/// Resolve Compose-level declarations from explicit files, not image ENV or
/// `docker run -e`. The invocation directory anchors all Compose file paths
/// and explicit --env-file paths; the first file anchors the project.
pub fn trace_layers(
    compose_files: &[PathBuf],
    service: &str,
    key: &str,
    env_files: &[PathBuf],
    environ: &BTreeMap<String, String>,
    cwd: &Path,
) -> Result<Value, String> {
    if !safe_name(key, false) {
        return Err("invalid service or variable name".into());
    }
    prepare_service(compose_files, service, env_files, environ, cwd)?.report(key)
}

// All stored inputs are redacted provenance for one service and one invocation.
pub(crate) struct PreparedService<'a> {
    name: &'a str,
    nodes: Vec<Node>,
    shell: Scope,
    primary: Scope,
    inline: Scope,
    files: Scope,
}

pub(crate) fn prepare_service<'a>(
    compose_files: &[PathBuf],
    service: &'a str,
    env_files: &[PathBuf],
    environ: &BTreeMap<String, String>,
    cwd: &Path,
) -> Result<PreparedService<'a>, String> {
    if !safe_name(service, true) {
        return Err("invalid service or variable name".into());
    }
    if !(1..=MAX_COMPOSE_LAYERS).contains(&compose_files.len()) {
        return Err("provide 1 to 16 Compose files".into());
    }
    if compose_files.iter().chain(env_files).any(|p| !local(p)) {
        return Err("only local files are supported".into());
    }
    if SPECIAL.iter().any(|k| environ.contains_key(*k)) {
        return Err("implicit Compose file/env discovery is unsupported; unset COMPOSE_FILE, COMPOSE_ENV_FILES and COMPOSE_DISABLE_ENV_FILE".into());
    }
    if env_files.len() > 128 {
        return Err("too many explicit env files".into());
    }
    let cwd = fs::canonicalize(cwd).map_err(|_| "working directory is unavailable")?;
    let base = cwd.join(&compose_files[0]);
    let parent = base.parent().ok_or("missing compose file name")?;
    let root = fs::canonicalize(parent).map_err(|_| "compose directory is unavailable")?;
    let mut nodes = Vec::new();
    let mut shell = Scope::new();
    for (k, v) in environ {
        if safe_name(k, false) {
            insert(
                &mut nodes,
                &mut shell,
                k.clone(),
                Node {
                    source: "shell",
                    location: None,
                    state: State::of(v),
                    inputs: vec![],
                },
            )?;
        }
    }
    let mut primary = Scope::new();
    if env_files.is_empty() {
        // Explicit -f selects the project at the first file's directory,
        // including its default .env. A two-directory COMPOSE_FILE discovery
        // pass is intentionally out of scope.
        load(
            DotFile {
                path: &root.join(".env"),
                source: if cwd == root {
                    "pwd-dotenv"
                } else {
                    "project-dotenv"
                },
                required: false,
                raw: false,
            },
            &root,
            &mut nodes,
            &[&shell],
            &mut primary,
        )?;
    } else {
        for file in env_files {
            load(
                DotFile {
                    path: &cwd.join(file),
                    source: "cli-env-file",
                    required: true,
                    raw: false,
                },
                &root,
                &mut nodes,
                &[&shell],
                &mut primary,
            )?;
        }
    }
    let context = [&shell, &primary];
    let mut inline = Scope::new();
    let mut service_seen = false;
    let mut service_files: Vec<EnvFile> = Vec::new();
    let mut file_slots = BTreeMap::new();
    let mut declarations = 0;
    for source in compose_files {
        let source = cwd.join(source);
        let parent = source.parent().ok_or("missing compose file name")?;
        let dir = fs::canonicalize(parent).map_err(|_| "compose directory is unavailable")?;
        let compose = dir.join(source.file_name().ok_or("missing compose file name")?);
        let name = label(&compose, &root);
        let text = read(&compose, &root, true)?.ok_or("missing compose file")?;
        let Some(layer) =
            parse_service_optional(&text, service).map_err(|e| format!("{name}: {e}"))?
        else {
            continue;
        };
        service_seen = true;
        for e in layer.environment {
            // Compose evaluates substitutions with the global project context
            // before merging files. An override does not expand against its
            // own or older Compose environment declarations.
            let (state, inputs) = evaluate(&nodes, &e.key, e.value.as_deref(), true, &context)
                .map_err(|err| format!("{name}:{}: {err}", e.line))?;
            insert(
                &mut nodes,
                &mut inline,
                e.key,
                Node {
                    state,
                    inputs,
                    source: "environment",
                    location: Some((name.clone(), e.line)),
                },
            )?;
        }
        let mut layer_paths = BTreeMap::new();
        for f in layer.env_files {
            declarations += 1;
            if declarations > MAX_SERVICE_ENV_FILES {
                return Err("too many service env files".into());
            }
            if !local(Path::new(&f.path)) || f.path.contains('$') || f.path.starts_with('~') {
                return Err(format!(
                    "{name}:{}: only literal local env_file paths are supported",
                    f.line
                ));
            }

            if let Some(previous) = layer_paths.insert(f.path.clone(), (f.required, f.raw)) {
                if previous != (f.required, f.raw) {
                    return Err(format!(
                        "{name}:{}: conflicting options for repeated env_file path in one layer",
                        f.line
                    ));
                }
            }

            // Compose 5.8.1 appends distinct env_file paths and replaces
            // declarations of the same literal path at its first position.
            // Compose resolves relative paths only after this merge.
            match file_slots.entry(f.path.clone()) {
                Entry::Occupied(slot) => service_files[*slot.get()] = f,
                Entry::Vacant(slot) => {
                    slot.insert(service_files.len());
                    service_files.push(f);
                }
            }
        }
    }
    if !service_seen {
        return Err("service not found in supplied Compose files".into());
    }
    // Unresolved inline keys mask assignments in the final map, but are not
    // lookup sources for interpolation inside service env files.
    let inline_values: Scope = inline
        .iter()
        .filter_map(|(k, ids)| {
            ids.last()
                .filter(|i| nodes[**i].state != State::Missing)
                .map(|&i| (k.clone(), vec![i]))
        })
        .collect();
    let mut files = Scope::new();
    for f in service_files {
        load(
            DotFile {
                path: &root.join(&f.path),
                source: "service-env-file",
                required: f.required,
                raw: f.raw,
            },
            &root,
            &mut nodes,
            &[&shell, &primary, &inline_values],
            &mut files,
        )?;
    }
    Ok(PreparedService {
        name: service,
        nodes,
        shell,
        primary,
        inline,
        files,
    })
}

impl PreparedService<'_> {
    // Caller supplies a validated key (trace CLI or validated policy).
    pub(crate) fn report(&self, key: &str) -> Result<Value, String> {
        let Self {
            name: service,
            nodes,
            shell,
            primary,
            inline,
            files,
        } = self;
        let candidates = lookup(&[inline, files], key);
        let container = candidates
            .iter()
            .enumerate()
            .map(|(rank, &i)| {
                let mut row = describe(&nodes[i]);
                row["selected"] = json!(rank == 0);
                row
            })
            .collect::<Vec<_>>();
        let (state, interpolation) = match candidates.first() {
            Some(&i) => (nodes[i].state, rows(nodes, &nodes[i].inputs)?),
            None => {
                let env = lookup(&[shell, primary], key);
                let refs = if env.is_empty() {
                    vec![]
                } else {
                    vec![Ref {
                        key: key.into(),
                        branch: "not-injected",
                        candidates: env,
                    }]
                };
                (State::Missing, rows(nodes, &refs)?)
            }
        };
        Ok(
            json!({"schema_version":1,"service":service,"key":key,"state":state.name(),
        "stages":{"container":container,"interpolation":interpolation}}),
        )
    }
}

#[cfg(test)]
fn trace(
    compose_file: &Path,
    service: &str,
    key: &str,
    env_files: &[PathBuf],
    environ: &BTreeMap<String, String>,
    cwd: &Path,
) -> Result<Value, String> {
    trace_layers(
        &[compose_file.into()],
        service,
        key,
        env_files,
        environ,
        cwd,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "cet-core-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            for (name, text) in files {
                let path = dir.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            Self(dir)
        }
        fn report(&self, key: &str, envs: &[&str], shell: &[(&str, &str)]) -> Value {
            trace(
                Path::new("compose.yaml"),
                "web",
                key,
                &envs.iter().map(PathBuf::from).collect::<Vec<_>>(),
                &shell
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                &self.0,
            )
            .unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    const SECRET: &str = "marker-never-show";
    #[test]
    fn winner_is_inline_even_when_explicitly_unset() {
        let f = Fixture::new(&[
            (
                "compose.yaml",
                "services:\n  web:\n    env_file: [a.env, b.env]\n    environment:\n      TOKEN:\n",
            ),
            ("a.env", "\nTOKEN=marker-never-show\n"),
            ("b.env", "TOKEN=\n"),
        ]);
        let r = f.report("TOKEN", &[], &[]);
        let c = r["stages"]["container"].as_array().unwrap();
        assert_eq!(r["state"], "missing");
        assert_eq!(c.len(), 3);
        assert_eq!(c[0]["file"], "compose.yaml");
        assert_eq!(c[0]["line"], 5);
        assert_eq!(c[0]["selected"], true);
        assert_eq!(c[1]["file"], "b.env");
        assert_eq!(c[1]["state"], "empty");
        assert_eq!(c[2]["line"], 2);
        assert_eq!(r["stages"]["interpolation"][0]["branch"], "pass-through");
        assert!(!r.to_string().contains(SECRET));
    }

    #[test]
    fn shell_shadows_both_explicit_env_files() {
        let f=Fixture::new(&[("compose.yaml","services:\n  web:\n    environment:\n      RESULT: \"${MODE:-marker-never-show}\"\n"),
            ("one.env","MODE=one\n"),("two.env","\nMODE=two\n"),(".env","MODE=ignored\n")]);
        let r = f.report("RESULT", &["one.env", "two.env"], &[("MODE", "")]);
        assert_eq!(r["state"], "nonempty");
        let i = &r["stages"]["interpolation"][0];
        assert_eq!(i["source"], "shell");
        assert_eq!(i["branch"], "default");
        assert_eq!(i["shadowed"][0]["file"], "two.env");
        assert_eq!(i["shadowed"][0]["line"], 2);
        assert_eq!(i["shadowed"][1]["file"], "one.env");
        assert!(!r.to_string().contains(SECRET));
    }
    #[test]
    fn linked_interpolation_across_scopes_reports_provenance_not_values() {
        let f = Fixture::new(&[
            (
                "compose.yaml",
                "services:\n  web:\n    env_file: service.env\n",
            ),
            (".env", "PREFIX=marker-never-show\nDEST=${PREFIX}\n"),
            ("service.env", "RESULT=${DEST}\n"),
        ]);
        let r = f.report("RESULT", &[], &[]);
        assert_eq!(r["state"], "nonempty");
        let i = r["stages"]["interpolation"].as_array().unwrap();
        assert_eq!(i[0]["key"], "DEST");
        assert_eq!(i[0]["line"], 2);
        assert_eq!(i[1]["key"], "PREFIX");
        assert_eq!(i[1]["line"], 1);
        assert!(!r.to_string().contains(SECRET));
    }
    #[test]
    fn explicit_file_selects_project_dotenv_not_an_unrelated_pwd() {
        let f = Fixture::new(&[
            (".env", "MODE=\n"),
            ("project/.env", "MODE=nonempty\nOWN=present\n"),
            (
                "project/compose.yaml",
                "services:\n  web:\n    environment: [MODE, OWN]\n",
            ),
        ]);
        let run = |k| {
            trace(
                Path::new("project/compose.yaml"),
                "web",
                k,
                &[],
                &BTreeMap::new(),
                &f.0,
            )
            .unwrap()
        };
        let r = run("MODE");
        assert_eq!(r["state"], "nonempty");
        let i = &r["stages"]["interpolation"][0];
        assert_eq!(i["source"], "project-dotenv");
        assert!(i.get("shadowed").is_none());
        assert_eq!(
            run("OWN")["stages"]["interpolation"][0]["source"],
            "project-dotenv"
        );
    }
    #[test]
    fn ambient_value_does_not_create_a_container_declaration() {
        let f = Fixture::new(&[("compose.yaml", "services:\n  web:\n    image: busybox\n")]);
        let r = f.report("AMBIENT", &[], &[("AMBIENT", SECRET)]);
        assert_eq!(r["state"], "missing");
        assert_eq!(r["stages"]["container"], json!([]));
        assert_eq!(r["stages"]["interpolation"][0]["branch"], "not-injected");
        assert!(!r.to_string().contains(SECRET));
    }
    #[test]
    fn optional_missing_source_skips_but_invalid_source_errors() {
        let f = Fixture::new(&[(
            "compose.yaml",
            "services:\n  web:\n    env_file:\n      - path: absent.env\n        required: false\n",
        )]);
        assert_eq!(f.report("NOT_FOUND", &[], &[])["state"], "missing");
        fs::create_dir(f.0.join("absent.env")).unwrap();
        let err = trace(
            Path::new("compose.yaml"),
            "web",
            "NOT_FOUND",
            &[],
            &BTreeMap::new(),
            &f.0,
        )
        .unwrap_err();
        assert!(err.contains("regular file"));
        assert!(!err.contains(f.0.to_str().unwrap()));
    }
    #[test]
    fn untrusted_dynamic_file_path_is_neither_read_nor_expanded_for_display() {
        let f = Fixture::new(&[(
            "compose.yaml",
            "services:\n  web:\n    env_file: \"${NAME}\"\n",
        )]);
        let err = trace(
            Path::new("compose.yaml"),
            "web",
            "X",
            &[],
            &BTreeMap::from([("NAME".into(), SECRET.into())]),
            &f.0,
        )
        .unwrap_err();
        assert!(err.contains("literal"));
        assert!(!err.contains(SECRET));
    }
    #[test]
    fn raw_and_literal_references_are_never_looked_up() {
        let f = Fixture::new(&[
            (
                "compose.yaml",
                "services:\n  web:\n    env_file:\n      - path: raw.env\n        format: raw\n",
            ),
            ("raw.env", "OUTPUT=$UNSET\n"),
        ]);
        let r = f.report("OUTPUT", &[], &[]);
        assert_eq!(r["state"], "nonempty");
        assert_eq!(r["stages"]["interpolation"], json!([]));
    }

    #[test]
    fn overlays_trace_the_winner_and_keep_shadowed_file_names() {
        let f = Fixture::new(&[
            ("base/compose.yaml",
             "services:\n  web:\n    environment: [TOKEN=old, KEEP=keep, LOOKUP=older]\n"),
            ("base/.env","TOKEN=marker-never-show\n"),
            ("private/.env","TOKEN=\n"),
            ("private/overlay.yaml",
             "services:\n  web:\n    environment:\n      TOKEN: ''\n      LOOKUP: \"${TOKEN}\"\n"),
            ("unrelated.yaml","services: {worker: {image: busybox}}\n"),
        ]);
        let run = |key| {
            trace_layers(
                &[
                    "base/compose.yaml".into(),
                    "unrelated.yaml".into(),
                    "private/overlay.yaml".into(),
                ],
                "web",
                key,
                &[],
                &BTreeMap::new(),
                &f.0,
            )
            .unwrap()
        };
        let token = run("TOKEN");
        let rows = token["stages"]["container"].as_array().unwrap();
        assert_eq!(token["state"], "empty");
        assert_eq!(rows[0]["file"], "overlay.yaml");
        assert_eq!(rows[0]["line"], 4);
        assert_eq!(rows[1]["file"], "compose.yaml");
        assert_eq!(rows[1]["selected"], false);
        assert!(!token.to_string().contains("private/"));
        let lookup = run("LOOKUP");
        assert_eq!(lookup["state"], "nonempty");
        assert_eq!(
            lookup["stages"]["interpolation"][0]["source"],
            "project-dotenv"
        );
        assert_eq!(run("KEEP")["state"], "nonempty");
        assert!(!lookup.to_string().contains(SECRET));
    }

    #[test]
    fn overlay_env_files_resolve_from_base_and_replace_matching_paths_in_place() {
        let f = Fixture::new(&[
            (
                "project/compose.yaml",
                "services: {web: {env_file: [a.env, b.env]}}\n",
            ),
            (
                "project/layers/one.yaml",
                "services: {web: {env_file: a.env}}\n",
            ),
            (
                "project/layers/two.yaml",
                "services: {web: {env_file: ./a.env}}\n",
            ),
            ("project/layers/a.env", "OUT=\n"),
            ("project/a.env", "OUT=base\n"),
            ("project/b.env", "OUT=\n"),
        ]);
        let run = |last: &str| {
            trace_layers(
                &["project/compose.yaml".into(), last.into()],
                "web",
                "OUT",
                &[],
                &BTreeMap::new(),
                &f.0,
            )
            .unwrap()
        };
        let one = run("project/layers/one.yaml");
        assert_eq!(one["state"], "empty");
        assert_eq!(one["stages"]["container"].as_array().unwrap().len(), 2);
        assert_eq!(one["stages"]["container"][0]["file"], "b.env");
        let two = run("project/layers/two.yaml");
        assert_eq!(two["state"], "nonempty");
        assert_eq!(two["stages"]["container"].as_array().unwrap().len(), 3);
        assert_eq!(two["stages"]["container"][0]["file"], "a.env");
    }

    #[test]
    fn selected_service_can_be_introduced_by_an_overlay() {
        let f = Fixture::new(&[
            ("base.yaml", "services: {worker: {image: busybox}}\n"),
            ("add.yaml", "services: {web: {environment: {FOUND: yes}}}\n"),
        ]);
        let layers = ["base.yaml".into(), "add.yaml".into()];
        let got = trace_layers(&layers, "web", "FOUND", &[], &BTreeMap::new(), &f.0).unwrap();
        assert_eq!(got["state"], "nonempty");
        assert_eq!(got["stages"]["container"][0]["file"], "add.yaml");
        assert!(trace_layers(&layers, "absent", "FOUND", &[], &BTreeMap::new(), &f.0).is_err());
        assert!(trace_layers(&[], "web", "FOUND", &[], &BTreeMap::new(), &f.0).is_err());
    }
}
