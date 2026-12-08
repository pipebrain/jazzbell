<p align="center">
  <img src="assets/brand/logo.svg" alt="JazzBell logo" width="168" height="168">
</p>

<h1 align="center">JazzBell</h1>

<p align="center">
  <strong>Clean-room Rust + WebGPU + WebAssembly engine for playing your own copy of 1992 <em>JezzBall</em> on any device—with bug fixes, modern physics modes, and shader effects.</strong>
</p>

---

## Highlights

- **Bring-Your-Own-Executable (`BYOE`) Architecture** — Zero copyrighted assets in this repository. Drop your original 16-bit Win16 `JEZZBALL.EXE`, `WEP4UTIL.DLL`, or `.WAV` files directly into the web app; `jazzbell-extract` parses the 16-bit `NE` resource table (`RT_BITMAP` DIBs, cursors, icons, and RIFF `WAVE` sounds) in WebAssembly and caches them locally in IndexedDB.
- **WebGPU First + Automatic WebGL2 Fallback** — Built on `wgpu` (`wasm32-unknown-unknown`) with automatic two-stage fallback from WebGPU to WebGL2 so desktop, iOS/iPadOS, and Android browsers all render at 60–120 Hz.
- **Pluggable Physics & Engine Bug Fixes** — Toggle between authentic **Classic 1992** `28×20` constant-speed diagonal motion (with optional patches for the simultaneous X+Y corner-skimming glitch and atom-to-atom collisions) and **Modern Arcade** continuous vector momentum physics.
- **Desktop & Mobile Touch Controls** — Left-click fire + right-click / `Space` orientation toggle on desktop; drag-to-aim full-span laser reticle + axis-flick + release-to-fire on touchscreens, packaged as an installable Progressive Web App (PWA).

## Workspace Crates

| Crate | Purpose |
| :--- | :--- |
| `crates/jazzbell-extract` | Pure-Rust Win16 New Executable (`NE`), Win32 `PE`, and `RIFF WAVE` parser & 1/4/8/24/32-bpp DIB-to-RGBA8 decoder. |
| `crates/jazzbell-sim` | Deterministic containment chamber simulation, independent dual splitter rays, connected-component flood fill (`≥ 75%` clear rule), and pluggable physics modes. |
| `crates/jazzbell-wasm` | `wasm-bindgen` + `wgpu` instanced WGSL renderer and browser bridge. |
| `crates/jazzbell-icons` | Deterministic `resvg` brand pipeline generating `favicon.svg`, multi-resolution `favicon.ico`, `apple-touch-icon.png` (`180×180`), and standard + maskable Android/PWA icons (`192×192`, `512×512`) from `assets/brand/*.svg`. |

## Quick Start

### 1. Run Native Unit Tests & Regenerate Icons

```sh
cargo test --workspace
cargo run -p jazzbell-icons
```

### 2. Build WebAssembly Bundle & Serve Locally

```sh
wasm-pack build crates/jazzbell-wasm --target web --out-dir ../../web/pkg
python3 -m http.server 8080 --directory web
```

Then open `http://localhost:8080` in any WebGPU- or WebGL2-capable browser.

## Legal Disclaimer

**JazzBell** is an independent, clean-room open-source engine and is neither affiliated with nor endorsed by Microsoft Corporation. No original *JezzBall* code, binaries, bitmaps, or audio files are distributed in this repository.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
