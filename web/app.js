import init, { JazzBellEngine } from "./pkg/jazzbell_wasm.js";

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

async function boot() {
  const gpuBadge = document.getElementById("gpu-badge");
  const canvas = document.getElementById("chamber-canvas");
  const orientLabel = document.getElementById("orient-label");
  const btnOrient = document.getElementById("btn-orient");
  const btnSettings = document.getElementById("btn-open-settings");
  const dialog = document.getElementById("settings-dialog");
  const exeInput = document.getElementById("exe-input");
  const dropZone = document.getElementById("drop-zone");
  const assetStatus = document.getElementById("asset-status");
  const dialogReport = document.getElementById("dialog-asset-report");
  const banner = document.getElementById("banner-overlay");
  const bannerTitle = document.getElementById("banner-title");
  const bannerSub = document.getElementById("banner-subtitle");
  const btnBanner = document.getElementById("btn-banner-action");
  const btnRestart = document.getElementById("btn-restart");
  const chkCornerFix = document.getElementById("chk-corner-fix");
  const chkAtomCollide = document.getElementById("chk-atom-collide");

  const statLevel = document.getElementById("stat-level");
  const statLives = document.getElementById("stat-lives");
  const statCleared = document.getElementById("stat-cleared");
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
    gpuBadge.textContent = `${engine.backend_name()} Active`;
  } catch (err) {
    gpuBadge.textContent = "GPU Unavailable";
    console.error(err);
    return;
  }

  const syncOrientLabel = () => {
    const isHoriz = engine.orientation_name() === "horizontal";
    orientLabel.textContent = isHoriz ? "Horizontal ↔" : "Vertical ↕";
  };
  syncOrientLabel();

  // Restore cached JEZZBALL.EXE from IndexedDB if previously imported
  try {
    const cached = await loadBinaryFromDb();
    if (cached && cached.bytes) {
      const summary = engine.import_asset_bytes(cached.filename, new Uint8Array(cached.bytes));
      assetStatus.textContent = summary;
      dialogReport.textContent = `Cached in IndexedDB: ${summary}`;
    }
  } catch (err) {
    console.warn("IndexedDB asset restore skipped:", err);
  }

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

  // Unified pointer & touch drag-to-aim + release-to-fire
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
    if (e.pointerType === "mouse") {
      if (e.button === 2) {
        return;
      }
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
    engine.toggle_orientation();
    syncOrientLabel();
  });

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
      const buf = await file.arrayBuffer();
      const summary = engine.import_asset_bytes(file.name, new Uint8Array(buf));
      await saveBinaryToDb(file.name, buf);
      assetStatus.textContent = summary;
      dialogReport.textContent = `Imported & cached: ${summary}`;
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

  const applyPhysicsSettings = () => {
    const selected = document.querySelector('input[name="physics-mode"]:checked');
    const mode = selected ? selected.value : "classic";
    engine.set_physics_mode(mode, chkCornerFix.checked, chkAtomCollide.checked);
    banner.hidden = true;
  };

  document.querySelectorAll('input[name="physics-mode"]').forEach((radio) => {
    radio.addEventListener("change", applyPhysicsSettings);
  });
  chkCornerFix.addEventListener("change", applyPhysicsSettings);
  chkAtomCollide.addEventListener("change", applyPhysicsSettings);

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

  let lastTs = performance.now();
  const frame = (now) => {
    const dt = Math.min(0.05, Math.max(0.001, (now - lastTs) / 1000));
    lastTs = now;

    engine.tick_and_render(dt);

    statLevel.textContent = String(engine.level());
    statLives.textContent = String(engine.lives());
    statCleared.textContent = String(engine.cleared_percent());
    statScore.textContent = engine.score().toLocaleString();

    if (engine.is_level_cleared() && banner.hidden) {
      bannerTitle.textContent = `Level ${engine.level()} Cleared!`;
      bannerSub.textContent = `${engine.cleared_percent()}% of the chamber contained.`;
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
