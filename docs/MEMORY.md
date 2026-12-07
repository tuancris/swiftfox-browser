# Measuring SwiftFox memory

On macOS, Activity Monitor can list SwiftFox, Web Content, Graphics and Media, and Networking separately. A page process may appear under its website's address. The SwiftFox row covers the app process. The app and its WebKit helpers are all relevant when comparing browsers.

## macOS 1.4.4 test

Apple M4, 16 GB, macOS 15.8.3. Each build opened the same local test page, which held a 128 MiB JavaScript buffer. A single blank New Tab was selected and the test page was left in the background for about four minutes. This was one run per build.

| Build | SwiftFox app process | WebKit web content, graphics and networking | App + WebKit subtotal |
|---|---:|---:|---:|
| 1.4.3 | ~20 MB | ~184 MB including the background page | ~204 MB |
| 1.4.4 | ~20 MB | ~46 MB after the background page exited | ~66 MB |

The figures are rounded physical footprint readings from macOS `top`, cross-checked against the Memory tab in Activity Monitor while the page was loaded. The subtotal covers the SwiftFox app and its attributed WebKit processes. AppKit services such as the window theme service are outside this subtotal. The test page process itself was about 139 MB in Activity Monitor before it exited.

An active page stays loaded. A separate 1.4.4 test played the Blender Foundation’s Big Buck Bunny on YouTube at Auto quality. In one sample, SwiftFox used about 22 MB, the page process about 485 MB, and the app plus attributed WebKit processes about 610 MB. Video quality, playback time, and site state can change those figures.

## macOS 1.4.5 test

On the same Mac, a local test loaded three pages, including the 128 MiB fixture, then selected a blank New Tab. In the 1.4.4 run, all three background pages were still loaded after about 110 seconds. The SwiftFox and WebKit subtotal was about 229 MB. In a 1.4.5 run, the oldest page entered sleep at about 63 seconds. The subtotal was about 85 MB after its WebKit process exited, with about 17 MB in the app process.

Another 1.4.5 run still had the page loaded at the 110-second sample. These are individual measurements. macOS can defer background scans, and WebKit determines when an unloaded page's process exits.

## When tabs sleep

- Starting in 1.4.5, older background pages are eligible after one minute. The two most recently used background pages wait three minutes in normal mode or two minutes in Low Power Mode or Energy Saver. Periodic scans can add up to about 30 seconds under typical conditions.
- **Sleep background tabs** tries eligible background tabs immediately. **Keep tab awake**, in a tab's context menu, opts that tab out.
- The active tab, active media, downloads, and unsaved form edits can prevent sleep. Memory pressure can shorten the idle period.
- macOS releases the WebKit view and restores its navigation state when it wakes. WebKit can retain a renderer briefly after a tab sleeps.
- Starting in Windows 1.4.8, SwiftFox first suspends eligible WebView2 pages. It can then unload sleeping HTTP(S) pages after five minutes in the background, three minutes in Energy Saver, or 15 seconds under Windows memory pressure. Scans can add some delay. Tabs with Back or Forward history stay suspended. Selecting an unloaded tab reloads its URL and attempts to restore the page's scroll position.

## Measure on Windows

In one Windows 1.4.8 desktop test, a local page held a 128 MiB JavaScript buffer with each memory page touched. The isolated WebView2 process group used 276.7 MiB of private committed memory while the page was suspended and 122.6 MiB five seconds after its WebView closed. These readings cover the WebView2 processes serving the test window.

Run the PowerShell sampler with one SwiftFox window open and the same pages in each build being compared. Record a sample after all tabs load, then select a blank New Tab and take another sample after at least six minutes.

```powershell
powershell -ExecutionPolicy Bypass -File windows\measure-memory.ps1 -Label loaded -CsvPath memory.csv
powershell -ExecutionPolicy Bypass -File windows\measure-memory.ps1 -Label after-idle -CsvPath memory.csv
```

The sampler includes SwiftFox and the WebView2 processes associated with its profiles. `PrivateMiB` measures private committed memory. `WorkingSetMiB` sums resident working sets, which can count shared pages more than once. To compare with Chrome or Edge, launch that browser with a dedicated `--user-data-dir` and pass the same directory as `-ProfilePath` with `-Browser Chrome` or `-Browser Edge`. For an isolated SwiftFox run using `WEBVIEW2_USER_DATA_FOLDER`, pass that directory as `-ProfilePath`.

## Repeat a measurement

1. Quit SwiftFox and any other apps using WebKit that can be closed for the test. Relaunch SwiftFox with one test window.
2. Open **Activity Monitor → Memory**. Record the SwiftFox row and its Web Content, Graphics and Media, and Networking rows by PID. Process names alone can match helpers from other apps.
3. Compare identical workloads at the same point. For video, use the same URL, video quality, and elapsed playback time. For tab sleep, select a blank tab, wait for the sleep indicator, and give WebKit time to exit its cached process.
4. Use `footprint -p PID` or `top -l 1 -pid PID -stats pid,command,mem` if you want a repeatable command-line reading for a known process.
