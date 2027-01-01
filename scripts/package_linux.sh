#!/usr/bin/env bash
# Stage and exercise the exact native Linux executable; never publish a release.
set -euo pipefail
if [[ $# != 6 ]]; then
  echo "Usage: package_linux.sh MODE CLI OUTPUT_DIR VERSION REVISION CI_RUN" >&2
  exit 2
fi
mode=$1; cli=$2; dist=$3; version=$4; revision=$5; run_id=$6
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
test "$(uname -m)" = x86_64
test -f "$cli" && test ! -L "$cli"
test "$( "$cli" --version )" = "compose-env-trace $version"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$mode" == development || "$mode" == release ]]
# Resolve the binary and output paths before entering the synthetic example.
cli=$(realpath "$cli")
dist="$(cd "$(dirname "$dist")" && pwd -P)/$(basename "$dist")"
name="compose-env-trace-$version-linux-x86_64"
archive="$name.tar.gz"
receipt=SHA256SUMS
if [[ "$mode" == release ]]; then receipt="$archive.sha256"; fi
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/$name"
install -m 0755 "$cli" "$stage/$name/"
python3 -B "$repo/scripts/package_common.py" "$repo" "$stage/$name" \
  "$version" "$revision" "$run_id" --mode "$mode"
# Never overwrite an existing output directory.
mkdir "$dist"
tar -C "$stage" -czf "$dist/$archive" "$name"
(cd "$dist" && sha256sum "$archive" > "$receipt" && sha256sum -c "$receipt")
mkdir "$stage/extracted"
tar -C "$stage/extracted" -xzf "$dist/$archive"
extracted="$stage/extracted/$name"
package_cli="$extracted/compose-env-trace"
cmp "$cli" "$package_cli"
cmp "$stage/$name/BUILD-INFO.txt" "$extracted/BUILD-INFO.txt"
cmp "$stage/$name/README.md" "$extracted/README.md"
test "$( "$package_cli" --version )" = "compose-env-trace $version"
"$package_cli" --help | grep -F -- '--fail-on-change'
test -f "$extracted/docs/compare-gate.md"
test -f "$extracted/schemas/policy-v1.schema.json"
cd "$extracted/examples/empty-override"
env -u DB_HOST "$package_cli" web DB_HOST --env-file project.env \
  --compare-env-file project-present.env --format json > "$stage/ungated.json"
status=0
env -u DB_HOST "$package_cli" web DB_HOST --env-file project.env \
  --compare-env-file project-present.env --format json --fail-on-change > "$stage/gated.json" || status=$?
test "$status" -eq 1
cmp "$stage/ungated.json" "$stage/gated.json"
if grep -Eq 'demo-host|demo-database' "$stage/gated.json"; then
  echo "Synthetic value appeared in a redacted report" >&2
  exit 1
fi
env -u DB_HOST "$package_cli" web DB_HOST --env-file project-present.env \
  --compare-env-file project-present.env --fail-on-change >/dev/null
python3 -c 'import json,sys; r=json.load(open(sys.argv[1])); assert r["before"]["state"] == "empty" and r["after"]["state"] == "nonempty" and r["changes"]["state"] is True' "$stage/gated.json"
(cd "$dist" && sha256sum -c "$receipt")
hash=$(sha256sum "$dist/$archive" | awk '{print $1}')
echo "Verified native extracted Linux $mode archive $archive SHA256 $hash"
