# Contributing

Thanks for helping! Small, focused pull requests are easiest to review.

## Reporting bugs

Please include your OS version, SwiftFox version (SwiftFox → About), the page URL if relevant,
and steps to reproduce. For memory reports, include the numbers from the script in
[docs/MEMORY.md](docs/MEMORY.md) rather than a single Activity Monitor row.

## Development

**macOS** (Xcode Command Line Tools):
```bash
SWIFTFOX_ARCH=arm64 ./macos/scripts/build.sh && open target/macos/SwiftFox.app
```

**Windows** (Rust stable + Visual Studio Build Tools):
```powershell
cd windows
cargo run -p swiftfox
```

Before opening a PR on the Windows code:
```bash
cd windows
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```
`swiftfox-core` and `swiftfox-storage` build and test on any OS. `swiftfox-app` needs Windows
(or `cargo check --target x86_64-pc-windows-msvc` for a type check from macOS/Linux).

## Guidelines

- Memory and startup time are features. Explain the cost of anything that adds a process, a timer or a dependency.
- Keep the two platforms in step: a toolbar change usually needs an edit in
  `macos/SwiftFox/Resources/chrome.html` (HTML) and in `windows/crates/swiftfox-app/src/toolbar/` (native Win32).
- Windows toolbar window procedures must not hold the toolbar state borrowed across anything that runs a
  message loop (menus, focus changes, `SetWindowText`). See the note at the top of `toolbar/mod.rs`.
- No telemetry, no accounts.
