<p align="center">
  <img src="assets/logo.png" alt="ChessPilot logo" width="120" />
</p>

<h1 align="center">ChessPilot</h1>

<p align="center">
  <b>Your chess app shows the move. ChessPilot plays it.</b><br />
  An offline chess assistant that reads the board on your screen, asks Stockfish for the best move or Maia for a human-like one, and plays it for you.
</p>

<p align="center">
  <a href="https://github.com/OTAKUWeBer/ChessPilot/releases/latest"><img src="https://img.shields.io/github/v/release/OTAKUWeBer/ChessPilot?style=for-the-badge&amp;color=0E80C0" alt="Latest stable release" /></a>
  <a href="https://github.com/OTAKUWeBer/ChessPilot/releases"><img src="https://img.shields.io/github/downloads/OTAKUWeBer/ChessPilot/total?label=downloads&amp;style=for-the-badge&amp;color=CAF979" alt="Download count across all published releases" /></a>
  <a href="https://github.com/OTAKUWeBer/ChessPilot/actions/workflows/native.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/OTAKUWeBer/ChessPilot/native.yml?branch=main&amp;label=build%20%26%20tests&amp;style=for-the-badge" alt="Main branch builds, analysis and tests" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-F48041?style=for-the-badge" alt="MIT license" /></a>
</p>

<p align="center">
  <a href="docs/INSTALLING.md#windows-x64"><img src="https://img.shields.io/badge/Windows-0078D6?style=for-the-badge" alt="Windows installation" /></a>
  <a href="docs/INSTALLING.md#linux-x64"><img src="https://img.shields.io/badge/Linux-FCC624?style=for-the-badge&amp;logo=linux&amp;logoColor=black" alt="Linux installation" /></a>
  <a href="docs/INSTALLING.md#android"><img src="https://img.shields.io/badge/Android-3DDC84?style=for-the-badge&amp;logo=android&amp;logoColor=black" alt="Android installation" /></a>
  <a href="docs/INSTALLING.md#macos"><img src="https://img.shields.io/badge/macOS-000000?style=for-the-badge&amp;logo=apple&amp;logoColor=white" alt="macOS installation" /></a>
  <a href="native/"><img src="https://img.shields.io/badge/core-Rust-CE422B?style=for-the-badge&amp;logo=rust&amp;logoColor=white" alt="Rust core" /></a>
  <a href="app/lib/"><img src="https://img.shields.io/badge/UI-Flutter-02569B?style=for-the-badge&amp;logo=flutter&amp;logoColor=white" alt="Flutter interface" /></a>
</p>

<p align="center">
  <a href="https://github.com/OTAKUWeBer/ChessPilot/releases/latest"><b>Download</b></a>
  &nbsp;·&nbsp;
  <a href="docs/INSTALLING.md"><b>Install guide</b></a>
  &nbsp;·&nbsp;
  <a href="#demo"><b>Watch the demo</b></a>
  &nbsp;·&nbsp;
  <a href="docs/BUILDING.md"><b>Build from source</b></a>
</p>

<p align="center">
  <img src="assets/readme/chesspilot-loop.gif" width="100%" alt="ChessPilot reads the board, asks Stockfish, plays the move and checks it landed. In Auto mode it waits for each reply and answers until checkmate. Runs on Windows, Linux and Android." />
</p>

## How it works

| | Step | What happens |
| :-: | --- | --- |
| 1 | **Capture** | Takes a screenshot of the screen, kept in memory. Normal play never saves it to disk. |
| 2 | **Detect** | An ONNX vision model finds the board and every piece, with a refined retry for small boards. |
| 3 | **Think** | **Stockfish** picks the best move at the depth you choose, or **Maia** picks the move a human at your chosen rating would play. Both run on your own CPU. |
| 4 | **Play + verify** | Clicks or drags the piece (taps on Android), then captures again to check the move landed. |

Turn on **Auto** and it repeats this every time your opponent replies: it waits, checks the reply is legal, answers, and keeps going until the game ends. If anything looks uncertain, it stops instead of guessing.

## Supported platforms

| | Windows | Linux | Android | macOS |
| --- | --- | --- | --- | --- |
| **Packages** | Setup EXE or portable bundle | Portable executable, AppImage, DEB or `.run` installer | ARMv7, ARM64, x86-64 or universal APK | DMG disk image with one universal app (Apple Silicon and Intel) |
| **Requires** | x64 | x64 with X11, or a wlroots Wayland compositor with `grim` | Android 7.0+ (API 24) | macOS 11+ |
| **Reads the board with** | Native screen capture | X11/XTEST or `grim` | Whole-display sharing | Main-display capture (Screen Recording permission) |
| **Plays moves with** | Mouse click or drag | Mouse click or drag | Touch-control service | Mouse click or drag (Accessibility permission) |
| **Interface** | Window beside your board | Window beside your board | Movable floating overlay | Window beside your board |
| **Offline after setup** | Yes | Yes | Yes | Yes |

**Mac:** tested in real games on an Apple Silicon Mac, with click and drag moves and Auto. Thanks to [Vertixx01](https://github.com/Vertixx01) for testing and fixing it. Install steps are in the [macOS notes](docs/INSTALLING.md#macos).

Not supported yet: iOS, and GNOME/KDE Wayland (portal) automation. See [platform evidence](docs/TESTING.md) for what has been tested and what is still open.

## Features

- **Local analysis:** persistent ONNX detection and Stockfish, with in-memory captures.
- **Two engines:** Stockfish for the best move, or Maia for human-like moves at a rating from under 1100 to 2000+. A quick Stockfish check rejects most big blunders, and openings stay sound.
- **Small-board recovery:** a bounded refined search retries unreadable board crops before reporting an error.
- **Manual and Auto play:** Click or Drag, verified moves, legal opponent-reply tracking and waits you can cancel.
- **Castling and promotions:** confirmed king/rook moves update castling controls for both colors; returning home does not restore lost rights.
- **Clear game results:** checkmate/stalemate panels, New game, and readable move errors with technical details available separately.
- **Desktop engine setup:** compact progress display, CPU-compatible official Stockfish downloads, integrity checks and reuse on later launches.
- **Phone overlay:** movable app-logo bubble, compact Play/Auto/Stop/Exit controls, touch targets and a separate settings dashboard.
- **Diagnostics:** bounded rotating logs, desktop log-folder access and Android log sharing.

The same bundled [detection model](assets/models/chess_detection.onnx.sha256) is used on every platform. Stockfish runs on the CPU; GPU acceleration is not enabled.

## What's new in 3.4

- **Roblox chess (3.4.1):** moves now land on Roblox boards such as Phonk Chess and RoChess, in Click and Drag mode. Other sites keep their speed. See the [3.4.1 release notes](docs/releases/3.4.1.md).
- **Shortcuts from any window:** <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> plays the next move, <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>A</kbd> turns Auto on or off and <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> stops, without clicking ChessPilot first. See [Desktop shortcuts](#desktop-shortcuts).

From 3.3:

- **In-app updates:** ChessPilot tells you when a new version is out. On Windows, macOS and Linux it downloads, checks and installs it for you; on Android it opens the download in your browser. See [Updating](docs/INSTALLING.md#updating).
- **Auto color:** choose **Auto** and ChessPilot finds your color from the board when you press Play, which helps in online games where you don't know your side in advance.
- **Phone panel color button:** switch Auto, White and Black from the floating panel without opening the app.
- **Manual Play doesn't wait:** if your opponent hasn't moved yet, it tells you and stops.
- **macOS:** moves now land on the board, and the window stays on top. 3.3.1 also brings the chess window to the front before each move, which macOS 14 and newer need.
- **Shortcuts (3.3.1):** <kbd>F</kbd> finds your color, <kbd>A</kbd> is Auto play.
- **3.3.2:** Auto keeps going through one-off misreads, and the Mac app is no longer experimental.
- **3.3.3:** Windows portable updates install from the app, and the update pop-up fits every screen. Portable users on 3.3.0 to 3.3.2 need to download 3.3.3 once by hand.

3.2 added Maia, a human-like engine with a rating slider, and the Mac app. See the [3.4.1 release notes](docs/releases/3.4.1.md) for download choices, upgrades and limitations.

## Demo

[![Watch ChessPilot: first move, Auto endgame and confirmed checkmate](assets/demo-preview.png)](assets/chesspilot-demo.mp4)

[Watch the full-quality video (42 seconds, 1080p MP4)](assets/chesspilot-demo.mp4). Real Windows recordings against a computer bot show setup, an opening move, then the end of another game through confirmed checkmate. The middle is omitted and playback speed changes are labeled.

## Install

1. Download your package from [**GitHub Releases**](https://github.com/OTAKUWeBer/ChessPilot/releases/latest).
2. Follow the [installation and first-launch guide](docs/INSTALLING.md). It covers choosing the right package, Windows setup/portable use, the macOS disk image and permissions, Linux sessions, Android permissions, the one-time Maia download, and updating/uninstalling.

> [!TIP]
> **Android install blocked or touch control greyed out?** Follow the [Play Protect and touch-control steps](docs/INSTALLING.md#android-installation-and-restricted-settings). Menu names vary by phone; opening App info from the main Settings app list can show a menu that shortcuts hide.

<details>
<summary><b>Which package should I pick, and what's inside?</b></summary>
<br />

The model ships with every platform. Desktop checks for a CPU-compatible official Stockfish engine and downloads it only when missing; Linux portable executables, AppImages and DEBs keep it in persistent user data, while the `.run` installation and desktop bundles keep it beside the app. Android packages its compatible engines/network. Gameplay works offline after setup.

Linux packages include Flutter, Rust, ONNX Runtime, the model and GTK dependencies. Choose AppImage or the extensionless portable executable to launch directly, DEB for a Debian/Ubuntu system installation, or `.run` for a per-user installation. The intermediate `bundle/chesspilot` executable still needs its whole bundle.

Development desktop packages are also available from [successful Rust + Flutter builds](https://github.com/OTAKUWeBer/ChessPilot/actions/workflows/native.yml?query=branch%3Amain). The download badge totals published release assets across all versions; it does not count CI artifact downloads.

Windows installers are currently unsigned, the macOS app is ad-hoc signed but not notarized (approve its first launch in Privacy & Security), and Android release builds currently use the developer's local debug key.

</details>

## Start playing

1. Launch the Linux one-file app, install the app package, or keep the entire portable desktop bundle together.
2. Finish engine setup. On Android, enable touch control and agree to share the entire display; notification controls give you Stop and Exit.
3. Open an unobstructed 2D chessboard and move the app or overlay away from it.
4. Choose **Auto**, **White** or **Black**. With **Auto**, ChessPilot takes the side at the bottom of the board as yours when you press Play, which helps in online games where you don't know your color in advance; **New game** finds it again. Then set any castling rights that apply, and Click/Drag mode. Press **Play Next Move**, or **Auto** on your turn. **Play Next Move** plays one move and stops; if your opponent hasn't moved yet, it tells you so instead of waiting. **Auto** waits for each reply and keeps playing.
5. Press **Stop** to pause. Android **Exit** also closes the engine and ends capture. Choose **New game** after a finished game.

A screenshot cannot show earlier castling or en-passant history, so start on your turn with the right castling rights. After the first verified position, legal moves keep that information up to date. Uncertain input is never blindly repeated.

> [!NOTE]
> ChessPilot is made for practice, analysis and games against bots. Follow the rules of any site you play on.
>
> On Android, some chess apps block screen capture in certain modes, such as live online games in the chess.com app. ChessPilot can't read the board there, and there's no workaround on a normal phone. [More about this](docs/INSTALLING.md#apps-that-block-screen-capture).

### Desktop shortcuts

| Color screen | | While playing | |
| :-: | --- | :-: | --- |
| <kbd>F</kbd> | Find my color from the board (Auto) | <kbd>P</kbd> | Play next move |
| <kbd>W</kbd> / <kbd>B</kbd> | Play as White / Black | <kbd>A</kbd> | Auto play on / off |
| <kbd>D</kbd> / <kbd>C</kbd> | Drag / Click moves | <kbd>K</kbd> / <kbd>Q</kbd> | Kingside / queenside castling |
| <kbd>↑</kbd> / <kbd>↓</kbd> | Screenshot delay | <kbd>Esc</kbd> | Stop and go back to the color screen |

<kbd>←</kbd> / <kbd>→</kbd> work anywhere: depth with Stockfish, rating with Maia.

The keys above need the ChessPilot window to have focus. These three work from any window, so you can stay on the board:

| | |
| :-: | --- |
| <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> | Play next move |
| <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>A</kbd> | Auto play on / off |
| <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> | Stop |

On macOS, <kbd>Alt</kbd> is <kbd>⌥ Option</kbd>. On Linux with Wayland, apps cannot see keys pressed in other windows, so bind keys in your compositor to `pkill -USR1 -x chesspilot` (play next move) and `pkill -USR2 -x chesspilot` (Auto on / off).

Phone controls do not show desktop shortcuts.

## Engine settings and display sizes

| | Desktop | Android |
| --- | --- | --- |
| Hash / threads (new configurations) | 256 MB / 2 | 128 MB / 2 |
| Default depth | 15 | 10 |
| Depth range | 10–30 | 8–30 |

Existing settings are kept. Lower depth means less search work, trading strength for speed. More threads or memory do not guarantee lower total move latency. Optional strength and tablebase settings, and compatibility limits, are explained in [engine configuration](docs/ENGINE_CONFIG.md).

**Maia (human-like play).** Choose **Maia** above the slider, then pick a rating. The first time, ChessPilot downloads the Maia model once (42 MB) and checks its fingerprint; after that it works offline. It is the [Maia-2](https://github.com/CSSLab/maia2) rapid model, converted to ONNX. How it plays:
- It picks moves by how likely a player at that rating is to play them, so games vary.
- A quick, shallow Stockfish check rejects moves that lose a lot of evaluation (300 centipawns or more, roughly a piece) and leave the position worse than +3. It catches most blunders but is not a guarantee.
- For the first ten half-moves, which Maia-2 was not trained on, it chooses among Maia's likely moves that Stockfish rates as sound.

<details>
<summary><b>Window and overlay sizes</b></summary>
<br />

The desktop baseline is **380×520 logical pixels**, with a **360×480 minimum**. Initial sizing and minimums fit the usable monitor area, and growth on high-resolution screens is gradual. Size calculations cover 720p–8K at 100%–300% scaling. Widget checks include 320×568, 380×520 and enlarged text. These check the sizing and layout logic; they do not certify every monitor.

Android uses density-independent sizes: a **48 dp** movable bubble and a **216 dp** expanded panel, kept inside system-bar and cutout bounds. Unusual screens, foldables and more phones still need physical testing.

</details>

## Troubleshooting

- **Board not detected:** keep it visible, 2D and clear of overlays. Refinement runs automatically; a board too small to read still fails safely.
- **Android install or touch control blocked:** see the [Play Protect and restricted-settings guide](docs/INSTALLING.md#android-installation-and-restricted-settings). Other APK architectures do not remove these platform restrictions.
- **Capture unavailable:** check the platform capability/permission explanation. On Android, unlock and restart whole-display sharing after capture is lost.
- **Black board on Android, or no board found in one app only:** that app blocks screen capture on that screen. The chess.com app does this in live online games. Android enforces it, and there's nothing ChessPilot can do on a normal phone. See [apps that block screen capture](docs/INSTALLING.md#apps-that-block-screen-capture).
- **Engine setup fails:** use a writable app folder and a working connection, or put a compatible offline Stockfish executable beside the desktop app.
- **Play disabled:** choose a color, finish setup, stop Auto, or choose New game after the game ends.
- **Need details:** open Help/Shortcuts → Diagnostics / logs. Android can share logs through its share menu.

<details>
<summary><b>Where are the logs?</b></summary>
<br />

Logs are named `chesspilot-native.log`. Windows normally uses `%LOCALAPPDATA%/ChessPilot/logs`; Linux uses XDG state/data directories; Android keeps logs private until you share them. Logs rotate, and normal gameplay does not save screenshots or model tensors.

When reporting a problem, include your build, OS/device/display server, board/browser, mode/depth and the relevant diagnostics.

</details>

## Build and contribute

Use [BUILDING.md](docs/BUILDING.md) for pinned SDKs, prerequisites for every platform, copyable build commands and output paths. Installing a downloaded app does not need the build tools. The interface is Flutter; Rust owns the detector, engine and automation pipeline.

| Guide | Contents |
| --- | --- |
| [Installation](docs/INSTALLING.md) | Packages, first launch, permissions, updates and uninstall |
| [Building](docs/BUILDING.md) | Windows, Linux/Arch, macOS and Android source builds |
| [Engine settings](docs/ENGINE_CONFIG.md) | Defaults, optional Stockfish configuration and how Maia uses it |
| [Architecture](docs/ENGINEERING.md) | Runtime pipeline and platform boundaries |
| [Testing](docs/TESTING.md) | Checks, recorded physical evidence and remaining cases |
| [Releases](docs/RELEASING.md) | One-command version updates and distribution checks |
| [Contributing](CONTRIBUTING.md) | How to propose changes |

Source: [Rust core and runtime](native/) · [Flutter interface](app/lib/) · [Android platform services](app/android/app/src/main/kotlin/io/github/otakuweber/chesspilot/)

<details>
<summary><b>Verification and release status</b></summary>
<br />

<a href="https://www.codefactor.io/repository/github/otakuweber/chesspilot/overview/main"><img src="https://www.codefactor.io/repository/github/otakuweber/chesspilot/badge/main?style=for-the-badge" alt="CodeFactor quality grade for main" /></a>
<a href="https://github.com/OTAKUWeBer/ChessPilot/issues"><img src="https://img.shields.io/github/issues/OTAKUWeBer/ChessPilot?style=for-the-badge&amp;color=CE5842" alt="Open GitHub issues" /></a>

Checks cover domain rules, reference fixtures, engine failure/recovery/shutdown, actual inference, controller transitions, native buffer ownership, configuration, diagnostics, installers and platform adapters. Integration checks that need an engine, display or network are explicit opt-ins.

The build-and-tests badge covers Rust formatting, Clippy, native tests, Flutter analysis/tests, desktop builds, model inference and Maia checks on Windows, Linux and macOS, plus all Android APK builds. CodeFactor shows its separate static-analysis grade for `main`; a dash means no grade is available yet. Neither badge represents test coverage or certification of every device.

Remaining release gates include production signing (Windows, Android, and an Apple Developer ID with notarization for macOS), real-game testing on a physical Mac (including Retina and multiple displays), Maia on a physical phone, clean-install/distribution review, longer memory/performance/security testing, more monitor/phone coverage, physical phone castling/promotions/rotation/revocation cases, and non-wlroots portal support. A successful build does not cover every device or runtime case. See [Android evidence](docs/TESTING.md#android-physical-device-evidence), [Linux checks](docs/TESTING.md#linux-capture-and-gameplay) and [desktop packaging](docs/BUILDING.md).

</details>

## License and acknowledgments

ChessPilot source is [MIT licensed](LICENSE). The Maia-2 model is MIT licensed by CSSLab; its [license](native/runtime/third_party/Maia2-LICENSE.txt) is saved next to the downloaded model. Stockfish is GPL-3.0-or-later; its license/source information comes with packaged/downloaded engines. ONNX Runtime and Pillow-derived preprocessing keep their license notices. Review dependency and model redistribution requirements before publishing binaries.

Thanks to [Zai-Kun's 2D chess detector](https://github.com/Zai-Kun/2d-chess-pieces-detection), [Stockfish](https://stockfishchess.org/), [Maia-2 by CSSLab](https://github.com/CSSLab/maia2), Flutter, Rust, ONNX Runtime and the project's contributors and testers.
