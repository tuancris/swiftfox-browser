# Releasing

Releases are built by GitHub Actions. Nothing built is committed to git.

1. Bump the version in **both** places:
   - `macos/Info.plist`: `CFBundleShortVersionString` (e.g. `1.4.1`) and `CFBundleVersion` (+1)
   - `windows/Cargo.toml`: `version = "1.4.1"` (then run `cargo check` in `windows/` to refresh `Cargo.lock`)
2. Add a section to `CHANGELOG.md`.
3. Commit, then tag and push:
   ```bash
   git commit -am "Release 1.4.1"
   git tag v1.4.1
   git push && git push --tags
   ```
4. The **Release** workflow builds the universal `.dmg`, the Windows installer and the portable `.zip`,
   and publishes them as a GitHub Release (10–20 minutes; macOS runners can queue).

The app's update check reads the latest release's tag (`v1.4.1` → `1.4.1`), so tags must match the version.

If a release is broken: delete the release and the tag on GitHub, fix, and tag again.
