# Changelog

## 1.4.0 (unreleased)

First public release. macOS and Windows now live in one repository.

### Added
- macOS: ad and tracker blocking with WebKit content rules (View → Block Ads & Trackers, on by default).
  An ad-heavy news page used ~28% less memory in testing.
- macOS: universal build (Apple Silicon + Intel).
- Update check against GitHub Releases (at most once a day, or SwiftFox → Check for Updates…).
- GitHub Actions for CI and release builds (`.dmg`, `setup.exe`, portable `.zip`).

### Changed
- Windows: the toolbar (tab strip, omnibox and suggestions, bookmarks bar, New Tab page, menus) is now a
  native Win32 window drawn with GDI. It used to be an HTML page in a second WebView2, which cost a whole
  Chromium renderer process before any website was open. WebView2 now runs only for web pages.
  Menus are native Windows menus.
- Background tabs sleep sooner: 1 recent tab stays loaded (was 2) and others sleep after 3 minutes (was 5).
- macOS: removed the Sparkle updater and its local update server, which listened on a port and polled
  every 15 seconds. The `.dmg` shrank from 1.4 MB to ~0.5 MB.
- All UI text is in English.
- Windows: the installer is built by Inno Setup and versioned from `Cargo.toml`.

### Removed
- The old PowerShell installer and the unused Rust prototype that lived in the macOS project.
