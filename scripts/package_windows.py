"""Package an already-built native Windows x64 CLI as a development or release-mode ZIP."""

import argparse
import hashlib
from pathlib import Path
import struct
import zipfile

from package_common import MODES, build_info, checksum_filename, public_sources

BINARY_NAME = "compose-env-trace.exe"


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
    binary: Path, repo: Path, output: Path, version: str, revision: str, run_id: str,
    mode: str = "development",
) -> Path:
    info = build_info(version, revision, run_id, mode)
    if binary.name != BINARY_NAME:
        raise ValueError(f"Expected a built {BINARY_NAME}")
    if not binary.is_file() or binary.is_symlink():
        raise ValueError(f"Missing or non-regular package input: {BINARY_NAME}")
    sources = {BINARY_NAME: binary, **public_sources(repo, mode)}
    require_x64_pe(binary)

    # Do not replace a previous archive or other contents of an existing folder.
    output.mkdir(parents=True, exist_ok=False)
    name = f"compose-env-trace-{version}-windows-x86_64"
    archive = output / f"{name}.zip"
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED) as package:
        for member, source in sources.items():
            package.write(source, arcname=f"{name}/{member}")
        package.writestr(f"{name}/BUILD-INFO.txt", info)

    # Test the actual archive inventory and bytes before writing its checksum.
    with zipfile.ZipFile(archive) as package:
        expected = [f"{name}/{member}" for member in sources]
        expected.append(f"{name}/BUILD-INFO.txt")
        if package.testzip() is not None or sorted(package.namelist()) != sorted(expected):
            raise ValueError("Unexpected Windows package inventory or CRC failure")
        for member, source in sources.items():
            if package.read(f"{name}/{member}") != source.read_bytes():
                raise ValueError(f"Windows package changed {member}")
        if package.read(f"{name}/BUILD-INFO.txt") != info:
            raise ValueError("Windows build metadata verification failed")

    with (output / checksum_filename(archive.name, mode)).open("x", encoding="ascii", newline="\n") as receipt:
        receipt.write(f"{sha256(archive)}  {archive.name}\n")
    return archive


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("version")
    parser.add_argument("revision")
    parser.add_argument("run_id")
    parser.add_argument("--mode", choices=MODES, default="development")
    args = parser.parse_args()
    archive = package_windows(
        args.binary, Path(__file__).resolve().parents[1], args.output,
        args.version, args.revision, args.run_id, args.mode,
    )
    print(f"Verified archive: {archive.name}")


if __name__ == "__main__":
    main()
