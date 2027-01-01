"""Package an already-built native Windows x64 CLI as a development CI ZIP."""

import argparse
import hashlib
from pathlib import Path
import re
import struct
import zipfile


BINARY_NAME = "compose-env-trace.exe"
# Deliberately use the same public fixture/docs inventory as the Linux archive.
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


def sha256(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def require_x64_pe(path: Path) -> None:
    # This verifies the architecture header only, not executability. Native CI
    # still has to execute the extracted binary. Tests use a synthetic header.
    with path.open("rb") as source:
        dos = source.read(64)
        if len(dos) != 64 or dos[:2] != b"MZ":
            raise ValueError("Expected Windows PE executable")
        offset = struct.unpack_from("<I", dos, 0x3C)[0]
        if offset < 64 or offset + 6 > path.stat().st_size:
            raise ValueError("Invalid PE header offset")
        source.seek(offset)
        header = source.read(6)
    if header[:4] != b"PE\0\0" or header[4:] != b"\x64\x86":
        raise ValueError("Expected Windows x86-64 PE executable")


def package_windows(
    binary: Path, repo: Path, output: Path, version: str, revision: str, run_id: str
) -> Path:
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Expected a numeric version")
    if not re.fullmatch(r"[0-9a-f]{40}", revision):
        raise ValueError("Expected the exact 40-character Git commit SHA")
    if not re.fullmatch(r"[0-9]+", run_id):
        raise ValueError("Expected numeric CI run ID")
    if binary.name != BINARY_NAME:
        raise ValueError(f"Expected a built {BINARY_NAME}")

    repo = repo.resolve(strict=True)
    sources = {BINARY_NAME: binary, **{name: repo / name for name in PUBLIC_FILES}}
    for name, source in sources.items():
        if not source.is_file() or source.is_symlink():
            raise ValueError(f"Missing or non-regular package input: {name}")
        if name != BINARY_NAME and not source.resolve().is_relative_to(repo):
            raise ValueError(f"Package input is outside checkout: {name}")
    require_x64_pe(binary)

    # Do not replace a previous archive or other contents of an existing folder.
    output.mkdir(parents=True, exist_ok=False)
    name = f"compose-env-trace-{version}-windows-x86_64"
    archive = output / f"{name}.zip"
    build_info = (
        "Development CI artifact (not a published release)\n"
        f"Source version: {version}\n"
        f"Build checkout: {revision}\n"
        f"CI run: {run_id}\n"
    )
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED) as package:
        for member, source in sources.items():
            package.write(source, arcname=f"{name}/{member}")
        package.writestr(f"{name}/BUILD-INFO.txt", build_info)

    # Test the actual archive inventory and bytes before writing its checksum.
    with zipfile.ZipFile(archive) as package:
        expected = [f"{name}/{member}" for member in sources]
        expected.append(f"{name}/BUILD-INFO.txt")
        if package.testzip() is not None or sorted(package.namelist()) != sorted(expected):
            raise ValueError("Unexpected Windows package inventory or CRC failure")
        for member, source in sources.items():
            if package.read(f"{name}/{member}") != source.read_bytes():
                raise ValueError(f"Windows package changed {member}")
        if package.read(f"{name}/BUILD-INFO.txt") != build_info.encode("utf-8"):
            raise ValueError("Windows build metadata verification failed")

    with (output / "SHA256SUMS").open("x", encoding="ascii", newline="\n") as receipt:
        receipt.write(f"{sha256(archive)}  {archive.name}\n")
    return archive


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("version")
    parser.add_argument("revision")
    parser.add_argument("run_id")
    args = parser.parse_args()
    archive = package_windows(
        args.binary, Path(__file__).resolve().parents[1], args.output,
        args.version, args.revision, args.run_id,
    )
    print(f"Verified archive: {archive.name}")


if __name__ == "__main__":
    main()
