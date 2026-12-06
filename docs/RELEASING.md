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
   and publishes them with the signed macOS update feed as a GitHub Release.

macOS fetches `appcast.xml` from the latest GitHub Release. The workflow signs the DMG and feed
with Sparkle using the `SWIFTFOX_UPDATE_KEY` Actions secret. Its public key is pinned in
`macos/Info.plist`. Keep a backup of the matching private key outside the repository. Both
`CFBundleVersion` and the version in the release tag must increase for each new release.

If a release is broken: delete the release and the tag on GitHub, fix, and tag again.
