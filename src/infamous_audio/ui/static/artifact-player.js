// Output rows: play/stop button plus a read-only waveform under each wav.
// One shared Audio element; delegated so htmx-swapped rows work.
(function () {
  var audio = null;
  var active = null; // the .artifact-wave that is currently playing
  var raf = 0;

  function button(wave) {
    return wave.closest("li").querySelector(".artifact-play");
  }

  function playhead(wave) {
    return wave.querySelector(".artifact-playhead");
  }

  function resetUi(wave) {
    if (!wave) return;
    var b = button(wave);
    if (b) {
      b.textContent = "▶";
      b.setAttribute("aria-pressed", "false");
      b.setAttribute("aria-label", "Play " + wave.dataset.name);
    }
    playhead(wave).classList.add("hidden");
  }

  function stop() {
    cancelAnimationFrame(raf);
    if (audio) audio.pause();
    resetUi(active);
    active = null;
  }

  function tick() {
    if (!active || !audio) return;
    var dur = audio.duration || Number(active.dataset.duration) || 0;
    if (dur > 0) playhead(active).style.left = (audio.currentTime / dur) * 100 + "%";
    raf = requestAnimationFrame(tick);
  }

  function play(wave, fraction) {
    stop();
    audio = new Audio(wave.dataset.src);
    audio.addEventListener("ended", stop);
    audio.addEventListener("error", stop);
    if (fraction > 0) {
      var dur = Number(wave.dataset.duration) || 0;
      audio.addEventListener("loadedmetadata", function () {
        audio.currentTime = fraction * (audio.duration || dur);
      });
    }
    active = wave;
    var b = button(wave);
    if (b) {
      b.textContent = "■";
      b.setAttribute("aria-pressed", "true");
      b.setAttribute("aria-label", "Stop " + wave.dataset.name);
    }
    playhead(wave).classList.remove("hidden");
    audio.play().catch(stop);
    raf = requestAnimationFrame(tick);
  }

  function waveOf(target, event) {
    var btn = target.closest(".artifact-play");
    if (btn) return { wave: btn.closest("li").querySelector(".artifact-wave"), fraction: 0, toggle: true };
    var wave = target.closest(".artifact-wave");
    if (!wave) return null;
    var rect = wave.getBoundingClientRect();
    return { wave: wave, fraction: Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width)), toggle: false };
  }

  document.addEventListener("click", function (event) {
    var hit = waveOf(event.target, event);
    if (!hit || !hit.wave) return;
    if (hit.toggle && hit.wave === active) {
      stop();
      return;
    }
    play(hit.wave, hit.fraction);
  });

  function draw(wave, data) {
    var canvas = wave.querySelector("canvas");
    var ratio = window.devicePixelRatio || 1;
    var w = canvas.clientWidth;
    var h = canvas.clientHeight;
    if (!w || !h) return;
    canvas.width = Math.round(w * ratio);
    canvas.height = Math.round(h * ratio);
    var ctx = canvas.getContext("2d");
    ctx.scale(ratio, ratio);
    ctx.fillStyle = getComputedStyle(wave).color;
    var bins = data.peaks.length / 2;
    var mid = h / 2;
    for (var x = 0; x < w; x++) {
      var i = Math.min(bins - 1, Math.floor((x / w) * bins));
      var lo = data.peaks[i * 2];
      var hi = data.peaks[i * 2 + 1];
      var top = mid - hi * mid;
      var height = Math.max(1, (hi - lo) * mid);
      ctx.globalAlpha = 0.6;
      ctx.fillRect(x, top, 1, height);
    }
  }

  function load(wave) {
    fetch(wave.dataset.peaksUrl)
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (!data || !data.peaks.length) return;
        wave.dataset.duration = data.duration;
        draw(wave, data);
      })
      .catch(function () {});
  }

  var observer = "IntersectionObserver" in window
    ? new IntersectionObserver(function (entries) {
        entries.forEach(function (entry) {
          if (!entry.isIntersecting) return;
          observer.unobserve(entry.target);
          load(entry.target);
        });
      })
    : null;

  function scan(root) {
    root.querySelectorAll(".artifact-wave:not([data-bound])").forEach(function (wave) {
      wave.dataset.bound = "1";
      if (observer) observer.observe(wave);
      else load(wave);
    });
  }

  document.addEventListener("DOMContentLoaded", function () { scan(document); });
  document.body && scan(document);
  document.addEventListener("htmx:afterSwap", function (e) { scan(e.target); });
})();
