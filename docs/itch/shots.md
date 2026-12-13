# Screenshots and GIFs for the itch.io page

itch.io shows screenshots at 315 px wide in the sidebar and opens them full size; 1280×800 (16:10) works well.
Recommended order: 1 app screenshot first, then the effect stills, then the GIFs.

## Made (in `media/`)

Rendered by `cargo run --release -p gc-mcp --example itch_shots -- docs/itch/media`: through the MCP tools in headless mode, on the app's own generated sample pictures (Spheres, Sunset, Ribbons). That means there are no third-party image rights to worry about. Every preset and effect uses its default settings.

| File | Picture | What is applied |
|---|---|---|
| `01-classic-1bit.png` | Spheres | preset **Classic 1-bit** (error-diffusion dithering to black and white) |
| `02-newsprint.png` | Sunset | preset **Newsprint** (halftone dots, paper tone) |
| `03-pixel-sort.png` | Sunset | effect **Pixel Sort**, defaults |
| `04-two-ink-riso.png` | Spheres | preset **Two-ink riso** (two-colour risograph print) |
| `05-low-poly.png` | Ribbons | preset **Low-poly mosaic** (polygon mosaic) |
| `06-ascii-print.png` | Spheres | preset **ASCII printout** (characters on paper) |
| `07-vhs.png` | Ribbons | preset **VHS** (tape tracking, colour bleed) |
| `08-data-glitch.png` | Spheres | preset **Data glitch** (corruption, shifted blocks) |

## Still to make by hand

| # | What | How |
|---|---|---|
| A | **The editor itself** (the most important shot) | A photo of your own, 3–4 layers (e.g. Atkinson + Halftone with a mask + text), the Layers panel and the Library open. Window 1440×900, 100% UI scale. Take it in English. |
| B | **Library** | Press A on a photo: the grid of live effect thumbnails. |
| C | GIF: **Digital rain** | effect Digital Rain on a dark photo, defaults; File → Export, GIF, 3 s, 640 px wide. |
| D | GIF: **VHS tracking** | effect VHS Tracking, defaults; GIF, 3 s loop. |
| E | GIF: **Trying effects on** | Screen recording (e.g. ScreenToGif): clicking through 4–5 thumbnails in the Library, 6–8 s, ≤ 3 MB. |
| F | **Cover image** (630×500) | The new icon plus the "Glitch Craft" title on one of the stills above. |

Photos that are not yours need a licence that allows use on a store page (Unsplash/Pexels licences do; credit the author anyway). Keep them out of this repository, which is GPL.
