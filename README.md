# Compose Env Trace

**[▶ Watch the 30-second video walkthrough (MP4)](https://github.com/gamail767yo-a11y/compose-env-trace/releases/download/v0.3.0/Compose-Env-Trace-V3.mp4)**

[![Rust CLI](https://img.shields.io/badge/Rust-CLI-925333)](https://www.rust-lang.org/) [![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE) [![Verify](https://github.com/gamail767yo-a11y/compose-env-trace/actions/workflows/ci.yml/badge.svg)](https://github.com/gamail767yo-a11y/compose-env-trace/actions/workflows/ci.yml)

**Find the line that made a Docker Compose environment variable empty, without printing its value.** Trace the winning assignment and the assignments it overrides, check expectations in CI, or compare redacted reports across machines. No containers start, and no Docker daemon is required.

**[Try the no-install demo](https://gamail767yo-a11y.github.io/compose-env-trace/)** · **[Download v0.4.0 (Linux x86-64 / Windows x64)](https://github.com/gamail767yo-a11y/compose-env-trace/releases/tag/v0.4.0)** · [**Windows x64 quickstart**](#windows-x64-published-binary-or-tested-source-build) · [Build from source](#quickstart-no-docker-needed)

## Use as a GitHub Action

After checking out your project, add `uses: gamail767yo-a11y/compose-env-trace@7ee37b0a3bc9fdee73ae7ca62eef611d5ab03175`. The defaults look for `compose.yaml` and a checked-in `compose-env-policy.json`. For example, to require a nonempty `DB_HOST`:

```json
{"schema_version":1,"checks":[{"service":"web","key":"DB_HOST","expect":"nonempty"}]}
```

```yaml
name: Compose environment policy
on: [pull_request, push]
permissions: { contents: read }
jobs:
  check:
    runs-on: ubuntu-24.04
    timeout-minutes: 10
    steps:
      - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683 # v4.2.2
        with: { persist-credentials: false }
      - uses: gamail767yo-a11y/compose-env-trace@7ee37b0a3bc9fdee73ae7ca62eef611d5ab03175
```

For overrides, set `with.compose-files` and optionally `with.env-files` to newline-separated repository-relative paths in precedence order; set `with.policy` to choose another policy file. The action builds only **its own** revision with the checked-in Cargo.lock. Requires Linux, Bash, Python 3 and stable Rust 1.85+; the first build downloads locked crates. No Docker installation, tokens or write permissions required.

The action intentionally supplies **no runner environment** for Compose interpolation. Use a checked-in fixture with dummy values for CI. Policy, Compose and referenced env files must resolve inside the checkout and outside Git metadata; no caller scripts are run. Do not give the job secrets or use `pull_request_target`. It runs `check-workspace` and prints only a fixed verdict, without sending reports, filenames or environment values to logs or artifacts. A mismatch or configuration error fails the step. When the CLI runs, the action output `verdict` is one of `passed`, `expectation-mismatch`, `configuration-error`. Compare the actual trace locally with the normal CLI.

Pin third-party actions to a **reviewed full commit SHA**, as in the example. Review later changes before updating the pin.

## See the problem and the fix

Your `service.env` contains a nonempty `DB_HOST`, but `compose.yaml` also contains:

```yaml
services:
  web:
    image: busybox:1.36
    env_file: service.env
    environment:
      DB_HOST: ${DB_HOST}
```

**Before:** When the shell and project interpolation file omit `DB_HOST`, Compose resolves the YAML placeholder to an empty string. That explicit assignment overrides the populated service env file.

```text
web.DB_HOST: empty

Container environment:
  selected: service environment at compose.yaml:6 (empty)
  shadowed: service env_file at service.env:1 (nonempty)

Interpolation and inherited values:
  DB_HOST: not set (missing, value)
```

**After:** Supply the interpolation input in `project-present.env`. The final state becomes nonempty, and the trace explains why:

```text
web.DB_HOST: nonempty

Container environment:
  selected: service environment at compose.yaml:6 (nonempty)
  shadowed: service env_file at service.env:1 (nonempty)

Interpolation and inherited values:
  DB_HOST: --env-file at project-present.env:2 (nonempty, value)
```

The output omits both actual values. See the committed [before](examples/empty-override/before.json) and [after](examples/empty-override/after.json) JSON snapshots. If you want the service env file alone to provide the key, remove the redundant YAML `environment:` assignment in your own file.

**A different case: “I set it in `.env` but never declared it for the service.”**
Run `compose-env-trace web DB_HOST`. If the key exists for interpolation but
neither the service's `environment` nor its `env_file` supplies that key, the text
report explains the distinction and lists the input source below it. The Compose
declaration is **missing**, not **empty**. Only declare the key in the service
if the application actually needs it; image defaults and runtime flags are not checked.

[Worked example: A populated service file, an empty container setting](docs/field-note.md)

[Compare grep, native Compose rendering, and the redacted trace](docs/compare-debugging.md) on the same dummy data.

[Troubleshoot an empty shell variable overriding .env or --env-file](docs/docker-compose-empty-shell-variable.md) (local versus CI).

## Quickstart (no Docker needed)

The [published v0.4.0 release](https://github.com/gamail767yo-a11y/compose-env-trace/releases/tag/v0.4.0) includes tested native Linux x86-64 and Windows x64 binary archives, each with a separate SHA-256 receipt. Download them anonymously using the versioned links below; no Rust or Docker installation is needed for the bundled examples. No prebuilt macOS or ARM binary is offered. Main-branch GitHub Actions artifacts remain separate development downloads. The Homebrew formula still builds the older v0.3.0 source release.

**Homebrew (macOS and Linux):** Install the pinned v0.3.0 release from the [project's Homebrew tap](https://github.com/gamail767yo-a11y/homebrew-tap). The formula builds from source; the first installation may take a few minutes.

```sh
brew install gamail767yo-a11y/tap/compose-env-trace
compose-env-trace --version
```

Alternatively, on Linux with Git, Rust 1.85+ and Cargo, install the latest tagged CLI:

```sh
cargo install --locked --git https://github.com/gamail767yo-a11y/compose-env-trace.git --tag v0.4.0
```

To follow the complete synthetic example below, obtain the example files with a source checkout. Run these commands in a POSIX shell (skip the second installation if you already used the command above):

```sh
git clone --branch v0.4.0 https://github.com/gamail767yo-a11y/compose-env-trace.git
cd compose-env-trace
cargo install --locked --path .
cd examples/empty-override

# Before: missing interpolation input overrides the service env file.
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env

# After: the placeholder is supplied by the project interpolation file.
env -u DB_HOST compose-env-trace web DB_HOST --env-file project-present.env

# Gate the final service state in CI (after exits 0; before exits 1).
env -u DB_HOST compose-env-trace web DB_HOST --env-file project-present.env --expect nonempty
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env --expect nonempty
```

All demo files use dummy data. `cargo install` puts the executable in Cargo's bin directory (normally `~/.cargo/bin`); make sure it is on your PATH. To use the tool in your project, run `compose-env-trace SERVICE KEY -f compose.yaml` from your project's working directory.

**Prebuilt Linux binary (x86-64 only):** Download the [v0.4.0 Linux archive](https://github.com/gamail767yo-a11y/compose-env-trace/releases/download/v0.4.0/compose-env-trace-0.4.0-linux-x86_64.tar.gz) and its [SHA-256 receipt](https://github.com/gamail767yo-a11y/compose-env-trace/releases/download/v0.4.0/compose-env-trace-0.4.0-linux-x86_64.tar.gz.sha256) into a fresh directory. Verify the selected archive's hash and filename before extraction:

```sh
name=compose-env-trace-0.4.0-linux-x86_64
archive="$name.tar.gz"
actual=$(sha256sum -- "$archive") &&
  expected=$(cat -- "$archive.sha256") &&
  test "$actual" = "$expected" &&
  test ! -e "$name" && test ! -L "$name" &&
  tar -xzf "$archive" &&
  "./$name/compose-env-trace" --version
```

This binary was built, extracted and smoke-tested in [native Linux x86-64 CI](https://github.com/gamail767yo-a11y/compose-env-trace/actions/runs/53202542336). It reports version `0.4.0`; it is not a macOS, Windows, or ARM binary. Stop if verification fails. Follow the included README for the offline synthetic examples.

### Windows x64: published binary or tested source build

Download the [v0.4.0 Windows x64 ZIP](https://github.com/gamail767yo-a11y/compose-env-trace/releases/download/v0.4.0/compose-env-trace-0.4.0-windows-x86_64.zip) and its [SHA-256 receipt](https://github.com/gamail767yo-a11y/compose-env-trace/releases/download/v0.4.0/compose-env-trace-0.4.0-windows-x86_64.zip.sha256) into a fresh directory. These are public release assets, not the older expiring GitHub Actions downloads; no sign-in or outer ZIP extraction is needed.

Open PowerShell in the directory containing both files. Run this block together to verify the selected ZIP before extraction:

```powershell
$oldErrorActionPreference = $ErrorActionPreference
try {
    $ErrorActionPreference = 'Stop'
    $version = '0.4.0'
    $name = "compose-env-trace-$version-windows-x86_64"
    $zip = "$name.zip"
    $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    if ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -cne "$hash  $zip") {
        throw 'Archive checksum mismatch'
    }
    if (Test-Path -LiteralPath 'cet-release') { throw 'Choose a fresh extraction directory' }
    Expand-Archive -LiteralPath $zip -DestinationPath 'cet-release'
    $root = (Resolve-Path -LiteralPath "cet-release/$name").Path
    Get-Content -LiteralPath (Join-Path $root 'BUILD-INFO.txt')
    $cli = Join-Path $root 'compose-env-trace.exe'
    $reported = & $cli --version
    if ($LASTEXITCODE -ne 0 -or $reported -ne "compose-env-trace $version") {
        throw 'Version check failed'
    }
    Write-Host $reported
    Set-Location -LiteralPath (Join-Path $root 'examples/empty-override')
} finally {
    $ErrorActionPreference = $oldErrorActionPreference
}
```

The published archive contains its source revision, version, and build-run ID
in `BUILD-INFO.txt`. After verification, use the shared synthetic example
below without installing Rust or Docker. The binary and its extracted
package were verified in [native Windows x64 CI](https://github.com/gamail767yo-a11y/compose-env-trace/actions/runs/53202628384).

**Source-build fallback:** Use Git and stable Rust installed with Rustup (the
x86_64-pc-windows-msvc host and required MSVC build tools). In a new PowerShell
window:

```powershell
git clone --branch v0.4.0 https://github.com/gamail767yo-a11y/compose-env-trace.git
if ($LASTEXITCODE -ne 0) { throw 'Clone failed' }
Set-Location -LiteralPath 'compose-env-trace' -ErrorAction Stop
$actual = (git rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or $actual -cne 'ebbdbd8c9e2e9099bb55dd48c2fe6c6e0f4bb7c1') { throw 'Unexpected source revision' }
cargo +stable build --release --locked
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
$cli = Join-Path (Get-Location) 'target/release/compose-env-trace.exe'
$reported = & $cli --version
if ($LASTEXITCODE -ne 0 -or $reported -ne 'compose-env-trace 0.4.0') { throw 'Version check failed' }
Set-Location -LiteralPath 'examples/empty-override' -ErrorAction Stop
```

For either path, run the synthetic example from its `examples/empty-override`
directory using the verified `$cli` path:

```powershell
$env:DB_HOST = $null
& $cli web DB_HOST --env-file project.env
& $cli web DB_HOST --env-file project-present.env
& $cli web DB_HOST --env-file project-present.env --expect nonempty
& $cli web DB_HOST --env-file project.env --expect nonempty
```

The first tracing command reports empty and the second nonempty. The last two commands exit 0 and 1 respectively. The published release's pinned source build and extracted CLI checks passed in the linked native Windows x64 CI, alongside 75 passing Rust tests. The GitHub Action and real Docker Compose parity suite remain verified on Linux; this is not Windows-specific Docker Compose parity. Use ordinary local-disk files, not UNC or device paths; mapped/remote volume handling is outside this verification.

**Supported scope:** explicitly ordered local Compose files, project and service env files, shell interpolation, and service `environment` assignments. It does not evaluate image `ENV`, runtime overrides, implicit Compose overlays, `include`, `extends`, or YAML reset/replacement tags. Reports omit values but can include filenames and variable names. See [Scope and privacy](#scope-and-privacy) before relying on results or sharing reports. Use `docker compose config` as the full Compose rendering reference.

## Trace an empty override across two Compose files

The [overlay example](examples/compose-overlays/) starts with a nonempty `web.DB_HOST` in the base file. A CI overlay replaces it with `${CI_DB_HOST}`. Run from `examples/compose-overlays`:

```sh
env -u CI_DB_HOST compose-env-trace web DB_HOST -f compose.yaml
env -u CI_DB_HOST compose-env-trace web DB_HOST -f compose.yaml -f overrides/compose.ci.yaml
```

The base alone reports **nonempty**. With both files, the trace reports **empty** and points to `overrides/compose.ci.yaml:4`. The overlay was interpolated before merging, so its empty assignment wins over the earlier nonempty one. Keys omitted by the overlay are retained from the base.

Repeat `-f` in the order you use for `docker compose`, base first. The command does not look for implicit override files. The first Compose file sets the base directory: both service env files in this example sit next to `compose.yaml`, even though the overlay is in a subdirectory. Trace `web DEMO_MODE` with both files to see `ci.env:1` take precedence over `base.env:1`. [Docker's merge guide](https://docs.docker.com/compose/how-tos/multiple-compose-files/merge/) explains that path rule; [the Compose interpolation reference](https://docs.docker.com/reference/compose-file/interpolation/) explains why each file is interpolated before merging.

To catch this in CI, use the same file order with `check`. This example exits **1** because `web.DB_HOST` is empty:

```sh
env -u CI_DB_HOST compose-env-trace check policy.json -f compose.yaml -f overrides/compose.ci.yaml
```

## Compare two sets of interpolation inputs

Use the same ordered Compose files, service, key, and shell on both sides:

```sh
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env --compare-env-file project-present.env
```

In this example the final state changes from **empty** to **nonempty**. The service assignment at `compose.yaml:6` still wins on both sides. What changes is the input for its placeholder: missing on the left and supplied by `project-present.env:2` on the right. When both states are nonempty, a changed origin can still be reported; no conclusion is drawn about whether the values match.

The left side uses the ordered `--env-file` arguments (or the project's default `.env` when none are supplied). The right side uses only the ordered `--compare-env-file` arguments. A shell variable can take precedence on both sides; `env -u DB_HOST` deliberately removes it from this example.

Starting in v0.4.0, comparison also accepts `--fail-on-change` to
gate differences in the recorded state or source metadata directly, without
writing separate snapshots. See [gate a comparison](docs/compare-gate.md).
This additional flag is not part of the earlier v0.3.1 archive.

## Gate a single key in CI

Run this from the same example directory. The first command exits **0**. The second still prints the trace but exits **1**: the service would receive an empty value.

```sh
env -u DB_HOST compose-env-trace web DB_HOST --env-file project-present.env --expect nonempty
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env --expect nonempty
```

Compose already supports [required interpolation with `${VAR:?message}`](https://docs.docker.com/compose/how-tos/environment-variables/variable-interpolation/#interpolation-syntax). Use that when you can make the placeholder itself mandatory in the manifest. Use `--expect` or `check` when CI must check the **resolved service assignment**, including a value supplied by `env_file` or a pass-through key, without editing the manifest.

## Check a policy in CI

For CI/editor validation, see the [v1 JSON contracts](docs/json-contracts.md), including the [policy schema](schemas/policy-v1.schema.json) and [single-trace snapshot schema](schemas/snapshot-v1.schema.json). The CLI remains authoritative for exact parser and runtime checks.

Run from `examples/empty-override`, using the provided [policy.json](examples/empty-override/policy.json):

```sh
env -u DB_HOST compose-env-trace check policy.json --env-file project-present.env
env -u DB_HOST compose-env-trace check policy.json --env-file project.env --format json
```

This policy requires `web.DB_HOST` to be nonempty and `web.OPTIONAL_LABEL` to be absent. A policy is a JSON object with `schema_version: 1` and a `checks` array; each check names a `service`, a `key`, and an `expect` state (`missing`, `empty`, or `nonempty`). A policy can list 1–128 distinct service/key pairs and be up to 64 KiB.

The first run exits **0**. The second reports one passed and one failed check and exits **1**, while retaining the trace that explains the empty override. A malformed policy or an error evaluating a check exits **2**. For automated reports use `--format json`; the `summary` object separates `passed`, `failed`, and `errors` so a broken configuration is not mistaken for an ordinary mismatch.

During one check, the CLI reads and resolves each checked service once, even when
its keys are interleaved with other services in the policy. Results stay in policy
order. Nothing is cached between commands. Run against stable input files; the
command does not take an atomic snapshot of files being edited.

## Diff saved traces from separate runs

Use separate invocations to capture the shell and configuration each environment actually used. This example shows the process with local synthetic inputs and saves the snapshots in a temporary directory:

```sh
snapshots=$(mktemp -d)
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env \
  --format json > "$snapshots/before.json"
env -u DB_HOST compose-env-trace web DB_HOST --env-file project-present.env \
  --format json > "$snapshots/after.json"
compose-env-trace diff "$snapshots/before.json" "$snapshots/after.json"
```

Or run `compose-env-trace diff before.json after.json` from the example directory to use the committed synthetic snapshots. Either way, `diff` runs offline: it reads the two **single-trace JSON reports** for the same service and key without opening their Compose or env files. It compares the recorded states and source metadata, ignoring fields outside the public trace format. An unchanged report does not mean the underlying values are equal.

A valid comparison exits **0** by default, even if metadata changed. Add `--fail-on-change` to exit **1** when a difference is found. Invalid inputs (including a policy/comparison report or mismatched service/key pairs) exit **2**. Use `--format json` to read `before_state`, `after_state`, and the `changes` flags in CI.

## Usage

```text
compose-env-trace SERVICE KEY [-f COMPOSE_FILE]... [--env-file FILE]...
  [--compare-env-file FILE]... [--format text|json]
compose-env-trace SERVICE KEY [-f COMPOSE_FILE]... [--env-file FILE]...
  --expect missing|empty|nonempty [--format text|json]
compose-env-trace check POLICY [-f COMPOSE_FILE]... [--env-file FILE]...
  [--format text|json]
compose-env-trace diff BEFORE AFTER [--fail-on-change] [--format text|json]
```

- The default is `./compose.yaml`. Repeat `-f` up to 16 times to trace layered configuration. Without explicit interpolation files, the tool reads `.env` beside the first Compose file; it does not read an unrelated `.env` from the caller's directory.
- Relative `--env-file` and `--compare-env-file` paths are resolved from the working directory. Relative service `env_file` paths are resolved from the first Compose file's directory, including those declared by later layers. Following Docker Compose 5.8.1, distinct `env_file` paths append; a repeated literal path uses its latest definition but keeps its original position.
- Use `--env-file` to select interpolation inputs, not a service env file. If repeated, the later file takes precedence over earlier files; the shell takes precedence over the files.
- Use `--format json` for automation. Comparison JSON contains `before`, `after`, and `changes`. An assertion adds `expectation.matched`. The states are `missing`, `empty`, and `nonempty`. **Missing is not empty**: an empty assignment can replace an earlier nonempty value.
- `docker compose config` remains the reference for rendering your whole Compose project. Env Trace reads a supported subset locally and tracks assignment origins; it does not query a running container.

## Scope and privacy

| Traced | Not traced |
| --- | --- |
| A named key on a service across explicitly ordered local Compose files | Implicit override discovery, `include`, `extends`, or the `!reset` / `!override` YAML tags |
| Project interpolation inputs, service `env_file` entries and explicit `environment` assignments | Image `ENV`, `docker compose run -e`, or variables changed by the program at runtime |
| Assignment order, source locations and empty/nonempty/missing state | Raw values, decoded credentials or a dump of the process environment |

Compose and env inputs must be regular UTF-8 files of at most 4 MiB each. Service `env_file` paths must be local and static. Bare keys are supported in the service's YAML `environment`, not as standalone lines in a dotenv file. Automatic `COMPOSE_FILE` / `COMPOSE_ENV_FILES` switching, implicit `COMPOSE_PROJECT_NAME` lookup, and YAML merge keys are outside this release's scope.

The CLI uses **0** for success, **1** for an unmet expectation or an explicitly gated diff, and **2** for invalid or unsupported input. An unsupported project is not evidence that a key is missing: treat diagnostics separately from a successful trace.

The report omits values, **not metadata**: service names, variable names, filenames and line numbers can identify a project. Review these before sharing a trace. Files inside the base project are identified by relative names; a file outside it is normally identified by basename rather than by absolute path, so two external files with the same basename can have indistinguishable labels.

**Further reading:** [Docker: interpolation](https://docs.docker.com/compose/how-tos/environment-variables/variable-interpolation/) · [Docker: environment precedence](https://docs.docker.com/compose/how-tos/environment-variables/envvars-precedence/) · [docker compose config](https://docs.docker.com/reference/cli/docker/compose/config/)

## Cases behind the examples

- [Docker forum #146510](https://forums.docker.com/t/env-file-flag-not-working/146510) and [#144579](https://forums.docker.com/t/inconsistent-handling-of-environment-variables/144579) illustrate why a CLI interpolation file and a service `env_file` are easy to confuse.
- [Compose #10551](https://github.com/docker/compose/issues/10551) illustrates how a bare key can be silently absent; [#4493](https://github.com/docker/compose/issues/4493) records discussion of requiring inputs. These are examples of configuration problems, not bugs the CLI claims to fix in Compose.

## Contribute

A small synthetic Compose file that behaves differently under Docker is a useful bug report. See [CONTRIBUTING.md](CONTRIBUTING.md) for the test commands and [ROADMAP.md](ROADMAP.md) for three scoped issues, or [CHANGELOG.md](CHANGELOG.md) for release notes. Released under the [MIT license](LICENSE).

For maintainers, see [native release preparation](docs/RELEASING.md), which never publishes automatically.
