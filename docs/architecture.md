# How a trace is built

The input is a service name, an environment key, and an ordered list of local Compose files. The output describes **one key in a proposed service configuration**, not the environment of a live process.

| Boundary | Responsibility |
| --- | --- |
| CLI (`src/main.rs`) | Validate arguments, select trace/check/diff, and render a report as text or JSON. |
| Compose reader (`src/manifest.rs`) | Read the selected service's declarations from each file, keeping source locations. |
| Env-file reader (`src/dotenv.rs`) | Parse assignments without losing the difference between a bare key and an explicit empty string. |
| Expansion (`src/expand.rs`) | Resolve supported references against their interpolation context. |
| Resolution (`src/trace.rs`) | Interpolate declarations in their own layers, merge the supported Compose fields, then record container winners and shadowed contributors. |
| Policy (`src/policy.rs`) | Validate a versioned assertion set, run the trace per check, and separate mismatch from resolution error. |
| Snapshot (`src/snapshot.rs`) | Read two saved traces and compare only recognized state and provenance fields. It does not reopen the original inputs. |

## Order matters twice

Across explicit `-f` files, resolve YAML placeholders before merging environment declarations by key. A later declaration for a key overrides the base, even when its state is empty. Resolve relative service `env_file` paths from the directory of the first file. Keep line information from the file that declared each entry, not a line in a synthesized YAML document. The [overlay example](../examples/compose-overlays/) exercises these boundaries.

## The test that protects the design

Suppose `service.env` provides `DB_HOST`, but the YAML also says `DB_HOST: ${DB_HOST}`. If the shell and project env files lack the placeholder, Compose resolves the YAML entry to the empty string. A parser that combines all inputs into one dictionary too early will incorrectly report the service env file as the placeholder's source. The [example](../examples/empty-override) keeps these layers visibly separate.

Whenever sources are added, test **which source won** as well as the **final state**. Two assignments can both be nonempty and still have different precedence. Conversely, moving a secret without changing its state must not require exposing its value.
