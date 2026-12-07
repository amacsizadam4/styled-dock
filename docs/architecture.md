# How Styled Dock works

Styled Dock is a native Windows desktop application written in Rust. It uses the
`windows` crate to call Windows APIs directly. There is no web frontend or
Electron runtime. The main thread owns the windows and processes their messages;
a worker handles shell launches and icon extraction.

## Folder map

```text
src/
  main.rs             Startup, command-line options, and module wiring
  config.rs           TOML loading, defaults, validation, and atomic saves
  i18n.rs             Extensible language registry, messages, and native captions
  dock/
    window.rs         Dock window, messages, drag and picker coordination
    items.rs          App grouping, pin order, utility entries, and accessible names
    menu.rs           App and dock command menus and command selection
    hotkeys.rs        Native hotkey registrations and conflict reporting
    app_status.rs     Cooperative per-window progress and overlay reports
    window_picker.rs  Live window previews, picker layout, and input
    layout.rs         Icon positions, sizing, and hit testing
    animation.rs      Hover, launch, and reorder animation
    render.rs         Dock drawing using Direct2D/DirectComposition
    downloads.rs      Recent Downloads stack and file interactions
  topbar/
    mod.rs            Status-bar window and menus
    bar_render.rs     Status-bar drawing
    bar_status.rs     Audio, battery, power-plan, and network status
    panels.rs         Wi-Fi, Bluetooth, and display controls
    extensions.rs     Quick Settings status and extension panels
  ui/
    settings.rs       Settings window and native dialog state
    settings/extensions.rs  Extension discovery and Settings bindings
    app_picker.rs     Searchable Windows installed-app picker
    accessibility.rs Native UIA/MSAA item providers and keyboard/pointer routing
    popup.rs          Shared menus, panels, sliders, and fonts
    theme.rs          Light/dark mode
    icons.rs          Vector control artwork
  platform/
    watcher.rs        Discovers current-desktop app windows and watches desktop events
    interfaces.rs     Scoped IP Helper interface table used by status providers
    app_identity.rs   Window/shortcut AppIDs and durable hosted-app relaunch links
    app_badges.rs     Notification Center snapshots and app-reported unread counts
    jump_list.rs      Worker-side Recent lists and read-only cached task loading
    shell.rs          Launches apps/files and extracts Windows icons
    files.rs          Native file context menus and drag data
    placement.rs      Monitor choice, fullscreen detection, AppBar reservations
    taskbar.rs        Taskbar hiding and the independent recovery watchdog
    tray.rs           Notification-icon bridge
    tray/cache.rs     Tray snapshot validation and persistence
    lifecycle.rs      Single-instance protection and graceful shutdown
    startup.rs        Optional Startup-folder shortcut
    hotspot.rs        Shared mobile hotspot state and bounded WinRT operations
    notification.rs   Styled Dock's own notification-area icon and menu
    system.rs         Windows shortcuts and session/power actions
  extensions/
    mod.rs            Bounded child-process sampling, action dispatch, and snapshots
    manifest.rs       Manifest discovery, compatibility, and per-extension settings
    samples.rs        Bundled network and logical-disk samplers using the public response
extensions/           Embedded manifests for the optional examples
assets/topbar/        SVG status icons embedded at build time
resources/            Windows manifest, dialog layouts, and version metadata
resources/locales/    Embedded English and Turkish message catalogs
examples/             Small Windows integration diagnostics
scripts/dev.ps1       Windows test, launch, and smoke runner
docs/                 Usage, architecture, roadmap, and development history
.github/workflows/    Windows build and selected deterministic tests
```

`main.rs` exposes shared modules through crate-level imports so modules can refer
to services consistently, such as `crate::shell` and `crate::config`.

## Launching and switching apps

The window watcher enumerates visible app windows, reads executable paths and
available app identities, and groups them into dock entries. Clicking a running
entry activates or minimizes a window. Right-clicking lists individual windows.
Pinned entries are stored in TOML. Windows shell APIs resolve icons and launch
desktop shortcuts or packaged apps.

A single dock shows the configured pins on every virtual desktop. Its running
items and window actions include windows on the current virtual desktop across
all monitors. The watcher uses Windows' virtual desktop manager when available
and always filters DWM-cloaked windows. Monitor selection moves the dock and its
associated top bar, reservation, and taskbar lease. Pinned order and app identity remain global. Notification dots and unread counts follow the app
identity for visible items, including closed pins. Progress and overlays
aggregate only the visible item's eligible windows. Simultaneous docks remain
gated on mixed-DPI display and Explorer recovery checks.

The optional Win+number registrations follow the currently pinned app order,
with Start, Search, and other utilities excluded. Settings reports the
combinations rejected by Windows. The dock releases its registrations on exit.

The badge worker refreshes Notification Center and the unread-count snapshot
off the UI thread. It wakes the renderer only for changed state. Dock items use
the same identity as their window group, including resolved shortcuts for
closed pinned apps. Window attention continues to follow the shell hook's
per-window state.

## Drawing and input

The dock and top bar are custom Windows windows. Direct2D/DirectComposition draw
the surfaces; Windows messages carry pointer, keyboard, timer, and display events.
Layout code is separate from animation and drawing so position calculations can
be tested without rendering the entire desktop.

| Area | Start here | Focused test filter |
| --- | --- | --- |
| Dock interaction | [`run_dock` and `window_proc`](../src/dock/window.rs) handle the message loop, drag and click behavior, and routing to the picker and settings. | `window::tests` |
| Live window previews | [`open_picker`](../src/dock/window.rs) calls [`Picker::open`](../src/dock/window_picker.rs). The picker owns DWM thumbnails, card geometry, and keyboard and pointer handling. | `dock::window_picker::tests` |
| Settings | [`SettingsWindow::open`](../src/ui/settings.rs) creates the dialog and posts preview/save messages to the dock. [`resources/app.rc`](../resources/app.rc) defines the controls. | `ui::settings::tests` (interactive desktop) |

Downloads uses Windows-provided file icons and shell data objects. Dragging a
file out hands the transfer to Windows, which handles copy/move/link behavior.
The right-click menu comes from the shell, with an extra Show in folder action.

## Replacing the taskbar

Taskbar hiding is optional. A separate watchdog process keeps the selected
display's Explorer taskbar hidden and restores its saved state when the dock
exits or crashes. AppBar APIs reserve screen space for the top bar or dock when
requested. Explorer's auto-hide setting is global, which limits per-monitor
behavior.

Tray mirroring is the most experimental part. A bridge receives notification-icon
messages using an undocumented shell protocol, copies icon images, forwards
callbacks to their apps, and caches observed registrations. Apps that do not
register again may not appear on initial discovery. This is not a complete
replacement implementation of Explorer's shell interfaces.

## Configuration and tests

The app first looks for `config.toml` in the working directory, then beside its
executable. If neither exists, it uses the embedded `config.example.toml`.
Writes preserve existing values/comments where possible and replace the file
atomically. Invalid configuration offers backup and reset.

Tests live next to the relevant Rust code under `#[cfg(test)]`. Native integration
tests need Windows and can depend on desktop/Explorer state. The CI workflow
builds the app and runs selected tests that do not require an interactive desktop.

## Unreleased app integration

Window AppIDs take precedence over process identities even when AppsFolder cannot
resolve them. `app_identity` preserves relaunch metadata in managed shell links;
argument-bearing shortcuts without an AppID are not reduced to a host executable.
The dock matches launch targets and resolved shortcut identities before creating
an unpinned entry. HWND sorting gives keyboard cycling stable order despite
activation changing EnumWindows Z order.

Jump List reads and launches run on the existing STA shell worker. The UI caches
bounded entry lists and preloads them with app icons. Opening a context menu
requests a refresh for its next opening. Recent entries use
`IApplicationDocumentLists`; tasks/custom categories use an optional, bounded
version-2 CustomDestinations reader and native `IPersistStream` deserialization.
No Explorer caches are modified. This does not expose pinned destinations or
provide taskbar-equivalent Jump List editing.

## GitHub updater

`platform/update.rs` launches the embedded `scripts/update.ps1` outside the UI
process. A named mutex serializes helpers; the script queries GitHub's latest
stable release, requires an exact `styled-dock.exe` asset with SHA-256 metadata,
and stages it beside the executable for atomic replacement. `--quit` and the
existing watchdog handle shell restoration. A temporary environment variable
requests a startup acknowledgement after native window/service initialization.
The previous executable remains as `.update-backup`; failures are recorded under
`%LOCALAPPDATA%\StyledDock\Updates`. No config files are distributed by the updater.

For releases, upload an x64 MSVC release build named exactly `styled-dock.exe`.
The GitHub tag must be `vMAJOR.MINOR.PATCH` (or omit `v`), match the compiled Cargo
version, and exceed the installed version. Future releases must retain the startup
acknowledgement protocol. Prereleases and drafts are excluded. GitHub must supply
the asset digest. The current trust boundary is GitHub/HTTPS; independent release
signatures are not yet implemented. Development builds cannot self-update.

## Extensions

Discovery and sampling do not run inside either UI message loop. A supervisor
starts enabled executables with a two-second deadline, caps their output, and
places each invocation in a kill-on-close Windows job. The settings dialog and
Quick Settings consume separate snapshots. A dock context menu action submits
the selected extension ID to the supervisor. The worker owns child execution,
and the dock owns the active job's lifetime. See [extension authoring](extensions.md).
