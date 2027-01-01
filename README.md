<div align="center">

<img src="assets/icon.png" alt="NoxClip logo: a clapperboard with a play sign" width="112" />

# NoxClip

Instant replay for Windows 11, written in Rust.<br />
Press a key and the last seconds of your game are saved.

[Download](../../releases/latest) · [Overlay](#overlay) · [Keys](#keys) · [Build it](#build-it) · [License](#license)

<img src="docs/images/noxclip-home.png" alt="The NoxClip home page with the latest clip, recent clips and instant replay switched on" width="100%" />

</div>

NoxClip is a changed version of [Rewarp by reqonn](https://github.com/reqonn/Rewarp). The recorder,
the library and the editors come from there. NoxClip adds one-click uploads, warns you when nothing
is being recorded, and has its own look.

## What NoxClip changes

| | |
| --- | --- |
| **Upload** | Sends a clip or screenshot to [pic.noxie.xyz](https://pic.noxie.xyz) and copies the link. It is in the clip menu, the viewer and the menu of the corner card. Clips can go to your own cloud storage instead: **Settings > Cloud storage > Upload provider**. Up to 5 GB, no MKV. |
| **Clip saved** | A card in the corner shows the new clip. If saving failed, it says why. |
| **Not recording** | When no new picture arrives for ten seconds, you get a card, a tray notice, a red light on the tray icon and a sound. |
| **Restarts** | The recorder starts again after a crash, however often that happens. |
| **Whole screen** | Clips of a game can show its whole screen, so what you switch to is in them too. Off by default. |
| **Overlay** | FPS, usage and temperatures over your game, in three sizes or as you like it. Off by default. See [Overlay](#overlay). |
| **FPS** | Benchmarks a game from one press of a key to the next, then shows average, 1% and 0.1% lows, stutters, frame times and what the PC was doing. |
| **Badges** | A short word at the top of the screen when you mute the microphone or start and stop a benchmark. Not in your clips. |
| **Setup** | One program that installs, updates, repairs and uninstalls NoxClip. |
| **Discord** | A status with the game you clip, shown only while a game runs. On by default, with a switch in the settings. |
| **Look** | [Catppuccin](https://catppuccin.com) Mocha with mauve. |
| **Updates** | Finds new releases of NoxClip here. One click downloads, checks and installs them. |
| **Left out** | Rewarp's own updates and its problem reports. |

<img src="docs/images/noxclip-card.png" alt="The corner card saying Not recording, with the reason below" width="420" />

Cards are not shown over games in exclusive full screen. There, only the sound can warn you, so keep
sounds switched on in the settings if you play that way.

## What it does

- Keeps the last 15 seconds to 30 minutes ready, or records a whole session
- Records games in full screen, borderless or in a window, and the desktop
- Encodes on the graphics card, so closing the window leaves only a small recorder running
- Records game, microphone and other apps as separate sound tracks
- Sorts clips by game, with folders, favorites, search and a Trash
- Edits videos on several tracks with text, music, pictures and speed
- Takes screenshots and recordings of any part of the screen, with a photo editor and a Snipping Tool in the Start menu
- Records with any frame rate from 15 to 240 fps
- Uploads clips to your own cloud storage (Cloudflare R2, Backblaze B2, Amazon S3 or any other S3 storage) and shares a link

## Install

1. Download `NoxClip-Setup-x64.exe` from the [latest release](../../releases/latest).
2. Start it and click **Install**. It needs no admin rights.
3. NoxClip opens when you close Setup. Switch **Run NoxClip** off if you do not want that.

If NoxClip is running, Setup closes it first. If it does not close, or a recording is running, Setup
offers to force quit it.

To update, repair or uninstall, open Setup again, or find NoxClip under **Settings → Apps → Installed
apps** in Windows. Setup looks for the newest version and installs that. Your clips always stay, and
your settings stay unless you choose otherwise.

Without installing: unpack `NoxClip-…-x64.zip` to a folder of its own and start `noxclip.exe`.

You need Windows 11 and a graphics card from NVIDIA, AMD or Intel. The programs are not signed, so
Windows may show a warning: choose **More info**, then **Run anyway**. `SHA256SUMS.txt` in the
release has the checksums of all files.

## Overlay

Turn it on in **Settings → Overlay**. It is over your game but not in your clips.

| Mode | What it shows |
| --- | --- |
| Simple | FPS |
| Advanced | FPS, GPU and CPU usage and temperature, VRAM, RAM |
| Expanded | Also average FPS, 1% and 0.1% lows, frame times with a graph, clocks, power, fan, busiest core, memory of the game, network, resolution and time |
| Custom | What you tick under **Settings → Overlay → Custom**: any of these, in your order, each with its own size and color, with or without its name |

<kbd>Ctrl</kbd> + <kbd>F11</kbd> in a game lets you drag the overlay to its place while you see the game. **Show other
modes** shows the boxes of the other modes faintly, and the overlay snaps to their edges. The game is not in front
meanwhile, so some games pause or go silent. <kbd>Esc</kbd>, **Done** or the same key goes back to the game.

In **Settings → Hotkeys** you can set a key that shows or hides it, and one that goes to the next mode.
Games under **Excluded games** on the overlay page never get the overlay.

Under **Appearance** you choose the size, the colors and opacity of text and background, a shadow and round
corners. **Move overlay** opens a full screen view where you drag the overlay to its place, separately for
each mode.

- FPS, CPU temperature and CPU power need a small helper program, because Windows only gives them to
  administrators. Windows asks once when you turn the overlay on. The helper is in Program Files, runs
  only while the overlay is shown, and can be removed on the same page.
- CPU temperature and power also need the [PawnIO](https://pawnio.eu) driver. NoxClip does not install
  it. Without it, those two values stay empty.
- Nothing is put into the game. Because of that the overlay cannot be seen over a game in exclusive
  full screen. Choose borderless in such a game.
- **Experimental:** OpenGL games like Minecraft and osu! are black in clips and hide the overlay in full screen with an
  NVIDIA card, unless the driver shows them through Windows. NoxClip sets that once, at its first
  start, and tells you: "Vulkan/OpenGL present method" becomes "Prefer layered on DXGI Swapchain" for
  all games. Change it back in that message or in Settings, Capture. Uninstalling puts it back.
  The downsides: OpenGL and Vulkan games can have slightly more input lag or a little less FPS, and a
  few programs may flicker. For one game alone, choose "Prefer native" under Program Settings in the
  NVIDIA Control Panel; that game is then black in full screen again.
- The overlay can only be moved while the game is in a window or in windowed full screen (borderless).
- GPU clock and power are only shown for NVIDIA cards.

## Keys

| Key | What it does |
| :---: | --- |
| <kbd>F8</kbd> | Save a clip |
| <kbd>F9</kbd> | Mark a moment |
| <kbd>F10</kbd> | Start or stop recording |
| <kbd>F7</kbd> | Open the snipping tool |
| <kbd>Ctrl</kbd> + <kbd>F7</kbd> | Screenshot of the whole screen |
| <kbd>Ctrl</kbd> + <kbd>M</kbd> | Microphone on or off |
| <kbd>Ctrl</kbd> + <kbd>F11</kbd> | Move the overlay in your game |

These are the defaults. Change them in **Settings → Hotkeys**.

## What goes online

There is no account and no tracking. Your clips and settings stay on your PC. Only these go out:

- **Updates** asks GitHub for the latest release at the start and every four hours. It downloads
  nothing until you click.
- **Upload** sends that one file to pic.noxie.xyz. Anyone with the link can open it.
- **More languages for Copy text** downloads the reading models from Hugging Face, once.
- **Show activity on Discord** tells the Discord app on your PC which game you are playing, and
  Discord shows it on your profile. It is on by default; switch it off in **Settings → General**.

Settings are in `%APPDATA%\NoxClip`. The clips folder is your choice, `Videos\NoxClip` by default.

## Build it

You need Windows 11 (x64), stable [Rust](https://rustup.rs), the Visual Studio C++ build tools with
the Windows SDK, and PowerShell 7.

| Command | What it does |
| --- | --- |
| `pwsh -File tools/deploy.ps1` | Builds, installs to `%LOCALAPPDATA%\Programs\NoxClip` and starts it |
| `pwsh -File tools/release.ps1` | Tests, builds and publishes the next NoxClip release |

Installing restarts the recorder, so save the replay first if you want to keep it.

Our own changes live on the branch `noxclip`. Versions are the Rewarp version and a number of our
own, such as `2.5.2-noxclip.2`. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) shows how the parts fit
together, and [AGENTS.md](AGENTS.md) has the rules for code and design. Both come from Rewarp and
still use its name.

## License

The overlay helper contains two modules from [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules)
by namazso ([LGPL 2.1](assets/pawnio/COPYING)).

[GPL v3](LICENSE) with the [extra terms](NOTICE.md) of the original: keep the credit, say that it is
changed, use your own name and logo. If you pass NoxClip on, its source has to come with it.

NoxClip is based on [Rewarp](https://github.com/reqonn/Rewarp), © 2026 reqonn and contributors, which
has parts from [Rewind](https://github.com/BioBuch/Rewind), © BioBuch. Neither of them makes or
supports NoxClip, so please do not report its problems there.
