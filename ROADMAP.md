# Roadmap: three issues ready to file

These are proposals, not implemented features. Each can be copied into an issue after publication.

## 1. Trace Compose reset and replace directives in environment overlays

**Problem:** Explicit overlays can merge assignments, but a project may intentionally clear a key or replace its environment map. The origin of the cleared state matters as much as an ordinary override.

**First increment:** Add `!reset` for a single `environment` key and `!override` on an `environment` mapping. Continue to reject those tags outside the supported locations.

**Acceptance criteria**
- A reset trace records the directive's filename and line and distinguishes reset from an explicit empty string.
- A whole-map replacement marks base keys removed by the directive without erasing the provenance of the replacement keys.
- Parity tests use synthetic fixtures and distinguish reset, explicit empty, and omission in the subsequent layer.

## 2. Document and validate the versioned JSON contracts

**Problem:** CI clients should not have to read the implementation to know which fields a policy or report accepts.

**First increment:** Publish JSON Schemas for policy input and the single-trace report consumed by `diff`. Document additive changes, when the version must change, and which unknown fields readers may ignore.

**Acceptance criteria**
- The committed example policy and snapshots validate against the corresponding schema; malformed fixtures fail predictably.
- A compatibility test checks that an allowed extra snapshot field cannot affect diff output or pass through to the report.
- Documentation links the schemas and includes a sample for each accepted state.

## 3. Surface failed policy checks at their source lines

**Problem:** CI logs can show a failed check; reviewers still have to find the selected assignment in the changed files.

**First increment:** Emit optional SARIF for policy failures whose provenance includes a local repository-relative filename and line. Leave failures without a source line in the ordinary text/JSON summary.

**Acceptance criteria**
- A synthetic failure highlights the winning Compose assignment, not a shadowed env-file entry.
- Output preserves policy exit status and omits raw env values, absolute paths and shell contents.
- A local test validates SARIF structure without uploading results or starting Docker.
