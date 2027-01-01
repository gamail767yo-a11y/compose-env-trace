"""Test archive mechanics on disposable dummy inputs, not native execution."""

import hashlib
from pathlib import Path
import struct
import tempfile
import unittest
import zipfile

from package_windows import BINARY_NAME, PUBLIC_FILES, package_windows


def fake_pe(machine: int = 0x8664) -> bytes:
    # Architecture-header fixture only; this is not a runnable executable.
    data = bytearray(96)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 64)
    data[64:68] = b"PE\0\0"
    struct.pack_into("<H", data, 68, machine)
    return bytes(data)


class PackageWindowsTests(unittest.TestCase):
    revision = "1" * 40
    version = "0.4.0"
    run_id = "123"
    archive_root = "compose-env-trace-0.4.0-windows-x86_64"

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="cet package test ")
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name)
        self.binary = self.repo / BINARY_NAME
        self.binary.write_bytes(fake_pe())
        for name in PUBLIC_FILES:
            source = self.repo / name
            source.parent.mkdir(parents=True, exist_ok=True)
            source.write_bytes(f"synthetic {name}\r\n".encode())
        self.output = self.repo / "fresh archive"
        # Secret-like local file must never enter this fixed public inventory.
        (self.repo / "examples/empty-override/.env").write_bytes(b"SECRET=not-public")

    def package(self, **kwargs):
        values = {
            "binary": self.binary, "repo": self.repo, "output": self.output,
            "version": self.version, "revision": self.revision, "run_id": self.run_id,
        }
        values.update(kwargs)
        return package_windows(**values)

    def test_exact_members_bytes_checksum_and_extraction(self):
        archive = self.package()
        self.assertEqual(archive.name, self.archive_root + ".zip")
        with zipfile.ZipFile(archive) as package:
            self.assertIsNone(package.testzip())
            expected = [f"{self.archive_root}/{name}" for name in (BINARY_NAME, *PUBLIC_FILES, "BUILD-INFO.txt")]
            self.assertEqual(sorted(package.namelist()), sorted(expected))
            for name in (BINARY_NAME, *PUBLIC_FILES):
                self.assertEqual(package.read(f"{self.archive_root}/{name}"), (self.repo / name).read_bytes())
            self.assertNotIn(b"SECRET=not-public", b"".join(package.read(name) for name in expected))
            metadata = package.read(f"{self.archive_root}/BUILD-INFO.txt").decode()
            self.assertIn("not a published release", metadata)
            self.assertIn(f"Source version: {self.version}", metadata)
            self.assertIn(f"Build checkout: {self.revision}", metadata)
            self.assertIn(f"CI run: {self.run_id}", metadata)
            target = self.repo / "extracted With spaces"
            package.extractall(target)
        self.assertEqual((target / self.archive_root / BINARY_NAME).read_bytes(), fake_pe())
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        self.assertEqual((self.output / "SHA256SUMS").read_bytes(), f"{digest}  {archive.name}\n".encode())

    def test_existing_outputs_preserved(self):
        self.output.mkdir()
        sentinel = self.output / "keep.txt"
        sentinel.write_bytes(b"keep")
        with self.assertRaises(FileExistsError):
            self.package()
        self.assertEqual(list(self.output.iterdir()), [sentinel])
        self.assertEqual(sentinel.read_bytes(), b"keep")

    def test_invalid_binary_architecture_and_metadata_do_not_create_output(self):
        for fixture in [b"not an executable", fake_pe(0xAA64), fake_pe(0x014C)]:
            self.binary.write_bytes(fixture)
            with self.assertRaisesRegex(ValueError, "Expected Windows"):
                self.package()
            self.assertFalse(self.output.exists())
        self.binary.write_bytes(fake_pe())
        for values in [{"revision": "bad"}, {"version": "0.4-preview"}, {"run_id": "a"}]:
            with self.assertRaises(ValueError):
                self.package(**values)
            self.assertFalse(self.output.exists())

    def test_missing_input_stops_before_writing(self):
        (self.repo / "schemas/policy-v1.schema.json").unlink()
        with self.assertRaisesRegex(ValueError, "Missing or non-regular"):
            self.package()
        self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
