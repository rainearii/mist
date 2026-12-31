// Runs in the head, before the launcher and tab bar paint their first frame.
// The choice is one file that the games use too. This page's own copy of it is
// only there to paint with until the file has been read.
(() => {
  const key = "mist.theme";
  const invoke = (name, args) => window.__TAURI_INTERNALS__.invoke(name, args);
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
  function follow(choice) {
    if (choice === mode) return;
    apply(choice);
    try { localStorage.setItem(key, mode); } catch { /* Storage is optional. */ }
  }
  let saved;
  try { saved = localStorage.getItem(key); } catch { /* Storage is optional. */ }
  apply(saved);
  system.addEventListener("change", render);
  // A reply that was on its way while the player chose here is out of date.
  let choices = 0, saving = 0, checking = false, again = false;
  async function check() {
    // One at a time, so that an older answer never comes last.
    if (checking) { again = true; return; }
    checking = true;
    again = false;
    const before = choices, busy = saving;
    try {
      const choice = await invoke("theme", {last: mode});
      if (before === choices && !busy) follow(choice);
    } catch { /* The next check may succeed. */ }
    checking = false;
    if (again) check();
  }
  check();
  // The host calls when the shared file changed. The slow timer is only in case a call got lost.
  addEventListener("mist-theme", check);
  setInterval(check, 30000);
  // The browser's own menu offers to reload or print the page. Keep it for text only.
  addEventListener("contextmenu", event => {
    if (!event.target.closest?.("input,textarea") && getSelection().isCollapsed) event.preventDefault();
  });
  document.addEventListener("DOMContentLoaded", () => {
    const picker = document.getElementById("launcher-theme");
    if (!picker) return;
    picker.value = mode;
    picker.addEventListener("change", async () => {
      choices++;
      saving++;
      follow(picker.value);
      // A failed save brings the saved choice back.
      try { await invoke("set_theme", {theme: mode}); } catch { /* See above. */ }
      saving--;
      check();
    });
  });
})();
