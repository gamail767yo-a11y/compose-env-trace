# Changelog

## 0.3.1 (candidate; not yet released)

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
