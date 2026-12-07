# Architecture

SwiftFox is two native apps with one design. Each is a thin shell around the web engine the OS
already ships, so the browser itself stays small and the engine gets security updates from the OS.

```
            ┌───────────────────────────── window ─────────────────────────────┐
            │  toolbar: tabs, omnibox, bookmarks bar                            │
            │    macOS:   a small web view (chrome.html)                        │
            │    Windows: native Win32 window drawn with GDI (no web engine)    │
            │        ▲ state                 │ commands                         │
            │        │                       ▼                                  │
            │  native controller (tabs, sleep policy, history, bookmarks)       │
            │        │ one engine view per *awake* tab                          │
            │        ▼                                                          │
            │  page web view  ── runs in its own sandboxed engine process ──    │
            └───────────────────────────────────────────────────────────────────┘
```

## macOS (`macos/`): Swift + AppKit + WKWebView

| File | Responsibility |
|---|---|
| `main.swift`, `AppDelegate.swift` | App lifecycle, menus, shortcuts, memory-pressure source, idle timer |
| `BrowserViewController.swift` | One window: tab list, page web views, toolbar bridge, navigation, downloads |
| `TabModel.swift` | Tab state, address resolution (`resolveAddress`), sleep policy (`TabSleepTrigger`) |
| `TabActivity.swift` | Script in an isolated world that reports unsaved form input (blocks sleep) |
| `ContentBlocker.swift` | Ad/tracker rules compiled into a `WKContentRuleList` |
| `InternalPages.swift` | `swiftfox://` pages (history, bookmarks, about) and the toolbar resource handler |
| `HistoryManager.swift`, `BookmarkManager.swift` | Local JSON storage in `~/Library/Application Support/SwiftFox` |
| `AddressSuggestions.swift` | Omnibox ranking, off the main thread |
| `AppUpdates.swift` | Sparkle downloads and installs signed updates from GitHub Releases |
| `Resources/chrome.html` | The whole toolbar UI (HTML/CSS/JS, no framework) |

Built with plain `swiftc` (`macos/scripts/build.sh`), no Xcode project, no dependencies.

**Tab sleep.** Every 30 s (and on memory-pressure events) each window ranks background tabs by last use.
Eligible tabs are checked in three steps: native checks (not loading, no camera/mic, not fullscreen, no
downloads, no popup that still needs its opener), then a script asks the page (no unsaved input, no
picture-in-picture), then `requestMediaPlaybackState` confirms nothing is playing. The web view is then
destroyed and `interactionState` (history + scroll) is kept so the tab restores on return.

## Windows (`windows/`): Rust + Win32 + WebView2

WebView2 is used **only for web pages**. Everything around them is plain Win32, so the browser UI does not
start a Chromium renderer process of its own.

A Cargo workspace:

| Crate | Responsibility |
|---|---|
| `swiftfox-app` | `tao` window, `wry`/WebView2 page views, tab management, sleep policy (`power.rs`), custom frame (`frame.rs`) |
| `swiftfox-app/src/toolbar` | Native toolbar: tab strip, caption buttons, navigation row, omnibox (Win32 `EDIT` control), suggestions dropdown, bookmarks bar, New Tab page, native popup menus. Drawn with GDI into an off-screen bitmap |
| `swiftfox-core` | Omnibox input → URL or Google search, tab model. Pure Rust, unit-tested on every OS |
| `swiftfox-storage` | History and bookmarks as JSON with file locking, safe across multiple windows |

SwiftFox suspends inactive pages with `ICoreWebView2_3::TrySuspend`. After the longer idle period,
it closes eligible sleeping WebView2 controllers and retains their tab metadata. Selecting one of
these tabs builds a new controller and reloads the saved URL.

**Toolbar ↔ browser.** The toolbar keeps a `Model` (tabs, address, back/forward state, bookmarks) that the
browser replaces after each change. Clicks and keys in the toolbar become `Command`s sent through the event
loop, so toolbar window procedures never touch browser state directly. This matters because creating a
WebView2 or opening a menu runs a nested Windows message loop.

| File | Responsibility |
|---|---|
| `toolbar/mod.rs` | Window classes, window procedures, omnibox subclass, menus, `Toolbar` API |
| `toolbar/layout.rs` | Pure geometry and hit testing (unit-tested) |
| `toolbar/paint.rs` | GDI drawing |
| `toolbar/model.rs` | `Model`, `Command`, omnibox suggestion rows |
| `toolbar/gdi.rs` | Colours (light and Incognito), fonts, shapes, alpha-blended favicons |
| `hotkeys.rs` | Keyboard shortcuts shared by pages and the omnibox |

## Why not share code between the two?

WebKit's full API (content rules, interaction state, media state, process termination) is only available
natively from Swift/Objective-C on macOS. A cross-platform webview crate would hide exactly the APIs that
tab sleep and blocking depend on. The look of the toolbar and the URL rules are kept in sync by hand.
