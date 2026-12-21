# Changelog

## 0.3.0

- Trace and check services across explicitly ordered Compose files by repeating `-f`.
- Interpolate each layer before merging service environment declarations by key. Reports preserve the original source file and line of an override, including one that makes a previously nonempty key empty.
- Resolve relative service env files from the directory of the first Compose file. Implicit override discovery, includes, extends and YAML reset/replacement tags remain out of scope.

## 0.2.0

- Check multiple service requirements with a versioned JSON policy and report mismatches separately from input errors.
- Diff saved single-key traces without loading the original Compose configuration or comparing secret values.

## 0.1.0

- Trace service environment and interpolation sources for a single key, with state and source locations but no values.
