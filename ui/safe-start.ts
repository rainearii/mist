// Says for as long as it lasts that nothing of the player's is running.
namespace SafeStart {
  const bar = document.createElement("p");
  bar.id = "safe-start";
  bar.setAttribute("role","status");
  bar.hidden = true;
  document.getElementById("notice")!.before(bar);
  export function update(on:boolean) {
    bar.hidden = !on;
    const text = on ? MenuLanguage.text("Safe start: your scripts, triggers, aliases, timers, keys, buttons and packages are not running. Open the game again to use them.") : "";
    if (bar.textContent !== text) bar.textContent = text;
    bar.lang = MenuLanguage.code();
  }
}
