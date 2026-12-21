# Contributing

A discrepancy between a trace and Docker Compose is a good place to start. A three-line reproducer is more useful than a production repository.

## Report a discrepancy

1. Reduce the case to one service, one key and the smallest set of synthetic files. Replace *every* real value, hostname, path and credential with invented examples. Do not upload a production `.env`, an environment dump, or output from `docker compose config` against production files.
2. Include the command, operating system and, if available, `docker compose version`. Note whether each relevant shell variable was missing, empty, or nonempty.
3. State what origin and final state you expected and what you got. A service may receive a value from one assignment even though a different source supplied the placeholder for that assignment.

## Develop locally

For a map of the code and the separation between interpolation and container variables, see [How a trace is built](docs/architecture.md).

From the repository root, with Cargo and stable Rust installed:

```sh
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo install --locked --path .
cd examples/empty-override
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env
```

The CLI itself does not require Docker. The parity test runs when the `docker compose` plugin is available and otherwise skips it. To make the comparison mandatory before changing precedence rules:

```sh
CET_REQUIRE_DOCKER_COMPOSE=1 cargo test --test end_to_end rendered_states_match_real_compose_if_installed
```

The test compares synthetic fixtures against Compose; it does not pull images or launch containers. `docker compose config` can show a resolved environment without starting a container; unlike Env Trace, it can print values. Never commit raw output containing real configuration.

## Submit a change

- For a new precedence rule, add a failing test in `tests/` or with the relevant module. Include both an empty and a missing case whenever those outcomes can differ.
- For a new report field or error message, run the CLI on a fixture with a distinctive synthetic value and assert that neither stdout nor stderr contains the value.
- Keep parser, resolution and output changes separate where possible. Document new syntax alongside its limitations, not as a promise of general Compose compatibility.
- Describe what you verified, on which Compose version if relevant, and which cases remain unsupported. Do not commit build output, private env files, or generated reports from other projects.
