# Docker Compose ignores my .env file: check for an empty shell variable

If a service variable works locally but is empty in CI, changing another
`.env` file might do nothing. Check whether the shell supplied the same
variable with an empty value before Docker Compose rendered the service.

## Two different environment-file jobs

- A project's `.env` or CLI `--env-file` supplies inputs for substitution
  in the Compose model.
- The service's `env_file:` adds entries to that service's container
  environment.
- A service's explicit `environment:` entry can supersede its
  `env_file:` entry, even when the resulting assignment is empty.

For ordinary interpolation, an exported shell value takes precedence over
the interpolation file. An explicitly empty value is **set but empty**;
it is not the same as a variable that was never set. See Docker's
[interpolation reference](https://docs.docker.com/compose/how-tos/environment-variables/variable-interpolation/)
and [container environment precedence guide](https://docs.docker.com/compose/how-tos/environment-variables/envvars-precedence/).

## Reproduce without Docker

The tool's existing [empty-override fixture](../examples/empty-override/)
has a populated service env file, a populated interpolation file called
`project-present.env`, and the following Compose file:

```yaml
services:
  web:
    image: busybox:1.36
    env_file: service.env
    environment:
      DB_HOST: ${DB_HOST}
```

Use the [v0.3.0 Linux x86-64 release](https://github.com/gamail767yo-a11y/compose-env-trace/releases/tag/v0.3.0)
or install the tagged Rust CLI with Cargo (Git and Rust 1.85+ required).
The fixture is in a source checkout. In a POSIX-style shell:

```sh
cargo install --locked --git https://github.com/gamail767yo-a11y/compose-env-trace.git --tag v0.3.0
git clone --branch v0.3.0 https://github.com/gamail767yo-a11y/compose-env-trace.git
cd compose-env-trace/examples/empty-override

# Simulate a CI job that exports the key as an empty string.
env DB_HOST= compose-env-trace web DB_HOST --env-file project-present.env --expect nonempty
# Expected exit: 1 (intentionally fails)

# Simulate that shell variable being unset for this invocation only.
env -u DB_HOST compose-env-trace web DB_HOST --env-file project-present.env --expect nonempty
# Expected exit: 0

# A nonempty shell value also beats the interpolation file.
env DB_HOST=example.invalid compose-env-trace web DB_HOST --env-file project-present.env --expect nonempty
# Expected exit: 0
```

The three invocations were checked on Linux with Compose Env Trace 0.3.0.
They produced states `empty`, `nonempty`, and `nonempty`, with exit codes
1, 0, and 0 respectively. Docker was not installed in this test environment;
these are observations from the trace CLI, with the precedence rule
documented by Docker.

In the failing run, the trace identified both precedence layers without
printing either dummy input value:

```text
web.DB_HOST: empty

Container environment:
  selected: service environment at compose.yaml:6 (empty)
  shadowed: service env_file at service.env:1 (nonempty)

Interpolation and inherited values:
  DB_HOST: shell (empty, value)
    shadowed: --env-file at project-present.env:2 (nonempty)

Values hidden. Image ENV and runtime overrides are not evaluated.
Expected nonempty: not met.
```

The last run also succeeds, but the selected interpolation source remains
the shell. A successful presence assertion does **not** prove that the
effective value came from the right source or is correct.

## Troubleshooting your real deployment

1. Run the inspection from the same working directory and shell context
   as the intended Compose command. Pass the same ordered Compose and
   interpolation files explicitly.
2. In a POSIX-style shell, inspect presence without echoing a variable's
   potentially sensitive value:

   ```sh
   if [ "${DB_HOST+x}" != x ]; then
     printf '%s\n' missing
   elif [ -z "$DB_HOST" ]; then
     printf '%s\n' empty
   else
     printf '%s\n' nonempty
   fi
   ```

   This tests the current shell variable; only exported variables enter a
   child process. The actual trace observes the environment inherited by
   its invocation.
3. Reproduce in an isolated shell or CI step. Remove an unintended empty
   export from the runner or deployment configuration rather than
   blindly editing the service's environment file. If the service should
   use its own `env_file:` only, consider whether the redundant
   `environment:` entry should be removed.
4. If the variable must be present and nonempty at interpolation time,
   consider the Docker-supported expression `${DB_HOST:?DB_HOST required}`.
   Use the trace's `--expect nonempty` if the requirement is instead
   about the final supported service state.

Docker's native `docker compose config` renders the application model and
`docker compose config --environment` displays interpolation inputs.
Both can expose configuration values; keep them out of shared CI logs
and public bug reports. Use these locally as the full Compose reference
when investigating unsupported configurations.

Compose Env Trace is an optional diagnostic, not a replacement for Docker
Compose. It does not inspect live containers, image `ENV`, runtime overrides,
implicit overlays, `include`, `extends` or unsupported merge behavior.
The reports redact values but can retain filenames, line numbers and
variable names. Review metadata before sharing. An input error is exit 2,
not a successful report of a missing variable.

[Project quickstart and limitations](../README.md) ·
[Try the synthetic demo in your browser](https://gamail767yo-a11y.github.io/compose-env-trace/)
