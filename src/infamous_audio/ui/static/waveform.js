(function () {
  "use strict";
  const root = document.getElementById("waveform-app");
  if (!root) return;

  const project = root.dataset.project;
  const base = "/projects/" + encodeURIComponent(project);
  const LANE_H = 100;
  const RULER_H = 58;
  const STRIP_Y = 42; // region label strip on the ruler starts here
  const TIME_ROW_H = 14; // height of the clock-time axis at the top of the ruler
  const BAR_H = 22;
  const BAR_GAP = 2;
  const ROW_H = BAR_H + BAR_GAP;
  const TRACK_PAD = 3;
  const BPB = 4;
  const MAX_ZOOM = 3000;
  const MAX_CANVAS = 16000;
  const BEAT_TOL = 6;
  const MIN_SPAN = 0.01;
  const DRAG_PX = 3;
  const FOLLOW_PAUSE_MS = 2000;
  const LOCATOR_DEBOUNCE_MS = 300;
  const DBLCLICK_MS = 350;

  const $ = (id) => document.getElementById(id);
  const scroller = $("wf-lanes");
  const headersEl = $("wf-headers");
  const MIX_KEY = "ia-wf-mix:" + project;
  const TINT_KEY = "ia-wf-tint:" + project;
  const tintEl = $("wf-region-tint");
  const VOL_MAX = 150;
  const TRIM_MIN = -60;
  const TRIM_MAX = 24;
  const statusEl = $("wf-status");
  const sourceSel = $("wf-source");
  const listEl = $("region-list");
  const emptyEl = $("region-empty");
  const qualityEl = $("wf-quality");
  const playBtn = $("wf-play");
  const timeEl = $("wf-time");

  const state = {
    source: "original",
    available: [],
    sourceOptions: [],
    beats: [],
    suspects: [],
    duration: 0,
    bpm: null,
    lanes: [],
    stems: [],
    regions: [],
    exports: {},
    onsets: {},
    zoom: 50,
    selectedId: null,
    pendingStart: null,
    hoverBeat: null,
    drag: null,
    edgeDrag: null,
    loaded: false,
    locator: 0,
    playbackQuality: "preview",
    playing: false,
    playheadSeconds: 0,
    playheadShown: false,
    regionTool: false,
    regionPlay: null,
    regionRows: [],
    tint: true,
    muted: [],
    solo: [],
    // Per-stem volume in percent (100 = unity, max 150) as a list of {stem, value}; a stem
    // that is absent is at 100.
    volume: [],
    // Per-stem trim in dB as a list of {stem, db}; an absent stem is at 0 dB.
    trim: [],
    // Per-stem pan in percent (-100..100) as {stem, pan}; absent = center.
    pan: [],
    monoPanComp: true,
    audioKey: "",
    compressor: {},
  };

  let colors = { fg: "#ccc", bg: "#222", primary: "#6cf", accent: "#f6c", warn: "#fb3", play: "#3c6" };
  let targets = { lufs: -23, ceiling: -1 };
  let content = null;
  let rulerCanvas = null;
  let overlay = null;
  let trackCanvas = null;
  let trackHeader = null;
  let trackRow = null;
  let trackH = ROW_H + TRACK_PAD * 2 - BAR_GAP;
  let loadSeq = 0;
  let scheduled = false;
  let lastGoodSource = "original";
  let player = null;
  let audioLoading = null;
  let audioBusy = false;
  let audioErrored = false;
  let holdAt = null;
  let followPausedUntil = 0;
  let autoScrollUntil = 0;
  let locTimer = null;
  let locWaiters = [];
  let suppressClick = false;
  let revealTimer = null;

  // ---------------------------------------------------------------- helpers

  function h(tag, props, children) {
    const node = document.createElement(tag);
    const p = props || {};
    Object.keys(p).forEach((k) => {
      const v = p[k];
      if (k === "class") node.className = v;
      else if (k === "text") node.textContent = v;
      else if (k === "style") node.style.cssText = v;
      else if (k === "value" || k === "checked" || k === "disabled") node[k] = v;
      else node.setAttribute(k, v);
    });
    (children || []).forEach((c) => node.appendChild(c));
    return node;
  }

  function setStatus(msg, isError) {
    statusEl.textContent = msg || "";
    statusEl.classList.toggle("text-error", !!isError);
  }

  function detailOf(body) {
    if (!body || body.detail === undefined) return "";
    const d = body.detail;
    if (typeof d === "string") return d;
    if (Array.isArray(d)) return d.map((x) => (x && x.msg) || JSON.stringify(x)).join("; ");
    return JSON.stringify(d);
  }

  async function api(path, opts) {
    let res;
    try {
      res = await fetch(path, opts);
    } catch (e) {
      throw new Error("Network error: " + e.message);
    }
    let body = null;
    try {
      body = await res.json();
    } catch (_) {
      body = null;
    }
    if (!res.ok) throw new Error(detailOf(body) || res.status + " " + res.statusText);
    return body;
  }

  function jsonOpts(method, body) {
    return {
      method: method,
      headers: { "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    };
  }

  function fmtBeat(pos) {
    const near = Math.round(pos);
    const v = Math.abs(pos - near) < 1e-9 ? near : pos;
    const whole = Math.floor(v);
    const frac = v - whole;
    const label = Math.floor(whole / BPB) + 1 + "." + ((whole % BPB) + 1);
    return frac >= 0.005 ? label + "+" + frac.toFixed(2) : label;
  }

  function fmtSpanLabel(r) {
    const tl = regionTimeline(r);
    if (tl && tl.start_bar_beat && tl.end_bar_beat) return tl.start_bar_beat + " – " + tl.end_bar_beat;
    return fmtBeat(r.start_beat) + " – " + fmtBeat(r.end_beat);
  }

  const SOURCE_KEY = "ia-wf-source:" + project;
  const EMBED_KEY = "ia-wf-embed:" + project;

  function sourceOptionsOf(d) {
    if (Array.isArray(d.source_options) && d.source_options.length) {
      return d.source_options.map((o) => ({
        id: o.id, label: o.label || o.id, kind: o.kind || "", bpm: o.bpm === undefined ? null : o.bpm,
      }));
    }
    return (d.available_sources || []).map((s) => ({ id: s, label: s, kind: "", bpm: null }));
  }

  function fillSourceSelect(sel, value) {
    sel.textContent = "";
    state.sourceOptions.forEach((o) => sel.appendChild(h("option", { value: o.id, text: o.label })));
    sel.value = value;
  }

  function sourceLabel(id) {
    const o = state.sourceOptions.find((x) => x.id === id);
    return o ? o.label : id === "original" ? "Original" : id;
  }

  function rememberSource(id) {
    try { localStorage.setItem(SOURCE_KEY, id); } catch (_) { /* storage unavailable */ }
  }

  function savedEmbed() {
    try { return localStorage.getItem(EMBED_KEY) !== "0"; } catch (_) { return true; }
  }

  function rememberEmbed(on) {
    try { localStorage.setItem(EMBED_KEY, on ? "1" : "0"); } catch (_) { /* storage unavailable */ }
  }

  function savedSource() {
    try {
      const v = localStorage.getItem(SOURCE_KEY);
      return v && /^(original|warped@[0-9.]+)$/.test(v) ? v : "original";
    } catch (_) {
      return "original";
    }
  }

  function regionTimeline(r) {
    const list = Array.isArray(r.timeline) ? r.timeline : [];
    return list.find((t) => t && t.source === state.source) || null;
  }

  function fmtTime(sec) {
    const t = Math.max(0, sec);
    const ms = Math.floor(t * 1000 + 1e-6);
    const m = Math.floor(ms / 60000);
    const s = Math.floor((ms % 60000) / 1000);
    return m + ":" + String(s).padStart(2, "0") + "." + String(ms % 1000).padStart(3, "0");
  }

  function fmtRulerTime(sec, step) {
    const t = Math.max(0, Math.round(sec / step) * step);
    const m = Math.floor(t / 60);
    const s = t % 60;
    const dec = step < 0.01 ? 3 : step < 0.1 ? 2 : step < 1 ? 1 : 0;
    if (dec === 0) {
      if (m === 0) return String(Math.round(s));
      return m + ":" + String(Math.round(s)).padStart(2, "0");
    }
    const sStr = s.toFixed(dec);
    if (m === 0) return sStr;
    return m + ":" + (s < 10 ? "0" : "") + sStr;
  }

  function clamp(v, lo, hi) {
    return Math.max(lo, Math.min(hi, v));
  }

  function lowerBound(arr, v) {
    let lo = 0;
    let hi = arr.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (arr[mid] < v) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  }

  // ------------------------------------------------------------ coordinates

  function beatToX(position) {
    return beatToSeconds(position) * state.zoom;
  }

  function nearestBeat(t) {
    const b = state.beats;
    if (!b.length) return 0;
    const hi = lowerBound(b, t);
    if (hi <= 0) return 0;
    if (hi >= b.length) return b.length - 1;
    return t - b[hi - 1] <= b[hi] - t ? hi - 1 : hi;
  }

  function beatToSeconds(beat) {
    const b = state.beats;
    if (!b.length) return 0;
    const v = clamp(beat, 0, b.length - 1);
    const i = Math.floor(v);
    if (i >= b.length - 1) return b[b.length - 1];
    return b[i] + (v - i) * (b[i + 1] - b[i]);
  }

  function secondsToBeat(t) {
    const b = state.beats;
    if (b.length < 2 || t <= b[0]) return 0;
    if (t >= b[b.length - 1]) return b.length - 1;
    const i = Math.max(0, lowerBound(b, t + 1e-9) - 1);
    return i + (t - b[i]) / (b[i + 1] - b[i]);
  }

  function locatorToX() {
    return beatToSeconds(state.locator) * state.zoom;
  }

  function xToBeat(px) {
    return nearestBeat(px / state.zoom);
  }

  function xToPosition(px) {
    return Math.round(secondsToBeat(px / state.zoom) * 1000) / 1000;
  }

  function round3(v) {
    return Math.round(v * 1000) / 1000;
  }

  function spanOf(r) {
    const d = state.edgeDrag;
    if (d && d.moved && d.id === r.id) return { a: d.start, b: d.end };
    return { a: r.start_beat, b: r.end_beat };
  }

  function avgInterval() {
    const b = state.beats;
    return b.length > 1 ? (b[b.length - 1] - b[0]) / (b.length - 1) : 0.5;
  }

  function viewWidth() {
    return scroller.clientWidth || 600;
  }

  function fitZoom() {
    return state.duration > 0 ? Math.max(0.5, (viewWidth() - 1) / state.duration) : 50;
  }

  // ----------------------------------------------------------------- colours

  function readColors() {
    const probe = h("span", { style: "position:absolute;visibility:hidden;pointer-events:none" });
    root.appendChild(probe);
    const get = (name, fb) => {
      probe.style.color = "";
      probe.style.color = "var(" + name + ")";
      return getComputedStyle(probe).color || fb;
    };
    colors = {
      fg: get("--color-base-content", colors.fg),
      bg: get("--color-base-200", colors.bg),
      primary: get("--color-primary", colors.primary),
      accent: get("--color-accent", colors.accent),
      warn: get("--color-warning", colors.warn),
      play: get("--color-success", colors.play),
    };
    root.removeChild(probe);
  }

  // ------------------------------------------------------------ peak pyramid

  function buildLevels(peaks) {
    const levels = [{ data: Float32Array.from(peaks), step: 1 }];
    while (levels.length < 12) {
      const prev = levels[levels.length - 1].data;
      const n = prev.length / 2;
      if (n <= 4) break;
      const m = Math.ceil(n / 2);
      const out = new Float32Array(m * 2);
      for (let j = 0; j < m; j++) {
        const a = 2 * j;
        const b = a + 1;
        let mn = prev[2 * a];
        let mx = prev[2 * a + 1];
        if (b < n) {
          mn = Math.min(mn, prev[2 * b]);
          mx = Math.max(mx, prev[2 * b + 1]);
        }
        out[2 * j] = mn;
        out[2 * j + 1] = mx;
      }
      levels.push({ data: out, step: levels[levels.length - 1].step * 2 });
    }
    return levels;
  }

  function pickLevel(lane) {
    const samplesPerPx = lane.pps / state.zoom;
    let k = 0;
    while (k + 1 < lane.levels.length && lane.levels[k + 1].step <= samplesPerPx) k++;
    return lane.levels[k];
  }

  // ----------------------------------------------------------------- compressor UI
  const COMP_DEFAULTS = { thresholdDb: -24, ratio: 2, attackMs: 10, releaseMs: 100, makeupDb: 0, wetPct: 0, preset: "", bypass: false };
  // Values from the compressor design spec (docs/superpowers/specs/2026-10-14-audiofx-compressor-design.md).
  const COMP_PRESETS = {
    Drums:  { thresholdDb: -20, ratio: 4.0, attackMs: 5,  releaseMs: 100, makeupDb: 6, wetPct: 100 },
    Bass:   { thresholdDb: -24, ratio: 3.0, attackMs: 30, releaseMs: 150, makeupDb: 4, wetPct: 100 },
    Vocals: { thresholdDb: -18, ratio: 3.5, attackMs: 10, releaseMs: 100, makeupDb: 5, wetPct: 100 },
    Guitar: { thresholdDb: -22, ratio: 3.0, attackMs: 15, releaseMs: 200, makeupDb: 4, wetPct: 100 },
    Master: { thresholdDb: -16, ratio: 2.0, attackMs: 25, releaseMs: 300, makeupDb: 3, wetPct: 100 },
  };
  // Maps a slider's CSS class suffix to its comp field name, so presets can update both.
  const SLIDER_FIELDS = [
    ["wet", "wetPct"],
    ["threshold", "thresholdDb"],
    ["ratio", "ratio"],
    ["attack", "attackMs"],
    ["release", "releaseMs"],
    ["makeup", "makeupDb"],
  ];

  function compressorOf(stem) {
    if (!state.compressor[stem]) state.compressor[stem] = Object.assign({}, COMP_DEFAULTS);
    return state.compressor[stem];
  }

  function makeCompressorBlock(stem) {

    const comp = compressorOf(stem);
    const toggle = h("button", { type: "button", class: "wf-compressor-toggle btn btn-xs", "data-stem": stem, text: "▸ Compressor", "aria-expanded": "false" });
    const panel = h("div", { class: "wf-compressor-panel", style: "display:none;position:fixed;z-index:1000;background:#2a2a2a;color:#eee;border:1px solid #555;padding:8px;min-width:260px;box-shadow:0 4px 12px rgba(0,0,0,.3)" });
    const bypassBtn = h("button", { type: "button", class: "wf-bypass btn btn-xs", "data-stem": stem, "aria-pressed": String(!!comp.bypass), text: "Bypass", style: "font-weight:normal;text-transform:none" });
    const header = h("div", { class: "wf-compressor-header flex items-center justify-between gap-2", style: "font-weight:bold;font-size:0.85rem;margin-bottom:6px;padding-bottom:4px;border-bottom:1px solid #555" }, [
      h("span", { text: stem }),
      bypassBtn,
    ]);
    function syncBypass() {
      const on = !!comp.bypass;
      bypassBtn.setAttribute("aria-pressed", String(on));
      bypassBtn.style.background = on ? "#6cf" : "";
      bypassBtn.style.color = on ? "#111" : "";
      bypassBtn.style.borderColor = on ? "#6cf" : "";
    }
    syncBypass();
    bypassBtn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      comp.bypass = !comp.bypass;
      syncBypass();
      debounceCompressor(stem);
    });
    panel.appendChild(header);
    document.body.appendChild(panel);
    const preset = h("select", { class: "wf-preset select select-sm", "data-stem": stem });
    preset.appendChild(h("option", { value: "", text: "Preset…", disabled: true }));
    ["Drums", "Bass", "Vocals", "Guitar", "Master", "Auto"].forEach((name) => {
      preset.appendChild(h("option", { value: name, text: name }));
    });
    preset.value = comp.preset || "";

    function knob(name, cls, min, max, step, val) {
      const input = h("input", { type: "range", class: "wf-" + cls + " range range-xs", min: String(min), max: String(max), step: String(step), value: String(val), "data-stem": stem, style: "accent-color:#6cf;width:100%" });
      const valueEl = h("span", { class: "wf-" + cls + "-value text-xs font-mono", text: String(val) });
      input.addEventListener("input", () => {
        comp[camel(cls)] = Number(input.value);
        valueEl.textContent = String(input.value);
        if (typeof drawCurve === "function") drawCurve();
        debounceCompressor(stem);
      });
      return h("label", { class: "flex flex-col gap-1 text-xs" }, [
        h("span", { text: name, style: "color:var(--color-base-content/70,#888)" }),
        h("div", { class: "wf-slider", style: "border:1px solid #555;border-radius:8px;padding:6px 10px;background:#1f1f1f" }, [input]),
        valueEl,
      ]);
    }
    function camel(cls) {
      if (cls === "wet") return "wetPct";
      if (cls === "threshold") return "thresholdDb";
      if (cls === "attack") return "attackMs";
      if (cls === "release") return "releaseMs";
      if (cls === "makeup") return "makeupDb";
      return cls;
    }
    const knobs = h("div", { class: "flex flex-col gap-2", style: "width:auto" }, [
      (function () {
        const input = h("input", { type: "range", class: "wf-wet range range-xs", min: "0", max: "100", step: "1", value: String(comp.wetPct), "data-stem": stem, style: "accent-color:#6cf;width:100%" });
        const valueEl = h("span", { class: "wf-wet-value text-xs font-mono tabular-nums", style: "min-width:3.5ch;text-align:right", text: String(comp.wetPct) });
        input.addEventListener("input", () => {
          comp.wetPct = Number(input.value);
          valueEl.textContent = String(input.value);
          if (typeof drawCurve === "function") drawCurve();
          debounceCompressor(stem);
        });
        return h("label", { class: "flex flex-col gap-1 text-xs" }, [
          h("div", { class: "flex justify-between text-xs" }, [h("span", { text: "Dry" }), h("span", { text: "Wet" })]),
          h("div", { class: "wf-slider", style: "border:1px solid #555;border-radius:8px;padding:6px 10px;background:#1f1f1f" }, [input]),
          valueEl,
        ]);
      })(),
      knob("Threshold", "threshold", -60, 0, 0.1, comp.thresholdDb),
      knob("Ratio", "ratio", 1, 20, 0.1, comp.ratio),
      knob("Attack", "attack", 0.1, 100, 0.1, comp.attackMs),
      knob("Release", "release", 10, 1000, 1, comp.releaseMs),
      knob("Makeup", "makeup", 0, 24, 0.1, comp.makeupDb),
    ]);
    const suggested = h("span", { class: "wf-suggested text-xs opacity-60", text: "" });
    const history = h("div", { class: "wf-history flex gap-1 mt-1", style: "min-height:16px" });
    panel.appendChild(h("div", { class: "flex flex-wrap gap-2 items-center" }, [preset, suggested]));
    const curve = h("canvas", { class: "wf-compressor-curve", width: "160", height: "120", style: "border:1px solid #555;margin-left:8px;background:#2a2a2a" });
    const meter = h("div", { class: "wf-gr-meter", style: "width:24px;height:120px;border:1px solid #555;margin-left:4px;position:relative;overflow:hidden;background:#1a1a1a" });
    const meterFill = h("div", { class: "wf-gr-fill", style: "position:absolute;bottom:0;left:0;width:100%;height:0%;background:rgba(255,80,80,.8)" });
    const meterPeak = h("div", { class: "wf-gr-peak", style: "position:absolute;bottom:0;left:0;width:100%;height:2px;background:#fff;opacity:0;transition:opacity .1s" });
    meter.appendChild(meterFill);
    meter.appendChild(meterPeak);
    const row = h("div", { class: "flex items-start gap-2" }, [curve, meter]);

    let peakDb = 0, peakTime = 0;
    function updateMeter(gr) {
      gr = Math.max(0, Math.min(24, Number(gr || 0)));
      meterFill.style.height = (gr / 24 * 100) + "%";
      const now = performance.now();
      if (gr >= peakDb) {
        peakDb = gr;
        peakTime = now;
      } else if (now - peakTime > 3000) {
        peakDb = Math.max(gr, peakDb - (now - peakTime - 3000) * 0.008);
        peakTime = now;
      }
      meterPeak.style.bottom = (peakDb / 24 * 100) + "%";
      meterPeak.style.opacity = peakDb > gr + 0.5 ? "1" : "0";
    }
    updateMeter();
    panel.appendChild(row);
    panel.appendChild(knobs);
    panel.appendChild(history);

    function drawCurve() {
      const ctx = curve.getContext("2d");
      const w = curve.width, hgt = curve.height;
      ctx.clearRect(0,0,w,hgt);
      ctx.fillStyle = "#2a2a2a";
      ctx.fillRect(0,0,w,hgt);
      const thr = comp.thresholdDb, ratio = comp.ratio || 1;
      ctx.strokeStyle = "#6cf";
      ctx.beginPath();
      for (let i = 0; i <= w; i++) {
        const xDb = -60 + (i / w) * 60;
        let yDb = xDb;
        if (xDb < thr) {
          const over = xDb - thr;
          yDb = thr + over / ratio;
        }
        const x = i;
        const y = hgt - ((yDb + 60) / 60) * hgt;
        if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
      }
      ctx.stroke();
    }
    drawCurve();

    const timers = {};
    function debounceCompressor(stem) {
      clearTimeout(timers[stem]);
      timers[stem] = setTimeout(async () => {
        const p = compressorOf(stem);
        if (player) {
          await player.applyCompressor(stem, Object.assign({}, p, { wetPct: p.bypass ? 0 : p.wetPct }));
          const pl = player;
          const lane = pl && pl._lanes ? pl._lanes.find((x) => x.stem === stem) : null;
          if (lane && lane.compressor) {
            comp.reductionDb = lane.compressor.reductionDb || 0;
            updateMeter();
          }
        }
        try { await api(base + "/waveforms/compressor/" + encodeURIComponent(stem), jsonOpts("PUT", Object.assign({}, p))); } catch (_) { /* non-fatal */ }
      }, 200);
    }

    preset.addEventListener("change", () => {
      const picked = preset.value;
      if (picked === "Auto") {
        ensureAudio().then(async (p) => {
          const lane = state.lanes.find((x) => x.stem === stem);
          if (!lane) return;
          // best effort: no decoded buffer reference in UI; skip
        }).catch(() => {});
        comp.preset = picked;
        return;
      }
      if (!(picked in COMP_PRESETS)) return;
      if (comp.thresholdDb !== COMP_DEFAULTS.thresholdDb || comp.wetPct !== 0) {
        if (!window.confirm("Overwrite manual settings?")) { preset.value = comp.preset || ""; return; }
      }
      applyPreset(stem, picked);
    });

    function applyPreset(stemToSet, name) {
      const vals = COMP_PRESETS[name];
      if (!vals) return;
      Object.assign(comp, vals, { preset: name });
      SLIDER_FIELDS.forEach(([cls, field]) => {
        const input = panel.querySelector(".wf-" + cls);
        const valueEl = panel.querySelector(".wf-" + cls + "-value");
        if (input) input.value = String(comp[field]);
        if (valueEl) valueEl.textContent = String(comp[field]);
      });
      if (typeof drawCurve === "function") drawCurve();
      debounceCompressor(stemToSet);
    }

    function positionPanel() {
      const r = toggle.getBoundingClientRect();
      panel.style.left = r.left + "px";
      panel.style.top = (r.bottom + 4) + "px";
    }
    function repositionIfOpen() {
      if (panel.style.display !== "none") positionPanel();
    }
    const onScroll = () => { if (panel.style.display !== "none") requestAnimationFrame(positionPanel); };
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onScroll);
    scroller.addEventListener("scroll", onScroll);
    document.addEventListener("scroll", onScroll, true);
    toggle.addEventListener("click", (ev) => {
      ev.stopPropagation();
      const open = panel.style.display !== "none";
      if (!open) {
        positionPanel();
        panel.style.display = "block";
      } else {
        panel.style.display = "none";
      }
      toggle.textContent = open ? "▸ Compressor" : "▾ Compressor";
      toggle.setAttribute("aria-expanded", open ? "false" : "true");
    });

    return { toggle: toggle, panel: panel };
  }

  // ----------------------------------------------------------------- loading
  function applyData(d) {
    state.source = d.source;
    state.available = d.available_sources || [];
    state.sourceOptions = sourceOptionsOf(d);
    state.duration = d.duration || 0;
    state.bpm = d.bpm;
    state.beats = d.beats || [];
    state.suspects = d.suspects || [];
    state.playbackQuality = d.playback_quality === "full" ? "full" : "preview";
    qualityEl.textContent = state.playbackQuality;
    state.monoPanComp = d.mono_pan_compensation !== false;
    state.locator = clamp(state.locator, 0, Math.max(0, state.beats.length - 1));
    d.lanes.forEach((l) => {
      if (state.stems.indexOf(l.stem) < 0) state.stems.push(l.stem);
    });

    fillSourceSelect(sourceSel, state.source);
    const labelEl = $("wf-source-label");
    if (labelEl) labelEl.textContent = sourceLabel(state.source);

    scroller.textContent = "";
    headersEl.textContent = "";
    headersEl.appendChild(h("div", {
      class: "wf-header-spacer text-xs text-base-content/60 px-2 flex items-end pb-1",
      style: "height:" + RULER_H + "px;box-sizing:border-box", text: "Tracks",
    }));
    rulerCanvas = h("canvas", { id: "wf-ruler", style: "display:block;position:sticky;left:0;cursor:pointer" });
    overlay = h("canvas", {
      id: "wf-overlay", style: "position:absolute;left:0;top:0;pointer-events:none",
    });
    const overlayWrap = h("div", {
      class: "wf-overlay", style: "position:sticky;left:0;width:0;height:0;z-index:3;pointer-events:none",
    }, [overlay]);
    content = h("div", { class: "wf-content", style: "position:relative" }, [overlayWrap, rulerCanvas]);
    scroller.appendChild(content);

    if (isFinite(Number(d.normalize_target_lufs))) targets.lufs = Number(d.normalize_target_lufs);
    if (isFinite(Number(d.normalize_peak_ceiling_db))) targets.ceiling = Number(d.normalize_peak_ceiling_db);

    state.lanes = d.lanes.map((l, idx) => {
        const canvas = h("canvas", {
        class: "wf-lane",
        "data-stem": l.stem,
        style: "display:block;position:sticky;left:0;cursor:" + (state.regionTool ? "crosshair" : "pointer"),
      });
      const mute = laneButton("wf-mute", "M", "Mute " + l.stem, l.stem);
      const solo = laneButton("wf-solo", "S", "Solo " + l.stem, l.stem);
      mute.addEventListener("click", () => toggleStem("muted", l.stem));
      solo.addEventListener("click", () => toggleStem("solo", l.stem));
      const vol = h("input", {
        type: "range", class: "wf-volume range range-xs flex-1 min-w-0", "data-stem": l.stem,
        min: "0", max: String(VOL_MAX), step: "1", value: String(volumeOf(l.stem)),
        "aria-label": "Volume " + l.stem, title: "Volume (double-click to reset)",
      });
      const volLabel = h("span", {
        class: "wf-volume-label text-xs font-mono tabular-nums text-right", "data-stem": l.stem,
        style: "min-width:2.8em", title: "Double-click to reset", text: volumeOf(l.stem) + "%",
      });
      vol.addEventListener("input", () => setVolume(l.stem, Number(vol.value)));
      vol.addEventListener("dblclick", () => setVolume(l.stem, 100));
      const panEl = h("input", {
        type: "range", class: "wf-pan range range-xs flex-1 min-w-0", "data-stem": l.stem,
        min: "-100", max: "100", step: "1", value: String(panOf(l.stem)),
        "aria-label": "Pan " + l.stem, title: "Pan (double-click to center)",
      });
      const panLabel = h("span", {
        class: "wf-pan-label text-xs font-mono tabular-nums text-right", "data-stem": l.stem,
        style: "min-width:2.8em", title: "Double-click to center", text: panText(l.stem),
      });
      panEl.addEventListener("input", () => setPan(l.stem, Number(panEl.value)));
      panEl.addEventListener("dblclick", () => setPan(l.stem, 0));
      panLabel.addEventListener("dblclick", () => setPan(l.stem, 0));
      const norm = h("button", {
        type: "button", class: "wf-normalize btn btn-xs", "data-stem": l.stem,
        "aria-label": "Normalize " + l.stem, style: "padding:0 6px", text: "Norm",
        title: normalizeTitle(l),
      });
      norm.addEventListener("click", () => { normalize(l.stem); });
      const trimEl = h("span", {
        class: "wf-trim text-xs font-mono tabular-nums flex-1 min-w-0 text-right cursor-pointer truncate",
        "data-stem": l.stem, title: "Reset trim", text: trimText(l.stem),
      });
      trimEl.addEventListener("click", () => setTrim(l.stem, 0));
      trimEl.addEventListener("dblclick", () => setTrim(l.stem, 0));
      volLabel.addEventListener("dblclick", () => setVolume(l.stem, 100));
      const compBlock = makeCompressorBlock(l.stem);
      const compToggle = compBlock.toggle;
      const compPanel = compBlock.panel;
      headersEl.appendChild(h("div", {
        class: "wf-header flex flex-col justify-center gap-1 px-2 border-t border-base-300 bg-base-100",
        "data-stem": l.stem, style: "height:" + LANE_H + "px;margin-top:2px;box-sizing:border-box;position:relative",
      }, [
        h("div", { class: "flex items-center gap-1 min-w-0" }, [
          h("span", { class: "wf-name text-xs font-mono flex-1 min-w-0 truncate", title: l.stem, text: l.stem }),
          channelChip(l),
          mute,
          solo,
        ]),
        h("div", { class: "flex items-center gap-1 min-w-0" }, [vol, volLabel]),
        h("div", { class: "flex items-center gap-1 min-w-0" }, [panEl, panLabel]),
        h("div", { class: "flex items-center gap-1 min-w-0" }, [norm, trimEl, compToggle]),
      ]));
      content.appendChild(h("div", { class: "wf-row", style: "margin-top:2px" }, [canvas]));

      const laneObj = {
        stem: l.stem, file: l.file, pps: l.peaks_per_second, levels: buildLevels(l.peaks), canvas: canvas,
        audioUrl: l.audio_url || "", quality: l.audio_quality || state.playbackQuality,
        muteBtn: mute, soloBtn: solo, volInput: vol, volLabel: volLabel,
        panInput: panEl, panLabel: panLabel,
        normBtn: norm, trimEl: trimEl, suggestion: suggestionOf(l),
      };

      return laneObj;

    }).filter(Boolean);
    trackCanvas = h("canvas", {
      id: "wf-regions-track",
      style: "display:block;position:sticky;left:0;cursor:" + (state.regionTool ? "crosshair" : "pointer"),
    });
    trackHeader = h("div", {
      class: "wf-header-regions flex items-center px-2 text-xs font-semibold border-t border-base-300 bg-base-100",
      style: "margin-top:2px;box-sizing:border-box", text: "Regions",
    });
    trackRow = h("div", { class: "wf-row wf-row-regions", style: "margin-top:2px;overflow:hidden" }, [trackCanvas]);
    headersEl.appendChild(trackHeader);
    content.appendChild(trackRow);
    updateTrackLayout();
    syncStemButtons();
    state.lanes.forEach(async (lane) => {
      try {
        const res = await api(base + "/waveforms/compressor/" + encodeURIComponent(lane.stem));
        if (res && res.current && typeof res.current === "object") {
          state.compressor[lane.stem] = Object.assign({}, COMP_DEFAULTS, res.current);
        }
      } catch (_) { /* optional */ }
    });

    if (!state.loaded) {
      state.zoom = fitZoom();
      state.loaded = true;
    }
    state.zoom = clamp(state.zoom, Math.min(fitZoom(), MAX_ZOOM), MAX_ZOOM);
    state.hoverBeat = null;
    layout();
    renderRegionList();
    schedule();
    if (player) player.setBeats(state.beats, BPB);
    updateTransportUI();
    if ($("wf-onsets-toggle").checked) fetchOnsets();
  }

  function laneButton(cls, text, label, stem) {
    return h("button", {
      type: "button", class: cls + " btn btn-xs", "data-stem": stem, "aria-pressed": "false",
      "aria-label": label, title: label, text: text,
      style: "min-width:1.5rem;padding:0 6px",
    });
  }

  function isAudible(stem) {
    const muted = state.muted.indexOf(stem) >= 0;
    if (state.solo.length) return state.solo.indexOf(stem) >= 0 && !muted;
    return !muted;
  }

  // The render payload shared by the project bounce and the region mixdown.
  function buildMix() {
    return state.lanes
      .filter((lane) => isAudible(lane.stem))
      .map((lane) => ({ stem: lane.stem, gain: effectiveGain(lane.stem), pan: panOf(lane.stem) / 100 }));
  }

  function syncStemButtons() {
    state.lanes.forEach((lane) => {
      const m = state.muted.indexOf(lane.stem) >= 0;
      const s = state.solo.indexOf(lane.stem) >= 0;
      lane.muteBtn.setAttribute("aria-pressed", m ? "true" : "false");
      lane.soloBtn.setAttribute("aria-pressed", s ? "true" : "false");
      lane.muteBtn.classList.toggle("btn-warning", m);
      lane.soloBtn.classList.toggle("btn-success", s);
      const vol = volumeOf(lane.stem);
      lane.volInput.value = String(vol);
      lane.volLabel.textContent = vol + "%";
      lane.panInput.value = String(panOf(lane.stem));
      lane.panLabel.textContent = panText(lane.stem);
      lane.trimEl.textContent = trimText(lane.stem);
    });
  }

  function fmtDb(db) {
    const r = Math.round(db * 10) / 10;
    if (r === 0) return "0 dB";
    return (r > 0 ? "+" : "") + r.toFixed(1) + " dB";
  }

  function trimOf(stem) {
    const e = state.trim.find((t) => t.stem === stem);
    return e ? e.db : 0;
  }

  function trimText(stem) {
    return fmtDb(trimOf(stem));
  }

  function effectiveGain(stem) {
    return (volumeOf(stem) / 100) * Math.pow(10, trimOf(stem) / 20);
  }

  function suggestionOf(l) {
    const method = l.normalize_method === "loudness" || l.normalize_method === "peak" ? l.normalize_method : "none";
    const gain = Number(l.normalize_gain_db);
    return {
      method: method, gain: isFinite(gain) ? gain : 0, limited: !!l.normalize_limited,
      lufs: l.lufs, peak: l.peak_db,
      target: Number(targets.lufs), ceiling: Number(targets.ceiling),
    };
  }

  function normalizeTitle(l) {
    const s = suggestionOf(l);
    if (s.method === "none") return "Silent — nothing to normalize";
    const lim = s.limited ? ", limited by the " + fmtNum(s.ceiling) + " dBFS peak ceiling" : "";
    if (s.method === "peak") {
      return "Peak-normalize to " + fmtNum(s.ceiling) + " dBFS (too short/sparse to measure loudness): " +
        fmtDb(s.gain) + lim;
    }
    const measured = typeof s.lufs === "number" ? " (measured " + fmtNum(s.lufs) + " LUFS)" : "";
    return "Normalize to " + fmtNum(s.target) + " LUFS: " + fmtDb(s.gain) + measured + lim;
  }

  function fmtNum(v) {
    return isFinite(v) ? String(Math.round(v * 10) / 10) : "?";
  }

  function setTrim(stem, db) {
    let v = Number(db);
    if (!isFinite(v)) v = 0;
    v = clamp(v, TRIM_MIN, TRIM_MAX);
    const e = state.trim.find((t) => t.stem === stem);
    if (v === 0) state.trim = state.trim.filter((t) => t.stem !== stem);
    else if (e) e.db = v;
    else state.trim.push({ stem: stem, db: v });
    if (player) player.setGain(stem, effectiveGain(stem));
    syncStemButtons();
    saveMix();
  }

  async function normalize(stem, quiet) {
    const lane = state.lanes.find((l) => l.stem === stem);
    if (!lane) return null;
    const s = lane.suggestion;
    if (s.method === "none") {
      if (!quiet) setStatus(stem + " is silent — nothing to normalize");
      return null;
    }
    setTrim(stem, s.gain);
    const applied = trimOf(stem);
    if (!quiet) {
      setStatus("Normalized " + stem + ": " + fmtDb(applied) + " (" + s.method +
        (s.limited ? ", limited by peak" : "") + ")");
    }
    return applied;
  }

  async function normalizeAll() {
    let n = 0;
    for (const lane of state.lanes) {
      if ((await normalize(lane.stem, true)) !== null) n++;
    }
    setStatus(n ? "Normalized " + n + " stem" + (n === 1 ? "" : "s") : "Nothing to normalize");
    return n;
  }

  function resetTrims() {
    state.trim = [];
    if (player) state.stems.forEach((stem) => player.setGain(stem, effectiveGain(stem)));
    syncStemButtons();
    saveMix();
    setStatus("Trims reset");
  }

  const bounceListEl = $("wf-bounce-list");
  const bounceEmptyEl = $("wf-bounce-empty");

  function buildBounceCard(r) {
    const bpmText = (r.bpm != null && isFinite(r.bpm))
      ? (Math.round(r.bpm * 100) / 100).toFixed(2) + " BPM"
      : "— BPM";
    const ver = r.version ? "#" + String(r.version).padStart(3, "0") : r.name;
    const src = r.source_label || "—";
    return h("li", {
      class: "card card-compact bg-base-100 border border-base-300 shadow-sm min-w-0",
    }, [
      h("div", { class: "card-body gap-1" }, [
        h("div", { class: "flex items-center justify-between gap-1 min-w-0" }, [
          h("span", { class: "badge badge-sm badge-outline font-mono shrink-0", text: ver }),
          h("span", { class: "text-xs text-base-content/60 truncate", text: src }),
        ]),
        h("div", { class: "text-xl font-bold tabular-nums py-1", text: bpmText }),
        h("a", {
          href: r.url, download: r.name, class: "btn btn-xs btn-outline w-full",
          title: r.name, text: "↓ Download",
        }),
      ]),
    ]);
  }

  async function loadMixdowns() {
    try {
      const items = await api(base + "/mixdowns");
      if (Array.isArray(items) && items.length) {
        if (bounceEmptyEl) bounceEmptyEl.style.display = "none";
        items.forEach((r) => { if (bounceListEl) bounceListEl.appendChild(buildBounceCard(r)); });
      }
    } catch (_) { /* non-fatal */ }
  }

  function addBounceItem(result) {
    if (!bounceListEl) return;
    if (bounceEmptyEl) bounceEmptyEl.style.display = "none";
    bounceListEl.insertBefore(buildBounceCard(result), bounceListEl.firstChild);
  }

  async function bounceMix() {
    const btn = $("wf-bounce");
    if (btn) btn.disabled = true;
    setStatus("Bouncing mix…");
    try {
      const mix = buildMix();
      if (!mix.length) { setStatus("Nothing audible to bounce.", true); return; }
      const result = await api(
        base + "/waveforms/bounce", jsonOpts("POST", { source: state.source, mix: mix }),
      );
      addBounceItem(result);
      setStatus("Bounced: " + result.name);
    } catch (e) {
      setStatus(e.message, true);
    } finally {
      if (btn) btn.disabled = false;
    }
  }

  function toggleStem(kind, stem) {
    const list = state[kind];
    const i = list.indexOf(stem);
    if (i >= 0) list.splice(i, 1);
    else list.push(stem);
    if (player) {
      if (kind === "muted") player.setMuted(stem, i < 0);
      else player.setSolo(stem, i < 0);
    }
    syncStemButtons();
    saveMix();
    schedule();
  }

  function volumeOf(stem) {
    const e = state.volume.find((v) => v.stem === stem);
    return e ? e.value : 100;
  }

  function setVolume(stem, percent) {
    const v = clamp(Math.round(Number(percent)), 0, VOL_MAX);
    const val = isFinite(v) ? v : 100;
    const e = state.volume.find((x) => x.stem === stem);
    if (e) e.value = val;
    else state.volume.push({ stem: stem, value: val });
    if (player) player.setGain(stem, effectiveGain(stem));
    syncStemButtons();
    saveMix();
  }

  // What the lane auditions: preview audio is always mono, full quality keeps the source channels.
  function channelChip(l) {
    const source = l.channels || 1;
    const channels = l.audio_quality === "preview" ? 1 : source;
    let title;
    if (channels > 2) title = channels + " channels — pan applies to the first two";
    else if (source > 1 && channels === 1) {
      title = "Mono preview of a stereo source — full quality pans the stereo image";
    } else if (channels === 1) title = "Mono source — pan uses equal-power";
    else title = "Stereo source — pan is a balance control";
    return h("span", {
      class: "wf-channels badge badge-xs badge-outline", "data-stem": l.stem, title: title,
      text: channels === 1 ? "mono" : channels === 2 ? "stereo" : channels + "ch",
    });
  }

  function panOf(stem) {
    const e = state.pan.find((p) => p.stem === stem);
    return e ? e.pan : 0;
  }

  function panText(stem) {
    const p = panOf(stem);
    return p === 0 ? "C" : (p < 0 ? "L" : "R") + Math.abs(p);
  }

  function setPan(stem, percent) {
    let v = clamp(Math.round(Number(percent)), -100, 100);
    if (!isFinite(v)) v = 0;
    const e = state.pan.find((p) => p.stem === stem);
    if (v === 0) state.pan = state.pan.filter((p) => p.stem !== stem);
    else if (e) e.pan = v;
    else state.pan.push({ stem: stem, pan: v });
    if (player) player.setPan(stem, v / 100);
    syncStemButtons();
    saveMix();
  }

  function getMix() {
    return {
      muted: state.muted.slice(), solo: state.solo.slice(),
      volume: state.volume.map((v) => ({ stem: v.stem, value: v.value })),
      trim: state.trim.map((t) => ({ stem: t.stem, db: t.db })),
      pan: state.pan.map((p) => ({ stem: p.stem, pan: p.pan })),
    };
  }

  function saveMix() {
    try {
      window.localStorage.setItem(MIX_KEY, JSON.stringify(getMix()));
    } catch (_) { /* storage unavailable */ }
  }

  function restoreMix() {
    try {
      const raw = window.localStorage.getItem(MIX_KEY);
      if (!raw) return;
      const m = JSON.parse(raw);
      if (!m || typeof m !== "object") return;
      const strs = (a) => (Array.isArray(a) ? a.filter((x) => typeof x === "string") : []);
      state.muted = strs(m.muted);
      state.solo = strs(m.solo);
      state.volume = (Array.isArray(m.volume) ? m.volume : [])
        .filter((v) => v && typeof v.stem === "string" && isFinite(Number(v.value)))
        .map((v) => ({ stem: v.stem, value: clamp(Math.round(Number(v.value)), 0, VOL_MAX) }));
      state.trim = (Array.isArray(m.trim) ? m.trim : [])
        .filter((t) => t && typeof t.stem === "string" && isFinite(Number(t.db)) && Number(t.db) !== 0)
        .map((t) => ({ stem: t.stem, db: clamp(Number(t.db), TRIM_MIN, TRIM_MAX) }));
      state.pan = (Array.isArray(m.pan) ? m.pan : [])
        .filter((p) => p && typeof p.stem === "string" && isFinite(Number(p.pan)))
        .map((p) => ({ stem: p.stem, pan: clamp(Math.round(Number(p.pan)), -100, 100) }))
        .filter((p) => p.pan !== 0);
    } catch (_) { /* storage unavailable or corrupt */ }
  }

  async function load(source) {
    const seq = ++loadSeq;
    const target = source || state.source;
    setStatus("Loading waveforms…");
    try {
      const d = await api(base + "/waveforms/data?source=" + encodeURIComponent(target));
      if (seq !== loadSeq) return;
      applyData(d);
      lastGoodSource = state.source;
      rememberSource(state.source);
      setStatus(d.lanes.length ? "" : "No audio files found for this source.");
      return true;
    } catch (e) {
      if (seq !== loadSeq) return false;
      setStatus(e.message, true);
      state.source = lastGoodSource;
      sourceSel.value = lastGoodSource;
      return false;
    }
  }

  function setSource(id) {
    stopPlayback();
    cancelPending();
    return load(id);
  }

  async function loadLocator() {
    try {
      const res = await api(base + "/locator");
      if (res && typeof res.beat === "number" && isFinite(res.beat)) {
        state.locator = clamp(res.beat, 0, Math.max(0, state.beats.length - 1));
      }
    } catch (_) {
      state.locator = 0;
    }
    if (!state.playing) state.playheadSeconds = beatToSeconds(state.locator);
    updateTime(state.playheadSeconds);
    drawOverlay();
  }

  async function loadRegions() {
    try {
      state.regions = await api(base + "/regions");
    } catch (e) {
      setStatus(e.message, true);
    }
  }

  function fetchOnsets() {
    state.lanes.forEach((lane) => {
      const key = state.source + "|" + lane.stem;
      if (state.onsets[key]) return;
      state.onsets[key] = "loading";
      const url = base + "/waveforms/onsets?source=" + encodeURIComponent(state.source) +
        "&stem=" + encodeURIComponent(lane.stem);
      api(url).then((res) => {
        state.onsets[key] = res.onsets || [];
        schedule();
      }).catch((e) => {
        delete state.onsets[key];
        setStatus(e.message, true);
      });
    });
  }

  // ----------------------------------------------------------------- drawing

  function schedule() {
    if (scheduled) return;
    scheduled = true;
    requestAnimationFrame(draw);
  }

  function layout() {
    if (!content) return;
    const w = Math.max(Math.ceil(state.duration * state.zoom) + 1, viewWidth());
    content.style.width = w + "px";
    Array.prototype.forEach.call(content.children, (c) => {
      if (!c.classList.contains("wf-overlay")) c.style.width = w + "px";
    });
  }

  function prepCanvas(canvas, w, hgt) {
    const dpr = window.devicePixelRatio || 1;
    const cw = Math.min(w, Math.floor(MAX_CANVAS / dpr));
    const bw = Math.round(cw * dpr);
    const bh = Math.round(hgt * dpr);
    if (canvas.width !== bw || canvas.height !== bh) {
      canvas.width = bw;
      canvas.height = bh;
    }
    // Always restore CSS size — layout() sets it to the full content width on every zoom change.
    canvas.style.width = cw + "px";
    canvas.style.height = hgt + "px";
    const ctx = canvas.getContext("2d");
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, cw, hgt);
    ctx.fillStyle = colors.bg;
    ctx.fillRect(0, 0, cw, hgt);
    return ctx;
  }

  function lineSteps() {
    const pxBeat = state.zoom * avgInterval();
    let step = 1;
    while (pxBeat * step < 6 && step < 4096) step *= step < BPB ? BPB : 2;
    let label = BPB;
    while (pxBeat * label < 40 && label < 65536) label *= 2;
    return { step: step, label: label, pxBeat: pxBeat };
  }

  function timeStep() {
    const NICE = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5,
                  1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 3600];
    const target = 100 / state.zoom;
    return NICE.find((ts) => ts >= target) || 3600;
  }

  function visibleBeats(sl, vw, fn) {
    const b = state.beats;
    const z = state.zoom;
    const first = Math.max(0, lowerBound(b, (sl - 2) / z));
    for (let i = first; i < b.length; i++) {
      const x = b[i] * z - sl;
      if (x > vw + 2) break;
      fn(i, x);
    }
  }

  function drawWave(ctx, lane, sl, vw) {
    const mid = LANE_H / 2;
    const amp = mid - 3;
    ctx.globalAlpha = 0.3;
    ctx.fillStyle = colors.fg;
    ctx.fillRect(0, Math.floor(mid), vw, 1);
    ctx.globalAlpha = isAudible(lane.stem) ? 1 : 0.3;
    ctx.fillStyle = colors.primary;
    const lvl = pickLevel(lane);
    const data = lvl.data;
    const count = data.length / 2;
    const perSec = lane.pps / lvl.step;
    const z = state.zoom;
    for (let x = 0; x < vw; x++) {
      const i0 = Math.floor(((sl + x) / z) * perSec);
      if (i0 >= count) break;
      const i1 = Math.min(count, Math.max(i0 + 1, Math.ceil(((sl + x + 1) / z) * perSec)));
      let mn = 1;
      let mx = -1;
      for (let i = Math.max(0, i0); i < i1; i++) {
        if (data[2 * i] < mn) mn = data[2 * i];
        if (data[2 * i + 1] > mx) mx = data[2 * i + 1];
      }
      if (mx < mn) continue;
      const y0 = mid - clamp(mx, -1, 1) * amp;
      const y1 = mid - clamp(mn, -1, 1) * amp;
      ctx.fillRect(x, y0, 1, Math.max(1, y1 - y0));
    }
    ctx.globalAlpha = 1;
  }

  function drawBeatLines(ctx, sl, vw) {
    const s = lineSteps();
    visibleBeats(sl, vw, (i, x) => {
      if (i % s.step !== 0) return;
      const heavy = i % BPB === 0;
      ctx.globalAlpha = heavy ? 0.5 : 0.18;
      ctx.fillStyle = colors.fg;
      ctx.fillRect(Math.round(x), 0, 1, LANE_H);
    });
    ctx.globalAlpha = 1;
  }

  function drawSuspects(ctx, sl, vw, top, hgt) {
    if (!$("wf-suspects-toggle").checked) return;
    ctx.globalAlpha = 0.22;
    ctx.fillStyle = colors.warn;
    state.suspects.forEach((s) => {
      const x0 = beatToX(s[0]) - sl;
      const x1 = beatToX(s[1]) - sl;
      if (x1 < 0 || x0 > vw) return;
      ctx.fillRect(x0, top, Math.max(1, x1 - x0), hgt);
    });
    ctx.globalAlpha = 1;
  }

  function drawRegions(ctx, sl, vw, ruler) {
    const top = ruler ? STRIP_Y : 0;
    const hgt = ruler ? RULER_H - STRIP_Y : LANE_H;
    state.regions.forEach((r) => {
      const sp = spanOf(r);
      const x0 = beatToX(sp.a) - sl;
      const x1 = beatToX(sp.b) - sl;
      if (x1 < 0 || x0 > vw) return;
      const sel = r.id === state.selectedId;
      ctx.fillStyle = r.color || colors.primary;
      if (ruler) ctx.globalAlpha = sel ? 0.4 : 0.22;
      else ctx.globalAlpha = state.tint ? (sel ? 0.14 : 0.07) : 0;
      if (ctx.globalAlpha > 0) ctx.fillRect(x0, top, x1 - x0, hgt);
      ctx.globalAlpha = sel ? 1 : 0.7;
      ctx.fillRect(x0, top, 2, hgt);
      ctx.fillRect(x1 - 2, top, 2, hgt);
      if (sel) {
        ctx.fillRect(x0, top, x1 - x0, 2);
        ctx.fillRect(x0, top + hgt - 2, x1 - x0, 2);
      }
      ctx.globalAlpha = 1;
      if (r.analysis_changed) {
        ctx.save();
        ctx.strokeStyle = r.color || colors.primary;
        ctx.lineWidth = 2;
        ctx.setLineDash([5, 3]);
        ctx.strokeRect(x0 + 1, top + 1, Math.max(1, x1 - x0 - 2), hgt - 2);
        ctx.restore();
      }
      if (ruler) {
        ctx.save();
        ctx.beginPath();
        ctx.rect(x0, top, x1 - x0, hgt);
        ctx.clip();
        ctx.fillStyle = colors.fg;
        ctx.font = "11px sans-serif";
        ctx.textBaseline = "middle";
        ctx.fillText(r.name || "", Math.max(x0, 0) + 5, top + hgt / 2 + 1);
        ctx.restore();
      }
    });
  }

  // ----------------------------------------------------------- regions track

  // Greedy interval packing by start beat: overlapping regions land in stacked rows.
  function packRegions() {
    const order = state.regions.slice().sort((a, b) => a.start_beat - b.start_beat || a.end_beat - b.end_beat);
    const ends = [];
    const rows = [];
    order.forEach((r) => {
      let row = ends.findIndex((e) => e <= r.start_beat + 1e-9);
      if (row < 0) {
        row = ends.length;
        ends.push(0);
      }
      ends[row] = r.end_beat;
      rows.push({ id: r.id, row: row });
    });
    return rows;
  }

  function updateTrackLayout() {
    state.regionRows = packRegions();
    const n = Math.max(1, state.regionRows.reduce((m, q) => Math.max(m, q.row + 1), 0));
    trackH = n * ROW_H + TRACK_PAD * 2;
    if (!trackCanvas) return;
    const px = trackH + "px";
    if (trackHeader.style.height !== px) trackHeader.style.height = px;
    if (trackRow.style.height !== px) trackRow.style.height = px;
  }

  function rowOf(id) {
    const q = state.regionRows.find((x) => x.id === id);
    return q ? q.row : 0;
  }

  // Bar rectangle in content (x) / track (y) coordinates.
  function barBox(r) {
    const sp = spanOf(r);
    const x0 = beatToX(sp.a);
    const x1 = beatToX(sp.b);
    return { x: x0, y: TRACK_PAD + rowOf(r.id) * ROW_H, w: Math.max(3, x1 - x0), h: BAR_H };
  }

  function trackHit(x, y) {
    for (let i = state.regions.length - 1; i >= 0; i--) {
      const r = state.regions[i];
      const b = barBox(r);
      if (y < b.y || y > b.y + b.h) continue;
      const ds = Math.abs(x - b.x);
      const de = Math.abs(x - (b.x + b.w));
      if (Math.min(ds, de) <= BEAT_TOL) return { r: r, zone: ds <= de ? "start" : "end" };
      if (x > b.x && x < b.x + b.w) return { r: r, zone: "body" };
    }
    return null;
  }

  function regionTrackRect(id) {
    const r = state.regions.find((x) => x.id === id);
    if (!r || !trackCanvas) return null;
    const b = barBox(r);
    const c = trackCanvas.getBoundingClientRect();
    return { x: c.left + b.x - scroller.scrollLeft, y: c.top + b.y, w: b.w, h: b.h };
  }

  function labelColor(hex) {
    const m = /^#([0-9a-f]{6})$/i.exec(hex || "");
    if (!m) return "#000";
    const v = parseInt(m[1], 16);
    const lin = (c) => {
      const s = c / 255;
      return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
    };
    const lum = 0.2126 * lin((v >> 16) & 255) + 0.7152 * lin((v >> 8) & 255) + 0.0722 * lin(v & 255);
    return lum > 0.4 ? "#000" : "#fff";
  }

  function barPath(ctx, x, y, w, hgt, rad) {
    const r = Math.min(rad, w / 2, hgt / 2);
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.lineTo(x + w - r, y);
    ctx.arcTo(x + w, y, x + w, y + r, r);
    ctx.lineTo(x + w, y + hgt - r);
    ctx.arcTo(x + w, y + hgt, x + w - r, y + hgt, r);
    ctx.lineTo(x + r, y + hgt);
    ctx.arcTo(x, y + hgt, x, y + hgt - r, r);
    ctx.lineTo(x, y + r);
    ctx.arcTo(x, y, x + r, y, r);
    ctx.closePath();
  }

  function drawTrack(ctx, sl, vw) {
    ctx.globalAlpha = 0.1;
    ctx.fillStyle = colors.fg;
    const s = lineSteps();
    visibleBeats(sl, vw, (i, x) => {
      if (i % s.step === 0 && i % BPB === 0) ctx.fillRect(Math.round(x), 0, 1, trackH);
    });
    ctx.globalAlpha = 1;
    const rp = state.regionPlay;
    state.regions.forEach((r) => {
      const b = barBox(r);
      const x = b.x - sl;
      if (x + b.w < 0 || x > vw) return;
      const sel = r.id === state.selectedId;
      const col = r.color || colors.primary;
      barPath(ctx, x, b.y, b.w, b.h, 5);
      ctx.fillStyle = col;
      ctx.globalAlpha = sel ? 1 : 0.82;
      ctx.fill();
      ctx.globalAlpha = 1;
      const txt = labelColor(col);
      if (sel) {
        ctx.save();
        barPath(ctx, x, b.y, b.w, b.h, 5);
        ctx.strokeStyle = colors.fg;
        ctx.lineWidth = 2;
        ctx.stroke();
        ctx.restore();
      }
      if (r.analysis_changed) {
        ctx.save();
        barPath(ctx, x + 1.5, b.y + 1.5, Math.max(1, b.w - 3), b.h - 3, 4);
        ctx.strokeStyle = txt;
        ctx.lineWidth = 1.5;
        ctx.setLineDash([4, 3]);
        ctx.stroke();
        ctx.restore();
      }
      ctx.save();
      barPath(ctx, x, b.y, b.w, b.h, 5);
      ctx.clip();
      ctx.fillStyle = txt;
      ctx.font = "11px sans-serif";
      ctx.textBaseline = "middle";
      const cy = b.y + b.h / 2;
      let tx = Math.max(x, 0) + 6;
      if (rp && rp.id === r.id && state.playing) {
        ctx.fillRect(tx, cy - 4, 8, 8);
        tx += 13;
      }
      ctx.fillText(r.name || "", tx, cy + 0.5);
      if (r.loop) {
        ctx.font = "13px sans-serif";
        ctx.textAlign = "right";
        ctx.fillText("↻", Math.min(x + b.w, vw) - 5, cy + 0.5);
      }
      ctx.restore();
    });
    drawPreview(ctx, sl, 0, trackH);
  }

  function previewRange() {
    if (state.drag && state.drag.moved) return { a: state.drag.startBeat, b: state.drag.curBeat };
    if (state.pendingStart !== null) {
      const hb = state.hoverBeat === null ? state.pendingStart : state.hoverBeat;
      return { a: state.pendingStart, b: hb };
    }
    return null;
  }

  function drawPreview(ctx, sl, top, hgt) {
    const pr = previewRange();
    if (!pr) return;
    const xa = beatToX(pr.a) - sl;
    const xb = beatToX(pr.b) - sl;
    ctx.fillStyle = colors.accent;
    ctx.globalAlpha = 0.18;
    ctx.fillRect(Math.min(xa, xb), top, Math.abs(xb - xa), hgt);
    ctx.globalAlpha = 1;
    ctx.fillRect(xa - 1, top, 2, hgt);
    if (pr.b !== pr.a) {
      ctx.globalAlpha = 0.6;
      ctx.fillRect(xb - 1, top, 2, hgt);
      ctx.globalAlpha = 1;
    }
    ctx.beginPath();
    ctx.moveTo(xa - 1, top);
    ctx.lineTo(xa + 9, top);
    ctx.lineTo(xa - 1, top + 10);
    ctx.fill();
  }

  function drawOnsets(ctx, lane, sl, vw) {
    const list = state.onsets[state.source + "|" + lane.stem];
    if (!$("wf-onsets-toggle").checked || !Array.isArray(list)) return;
    const z = state.zoom;
    ctx.fillStyle = colors.accent;
    ctx.globalAlpha = 0.9;
    for (let i = Math.max(0, lowerBound(list, (sl - 2) / z)); i < list.length; i++) {
      const x = list[i] * z - sl;
      if (x > vw + 2) break;
      ctx.fillRect(Math.round(x), 0, 1, 9);
      ctx.fillRect(Math.round(x), LANE_H - 9, 1, 9);
    }
    ctx.globalAlpha = 1;
  }

  function drawRuler(ctx, sl, vw) {
    const z = state.zoom;
    // -- time row (y = 0 .. TIME_ROW_H) ----------------------------------
    const ts = timeStep();
    const endSec = (sl + vw) / z;
    let t = Math.ceil(sl / z / ts - 1e-9) * ts;
    ctx.fillStyle = colors.fg;
    ctx.font = "10px sans-serif";
    ctx.textBaseline = "alphabetic";
    while (t <= endSec + ts * 1e-6) {
      const x = Math.round(t * z - sl);
      if (x >= 0 && x <= vw) {
        ctx.globalAlpha = 0.7;
        ctx.fillRect(x, TIME_ROW_H - 5, 1, 5);
        ctx.globalAlpha = 0.9;
        if (x + 3 < vw) ctx.fillText(fmtRulerTime(t, ts), x + 3, TIME_ROW_H - 2);
      }
      t = Math.round((t + ts) / ts) * ts;
    }
    ctx.globalAlpha = 0.15;
    ctx.fillRect(0, TIME_ROW_H, vw, 1);
    // -- beat row (y = TIME_ROW_H .. STRIP_Y) ----------------------------
    const s = lineSteps();
    ctx.font = "11px sans-serif";
    ctx.textBaseline = "alphabetic";
    visibleBeats(sl, vw, (i, x) => {
      const heavy = i % BPB === 0;
      if (i % s.step !== 0 && !(heavy && i % s.label === 0)) return;
      ctx.globalAlpha = heavy ? 0.85 : 0.55;
      const tickTop = heavy ? TIME_ROW_H + 14 : TIME_ROW_H + 21;
      ctx.fillRect(Math.round(x), tickTop, 1, STRIP_Y - tickTop);
      if (i % s.label === 0) {
        ctx.globalAlpha = 0.9;
        ctx.fillText(String(i / BPB + 1), Math.round(x) + 3, TIME_ROW_H + 12);
      }
    });
    ctx.globalAlpha = 0.25;
    ctx.fillRect(0, STRIP_Y - 1, vw, 1);
    ctx.globalAlpha = 1;
    drawSuspects(ctx, sl, vw, 0, STRIP_Y);
    drawRegions(ctx, sl, vw, true);
    drawPreview(ctx, sl, 0, RULER_H);
  }

  function draw() {
    scheduled = false;
    if (!content || !root.isConnected) return;
    const sl = scroller.scrollLeft;
    const vw = Math.min(viewWidth(), Math.floor(MAX_CANVAS / (window.devicePixelRatio || 1)));
    drawRuler(prepCanvas(rulerCanvas, vw, RULER_H), sl, vw);
    state.lanes.forEach((lane) => {
      if (!lane.canvas) return;
      const ctx = prepCanvas(lane.canvas, vw, LANE_H);
      drawWave(ctx, lane, sl, vw);
      drawBeatLines(ctx, sl, vw);
      drawSuspects(ctx, sl, vw, 0, LANE_H);
      drawRegions(ctx, sl, vw, false);
      drawOnsets(ctx, lane, sl, vw);
      drawPreview(ctx, sl, 0, LANE_H);
    });
    updateTrackLayout();
    drawTrack(prepCanvas(trackCanvas, vw, trackH), sl, vw);
    drawOverlay();
  }

  function drawOverlay() {
    if (!overlay || !content) return;
    const dpr = window.devicePixelRatio || 1;
    const sl = scroller.scrollLeft;
    const vw = Math.min(viewWidth(), Math.floor(MAX_CANVAS / dpr));
    const hgt = RULER_H + state.lanes.length * (LANE_H + 2) + trackH + 2;
    const bw = Math.round(vw * dpr);
    const bh = Math.round(hgt * dpr);
    if (overlay.width !== bw || overlay.height !== bh) {
      overlay.width = bw;
      overlay.height = bh;
      overlay.style.width = vw + "px";
      overlay.style.height = hgt + "px";
    }
    const ctx = overlay.getContext("2d");
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, vw, hgt);
    const lx = locatorToX() - sl;
    if (lx >= -10 && lx <= vw + 10) {
      ctx.fillStyle = colors.fg;
      ctx.globalAlpha = 0.9;
      ctx.fillRect(Math.round(lx) - 1, 0, 2, hgt);
      ctx.beginPath();
      ctx.moveTo(Math.round(lx) - 1, 0);
      ctx.lineTo(Math.round(lx) + 10, 0);
      ctx.lineTo(Math.round(lx) + 10, 8);
      ctx.lineTo(Math.round(lx) - 1, 12);
      ctx.fill();
      ctx.globalAlpha = 1;
    }
    if (state.playing || state.playheadShown) {
      const px = state.playheadSeconds * state.zoom - sl;
      if (px >= -2 && px <= vw + 2) {
        ctx.fillStyle = colors.play;
        ctx.fillRect(Math.round(px), 0, 1, hgt);
        ctx.beginPath();
        ctx.moveTo(Math.round(px) - 4, 0);
        ctx.lineTo(Math.round(px) + 5, 0);
        ctx.lineTo(Math.round(px) + 0.5, 7);
        ctx.fill();
      }
    }
  }

  // --------------------------------------------------------- locator / transport

  function updateTime(sec) {
    const beat = Math.floor(secondsToBeat(sec) + 1e-6);
    const txt = fmtTime(sec) + " · " + fmtBeat(beat);
    if (timeEl.textContent !== txt) timeEl.textContent = txt;
  }

  function updateTransportUI() {
    playBtn.textContent = state.playing ? "⏸" : "▶";
    playBtn.setAttribute("aria-label", state.playing ? "Pause" : "Play");
    playBtn.disabled = audioBusy;
    const rp = state.regionPlay;
    Array.prototype.forEach.call(listEl.querySelectorAll(".region-play"), (btn) => {
      const on = !!rp && state.playing && btn.dataset.regionId === rp.id;
      btn.textContent = on ? "⏹" : "▶ Play";
      btn.setAttribute("aria-label", on ? "Stop region" : "Play region");
      btn.setAttribute("aria-pressed", on ? "true" : "false");
    });
  }

  function persistLocator() {
    return new Promise((resolve) => {
      locWaiters.push(resolve);
      clearTimeout(locTimer);
      locTimer = setTimeout(async () => {
        const waiters = locWaiters;
        locWaiters = [];
        try {
          const res = await api(base + "/locator", jsonOpts("PUT", { beat: state.locator }));
          if (res && typeof res.beat === "number" && res.beat !== state.locator && !state.playing) {
            state.locator = res.beat;
            drawOverlay();
          }
        } catch (e) {
          setStatus(e.message, true);
        }
        waiters.forEach((r) => r());
      }, LOCATOR_DEBOUNCE_MS);
    });
  }

  function autoScroll(left) {
    const before = scroller.scrollLeft;
    autoScrollUntil = performance.now() + 150;
    scroller.scrollLeft = Math.max(0, left);
    if (scroller.scrollLeft === before) autoScrollUntil = 0;
  }

  function revealSeconds(sec) {
    const x = sec * state.zoom;
    const sl = scroller.scrollLeft;
    if (x < sl || x > sl + viewWidth()) autoScroll(x - viewWidth() * 0.1);
  }

  function setLocator(beat) {
    const max = Math.max(0, state.beats.length - 1);
    state.locator = clamp(Number.isFinite(beat) ? beat : 0, 0, max);
    const sec = beatToSeconds(state.locator);
    if (state.playing && player) {
      const rp = state.regionPlay;
      if (rp && !rp.loop && (sec < rp.start || sec > rp.end)) state.regionPlay = null;
      player.seek(sec);
      state.playheadSeconds = sec;
    } else {
      state.playheadShown = false;
      state.playheadSeconds = sec;
    }
    updateTime(state.playheadSeconds);
    updateTransportUI();
    drawOverlay();
    return persistLocator();
  }

  function followPlayhead(sec) {
    if (!$("wf-follow").checked || performance.now() < followPausedUntil) return;
    const x = sec * state.zoom;
    const sl = scroller.scrollLeft;
    const vw = viewWidth();
    if (x < sl || x > sl + vw * 0.92) autoScroll(x - vw * 0.08);
  }

  function getPlayer() {
    if (player) return player;
    if (!window.WaveformPlayer) {
      setStatus("The audio engine could not be loaded.", true);
      return null;
    }
    player = new window.WaveformPlayer({
      onState: onPlayerState,
      onTick: onPlayerTick,
      onError: (msg) => { audioErrored = true; setStatus(String(msg), true); },
      onProgress: (done, total) => setStatus("Loading audio… " + done + "/" + total),
    });
    player.setMetronome($("wf-metronome").checked);
    player.setBeats(state.beats, BPB);
    syncPlayerMix();
    return player;
  }

  function onPlayerState(st) {
    state.playing = st === "playing";
    if (!state.playing && st !== "loading") {
      state.regionPlay = null;
      if (st === "paused" && player) {
        state.playheadShown = true;
        state.playheadSeconds = holdAt !== null ? holdAt : player.position();
      } else if (st === "ready" || st === "idle") {
        state.playheadShown = false;
        state.playheadSeconds = beatToSeconds(state.locator);
      }
      holdAt = null;
    }
    updateTransportUI();
    updateTime(state.playheadSeconds);
    drawOverlay();
  }

  function onPlayerTick(sec) {
    const rp = state.regionPlay;
    if (rp && !rp.loop && sec >= rp.end - 0.001) {
      holdAt = rp.end;
      player.pause();
      state.playheadSeconds = rp.end;
      state.playheadShown = true;
      holdAt = null;
      state.playing = false;
      state.regionPlay = null;
      updateTransportUI();
      updateTime(rp.end);
      drawOverlay();
      return;
    }
    state.playheadSeconds = sec;
    state.playheadShown = true;
    followPlayhead(sec);
    updateTime(sec);
    drawOverlay();
  }

  function syncPlayerMix() {
    player.setMonoCompensation(state.monoPanComp !== false);
    state.stems.forEach((stem) => {
      player.setMuted(stem, state.muted.indexOf(stem) >= 0);
      player.setSolo(stem, state.solo.indexOf(stem) >= 0);
      player.setGain(stem, effectiveGain(stem));
      player.setPan(stem, panOf(stem) / 100);
    });
  }

  async function ensureAudio() {
    while (audioLoading) {
      try { await audioLoading; } catch (_) { /* reported by the loader */ }
    }
    const p = getPlayer();
    if (!p) throw new Error("The audio engine could not be loaded.");
    const lanes = state.lanes.filter((l) => l.audioUrl).map((l) => (
      { stem: l.stem, url: l.audioUrl, quality: l.quality }
    ));
    if (!lanes.length) throw new Error("No audio files found for this source.");
    const key = lanes.map((l) => l.url).join("|");
    if (state.audioKey === key) return p;
    audioErrored = false;
    setStatus("Loading audio…");
    audioLoading = p.load(lanes).then(() => {
      state.audioKey = key;
      syncPlayerMix();
      p.setBeats(state.beats, BPB);
      if (!audioErrored) setStatus("");
    }).finally(() => { audioLoading = null; });
    await audioLoading;
    return p;
  }

  async function startPlayback(startSec, loop, regionId) {
    if (audioBusy) return;
    audioBusy = true;
    updateTransportUI();
    const src = state.source;
    try {
      const p = await ensureAudio();
      if (state.source !== src) return;
      if (state.playing) p.pause();
      holdAt = null;
      p.play(startSec, loop);
      state.regionPlay = regionId ? {
        id: regionId, start: loop ? loop.start : startSec, end: regionEnd(regionId), loop: !!loop,
      } : null;
      state.playheadSeconds = startSec;
      state.playheadShown = true;
    } catch (e) {
      setStatus(e.message, true);
    } finally {
      audioBusy = false;
      updateTransportUI();
      drawOverlay();
    }
  }

  function regionEnd(id) {
    const r = state.regions.find((x) => x.id === id);
    return r ? beatToSeconds(r.end_beat) : 0;
  }

  function pausePlayback() {
    if (!player) return;
    player.pause();
    state.playing = false;
    state.regionPlay = null;
    state.playheadShown = true;
    state.playheadSeconds = player.position();
    updateTransportUI();
    updateTime(state.playheadSeconds);
    drawOverlay();
  }

  function stopRegionPlayback() {
    pausePlayback();
  }

  function stopPlayback() {
    if (player) player.stop();
    state.playing = false;
    state.regionPlay = null;
    state.playheadShown = false;
    state.playheadSeconds = beatToSeconds(state.locator);
    updateTransportUI();
    updateTime(state.playheadSeconds);
    drawOverlay();
  }

  function stopEverything() {
    const pos = player && state.playing ? player.position() : state.playheadSeconds;
    if (window.WaveformPlayer) window.WaveformPlayer.stopAll();
    state.playing = false;
    state.regionPlay = null;
    state.playheadShown = true;
    state.playheadSeconds = pos;
    updateTransportUI();
    updateTime(pos);
    drawOverlay();
  }

  function togglePlay() {
    if (audioBusy) return;
    const any = window.WaveformPlayer && window.WaveformPlayer.anyPlaying();
    if (any || state.playing) stopEverything();
    else startPlayback(beatToSeconds(state.locator), null, null);
  }

  function regionLoop(r) {
    return r.loop ? { start: beatToSeconds(r.start_beat), end: beatToSeconds(r.end_beat) } : null;
  }

  function playRegion(id) {
    const r = state.regions.find((x) => x.id === id);
    if (!r) return Promise.resolve();
    if (state.regionPlay && state.regionPlay.id === id && state.playing) {
      stopRegionPlayback();
      return Promise.resolve();
    }
    return startPlayback(beatToSeconds(r.start_beat), regionLoop(r), id);
  }

  function restartRegion(r) {
    const start = beatToSeconds(r.start_beat);
    const end = beatToSeconds(r.end_beat);
    const pos = clamp(player.position(), start, Math.max(start, end - 0.001));
    const loop = regionLoop(r);
    player.pause();
    player.play(pos, loop);
    state.regionPlay = { id: r.id, start: beatToSeconds(r.start_beat), end: end, loop: !!loop };
    state.playing = true;
    updateTransportUI();
  }

  function setRegionTool(on) {
    state.regionTool = on;
    const btn = $("wf-region-tool");
    btn.setAttribute("aria-pressed", on ? "true" : "false");
    btn.classList.toggle("btn-primary", on);
    root.dataset.regionTool = on ? "on" : "off";
    if (!on) cancelPending();
    state.lanes.forEach((l) => { l.canvas.style.cursor = on ? "crosshair" : "pointer"; });
    if (trackCanvas) trackCanvas.style.cursor = on ? "crosshair" : "pointer";
  }

  // -------------------------------------------------------------------- zoom

  function setZoom(z, anchorPx) {
    const lo = Math.min(fitZoom(), MAX_ZOOM);
    const nz = clamp(z, lo, MAX_ZOOM);
    const t = (scroller.scrollLeft + anchorPx) / state.zoom;
    state.zoom = nz;
    layout();
    scroller.scrollLeft = Math.max(0, t * nz - anchorPx);
    schedule();
  }

  function zoomBy(f) {
    setZoom(state.zoom * f, viewWidth() / 2);
  }

  function fit() {
    state.zoom = fitZoom();
    layout();
    scroller.scrollLeft = 0;
    schedule();
  }

  // ----------------------------------------------------------------- regions

  function regionAt(x) {
    const t = x;
    for (let i = state.regions.length - 1; i >= 0; i--) {
      const r = state.regions[i];
      const x0 = beatToX(r.start_beat);
      const x1 = beatToX(r.end_beat);
      const inset = x1 - x0 > 2 * BEAT_TOL + 2 ? BEAT_TOL : 0;
      if (t >= x0 + inset && t <= x1 - inset) return r;
    }
    return null;
  }

  function selectRegion(id, noScroll) {
    state.selectedId = id;
    updateSelectionUI(!noScroll);
    schedule();
  }

  function updateSelectionUI(scrollTo) {
    Array.prototype.forEach.call(listEl.children, (li) => {
      const on = li.dataset.regionId === state.selectedId;
      li.classList.toggle("ring-2", on);
      li.classList.toggle("ring-primary", on);
      li.dataset.selected = on ? "true" : "false";
      if (on && scrollTo) li.scrollIntoView({ block: "nearest" });
    });
  }

  function cancelPending() {
    state.pendingStart = null;
    state.hoverBeat = null;
    state.drag = null;
    delete root.dataset.pending;
    schedule();
  }

  function startPending(b) {
    state.pendingStart = b;
    state.hoverBeat = b;
    root.dataset.pending = String(b);
    setStatus("Start set at " + fmtBeat(b) + ". Click an end beat (Esc cancels).");
    schedule();
  }

  function completePending(b) {
    const a = state.pendingStart;
    if (Math.abs(b - a) < MIN_SPAN) {
      setStatus("Pick a different beat for the end (Esc cancels).");
      return Promise.resolve(null);
    }
    cancelPending();
    return createRegion(a, b);
  }

  async function createRegion(startBeat, endBeat) {
    let a = round3(Number(startBeat));
    let b = round3(Number(endBeat));
    if (a > b) [a, b] = [b, a];
    if (!(b - a >= MIN_SPAN - 1e-9)) {
      setStatus("A region needs two different beats.", true);
      return null;
    }
    try {
      const r = await api(base + "/regions", jsonOpts("POST", { start_beat: a, end_beat: b }));
      state.regions.push(r);
      state.selectedId = r.id;
      renderRegionList();
      updateSelectionUI(true);
      schedule();
      setStatus("Region " + fmtBeat(a) + " – " + fmtBeat(b) + " created.");
      return r;
    } catch (e) {
      setStatus(e.message, true);
      return null;
    }
  }

  async function saveRegion(r) {
    const body = {
      name: r.name, color: r.color, start_beat: r.start_beat, end_beat: r.end_beat,
      loop: r.loop, stems: r.stems,
    };
    try {
      Object.assign(r, await api(base + "/regions/" + r.id, jsonOpts("PUT", body)));
      setStatus("");
      refreshItem(r);
    } catch (e) {
      setStatus(e.message, true);
    }
    schedule();
  }

  async function updateRegion(id, patch) {
    const r = state.regions.find((x) => x.id === id);
    if (!r) return null;
    const body = {
      name: r.name, color: r.color, start_beat: r.start_beat, end_beat: r.end_beat,
      loop: r.loop, stems: r.stems,
    };
    if (patch && patch.start_beat !== undefined) body.start_beat = round3(Number(patch.start_beat));
    if (patch && patch.end_beat !== undefined) body.end_beat = round3(Number(patch.end_beat));
    try {
      Object.assign(r, await api(base + "/regions/" + r.id, jsonOpts("PUT", body)));
      setStatus("");
      refreshItem(r);
      if (state.regionPlay && state.regionPlay.id === r.id && state.playing && player) restartRegion(r);
      schedule();
      return r;
    } catch (e) {
      setStatus(e.message, true);
      schedule();
      return null;
    }
  }

  async function resolveRegion(r, mode) {
    try {
      Object.assign(r, await api(base + "/regions/" + r.id + "/resolve", jsonOpts("POST", { mode: mode })));
      setStatus("");
      renderRegionList();
    } catch (e) {
      setStatus(e.message, true);
    }
    schedule();
  }

  async function deleteRegion(r) {
    try {
      await api(base + "/regions/" + r.id, { method: "DELETE" });
      if (state.regionPlay && state.regionPlay.id === r.id) stopRegionPlayback();
      state.regions = state.regions.filter((x) => x.id !== r.id);
      delete state.exports[r.id];
      if (state.selectedId === r.id) state.selectedId = null;
      renderRegionList();
      schedule();
      setStatus("");
    } catch (e) {
      setStatus(e.message, true);
    }
  }

  function renderFiles(box, id) {
    box.textContent = "";
    const res = state.exports[id];
    if (!res || !res.files || !res.files.length) return;
    const manifests = res.manifests || [];
    res.files.forEach((f, i) => {
      const row = h("div", { class: "flex flex-wrap items-center gap-x-2" }, [
        h("a", { href: f.url, text: f.name, class: "link link-primary text-xs break-all" }),
      ]);
      const stem = f.name.replace(/\.wav$/i, "");
      const mf = manifests.find((m) => m.name === stem + ".json") || manifests[i];
      if (mf) {
        row.appendChild(h("a", {
          href: mf.url, text: "manifest", title: mf.name, class: "region-manifest link text-xs",
        }));
      }
      box.appendChild(row);
    });
    (res.warnings || []).forEach((w) => {
      box.appendChild(h("div", { class: "region-warnings text-warning text-xs break-all", text: w }));
    });
    box.appendChild(h("a", {
      href: base + "/outputs", text: "View in Outputs", class: "link text-xs block mt-1",
    }));
  }

  function fillMeta(li, r) {
    const meta = li.querySelector(".region-meta");
    const rangeEl = li.querySelector(".region-range");
    if (rangeEl) rangeEl.textContent = fmtSpanLabel(r);
    if (!meta) return;
    meta.textContent = "";
    const tl = regionTimeline(r);
    const tc = tl
      ? tl.start_timecode + " – " + tl.end_timecode + " · " + Number(tl.duration_seconds).toFixed(3) + " s"
      : "—";
    const smp = tl ? tl.start_sample + " – " + tl.end_sample + " @ " + tl.sample_rate + " Hz" : "—";
    meta.appendChild(h("span", { class: "region-timecode break-words", text: tc }));
    meta.appendChild(h("span", { class: "region-samples break-words", text: smp }));
    if (r.analysis_changed) {
      const resnap = h("button", {
        type: "button", class: "region-resnap btn btn-xs btn-warning", text: "Re-snap to original time",
      });
      const keep = h("button", {
        type: "button", class: "region-keep btn btn-xs btn-outline", text: "Keep beat positions",
      });
      resnap.addEventListener("click", () => { resnap.disabled = true; keep.disabled = true; resolveRegion(r, "resnap"); });
      keep.addEventListener("click", () => { resnap.disabled = true; keep.disabled = true; resolveRegion(r, "keep"); });
      meta.appendChild(h("div", { class: "flex flex-col gap-1 font-sans" }, [
        h("span", { class: "region-changed text-warning", text: "Beat grid changed since this region was set" }),
        h("div", { class: "flex flex-wrap gap-2" }, [resnap, keep]),
      ]));
    }
  }

  function refreshItem(r) {
    const li = Array.prototype.find.call(listEl.children, (x) => x.dataset.regionId === r.id);
    if (li) fillMeta(li, r);
  }

  // Singleton download dialog — rebuilt each time it's opened for a region.
  function showDownloadDialog(r, filesEl) {
    let dlg = document.getElementById("wf-dl-dialog");
    if (!dlg) {
      dlg = document.createElement("dialog");
      dlg.id = "wf-dl-dialog";
      dlg.className = "modal";
      document.body.appendChild(dlg);
    }
    dlg.textContent = "";

    const typeStems = h("input", { type: "radio", name: "wf-dl-type", value: "stems", class: "radio radio-xs" });
    const typeMix   = h("input", { type: "radio", name: "wf-dl-type", value: "mix",   class: "radio radio-xs" });
    typeStems.checked = true;

    const srcSel = h("select", { class: "select select-bordered select-sm w-full" });
    fillSourceSelect(srcSel, state.source);

    const repsInput = h("input", {
      type: "number", class: "input input-bordered input-sm w-20",
      min: "1", max: "32", step: "1", value: "4",
    });
    const repsRow = h("div", { class: "flex items-center gap-3", style: r.loop ? "" : "display:none" }, [
      h("span", { class: "text-sm font-medium", text: "Repetitions" }),
      repsInput,
      h("span", { class: "text-sm opacity-60", text: "×" }),
    ]);

    const embedCb = h("input", { type: "checkbox", class: "checkbox checkbox-sm", checked: savedEmbed() });

    const cancelBtn = h("button", { type: "button", class: "btn", text: "Cancel" });
    cancelBtn.addEventListener("click", () => dlg.close());

    const dlBtn = h("button", { type: "button", class: "btn btn-primary", text: "Download" });
    dlBtn.addEventListener("click", async () => {
      dlBtn.disabled = true;
      cancelBtn.disabled = true;
      const loopCount = r.loop ? Math.max(1, Math.min(32, parseInt(repsInput.value, 10) || 1)) : 1;
      const embedMarkers = embedCb.checked;
      rememberEmbed(embedMarkers);
      filesEl.textContent = "";
      try {
        if (typeStems.checked) {
          state.exports[r.id] = await api(
            base + "/regions/" + r.id + "/export",
            jsonOpts("POST", { source: srcSel.value, stems: r.stems || [], embed_markers: embedMarkers, loop_count: loopCount }),
          );
          setStatus("Exported " + state.exports[r.id].files.length + " file(s).");
        } else {
          const mix = buildMix();
          if (!mix.length) { setStatus("Nothing audible to mix down.", true); dlBtn.disabled = false; cancelBtn.disabled = false; return; }
          state.exports[r.id] = await api(
            base + "/regions/" + r.id + "/mixdown",
            jsonOpts("POST", { source: srcSel.value, mix, embed_markers: embedMarkers, loop_count: loopCount }),
          );
          setStatus("Mixdown exported.");
        }
        renderFiles(filesEl, r.id);
        dlg.close();
      } catch (e) {
        filesEl.appendChild(h("div", { class: "text-error text-xs", text: e.message }));
        setStatus(e.message, true);
        dlg.close();
      } finally {
        dlBtn.disabled = false;
        cancelBtn.disabled = false;
      }
    });

    const box = h("div", { class: "modal-box flex flex-col gap-4" }, [
      h("h3", { class: "font-bold text-base", text: "Download · " + (r.name || "Region") }),
      h("div", { class: "flex flex-col gap-1" }, [
        h("span", { class: "text-sm font-medium", text: "Type" }),
        h("div", { class: "flex gap-4 mt-1" }, [
          h("label", { class: "flex items-center gap-2 cursor-pointer text-sm" }, [typeStems, h("span", { text: "Stems" })]),
          h("label", { class: "flex items-center gap-2 cursor-pointer text-sm" }, [typeMix,   h("span", { text: "Mixdown" })]),
        ]),
      ]),
      h("div", { class: "flex flex-col gap-1" }, [
        h("span", { class: "text-sm font-medium", text: "Source" }),
        srcSel,
      ]),
      repsRow,
      h("label", { class: "flex items-center gap-2 cursor-pointer text-sm" }, [
        embedCb, h("span", { text: "Embed markers" }),
      ]),
      h("div", { class: "modal-action mt-0" }, [cancelBtn, dlBtn]),
    ]);
    const backdrop = document.createElement("form");
    backdrop.method = "dialog";
    backdrop.className = "modal-backdrop";
    backdrop.appendChild(h("button", { text: "close" }));
    dlg.appendChild(box);
    dlg.appendChild(backdrop);
    dlg.showModal();
  }

  function buildItem(r) {
    const li = h("li", {
      class: "rounded-box border border-base-300 bg-base-100 flex flex-col overflow-hidden",
      "data-region-id": r.id,
    });

    // ── header ────────────────────────────────────────────────────────────
    const color = h("input", {
      type: "color", class: "region-color w-7 h-7 shrink-0 p-0 border-0 bg-transparent cursor-pointer rounded",
      value: /^#[0-9a-fA-F]{6}$/.test(r.color) ? r.color : "#888888", "aria-label": "Region colour",
    });
    color.addEventListener("input", () => { r.color = color.value; schedule(); });
    color.addEventListener("change", () => { r.color = color.value; saveRegion(r); });
    const name = h("input", {
      type: "text", value: r.name, "aria-label": "Region name",
      class: "region-name input input-bordered input-sm flex-1 min-w-0",
    });
    name.addEventListener("change", () => { r.name = name.value; saveRegion(r); });
    const playRegionBtn = h("button", {
      type: "button", class: "region-play btn btn-sm btn-ghost", "data-region-id": r.id,
      "aria-label": "Play region", title: "Play region", text: "▶",
    });
    playRegionBtn.addEventListener("click", () => playRegion(r.id));
    const del = h("button", {
      type: "button", class: "region-delete btn btn-sm btn-ghost text-error",
      "aria-label": "Delete region", title: "Delete region", text: "✕",
    });
    del.addEventListener("click", () => deleteRegion(r));
    li.appendChild(h("div", {
      class: "flex items-center gap-2 px-3 py-2 border-b border-base-300 bg-base-200/40",
    }, [color, name, playRegionBtn, del]));

    // ── body ──────────────────────────────────────────────────────────────
    const range = h("span", { class: "region-range badge badge-sm font-mono shrink-0", text: fmtSpanLabel(r) });
    const loop = h("input", { type: "checkbox", class: "region-loop checkbox checkbox-xs", checked: !!r.loop });
    loop.addEventListener("change", () => {
      r.loop = loop.checked;
      saveRegion(r);
      if (state.regionPlay && state.regionPlay.id === r.id && state.playing) restartRegion(r);
    });

    const stemBox = h("div", { class: "flex flex-wrap gap-x-3 gap-y-1", title: "None checked = all stems exported" });
    state.stems.forEach((stem) => {
      const cb = h("input", {
        type: "checkbox", class: "region-stem checkbox checkbox-xs", value: stem,
        checked: (r.stems || []).indexOf(stem) >= 0, "data-stem": stem,
      });
      cb.addEventListener("change", () => {
        r.stems = Array.prototype.filter.call(stemBox.querySelectorAll(".region-stem"), (c) => c.checked)
          .map((c) => c.value);
        saveRegion(r);
      });
      stemBox.appendChild(h("label", { class: "flex items-center gap-1 text-xs font-mono cursor-pointer" }, [
        cb, h("span", { text: stem }),
      ]));
    });

    const meta = h("div", { class: "region-meta flex flex-col gap-1 text-xs font-mono min-w-0 text-base-content/70" });
    li.appendChild(h("div", { class: "flex flex-col gap-2 px-3 py-2 flex-1" }, [
      h("div", { class: "flex flex-wrap items-center gap-x-3 gap-y-1" }, [
        range,
        h("label", { class: "flex items-center gap-1 text-xs cursor-pointer" }, [loop, h("span", { text: "Loop" })]),
      ]),
      meta,
      stemBox,
    ]));
    fillMeta(li, r);

    // ── footer ────────────────────────────────────────────────────────────
    const files = h("div", { class: "region-files flex flex-col gap-1" });
    const dlBtn = h("button", {
      type: "button", class: "btn btn-sm btn-primary w-full",
      text: "Download…", title: "Configure and download this region",
    });
    dlBtn.addEventListener("click", () => showDownloadDialog(r, files));
    li.appendChild(h("div", { class: "flex flex-col gap-2 px-3 py-2 border-t border-base-300 bg-base-200/30" }, [
      dlBtn,
      files,
    ]));
    renderFiles(files, r.id);

    li.addEventListener("click", (e) => {
      if (e.target.closest("input,button,select,a")) return;
      selectRegion(r.id);
      const x = beatToX(r.start_beat);
      if (x < scroller.scrollLeft || x > scroller.scrollLeft + viewWidth()) {
        scroller.scrollLeft = Math.max(0, x - 40);
      }
    });
    return li;
  }

  function renderRegionList() {
    listEl.textContent = "";
    state.regions.forEach((r) => listEl.appendChild(buildItem(r)));
    updateTrackLayout();
    emptyEl.style.display = state.regions.length ? "none" : "";
    updateSelectionUI(false);
    updateTransportUI();
  }

  // ------------------------------------------------------------- interaction

  function contentX(e, canvas) {
    return e.clientX - canvas.getBoundingClientRect().left + scroller.scrollLeft;
  }

  function locatorBeatAt(x, free) {
    return free ? secondsToBeat(x / state.zoom) : xToBeat(x);
  }

  function pickPosition(x, free) {
    return free ? xToPosition(x) : xToBeat(x);
  }

  function onLaneClick(x, free, onTrack) {
    const b = pickPosition(x, free);
    const hit = onTrack ? null : regionAt(x);
    if (state.pendingStart !== null) {
      completePending(b);
      return;
    }
    if (state.regionTool) {
      if (hit) selectRegion(hit.id);
      else if (free || Math.abs(beatToX(b) - x) <= BEAT_TOL) startPending(b);
      return;
    }
    if (hit) selectRegion(hit.id);
    setLocator(locatorBeatAt(x, free));
  }

  function edgeAt(x) {
    let best = null;
    state.regions.forEach((r) => {
      [["start", r.start_beat], ["end", r.end_beat]].forEach((pair) => {
        const d = Math.abs(x - beatToX(pair[1]));
        if (d > BEAT_TOL) return;
        const score = d - (r.id === state.selectedId ? 0.5 : 0);
        if (!best || score < best.score) best = { r: r, edge: pair[0], score: score };
      });
    });
    return best;
  }

  function baseCursor(t) {
    if (t === rulerCanvas) return "pointer";
    return state.regionTool ? "crosshair" : "pointer";
  }

  function constrainEdge(r, edge, pos, free) {
    const max = Math.max(0, state.beats.length - 1);
    if (edge === "start") {
      const limit = r.end_beat - MIN_SPAN;
      let v = clamp(pos, 0, max);
      if (v > limit) v = free ? limit : Math.max(0, Math.ceil(r.end_beat) - 1);
      return round3(Math.min(v, limit));
    }
    const limit = r.start_beat + MIN_SPAN;
    let v = clamp(pos, 0, max);
    if (v < limit) v = free ? limit : Math.min(max, Math.floor(r.start_beat) + 1);
    return round3(Math.max(v, limit));
  }

  // Whole-body move: keeps the length; the start snaps to a whole beat unless free.
  function constrainBody(r, d, x, free) {
    const max = Math.max(0, state.beats.length - 1);
    const len = r.end_beat - r.start_beat;
    const want = secondsToBeat(x / state.zoom) - d.grab;
    const start = clamp(free ? want : Math.round(want), 0, Math.max(0, max - len));
    return { a: round3(start), b: round3(start + len) };
  }

  function dragSpan(r, d, x, free) {
    if (d.edge === "body") return constrainBody(r, d, x, free);
    const v = constrainEdge(r, d.edge, pickPosition(x, free), free);
    return d.edge === "start" ? { a: v, b: r.end_beat } : { a: r.start_beat, b: v };
  }

  function previewEdge(d, x, free) {
    const r = state.regions.find((q) => q.id === d.id);
    if (!r) return;
    const sp = dragSpan(r, d, x, free);
    d.start = sp.a;
    d.end = sp.b;
    if (Math.abs(x - d.startX) > DRAG_PX) d.moved = true;
    if (d.moved) setStatus("Region " + fmtBeat(d.start) + " – " + fmtBeat(d.end));
  }

  function isTrack(t) {
    return !!trackCanvas && t === trackCanvas;
  }

  function trackY(e) {
    return e.clientY - trackCanvas.getBoundingClientRect().top;
  }

  scroller.addEventListener("click", (e) => {
    if (suppressClick) {
      suppressClick = false;
      return;
    }
    if (isTrack(e.target)) {
      if (state.pendingStart === null) {
        const hit = trackHit(contentX(e, trackCanvas), trackY(e));
        if (hit) {
          // Reveal the list card after the double-click window so the page does not jump
          // between the two clicks of a double-click.
          clearTimeout(revealTimer);
          const id = hit.r.id;
          revealTimer = setTimeout(() => {
            if (state.selectedId === id) updateSelectionUI(true);
          }, DBLCLICK_MS);
          return;
        }
      }
      onLaneClick(contentX(e, trackCanvas), e.altKey, true);
    } else if (e.target.classList && e.target.classList.contains("wf-lane")) {
      onLaneClick(contentX(e, e.target), e.altKey, false);
    }
  });

  scroller.addEventListener("dblclick", (e) => {
    if (!isTrack(e.target) || state.pendingStart !== null) return;
    const hit = trackHit(contentX(e, trackCanvas), trackY(e));
    if (hit) {
      clearTimeout(revealTimer);
      selectRegion(hit.r.id, true);
      playRegion(hit.r.id);
    }
  });

  scroller.addEventListener("pointermove", (e) => {
    const t = e.target;
    if (!t.classList || !(t.classList.contains("wf-lane") || t === rulerCanvas || isTrack(t))) return;
    const x = contentX(e, t);
    if (state.edgeDrag) {
      previewEdge(state.edgeDrag, x, e.altKey);
      schedule();
    } else if (state.drag) {
      state.drag.curBeat = pickPosition(x, e.altKey);
      if (Math.abs(x - state.drag.startX) > 4) state.drag.moved = true;
      schedule();
    } else if (state.pendingStart !== null) {
      state.hoverBeat = pickPosition(x, e.altKey);
      schedule();
    } else if (isTrack(t)) {
      const hit = trackHit(x, trackY(e));
      t.style.cursor = !hit ? baseCursor(t) : hit.zone === "body" ? "grab" : "ew-resize";
    } else {
      const y = e.clientY - t.getBoundingClientRect().top;
      const near = t !== rulerCanvas || y >= STRIP_Y ? edgeAt(x) : null;
      t.style.cursor = near ? "ew-resize" : baseCursor(t);
    }
  });

  scroller.addEventListener("pointerdown", (e) => {
    const t = e.target;
    if (e.button !== 0 || !t.classList) return;
    const isLane = t.classList.contains("wf-lane");
    const onTrack = isTrack(t);
    if (!isLane && !onTrack && t !== rulerCanvas) return;
    const x = contentX(e, t);
    const y = e.clientY - t.getBoundingClientRect().top;
    if (onTrack) {
      const hit = state.pendingStart === null ? trackHit(x, y) : null;
      if (hit) {
        const r = hit.r;
        state.edgeDrag = {
          id: r.id, edge: hit.zone, startX: x, moved: false, start: r.start_beat, end: r.end_beat,
          grab: secondsToBeat(x / state.zoom) - r.start_beat, track: true,
        };
        if (hit.zone === "body") t.style.cursor = "grabbing";
        selectRegion(r.id, true);
        try { t.setPointerCapture(e.pointerId); } catch (_) { /* synthetic pointer */ }
      }
      return;
    }
    if (state.pendingStart === null && (isLane || y >= STRIP_Y)) {
      const near = edgeAt(x);
      if (near) {
        state.edgeDrag = {
          id: near.r.id, edge: near.edge, startX: x, moved: false,
          start: near.r.start_beat, end: near.r.end_beat,
        };
        try { t.setPointerCapture(e.pointerId); } catch (_) { /* synthetic pointer */ }
        return;
      }
    }
    if (t !== rulerCanvas) return;
    if (y >= STRIP_Y && state.pendingStart === null) {
      const hit = regionAt(x);
      if (hit) {
        selectRegion(hit.id);
        return;
      }
    }
    const b = pickPosition(x, e.altKey);
    state.drag = { startX: x, startBeat: b, curBeat: b, moved: false };
    try { rulerCanvas.setPointerCapture(e.pointerId); } catch (_) { /* synthetic pointer */ }
  });

  function finishEdgeDrag(e) {
    const d = state.edgeDrag;
    state.edgeDrag = null;
    const r = state.regions.find((q) => q.id === d.id);
    if (!d.moved || !r) {
      schedule();
      return;
    }
    suppressClick = true;
    setTimeout(() => { suppressClick = false; }, 0);
    const x = contentX(e, e.target);
    const sp = dragSpan(r, d, x, e.altKey);
    const same = Math.abs(sp.a - r.start_beat) < 1e-9 && Math.abs(sp.b - r.end_beat) < 1e-9;
    schedule();
    if (same) {
      setStatus("");
      return;
    }
    selectRegion(r.id, d.track);
    if (d.edge === "start") updateRegion(r.id, { start_beat: sp.a });
    else if (d.edge === "end") updateRegion(r.id, { end_beat: sp.b });
    else updateRegion(r.id, { start_beat: sp.a, end_beat: sp.b });
  }

  scroller.addEventListener("pointerup", (e) => {
    if (state.edgeDrag) {
      finishEdgeDrag(e);
      return;
    }
    const d = state.drag;
    if (!d || e.target !== rulerCanvas) return;
    state.drag = null;
    const b = pickPosition(contentX(e, rulerCanvas), e.altKey);
    if (d.moved && Math.abs(b - d.startBeat) >= MIN_SPAN) {
      cancelPending();
      createRegion(d.startBeat, b);
    } else if (state.pendingStart !== null) {
      completePending(d.startBeat);
    } else if (state.regionTool) {
      startPending(d.startBeat);
    } else {
      setLocator(locatorBeatAt(contentX(e, rulerCanvas), e.altKey));
    }
    schedule();
  });

  scroller.addEventListener("pointercancel", () => {
    state.drag = null;
    if (state.edgeDrag) {
      state.edgeDrag = null;
      setStatus("");
    }
    schedule();
  });

  scroller.addEventListener("scroll", () => {
    if (performance.now() > autoScrollUntil) followPausedUntil = performance.now() + FOLLOW_PAUSE_MS;
    schedule();
  }, { passive: true });

  scroller.addEventListener("wheel", (e) => {
    if (!(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    const rect = scroller.getBoundingClientRect();
    setZoom(state.zoom * Math.exp(-e.deltaY * 0.002), e.clientX - rect.left);
  }, { passive: false });

  // ---- keyboard shortcuts: one document-level dispatcher driven by IAKeys bindings
  const DEFAULT_KEYS = [
    { action: "play_pause", key: "Space" }, { action: "stop", key: "Enter" },
    { action: "locator_start", key: "Home" }, { action: "metronome", key: "M" },
    { action: "region_tool", key: "R" }, { action: "follow", key: "F" },
    { action: "zoom_in", key: "+" }, { action: "zoom_out", key: "-" }, { action: "zoom_fit", key: "0" },
  ];
  const ACTION_TARGETS = {
    play_pause: ["wf-play", "Play from locator"], stop: ["wf-stop", "Stop"],
    metronome: ["wf-metronome", "Toggle metronome"], follow: ["wf-follow", "Toggle follow playhead"],
    region_tool: ["wf-region-tool", "Toggle region tool"], zoom_in: ["wf-zoom-in", "Zoom in"],
    zoom_out: ["wf-zoom-out", "Zoom out"], zoom_fit: ["wf-fit", "Fit to window"],
  };
  const ACTION_HANDLERS = {
    play_pause: () => togglePlay(),
    stop: () => stopPlayback(),
    locator_start: () => { setLocator(0); revealSeconds(beatToSeconds(0)); },
    metronome: () => $("wf-metronome").click(),
    region_tool: () => $("wf-region-tool").click(),
    follow: () => $("wf-follow").click(),
    zoom_in: () => $("wf-zoom-in").click(),
    zoom_out: () => $("wf-zoom-out").click(),
    zoom_fit: () => $("wf-fit").click(),
  };
  let shortcutsInfo = { ready: false, all: DEFAULT_KEYS.map((r) => Object.assign({}, r)) };

  function fallbackBindings() {
    const norm = (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return null;
      if (e.key === " " || e.code === "Space") return "Space";
      if (e.key === "Enter" || e.key === "Home") return e.key;
      return e.key && e.key.length === 1 ? e.key.toUpperCase() : null;
    };
    return {
      actionFor(e) {
        if (typingTarget(e.target)) return null;
        const k = norm(e);
        const hit = DEFAULT_KEYS.find((r) => r.key === k);
        return hit ? hit.action : null;
      },
      keyFor(action) {
        const hit = DEFAULT_KEYS.find((r) => r.action === action);
        return hit ? hit.key : "";
      },
      all: () => DEFAULT_KEYS.map((r) => Object.assign({}, r)),
    };
  }

  function applyKeyHints(b) {
    const disp = window.IAKeys && window.IAKeys.display ? window.IAKeys.display : (k) => k;
    Object.keys(ACTION_TARGETS).forEach((action) => {
      const el = $(ACTION_TARGETS[action][0]);
      if (!el) return;
      const key = b.keyFor(action);
      const label = action === "play_pause" ? "Play from locator" : ACTION_TARGETS[action][1];
      el.title = key ? label + " (" + disp(key) + ")" : label;
      if (key) el.setAttribute("aria-keyshortcuts", key === "Space" ? "Space" : key);
      else el.removeAttribute("aria-keyshortcuts");
    });
  }

  function installShortcuts(b) {
    shortcutsInfo = { ready: true, all: b.all().map((r) => ({ action: r.action, key: r.key })) };
    applyKeyHints(b);
    function onKey(e) {
      if (!root.isConnected) {
        document.removeEventListener("keydown", onKey);
        return;
      }
      if (e.key === "Escape" && state.edgeDrag) {
        state.edgeDrag = null;
        setStatus("");
        schedule();
        return;
      }
      if (e.key === "Escape" && (state.pendingStart !== null || state.drag)) {
        cancelPending();
        setStatus("");
        return;
      }
      if (e.repeat || e.defaultPrevented) return;
      const action = b.actionFor(e);
      if (!action || !ACTION_HANDLERS[action]) return;
      const onControl = e.target && e.target.closest && e.target.closest("button,a,[role=button]");
      if (onControl && (e.key === " " || e.code === "Space" || e.key === "Enter")) return;
      e.preventDefault();
      ACTION_HANDLERS[action]();
    }
    document.addEventListener("keydown", onKey);
  }

  function typingTarget(t) {
    return !!(t && t.closest && t.closest("input,select,textarea,[contenteditable]"));
  }

  (window.IAKeys && window.IAKeys.load ? window.IAKeys.load() : Promise.reject(new Error("no IAKeys")))
    .catch(() => fallbackBindings())
    .then(installShortcuts);

  $("wf-zoom-in").addEventListener("click", () => zoomBy(1.5));
  $("wf-zoom-out").addEventListener("click", () => zoomBy(1 / 1.5));
  $("wf-fit").addEventListener("click", fit);
  $("wf-suspects-toggle").addEventListener("change", schedule);
  $("wf-onsets-toggle").addEventListener("change", () => {
    if ($("wf-onsets-toggle").checked) fetchOnsets();
    schedule();
  });
  sourceSel.addEventListener("change", () => {
    setSource(sourceSel.value);
  });
  playBtn.addEventListener("click", togglePlay);
  $("wf-stop").addEventListener("click", stopPlayback);
  $("wf-metronome").addEventListener("change", () => {
    if (player) player.setMetronome($("wf-metronome").checked);
  });
  $("wf-region-tool").addEventListener("click", () => setRegionTool(!state.regionTool));
  $("wf-normalize-all").addEventListener("click", () => { normalizeAll(); });
  $("wf-trim-reset-all").addEventListener("click", resetTrims);
  $("wf-bounce").addEventListener("click", bounceMix);
  try {
    state.tint = window.localStorage.getItem(TINT_KEY) !== "0";
  } catch (_) { /* storage unavailable */ }
  tintEl.checked = state.tint;
  tintEl.addEventListener("change", () => {
    state.tint = tintEl.checked;
    try { window.localStorage.setItem(TINT_KEY, state.tint ? "1" : "0"); } catch (_) { /* storage unavailable */ }
    schedule();
  });

  if (window.ResizeObserver) {
    let lastW = 0;
    new ResizeObserver(() => {
      const w = scroller.clientWidth;
      if (w === lastW) return;
      lastW = w;
      layout();
      schedule();
    }).observe(scroller);
  }
  document.addEventListener("click", (ev) => {
    if (ev.target && ev.target.closest && (ev.target.closest(".wf-compressor") || ev.target.closest(".wf-compressor-panel") || ev.target.closest(".wf-compressor-toggle"))) return;
    document.querySelectorAll(".wf-compressor-panel").forEach((p) => { p.style.display = "none"; });
    document.querySelectorAll(".wf-compressor-toggle").forEach((b) => {
      b.textContent = "▸ Compressor";
      b.setAttribute("aria-expanded", "false");
    });
  });
  window.addEventListener("resize", schedule);

  const themeObserver = new MutationObserver(() => {
    if (!root.isConnected) {
      themeObserver.disconnect();
      return;
    }
    readColors();
    schedule();
  });
  themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });

  window.waveformApp = {
    state: state,
    beatToX: beatToX,
    xToBeat: xToBeat,
    xToPosition: xToPosition,
    positionToX: beatToX,
    positionToSeconds: beatToSeconds,
    updateRegion: updateRegion,
    reload: () => load(state.source),
    setSource: setSource,
    setVolume: setVolume,
    setPan: setPan,
    setTrim: setTrim,
    normalize: normalize,
    normalizeAll: normalizeAll,
    getMix: getMix,
    createRegion: createRegion,
    draw: draw,
    regionTrackRect: regionTrackRect,
    setLocator: setLocator,
    locatorToX: locatorToX,
    playRegion: playRegion,
    get player() { return getPlayer(); },
    get shortcuts() { return shortcutsInfo; },
  };

  restoreMix();
  readColors();
  setStatus("Loading waveforms…");
  setRegionTool(false);
  Promise.all([loadRegions(), loadMixdowns()])
    .then(async () => {
      const first = savedSource();
      const ok = await load(first);
      if (!ok && first !== "original") await load("original");
    })
    .then(loadLocator);
})();
