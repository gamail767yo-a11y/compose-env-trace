# A populated service file, an empty container setting

The synthetic `web` service has a nonempty `DB_HOST` in `service.env:1`. The missing input isn’t in that file. At `compose.yaml:6`, the service assigns `${DB_HOST}` from the project interpolation environment. That input is unset in the first run. The resulting empty assignment wins over the nonempty service file.

In the second run, line 2 of `project-present.env` supplies the interpolation input. The same Compose line still wins, but its state changes to **nonempty**. Neither report prints a value. Compare the `interpolation` and `container` stages to see why correcting the wrong file would not help.

[Before: redacted trace](../examples/empty-override/before.json) · [After: redacted trace](../examples/empty-override/after.json)
