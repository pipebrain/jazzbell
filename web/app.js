import init, { JazzBellEngine } from "./pkg/jazzbell_wasm.js";
import { JazzBellAudio } from "./audio.js";

const DB_NAME = "jazzbell-assets-v1";
const STORE_NAME = "binaries";
const PRIMARY_KEY = "primary-exe";
const HIGHSCORES_KEY = "jazzbell-highscores-v1";

const DEFAULT_HIGHSCORES = [
  { name: "D. Pavlovsky", score: 18500, level: 7, mode: "Classic" },
  { name: "Jez San", score: 14200, level: 5, mode: "Modern" },
  { name: "WEP4 Ace", score: 9800, level: 4, mode: "Original" },
  { name: "Rustacean", score: 6400, level: 3, mode: "Modern" },
  { name: "ChamberOp", score: 3200, level: 2, mode: "Classic" },
];

function loadHighScores() {
  try {
    const raw = localStorage.getItem(HIGHSCORES_KEY);
    if (!raw) return [...DEFAULT_HIGHSCORES];
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed) && parsed.length > 0) return parsed;
  } catch (err) {
    console.warn("High score read fallback:", err);
  }
  return [...DEFAULT_HIGHSCORES];
}

function saveHighScores(list) {
  try {
    localStorage.setItem(HIGHSCORES_KEY, JSON.stringify(list));
  } catch (err) {
    console.warn("High score save skipped:", err);
  }
}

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
  const btnPause = document.getElementById("btn-pause");
  const pauseLabel = document.getElementById("pause-label");
  const btnScores = document.getElementById("btn-scores");
  const btnMute = document.getElementById("btn-mute");
  const muteLabel = document.getElementById("mute-label");
  const btnSettings = document.getElementById("btn-open-settings");
  const btnImportPrompt = document.getElementById("btn-import-prompt");
  const originalNotice = document.getElementById("original-notice");
  const dialog = document.getElementById("settings-dialog");
  const scoresDialog = document.getElementById("scores-dialog");
  const scoresTbody = document.getElementById("scores-tbody");
  const btnResetScores = document.getElementById("btn-reset-scores");
  const highscoreForm = document.getElementById("highscore-form");
  const callsignInput = document.getElementById("player-callsign");

  const exeInput = document.getElementById("exe-input");
  const dropZone = document.getElementById("drop-zone");
  const assetStatus = document.getElementById("asset-status");
  const dialogReport = document.getElementById("dialog-asset-report");
  const assetGallery = document.getElementById("asset-gallery");
  const banner = document.getElementById("banner-overlay");
  const bannerTitle = document.getElementById("banner-title");
  const bannerSub = document.getElementById("banner-subtitle");
  const btnBanner = document.getElementById("btn-banner-action");
  const btnBannerScores = document.getElementById("btn-banner-scores");
  const btnRestart = document.getElementById("btn-restart");

  const chkMusic = document.getElementById("chk-music");
  const rngSfx = document.getElementById("rng-sfx");
  const rngMusic = document.getElementById("rng-music");
  const chkVortex = document.getElementById("chk-vortex");
  const chkCompute = document.getElementById("chk-compute");
  const chkCornerFix = document.getElementById("chk-corner-fix");
  const chkAtomCollide = document.getElementById("chk-atom-collide");

  const statLevel = document.getElementById("stat-level");
  const statLives = document.getElementById("stat-lives");
  const statCleared = document.getElementById("stat-cleared");
  const statTime = document.getElementById("stat-time");
  const timeStatBox = document.getElementById("time-stat");
  const statScore = document.getElementById("stat-score");

  let highScores = loadHighScores();
  let highlightedScoreIdx = -1;
  let scoreRecordedForRun = false;

  const renderHighScores = () => {
    scoresTbody.innerHTML = "";
    highScores.forEach((entry, idx) => {
      const tr = document.createElement("tr");
      if (idx === highlightedScoreIdx) {
        tr.dataset.highlight = "true";
      }
      const th = document.createElement("th");
      th.scope = "row";
      th.textContent = `#${idx + 1} ${entry.name}`;

      const tdScore = document.createElement("td");
      tdScore.textContent = Number(entry.score).toLocaleString();

      const tdLevel = document.createElement("td");
      tdLevel.textContent = `Lv ${entry.level}`;

      const tdMode = document.createElement("td");
      tdMode.textContent = entry.mode;

      tr.append(th, tdScore, tdLevel, tdMode);
      scoresTbody.append(tr);
    });
  };
  renderHighScores();

  const qualifiesForHighScore = (score) => {
    if (score <= 0) return false;
    if (highScores.length < 10) return true;
    return score > highScores[highScores.length - 1].score;
  };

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
    orientLabel.textContent = engine.orientation_badge();
  };
  syncOrientLabel();

  const syncPauseState = () => {
    const paused = engine.is_paused();
    audio.setPaused(paused);
    btnPause.setAttribute("aria-pressed", String(paused));
    pauseLabel.textContent = paused ? "Resume" : "Pause";

    if (paused) {
      bannerTitle.textContent = "Chamber Paused";
      bannerSub.textContent = "Press P or click Resume to continue containment.";
      btnBanner.textContent = "Resume";
      highscoreForm.hidden = true;
      banner.hidden = false;
    } else if (!engine.is_level_cleared() && !engine.is_game_over()) {
      banner.hidden = true;
    }
  };

  const formatEditionLabel = (mode) =>
    mode.charAt(0).toUpperCase() + mode.slice(1);

  const updateModeStatusBanner = (mode) => {
    document.body.dataset.edition = mode;
    const needsOriginalPrompt = mode === "original" && !engine.has_original_assets();
    originalNotice.hidden = !needsOriginalPrompt;
    const splitter = engine.splitter_mode();
    const vortexTag = engine.is_vortex_enabled() ? " + Rapier2D Quantum Vortex" : "";
    const computeTag =
      mode === "modern" && engine.has_compute_particles() && chkCompute.checked
        ? " + 2,048 GPU Compute Particles"
        : "";

    if (mode === "classic") {
      assetStatus.textContent =
        `Classic Mode (${splitter}) — Freeware clean-room 1992 VGA pixel art, 11 kHz PCM & Chamber '92 chiptune.`;
    } else if (mode === "modern") {
      assetStatus.textContent =
        `Modern Mode (${splitter}${vortexTag}${computeTag}) — WebGPU shaders & Neon Containment synthwave.`;
    } else if (engine.has_original_assets()) {
      assetStatus.textContent = `Original Mode (${splitter}) — ${engine.asset_summary()}`;
    } else {
      assetStatus.textContent =
        "Original Mode — Awaiting JEZZBALL.EXE import (using clean-room fallback sprites).";
    }
  };

  const syncExtractedAssetsToBrowser = async () => {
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

  document.querySelectorAll('input[name="game-edition"]').forEach((radio) => {
    radio.addEventListener("change", () => {
      if (!radio.checked) return;
      unlockAudio();
      const mode = radio.value;
      engine.set_game_mode(mode);
      audio.setMode(mode);
      if (mode !== "modern") {
        const stdVar = document.querySelector('input[name="game-variant"][value="standard"]');
        if (stdVar) stdVar.checked = true;
        chkVortex.checked = false;
      }
      syncPhysicsControlsForMode(mode);
      syncOrientLabel();
      updateModeStatusBanner(mode);
      scoreRecordedForRun = false;
      syncPauseState();
    });
  });

  // Wire top-bar v0.0.4 splitter & Rapier2D Chaos variant switcher
  document.querySelectorAll('input[name="game-variant"]').forEach((radio) => {
    radio.addEventListener("change", () => {
      if (!radio.checked) return;
      unlockAudio();
      const variant = radio.value;
      if (variant === "chaos") {
        const modRadio = document.querySelector('input[name="game-edition"][value="modern"]');
        if (modRadio) modRadio.checked = true;
        engine.set_game_mode("modern");
        audio.setMode("modern");
        engine.set_splitter_mode("standard");
        engine.set_physics_override("rapier", true, true);
        const rapierRadio = document.querySelector('input[name="physics-mode"][value="rapier"]');
        if (rapierRadio) rapierRadio.checked = true;
        chkVortex.checked = true;
      } else {
        engine.set_splitter_mode(variant);
        if (engine.is_vortex_enabled() && engine.game_mode() === "modern") {
          engine.set_physics_override("modern", true, true);
          engine.set_vortex_enabled(false);
          chkVortex.checked = false;
          const modPhys = document.querySelector('input[name="physics-mode"][value="modern"]');
          if (modPhys) modPhys.checked = true;
        }
      }
      syncOrientLabel();
      updateModeStatusBanner(engine.game_mode());
      scoreRecordedForRun = false;
      syncPauseState();
    });
  });

  chkVortex.addEventListener("change", () => {
    engine.set_vortex_enabled(chkVortex.checked);
    updateModeStatusBanner(engine.game_mode());
  });

  chkCompute.addEventListener("change", () => {
    engine.set_compute_particles_enabled(chkCompute.checked);
    updateModeStatusBanner(engine.game_mode());
  });

  btnImportPrompt.addEventListener("click", () => {
    dialog.showModal();
  });

  btnPause.addEventListener("click", () => {
    unlockAudio();
    engine.toggle_pause();
    syncPauseState();
  });

  btnScores.addEventListener("click", () => {
    renderHighScores();
    scoresDialog.showModal();
  });

  btnBannerScores.addEventListener("click", () => {
    renderHighScores();
    scoresDialog.showModal();
  });

  btnResetScores.addEventListener("click", () => {
    highScores = [...DEFAULT_HIGHSCORES];
    highlightedScoreIdx = -1;
    saveHighScores(highScores);
    renderHighScores();
  });

  highscoreForm.addEventListener("submit", (e) => {
    e.preventDefault();
    if (scoreRecordedForRun) return;
    const cleanName = (callsignInput.value || "").trim() || "Containment Ace";
    const entry = {
      name: cleanName.slice(0, 18),
      score: engine.score(),
      level: engine.level(),
      mode: formatEditionLabel(engine.game_mode()),
    };
    highScores.push(entry);
    highScores.sort((a, b) => b.score - a.score);
    highScores = highScores.slice(0, 10);
    highlightedScoreIdx = highScores.indexOf(entry);
    saveHighScores(highScores);
    scoreRecordedForRun = true;
    highscoreForm.hidden = true;
    renderHighScores();
    scoresDialog.showModal();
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

  let pointerAnchor = null;
  canvas.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    engine.toggle_orientation();
    syncOrientLabel();
  });

  canvas.addEventListener(
    "wheel",
    (e) => {
      if (engine.splitter_mode() === "free") {
        e.preventDefault();
        const step = e.deltaY > 0 ? 7.5 : -7.5;
        engine.rotate_aim_angle_deg(step);
        syncOrientLabel();
      }
    },
    { passive: false }
  );

  canvas.addEventListener("pointermove", (e) => {
    const { nx, ny } = normCoords(e.clientX, e.clientY);
    const splitter = engine.splitter_mode();

    if (pointerAnchor) {
      const dx = e.clientX - pointerAnchor.clientX;
      const dy = e.clientY - pointerAnchor.clientY;
      const dragDist = Math.hypot(dx, dy);

      if (splitter === "free" && dragDist > 10) {
        pointerAnchor.dragged = true;
        // Aim 360-degree vector laser along exact drag angle anchored at initial press point!
        const rect = canvas.getBoundingClientRect();
        const dgx = (dx / Math.max(1, rect.width)) * 28.0;
        const dgy = (dy / Math.max(1, rect.height)) * 20.0;
        engine.set_aim_angle_rad(Math.atan2(dgy, dgx));
        syncOrientLabel();
        engine.set_aim_norm(pointerAnchor.nx, pointerAnchor.ny, true);
        return;
      }

      if (e.pointerType !== "mouse" && dragDist > 14) {
        engine.set_orientation_horizontal(Math.abs(dx) >= Math.abs(dy));
        syncOrientLabel();
      }
    }

    engine.set_aim_norm(nx, ny, true);
  });

  canvas.addEventListener("pointerleave", () => {
    if (!pointerAnchor) {
      engine.set_aim_norm(-1, -1, false);
    }
  });

  canvas.addEventListener("pointerdown", (e) => {
    unlockAudio();
    if (engine.is_paused()) return;
    if (e.pointerType === "mouse" && e.button !== 0) return;

    const { nx, ny } = normCoords(e.clientX, e.clientY);
    const splitter = engine.splitter_mode();

    if (e.pointerType === "mouse" && splitter !== "free") {
      engine.fire_at_norm(nx, ny);
      return;
    }

    // In Free-Angle mode (mouse or touch) or any touch mode: support press -> optional drag-aim -> release-to-fire
    canvas.setPointerCapture(e.pointerId);
    pointerAnchor = {
      clientX: e.clientX,
      clientY: e.clientY,
      nx,
      ny,
      dragged: false,
    };
    engine.set_aim_norm(nx, ny, true);
  });

  canvas.addEventListener("pointerup", (e) => {
    if (!pointerAnchor) return;
    const { nx, ny } = normCoords(e.clientX, e.clientY);
    const fireNx = pointerAnchor.dragged ? pointerAnchor.nx : nx;
    const fireNy = pointerAnchor.dragged ? pointerAnchor.ny : ny;

    if (!engine.is_paused() && fireNx >= 0 && fireNx <= 1 && fireNy >= 0 && fireNy <= 1) {
      engine.fire_at_norm(fireNx, fireNy);
    }
    if (e.pointerType !== "mouse") {
      engine.set_aim_norm(-1, -1, false);
    }
    pointerAnchor = null;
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
    const modalOpen = dialog.open || scoresDialog.open;
    const typingInField =
      document.activeElement &&
      (document.activeElement.tagName === "INPUT" ||
        document.activeElement.tagName === "TEXTAREA");
    if (modalOpen || typingInField) return;

    if (e.code === "Space") {
      e.preventDefault();
      engine.toggle_orientation();
      syncOrientLabel();
    } else if (e.code === "KeyQ" || e.code === "BracketLeft") {
      e.preventDefault();
      engine.rotate_aim_angle_deg(-15.0);
      syncOrientLabel();
    } else if (e.code === "KeyE" || e.code === "BracketRight") {
      e.preventDefault();
      engine.rotate_aim_angle_deg(15.0);
      syncOrientLabel();
    } else if (e.code === "KeyP" || e.code === "Escape") {
      e.preventDefault();
      engine.toggle_pause();
      syncPauseState();
    }
  });

  const debugTraceBox = document.getElementById("debug-trace-output");
  const btnDownloadTrace = document.getElementById("btn-download-trace");
  const btnRefreshTrace = document.getElementById("btn-refresh-trace");

  const refreshDebugTraceBox = () => {
    if (debugTraceBox) {
      debugTraceBox.value = engine.export_debug_trace_json();
    }
    return debugTraceBox ? debugTraceBox.value : engine.export_debug_trace_json();
  };

  btnSettings.addEventListener("click", () => {
    refreshDebugTraceBox();
    dialog.showModal();
  });

  window.jazzbellExportTrace = () => JSON.parse(engine.export_debug_trace_json());

  if (btnRefreshTrace) {
    btnRefreshTrace.addEventListener("click", () => {
      refreshDebugTraceBox();
    });
  }

  if (btnDownloadTrace) {
    btnDownloadTrace.addEventListener("click", () => {
      const jsonText = refreshDebugTraceBox();
      const stamp = new Date().toISOString().replace(/[:.]/g, "-");
      const blob = new Blob([jsonText], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `jazzbell-trace-v${engine.version()}-${stamp}.json`;
      document.body.append(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
    });
  }

  const copyTimers = new WeakMap();
  let lastCopyAnnouncement = "";

  const legacyCopyFallback = (text) => {
    const previousFocus = document.activeElement;
    const field = Object.assign(document.createElement("textarea"), { value: text });
    field.setAttribute("readonly", "");
    field.style.cssText = "position:fixed;inset-block-start:0;opacity:0";
    document.body.append(field);
    field.select();
    try {
      return document.execCommand("copy");
    } finally {
      field.remove();
      previousFocus?.focus({ preventScroll: true });
    }
  };

  const reportCopyOutcome = (button, ok) => {
    const tip = button.nextElementSibling;
    if (!tip) return;
    clearTimeout(copyTimers.get(button));
    button.removeAttribute("data-copied");
    button.removeAttribute("data-failed");
    let message = ok ? "Copied" : "Copy failed";
    if (message === lastCopyAnnouncement) message += "\u00A0";
    lastCopyAnnouncement = message;
    tip.textContent = "";
    void button.offsetWidth;
    button.setAttribute(ok ? "data-copied" : "data-failed", "");
    requestAnimationFrame(() => {
      tip.textContent = message;
    });
    copyTimers.set(
      button,
      setTimeout(() => {
        button.removeAttribute("data-copied");
        button.removeAttribute("data-failed");
        tip.textContent = "";
      }, 2200)
    );
  };

  const handleCopyCommand = async (button, target) => {
    if (target === debugTraceBox) {
      refreshDebugTraceBox();
    }
    const text = target.matches("input, textarea") ? target.value : target.innerText.trim();
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      reportCopyOutcome(button, true);
    } catch {
      const ok = legacyCopyFallback(text);
      reportCopyOutcome(button, ok);
    }
  };

  if ("CommandEvent" in window) {
    document.addEventListener(
      "command",
      (event) => {
        if (event.command && event.command.startsWith("--copy") && event.target) {
          handleCopyCommand(event.source, event.target);
        }
      },
      true
    );
  } else {
    document.addEventListener("click", (event) => {
      if (event.defaultPrevented) return;
      const button = event.target.closest('button[command^="--copy"]');
      if (!button) return;
      const target = document.getElementById(button.getAttribute("commandfor"));
      if (target) handleCopyCommand(button, target);
    });
  }

  const handleImportedFile = async (file) => {
    if (!file) return;
    try {
      unlockAudio();
      const buf = await file.arrayBuffer();
      const summary = engine.import_asset_bytes(file.name, new Uint8Array(buf));
      await saveBinaryToDb(file.name, buf);
      await syncExtractedAssetsToBrowser();

      dialogReport.textContent = `Imported & cached: ${summary}`;
      const origRadio = document.querySelector('input[name="game-edition"][value="original"]');
      if (origRadio) origRadio.checked = true;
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
    chkVortex.checked = engine.is_vortex_enabled();
    updateModeStatusBanner(engine.game_mode());
    scoreRecordedForRun = false;
    syncPauseState();
  };

  document.querySelectorAll('input[name="physics-mode"]').forEach((radio) => {
    radio.addEventListener("change", applyPhysicsOverride);
  });
  chkCornerFix.addEventListener("change", applyPhysicsOverride);
  chkAtomCollide.addEventListener("change", applyPhysicsOverride);

  btnRestart.addEventListener("click", () => {
    engine.restart_game();
    scoreRecordedForRun = false;
    highscoreForm.hidden = true;
    syncPauseState();
    dialog.close();
  });

  btnBanner.addEventListener("click", () => {
    if (engine.is_paused()) {
      engine.set_paused(false);
      syncPauseState();
      return;
    }
    if (engine.is_game_over()) {
      engine.restart_game();
      scoreRecordedForRun = false;
      highscoreForm.hidden = true;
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

    const remSec = engine.time_remaining_sec();
    statLevel.textContent = String(engine.level());
    statLives.textContent = String(engine.lives());
    statCleared.textContent = String(engine.cleared_percent());
    statTime.textContent = String(remSec);
    timeStatBox.dataset.urgent = String(remSec <= 15 && !engine.is_level_cleared() && !engine.is_game_over());
    statScore.textContent = engine.score().toLocaleString();

    if (!engine.is_paused()) {
      if (engine.is_level_cleared() && banner.hidden) {
        bannerTitle.textContent = `Level ${engine.level()} Cleared!`;
        bannerSub.textContent = `${engine.cleared_percent()}% contained · ${remSec}s remaining`;
        btnBanner.textContent = `Start Level ${engine.level() + 1}`;
        highscoreForm.hidden = true;
        banner.hidden = false;
      } else if (engine.is_game_over() && banner.hidden) {
        const finalScore = engine.score();
        bannerTitle.textContent = "Containment Breach";
        bannerSub.textContent = `Final score: ${finalScore.toLocaleString()} (Level ${engine.level()})`;
        btnBanner.textContent = "Play Again";
        highscoreForm.hidden = scoreRecordedForRun || !qualifiesForHighScore(finalScore);
        banner.hidden = false;
      }
    }

    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
}

boot();
