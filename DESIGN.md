---
name: Rewarp
description: Local-only Windows 11 instant-replay clipper and gameplay recorder
source-of-truth: src/ui_kit/theme.rs
colors:
  bg: "#181825"
  side: "#11111b"
  surface: "#1e1e2e"
  raised: "#313244"
  hover: "#3b3d4f"
  popover: "#1e1e2e"
  line: "#313244"
  line-soft: "#2a2b3c"
  text: "#cdd6f4"
  text-muted: "#a6adc8"
  text-dim: "#7f849c"
  primary: "#cdd6f4"
  on-primary: "#11111b"
  danger: "#f38ba8"
  danger-bg: "rgba(243,139,168,0.16)"
  success: "#a6e3a1"
  favorite: "#f9e2af"
  accent-default: "#cba6f7"
typography:
  caption: "Segoe UI 12 regular"
  body: "Segoe UI 13 regular"
  label: "Segoe UI Semibold 13"
  title: "Segoe UI Semibold 15"
  heading: "Segoe UI Semibold 20"
  section: "Segoe UI Semibold 11, uppercase"
rounded:
  sm: "6px"
  md: "8px"
  lg: "12px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "20px"
  xxl: "24px"
sizes:
  button: "34px (28px small)"
  dialog-width: "360px"
  toggle: "34x20px"
icons: "Phosphor Fill (egui-phosphor), 18px, greyscale"
---

# Rewarp design

The tokens above mirror `src/ui_kit/theme.rs`. If the two disagree, the code
wins; update this file in the same change.

## Principles

1. **Tone, not outlines.** Panels are told apart by background shade
   (`bg` → `side` → `surface` → `raised`). Borders are only used on floating
   layers: dialogs, menus, popovers.
2. **Quiet chrome, colourful content.** Navigation, buttons and icons use the
   surface and text shades of Catppuccin Mocha. Colour comes from clip thumbnails and game art.
3. **One accent, used sparingly.** Catppuccin Mocha mauve (`#cba6f7`) marks
   what is on or chosen (switches, ticks, the picked tile or filter, the open
   tool) and the main action of a screen. Sliders and handles are white, other
   buttons white or grey. The editor's tracks have a hue each, see
   `theme::track`. Red only for record and delete, gold for favourites.
4. **Weight for hierarchy.** Titles and labels use Segoe UI Semibold; body text
   is regular and muted. No all-caps except the small side-panel section labels.
5. **One spacing scale.** 4 / 8 / 12 / 16 / 20 / 24. No other gaps.
6. **Filled icons.** Phosphor Fill only, 18 px, through `ui_kit::icons` names.

## Layout

- **Icon rail** (left, icons only): Home, Clips, Folders, Storage at the
  bottom, Settings. The active item is a rounded square on `raised`.
- **Library panel** (beside the rail, collapsible): All clips, Favorites,
  then Folders (user-created, right-click empty space → New folder) and Games
  (automatic folders, one per detected game), then Trash.
- **Top bar**: current game banner and status, hotkeys shown as keycaps.
- **Clip grid**: thumbnail with the info below it (title, game, length, age).
- **Opening a clip**: a pop-up over the library with the player, the audio
  tracks (tick to include) above the trim strip, and an "Edit" button.
- **Editor**: fills the window. Tools on a narrow rail with a panel beside
  it, the picture in the middle, settings of the selection on the right, the
  timeline below. Tracks run from edge to edge: text, videos on top,
  the main video with its sound, music. An empty track only opens while a
  video is dragged up. Selected things get a white frame with a grip at each end. Sound is
  drawn from the middle of its lane, up and down.
- **Settings**: nine pages in three groups, some with tabs, each a card or two of rows
  separated by `line-soft`. Descriptions are one short sentence.
- **First-run setup**: steps listed on the left, one step's content on the
  right. No account, no sign-in.
- **Notifications** (clip saved, export done): bottom centre. Cards on the desktop
  (screenshot, capture on or off) are in the lower right corner of the screen,
  one above the other (`corner` in the recorder); each kind can be turned off.

## Components (all in `src/ui_kit/`)

| Component | Use |
|---|---|
| `Button::primary` | The main action. White. At most one per view. |
| `Button::secondary` | Other actions. |
| `Button::ghost` | Low-emphasis actions. |
| `Button::danger` | Delete, Discard. Soft red. |
| `ConfirmDialog` | Every confirmation. Title, message, actions stacked full-width with the main action on top. Enter confirms, Esc and backdrop cancel. |
| `Toggle` | On/off settings. Accent when on. |

## Writing

- Dialog titles are questions about the result: "Delete 3 clips?",
  "Discard your edits?".
- Buttons name the action: "Delete", "Discard", "Keep editing". Never "OK",
  "Yes" or "No".
- Sentence case everywhere ("Start recording", not "Start Recording").
- Every visible string goes through `tr_ui`. Rewarp is in English only for now.

## Don'ts

- No coloured outlines, glows or gradients on controls.
- No accent-coloured buttons.
- No raw `Color32::from_rgb` or literal sizes in screens; use `theme`.
- No telemetry, accounts or cloud prompts.
