# Compare three ways to debug an empty Compose variable

The same dummy checkout can answer three different questions. This comparison
uses the [empty-override fixture](../examples/empty-override/) and the released
Compose Env Trace v0.3.0 CLI. It is a functional comparison, not a speed or
memory benchmark; never paste real secret values into an issue.

## Prepare the fixture

```sh
git clone --branch v0.3.0 https://github.com/gamail767yo-a11y/compose-env-trace.git
cd compose-env-trace
cargo install --locked --path .
cd examples/empty-override
```

Put Cargo's bin directory on your PATH if needed. The files intentionally use
dummy values. In particular, `service.env` supplies a value to the service,
while `project.env` omits the key used for interpolation.

## 1. Manual source search

```sh
grep -n 'DB_HOST' compose.yaml service.env project.env project-present.env
```

Observed output on the fixture:

```text
compose.yaml:6:      DB_HOST: ${DB_HOST}
service.env:1:DB_HOST=demo-database
project.env:1:# Synthetic interpolation input. DB_HOST is deliberately absent.
project-present.env:2:DB_HOST=demo-host
```

This is useful for finding lines, but grep does not interpret Compose
precedence. It returns a comment as well as assignments, includes a file not
selected for the initial run, and prints the raw dummy values.

## 2. Native Docker Compose rendering (reference)

When Docker Compose is installed, its
[`config` command](https://docs.docker.com/reference/cli/docker/compose/config/)
renders the effective Compose model. Compare the two invocations on **dummy
data only**:

```sh
env -u DB_HOST docker compose --env-file project.env config
env -u DB_HOST docker compose --env-file project-present.env config
```

Docker's [interpolation reference](https://docs.docker.com/reference/compose-file/interpolation/)
explains that an unresolved substitution without a default becomes an empty
string, and its [precedence guide](https://docs.docker.com/compose/how-tos/environment-variables/envvars-precedence/)
explains why an explicit environment assignment wins over a service env file.
The resulting model is useful for checking actual Compose behavior, but can
contain values from configuration. Keep sensitive renderings private. These two
native commands are provided as a reproducible reference, **not a new observed
Docker parity result**: the machine used for the checks below did not have
Docker installed.

## 3. Redacted provenance and an exit gate

```sh
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env --expect nonempty
# Expected exit 1 (intentional)
env -u DB_HOST compose-env-trace web DB_HOST --env-file project-present.env --expect nonempty
# Expected exit 0
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env --compare-env-file project-present.env
```

Actual observed results using the v0.3.0 Linux CLI:

| Scenario | Final state | Winning assignment | Exit with `--expect nonempty` |
| --- | --- | --- | ---: |
| Missing project interpolation input | empty | `compose.yaml:6` | 1 |
| Project interpolation input present | nonempty | `compose.yaml:6` | 0 |

Both runs also identify the shadowed nonempty assignment at
`service.env:1`. The comparison prints `empty -> nonempty` and distinguishes
changed source metadata. It does not print either dummy value (the names and
paths remain visible). Compare mode alone exits 0: it is a report, not an
assertion.

## Choose the right tool

- **grep** finds source text quickly. Interpret comments and precedence yourself.
- **docker compose config** renders Compose's model and is the authoritative
  reference for supported Compose behavior.
- **Compose Env Trace** explains selected and shadowed sources for a supported
  local variable, reports states without values, and optionally checks a final
  state in CI without Docker.

None of these results proves that an image's own ENV or runtime override matches
the static configuration. Compose Env Trace does not evaluate those sources,
nor include/extends, implicit overlays, or YAML reset/replacement tags. Use the
native Compose tools for broader behavior or running-container investigation.
See the [README scope and privacy section](../README.md#scope-and-privacy).
