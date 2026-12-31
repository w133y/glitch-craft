# Glitch Craft

A layer-based editor for dithering, glitch, generative and particle effects on photos and video. Rust, GPU-accelerated, for Windows, Linux and macOS.

![Knight with effects](https://i.imgur.com/9qM7Tl0.png)

## Features

- **183 effects in six sections.** Dithering (error diffusion, ordered, line dithering, patterns and dots, halftone), glitch and distortion, graphic (polygon mosaics, text and ASCII, print, geometry), photo and materials (film, glass, water and fire, science), generative (patterns, growth, dirt and wear), and animated effects (particles, rain, tape tracking, camera moves).
- **Layers like in a photo editor.** Effect, adjustment, image, text, path and group layers, with blend modes, opacity, masks, clipping, locking and in-place renaming. An effect can act on everything below it or on one picture only.
- **Any number in the settings.** A slider covers the usual values; the number next to it takes any value you type, below zero and with fractions, far past the ends of the slider. Hover over the number to see its limits: they are tighter where a larger value would take minutes or run out of memory.
- **Layer styles.** Drop shadow, glows, stroke, overlays, bevel and emboss, glitch shift. They work on particle effects too.
- **Selections and masks.** Rectangle, ellipse, lasso, pen and magic wand (it can sample the processed result), with new, add, subtract and intersect modes and a Select menu (layer pixels, expand, contract, feather). Delete clears the selected area, Ctrl+J copies it to a new layer. A pixel eraser for pictures, a mask brush for the rest. Ctrl+Z takes back the last pen point and any change of the selection.
- **Painting.** A brush (size, hardness, scatter, opacity) and a square pencil that can paint the big pixels of a dithered picture or effect on its own grid (the one last selected in Layers). Dodge and burn brushes, and Liquify that pushes, twirls, puckers and bloats the picture. Alt with the right mouse button changes the brush size and hardness. Shapes, paint bucket, eyedropper and colour layers. Flip and rotate layers from the right-click menu.
- **Text.** System fonts, spacing, gradient fill, and warps (arc, circle, wave, perspective).
- **Adjustments and lenses.** Curves, levels-style tone controls, hue and saturation, plus vignette, spot light, tilt-shift and colour gradient with handles on the canvas.
- **Palettes.** About 80 built-in palettes, shown with their colours in the list, and a palette editor with an eyedropper, colours from an image, and import and export (`.gpl`, `.hex`, `.json`).
- **Library.** Live thumbnails of every effect, 36 presets and 10 layer styles on your own image. Click to try one on, double-click to apply.
- **Your own resources.** A `resources` folder next to the program (or in the settings folder when the program's folder is read-only) holds your presets (`.gcpreset`), effects with your settings (`.gceffect`, plain JSON) and SVG shapes for the cell effects. The **Formula** effect runs a few lines of your own code for every pixel, with four sliders, and a `.gceffect` can carry such a formula. Import them from the Library or drop them on the window; its `README.txt` explains the formats.
- **Animation and video.** Keyframes with curves on effect and layer settings, seamless loops, and video with a timeline and trim. Export to MP4, WebM, GIF or PNG frames, with frame rate, ping-pong and GIF colour settings.
- **Export.** PNG, JPEG, WebP, BMP, TIFF and GIF at any size. You can pick the frame of a video or animation. ASCII layers can also be exported as `.txt` or coloured `.html`.
- **Layers for other programs.** Photoshop (`.psd`) and OpenRaster (`.ora`) files open with their layers. The layers can be exported as OpenRaster for Krita, GIMP, MyPaint and other editors: pictures, text and shapes stay separate layers, and effects are saved as finished pictures.
- **Your own setup.** Any panel can be hidden with a right click, pinned over the canvas or docked at an edge, and Tab leaves only the canvas. Tools can be moved and grouped on the tools panel. Settings cover the interface size, the canvas and transparency look, the mouse wheel, undo depth, autosave, GPU, preview size and render threads, and defaults for files, exports and new documents.
- **Editing basics.** Undo history, crop with straighten, free transform, alignment and snapping, canvas and image size, composition guides and rulers, a command palette (Ctrl+K, ⌘K on a Mac), and English or Ukrainian UI.
- **AI control (MCP).** `glitch-craft-mcp` lets Claude Desktop, Claude Code and other MCP clients drive the running app or process images headlessly.

## Download

Get Glitch Craft on **[itch.io](https://w1z4r-d.itch.io/glitch-craft)** — free, with an optional donation. [GitHub Releases](../../releases) hold the source code of every version.

On itch.io the [itch app](https://itch.io/app) installs and updates it for you; the channels are `windows`, `windows-avx2`, `linux`, `linux-appimage`, `linux-deb`, `linux-rpm` and `mac`.

| System | Package |
|---|---|
| Windows 10/11 | `windows-x64.zip` (any PC) or `windows-x64-avx2.zip` (faster, CPUs from 2013 on). Unzip and run `glitch-craft.exe`. |
| Debian, Ubuntu, Mint, Pop!_OS | `.deb`: `sudo apt install ./glitch-craft_*.deb` |
| Fedora, openSUSE | `.rpm`: `sudo dnf install ./glitch-craft-*.rpm` |
| Any Linux | `.AppImage`: make it executable and run it |
| Arch, Manjaro | build with `makepkg -si` from [`packaging/arch`](packaging/arch/PKGBUILD) |
| Flatpak | manifest in [`packaging/flatpak`](packaging/flatpak/io.github.w133y.GlitchCraft.yml) |
| macOS 11+ (Apple Silicon and Intel) | `Glitch Craft.app`: move it to Applications |

For photos nothing else is needed. **FFmpeg** is required only to open and export video and to export animations: on Windows run `winget install Gyan.FFmpeg` (or put `ffmpeg.exe` and `ffprobe.exe` next to the app, in `ffmpeg\bin`, or on `PATH`), on macOS `brew install ffmpeg`, on Linux install the `ffmpeg` package. **Help → About** shows whether it was found.

The macOS build is not notarized yet. On the first start macOS 11–14 says the developer cannot be verified: right-click the app and choose **Open**. On macOS 15 and later, press **Done**, then open **System Settings → Privacy & Security** and click **Open Anyway** at the bottom.

On Linux the app needs a Vulkan or OpenGL driver (any current Mesa or vendor driver) and uses the desktop portal for file dialogs.

## Support the project

Glitch Craft is free and stays free. If it is useful to you, you can leave a donation on [itch.io](https://w1z4r-d.itch.io/glitch-craft) or buy me a coffee on [Ko-fi](https://ko-fi.com/w1z4rdd). Bug reports and ideas are welcome in [Issues](../../issues).

## Build from source

Requires a recent stable Rust toolchain.

```sh
cargo run --release -p gc-app     # run the app
cargo test --workspace            # tests
```

| Package | How |
|---|---|
| Windows AVX2 build | `.\build-avx2.ps1` → `target\avx2\release` |
| Linux install | `cargo build --release --locked -p gc-app -p gc-mcp`, then `sudo packaging/linux/install.sh` (or `PREFIX=~/.local packaging/linux/install.sh`) |
| `.deb` / `.rpm` | `cargo deb -p gc-app --no-build` / `cargo generate-rpm -p crates/gc-app` after the release build |
| AppImage | `packaging/linux/build-appimage.sh` (needs `appimagetool`) |
| macOS `.app` and `.dmg` | `packaging/macos/build-app.sh` on a Mac |

Pushing a `v*` tag builds every package on GitHub Actions, pushes them to itch.io and makes a draft release with the source code.

| Crate | Role |
|---|---|
| `gc-core` | Document model, layers, history, project format (`.gcraft`) |
| `gc-algos` | Effects, adjustments, blending, layer styles, text |
| `gc-gpu` | wgpu compute kernels for the heavy parts |
| `gc-palette` | Built-in palettes and palette import/export |
| `gc-video` | FFmpeg-based video reading, encoding and frame cache |
| `gc-mcp` | MCP server and AI tool engine |
| `gc-app` | The egui application |

## Code signing policy

Windows releases are to be signed with free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Committers and reviewers: [w133y](https://github.com/w133y)
- Approvers: [w133y](https://github.com/w133y)

Only files built by this repository's [release workflow](.github/workflows/release.yml) from its own source code are signed, and every signing request is approved by hand.

## Privacy

Glitch Craft does not send any information to other networked systems unless the user asks it to. The only network connection it opens is a local one (on 127.0.0.1) between the app and its own MCP server, `glitch-craft-mcp`, when an AI client on the same computer is connected to it.

## License

Glitch Craft is free software: you can redistribute it and modify it under the terms of the [GNU General Public License](LICENSE), version 3 or (at your option) any later version. It comes with no warranty.

The open-source crates it is built with keep their own licenses, listed in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) (regenerate it with `python scripts/third_party_licenses.py`).

Copyright © 2026 w133y.
