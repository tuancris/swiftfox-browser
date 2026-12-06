<div align="center">

<img src="macos/SwiftFox/Resources/app-icon.png" width="112" alt="SwiftFox icon">

# SwiftFox

**A small, fast browser for macOS and Windows that puts memory first.**

A thin native shell around the web engine your OS already ships: WebKit on macOS, WebView2 on Windows.
No bundled Chromium, no Electron. Background tabs go to sleep, and ads and trackers are blocked by the engine itself.

[![Release](https://img.shields.io/github/v/release/tuancris/swiftfox-browser?label=download)](https://github.com/tuancris/swiftfox-browser/releases/latest)
[![CI](https://github.com/tuancris/swiftfox-browser/actions/workflows/ci.yml/badge.svg)](https://github.com/tuancris/swiftfox-browser/actions/workflows/ci.yml)
![Platforms](https://img.shields.io/badge/platforms-macOS%2014%2B%20%7C%20Windows%2010%2F11-blue)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)

</div>

---

## Why

A browser has two costs: the browser itself, and the websites you open. Chrome ships its own engine and
keeps every tab alive. SwiftFox keeps the browser part tiny and stops paying for tabs you are not looking at.

| | SwiftFox (macOS) | SwiftFox (Windows) |
|---|---|---|
| Download | **~0.5 MB** `.dmg` | **~2 MB** installer |
| Browser process | **~25 MB** | small Rust shell, toolbar drawn natively with Win32 (no extra WebView2 process) |
| Engine | System WebKit (same as Safari) | System WebView2 (Edge Chromium) |
| Background tabs | Unloaded after 3 min idle | Suspended after 3 min idle |
| Ads & trackers | Blocked with native WebKit content rules | — |

### What about the big "youtube.com" process?

Like Safari and Chrome, the engine runs every website in its **own sandboxed process**, so a crashing or
malicious page can't touch the browser. Activity Monitor lists that process under the site name, not under
SwiftFox. The memory is used by the page itself: a YouTube watch page holds roughly 500 MB of JavaScript,
video buffers and compiled code in **any** browser.

One run on an M4 Mac (macOS 15.8), same video, 90 seconds after opening:

| | Page process | Browser + helpers |
|---|---|---|
| SwiftFox 1.4 | ~530 MB | ~100 MB |
| Safari 18.6 | ~650 MB | — |

What SwiftFox controls is the overhead around the page and how many pages stay loaded.
See **[docs/MEMORY.md](docs/MEMORY.md)** for the full breakdown and how to measure it yourself.

## Features

- **Chrome-style UI**: tab strip, omnibox with suggestions from your history and bookmarks, bookmarks bar.
- **Tab sleep**: background tabs are unloaded (macOS) or suspended (Windows) when idle, on battery saver,
  or under memory pressure. Tabs playing audio, using the camera or microphone, or holding unsaved form input
  stay awake. Right-click a tab for **Put tab to sleep** / **Keep tab awake**.
- **Lazy tabs**: a new tab is a local page. No web process starts until you navigate.
- **Ad & tracker blocking** (macOS): compiled once into WebKit's native rule engine, so it costs nothing per page.
  On an ad-heavy news site this cut the page's memory by ~28% in our test. Toggle it in **View → Block Ads & Trackers**.
- **Incognito windows**: separate, non-persistent storage. Nothing is written to history.
- **Local data only**: history and bookmarks live on your machine. No accounts, no sync, no telemetry.
- **Update check**: one request to GitHub Releases at most once a day. Nothing runs in the background.

## Download

Get the latest build from **[Releases](https://github.com/tuancris/swiftfox-browser/releases/latest)**.

| File | Platform |
|---|---|
| `SwiftFox-<version>-macos-universal.dmg` | macOS 14+, Apple Silicon and Intel |
| `SwiftFox-<version>-windows-x64-setup.exe` | Windows 10/11, installer |
| `SwiftFox-<version>-windows-x64-portable.zip` | Windows 10/11, unzip and run |

> [!NOTE]
> The builds are not signed with paid Apple/Microsoft certificates yet.
> **macOS:** the first time, right-click SwiftFox in Applications → **Open** → **Open**.
> If macOS says the app is damaged, run `xattr -dr com.apple.quarantine /Applications/SwiftFox.app`.
> **Windows:** if SmartScreen appears, click **More info** → **Run anyway**.
> Windows needs the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/), which is preinstalled on Windows 11.

## Keyboard shortcuts

| macOS | Windows | Action |
|---|---|---|
| `⌘T` | `Ctrl+T` | New tab |
| `⌘W` | `Ctrl+W` | Close tab |
| `⌘⇧T` | `Ctrl+Shift+T` | Reopen closed tab |
| `⌘L` | `Ctrl+L` | Focus address bar |
| `⌘R` | `Ctrl+R` | Reload |
| `⌃Tab` / `⌃⇧Tab` | `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `⌘N` | `Ctrl+N` | New window |
| `⌘⇧N` | `Ctrl+Shift+N` | New incognito window |
| `⌘⇧B` | `Ctrl+Shift+B` | Toggle bookmarks bar |
| `⌘Y` | `Ctrl+H` | History |
| `⌘=` / `⌘-` / `⌘0` | | Zoom in / out / reset |

## Build from source

<details>
<summary><b>macOS</b> (Xcode Command Line Tools, no Xcode project needed)</summary>

```bash
git clone https://github.com/tuancris/swiftfox-browser.git
cd swiftfox-browser
./macos/scripts/build.sh                        # universal .dmg in dist/
SWIFTFOX_ARCH=arm64 ./macos/scripts/build.sh    # faster, Apple Silicon only
open target/macos/SwiftFox.app
```
</details>

<details>
<summary><b>Windows</b> (Rust + Visual Studio Build Tools, optional Inno Setup 6)</summary>

```powershell
git clone https://github.com/tuancris/swiftfox-browser.git
cd swiftfox-browser
powershell -ExecutionPolicy Bypass -File windows\build.ps1
.\windows\target\release\swiftfox.exe
```
</details>

## Project layout

```
swiftfox-browser/
├── macos/                  macOS app: Swift + AppKit + WKWebView
│   ├── SwiftFox/           Swift sources
│   │   └── Resources/      toolbar UI (chrome.html), internal pages, icons
│   ├── Info.plist
│   └── scripts/            build.sh, .dmg layout
├── windows/                Windows app: Rust + Win32 + WebView2 (Cargo workspace)
│   ├── crates/swiftfox-app       window, native Win32 toolbar, tabs, WebView2 pages
│   ├── crates/swiftfox-core      address-bar logic (shared, tested on every OS)
│   ├── crates/swiftfox-storage   history and bookmarks
│   ├── installer/          Inno Setup script
│   └── build.ps1
├── docs/                   architecture, memory notes, release steps
└── .github/workflows/      CI and release builds
```

The two apps share the same design but not code: macOS uses Swift because WebKit's API is native there,
Windows uses Rust with a native Win32 toolbar and WebView2 for pages. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Contributing

Bug reports and pull requests are welcome, especially from Windows users. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
