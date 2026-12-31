# itch.io page: Glitch Craft

Text for the project's edit page on itch.io. Paste the parts under each heading into the field of the same name.

## Title

Glitch Craft

## Short description or tagline

Dither, glitch and generate: a layer-based effects editor for photos and video.

## Classification

- **Kind of project:** Downloadable
- **Classification:** Tools
- **Genre (category):** Other. Tools have no genres; if a field asks for one, use "Other".
- **Release status:** Released
- **Pricing:** $0 or donate, with a suggested amount of your choice

## Tags (10)

dithering, glitch, glitch-art, pixel-art, image-editing, generative, halftone, ascii, retro, video

## Links (sidebar / "More information")

- Source code: https://github.com/w133y/glitch-craft
- Ko-fi: https://ko-fi.com/w1z4rdd

## Description

**Glitch Craft** turns photos and video into dithered, glitched, printed and generative art, right on your computer. Stack effects as layers, tweak every setting live, and export stills, GIFs or video.

It is free and open source. If it is useful to you, a donation keeps it going.

### 183 effects in six sections

- **Dithering:** error diffusion (Floyd–Steinberg, Atkinson, Stucki and more), ordered and blue-noise dithering, line dithering, patterns and dots, halftone.
- **Glitch and distortion:** data corruption, pixel sorting, broken LCD, tape tracking.
- **Graphic:** polygon mosaics, ASCII and text, risograph and other print looks, editorial grids and geometry.
- **Photo and materials:** film grain and light leaks, glass, water, fire, crystals and metals.
- **Generative:** Truchet and Penrose tiles, Turing patterns, growth, dirt and wear.
- **Animated:** digital rain, snow, confetti, embers, VHS tracking, camera moves. Every animation loops seamlessly.
- **Your own:** the Formula effect runs a few lines of your code for every pixel, with four sliders. Share formulas as `.gceffect` files.

### A real editor around them

- Layers with blend modes, opacity, masks, clipping and groups.
- Layer styles: drop shadow, glow, stroke, bevel, glitch shift.
- Selections (rectangle, ellipse, lasso, pen, magic wand), text with warps, curves, hue and saturation.
- About 80 palettes and a palette editor: pick colours from an image, import and export `.gpl`, `.hex` and `.json`.
- A library with live previews of every effect and preset on your own image.
- A pencil and a brush that paint the big pixels of a dithered picture on its own grid, shapes, paint bucket and eyedropper.
- Dodge and burn brushes, and Liquify: push, twirl, pucker, bloat, restore.
- Any number in the effect settings: type values below zero, with fractions or far past the ends of the slider.
- Photoshop (`.psd`) and OpenRaster (`.ora`) files open with their layers; layers export as OpenRaster.
- Keyframes, plus video with a timeline and trim.
- Export to PNG, JPEG, WebP, TIFF, GIF, MP4 or WebM, at any size.
- Panels you can hide, pin over the canvas or dock at an edge, tools you can move and group, and settings for the interface, canvas, performance and file defaults.
- English and Ukrainian interface.

### Works with AI assistants

The download includes `glitch-craft-mcp`, an MCP server. Claude and other MCP clients can use it to drive the running app, or to process images without opening it.

### System requirements

- **Windows:** 64-bit Windows 10 or 11. `windows` runs on any x86-64 PC; `windows-avx2` is faster on CPUs from 2013 on (Intel Haswell, AMD Excavator / Zen or newer).
- **Linux:** x86-64 with glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 and later) and a Vulkan or OpenGL driver (any current Mesa or vendor driver). File dialogs use the desktop portal.
- **macOS:** 11 Big Sur or newer, Apple Silicon or Intel (one universal app).
- A GPU helps with the heavy effects. Without one, everything still runs on the CPU, only slower.

### Install

- **With the itch app:** press Install, then Launch.
- **Windows:** unzip anywhere and run `glitch-craft.exe`. The programs are not signed yet, so SmartScreen may warn about an unknown publisher. Click **More info → Run anyway**.
- **Linux:** `linux` is a folder with the programs; run `glitch-craft`. `linux-appimage` is a single file: make it executable (`chmod +x GlitchCraft.AppImage`) and run it. `linux-deb` and `linux-rpm` are the `.deb` and `.rpm` packages: `sudo apt install ./glitch-craft_*.deb` or `sudo dnf install ./glitch-craft-*.rpm`.
- **macOS:** move `Glitch Craft.app` to Applications. The app is not notarized by Apple yet, so the first start needs one extra step:
  - **macOS 11–14:** right-click the app → **Open** → **Open**.
  - **macOS 15 and later:** when macOS says it cannot verify the app, press **Done**. Then open **System Settings → Privacy & Security** and click **Open Anyway** at the bottom.

### Video needs FFmpeg

Photos need nothing else. To open or export **video and animations**, install FFmpeg once:

- **Windows:** in a terminal, `winget install Gyan.FFmpeg`. Or put `ffmpeg.exe` and `ffprobe.exe` next to `glitch-craft.exe`, or on PATH.
- **macOS:** `brew install ffmpeg`
- **Linux:** your distribution's `ffmpeg` package, for example `sudo apt install ffmpeg`

**Help → About** shows whether FFmpeg was found.

### Privacy

Glitch Craft works offline. It makes no update checks and collects no telemetry. Its only network connection stays inside your computer (127.0.0.1): between the app and its own MCP server, and only while an AI client is connected. Links in **Help → About** open in your browser only when you click them.

### License

Glitch Craft is free software under the [GNU General Public License](https://www.gnu.org/licenses/gpl-3.0.html), version 3 or later. The full source code is at https://github.com/w133y/glitch-craft. Every download includes the license text and the licenses of the libraries it uses (`THIRD-PARTY-LICENSES.txt`).
