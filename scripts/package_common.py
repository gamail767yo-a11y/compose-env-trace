"""Shared allowlist and truthful metadata for native distribution archives."""

import argparse
from pathlib import Path
import re
import shutil


MODES = ("development", "release")
DEVELOPMENT_LABEL = "Development CI artifact (not a published release)"
RELEASE_LABEL = "Release distribution build (publication status: see GitHub Releases)"
# Both native archives use this exact checked-in public inventory.
# Do not archive arbitrary checkout files or user .env files.
PUBLIC_FILES = (
    "LICENSE",
    "README.md",
    "CHANGELOG.md",
    "docs/compare-gate.md",
    "docs/json-contracts.md",
    "docs/field-note.md",
    "docs/compare-debugging.md",
    "docs/docker-compose-empty-shell-variable.md",
    "examples/compose-overlays/base.env",
    "examples/compose-overlays/ci.env",
    "examples/compose-overlays/compose.yaml",
    "examples/compose-overlays/overrides/compose.ci.yaml",
    "examples/compose-overlays/policy.json",
    "examples/empty-override/after.json",
    "examples/empty-override/before.json",
    "examples/empty-override/compose.yaml",
    "examples/empty-override/policy.json",
    "examples/empty-override/project-present.env",
    "examples/empty-override/project.env",
    "examples/empty-override/service.env",
    "schemas/policy-v1.schema.json",
    "schemas/snapshot-v1.schema.json",
)

def build_info(version: str, revision: str, run_id: str, mode: str) -> bytes:
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Expected a numeric version")
    if not re.fullmatch(r"[0-9a-f]{40}", revision):
        raise ValueError("Expected the exact 40-character Git commit SHA")
    if not re.fullmatch(r"[0-9]+", run_id):
        raise ValueError("Expected numeric CI run ID")
    if mode not in MODES:
        raise ValueError("Expected a supported packaging mode")
    label = DEVELOPMENT_LABEL if mode == "development" else RELEASE_LABEL
    return (
        f"{label}\n"
        f"Source version: {version}\n"
        f"Build checkout: {revision}\n"
        f"CI run: {run_id}\n"
    ).encode("utf-8")


def public_sources(repo: Path, mode: str) -> dict[str, Path]:
    if mode not in MODES:
        raise ValueError("Expected a supported packaging mode")
    repo = repo.resolve(strict=True)
    sources = {name: repo / name for name in PUBLIC_FILES}
    if mode == "release":
        # Release payload README remains accurate before and after publication.
        sources["README.md"] = repo / "docs/binary-distribution.md"
    for name, source in sources.items():
        if not source.is_file() or source.is_symlink():
            raise ValueError(f"Missing or non-regular package input: {name}")
        if not source.resolve().is_relative_to(repo):
            raise ValueError(f"Package input is outside checkout: {name}")
    return sources


def checksum_filename(archive_name: str, mode: str) -> str:
    if mode not in MODES:
        raise ValueError("Expected a supported packaging mode")
    # Separate per-platform receipts can coexist as formal release assets.
    return "SHA256SUMS" if mode == "development" else f"{archive_name}.sha256"


def stage_files(repo: Path, stage: Path, version: str, revision: str, run_id: str, mode: str) -> None:
    info = build_info(version, revision, run_id, mode)
    sources = public_sources(repo, mode)
    if not stage.is_dir() or stage.is_symlink():
        raise ValueError("Expected an existing fresh staging directory")
    for entry in stage.iterdir():
        if entry.name != "compose-env-trace" or not entry.is_file() or entry.is_symlink():
            raise ValueError("Expected an empty stage or only the freshly staged Linux executable")
    for name, source in sources.items():
        destination = stage / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        with source.open("rb") as inp, destination.open("xb") as out:
            shutil.copyfileobj(inp, out)
    with (stage / "BUILD-INFO.txt").open("xb") as receipt:
        receipt.write(info)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("stage", type=Path)
    parser.add_argument("version")
    parser.add_argument("revision")
    parser.add_argument("run_id")
    parser.add_argument("--mode", choices=MODES, default="development")
    args = parser.parse_args()
    stage_files(args.repo, args.stage, args.version, args.revision, args.run_id, args.mode)


if __name__ == "__main__":
    main()
