# VitaTheme Architect

<p align="center">
  <img src="Assets/app_icon.png" alt="VitaTheme Architect icon" width="128">
</p>

VitaTheme Architect is a desktop app for PS Vita custom themes. You can make your own themes, edit existing ones, keep your collection in one place, download themes other people have shared, and send them to your Vita. It runs on Windows, macOS and Linux.

Version 3 is a rewrite in Rust with a new interface. Themes, settings and your library from v2 all carry over.

## What it does

- Make and edit themes: wallpapers, app icons, colours and background music, saved in the Vita's own theme format. A PS Vita simulator next to the editor shows the lock screen, home pages with the moving background waves, LiveArea, and plays the theme's music and system sounds, so you can see the theme before it goes on the console.
- Import themes from a folder or a `.zip`, and manage them in your library.
- Browse and search themes from the community, and import them.
- Submit your own theme (or a new version of one) to the community repository.
- Send themes to your Vita over Wi-Fi using VitaShell's FTP server, and pull themes back off it.
- Play AT9 music in the app (including loops), and convert WAV, MP3, FLAC, OGG and other audio to AT9 for theme BGM.
- Optional AI icon generator that makes a set of app icons to match a theme's wallpapers. It downloads what it needs the first time you use it, so it doesn't make the app itself any bigger.

## Screenshots

These are real screenshots of the app running, not AI-generated images.

The theme library:

![Theme library](docs/screenshots/library.png)

Editing a theme, with the simulator on the right:

![Theme creator with the PS Vita simulator](docs/screenshots/creator.png)

The system icons page. You can replace any of the 17 app icons or keep the console's own:

![System icons](docs/screenshots/system-icons.png)

## Download

Builds are on the [Releases page](https://github.com/Slyfalco/Vita-Theme-Architect/releases/latest). Pick your OS, your architecture and an edition:

- Architecture: most PCs are x64. Apple Silicon Macs (M1, M2, M3 and later) and ARM laptops are arm64.
- Edition: AI includes the icon generator. Standard leaves it out and is a smaller download.

Installing:

- Windows: run the installer (`-setup.exe`, or the small `-online-setup.exe` that downloads the rest), or unzip the portable `.zip`.
- macOS: open the `.dmg` and drag the app into Applications, or use the `.zip`.
- Linux: make the `.AppImage` executable (`chmod +x`) and run it, or extract the `.tar.gz`. You need GTK 3, WebKitGTK 4.1 and xkbcommon, which most desktops already have (on Debian/Ubuntu: `libgtk-3-0 libwebkit2gtk-4.1-0 libxkbcommon-x11-0`). A portable AppImage keeps its settings and themes in a `VitaThemeArchitect-data` folder next to it.

The app updates itself and stays on the edition you picked. Updating never touches your settings or library.

The builds aren't code-signed yet, so Windows SmartScreen or macOS Gatekeeper may warn you the first time. On Windows choose "More info" and then "Run anyway"; on a Mac, right-click the app and choose Open.

## Using it with your Vita

You need a Vita on custom firmware with VitaShell. Settings → Connection in the app walks you through starting VitaShell's FTP server and entering the Vita's IP address and port.

## How this was made

Parts of this project's code and documentation were generated with AI (Claude Code, by Anthropic). I designed the app and decided how everything should work and look, directed the work step by step, reviewed what was produced, and changed or fixed the code myself wherever it needed it.

It has been heavily tested. Every release is tried out by hand before it goes up, and the themes it makes are installed and checked on a real PS Vita, where they fully work. Every bug I found in testing was fixed before release, including the small things. The code also has automated tests.

The same goes for [at9codec](https://github.com/Slyfalco/at9codec), the AT9 audio codec the app uses. It's a clean-room implementation, and its output was checked on real hardware.

## Running from source

You need a current stable [Rust](https://rustup.rs/) toolchain.

```bash
cargo run -p vta-app --release
```

You'll also need:

- Windows: the MSVC build tools (Visual Studio Build Tools with "Desktop development with C++"). The theme submission window uses WebView2, which Windows 10 and 11 already have.
- macOS: the Xcode command-line tools.
- Linux: the GTK 3, WebKitGTK and ALSA development packages (on Debian/Ubuntu: `libgtk-3-dev libwebkit2gtk-4.1-dev libasound2-dev`).

Cargo downloads at9codec automatically. If `Cargo.toml` has a `[patch]` section pointing at a local copy, clone at9codec next to this repository.

The community browser and theme submission only work in official builds.

## Building the app

The `xtask` packager builds the app for the OS and architecture you're on:

```bash
cargo run -p xtask --release -- package --edition ai        # with the AI icon generator
cargo run -p xtask --release -- package --edition standard  # without it
cargo run -p xtask --release -- package --edition both
```

The output goes to `dist/v3/`: the app folder, a `.zip` or `.tar.gz`, and on Linux an `.AppImage` too (add `--no-appimage` to skip it).

The interface is built with [Slint](https://slint.dev).

<a href="https://slint.dev"><img src="docs/made-with-slint.png" alt="Made with Slint" width="160"></a>

## License

The source code is under the VitaTheme Architect License (see [`LICENSE`](LICENSE)). You can use, study, modify and build it, and share the source and your changes. A few things are kept back: the official release builds, the name and branding, and the online theme service. Official builds have integrity protection and shouldn't be modified or passed off as official, and unofficial builds aren't allowed to use the online service. Anything you build from source for yourself isn't affected by that.

If you share the app, its source, or anything based on it, credit the original, for example: *"Based on VitaTheme Architect by Slyfalco, https://github.com/Slyfalco/Vita-Theme-Architect"*, in the description or docs, and on the About or credits screen if it has one.

This is a summary, not legal advice.

## Third-party licenses

The app uses open-source components that keep their own licenses:

- Slint (interface): see https://slint.dev for its licensing.
- at9codec (AT9 audio): a clean-room AT9 codec written by Slyfalco (https://github.com/Slyfalco/at9codec), MIT with an attribution requirement. Its license, with the notices of the projects it was developed from, ships with the app as `licenses/at9codec-LICENSE.txt`. at9codec isn't affiliated with the owners of the AT9 format.
- wry (submission window), cpal, image, zip, ureq and other Rust crates, under their own permissive licenses (MIT, Apache-2.0 and similar).
- The optional AI icon generator downloads its own Python runtime and libraries (such as PyTorch and Diffusers) the first time it's used. They aren't bundled and keep their own licenses.
