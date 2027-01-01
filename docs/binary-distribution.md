# Compose Env Trace — native binary distribution

Trace local Docker Compose environment precedence without printing values.
This archive records its exact source version, commit and CI build in
`BUILD-INFO.txt`. A tested distribution build is not necessarily published:
check the [official GitHub Releases page](https://github.com/gamail767yo-a11y/compose-env-trace/releases)
for publication status. CI artifact downloads require GitHub sign-in and
can expire; a versioned public release asset does not use that download route.

This payload targets the operating system and architecture in its
filename: Linux x86-64 or Windows x64. Builds and extracted CLI checks are
native; real Docker Compose parity is verified on Linux, not on Windows.
Mac binaries and remote Windows paths are not covered by this distribution.

## Verify the archive before extraction

Select the archive and its version-specific `.sha256` receipt. GitHub
Actions downloads may contain those two files in an outer ZIP; extract
that envelope first. Confirm the expected version and platform from the
release or CI run, not from an unrelated mirror.

On Linux, replace the filename below with the exact downloaded archive:

```sh
name=compose-env-trace-0.4.0-linux-x86_64
archive="$name.tar.gz"
actual=$(sha256sum -- "$archive") &&
  expected=$(cat -- "$archive.sha256") &&
  test "$actual" = "$expected" &&
  test ! -e "$name" && test ! -L "$name" &&
  tar -xzf "$archive" &&
  "./$name/compose-env-trace" --version
```

Use a fresh directory. On Windows, run the following together in
PowerShell in a directory containing the inner ZIP and its receipt:

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $name = 'compose-env-trace-0.4.0-windows-x86_64'
    $zip = "$name.zip"
    $actual = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    if ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -cne "$actual  $zip") {
        throw 'Archive checksum mismatch'
    }
    if (Test-Path -LiteralPath 'cet-distribution') { throw 'Choose a fresh extraction directory' }
    Expand-Archive -LiteralPath $zip -DestinationPath 'cet-distribution'
    $root = (Resolve-Path -LiteralPath "cet-distribution/$name").Path
    Get-Content -LiteralPath (Join-Path $root 'BUILD-INFO.txt')
    & (Join-Path $root 'compose-env-trace.exe') --version
    if ($LASTEXITCODE -ne 0) { throw 'Version check failed' }
}
```

Adjust the example version and archive name when using another build.
A matching checksum checks the downloaded bytes against the supplied
receipt; it is not a code-signing signature.

## Try the bundled dummy example

The extracted archive contains `examples/empty-override`. From that
directory, run the native CLI using the path to its executable in the
archive root. On Linux:

```sh
env -u DB_HOST ../../compose-env-trace web DB_HOST --env-file project.env
env -u DB_HOST ../../compose-env-trace web DB_HOST --env-file project-present.env
```

On Windows, in a PowerShell session for the synthetic fixture only:

```powershell
$env:DB_HOST = $null
& '../../compose-env-trace.exe' web DB_HOST --env-file project.env
& '../../compose-env-trace.exe' web DB_HOST --env-file project-present.env
```

Expect `web.DB_HOST: empty` and `web.DB_HOST: nonempty` respectively.
The example uses only invented inputs; no Docker daemon, Rust compiler or
model account is required. Read the bundled `docs/compare-gate.md`, `docs/json-contracts.md` and
`docs/field-note.md` in the extracted archive for more.

The CLI considers explicitly ordered local Compose files and their
declared environment assignments. It does not start containers or
evaluate image defaults, runtime overrides, implicit file overlays,
`include` or `extends`. Reports omit environment values but can expose
file and variable names. Inspect a receipt before sharing it. See the
[project source and support scope](https://github.com/gamail767yo-a11y/compose-env-trace).
