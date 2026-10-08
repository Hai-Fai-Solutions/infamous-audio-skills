/* Multitrack audio engine for the Waveforms page. No DOM knowledge. */
(function () {
  "use strict";

  const LOOKAHEAD_S = 0.12;
  const SCHEDULER_MS = 25;
  const START_LEAD_S = 0.06;
  const CLICK_S = 0.025;

  // Only one player may sound at a time: every instance registers here, starting playback
  // stops all the others (also in other tabs via BroadcastChannel), and page navigation
  // disposes them so audio never keeps running behind a swapped page.
  const instances = new Set();
  const TAB_ID = Math.random().toString(36).slice(2);
  let channel = null;
  try {
    channel = typeof BroadcastChannel === "function" ? new BroadcastChannel("ia-player") : null;
  } catch (_) {
    channel = null;
  }

  class WaveformPlayer {
    static anyPlaying() {
      for (const p of instances) if (p.state === "playing") return true;
      return false;
    }

    static stopAll(except) {
      for (const p of Array.from(instances)) {
        if (p !== except && p.state === "playing") p.stop();
      }
    }

    static disposeAll() {
      for (const p of Array.from(instances)) p.dispose();
    }

    constructor(callbacks) {
      const cb = callbacks || {};
      this._cb = {
        onState: cb.onState || function () {},
        onTick: cb.onTick || function () {},
        onError: cb.onError || function () {},
        onProgress: cb.onProgress || function () {},
      };
      this.state = "idle";
      this.duration = 0;
      this._ctx = null;
      this._lanes = []; // {stem, url, buffer, gain, panner, comp, input, source}
      this._cache = new Map(); // url -> Promise<AudioBuffer>
      this._mix = new Map(); // stem -> {muted, solo, vol, pan}
      this._monoComp = true; // mono lanes get a sqrt(2) node ahead of the panner
      this._pos = 0;
      this._run = null; // {t0, from, loop} while playing
      this._raf = 0;
      this._timer = 0;
      this._loadToken = 0;
      this._disposed = false;
      this._metro = false;
      this._beats = [];
      this._perBar = 4;
      this._cursor = null;
      this._clicks = []; // live click nodes
      this._clickLog = []; // debug: recent scheduled clicks
      this._tick = this._tick.bind(this);
      instances.add(this);
    }

    // ---- context / state -------------------------------------------------

    _context() {
      if (this._disposed) return null;
      if (!this._ctx) {
        const Ctor = window.AudioContext || window.webkitAudioContext;
        if (!Ctor) {
          this._cb.onError("Web Audio is not supported in this browser.");
          return null;
        }
        this._ctx = new Ctor();
      }
      if (this._ctx.state === "suspended") {
        this._ctx.resume().catch(function () {});
      }
      return this._ctx;
    }

    _setState(state) {
      if (this.state === state) return;
      this.state = state;
      this._cb.onState(state);
    }

    _restState() {
      return this._lanes.length ? "ready" : "idle";
    }

    // ---- loading ---------------------------------------------------------

    async load(lanes) {
      const wanted = (lanes || []).filter(function (l) { return l && l.url; });
      const same =
        wanted.length === this._lanes.length &&
        wanted.every((l, i) => this._lanes[i].url === l.url && this._lanes[i].stem === l.stem);
      if (same && wanted.length) return;
      const ctx = this._context();
      if (!ctx) return;

      const token = ++this._loadToken;
      this._halt();
      this._pos = 0;
      this._setState("loading");
      const urls = new Set(wanted.map(function (l) { return l.url; }));
      for (const url of Array.from(this._cache.keys())) {
        if (!urls.has(url)) this._cache.delete(url);
      }
      const total = wanted.length;
      let done = 0;
      this._cb.onProgress(0, total);
      const results = await Promise.all(
        wanted.map(async (lane) => {
          let buffer = null;
          try {
            buffer = await this._buffer(ctx, lane.url);
          } catch (err) {
            this._cache.delete(lane.url);
            this._cb.onError(
              "Could not load " + lane.stem + ": " + (err && err.message ? err.message : err)
            );
          }
          done += 1;
          if (token === this._loadToken) this._cb.onProgress(done, total);
          return { lane: lane, buffer: buffer };
        })
      );
      if (token !== this._loadToken || this._disposed) return;

      for (const old of this._lanes) old.gain.disconnect();
      this._lanes = [];
      for (const r of results) {
        if (!r.buffer) continue;
        const gain = ctx.createGain();
        gain.connect(ctx.destination);
        // comp -> panner -> gain: the fader node stays "user volume"; the sqrt(2) of the
        // server's mono compensation sits ahead of the panner so center level is unity.
        const panner = typeof ctx.createStereoPanner === "function" ? ctx.createStereoPanner() : null;
        const comp = panner && r.buffer.numberOfChannels === 1 ? ctx.createGain() : null;
        if (panner) panner.connect(gain);
        if (comp) {
          comp.gain.value = this._monoComp ? Math.SQRT2 : 1;
          comp.connect(panner);
        }
        this._lanes.push({
          stem: r.lane.stem, url: r.lane.url, buffer: r.buffer, gain: gain, panner: panner,
          comp: comp, input: comp || panner || gain, source: null,
        });
      }
      this.duration = this._lanes.reduce((m, l) => Math.max(m, l.buffer.duration), 0);
      this._applyGains();
      this._setState(this._restState());
    }

    _buffer(ctx, url) {
      let pending = this._cache.get(url);
      if (!pending) {
        pending = fetch(url, { cache: "no-store" })
          .then(function (resp) {
            if (!resp.ok) throw new Error("HTTP " + resp.status);
            return resp.arrayBuffer();
          })
          .then(function (data) { return ctx.decodeAudioData(data); });
        this._cache.set(url, pending);
      }
      return pending;
    }

    // ---- transport -------------------------------------------------------

    play(fromSeconds, loop) {
      if (!this._lanes.length) return;
      const ctx = this._context();
      if (!ctx) return;
      let lp = null;
      if (loop && isFinite(loop.start) && isFinite(loop.end) && loop.end > loop.start) {
        lp = { start: Math.max(0, loop.start), end: loop.end };
      }
      let from = Math.max(0, Number(fromSeconds) || 0);
      if (lp) from = Math.min(Math.max(from, lp.start), lp.end);
      WaveformPlayer.stopAll(this);
      if (channel) channel.postMessage({ type: "play", tab: TAB_ID });
      this._halt();

      const t0 = ctx.currentTime + START_LEAD_S;
      for (const lane of this._lanes) {
        const src = ctx.createBufferSource();
        src.buffer = lane.buffer;
        if (lp) {
          src.loop = true;
          src.loopStart = lp.start;
          src.loopEnd = Math.min(lp.end, lane.buffer.duration);
        }
        src.connect(lane.input);
        src.start(t0, Math.min(from, lane.buffer.duration));
        lane.source = src;
      }
      this._run = { t0: t0, from: from, loop: lp };
      this._pos = from;
      this._cursor = null;
      this._setState("playing");
      this._timer = setInterval(() => this._schedule(), SCHEDULER_MS);
      this._schedule();
      this._raf = requestAnimationFrame(this._tick);
    }

    pause() {
      if (this.state !== "playing") return;
      this._pos = this.position();
      this._halt();
      this._setState("paused");
    }

    stop() {
      if (this._disposed) return;
      this._halt();
      this._pos = 0;
      this._setState(this._restState());
    }

    seek(seconds) {
      const to = Math.max(0, Number(seconds) || 0);
      if (this.state === "playing") {
        this.play(to, this._run.loop);
      } else {
        this._pos = to;
        this._cb.onTick(to);
      }
    }

    position() {
      const run = this._run;
      if (!run || !this._ctx) return this._pos;
      const elapsed = Math.max(0, this._ctx.currentTime - run.t0);
      if (run.loop) {
        const len = run.loop.end - run.loop.start;
        return run.loop.start + ((run.from - run.loop.start + elapsed) % len);
      }
      return Math.min(run.from + elapsed, this.duration);
    }

    // Stop sources, timers and clicks; no state change.
    _halt() {
      this._run = null;
      this._cursor = null;
      if (this._timer) clearInterval(this._timer);
      this._timer = 0;
      if (this._raf) cancelAnimationFrame(this._raf);
      this._raf = 0;
      for (const lane of this._lanes) {
        if (!lane.source) continue;
        lane.source.onended = null;
        try { lane.source.stop(); } catch (e) { /* not started */ }
        lane.source.disconnect();
        lane.source = null;
      }
      this._cancelClicks();
    }

    _tick() {
      this._raf = 0;
      const run = this._run;
      if (!run) return;
      const pos = this.position();
      this._cb.onTick(pos);
      if (!run.loop && pos >= this.duration && this._ctx.currentTime >= run.t0) {
        this._halt();
        this._pos = this.duration;
        this._cb.onTick(this._pos);
        this._setState("paused");
        return;
      }
      this._raf = requestAnimationFrame(this._tick);
    }

    // ---- mixing ----------------------------------------------------------

    _mixOf(stem) {
      let m = this._mix.get(stem);
      if (!m) {
        m = { muted: false, solo: false, vol: 1, pan: 0 };
        this._mix.set(stem, m);
      }
      return m;
    }

    _applyGains() {
      const anySolo = this._lanes.some((l) => this._mixOf(l.stem).solo);
      for (const lane of this._lanes) {
        const m = this._mixOf(lane.stem);
        const audible = anySolo ? m.solo && !m.muted : !m.muted;
        lane.gain.gain.value = audible ? m.vol : 0;
        if (lane.panner) lane.panner.pan.value = m.pan;
      }
    }

    setMuted(stem, muted) { this._mixOf(stem).muted = !!muted; this._applyGains(); }

    setSolo(stem, solo) { this._mixOf(stem).solo = !!solo; this._applyGains(); }

    setGain(stem, value) {
      this._mixOf(stem).vol = Math.min(16, Math.max(0, Number(value) || 0));
      this._applyGains();
    }

    setPan(stem, value) {
      this._mixOf(stem).pan = Math.min(1, Math.max(-1, Number(value) || 0));
      this._applyGains();
    }

    setMonoCompensation(on) {
      this._monoComp = !!on;
      for (const lane of this._lanes) {
        if (lane.comp) lane.comp.gain.value = on ? Math.SQRT2 : 1;
      }
    }

    // ---- metronome -------------------------------------------------------

    setMetronome(on) {
      this._metro = !!on;
      this._cursor = null;
      if (!this._metro) this._cancelClicks();
      else if (this._run) this._schedule();
    }

    setBeats(beatTimes, beatsPerBar) {
      this._beats = Array.isArray(beatTimes) ? beatTimes.slice() : [];
      this._perBar = Math.max(1, Math.floor(beatsPerBar) || 4);
      this._cursor = null;
      this._cancelClicks();
      if (this._run && this._metro) this._schedule();
    }

    _cancelClicks() {
      for (const click of this._clicks) {
        try { click.osc.stop(); } catch (e) { /* already stopped */ }
        click.osc.disconnect();
        click.amp.disconnect();
      }
      this._clicks = [];
    }

    // Audio-clock time of beat time `b` in loop iteration `iter` (0 = first, partial).
    _audioTime(run, iter, b) {
      if (!run.loop) return run.t0 + (b - run.from);
      const len = run.loop.end - run.loop.start;
      if (iter === 0) return run.t0 + (b - run.from);
      return run.t0 + (run.loop.end - run.from) + (iter - 1) * len + (b - run.loop.start);
    }

    _firstBeatAtOrAfter(time) {
      const beats = this._beats;
      let lo = 0;
      let hi = beats.length;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if (beats[mid] < time) lo = mid + 1;
        else hi = mid;
      }
      return lo;
    }

    _schedule() {
      const run = this._run;
      if (!run || !this._metro || !this._beats.length || !this._ctx) return;
      const now = this._ctx.currentTime;
      const horizon = now + LOOKAHEAD_S;
      const loop = run.loop;
      if (!this._cursor) {
        this._cursor = { iter: 0, idx: this._firstBeatAtOrAfter(run.from) };
      }
      const cur = this._cursor;
      let emptyIters = 0;
      for (let guard = 0; guard < 4096; guard += 1) {
        const segEnd = loop ? loop.end : Infinity;
        const beat = this._beats[cur.idx];
        if (cur.idx >= this._beats.length || beat >= segEnd) {
          if (!loop) return;
          cur.iter += 1;
          cur.idx = this._firstBeatAtOrAfter(loop.start);
          emptyIters += 1;
          if (emptyIters > 1 && !(this._beats[cur.idx] < loop.end)) return;
          continue;
        }
        const at = this._audioTime(run, cur.iter, beat);
        if (at > horizon) return;
        emptyIters = 0;
        if (at >= now - 0.005) this._click(Math.max(at, now), cur.idx, beat);
        cur.idx += 1;
      }
    }

    _click(at, index, beatTime) {
      const ctx = this._ctx;
      const accent = index % this._perBar === 0;
      const osc = ctx.createOscillator();
      const amp = ctx.createGain();
      osc.frequency.value = accent ? 1760 : 1100;
      const peak = accent ? 0.5 : 0.28;
      amp.gain.setValueAtTime(0.0001, at);
      amp.gain.linearRampToValueAtTime(peak, at + 0.002);
      amp.gain.exponentialRampToValueAtTime(0.0001, at + CLICK_S);
      osc.connect(amp);
      amp.connect(ctx.destination);
      const click = { osc: osc, amp: amp };
      osc.onended = () => {
        osc.disconnect();
        amp.disconnect();
        const i = this._clicks.indexOf(click);
        if (i >= 0) this._clicks.splice(i, 1);
      };
      osc.start(at);
      osc.stop(at + CLICK_S + 0.005);
      this._clicks.push(click);
      this._clickLog.push({ time: at, beat: beatTime, index: index, accent: accent });
      if (this._clickLog.length > 500) this._clickLog.shift();
    }

    // ---- lifecycle / debug ----------------------------------------------

    dispose() {
      if (this._disposed) return;
      this._halt();
      this._loadToken += 1;
      for (const lane of this._lanes) lane.gain.disconnect();
      this._lanes = [];
      this._disposed = true;
      instances.delete(this);
      if (this._ctx) this._ctx.close().catch(function () {});
      this._ctx = null;
      this._setState("idle");
    }

    // Test hook: live lane gain values, scheduled click log and the audio clock.
    _debug() {
      return {
        ctxTime: this._ctx ? this._ctx.currentTime : 0,
        t0: this._run ? this._run.t0 : null,
        lanes: this._lanes.map(function (l) {
          return {
            stem: l.stem,
            gain: l.gain.gain.value,
            pan: l.panner ? l.panner.pan.value : 0,
            comp: l.comp ? l.comp.gain.value : 1,
            playing: !!l.source,
          };
        }),
        liveClicks: this._clicks.length,
        clicks: this._clickLog.slice(),
      };
    }
  }

  if (channel) {
    channel.onmessage = function (event) {
      const msg = event.data;
      if (msg && msg.type === "play" && msg.tab !== TAB_ID) WaveformPlayer.stopAll(null);
    };
  }
  document.addEventListener("htmx:beforeSwap", function (event) {
    if (event.detail && event.detail.boosted) WaveformPlayer.disposeAll();
  });
  window.addEventListener("pagehide", function () { WaveformPlayer.disposeAll(); });

  window.WaveformPlayer = WaveformPlayer;
})();
