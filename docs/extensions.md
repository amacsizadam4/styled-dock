# Styled Dock extensions

Open **Settings → Extensions** to find optional samplers. Select a sampler,
choose **Enable extension**, then save and restart the dock. **Configure…**
opens that extension's TOML file. Disk Activity reads Windows logical-disk
counters for the configured drive, such as `drive = "D:"`. Network Activity
totals changes on active hardware interfaces. Both are disabled by default.
Enable either one to show its latest rates in the top bar, then select its
item to open its panel. Other status extensions are available under
**Quick Settings → Extensions…**.

## Build a status extension

The extension folder is relative to the active `config.toml`. Create
`extensions/example.clock/` and add `manifest.toml` and `clock.exe`.

```toml
api = 1
id = "example.clock"
name = "Local clock"
name_tr = "Yerel saat"
executable = "clock.exe"
interval_seconds = 10
```

Use a lowercase ID consisting of dot-separated letters, digits, and hyphens.
The directory and manifest IDs must match. The `styled-dock.` prefix is
reserved for bundled providers. The executable must be a local file in the
manifest directory. `name_tr` is optional. The bundled examples use this same
manifest and response format.

Compile this small Rust example with `rustc clock.rs` into the extension folder.

```rust
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--styled-dock-status-v1")) {
        std::process::exit(2);
    }
    let _settings = args.next();
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    println!("text = \"{seconds} Unix seconds\"");
    println!("panel = \"Seconds since January 1, 1970 UTC\"");
}
```

The dock launches `clock.exe --styled-dock-status-v1 <settings-path>` in the
extension directory with `STYLED_DOCK_LANGUAGE` set to `en` or `tr`. On success,
exit zero and write UTF-8 TOML to stdout. `text` is required and `panel` is
optional. Each line has at most 100 visible characters and the panel has at
most four lines. Send the complete result within two seconds and keep stdout
within 4 KiB. The interval is clamped to 5–300 seconds. Failed or timed-out
samples retry after 30 seconds. The panel displays the latest complete sample
when opened.

To add an action to the dock's background context menu, supply `dock_action`
and optionally `dock_action_tr` in the manifest. The action is invoked with
`--styled-dock-action-v1 <settings-path>`. Its process has the same deadline.
The status and action entry points share the executable and settings path.
Extensions run under the signed-in user's account. Enable only executables you
trust. Windows jobs bound their lifetime but grant the same file access as
other apps launched by the user.

## Disable, update, and remove

Disable an extension in Settings, save and restart, then remove its directory
to uninstall it. Use **Refresh** in Settings after adding or removing
directories. Settings are stored in `extension-settings/<id>.toml` beside the
active config so that updating or removing the provider directory preserves
its settings. An incompatible or incomplete manifest appears in Settings
with its Enable control unavailable. Up to eight extensions can be enabled.

## Report app progress and overlay glyphs

A cooperating desktop app can send a synchronous `WM_COPYDATA` message to the
`StyledDockWindow` class. Use the source top-level window as `wParam`,
`COPYDATASTRUCT.dwData = 0x53445031`, and a 24-byte payload. Send from the same
interactive desktop and use `SendMessageTimeoutW` to bound the caller's wait.

| Bytes | Field |
| --- | --- |
| 0 | State, 0 clear, 1 indeterminate, 2 determinate, 3 paused, 4 error |
| 1 | ASCII letter or digit to overlay, or 0 to clear the glyph |
| 2–7 | Reserved, zero |
| 8–15 | Completed, unsigned little-endian 64-bit integer |
| 16–23 | Total, unsigned little-endian 64-bit integer |

For determinate, paused and error states, total must be nonzero. Normal
progress clears when completed reaches total. Send state 0 to clear any other
progress state. Overlay glyphs are independent and remain until explicitly
cleared or the window closes. Grouped windows use error, paused, normal and
indeterminate in descending priority, then the least-advanced progress.
The most recently updated overlay wins among visible windows. A return value
of 1 acknowledges an accepted report. Reports live in
memory and a sender can republish after the dock restarts. Windows' own
`ITaskbarList3` calls are separate from this interface.
