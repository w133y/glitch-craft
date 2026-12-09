# Glitch Craft

A layer-based editor for dithering, glitch, ASCII and particle effects on photos and video. Windows, Rust, GPU-accelerated.

![Knight with effects](https://i.imgur.com/9qM7Tl0.png)

## Features

- **~170 effects.** Error diffusion and ordered dithering, halftone, polygon mosaics, glitch, text and ASCII, film, print, glass, water and fire, materials, generative patterns, and animated effects (particles, rain, VHS, camera moves).
- **Layers like in a photo editor.** Effect, adjustment, image, text, path and group layers, with blend modes, opacity, masks, clipping, locking and in-place renaming.
- **Layer styles.** Drop shadow, glows, stroke, overlays, bevel and emboss, glitch shift. They work on particle effects too.
- **Selections and masks.** Rectangle, ellipse, lasso, pen and magic wand (it can sample the processed result). Mask brush and eraser.
- **Text.** System fonts, spacing, gradient fill, and warps (arc, circle, wave, perspective).
- **Adjustments and lenses.** Curves, levels-style tone controls, hue and saturation, plus vignette, spot light, tilt-shift and colour gradient with handles on the canvas.
- **Palettes.** About 80 built-in palettes and a palette editor with an eyedropper, colours from an image, and import and export (`.gpl`, `.hex`, `.json`).
- **Library.** Live thumbnails of every effect, 38 presets and 10 layer styles on your own image. Click to try one on, double-click to apply.
- **Video and animation.** Open video with a timeline and trim, and animate photos as seamless loops. Export to MP4, WebM or GIF.
- **Export.** PNG, JPEG, WebP, BMP, TIFF and GIF at any size. You can pick the frame of a video or animation. ASCII layers can also be exported as `.txt` or coloured `.html`.
- **Editing basics.** Undo history, crop with straighten, free transform, canvas and image size, composition guides and rulers, a command palette (Ctrl+K), and English or Ukrainian UI.
- **AI control (MCP).** `glitch-craft-mcp.exe` lets Claude Desktop, Claude Code and other MCP clients drive the running app or process images headlessly.

## Download

Get the latest build from [Releases](../../releases). There is no installer: unzip and run `glitch-craft.exe`.

- `windows-x64`: any 64-bit Windows PC.
- `windows-x64-avx2`: faster, for CPUs with AVX2 (most CPUs from 2013 on).

For photos the exe is all you need. **FFmpeg** is required only to open and export video and to export animations. Put `ffmpeg.exe` and `ffprobe.exe` next to the app (or in `ffmpeg\bin`), or on `PATH`.

## Build from source

Requires a recent stable Rust toolchain.

```sh
cargo run --release -p gc-app     # run the app
cargo test --workspace            # tests
.\build-avx2.ps1                  # AVX2 build → target\avx2\release
```

| Crate | Role |
|---|---|
| `gc-core` | Document model, layers, history, project format (`.gcraft`) |
| `gc-algos` | Effects, adjustments, blending, layer styles, text |
| `gc-gpu` | wgpu compute kernels for the heavy parts |
| `gc-palette` | Built-in palettes and palette import/export |
| `gc-video` | FFmpeg-based video reading, encoding and frame cache |
| `gc-mcp` | MCP server and AI tool engine |
| `gc-app` | The egui application |

## License

[MIT](LICENSE)
