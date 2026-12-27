// Runs in the head, before the launcher and tab bar paint their first frame.
(() => {
  const key = "mist.theme";
  const system = matchMedia("(prefers-color-scheme: dark)");
  let mode;
  function render() {
    document.documentElement.dataset.theme = mode === "auto"
      ? (system.matches ? "dark" : "light") : mode;
  }
  function apply(choice) {
    mode = choice === "dark" || choice === "light" ? choice : "auto";
    render();
    const picker = document.getElementById("launcher-theme");
    if (picker) picker.value = mode;
  }
  let saved;
  try { saved = localStorage.getItem(key); } catch { /* Storage is optional. */ }
  apply(saved);
  system.addEventListener("change", render);
  addEventListener("storage", event => {
    if (event.key === key || event.key === null) apply(event.newValue);
  });
  // The browser's own menu offers to reload or print the page. Keep it for text only.
  addEventListener("contextmenu", event => {
    if (!event.target.closest?.("input,textarea") && getSelection().isCollapsed) event.preventDefault();
  });
  document.addEventListener("DOMContentLoaded", () => {
    const picker = document.getElementById("launcher-theme");
    if (!picker) return;
    picker.value = mode;
    picker.addEventListener("change", () => {
      apply(picker.value);
      try { localStorage.setItem(key, mode); } catch { /* Keep this window's choice. */ }
    });
  });
})();
