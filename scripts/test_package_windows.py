"""Test archive mechanics on disposable dummy inputs, not native execution."""

import hashlib
import io
from pathlib import Path
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile

from package_common import PUBLIC_FILES, RELEASE_LABEL, stage_files
from package_windows import BINARY_NAME, package_windows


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
        (self.repo / "docs/binary-distribution.md").write_bytes(b"neutral distribution guide\n")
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

    def test_release_mode_uses_neutral_readme_and_distinct_checksum(self):
        archive = self.package(mode="release")
        with zipfile.ZipFile(archive) as package:
            self.assertEqual(
                package.read(f"{self.archive_root}/README.md"),
                b"neutral distribution guide\n",
            )
            metadata = package.read(f"{self.archive_root}/BUILD-INFO.txt").decode()
            self.assertEqual(metadata.splitlines()[0], RELEASE_LABEL)
            self.assertIn(f"Build checkout: {self.revision}", metadata)
            self.assertNotIn("not a published release", metadata)
            self.assertNotIn(f"{self.archive_root}/docs/binary-distribution.md", package.namelist())
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        self.assertEqual(
            (self.output / f"{archive.name}.sha256").read_text(),
            f"{digest}  {archive.name}\n",
        )
        self.assertFalse((self.output / "SHA256SUMS").exists())

    def test_release_mode_rejects_missing_guide_and_invalid_mode(self):
        with self.assertRaises(ValueError):
            self.package(mode="stable")
        self.assertFalse(self.output.exists())
        (self.repo / "docs/binary-distribution.md").unlink()
        with self.assertRaisesRegex(ValueError, "Missing or non-regular package input"):
            self.package(mode="release")
        self.assertFalse(self.output.exists())

    def test_linux_shared_staging_preserves_dev_and_release_metadata(self):
        for mode in ("development", "release"):
            stage = self.repo / f"stage-{mode}"
            stage.mkdir()
            stage_files(self.repo, stage, self.version, self.revision, self.run_id, mode)
            files = {str(p.relative_to(stage).as_posix()) for p in stage.rglob("*") if p.is_file()}
            self.assertEqual(files, set(PUBLIC_FILES) | {"BUILD-INFO.txt"})
            if mode == "development":
                self.assertEqual((stage / "README.md").read_bytes(), (self.repo / "README.md").read_bytes())
                self.assertIn("not a published release", (stage / "BUILD-INFO.txt").read_text())
            else:
                self.assertEqual((stage / "README.md").read_text(), "neutral distribution guide\n")
                self.assertTrue((stage / "BUILD-INFO.txt").read_text().startswith(RELEASE_LABEL))
            self.assertNotIn("SECRET=not-public", "\n".join(p.read_text() for p in stage.rglob("*") if p.is_file()))

    def test_linux_shared_staging_refuses_preexisting_content(self):
        stage = self.repo / "nonempty"
        stage.mkdir()
        sentinel = stage / "untouched.txt"
        sentinel.write_bytes(b"keep")
        with self.assertRaisesRegex(ValueError, "Expected an empty stage"):
            stage_files(self.repo, stage, self.version, self.revision, self.run_id, "release")
        self.assertEqual(list(stage.iterdir()), [sentinel])
        self.assertEqual(sentinel.read_bytes(), b"keep")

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


@unittest.skipUnless(sys.platform.startswith("linux"), "Linux shell guide")
class LinuxDistributionGuideTests(unittest.TestCase):
    def test_exact_selected_archive_even_with_another_valid_archive(self):
        # Execute the actual published guide's Linux block in a disposable
        # directory. Both archives are harmless tar fixtures with an executable
        # marker, but only the selected filename is valid for its receipt.
        doc = Path(__file__).resolve().parents[1] / "docs/binary-distribution.md"
        command = doc.read_text().split("```sh\n", 1)[1].split("```", 1)[0]
        name = "compose-env-trace-0.4.0-linux-x86_64"
        self.assertIn(f"name={name}", command)
        with tempfile.TemporaryDirectory(prefix="cet guide test ") as temp:
            directory = Path(temp)
            selected = directory / f"{name}.tar.gz"
            other = directory / "other-valid.tar.gz"

            def create_archive(path, marker):
                payload = f"#!/bin/sh\nprintf '%s\\n' {marker}\n".encode()
                with tarfile.open(path, "w:gz") as archive:
                    member = tarfile.TarInfo(f"{name}/compose-env-trace")
                    member.mode = 0o755
                    member.size = len(payload)
                    archive.addfile(member, io.BytesIO(payload))

            def checksum_line(path):
                return f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"

            create_archive(selected, "selected-marker")
            create_archive(other, "other-marker")
            receipt = directory / f"{selected.name}.sha256"
            # Swapped receipt really matches another present, valid archive.
            receipt.write_text(checksum_line(other))
            self.assertEqual(
                subprocess.run(["sha256sum", "-c", receipt.name], cwd=directory, capture_output=True).returncode,
                0,
            )
            rejected = subprocess.run(["bash", "-c", command], cwd=directory, capture_output=True, text=True, timeout=10)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertFalse((directory / name).exists())
            self.assertNotIn("selected-marker", rejected.stdout)
            # The correctly bound receipt remains accepted.
            receipt.write_text(checksum_line(selected))
            accepted = subprocess.run(["bash", "-c", command], cwd=directory, capture_output=True, text=True, timeout=10)
            self.assertEqual(accepted.returncode, 0, accepted.stderr)
            self.assertIn("selected-marker", accepted.stdout)
            self.assertTrue((directory / name / "compose-env-trace").is_file())


if __name__ == "__main__":
    unittest.main()
