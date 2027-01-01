# Changelog

Source changes are listed below; [GitHub Releases](https://github.com/gamail767yo-a11y/compose-env-trace/releases) records publication status.

## 0.4.0

- Add an opt-in `--fail-on-change` exit gate to inline comparisons of explicitly chosen interpolation files. It uses the same recorded state/source-metadata change predicate as offline diff; outputs remain unchanged and values are not compared.
- Fix handling of native local Windows path forms and exercise the CLI in native Windows x64 CI. This does not establish Windows-specific Docker Compose parity or remote path support.
- Publish policy and single-trace v1 JSON Schemas in the source tree, documenting the accepted shapes and compatibility limits.
- Add an end-to-end regression test for dotenv and service env-file provenance, including isolated shell inputs.
- Verify extracted Linux x86-64 and native Windows x64 archives, including comparison and JSON contracts. Separate explicitly requested release-mode CI payloads from development artifacts; neither is a published release by itself.

## 0.3.1

- Explain when a project interpolation input is present but the selected service does not declare the key. The recorded state remains missing, not empty.
- Reuse a resolved service trace across its policy checks in one invocation, preserving report order and the existing output schema and exit codes. Inputs should remain stable during the check.
- Document source installation, GitHub Actions checks and troubleshooting on disposable examples. The scope stays local; no running container or raw environment values are exposed.

## 0.3.0

- Trace and check services across explicitly ordered Compose files by repeating `-f`.
- Interpolate each layer before merging service environment declarations by key. Reports preserve the original source file and line of an override, including one that makes a previously nonempty key empty.
- Resolve relative service env files from the directory of the first Compose file. Implicit override discovery, includes, extends and YAML reset/replacement tags remain out of scope.

## 0.2.0

- Check multiple service requirements with a versioned JSON policy and report mismatches separately from input errors.
- Diff saved single-key traces without loading the original Compose configuration or comparing secret values.

## 0.1.0

- Trace service environment and interpolation sources for a single key, with state and source locations but no values.
