// Clean-room freeware WebAudio SFX & Music Synthesizer + Original WAV decoder for JazzBell v0.0.2.
// All compositions ("Chamber '92" FM Chiptune & "Neon Containment" Synthwave) and clean-room
// 11,025 Hz 8-bit PCM buffers are original works licensed under MIT OR Apache-2.0.

const midiToHz = (midi) => 440 * Math.pow(2, (midi - 69) / 12);

export class JazzBellAudio {
  constructor() {
    this.ctx = null;
    this.masterGain = null;
    this.sfxGain = null;
    this.musicGain = null;

    this.mode = "modern"; // "classic" | "modern" | "original"
    this.muted = false;
    this.paused = false;
    this.sfxVolume = 0.75;
    this.musicVolume = 0.45;
    this.musicEnabled = false;

    this.classicBuffers = new Map();
    this.originalBuffers = []; // [{ name, buffer }]
    this.originalCueMap = new Map();

    this.lastBounceAt = 0;
    this.stepIndex = 0;
    this.nextNoteTime = 0;
    this.schedulerTimer = null;
  }

  ensureContext() {
    if (!this.ctx) {
      const AudioCtx = window.AudioContext || window.webkitAudioContext;
      if (!AudioCtx) return null;
      this.ctx = new AudioCtx();

      this.masterGain = this.ctx.createGain();
      this.sfxGain = this.ctx.createGain();
      this.musicGain = this.ctx.createGain();

      this.sfxGain.connect(this.masterGain);
      this.musicGain.connect(this.masterGain);
      this.masterGain.connect(this.ctx.destination);

      this.syncGains();
      this.buildCleanroomClassicPcmBuffers();
    }
    if (this.ctx.state === "suspended") {
      this.ctx.resume().catch(() => {});
    }
    if (this.musicEnabled && !this.muted && !this.schedulerTimer) {
      this.startMusicScheduler();
    }
    return this.ctx;
  }

  syncGains() {
    if (!this.ctx) return;
    const now = this.ctx.currentTime;
    this.masterGain.gain.setTargetAtTime(this.muted ? 0 : 1, now, 0.015);
    this.sfxGain.gain.setTargetAtTime(this.sfxVolume, now, 0.015);
    const musicDuck = this.paused ? 0.28 : 1.0;
    this.musicGain.gain.setTargetAtTime(
      this.musicEnabled ? this.musicVolume * musicDuck : 0,
      now,
      0.03
    );
  }

  setPaused(paused) {
    this.paused = Boolean(paused);
    this.syncGains();
  }

  setMode(mode) {
    if (this.mode !== mode) {
      this.mode = mode;
      this.stepIndex = 0;
    }
  }

  setMuted(muted) {
    this.muted = Boolean(muted);
    this.syncGains();
    if (!this.muted && this.musicEnabled && this.ctx && !this.schedulerTimer) {
      this.startMusicScheduler();
    }
  }

  setSfxVolume(vol01) {
    this.sfxVolume = Math.max(0, Math.min(1, vol01));
    this.syncGains();
  }

  setMusicVolume(vol01) {
    this.musicVolume = Math.max(0, Math.min(1, vol01));
    this.syncGains();
  }

  setMusicEnabled(enabled) {
    this.musicEnabled = Boolean(enabled);
    this.syncGains();
    if (this.musicEnabled && !this.muted && this.ctx && !this.schedulerTimer) {
      this.startMusicScheduler();
    }
  }

  /**
   * Builds authentic 11,025 Hz 8-bit quantized PCM buffers mimicking the clean-room
   * acoustic character of 1992 Windows 3.1 SoundBlaster `.WAV` effects.
   */
  buildCleanroomClassicPcmBuffers() {
    if (!this.ctx || this.classicBuffers.size > 0) return;
    const sr = 11025;
    const quant8 = (v) => Math.round(Math.max(-1, Math.min(1, v)) * 127) / 127;

    const makeBuf = (durationSec, fn) => {
      const len = Math.max(1, Math.floor(sr * durationSec));
      const buf = this.ctx.createBuffer(1, len, sr);
      const out = buf.getChannelData(0);
      let lfsr = 0xACE1;
      const noise = () => {
        const bit = ((lfsr >> 0) ^ (lfsr >> 2) ^ (lfsr >> 3) ^ (lfsr >> 5)) & 1;
        lfsr = (lfsr >> 1) | (bit << 15);
        return (lfsr / 32768) - 1;
      };
      for (let i = 0; i < len; i++) {
        out[i] = quant8(fn(i / sr, i, noise));
      }
      return buf;
    };

    // 1. Classic hollow ball bounce tick
    this.classicBuffers.set(
      "bounce",
      makeBuf(0.055, (t) => {
        const env = Math.exp(-t * 68);
        const freq = 230 - t * 1400;
        return Math.sin(2 * Math.PI * freq * t) * env * 0.65;
      })
    );

    // 2. Classic dual-wall builder relay + servo zip
    this.classicBuffers.set(
      "wall_start",
      makeBuf(0.14, (t, _i, noise) => {
        const click = t < 0.012 ? noise() * 0.7 : 0;
        const env = Math.exp(-t * 16);
        const sq = Math.sin(2 * Math.PI * (340 + t * 1900) * t) >= 0 ? 0.45 : -0.45;
        return (click + sq * env) * 0.75;
      })
    );

    // 3. Classic wall lock metallic clunk
    this.classicBuffers.set(
      "wall_lock",
      makeBuf(0.12, (t, _i, noise) => {
        const env = Math.exp(-t * 28);
        const thud = Math.sin(2 * Math.PI * 128 * t) + 0.5 * Math.sin(2 * Math.PI * 256 * t);
        return (thud * 0.55 + noise() * Math.exp(-t * 70) * 0.4) * env;
      })
    );

    // 4. Classic area captured 2-op FM bell chime
    this.classicBuffers.set(
      "capture",
      makeBuf(0.34, (t) => {
        const notes = [523.25, 659.25, 783.99, 1046.5];
        const idx = Math.min(3, Math.floor(t / 0.075));
        const localT = t - idx * 0.075;
        const f = notes[idx];
        const env = Math.exp(-localT * 14);
        const mod = Math.sin(2 * Math.PI * f * 2 * localT) * 1.4 * env;
        return Math.sin(2 * Math.PI * f * localT + mod) * env * 0.65;
      })
    );

    // 5. Classic growing wall shatter crash
    this.classicBuffers.set(
      "shatter",
      makeBuf(0.36, (t, _i, noise) => {
        const env = Math.exp(-t * 8.5);
        const buzz = Math.sin(2 * Math.PI * (210 - t * 320) * t) >= 0 ? 0.4 : -0.4;
        return (noise() * 0.72 + buzz * 0.45) * env;
      })
    );

    // 6. Classic level clear shareware fanfare
    this.classicBuffers.set(
      "level_clear",
      makeBuf(0.72, (t) => {
        const seq = [523.25, 659.25, 783.99, 1046.5, 783.99, 1046.5];
        const step = Math.min(seq.length - 1, Math.floor(t / 0.11));
        const lt = t - step * 0.11;
        const f = seq[step];
        const env = step === 5 ? Math.exp(-lt * 5.5) : Math.exp(-lt * 12);
        const wave =
          0.6 * Math.sin(2 * Math.PI * f * lt) +
          0.35 * (Math.sin(2 * Math.PI * f * lt) >= 0 ? 1 : -1);
        return wave * env * 0.6;
      })
    );

    // 7. Classic game over descending cadence
    this.classicBuffers.set(
      "game_over",
      makeBuf(0.8, (t) => {
        const seq = [392.0, 349.23, 311.13, 261.63];
        const step = Math.min(3, Math.floor(t / 0.19));
        const lt = t - step * 0.19;
        const f = seq[step];
        const env = Math.exp(-lt * 6.5);
        return (Math.sin(2 * Math.PI * f * lt) >= 0 ? 0.5 : -0.5) * env;
      })
    );

    // 8. Classic timeout dual-tone klaxon alarm
    this.classicBuffers.set(
      "timeout",
      makeBuf(0.46, (t) => {
        const pulse = Math.floor(t / 0.115) % 2 === 0 ? 440 : 311.13;
        const env = Math.exp(-(t % 0.115) * 8);
        return (Math.sin(2 * Math.PI * pulse * t) >= 0 ? 0.55 : -0.55) * env;
      })
    );
  }

  clearOriginalWaves() {
    this.originalBuffers = [];
    this.originalCueMap.clear();
  }

  /**
   * Decodes RIFF WAVE resources extracted from `JEZZBALL.EXE` or standalone disc `.WAV` imports
   * (`BOUNCE.WAV`, `JEZZDEAD.WAV`, `NEWBALL.WAV`) and maps them onto Original mode game cues.
   */
  async loadOriginalWaves(waveEntries) {
    const ctx = this.ensureContext();
    if (!ctx) return 0;

    this.originalBuffers = [];
    this.originalCueMap.clear();

    for (const entry of waveEntries) {
      try {
        const copy = entry.bytes.buffer.slice(
          entry.bytes.byteOffset,
          entry.bytes.byteOffset + entry.bytes.byteLength
        );
        const audioBuf = await ctx.decodeAudioData(copy);
        this.originalBuffers.push({ name: entry.name, buffer: audioBuf });
      } catch (err) {
        console.warn(`Skipped undecodable WAV ${entry.name}:`, err);
      }
    }

    const assignByKeyword = (cue, patterns) => {
      const hit = this.originalBuffers.find((w) => {
        const lower = w.name.toLowerCase();
        return patterns.some((p) => lower.includes(p));
      });
      if (hit) {
        this.originalCueMap.set(cue, hit.buffer);
      }
    };

    if (this.originalBuffers.length > 0) {
      // Match `BOUNCE.WAV` before any generic "ball" token so `NEWBALL.WAV` is never mis-mapped to bounce
      assignByKeyword("bounce", ["bounc", "hit", "tick"]);
      if (!this.originalCueMap.has("bounce") && this.originalBuffers.length === 1) {
        this.originalCueMap.set("bounce", this.originalBuffers[0].buffer);
      }
      assignByKeyword("wall_start", ["click", "start", "fire", "beam", "grow"]);
      assignByKeyword("wall_lock", ["wall", "lock", "fill", "seal"]);
      assignByKeyword("shatter", ["jezzdead", "dead", "die", "ouch", "break", "crash", "lose", "life"]);
      assignByKeyword("timeout", ["timeout", "alarm", "jezzdead", "dead"]);
      assignByKeyword("capture", ["clear", "area", "capt"]);
      assignByKeyword("level_clear", ["newball", "win", "level", "applause", "tada", "done"]);
      assignByKeyword("new_level", ["newball"]);
      assignByKeyword("game_over", ["over", "end", "fail", "jezzdead", "dead"]);
    }

    return this.originalBuffers.length;
  }

  playExtractedWave(index) {
    const ctx = this.ensureContext();
    if (!ctx || index < 0 || index >= this.originalBuffers.length) return;
    this.playBuffer(this.originalBuffers[index].buffer, 0.5, 1.0);
  }

  playBuffer(buffer, nx = 0.5, gainScale = 1.0) {
    if (!this.ctx || !buffer || this.muted) return;
    const src = this.ctx.createBufferSource();
    src.buffer = buffer;

    const gain = this.ctx.createGain();
    gain.gain.value = gainScale;

    if (typeof this.ctx.createStereoPanner === "function") {
      const panner = this.ctx.createStereoPanner();
      panner.pan.value = Math.max(-0.85, Math.min(0.85, (nx - 0.5) * 1.6));
      src.connect(gain);
      gain.connect(panner);
      panner.connect(this.sfxGain);
    } else {
      src.connect(gain);
      gain.connect(this.sfxGain);
    }
    src.start();
  }

  processEventQueue(serializedEvents) {
    if (!serializedEvents || this.muted || !this.ctx) return;
    const lines = serializedEvents.split("\n");
    for (const line of lines) {
      if (!line) continue;
      const [cue, nxStr, paramStr] = line.split("|");
      const nx = Number.parseFloat(nxStr) || 0.5;
      const param = Number.parseFloat(paramStr) || 1.0;
      this.triggerCue(cue, nx, param);
    }
  }

  triggerCue(cue, nx, param) {
    if (!this.ctx || this.muted) return;
    const nowMs = performance.now();
    if (cue === "bounce") {
      if (nowMs - this.lastBounceAt < 42) return;
      this.lastBounceAt = nowMs;
    }

    if (this.mode === "original" && this.originalCueMap.has(cue)) {
      this.playBuffer(this.originalCueMap.get(cue), nx, cue === "bounce" ? 0.55 : 0.9);
      return;
    }

    if (cue === "new_level") {
      return;
    }

    if (this.mode === "original" && this.originalBuffers.length > 0) {
      // Authentic 1992 JezzBall had only BOUNCE.WAV, JEZZDEAD.WAV, and NEWBALL.WAV (silent wall fire/capture)
      if (cue === "wall_start" || cue === "wall_lock" || cue === "capture") {
        return;
      }
    }

    if (this.mode === "classic" || this.mode === "original") {
      const buf = this.classicBuffers.get(cue);
      if (buf) {
        this.playBuffer(buf, nx, cue === "bounce" ? 0.45 : 0.85);
      }
      return;
    }

    // Modern procedural stereo synthesizer SFX
    this.playModernSynthCue(cue, nx, param);
  }

  connectPanned(node, nx) {
    if (typeof this.ctx.createStereoPanner === "function") {
      const pan = this.ctx.createStereoPanner();
      pan.pan.value = Math.max(-0.85, Math.min(0.85, (nx - 0.5) * 1.65));
      node.connect(pan);
      pan.connect(this.sfxGain);
    } else {
      node.connect(this.sfxGain);
    }
  }

  playModernSynthCue(cue, nx, param) {
    const t = this.ctx.currentTime;

    if (cue === "bounce") {
      const osc = this.ctx.createOscillator();
      const gain = this.ctx.createGain();
      osc.type = "triangle";
      const base = 520 + Math.round(nx * 5) * 45;
      osc.frequency.setValueAtTime(base, t);
      osc.frequency.exponentialRampToValueAtTime(base * 0.52, t + 0.065);
      gain.gain.setValueAtTime(0.22, t);
      gain.gain.exponentialRampToValueAtTime(0.001, t + 0.07);
      osc.connect(gain);
      this.connectPanned(gain, nx);
      osc.start(t);
      osc.stop(t + 0.075);
      return;
    }

    if (cue === "wall_start") {
      const osc = this.ctx.createOscillator();
      const gain = this.ctx.createGain();
      osc.type = "sawtooth";
      osc.frequency.setValueAtTime(280, t);
      osc.frequency.exponentialRampToValueAtTime(1120, t + 0.11);
      gain.gain.setValueAtTime(0.24, t);
      gain.gain.exponentialRampToValueAtTime(0.001, t + 0.12);
      osc.connect(gain);
      this.connectPanned(gain, nx);
      osc.start(t);
      osc.stop(t + 0.13);
      return;
    }

    if (cue === "wall_lock") {
      for (const freq of [164.81, 329.63]) {
        const osc = this.ctx.createOscillator();
        const gain = this.ctx.createGain();
        osc.type = "sine";
        osc.frequency.setValueAtTime(freq * 1.15, t);
        osc.frequency.exponentialRampToValueAtTime(freq, t + 0.11);
        gain.gain.setValueAtTime(0.25, t);
        gain.gain.exponentialRampToValueAtTime(0.001, t + 0.14);
        osc.connect(gain);
        gain.connect(this.sfxGain);
        osc.start(t);
        osc.stop(t + 0.15);
      }
      return;
    }

    if (cue === "capture") {
      // Pitch scales upward as chamber approaches 75% capture!
      const transpose = Math.round(Math.min(1, param) * 7);
      const chord = [60, 64, 67, 72].map((m) => midiToHz(m + transpose));
      chord.forEach((freq, idx) => {
        const osc = this.ctx.createOscillator();
        const gain = this.ctx.createGain();
        osc.type = "triangle";
        const st = t + idx * 0.045;
        osc.frequency.setValueAtTime(freq, st);
        gain.gain.setValueAtTime(0.22, st);
        gain.gain.exponentialRampToValueAtTime(0.001, st + 0.24);
        osc.connect(gain);
        gain.connect(this.sfxGain);
        osc.start(st);
        osc.stop(st + 0.25);
      });
      return;
    }

    if (cue === "shatter") {
      // Sub-bass drop + filtered stereo shatter burst
      const osc = this.ctx.createOscillator();
      const gain = this.ctx.createGain();
      osc.type = "sawtooth";
      osc.frequency.setValueAtTime(190, t);
      osc.frequency.exponentialRampToValueAtTime(42, t + 0.32);
      gain.gain.setValueAtTime(0.42, t);
      gain.gain.exponentialRampToValueAtTime(0.001, t + 0.34);
      osc.connect(gain);
      this.connectPanned(gain, nx);
      osc.start(t);
      osc.stop(t + 0.35);

      const crash = this.classicBuffers.get("shatter");
      if (crash) this.playBuffer(crash, nx, 0.5);
      return;
    }

    if (cue === "level_clear") {
      const notes = [60, 64, 67, 71, 72, 76, 79];
      notes.forEach((m, i) => {
        const osc = this.ctx.createOscillator();
        const gain = this.ctx.createGain();
        osc.type = "triangle";
        const st = t + i * 0.065;
        osc.frequency.setValueAtTime(midiToHz(m), st);
        gain.gain.setValueAtTime(0.24, st);
        gain.gain.exponentialRampToValueAtTime(0.001, st + 0.38);
        osc.connect(gain);
        gain.connect(this.sfxGain);
        osc.start(st);
        osc.stop(st + 0.4);
      });
      return;
    }

    if (cue === "timeout") {
      [587.33, 415.3, 587.33, 349.23].forEach((freq, i) => {
        const osc = this.ctx.createOscillator();
        const gain = this.ctx.createGain();
        osc.type = "sawtooth";
        const st = t + i * 0.1;
        osc.frequency.setValueAtTime(freq, st);
        gain.gain.setValueAtTime(0.28, st);
        gain.gain.exponentialRampToValueAtTime(0.001, st + 0.095);
        osc.connect(gain);
        gain.connect(this.sfxGain);
        osc.start(st);
        osc.stop(st + 0.1);
      });
      return;
    }

    if (cue === "game_over") {
      [55, 51, 48, 43].forEach((m, i) => {
        const osc = this.ctx.createOscillator();
        const gain = this.ctx.createGain();
        osc.type = "sawtooth";
        const st = t + i * 0.16;
        osc.frequency.setValueAtTime(midiToHz(m), st);
        gain.gain.setValueAtTime(0.22, st);
        gain.gain.exponentialRampToValueAtTime(0.001, st + 0.32);
        osc.connect(gain);
        gain.connect(this.sfxGain);
        osc.start(st);
        osc.stop(st + 0.34);
      });
    }
  }

  /**
   * Lookahead WebAudio step sequencer playing two original freeware soundtracks:
   * - Classic / Original: "Chamber '92" (126 BPM AdLib/OPL2 retro puzzle chiptune)
   * - Modern: "Neon Containment" (114 BPM warm arcade synthwave)
   */
  startMusicScheduler() {
    if (!this.ctx || this.schedulerTimer) return;
    this.nextNoteTime = this.ctx.currentTime + 0.05;
    this.schedulerTimer = window.setInterval(() => {
      if (!this.ctx || this.ctx.state !== "running" || !this.musicEnabled || this.muted) {
        if (this.ctx) this.nextNoteTime = this.ctx.currentTime + 0.05;
        return;
      }
      while (this.nextNoteTime < this.ctx.currentTime + 0.14) {
        const stepDur = this.mode === "modern" ? 60 / 114 / 4 : 60 / 126 / 4;
        if (this.mode === "modern") {
          this.scheduleModernStep(this.stepIndex % 64, this.nextNoteTime, stepDur);
        } else {
          this.scheduleClassicStep(this.stepIndex % 64, this.nextNoteTime, stepDur);
        }
        this.nextNoteTime += stepDur;
        this.stepIndex = (this.stepIndex + 1) % 64;
      }
    }, 45);
  }

  scheduleClassicStep(step, t, dur) {
    // "Chamber '92" — bouncy C-Dorian retro puzzle loop (64 sixteenth notes = 4 bars)
    const bassRoot = [36, 36, 39, 41][Math.floor(step / 16)];
    if (step % 2 === 0) {
      const octave = (step % 4 === 2) ? 12 : 0;
      this.playSeqTone("square", midiToHz(bassRoot + octave), t, dur * 1.4, 0.11, 950);
    }

    // Crisp 90s shareware FM/pulse melody
    const melody = [
      72, null, 75, null, 79, 77, 75, null, 72, null, 70, null, 72, null, null, null,
      72, null, 75, null, 82, 79, 77, null, 75, null, 74, null, 75, null, null, null,
      75, null, 79, null, 84, null, 82, null, 79, 77, 75, null, 74, null, 70, null,
      72, null, 74, null, 75, null, 77, null, 79, null, 74, null, 72, null, null, null,
    ];
    const note = melody[step];
    if (note) {
      this.playSeqTone("triangle", midiToHz(note), t, dur * 1.75, 0.13, 2400);
    }

    // Light chiptune hi-hat pulse on off-beats
    if (step % 4 === 2) {
      this.playSeqTone("square", 3200, t, 0.018, 0.025, 4500);
    }
  }

  scheduleModernStep(step, t, dur) {
    // "Neon Containment" — 114 BPM F-minor -> Db -> Ab -> Eb synthwave loop
    const bar = Math.floor(step / 16);
    const roots = [29, 37, 32, 39]; // F1, Db2, Ab1, Eb2
    const chords = [
      [65, 68, 72, 75], // Fm7
      [61, 65, 68, 72], // Dbmaj7
      [68, 72, 75, 79], // Abmaj7
      [63, 67, 70, 75], // Eb6
    ];

    // Rolling warm low-pass sawtooth synthwave bass
    if (step % 2 === 0) {
      const bassNote = roots[bar] + (step % 4 === 2 ? 12 : 0);
      this.playSeqTone("sawtooth", midiToHz(bassNote), t, dur * 1.65, 0.15, 420);
    }

    // Crystalline 16th-note arpeggiator
    const arpChord = chords[bar];
    const arpMidi = arpChord[step % 4] + (step % 8 >= 4 ? 12 : 0);
    this.playSeqTone("triangle", midiToHz(arpMidi), t, dur * 1.2, 0.085, 2200);

    // Warm pad swell at the top of each bar
    if (step % 16 === 0) {
      arpChord.forEach((m) => {
        this.playSeqTone("sine", midiToHz(m - 12), t, dur * 15.0, 0.055, 1100);
      });
    }

    // Soft four-on-the-floor electronic kick pulse
    if (step % 4 === 0) {
      const osc = this.ctx.createOscillator();
      const gain = this.ctx.createGain();
      osc.type = "sine";
      osc.frequency.setValueAtTime(125, t);
      osc.frequency.exponentialRampToValueAtTime(38, t + 0.09);
      gain.gain.setValueAtTime(0.22, t);
      gain.gain.exponentialRampToValueAtTime(0.001, t + 0.1);
      osc.connect(gain);
      gain.connect(this.musicGain);
      osc.start(t);
      osc.stop(t + 0.11);
    }
  }

  playSeqTone(type, freq, startTime, duration, peakGain, cutoffHz) {
    const osc = this.ctx.createOscillator();
    const filter = this.ctx.createBiquadFilter();
    const gain = this.ctx.createGain();

    osc.type = type;
    osc.frequency.setValueAtTime(freq, startTime);

    filter.type = "lowpass";
    filter.frequency.setValueAtTime(cutoffHz, startTime);

    gain.gain.setValueAtTime(0.001, startTime);
    gain.gain.linearRampToValueAtTime(peakGain, startTime + 0.008);
    gain.gain.exponentialRampToValueAtTime(0.0008, startTime + duration);

    osc.connect(filter);
    filter.connect(gain);
    gain.connect(this.musicGain);

    osc.start(startTime);
    osc.stop(startTime + duration + 0.015);
  }
}
