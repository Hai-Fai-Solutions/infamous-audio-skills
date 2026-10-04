/* Shortcuts settings page: key capture, clear/reset and live conflict marking. */
(function () {
  "use strict";

  const form = document.getElementById("shortcuts-form");
  if (!form || !window.IAKeys) return;
  const rows = Array.from(form.querySelectorAll("tr[data-action]"));
  let capturing = null;

  const keyInput = (row) => row.querySelector("input[name=key]");
  const keyButton = (row) => row.querySelector(".shortcut-key");

  function render(row) {
    const key = keyInput(row).value;
    keyButton(row).textContent = IAKeys.display(key);
    row.querySelector(".shortcut-reset").disabled = key === row.dataset.default;
  }

  function markConflicts() {
    const counts = {};
    rows.forEach((row) => {
      const k = keyInput(row).value;
      if (k) counts[k] = (counts[k] || 0) + 1;
    });
    rows.forEach((row) => {
      const k = keyInput(row).value;
      const conflict = k !== "" && counts[k] > 1;
      row.classList.toggle("shortcut-conflict", conflict);
      row.querySelector(".shortcut-conflict-badge").classList.toggle("hidden", !conflict);
    });
  }

  function setKey(row, key) {
    keyInput(row).value = key;
    render(row);
    markConflicts();
  }

  function stopCapture() {
    if (!capturing) return;
    const row = capturing;
    capturing = null;
    keyButton(row).classList.remove("btn-active");
    document.removeEventListener("keydown", onCaptureKey, true);
    render(row);
  }

  function onCaptureKey(event) {
    event.preventDefault();
    event.stopPropagation();
    const key = IAKeys.normalize(event);
    if (key === null || key === "Tab") return;
    if (key === "Escape") {
      stopCapture();
      return;
    }
    const row = capturing;
    stopCapture();
    setKey(row, key);
  }

  function startCapture(row) {
    stopCapture();
    capturing = row;
    keyButton(row).textContent = "Press keys…";
    keyButton(row).classList.add("btn-active");
    document.addEventListener("keydown", onCaptureKey, true);
  }

  rows.forEach((row) => {
    keyButton(row).addEventListener("click", () => startCapture(row));
    keyButton(row).addEventListener("blur", () => {
      if (capturing === row) stopCapture();
    });
    row.querySelector(".shortcut-clear").addEventListener("click", () => setKey(row, ""));
    row.querySelector(".shortcut-reset").addEventListener("click", () =>
      setKey(row, row.dataset.default));
    render(row);
  });
  markConflicts();

  document.getElementById("shortcuts-reset-all").addEventListener("click", () => {
    stopCapture();
    rows.forEach((row) => setKey(row, row.dataset.default));
    htmx.ajax("POST", "/settings/shortcuts", {
      target: "#shortcuts-result",
      values: { reset: "all" },
    });
  });
})();
