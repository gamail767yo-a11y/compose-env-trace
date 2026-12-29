# JSON contracts for CI consumers (v1)

These Draft 2020-12 JSON Schemas describe the **accepted input shapes**, not Docker's full Compose model, and not a secret scanner. A local schema-aware editor or JSON Schema validator can catch spelling and shape mistakes before invoking the CLI. No validator is required to use or build Compose Env Trace.

- [Policy input](../schemas/policy-v1.schema.json) for `check POLICY`
- [Single-trace snapshot input](../schemas/snapshot-v1.schema.json) for `diff BEFORE AFTER`

Both are based on `src/policy.rs` and `src/snapshot.rs` in the current checkout. These two parsers are unchanged from v0.3.1.

## Policy input: strict, fail closed

A policy is one JSON object, with the integer `schema_version` set to 1 and 1–128 `checks`. Each check has exactly three fields:

| Field | Meaning |
| --- | --- |
| `service` | ASCII name, 1–128 bytes, starting with a letter or digit; subsequent letters, digits, underscore, dot and hyphen. |
| `key` | ASCII environment-variable identifier, 1–128 bytes, starting with a letter or underscore; subsequent letters, digits and underscore. |
| `expect` | One of `missing`, `empty`, `nonempty`. |

For a synthetic policy covering all three states:

```json
{
  "schema_version": 1,
  "checks": [
    {"service":"web","key":"DB_HOST","expect":"nonempty"},
    {"service":"web","key":"OPTIONAL_LABEL","expect":"missing"},
    {"service":"web","key":"BLANK_SETTING","expect":"empty"}
  ]
}
```

A policy is limited to 64 KiB, has no unknown fields, and cannot repeat a service/key pair, even with a different expectation. JSON Schema checks identical duplicate rows but the CLI enforces pair uniqueness across differently shaped rows as well. Unknown fields, duplicate JSON object keys, malformed input, unsupported versions and non-integer encodings are rejected by the actual reader. Do not add a top-level `$schema` property to a policy: it is an unknown field. Configure the schema in your editor instead.

`check` emits a **different** JSON object with `mode: "check"`, summary counts and per-check results when requested in JSON. That output is not a policy and is not an input to `diff`. Exit 0 means all checks passed, 1 an ordinary expectation mismatch, 2 a malformed policy or a configuration error. No actual value belongs in a policy or report.

## Snapshot input: known metadata, additive extras ignored

Save a single trace with `--format json`. The [before](../examples/empty-override/before.json) and [after](../examples/empty-override/after.json) fixtures demonstrate accepted snapshots:

| Field | Meaning |
| --- | --- |
| `schema_version` | Integer 1. |
| `service`, `key` | Identifiers as above, up to 1,024 ASCII bytes. |
| `state` | `missing`, `empty` or `nonempty`; not actual values. |
| `stages.container` | Ordered source candidates. Each has a known source kind, state, Boolean `selected`, and optional source label and line. |
| `stages.interpolation` | Ordered references. Each has source kind, state, key and branch, optional source label and line, and optional ordered `shadowed` sources. |

The source kinds and reference branch names are enumerated in the schema. The arrays are independently bounded to 8,192 entries. Optional `file` and `line` are absent when unavailable, not null. A source-file label is metadata, not a filename the diff opens. The CLI further restricts it to 4,096 UTF-8 bytes and Unicode alphanumeric characters, space, slash, underscore, comma, dot or hyphen, or the literal `<source>`. Positive integer lines must fit an unsigned 64-bit integer.

A snapshot must be a local regular file no larger than 4 MiB. No top-level `mode` field is allowed: comparison and policy reports are not single traces. Both diff inputs must refer to exactly the same service/key. The schema cannot check relations between input files or filesystem safety.

The source parser projects only known metadata. Extra fields in a snapshot are permitted by the input schema for compatibility and ignored by `diff`; the emitted diff contains none of them. This is **not** permission to add real secret values or to assert that arbitrary extra fields are safe to share. Inputs may contain private project metadata, and allowed source labels or identifiers can themselves identify a repository. Review local reports before sharing. `diff` never opens source files.

A successful diff of unchanged metadata does not establish that actual environment values are equal. Exit 0 means a valid diff, 1 means a changed diff with `--fail-on-change`, and 2 means invalid or incompatible input. Only the CLI is authoritative for numeric representation, UTF-8 byte limits, exact source-label characters, cross-file identity, and other semantic/runtime checks. A JSON Schema validator can accept an integer-valued number encoded as `1.0` or a duplicate-key document already parsed by another decoder; the CLI applies its own JSON reader.

## Compatibility and verification

Policy v1 intentionally has a closed field set: do not add fields to it without an explicit schema/version decision. Single-trace snapshot v1 tolerates unknown additive metadata, but changes to existing field meanings, required keys or allowed known values must be versioned deliberately. These schemas only describe the current v1 reader; they do not prescribe acceptance of future schema versions.

If you already have Python's optional `jsonschema` package installed, run:

```sh
python3 scripts/validate-json-contracts.py
```

This development-only check validates the schemas themselves, the committed fixtures and synthetic negative/compatibility cases. It is not a CLI runtime or Cargo dependency. The existing [CLI compatibility regression](../tests/v02.rs) exercises ignored extras and invalid known fields using the actual executable, and the existing native tests check policy and snapshot parsing.

See [Docker's native rendering reference](https://docs.docker.com/reference/cli/docker/compose/config/) for full Compose rendering. Its `--environment` and rendered JSON output can contain actual values; Compose Env Trace's local report is a separate, scoped source/state diagnostic.
