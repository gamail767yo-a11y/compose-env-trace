# Native release preparation (no automatic publication)

The ordinary Verify and Windows CI workflows still package development
artifacts. They also exercise release-mode packaging on the same native
hosts. The distribution mode uses a neutral packaged README and build
receipt, and an archive-specific checksum so Linux and Windows assets
can coexist. Neither workflow grants write permissions or creates tags
or GitHub releases.

A release-ready CI artifact is **not** a published release. The public
Releases page is authoritative.

## Prepare a precise version

1. Choose a reviewed, fully green main commit. Check the exact commit of
   Verify, native Windows CI and Action smoke, and that its Cargo
   metadata/lockfile have the intended new version. For normal new releases
   do not replace an existing tag or asset. Check that the new tag does not
   already exist; do not repoint an existing version.
2. On the Actions pages for **Verify** and **Windows CI**, use **Run
   workflow** on main. Supply the same full expected source commit and
   source version. The workflows reject a moved commit, non-main ref or
   version mismatch. Both run their existing required tests and native
   extraction gates. The separate manually requested release-ready
   artifacts are CI downloads, not uploaded Release assets.
3. Only after both exact runs succeed, download the respective artifacts
   and inspect their outer GitHub-reported digests. Unwrap each Actions
   envelope into a fresh directory, check its archive-specific checksum,
   verify platform, version and source commit in `BUILD-INFO.txt`, and
   retain the tested archive bytes. The native logs additionally report the exact verified inner archive
   checksums. Do not repackage after these
   checks. Verify the Action smoke result on this same exact commit.
4. Stop for explicit maintainer approval of the new version, exact commit,
   release notes and asset digests. The CI workflows themselves never
   publish. Only following that approval should the maintainer create the
   new tag at that exact commit and publish its release and verified
   Linux/Windows archives plus their separate checksum files. Do not
   attach Actions outer ZIPs. Confirm the new public URLs and checksum
   receipts from an unauthenticated download, and do not claim macOS
   prebuilt support or Windows-specific real Docker Compose parity.

Keep the pre-existing stable releases unchanged. Update the release
notes/first-screen download guidance only against observed published
assets; treat any partial or failed publication as incomplete.
