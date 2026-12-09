import init, { JazzBellEngine } from "./pkg/jazzbell_wasm.js";
import { JazzBellAudio } from "./audio.js";

const DB_NAME = "jazzbell-assets-v1";
const STORE_NAME = "binaries";
const PRIMARY_KEY = "primary-exe";

function openAssetDb() {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1);
    req.onupgradeneeded = () => {
      req.result.createObjectStore(STORE_NAME);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function saveBinaryToDb(filename, bytes) {
  const db = await openAssetDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE_NAME, "readwrite");
    tx.objectStore(STORE_NAME).put({ filename, bytes }, PRIMARY_KEY);
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
  });
}

async function loadBinaryFromDb() {
  const db = await openAssetDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE_NAME, "readonly");
    const req = tx.objectStore(STORE_NAME).get(PRIMARY_KEY);
    req.onsuccess = () => resolve(req.result ?? null);
    req.onerror = () => reject(req.error);
  });
}

function registerPwaServiceWorker() {
  if ("serviceWorker" in navigator) {
    window.addEventListener("load", () => {
      navigator.serviceWorker.register("./sw.js").catch((err) => {
        console.warn("Service worker registration skipped:", err);
      });
    });
  }
}

async function boot() {
  registerPwaServiceWorker();

  const audio = new JazzBellAudio();
  const gpuBadge = document.getElementById("gpu-badge");
  const versionBadge = document.getElementById("version-badge");
  const canvas = document.getElementById("chamber-canvas");
  const orientLabel = document.getElementById("orient-label");
  const btnOrient = document.getElementById("btn-orient");
  const btnMute = document.getElementById("btn-mute");
  const muteLabel = document.getElementById("mute-label");
  const btnSettings = document.getElementById("btn-open-settings");
  const btnImportPrompt = document.getElementById("btn-import-prompt");
  const originalNotice = document.getElementById("original-notice");
  const dialog = document.getElementById("settings-dialog");
  const exeInput = document.getElementById("exe-input");
  const dropZone = document.getElementById("drop-zone");
  const assetStatus = document.getElementById("asset-status");
  const dialogReport = document.getElementById("dialog-asset-report");
  const assetGallery = document.getElementById("asset-gallery");
  const banner = document.getElementById("banner-overlay");
  const bannerTitle = document.getElementById("banner-title");
  const bannerSub = document.getElementById("banner-subtitle");
  const btnBanner = document.getElementById("btn-banner-action");
  const btnRestart = document.getElementById("btn-restart");

  const chkMusic = document.getElementById("chk-music");
  const rngSfx = document.getElementById("rng-sfx");
  const rngMusic = document.getElementById("rng-music");
  const chkCornerFix = document.getElementById("chk-corner-fix");
  const chkAtomCollide = document.getElementById("chk-atom-collide");

  const statLevel = document.getElementById("stat-level");
  const statLives = document.getElementById("stat-lives");
  const statCleared = document.getElementById("stat-cleared");
  const statTime = document.getElementById("stat-time");
  const statScore = document.getElementById("stat-score");

  try {
    await init();
  } catch (err) {
    gpuBadge.textContent = "Run wasm-pack build first";
    console.error("Failed to load Wasm package:", err);
    return;
  }

  let engine;
  try {
    engine = await JazzBellEngine.create(canvas);
    versionBadge.textContent = `v${engine.version()}`;
    gpuBadge.textContent = `${engine.backend_name()} Active`;
  } catch (err) {
    gpuBadge.textContent = "GPU Unavailable";
    console.error(err);
    return;
  }

  const unlockAudio = () => {
    audio.ensureContext();
  };
  window.addEventListener("pointerdown", unlockAudio, { once: true });
  window.addEventListener("keydown", unlockAudio, { once: true });

  const syncOrientLabel = () => {
    const isHoriz = engine.orientation_name() === "horizontal";
    orientLabel.textContent = isHoriz ? "Horizontal ↔" : "Vertical ↕";
  };
  syncOrientLabel();

  const updateModeStatusBanner = (mode) => {
    document.body.dataset.edition = mode;
    const needsOriginalPrompt = mode === "original" && !engine.has_original_assets();
    originalNotice.hidden = !needsOriginalPrompt;

    if (mode === "classic") {
      assetStatus.textContent =
        "Classic Mode — Freeware clean-room 1992 VGA pixel art, 11 kHz PCM & Chamber '92 FM chiptune.";
    } else if (mode === "modern") {
      assetStatus.textContent =
        "Modern Mode — WebGPU 3D shaders, shockwaves, bug fixes & Neon Containment synthwave.";
    } else if (engine.has_original_assets()) {
      assetStatus.textContent = `Original Mode — ${engine.asset_summary()}`;
    } else {
      assetStatus.textContent =
        "Original Mode — Awaiting JEZZBALL.EXE import (using clean-room fallback sprites).";
    }
  };

  const syncExtractedAssetsToBrowser = async () => {
    // 1. Decode extracted RIFF WAVE buffers into WebAudio for Original mode
    const waveCount = engine.extracted_wave_count();
    const entries = [];
    for (let i = 0; i < waveCount; i++) {
      entries.push({
        name: engine.extracted_wave_name(i),
        bytes: engine.extracted_wave_bytes(i),
      });
    }
    if (entries.length > 0) {
      await audio.loadOriginalWaves(entries);
    }

    // 2. Render live Asset Inspector thumbnails & WAV audition buttons in dialog
    assetGallery.innerHTML = "";
    const bmpCount = engine.extracted_bitmap_count();
    for (let i = 0; i < Math.min(bmpCount, 12); i++) {
      const w = engine.extracted_bitmap_width(i);
      const h = engine.extracted_bitmap_height(i);
      const rgba = engine.extracted_bitmap_rgba(i);
      if (w > 0 && h > 0 && rgba.length === w * h * 4) {
        const card = document.createElement("div");
        card.className = "asset-thumb";
        const thumb = document.createElement("canvas");
        thumb.width = w;
        thumb.height = h;
        const scale = Math.max(1, Math.min(2, Math.floor(36 / Math.max(w, h))));
        thumb.style.width = `${w * scale}px`;
        thumb.style.height = `${h * scale}px`;
        const ctx2d = thumb.getContext("2d");
        const imgData = new ImageData(new Uint8ClampedArray(rgba), w, h);
        ctx2d.putImageData(imgData, 0, 0);

        const label = document.createElement("span");
        label.textContent = engine.extracted_bitmap_meta(i);
        card.append(thumb, label);
        assetGallery.append(card);
      }
    }

    for (let i = 0; i < Math.min(waveCount, 12); i++) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "btn";
      btn.textContent = `▶ WAV ${engine.extracted_wave_name(i)}`;
      btn.addEventListener("click", () => audio.playExtractedWave(i));
      assetGallery.append(btn);
    }

    assetGallery.hidden = bmpCount === 0 && waveCount === 0;
  };

  // Restore cached JEZZBALL.EXE from IndexedDB if previously imported
  try {
    const cached = await loadBinaryFromDb();
    if (cached && cached.bytes) {
      const summary = engine.import_asset_bytes(cached.filename, new Uint8Array(cached.bytes));
      dialogReport.textContent = `Cached in IndexedDB: ${summary}`;
      await syncExtractedAssetsToBrowser();
    }
  } catch (err) {
    console.warn("IndexedDB asset restore skipped:", err);
  }

  const syncPhysicsControlsForMode = (mode) => {
    const physRadios = document.querySelectorAll('input[name="physics-mode"]');
    const targetVal = mode === "modern" ? "modern" : "classic";
    physRadios.forEach((r) => {
      r.checked = r.value === targetVal;
    });
    chkCornerFix.checked = mode === "modern";
    chkAtomCollide.checked = mode === "modern";
  };

  // Wire top-bar 3-way game edition switcher (Classic | Modern | Original)
  document.querySelectorAll('input[name="game-edition"]').forEach((radio) => {
    radio.addEventListener("change", () => {
      if (!radio.checked) return;
      unlockAudio();
      const mode = radio.value;
      engine.set_game_mode(mode);
      audio.setMode(mode);
      syncPhysicsControlsForMode(mode);
      updateModeStatusBanner(mode);
      banner.hidden = true;
    });
  });

  btnImportPrompt.addEventListener("click", () => {
    dialog.showModal();
  });

  const syncCanvasResolution = () => {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = canvas.getBoundingClientRect();
    const w = Math.max(1, Math.round(rect.width * dpr));
    const h = Math.max(1, Math.round(rect.height * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    engine.resize(w, h);
  };
  syncCanvasResolution();
  new ResizeObserver(syncCanvasResolution).observe(canvas);

  const normCoords = (clientX, clientY) => {
    const rect = canvas.getBoundingClientRect();
    return {
      nx: (clientX - rect.left) / Math.max(1, rect.width),
      ny: (clientY - rect.top) / Math.max(1, rect.height),
    };
  };

  let touchStart = null;
  canvas.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    engine.toggle_orientation();
    syncOrientLabel();
  });

  canvas.addEventListener("pointermove", (e) => {
    const { nx, ny } = normCoords(e.clientX, e.clientY);
    if (e.pointerType === "touch" && touchStart) {
      const dx = e.clientX - touchStart.x;
      const dy = e.clientY - touchStart.y;
      if (Math.hypot(dx, dy) > 14) {
        engine.set_orientation_horizontal(Math.abs(dx) >= Math.abs(dy));
        syncOrientLabel();
      }
    }
    engine.set_aim_norm(nx, ny, true);
  });

  canvas.addEventListener("pointerleave", () => {
    engine.set_aim_norm(-1, -1, false);
  });

  canvas.addEventListener("pointerdown", (e) => {
    unlockAudio();
    if (e.pointerType === "mouse") {
      if (e.button === 2) return;
      if (e.button === 0) {
        const { nx, ny } = normCoords(e.clientX, e.clientY);
        engine.fire_at_norm(nx, ny);
      }
    } else {
      canvas.setPointerCapture(e.pointerId);
      touchStart = { x: e.clientX, y: e.clientY };
      const { nx, ny } = normCoords(e.clientX, e.clientY);
      engine.set_aim_norm(nx, ny, true);
    }
  });

  canvas.addEventListener("pointerup", (e) => {
    if (e.pointerType !== "mouse" && touchStart) {
      const { nx, ny } = normCoords(e.clientX, e.clientY);
      if (nx >= 0 && nx <= 1 && ny >= 0 && ny <= 1) {
        engine.fire_at_norm(nx, ny);
      }
      engine.set_aim_norm(-1, -1, false);
      touchStart = null;
    }
  });

  btnOrient.addEventListener("click", () => {
    unlockAudio();
    engine.toggle_orientation();
    syncOrientLabel();
  });

  btnMute.addEventListener("click", () => {
    unlockAudio();
    const nextMuted = !audio.muted;
    audio.setMuted(nextMuted);
    btnMute.setAttribute("aria-pressed", String(nextMuted));
    muteLabel.textContent = nextMuted ? "Muted" : "On";
  });

  chkMusic.addEventListener("change", () => {
    unlockAudio();
    audio.setMusicEnabled(chkMusic.checked);
  });

  const bindRange = (slider, cb) => {
    slider.addEventListener("input", () => {
      unlockAudio();
      slider.style.setProperty("--progress", `${slider.value}%`);
      cb(Number(slider.value) / 100);
    });
  };
  bindRange(rngSfx, (v) => audio.setSfxVolume(v));
  bindRange(rngMusic, (v) => audio.setMusicVolume(v));

  window.addEventListener("keydown", (e) => {
    if (e.code === "Space" && !dialog.open) {
      e.preventDefault();
      engine.toggle_orientation();
      syncOrientLabel();
    }
  });

  btnSettings.addEventListener("click", () => {
    dialog.showModal();
  });

  const handleImportedFile = async (file) => {
    if (!file) return;
    try {
      unlockAudio();
      const buf = await file.arrayBuffer();
      const summary = engine.import_asset_bytes(file.name, new Uint8Array(buf));
      await saveBinaryToDb(file.name, buf);
      await syncExtractedAssetsToBrowser();

      dialogReport.textContent = `Imported & cached: ${summary}`;
      // Automatically switch to Original mode when user imports JEZZBALL.EXE!
      const origRadio = document.querySelector('input[name="game-edition"][value="original"]');
      if (origRadio) {
        origRadio.checked = true;
      }
      engine.set_game_mode("original");
      audio.setMode("original");
      syncPhysicsControlsForMode("original");
      updateModeStatusBanner("original");
    } catch (err) {
      dialogReport.textContent = `Import error: ${err}`;
    }
  };

  exeInput.addEventListener("change", () => {
    if (exeInput.files && exeInput.files[0]) {
      handleImportedFile(exeInput.files[0]);
    }
  });

  dropZone.addEventListener("dragover", (e) => {
    e.preventDefault();
    dropZone.classList.add("drag-active");
  });
  dropZone.addEventListener("dragleave", () => {
    dropZone.classList.remove("drag-active");
  });
  dropZone.addEventListener("drop", (e) => {
    e.preventDefault();
    dropZone.classList.remove("drag-active");
    if (e.dataTransfer && e.dataTransfer.files[0]) {
      handleImportedFile(e.dataTransfer.files[0]);
    }
  });

  const applyPhysicsOverride = () => {
    const selected = document.querySelector('input[name="physics-mode"]:checked');
    const mode = selected ? selected.value : "classic";
    engine.set_physics_override(mode, chkCornerFix.checked, chkAtomCollide.checked);
    banner.hidden = true;
  };

  document.querySelectorAll('input[name="physics-mode"]').forEach((radio) => {
    radio.addEventListener("change", applyPhysicsOverride);
  });
  chkCornerFix.addEventListener("change", applyPhysicsOverride);
  chkAtomCollide.addEventListener("change", applyPhysicsOverride);

  btnRestart.addEventListener("click", () => {
    engine.restart_game();
    banner.hidden = true;
    dialog.close();
  });

  btnBanner.addEventListener("click", () => {
    if (engine.is_game_over()) {
      engine.restart_game();
    } else {
      engine.next_level();
    }
    banner.hidden = true;
  });

  updateModeStatusBanner(engine.game_mode());

  let lastTs = performance.now();
  const frame = (now) => {
    const dt = Math.min(0.05, Math.max(0.001, (now - lastTs) / 1000));
    lastTs = now;

    engine.tick_and_render(dt);
    audio.processEventQueue(engine.drain_audio_events());

    statLevel.textContent = String(engine.level());
    statLives.textContent = String(engine.lives());
    statCleared.textContent = String(engine.cleared_percent());
    statTime.textContent = String(engine.time_remaining_sec());
    statScore.textContent = engine.score().toLocaleString();

    if (engine.is_level_cleared() && banner.hidden) {
      bannerTitle.textContent = `Level ${engine.level()} Cleared!`;
      bannerSub.textContent = `${engine.cleared_percent()}% contained · ${engine.time_remaining_sec()}s remaining`;
      btnBanner.textContent = `Start Level ${engine.level() + 1}`;
      banner.hidden = false;
    } else if (engine.is_game_over() && banner.hidden) {
      bannerTitle.textContent = "Containment Breach";
      bannerSub.textContent = `Final score: ${engine.score().toLocaleString()}`;
      btnBanner.textContent = "Try Again";
      banner.hidden = false;
    }

    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
}

boot();
