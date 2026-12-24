<div align="center">

<img src="assets/icon.png" alt="NoxClip logo: a clapperboard with a play sign" width="112" />

# NoxClip

Instant replay for Windows 11, written in Rust.<br />
Press a key and the last seconds of your game are saved.

[Download](../../releases/latest) · [Keys](#keys) · [Build it](#build-it) · [License](#license)

<img src="docs/images/noxclip-home.png" alt="The NoxClip home page with the latest clip, recent clips and instant replay switched on" width="100%" />

</div>

NoxClip is a changed version of [Rewarp by reqonn](https://github.com/reqonn/Rewarp). The recorder,
the library and the editors come from there. NoxClip adds one-click uploads, warns you when nothing
is being recorded, and has its own look.

## What NoxClip changes

| | |
| --- | --- |
| **Upload** | Sends a clip or screenshot to [pic.noxie.xyz](https://pic.noxie.xyz) and copies the link. It is in the clip menu, the viewer and the menu of the corner card. Up to 5 GB, no MKV. |
| **Clip saved** | A card in the corner shows the new clip. If saving failed, it says why. |
| **Not recording** | When no new picture arrives for ten seconds, you get a card, a tray notice, a red light on the tray icon and a sound. |
| **Restarts** | The recorder starts again after a crash, however often that happens. |
| **Discord** | A status with the game you clip, shown only while a game runs. On by default, with a switch in the settings. |
| **Look** | [Catppuccin](https://catppuccin.com) Mocha with mauve. |
| **Left out** | Rewarp's own updater and its problem reports. |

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
- Takes screenshots and recordings of any part of the screen, with a photo editor

## Install

1. Download `NoxClip-…-x64.zip` from the [latest release](../../releases/latest).
2. Unpack it to a folder of its own. Both programs have to stay together.
3. Start `noxclip.exe`.

You need Windows 11 and a graphics card from NVIDIA, AMD or Intel. The programs are not signed, so
Windows may show a warning: choose **More info**, then **Run anyway**. `SHA256SUMS.txt` in the
release has the checksum of the zip.

## Keys

| Key | What it does |
| :---: | --- |
| <kbd>F8</kbd> | Save a clip |
| <kbd>F9</kbd> | Mark a moment |
| <kbd>F10</kbd> | Start or stop recording |
| <kbd>F7</kbd> | Open the snipping tool |
| <kbd>Ctrl</kbd> + <kbd>F7</kbd> | Screenshot of the whole screen |
| <kbd>Ctrl</kbd> + <kbd>M</kbd> | Microphone on or off |

These are the defaults. Change them in **Settings → Hotkeys**.

## What goes online

There is no account and no tracking. Your clips and settings stay on your PC. Only these go out:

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
| `pwsh -File tools/update.ps1 -Check` | Looks for a new Rewarp release and whether it merges cleanly |
| `pwsh -File tools/update.ps1` | Merges that release, tests, builds and installs it |
| `pwsh -File tools/release.ps1` | Tests, builds and publishes the next NoxClip release |

Installing restarts the recorder, so save the replay first if you want to keep it.

`update.ps1` needs the original as a second remote:

```powershell
git remote add upstream https://github.com/reqonn/Rewarp.git
```

Our own changes live on the branch `noxclip`. Versions are the Rewarp version and a number of our
own, such as `2.5.2-noxclip.2`. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) shows how the parts fit
together, and [AGENTS.md](AGENTS.md) has the rules for code and design. The other files in `docs` are
Rewarp's and describe the original.

## License

[GPL v3](LICENSE) with the [extra terms](NOTICE.md) of the original: keep the credit, say that it is
changed, use your own name and logo. If you pass NoxClip on, its source has to come with it.

NoxClip is based on [Rewarp](https://github.com/reqonn/Rewarp), © 2026 reqonn and contributors, which
has parts from [Rewind](https://github.com/BioBuch/Rewind), © BioBuch. Neither of them makes or
supports NoxClip, so please do not report its problems there.
