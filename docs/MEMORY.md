# Memory: what SwiftFox controls and what it doesn't

## Why Activity Monitor shows a separate "youtube.com" process

SwiftFox is a native shell around the system web engine. On macOS that engine is WebKit, and WebKit
splits a browser into several processes:

| Process (Activity Monitor name) | What it is |
|---|---|
| `SwiftFox` | The app: windows, tabs, menus, history, bookmarks |
| `SwiftFox Graphics and Media` | WebKit's GPU process: compositing, video decoding |
| `com.apple.WebKit.Networking` | Shared network stack, cookies, cache |
| `https://www.youtube.com` (one per site) | **The web page**: its JavaScript, DOM, images and video buffers |
| a small `WebContent` process | SwiftFox's own toolbar UI, plus one spare process WebKit keeps warm |

Each website runs in its own sandboxed process so a crash or an exploit in a page can't reach the browser.
Safari does exactly the same thing, and Chrome does it too (the `Google Chrome Helper (Renderer)` rows).
**The real memory of a browser is the sum of all of these processes**, for any browser.

## Where a YouTube tab's memory goes

`footprint -p <pid>` on the YouTube page process (macOS 15.8, M4, ~10 minutes of playback):

| Category | Size | Meaning |
|---|---|---|
| WebKit malloc | 514 MB | YouTube's JavaScript heap and page data |
| media | 74 MB | video buffers |
| JS JIT generated code | 69 MB | YouTube's compiled JavaScript |
| graphics | 34 MB | decoded images, layers |
| **total** | **736 MB** | |

None of this is browser overhead. YouTube's web app is large, and a browser can't make a page smaller
than the page's own code and data. A 100 MB total for a YouTube tab isn't possible in any browser today.

## Measured: SwiftFox vs Safari (same engine)

Same video (`aqz-KE-bpKQ`), fresh launch, measured 90 s after opening. One run each, so treat ±10% as noise.

| | SwiftFox 1.4 | Safari 18.6 |
|---|---|---|
| YouTube page process | 529–544 MB | 653 MB |
| App process | 22–25 MB | 32 MB (+ ~10 Safari helper processes) |
| GPU + Networking | ~55 MB | not measured |

Ad and tracker blocking on an ad-heavy page (cnn.com, 45 s after opening):

| | Blocking off | Blocking on |
|---|---|---|
| Page process | 350 MB | **252 MB** |
| Networking | 38 MB | 23 MB |

On YouTube, blocking made no measurable difference: YouTube serves most of its ads from its own servers.

## What SwiftFox does about memory

1. **Small shell.** The app is ~0.5 MB and uses ~25 MB, with no bundled engine.
2. **Lazy tabs.** A new tab is a local page; no page process exists until you navigate.
3. **Tab sleep.** On macOS a background tab's web view is destroyed and its back/forward state saved, which
   frees the whole page process. It reloads when you return. Defaults:
   - normal: keep 1 recent background tab, unload others after 3 minutes
   - Low Power Mode: keep 1, unload after 2 minutes
   - memory pressure warning: keep none, unload after 15 seconds; critical: immediately

   Tabs that are playing media, using the camera or microphone, in fullscreen, downloading, holding
   unsaved form input, or marked **Keep tab awake** are never unloaded.
   On Windows, background tabs are suspended with WebView2's `TrySuspend` and a low memory target.
4. **Content blocking** with WebKit's compiled rule lists (macOS).

## Measure it yourself (macOS)

```bash
# list SwiftFox's helper processes and their real memory (same number Activity Monitor shows)
for p in $(pgrep -f 'WebKit.WebContent|WebKit.GPU|WebKit.Networking|MacOS/SwiftFox$'); do
  footprint -p $p | sed -n 2p
done
```
Note: helper processes of every WebKit app (Safari, Mail, …) share these names; the list above
includes them all, so quit other WebKit apps first for a clean number.
