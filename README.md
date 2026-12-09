<p align="center">
  <img src="assets/brand/logo.svg" alt="JazzBell logo" width="168" height="168">
</p>

<h1 align="center">JazzBell <code>v0.0.10</code></h1>

<p align="center">
  <strong>Clean-room Rust + WebGPU + WebAssembly engine for playing classic 1992 <em>JezzBall</em> on any device—featuring freeware Classic pixel art, Modern WebGPU shaders &amp; physics, and Bring-Your-Own Original <code>JEZZBALL.EXE</code> mode.</strong>
</p>

<p align="center">
  <a href="https://pipebrain.github.io/jazzbell/"><strong>▶ Play Live on GitHub Pages (pipebrain.github.io/jazzbell)</strong></a>
</p>

---

## Three Playable Modes (`v0.0.2`)

| Mode | Graphics & Cabinet | Physics & Rules | Sound & Original Freeware Music |
| :--- | :--- | :--- | :--- |
| **Classic** *(Freeware)* | Clean-room 1992 VGA/Win3.1 nearest-neighbor pixel art: `#C0C0C0` 3D beveled silver walls, Bayer-dithered slate grid, Red/Blue dual construction bars & 8-frame pixel-art striped atoms. | Authentic 1992 `28×20` 45° constant-speed diagonal motion & independent dual splitter rays. | Clean-room 11,025 Hz 8-bit quantized retro PCM SFX + original ***Chamber '92*** OPL2 FM chiptune soundtrack. |
| **Modern** *(Remastered)* | Procedural 2.5D WebGPU/WGSL shaders + **2,048 zero-copy WebGPU `@compute` plasma particles**, crisp 90-degree zero-overlap sloped vector walls, ear-clipped polygon fills, ray-shaded 3D rotating spheres &amp; shockwave rings. | **Continuous Vector** *or* **`rapier2d` Rigid-Body Chaos**, with **2-Way**, **Quad-Cross (`✚`)**, **Grid-Free Smooth `45°` Slope (`╱` / `╲`)**, and **`360°` Free-Angle Vector Slicer (`Free ∠`)** using planar half-edge polygon extraction &amp; Shoelace area capture. | Spatial stereo-panned synth SFX (pitch-climbing capture chimes, sub-bass shatter, timeout klaxon) + original ***Neon Containment*** synthwave soundtrack. |
| **Original** *(BYOE)* | Decodes `RT_BITMAP` DIB sprites & tiles directly from your own `JEZZBALL.EXE` onto the GPU sprite atlas (cached locally in IndexedDB). | Authentic 1992 `28×20` chamber rules (with optional bug-fix overrides in Options). | Decodes embedded `RIFF WAVE` resources from your `JEZZBALL.EXE` / `.WAV` files via WebAudio `decodeAudioData` (with live Asset Inspector). |

## Play Now

- **Live Web App (Desktop, iOS/iPadOS & Android Offline PWA):** [https://pipebrain.github.io/jazzbell/](https://pipebrain.github.io/jazzbell/)
  - Full desktop favicon (`.svg` + multi-layer `.ico` + `16`/`32`/`48` PNGs), Safari pinned-tab mask, iOS/iPadOS opaque Apple Touch Icons (`120`/`152`/`167`/`180`), Android adaptive/maskable icons (`72`–`512`), and offline Service Worker (`sw.js`).
  - Any `JEZZBALL.EXE`, `WEP4UTIL.DLL`, or `.WAV` file you import is parsed 100% locally in WebAssembly and never uploaded anywhere.

## Workspace Crates

| Crate | Purpose |
| :--- | :--- |
| `crates/jazzbell-extract` | Pure-Rust Win16 New Executable (`NE`), Win32 `PE`, and `RIFF WAVE` parser & 1/4/8/24/32-bpp DIB-to-RGBA8 decoder. |
| `crates/jazzbell-sim` | Deterministic containment chamber simulation, independent Red/Blue dual splitter rays, countdown bonus timer, connected-component flood fill (`≥ 75%` clear rule), and pluggable physics backends. |
| `crates/jazzbell-wasm` | `wasm-bindgen` + `wgpu` renderer (two-stage WebGPU → WebGL2 fallback), clean-room `256×128` pixel-art sprite atlas (`atlas.rs`), and browser audio/asset bridge. |
| `crates/jazzbell-icons` | Deterministic `resvg` brand generator producing all 22 favicon, iOS/iPadOS, Android maskable, Windows tile, and `1200×630` OpenGraph assets from `assets/brand/*.svg`. |

## Local Development

```sh
cargo test --workspace
cargo run -p jazzbell-icons
wasm-pack build crates/jazzbell-wasm --target web --out-dir ../../web/pkg
python3 -m http.server 8080 --directory web
```

Then open `http://localhost:8080` in any WebGPU- or WebGL2-capable browser.

## Legal Disclaimer

**JazzBell** is an independent, clean-room open-source engine and is neither affiliated with nor endorsed by Microsoft Corporation. All bundled pixel-art approximations, procedural shaders, synthesized PCM buffers, and chiptune/synthwave musical compositions are original freeware works created for JazzBell. No original *JezzBall* code, binaries, bitmaps, or audio files are distributed in this repository.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
