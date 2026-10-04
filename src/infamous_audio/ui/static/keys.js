/* Shared keyboard-shortcut helper: window.IAKeys. */
(function () {
  "use strict";

  // Keep in sync with ACTIONS in ui/shortcuts.py (a test compares the two).
  const DEFAULTS = [
    { action: "play_pause", key: "Space", label: "Play from locator / stop", group: "Transport" },
    { action: "stop", key: "Enter", label: "Stop and return playhead to locator", group: "Transport" },
    { action: "locator_start", key: "Home", label: "Set locator to start", group: "Transport" },
    { action: "metronome", key: "M", label: "Toggle metronome", group: "Transport" },
    { action: "region_tool", key: "R", label: "Toggle region tool", group: "Regions" },
    { action: "follow", key: "F", label: "Toggle follow playhead", group: "View" },
    { action: "zoom_in", key: "+", label: "Zoom in", group: "View" },
    { action: "zoom_out", key: "-", label: "Zoom out", group: "View" },
    { action: "zoom_fit", key: "0", label: "Fit to window", group: "View" },
  ];

  const NAMED = new Set([
    "Enter", "Home", "End", "PageUp", "PageDown", "ArrowLeft", "ArrowRight", "ArrowUp",
    "ArrowDown", "Backspace", "Delete",
  ]);
  for (let i = 1; i <= 12; i++) NAMED.add("F" + i);
  const MODIFIER_KEYS = new Set(["Control", "Alt", "Shift", "Meta", "AltGraph", "OS", "CapsLock"]);

  // Layout-independent characters for punctuation physical keys.
  const CODE_CHARS = {
    Equal: "=", Minus: "-", BracketLeft: "[", BracketRight: "]", Semicolon: ";", Quote: "'",
    Backquote: "`", Backslash: "\\", Comma: ",", Period: ".", Slash: "/",
    IntlBackslash: "\\", NumpadAdd: "+", NumpadSubtract: "-", NumpadDecimal: ".",
    NumpadDivide: "/", NumpadMultiply: "*", NumpadEnter: "Enter",
  };

  // Symbols such as "+" are named by the character the key produces (event.key), so they work
  // on every layout (German "+" key, US Shift+=, numpad +). Shift is then already "used up" by
  // the character and is not reported as a modifier. Alt is excluded: on macOS it composes
  // other characters, so those fall back to the physical-key table below.
  function symbolKey(e) {
    const k = e.key;
    if (typeof k !== "string" || k.length !== 1 || e.altKey) return null;
    if (/[A-Za-z0-9\s]/.test(k) || /^(Key[A-Z]|Digit[0-9]|Numpad[0-9])$/.test(e.code || "")) {
      return null;
    }
    return k;
  }

  // Main key: Tab/Escape/named keys come from event.key; letters/digits come from event.code
  // (KeyA -> "A", Digit0/Numpad0 -> "0") so Shift does not change them; symbols as above.
  // Anything else falls back to a single printable event.key, uppercased.
  function mainKey(e) {
    const k = e.key;
    if (k === undefined || MODIFIER_KEYS.has(k) || k === "Dead" || k === "Unidentified") return null;
    if (k === "Escape" || k === "Esc") return "Escape";
    if (k === "Tab") return "Tab";
    if (k === " " || k === "Spacebar") return "Space";
    if (NAMED.has(k)) return k;
    const code = e.code || "";
    let m = /^Key([A-Z])$/.exec(code);
    if (m) return m[1];
    m = /^(?:Digit|Numpad)([0-9])$/.exec(code);
    if (m) return m[1];
    const symbol = symbolKey(e);
    if (symbol !== null) return symbol;
    if (CODE_CHARS[code]) return CODE_CHARS[code];
    if (k.length === 1 && k.trim() !== "") return k.toUpperCase();
    return null;
  }

  function normalize(e) {
    const main = mainKey(e);
    if (main === null) return null;
    if (main === "Escape" || main === "Tab") return main;
    const mods = [];
    if (e.ctrlKey) mods.push("Ctrl");
    if (e.altKey) mods.push("Alt");
    if (e.shiftKey && symbolKey(e) === null) mods.push("Shift");
    if (e.metaKey) mods.push("Meta");
    return mods.concat([main]).join("+");
  }

  const isMac = /Mac|iPhone|iPad/.test(navigator.platform || "");
  const GLYPHS = { Ctrl: "⌃", Alt: "⌥", Shift: "⇧", Meta: "⌘" };

  function display(key) {
    if (!key) return "Unbound";
    if (key === "+") return "+";
    const parts = key.endsWith("++") ? key.slice(0, -2).split("+").concat(["+"]) : key.split("+");
    return parts.map((p) => (isMac && GLYPHS[p]) || p).join(" + ");
  }

  function isEditable(t) {
    if (!t || !t.tagName) return false;
    const tag = t.tagName.toLowerCase();
    return tag === "input" || tag === "select" || tag === "textarea" || t.isContentEditable === true;
  }

  function makeBindings(list) {
    const rows = list.map((r) => ({
      action: r.action, key: r.key, label: r.label, group: r.group,
    }));
    return {
      actionFor(event) {
        if (isEditable(event.target)) return null;
        const key = normalize(event);
        if (!key) return null;
        const hit = rows.find((r) => r.key && r.key === key);
        return hit ? hit.action : null;
      },
      keyFor(action) {
        const hit = rows.find((r) => r.action === action);
        return hit ? hit.key : "";
      },
      all() {
        return rows.map((r) => Object.assign({}, r));
      },
    };
  }

  let loading = null;
  function load() {
    if (!loading) {
      loading = fetch("/settings/shortcuts.json", { cache: "no-store" })
        .then((r) => {
          if (!r.ok) throw new Error("HTTP " + r.status);
          return r.json();
        })
        .then(makeBindings)
        .catch(() => makeBindings(DEFAULTS));
    }
    return loading;
  }

  window.IAKeys = { normalize, display, load };
})();
