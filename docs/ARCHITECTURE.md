# Lumacut — Architecture

Lumacut is a native, lightweight, CapCut-style video editor for Windows written in Rust.
It targets low-end PCs (reference machine: Intel i5-2400 + Intel HD Graphics 2000, no Vulkan/DX12).

## Design goals

| Goal | Decision |
|---|---|
| Native, not browser-based | `eframe`/`egui` immediate-mode UI, **OpenGL (glow) backend** — runs on GL 3.x iGPUs where wgpu (DX12/Vulkan) won't. |
| Runs on low-end hardware | Low-res preview (270p–720p), frame-dropping playback driven by the audio clock, optional proxies, keyframe-only thumbnails, optional hardware decode. |
| Every codec, easy build | FFmpeg is used as **child processes** (`ffmpeg`/`ffprobe`), streaming raw RGBA / f32 PCM through pipes. No native linking, no bindgen, no DLL hell. |
| WYSIWYG export | **One compositor** (`lumacut-core::render`) renders both the preview (small) and the export (full size). Transitions, keyframes, masks, blend modes and text look identical in both. |

## Crates

```
crates/
  lumacut-core   Pure Rust, no I/O besides font files.
                 model.rs      Project / Track / Clip / keyframes (serde, saved as .lcp JSON)
                 edit.rs       Timeline operations: add, move, trim, split, ripple, freeze, snapping
                 history.rs    Snapshot undo/redo
                 anim.rs       Easing, in/out/loop animations, transition modifiers + warps
                 keys.rs       Keyframes on any property (AnimProp): transform keys live in
                               Clip::transform, the rest in Clip::key_tracks; cubic-bezier curves,
                               move/split/bake helpers; Clip::resolved(t) feeds the compositor
                 plan.rs       "What is visible/audible at time t" → layers
                 color.rs      Color grading LUTs, filter presets, chroma key
                 lut.rs        3D LUTs: 12 generated looks, .cube import, trilinear lookup
                 effects.rs    Effect catalogue + glitch/retro/stylize/light/motion effects
                 fx_extra.rs   Colour, shadow & glow, distort, weather effects; transition warps
                               (perspective turn, ripple, stretch, film burn)
                 elements.rs   Procedural animated elements (charts, lower thirds, markers,
                               backgrounds) drawn with an anti-aliased SDF rasterizer
                 sfx.rs        Synthesized sound effects (oscillators, filtered noise) → WAV
                 presets.rs    Text style templates
                 text.rs       Text rasterizer (ab_glyph) with outline, shadow, background, typewriter
                 render.rs     Multi-threaded (rayon) CPU compositor
  lumacut-media  FFmpeg integration.
                 ffmpeg.rs     Locating binaries, hidden-console process spawning, capability detection
                 probe.rs      ffprobe → MediaInfo (handles rotated phone video)
                 video.rs      Streaming frame reader with prefetch thread + frame provider/cache
                 audio.rs      Streaming PCM reader + timeline mixer (shared by playback and export)
                 assets.rs     Filmstrip thumbnails, waveform peaks, proxy generation
                 export.rs     Export job: mix audio → WAV, composite frames → ffmpeg encoder stdin
  lumacut-mcp    MCP server (stdio, protocol 2024-11-05 … 2026-07-28) exposing editing tools,
                 plus `setup` to register it with Claude Desktop / Claude Code / Antigravity.
  lumacut-app    The editor UI.
                 playback.rs   Preview render thread (frame-dropping, audio-clock synced)
                 audio_out.rs  cpal output stream + audio fill thread; audio clock
                 ui/*          Library, preview, timeline, inspector, export dialog
```

## Time model

* All times are `f64` seconds on the timeline. Edits snap to project frame boundaries.
* A media clip maps timeline time → source time: `src = in_point + (t - start) * speed`.
* A transition lives on the *incoming* clip B (`transition_in`). It occupies `[B.start - d, B.start]`;
  B is pre-rolled into that window (using source handles, freezing the first frame when there are none)
  and blended over A by a per-kind modifier (opacity, color dip, wipe/iris mask, slide/push offset, zoom).

## Rendering pipeline

```
Project ──plan(t)──► [VisualLayer]* ──► FrameSource (ffmpeg readers, image cache, proxies)
                                     └─► TextRenderer (cached bitmaps)
          ──► Compositor (rayon rows): chroma key → colour → 3D LUT → effects → warp
                                       → transform (bilinear) → mask → blend
              effect layers (Adjustment clips) process the canvas composited so far
          ──► RGBA canvas ──► preview texture  |  ffmpeg encoder stdin (export)
```

Video readers run `ffmpeg -ss <src> -i file -vf setpts,fps,scale,format=rgba -f rawvideo pipe:1`
in a prefetching thread. Each frame k corresponds exactly to timeline frame k, so sequential
playback never seeks; a seek far away (or backwards) restarts the reader.

Elements are rendered per frame at canvas size from their editable content (texts, values,
colours), so they stay sharp at any export resolution.

## Audio

Built-in sound effects are generated in code on first use and written to
`%LOCALAPPDATA%\Lumacut\sounds\*.wav`; they then behave like any imported audio file.

`AudioMixer` pulls stereo f32 PCM from one reader per audible clip (speed via `atempo`,
optional `afftdn` denoise), applies volume and fades, and sums. Playback feeds a ring buffer
consumed by a cpal stream; the number of samples played is the **master clock** for video.
Export mixes the whole timeline into a temporary WAV and muxes it with the encoded video.

## Export

Formats: MP4 (H.264 / H.265), WebM (VP9), MOV (ProRes-free H.264), GIF, MP3/WAV audio-only.
Encoders: libx264/libx265 (CPU), or hardware `h264_qsv` / `h264_amf` / `h264_nvenc` / `h264_mf`
(detected at runtime by a 1-frame test encode). Compositing and encoding are pipelined via a
writer thread so the CPU work overlaps.
