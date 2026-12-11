# Lumacut

A lightweight, **native** CapCut-style video editor for Windows, written in Rust.
No browser engine, no Electron — a ~10 MB executable that runs on old PCs
(developed on an Intel i5-2400 with Intel HD Graphics 2000).

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design.

![Lumacut editing a project: media bin, player, inspector and multi-track timeline](docs/screenshots/editor.png)

## Features

**Editing**
- Multi-track timeline: unlimited video/overlay tracks and audio tracks, auto-created when clips overlap
- Drag & drop from the media bin or straight from Explorer
- Split (S), trim by dragging edges, trim-to-playhead (Q / W), ripple delete, duplicate, copy/paste
- Magnetic snapping to clip edges and the playhead
- Freeze frame (F), extract audio to its own track, speed 0.25×–4× (pitch preserved)
- Track hide / mute / lock, filmstrip thumbnails and audio waveforms on clips
- Unlimited undo/redo, autosave + “Recover last session”

**Visuals**
- Transform: position, scale, rotation, opacity, crop, flip — editable on the canvas with handles
- **Keyframes like CapCut**: animate position, scale, rotation, opacity, all 9 colour adjustments,
  filter and LUT strength, volume (ducking) and every effect's intensity. ◀ ◆ ▶ next to each slider
  adds a keyframe and jumps between keyframes; once a property has a keyframe, changing it at another
  time adds one automatically. Curves: linear, ease in/out, overshoot, bounce, elastic, hold, or a
  custom cubic-bezier edited with draggable handles (Keyframes tab). Timeline diamonds can be
  clicked, dragged to retime, right-clicked for curves and deleted with Delete; the player draws the
  motion path of animated positions.
- **44 transitions**: dissolves, wipes, slides, pushes, whips, glitch, heart/diamond/clock masks, and 3D / organic
  ones: cube, page flip, flip, swap, cross zoom, zoom blur, dreamy zoom, ripple, film burn, crosswarp
- **45 effects** in 9 categories (colour, blur, shadow & glow, glitch, retro, stylize, distort, light & weather,
  camera motion): VHS, RGB split, thermal vision, tilt shift, drop/long shadow, glow, outline, shine, wave,
  twirl, magnify, emboss, paper, scanlines, rain, lightning, starburst, … — on one clip or as an
  **effect layer** over everything below
- **LUTs**: 12 built-in looks (teal & orange, film, bleach bypass, day for night, …) plus any 3D `.cube` file, with strength
- **25 animated elements**: name/location lower thirds, callout, subscribe button, chat messages, speed lines,
  number counter, bar/column/pie/line charts, progress bar, hand-drawn circle/underline/strike/highlighter/cross/arrow,
  and animated backgrounds (notebook, paper, starburst, waves, zigzags, liquid contours, grid) — all editable
- In/out/loop animations: fade, zoom, slide, spin, pop, letter-by-letter, typewriter, pulse, float, wave, …
- 12 filters with strength + 9 color adjustments (exposure, temperature, highlights, vignette, …)
- Chroma key (green/blue screen) with spill suppression, 7 blend modes
- Text with any installed font, outline, glow, gradient, shadow, background box; 24 styles (neon, lower third, comic, …)
- Canvas formats: 16:9, 9:16 (TikTok/Reels), 1:1, 4:5, 4:3, 21:9, 4K

**Audio**: per-clip volume (dB), fade in/out, FFT noise reduction, music tracks, level meter, and
**22 built-in sound effects** (whoosh, riser, impact, boom, pop, ding, chime, glitch, record scratch, typing, …)
with click-to-preview. They are synthesized by Lumacut, so they are free to use in any video.

**AI assistants**: an MCP server (`lumacut-mcp.exe`) lets Claude Desktop, Claude Code and Antigravity
build and export edits for you — see [AI assistants (MCP)](#ai-assistants-mcp).

All effects, transitions, LUT looks, elements and sounds are original work written for Lumacut
(inspired by common editor features; no third-party templates, footage or recordings are included).

**Export**: MP4 (H.264/H.265), WebM (VP9), MOV, GIF, MP3, WAV · 480p–4K · 24–60 fps ·
hardware encoders auto-detected (NVENC, Quick Sync, AMF, Media Foundation) · progress, ETA, cancel ·
save current frame as PNG.

The preview and the export use **the same compositor**, so what you see is what you get.

## Requirements

- Windows 10/11 (x64), OpenGL 3.x graphics (any iGPU from ~2011 on)
- **FFmpeg** (`ffmpeg.exe` + `ffprobe.exe`). The installer and the portable zip **bundle it**, so
  end users install nothing else. Lumacut looks for it in this order:
  `LUMACUT_FFMPEG_DIR` → next to `lumacut.exe` (or `ffmpeg\` / `ffmpeg\bin\`) → `PATH`.
  For development, `winget install Gyan.FFmpeg` is enough.

## Build & run

```powershell
cargo run --release -p lumacut-app
```

The binary is `target\release\lumacut.exe`. You can pass a project (`.lcp`) or a media file
on the command line.

Run the tests (the integration test drives the real FFmpeg):

```powershell
cargo test --workspace
```

Build a demo project from your own files:

```powershell
cargo run -p lumacut-media --example demo_project -- demo.lcp clip1.mp4 clip2.mp4 photo.png music.mp3
```

### Scripted UI runs (smoke tests, screenshots)

Set `LUMACUT_SCRIPT` to a `;`-separated list of steps and the app runs them one per frame.
`shot:` saves the app's own window (not the desktop) as a PNG:

```powershell
$env:LUMACUT_SCRIPT = "wait:4; seek:14; select:1; tab:color; left:filters; shot:C:/tmp/ui.png; play; wait:2; pause; export; shot:C:/tmp/export.png; quit"
.\target\release\lumacut.exe demo.lcp
```

Steps: `wait:<s>`, `seek:<s>`, `play`, `pause`, `select:<n>` (n-th clip), `tab:<video|text|color|audio|speed|animation|effects|element>`,
`left:<media|text|transitions|effects|filters|elements|sounds>`, `export` / `close` (export dialog), `shot:<file.png>`,
`render:<file.mp4>` (start an export) + `waitexport` (errors go to `<file>.error.txt`), `quit`.

## Installer and portable build

```powershell
winget install JRSoftware.InnoSetup      # once
powershell -ExecutionPolicy Bypass -File packaging\package.ps1
```

[packaging/package.ps1](packaging/package.ps1) builds the release exe, downloads the
[BtbN FFmpeg](https://github.com/BtbN/FFmpeg-Builds) `gpl-shared` build (cached in `target\packaging`,
SHA-256 verified), stages it under `ffmpeg\bin\` next to `lumacut.exe` and writes to `dist\`:

| File | Size | |
|---|---|---|
| `Lumacut-<ver>-win64-setup.exe` | ~52 MB | Inno Setup installer ([packaging/lumacut.iss](packaging/lumacut.iss)) |
| `Lumacut-<ver>-win64-portable.zip` | ~78 MB | Unzip and run, no install |

The installer works without admin rights (per-user, or all users if the user picks it), adds a
Start-menu shortcut, an optional desktop icon, the `.lcp` file association and an "Open with"
entry for video files, and uninstalls cleanly. Options: `-SkipBuild`, `-RefreshFfmpeg` (fetch the
newest FFmpeg build), `-NoZip`, `-NoInstaller`, `-FfmpegBuild <asset name>`.

Silent install for IT deployment: `Lumacut-0.1.0-win64-setup.exe /VERYSILENT /ALLUSERS` (or `/CURRENTUSER`).

**Licensing:** Lumacut is MIT. The bundled FFmpeg build is GPL v3 (it includes x264/x265).
Lumacut only runs it as a separate program, so the two are distributed side by side. The package
ships FFmpeg's license and a `THIRD-PARTY-NOTICES.txt` with the exact FFmpeg version and where to
get its source, as the GPL requires. Keep those files when redistributing.

## AI assistants (MCP)

`lumacut-mcp.exe` is a [Model Context Protocol](https://modelcontextprotocol.io) server (stdio) with 27 tools:
create/open projects, import media, add text, effects, transitions, LUTs, elements and sound effects,
keyframes, split/move/delete, undo, preview frames and contact sheets, and export. Every edit is
saved to the `.lcp` file at once, and an open Lumacut window reloads it live.

| Client | Setup |
|---|---|
| Claude Desktop | Double-click `dist\Lumacut-<ver>.mcpb`, or run `lumacut-mcp setup claude-desktop` |
| Claude Code | `lumacut-mcp setup claude-code` (uses `claude mcp add --scope user`) |
| Antigravity | `lumacut-mcp setup antigravity` (writes `~/.gemini/config/mcp_config.json`) |

`setup` merges into the existing config (keeping a `.bak-lumacut` backup); add `--print` to only show
the snippet, `--remove` to unregister. The installer offers the Claude Desktop and Antigravity
registrations as unticked options and removes them on uninstall.

Try: *"Make a 20-second vertical video from the clips in D:\Trip with a name lower third, a cube
transition, a whoosh on each cut and a film LUT, then export it."*

## Keyboard shortcuts

| Keys | Action |
|---|---|
| Space / K, L | Play-pause, play |
| ← / →, Shift+← / → | Frame step, 1-second step |
| ↑ / ↓, Home / End | Previous/next edit point, start/end |
| S or Ctrl+B | Split at playhead |
| Q / W | Trim selected clip start / end to playhead |
| Delete, Shift+Delete | Delete (selected keyframe first), ripple delete |
| Alt+← / Alt+→, Alt+K | Previous / next keyframe, keyframe transform at playhead |
| Ctrl+C / X / V / D | Copy / cut / paste / duplicate |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| F | Freeze frame · N toggles snapping |
| Ctrl+wheel, + / − | Zoom timeline |
| F11 | Focus mode (big player) |
| Ctrl+I / E / S / O | Import / export / save / open |

## Tuning for slow PCs

- **View → Preview quality**: 270p or 360p (default) keeps playback smooth.
- **Right-click a clip in Media → Generate proxy**: makes a 540p short-GOP copy used only for preview —
  scrubbing becomes much faster. Export always uses the original file.
- **View → Hardware video decoding**: try it for H.264/HEVC sources if your GPU supports DXVA.
- Export with *Speed: Fast* (x264 veryfast) or a hardware encoder if one is listed.

## Project layout

```
crates/lumacut-core    model, editing ops, keyframes, transitions, color, text, compositor
crates/lumacut-media   FFmpeg: probe, streaming decode, audio mix, thumbnails, proxies, export
crates/lumacut-app     egui/OpenGL UI, playback engine, audio output (cpal)
crates/lumacut-mcp     MCP server for AI assistants, and `setup` for Claude Desktop / Code / Antigravity
packaging/             package.ps1 (build + bundle FFmpeg + zip) and lumacut.iss (Inno Setup)
```
