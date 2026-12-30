# Gate an interpolation-input comparison (development source)

A key can remain nonempty while its winning source changes. For example,
different working-directory and project-file selection confused source
precedence in [docker/docs #25337](https://github.com/docker/docs/issues/25337).
The [Docker interpolation documentation](https://docs.docker.com/compose/how-tos/environment-variables/variable-interpolation/)
also explains how shell and ordered CLI env files supply substitution
inputs. This tool does not implement implicit Compose project switching.

For explicitly chosen inputs, a source-build-only comparison option
`--fail-on-change` lets CI act on the same redacted changes already
reported by the comparison command. It is **not** in the published v0.3.1
binary. From a development source checkout, build with
`cargo build --locked` and use the resulting CLI.

Run in the synthetic `examples/empty-override` directory (after putting
that development CLI on your PATH):

```sh
# Exit 1: the state and source metadata change.
env -u DB_HOST compose-env-trace web DB_HOST --env-file project.env \
  --compare-env-file project-present.env --fail-on-change

# Exit 0: the same explicitly chosen inputs on both sides.
env -u DB_HOST compose-env-trace web DB_HOST --env-file project-present.env \
  --compare-env-file project-present.env --fail-on-change
```

The flag changes only the exit status; text and JSON comparison reports
remain identical to those printed without it. Exit 1 means at least one
of the existing recorded changes (state, container sources, interpolation
sources); exit 2 means invalid or unsupported input. It does not test
equality of the underlying values, and both comparisons share the same
shell. For separate machine or shell contexts, capture two single traces
and use the existing offline `diff --fail-on-change`. Do not treat a zero
exit as a proof of correct values or full Docker Compose equivalence.
