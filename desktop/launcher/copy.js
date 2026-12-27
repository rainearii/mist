// Right-click selected text to copy it. The app shows no browser menu there.
"use strict";
(() => {
  const menu = document.createElement("div");
  menu.id = "copy-menu";
  menu.hidden = true;
  menu.setAttribute("role", "menu");
  const item = document.createElement("button");
  item.type = "button";
  item.setAttribute("role", "menuitem");
  item.textContent = "Copy";
  menu.append(item);
  let text = "", before;

  function close(restore) {
    if (menu.hidden) return;
    menu.hidden = true;
    document.body.append(menu); // Its dialog may close.
    if (restore) before?.focus({preventScroll:true});
  }
  document.addEventListener("contextmenu", event => {
    close();
    const selected = getSelection(), target = event.target;
    if (event.shiftKey || event.defaultPrevented || target.closest("input,textarea,select") ||
        selected.isCollapsed || !selected.containsNode(target, true)) return;
    text = selected.toString();
    if (!text.trim()) return;
    event.preventDefault();
    before = document.activeElement;
    // An open dialog covers everything outside it.
    (target.closest("dialog[open]") ?? document.body).append(menu);
    menu.hidden = false;
    menu.style.left = Math.max(8, Math.min(event.clientX, innerWidth - menu.offsetWidth - 8)) + "px";
    menu.style.top = Math.max(8, Math.min(event.clientY + 4, innerHeight - menu.offsetHeight - 8)) + "px";
    item.focus({preventScroll:true});
  });
  item.onclick = async () => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      document.execCommand("copy"); // The text is still selected.
    }
    close(true);
  };
  menu.onkeydown = event => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation(); // Not also the dialog the menu is in.
    close(true);
  };
  for (const type of ["pointerdown", "focusin"]) document.addEventListener(type, event => {
    if (!menu.contains(event.target)) close();
  }, true);
  addEventListener("blur", () => close());
  addEventListener("resize", () => close());
  addEventListener("scroll", () => close(), true);
})();
