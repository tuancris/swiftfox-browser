# Changelog

## 1.4.8

- Windows: Unload eligible sleeping tabs after five minutes, or sooner in Energy Saver or under memory pressure. Reopening an unloaded tab reloads the page and restores its scroll position. Tabs with Back or Forward history stay suspended.
- Windows: Block requests to known advertising hosts and filter dedicated YouTube ad endpoints.

## 1.4.7

- Windows: Keep maximized browser windows within the monitor work area so the taskbar stays available.

## 1.4.6

- macOS: Full-screen tabs use the left edge while the window controls are hidden and make room when the controls reappear.

## 1.4.5

### Added

- Jump directly to tabs 1–8 with Command or Ctrl and the number. Use 9 for the last tab.
- Copy Clean Link removes common campaign query parameters from a page link.

### Changed

- Older background tabs can sleep after one minute once at least three background pages are open.
- The Windows toolbar reuses its bookmark list across updates until bookmarks change.

### Fixed

- macOS history updates the page title when WebKit reports it after navigation finishes.

## 1.4.4

### Added
- macOS and Windows: Copy Page Link and Sleep Background Tabs in the browser menu.

### Changed
- The last eligible background tab can now sleep automatically.
- macOS: Retain the selected New Tab page on restart and defer loading previously opened sites.
- macOS: Skip building download-list updates when no Downloads view is open.

### Fixed
- macOS: Create the Downloads folder if it is missing.
- Windows: Wire up the advertised print and zoom shortcuts.
- Windows: Explain when Developer Tools needs a page or is unavailable.
- Windows: Disable the native message bridge on incognito websites.

## 1.4.3

- macOS: SwiftFox downloads and installs signed updates from the in-app update prompt.

## 1.4.2

### Fixed
- macOS: Developer Tools opens Web Inspector on loaded websites. F12 is available alongside Option-Command-I.
- macOS: Find in Page and Print explain when a page is required. The find bar closes when switching to a blank tab.
- macOS: Clear History uses a native confirmation dialog.

## 1.4.1

### Added
- A local encrypted password vault and password manager on macOS and Windows.
  Fill requires selecting an account for the site. Showing or copying a password requires device authentication.
- Find in page, a Downloads view, and a browser command to open website developer tools.
- Restore regular browsing tabs after relaunch, with background pages loaded on demand.
- macOS file upload picker and per-site prompts for camera and microphone access.
  Windows uses the file picker and website permission prompts from WebView2.

## 1.4.0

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
