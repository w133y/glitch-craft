## Додаток A. Алгоритми та контроли

Колонка прапорців: підтримка палітри / глибини кольору / DPI scale / luminance threshold.
Halftone (CMYK) — окрема категорія: screen angle C/M/Y/K, cell size, dot gain, black mix,
radius compensation, phase offsets (антимуар), blue noise, ordered cycling (кольори по черзі),
режими кольору: CMYK / Grayscale / RGB-канали.

### basic (2)

| id | Назва | Параметри (min–max, default) | Палітра/Depth/DPI/Lum |
|---|---|---|---|
| color-separation | Color Separation | — | ✓✓·· |
| none | Original | — | ··✓· |

### error-diffusion (15)

| id | Назва | Параметри (min–max, default) | Палітра/Depth/DPI/Lum |
|---|---|---|---|
| artifact-modulation | Artifact Modulation | serpentine: bool=False; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| atkinson | Atkinson | serpentine: bool=False; errorReduction: 0.5–2 (step 0.1) =1 | ✓✓✓✓ |
| burkes | Burkes | serpentine: bool=True; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| cracked-diffuse | Cracked Diffuse | cracked: 0–100 (step 1) =100 | ✓✓✓✓ |
| floyd-steinberg | Floyd-Steinberg | serpentine: bool=False | ✓✓✓✓ |
| fractal-diffuse | Fractal Diffuse | strength: 0–100 (step 1) =75 | ✓✓✓✓ |
| gaussian | Gaussian | distributionSpread: 1–20 (step 1) =1; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| jarvis-judice-ninke | Jarvis-Judice-Ninke | serpentine: bool=True; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| ostromukhov | Ostromukhov | serpentine: bool=True; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| sierra-lite | Sierra Lite | serpentine: bool=True; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| sierra | Sierra | serpentine: bool=True; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| stevenson-arce | Stevenson-Arce | serpentine: bool=True; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| stucki | Stucki | serpentine: bool=True; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| two-row-sierra | Two-Row Sierra | serpentine: bool=True; errorStrength: 0–200 (step 5) =100 | ✓✓✓✓ |
| vortex-diffusion | Vortex Diffusion | twistStrength: -100–100 (step 5) =0; spiralFrequency: 1–10 (step 1) =5 | ✓✓✓✓ |

### ordered (5)

| id | Назва | Параметри (min–max, default) | Палітра/Depth/DPI/Lum |
|---|---|---|---|
| bayer-matrix | Bayer Matrix | matrixSize: dropdown ['2x2', '4x4', '8x8', '16x16'] =4x4 | ✓✓✓✓ |
| bayer-void | Bayer-Void | warpIntensity: 1–200 (step 1) =10 | ✓✓✓✓ |
| bit-tone | Bit Tone | dotSize: 1–20 (step 1) =1 | ✓✓✓✓ |
| mosaic | Mosaic | blockSize: 1–50 (step 1) =10 | ✓✓✓✓ |
| random-ordered | Random Ordered | — | ✓✓✓✓ |

### patterned (13)

| id | Назва | Параметри (min–max, default) | Палітра/Depth/DPI/Lum |
|---|---|---|---|
| block-tone | Block Tone | dotSize: 4–30 (step 1) =4 | ✓✓✓✓ |
| camo | Camo | density: 3–100 (step 1) =30 | ✓✓✓✓ |
| checkers | Checkers | checkersSize: dropdown ['small', 'medium', 'large'] =medium | ✓✓✓✓ |
| circle-grid | Circle Grid | — | ✓✓✓· |
| crosshatch | Crosshatch | lineSpacing: 1–20 (step 1) =1 | ✓✓✓✓ |
| diamond-grid | Diamond Grid | — | ✓✓✓· |
| diamond | Diamond | period: 1–20 (step 1) =8 | ✓✓✓✓ |
| gridlock-traffic | Gridlock/Traffic | — | ✓✓✓✓ |
| heart-grid | Heart Grid | — | ✓✓✓· |
| pop-tone | Pop Tone | density: 0–100 (step 1) =20; variation: 0–90 (step 1) =45 | ✓✓✓· |
| print-pattern | Print Pattern | dotScale: 3–20 (step 1) =8 | ✓✓✓✓ |
| square-mosaic | Square Mosaic | — | ✓✓✓· |
| stippling | Stippling | dotDensity: 1–20 (step 1) =1 | ✓✓✓✓ |

### polygon (4)

| id | Назва | Параметри (min–max, default) | Палітра/Depth/DPI/Lum |
|---|---|---|---|
| hexa-poly | Hexa-Poly | — | ✓✓✓· |
| low-poly | Low-Poly | triangleType: dropdown ['isosceles', 'pyramid', 'sawtooth', 'half-equilateral', 'golden-triangle', 'arrowhead'] =isosceles | ✓✓✓· |
| penta-poly | Penta-Poly | vertical: bool=False | ✓✓✓· |
| tri-poly | Tri-Poly | — | ✓✓✓· |

### glitch-effects (17)

| id | Назва | Параметри (min–max, default) | Палітра/Depth/DPI/Lum |
|---|---|---|---|
| artifact-modulation-glitch | Artifact Modulation (Glitch) | lineScale: 1–10 (step 1) =5 | ✓✓✓✓ |
| atkinson-line-modulation | Atkinson Line Modulation | modulationStrength: 1–10 (step 1) =5; horizontalBias: 1–10 (step 1) =5 | ✓✓✓· |
| atkinson-vhs | Atkinson-VHS | lineCount: 1–20 (step 1) =1 | ✓✓✓✓ |
| contrast-aware-x | Contrast Aware X | lineScale: 1–20 (step 1) =1 | ✓✓✓✓ |
| contrast-aware-y | Contrast Aware Y | lineScale: 1–20 (step 1) =1 | ✓✓✓✓ |
| glitch | Glitch | glitchIntensity: 1–20 (step 1) =1 | ✓✓✓✓ |
| modulated-diffuse-x | Modulated Diffuse X | lineScale: 1–20 (step 1) =1 | ✓✓✓✓ |
| modulated-diffuse-y | Modulated Diffuse Y | lineScale: 1–20 (step 1) =1 | ✓✓✓✓ |
| ordered-modulation | Ordered Modulation | lineScale: 1–20 (step 1) =5 | ✓✓✓· |
| smooth-diffuse | Smooth Diffuse | lineScale: 1–10 (step 1) =5; smoothness: 1–10 (step 1) =5 | ✓✓✓✓ |
| stucki-diffusion-lines | Stucki Diffusion Lines | lineEmphasis: 1–10 (step 1) =5 | ✓✓✓✓ |
| uniform-modulation-x | Uniform Modulation X | lineScale: 1–20 (step 1) =1; smoothingFactor: bool=False; bleedFraction: 0–100 (step 1) =0 | ✓✓✓✓ |
| uniform-modulation-y | Uniform Modulation Y | lineScale: 1–20 (step 1) =1; smoothingFactor: bool=False; bleedFraction: 0–100 (step 1) =0 | ✓✓✓✓ |
| wave-modulation-x | Wave Modulation X | frequency: 1–30 (step 1) =5; amplitude: 0–100 (step 1) =50 | ✓✓✓✓ |
| wave-modulation-y | Wave Modulation Y | frequency: 1–30 (step 1) =5; amplitude: 0–100 (step 1) =50 | ✓✓✓✓ |
| waveform-alt | Waveform Alt | modulationBlend: 1–20 (step 1) =1 | ✓✓✓✓ |
| waveform | Waveform | waveDensity: 1–20 (step 1) =1 | ✓✓✓✓ |

### special-effects (17)

| id | Назва | Параметри (min–max, default) | Палітра/Depth/DPI/Lum |
|---|---|---|---|
| beehive | Beehive | cellSize: 2–40 (step 1) =8 | ✓✓✓✓ |
| diagonal | Diagonal | edgeSensitivity: 1–20 (step 1) =1 | ✓✓✓✓ |
| displace-contour | Displace Contour | contourThreshold: 0–100 (step 5) =50; lineMode: 1–3 (step 1) =1; smoothing: 0–5 (step 1) =0; lineSpacing: 1–5 (step 1) =1 | ✓✓✓✓ |
| dotted-lines | Dotted Lines | lineDensity: 1–30 (step 1) =10; dotting: 0–100 (step 1) =40; lineAngle: dial [] =45 | ✓✓✓✓ |
| noise | Noise | — | ✓✓✓✓ |
| orb-diffuse-x | Orb Diffuse X | lineScale: 1–20 (step 1) =1; orbCount: 1–50 (step 1) =8; orbSize: 10–400 (step 10) =80; orbIntensity: 0–100 (step 5) =60; orbRandom: 0–100 (step 1) =0; orbOffset: -100–100 (step 1) =0; orbVertical: bool=False | ✓✓✓✓ |
| orb-diffuse-y | Orb Diffuse Y | lineScale: 1–20 (step 1) =1; orbCount: 1–50 (step 1) =8; orbSize: 10–400 (step 10) =80; orbIntensity: 0–100 (step 5) =60; orbRandom: 0–100 (step 1) =0; orbOffset: -100–100 (step 1) =0; orbVertical: bool=False | ✓✓✓✓ |
| orb-diffuse | Orb Diffuse | serpentine: bool=True; orbCount: 1–50 (step 1) =8; orbSize: 10–400 (step 10) =80; orbIntensity: 0–100 (step 5) =60; orbRandom: 0–100 (step 1) =0; orbOffset: -100–100 (step 1) =0; orbVertical: bool=False | ✓✓✓✓ |
| orb-matrix | Orb Matrix | matrixSize: dropdown ['2x2', '4x4', '8x8', '16x16'] =4x4; orbCount: 1–50 (step 1) =8; orbSize: 10–400 (step 10) =80; orbIntensity: 0–100 (step 5) =60; orbRandom: 0–100 (step 1) =0; orbOffset: -100–100 (step 1) =0; orbVertical: bool=False | ✓✓✓✓ |
| radial-burst | Radial Burst | divisor: 1–20 (step 1) =5 | ✓✓✓✓ |
| radial-peaks | Radial Peaks | peakThreshold: 0–50 (step 1) =50; minPeakDistance: 10–400 (step 10) =60; maxPeaks: 1–50 (step 1) =20; divisor: 1–20 (step 1) =5; interference: bool=False | ✓✓✓✓ |
| sine-distort | Sine Distort | freqA: 1–30 (step 1) =8; freqB: 1–30 (step 1) =12; angle: dial [] =45 | ✓✓✓· |
| sine-wave-modulation | Sine Wave Modulation | waveFrequency: 1–20 (step 1) =5; waveThreshold: 1–30 (step 1) =10 | ✓✓✓· |
| thresholder | Thresholder | modulationFrequency: 1–20 (step 1) =1 | ✓✓✓✓ |
| topography | Topography | warpIntensity: 1–20 (step 1) =1 | ✓✓✓✓ |
| vortex | Vortex | swirl: 1–20 (step 1) =5 | ✓✓✓✓ |
| wave | Wave | frequency: 1–20 (step 1) =5 | ✓✓✓✓ |