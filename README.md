# Styled Dock

A macOS-inspired dock for Windows. **v1.8.0**

Styled Dock combines an app dock with a small status bar for sound, Wi-Fi,
battery, time, and other Windows controls.

Download the [latest Windows executable or portable ZIP](https://github.com/amacsizadam4/styled-dock/releases/latest).

## Screenshots

### App dock and status bar

Pin and switch between apps from the dock, reach recent downloads, and see system status in the top bar.

![Styled Dock on the Windows 11 desktop, with pinned and running apps below and system status above](docs/screenshots/dock-and-top-bar.png)

### Appearance settings

Change the color mode, dock size, hover zoom, and background opacity.

![Styled Dock Appearance settings showing color mode, dock size, hover zoom, and opacity controls](docs/screenshots/appearance-settings.png)

## Run the Windows release

The release is built for Windows x64. Before running it on a fresh Windows
installation, install the [Microsoft Visual C++ Redistributable (x64)](https://aka.ms/vc14/vc_redist.x64.exe).
This provides `VCRUNTIME140.dll`, which Styled Dock needs to start.

If you downloaded the portable ZIP, extract it first. Then run `styled-dock.exe`
from the extracted folder or from wherever you saved the standalone executable.

## About this project

Styled Dock is an independent project shaped by hands-on testing and feedback.
I'm sharing it so other people can try it, understand how it works, and help
improve it. Some parts are experimental, especially the Windows tray integration.

Have a suggestion, found a bug, or want a new feature? **Open an issue.** Pull
requests, explanations, and small improvements are welcome too. You don't need
to be an expert to contribute.

## What it does

- Pin, launch, reorder, and switch between apps.
- Start and Search on the far left by default; drag them wherever you prefer.
- Recent Downloads with file dragging, Windows right-click actions, and Show in folder.
- Sound, network, battery, clock, and quick settings in the top bar.
- Optional Disk Activity and Network Activity items with live rates and separate panels.
- Light/dark appearance, hover zoom, and optional auto-hide.
- First-time setup, English/Turkish UI, and optional Windows startup.
- Optional Windows taskbar hiding, with quit and recovery controls.

## Build from source

You'll need Windows, [Rust](https://www.rust-lang.org/tools/install), and the
Visual Studio C++ Build Tools with the Windows SDK. Use Rust's MSVC toolchain.

```powershell
git clone https://github.com/amacsizadam4/styled-dock.git
cd styled-dock
cargo build --release --locked
.\target\release\styled-dock.exe
```

First launch opens setup. Choose your language and startup preferences, review
the other pages, and click **Finish setup**. Settings and setup completion save
locally to `%LOCALAPPDATA%\StyledDock\config.toml` on new installations. Existing
`config.toml` files in the working directory or beside the executable keep priority.
Right-click the dock to open Settings; **General** contains language and Windows
startup controls. Most changes use **Save and restart**.

New setups reserve dock space and hide the Windows taskbar. To restore the Windows taskbar:

```powershell
.\target\release\styled-dock.exe --restore-taskbar
```

## Read more

- [Using the dock and Downloads](docs/usage.md)
- [How the code works and where to find things](docs/architecture.md)
- [Current status, known limitations, and roadmap](docs/roadmap.md)
- [Contributing](CONTRIBUTING.md)

This is a personal Windows project, not an official Microsoft or Apple product.
v1.0 is the first public version; it does not yet cover every Windows taskbar
feature. Real hardware and Windows-version coverage are limited. See the roadmap
for known gaps and test limitations.

Released under the [MIT license](LICENSE).
