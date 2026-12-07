<div align="center">

<img src="macos/SwiftFox/Resources/app-icon.png" width="100" alt="SwiftFox icon">

# SwiftFox

**A lightweight desktop browser for macOS and Windows.**

Open the tabs you need. Let the background tabs sleep.

[Download SwiftFox](https://github.com/tuancris/swiftfox-browser/releases/latest) · [How memory is measured](docs/MEMORY.md) · [Changelog](CHANGELOG.md)

[![CI](https://github.com/tuancris/swiftfox-browser/actions/workflows/ci.yml/badge.svg)](https://github.com/tuancris/swiftfox-browser/actions/workflows/ci.yml)
![Platforms](https://img.shields.io/badge/platforms-macOS%2014%2B%20%7C%20Windows%2010%2F11-blue)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)

</div>

## Download

Choose your build from the [latest release](https://github.com/tuancris/swiftfox-browser/releases/latest).

| Platform | Build |
|---|---|
| macOS 14+ | Universal `.dmg` for Apple Silicon and Intel |
| Windows 10/11 (x64) | `setup.exe` installer or portable `.zip`. Requires the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). |

macOS builds are ad-hoc signed and distributed without Apple notarization. Windows installers are unsigned.
On macOS, SwiftFox 1.4.3 and later can download and install signed updates from **SwiftFox → Check for Updates…**.
Upgrade from an earlier macOS version by replacing the app in Applications once.

## Built to keep fewer pages in memory

- **Load on demand.** SwiftFox restores your tabs and only loads the selected page in each window. If you left the Mac app on a New Tab page, it opens back on that tab.
- **Sleep inactive tabs.** The two most recently used background pages have a three-minute grace period, or two minutes in Low Power Mode or Energy Saver. Older background pages can sleep after one minute. Use **Sleep background tabs** to skip the wait. On Windows, SwiftFox suspends background pages first and later unloads eligible sleeping pages to free more memory.
- **Keep important tabs awake.** Audio, calls, downloads, and unsaved form input can keep a tab running. You can also right-click a tab and choose **Keep tab awake**.
- **Use the system's web engine.** macOS uses Swift and WebKit for the browser and its toolbar. Windows uses a Rust/Win32 toolbar and starts WebView2 when a page needs it.

In one macOS test, the app and WebKit processes went from about **204 MB to 66 MB** after a background page was unloaded. Active video pages can use much more memory. [See the test setup and how to measure your own workload.](docs/MEMORY.md)

## Everyday browsing

- Search or enter an address in the omnibox, with suggestions from local history and bookmarks.
- Reopen closed tabs, keep website sign-ins between launches, and browse with isolated storage in incognito windows.
- Save passwords to the local vault. Autofill requires choosing an account for the site. Viewing or copying saved passwords requires device authentication on macOS or Windows.
- Find text on a page, print, upload files, and view downloads.
- Use **Copy clean link** to omit campaign parameters such as `utm_source` and `fbclid` when sharing. **Copy page link** keeps the full URL.
- Open Developer Tools with **F12** while viewing a page. On Mac keyboards configured for media keys, use **Fn + F12**.
- Block common ads and trackers with WebKit content rules on macOS.

SwiftFox has no account service, sync, or telemetry. Browsing history, bookmarks, and the password vault stay on the device. Website sign-in lifetime is set by each website.

## Keyboard shortcuts

| macOS | Windows | Action |
|---|---|---|
| `⌘T` / `⌘W` | `Ctrl+T` / `Ctrl+W` | New / close tab |
| `⌘⇧T` | `Ctrl+Shift+T` | Reopen closed tab |
| `⌘L` | `Ctrl+L` | Focus address bar |
| `⌘⇧C` | `Ctrl+Shift+C` | Copy page link |
| `⌘R` | `Ctrl+R` | Reload |
| `⌃Tab` / `⌃⇧Tab` | `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `⌘1–8` / `⌘9` | `Ctrl+1–8` / `Ctrl+9` | Jump to tab by position / last tab |
| `⌘N` / `⌘⇧N` | `Ctrl+N` / `Ctrl+Shift+N` | New window / incognito window |
| `⌘⇧B` | `Ctrl+Shift+B` | Toggle bookmarks bar |
| `⌘Y` | `Ctrl+H` | History |
| `⌘F` | `Ctrl+F` | Find in page |
| `⌘P` | `Ctrl+P` | Print |
| `⌘⌥L` | `Ctrl+J` | Downloads |
| `⌘⌥I` or `F12` | `Ctrl+Shift+I` or `F12` | Developer Tools |
| `⌘=` / `⌘-` / `⌘0` | `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / reset |

## Build from source

Clone the repository first.

```bash
git clone https://github.com/tuancris/swiftfox-browser.git
cd swiftfox-browser
```

On macOS, install the Xcode Command Line Tools.

```bash
./macos/scripts/build.sh
open target/macos/SwiftFox.app
```

On Windows, install Rust and the Visual Studio C++ Build Tools. Install Inno Setup 6 to produce the installer.

```powershell
powershell -ExecutionPolicy Bypass -File windows\build.ps1
.\windows\target\release\swiftfox.exe
```

The build scripts write installers to `dist/`. See [architecture](docs/ARCHITECTURE.md), [contributing](CONTRIBUTING.md), and [release process](docs/RELEASING.md) for details.

## License

[MIT](LICENSE)
