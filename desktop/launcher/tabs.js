// The bar of game tabs at the top of a desktop window.
//
// The host owns the tabs: every action goes to its profile_tabs command, which
// answers with the current state, and render() shows that. The host sends
// mist-refresh when something else changed them. Only the list of recent
// tabs lives here, so it is lost when a tab leaves this window.
//
// Order below: requests and prompts, shortcuts, unread and recent tabs, the tab
// finder, the tab menu, building and updating tabs, tearing a tab off, drag and drop,
// the dividers between games side by side.
"use strict";

const strip = document.querySelector("#tabs");
const main = document.querySelector("main");
const promptBar = document.querySelector("#prompt");
const cancel = document.querySelector("#cancel");
const accept = document.querySelector("#accept");
const question = document.querySelector("#question");
let state = {active:"", tabs:[], windows:[]};
let pending;
let busy = false;
const queue = [];
let nativePrompt = false;

// Serialize requests so a slow poll cannot undo a newer selection.
async function invoke(action = "list", id = "", target = "") {
  if (busy) {
    // Of the places a divider passed meanwhile, only the last one counts.
    if (action === "size" && queue.at(-1)?.[0] === "size" && queue.at(-1)[1] === id) queue.pop();
    if (action !== "list") queue.push([action, id, target]);
    return;
  }
  busy = true;
  try {
    const next = await window.__TAURI_INTERNALS__.invoke("profile_tabs", {action, id, target});
    render(next);
    if (focusRequested) {
      focusRequested = false;
      if (pending) {
        if (!promptBar.contains(document.activeElement)) cancel.focus();
      } else if (!tear && finder.hidden && !next.confirmClose)
        strip.querySelector(".active .name")?.focus();
    }
    if (next.confirmClose && !nativePrompt) confirmClose("closeWindow");
    nativePrompt = !!next.confirmClose;
  } catch {
    if (!["list", "asking", "answered"].includes(action)) {
      nativePrompt = false;
      showPrompt("Could not complete tab action");
    }
  } finally {
    busy = false;
    if (queue.length) invoke(...queue.shift());
  }
}

// A native keyboard request can arrive just after a tab changed windows.
// Wait for the current tab list before focusing its active button.
let focusRequested = false;
window.addEventListener("mist-focus-strip",() => {
  focusRequested = true;
  invoke();
});
// The host calls when the tabs changed.
window.addEventListener("mist-refresh",() => invoke());
let previousFocus;
function showPrompt(message, action, id) {
  cancelTear();
  if (!finder.hidden) hideFinder();
  if (!pending) previousFocus = document.activeElement;
  pending = {action, id, target:action === "closeWindow" ? state.tabs.map(t => t.id).join(",") : ""};
  question.textContent = question.title = message;
  main.hidden = true;
  promptBar.hidden = false;
  accept.hidden = !action;
  cancel.textContent = action ? "Cancel" : "Dismiss";
  cancel.focus();
  // With one tab the bar is hidden. The host shows it until this is answered.
  invoke("asking");
}

function confirmClose(action, tab) {
  const lost = (tab ? [tab] : state.tabs).filter(entry => entry.unsaved).map(entry => entry.name);
  const warning = !lost.length ? "" : tab || state.tabs.length === 1 ? " Changes in Files are not saved." :
    ` Changes in Files are not saved: ${lost.join(", ")}.`;
  if (tab || state.tabs.length === 1) showPrompt(`Close ${(tab ?? state.tabs[0]).name}?${warning}`, action, tab?.id);
  else showPrompt(`Close window with ${state.tabs.length} profiles?${warning}`, action);
}

function resolvePrompt(confirmed) {
  const {action, id, target} = pending;
  pending = null;
  promptBar.hidden = true;
  main.hidden = false;
  if (previousFocus?.isConnected && previousFocus !== document.body) previousFocus.focus();
  else (strip.querySelector(".active .name") || document.querySelector("#launcher")).focus();
  if (confirmed) invoke(action, id, target);
  invoke(!confirmed && action === "closeWindow" ? "cancelClose" : "answered");
}
cancel.onclick = () => resolvePrompt(false);
accept.onclick = () => resolvePrompt(true);
document.onkeydown = event => {
  if (tear) {
    if (event.key === "Escape") cancelTear();
    event.preventDefault();
    return;
  }
  if (pending) {
    if (event.key === "Escape") resolvePrompt(false);
    return;
  }
  if (event.isComposing) return;
  if (finder.hidden && !event.altKey && !event.metaKey &&
      ((event.key === "Escape" && !event.shiftKey && !event.ctrlKey) ||
       (event.key === "F6" && event.ctrlKey && event.shiftKey))) {
    event.preventDefault();
    if (!event.repeat) invoke("focusGame");
    return;
  }
  // These accelerators belong to the strip. Leave the console's own key
  // bindings and the finder alone.
  if (finder.hidden && event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey &&
      (event.key === "." || event.key === ",")) {
    event.preventDefault();
    if (!event.repeat) jumpUnread(event.key === "." ? 1 : -1);
    return;
  }
  if (finder.hidden && event.ctrlKey && event.shiftKey && !event.altKey && !event.metaKey &&
      event.key === " ") {
    event.preventDefault();
    if (!event.repeat) recent.click();
    return;
  }
  if (finder.hidden && event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey &&
      /^[1-9]$/.test(event.key)) {
    event.preventDefault();
    const index = event.key === "9" ? state.tabs.length - 1 : Number(event.key) - 1;
    const button = strip.children[index]?.querySelector(".name");
    if (button && !event.repeat) {
      button.focus();
      button.click();
    }
    return;
  }
  if (finder.hidden && event.ctrlKey && !event.altKey && !event.metaKey && (event.key === "Tab" || event.code === "Tab")) {
    event.preventDefault();
    const index = state.tabs.findIndex(tab => tab.id === state.active), count = state.tabs.length;
    if (index >= 0 && count > 1 && !event.repeat)
      invoke("select", state.tabs[(index + (event.shiftKey ? count - 1 : 1)) % count].id);
    return;
  }
  if (event.ctrlKey && !event.altKey && !event.metaKey && event.key.toLowerCase() === "f") {
    event.preventDefault();
    if (finder.hidden) showFinder(event.shiftKey);
    else {
      if (event.shiftKey && scope.value !== "recent") {
        scope.value = "recent";
        candidate = "";
        findTab();
      }
      filter.select();
    }
  } else if (!finder.hidden && event.key === "Escape") {
    event.preventDefault();
    hideFinder();
  }
};
document.querySelector("#launcher").onclick = () => invoke("launcher");
document.querySelector("#window").onclick = () => {
  if (state.tabs.length > 1 || state.tabs[0]?.unsaved) confirmClose("closeWindow");
  else invoke("closeWindow","",state.active);
};

const filters = {
  online: tab => tab.connected === true,
  unread: tab => tab.unread === true,
  alert: tab => tab.alert === true,
  offline: tab => tab.connected === false
};

// A tab shows a dot (green when connected), its name, how many updates with new
// text wait there, and "!" when a script asks for attention.
function createFace() {
  return ["dot", "label", "badge", "alert"].map(key => {
    const part = document.createElement("span");
    part.className = key;
    if (key !== "label") part.setAttribute("aria-hidden", "true");
    if (key === "alert") part.textContent = "!";
    return part;
  });
}
function updateFace(button, tab) {
  const [dot, label, badge, alert] = [".dot", ".label", ".badge", ".alert"].map(key => button.querySelector(key));
  const count = tab.count > 99 ? "99+" : String(tab.count || "");
  dot.classList.toggle("online", filters.online(tab));
  if (label.textContent !== tab.name) label.textContent = tab.name;
  badge.textContent = count;
  badge.hidden = !count;
  alert.hidden = !filters.alert(tab);
  const notes = [];
  if (filters.offline(tab)) notes.push("Offline");
  if (count) notes.push("Unread: " + count);
  if (filters.alert(tab)) notes.push("Script attention");
  if (notes.length) button.setAttribute("aria-description", notes.join(", "));
  else button.removeAttribute("aria-description");
  return filters.online(tab) ? ["Connected", ...notes] : notes;
}

// Walk from the active profile, even if a different tab has keyboard focus.
// Only selecting a tab clears its unread marker in the host.
const unread = document.querySelector("#unread");
function jumpUnread(step) {
  const {tabs,active} = state;
  const start = tabs.findIndex(tab => tab.id === active);
  if (start < 0) return;
  for (let n = 1; n < tabs.length; n++) {
    const index = (start + tabs.length + n * step) % tabs.length;
    if (tabs[index].unread !== true) continue;
    const button = strip.children[index].querySelector(".name");
    button.focus();
    button.click();
    return;
  }
}
unread.onclick = () => jumpUnread(1);
function updateUnread() {
  const count = state.tabs.filter(tab => tab.id !== state.active && tab.unread === true).length;
  const label = count ? "Next unread profile (" + count + " unread)" : "No other unread profiles";
  unread.disabled = !count;
  unread.firstChild.textContent = count;
  unread.setAttribute("aria-label", label);
  unread.title = label + " · Ctrl+. next · Ctrl+, previous on tab bar";
}

// Track confirmed selections only. A closed or detached tab drops out of
// this window's history even if it later rejoins with the same ID.
const recent = document.querySelector("#recent");
let historyIds = [];
recent.onclick = () => {
  if (historyIds[1]) invoke("select", historyIds[1]);
};
function updateRecent() {
  const tabs = new Map(state.tabs.map(tab => [tab.id, tab]));
  historyIds = historyIds.filter(id => tabs.has(id) && id !== state.active);
  if (tabs.has(state.active)) historyIds.unshift(state.active);
  const previous = tabs.get(historyIds[1]);
  recent.disabled = !previous;
  const label = previous ? "Return to " + previous.name : "No previous profile in this window";
  recent.title = label + " (Ctrl+Shift+Space on tab bar)";
  recent.setAttribute("aria-label", label);
}

const finder = document.querySelector("#finder");
const switcher = document.querySelector("#switch");
const filter = document.querySelector("#filter");
const scope = document.querySelector("#scope");
const match = document.querySelector("#match");
const prev = document.querySelector("#prev");
const next = document.querySelector("#next");
let candidate = "", returnTo;

// Never select on preview. Polls can reorder tabs or update status while
// searching. Keep the same candidate by ID as long as it still matches.
function findTab(step = 0) {
  const term = filter.value.trim().toLowerCase();
  const wanted = filters[scope.value];
  let profiles = state.tabs;
  if (scope.value === "recent") {
    const tabs = new Map(state.tabs.map(tab => [tab.id, tab]));
    profiles = historyIds.slice(1).map(id => tabs.get(id)).filter(Boolean);
  }
  const matches = profiles.filter(tab => tab.name.toLowerCase().includes(term) && (!wanted || wanted(tab)));
  let index = matches.findIndex(tab => tab.id === candidate);
  if (index < 0) index = 0;
  else index = (index + step + matches.length) % matches.length;
  const tab = matches[index];
  candidate = tab?.id || "";
  prev.disabled = next.disabled = matches.length < 2;
  match.disabled = !tab;
  const text = tab ? (index + 1) + "/" + matches.length : "No match";
  if (!match.children.length) match.append(document.createElement("span"), ...createFace());
  const [position, ...face] = match.children;
  if (position.textContent !== text) position.textContent = text;
  for (const part of face) part.hidden = !tab;
  if (tab) updateFace(match, tab);
  else match.removeAttribute("aria-description");
  match.title = tab ? "Switch to " + tab.name : text;
}

function showFinder(byRecency = false) {
  returnTo = document.activeElement;
  main.hidden = true;
  finder.hidden = false;
  scope.value = byRecency ? "recent" : "all";
  candidate = state.active;
  findTab();
  filter.focus();
}
function hideFinder() {
  finder.hidden = true;
  main.hidden = false;
  candidate = filter.value = match.textContent = match.title = "";
  scope.value = "all";
  (returnTo?.isConnected && returnTo !== document.body ? returnTo : switcher).focus();
  strip.querySelector(".active")?.scrollIntoView({inline:"nearest"});
}
switcher.onclick = () => showFinder();
document.querySelector("#back").onclick = hideFinder;
filter.oninput = scope.onchange = () => {
  candidate = "";
  findTab();
};
prev.onclick = () => findTab(-1);
next.onclick = () => findTab(1);
match.onclick = () => {
  if (!candidate) return;
  const id = candidate;
  hideFinder();
  invoke("select", id);
};
filter.onkeydown = event => {
  if (event.isComposing) return;
  if (event.key === "ArrowUp" || event.key === "ArrowDown") {
    event.preventDefault();
    findTab(event.key === "ArrowUp" ? -1 : 1);
  } else if (event.key === "Enter") {
    event.preventDefault();
    match.click();
  }
};

// The host shows the menu, as a menu of the desktop: this page is only one tab
// high. The choice comes back as an event. Positions are in screen pixels.
function openMenu(id, x, y) {
  invoke("menu", id, [x, y].map(v => Math.round(v * devicePixelRatio)).join(","));
}
function openMenuBelow(element) {
  const {left, bottom} = element.getBoundingClientRect();
  openMenu(element.closest(".tab").dataset.id, Math.max(left, 0), bottom);
}
// Even with text selected, the browser's own menu has no place in the bar.
document.addEventListener("contextmenu", event => {
  if (event.target !== filter) event.preventDefault();
});
strip.oncontextmenu = event => {
  const row = event.target.closest(".tab");
  if (row && !tear) openMenu(row.dataset.id, event.clientX, event.clientY);
};
window.addEventListener("mist-tab-menu", ({detail:{action, id, target}}) => {
  const tab = state.tabs.find(entry => entry.id === id);
  if (!tab || pending) return;
  if (action === "close") confirmClose("close", tab);
  else invoke(action, id, target);
});

// A menu with nothing but Close is a close button.
const onlyClose = () => state.tabs.length === 1 && !state.windows.length;

function createTab(id) {
  const row = document.createElement("div");
  row.className = "tab";
  row.dataset.id = id;
  const name = document.createElement("button");
  name.className = "name";
  name.append(...createFace());
  name.onclick = event => {
    // Escape or a Shift release can end capture over the original tab.
    if (!event.detail || !ignoreTearClick) invoke("select", id);
  };
  name.draggable = true;
  name.ondragstart = event => {
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", id);
  };
  const menu = document.createElement("button");
  menu.className = "menu";
  menu.onclick = () => {
    const tab = state.tabs.find(entry => entry.id === id);
    if (onlyClose()) confirmClose("close", tab);
    else openMenuBelow(menu);
  };
  row.append(name, menu);
  return row;
}

function updateButton(button, tab) {
  button.title = [tab.name, ...updateFace(button, tab)].join("\n");
}

function render(next) {
  const tabsChanged = next.tabs.length !== state.tabs.length ||
    next.tabs.some((tab, index) => tab.id !== state.tabs[index].id || tab.name !== state.tabs[index].name);
  const changed = tabsChanged || next.windows.length !== state.windows.length ||
    JSON.stringify(next.split || []) !== JSON.stringify(state.split || []) ||
    JSON.stringify(next.tabs) !== JSON.stringify(state.tabs);
  const selected = next.active !== state.active;
  // The strip is about to hide, and must not come back with the finder open.
  if (next.tabs.length === 1 && state.tabs.length > 1 && !finder.hidden) hideFinder();
  state = next;
  renderDividers();
  const alone = onlyClose();
  if (tear && (next.tabs.length < 2 || !next.tabs.some(tab => tab.id === tear.id))) cancelTear();
  if (!changed && !selected) return;
  const focused = document.activeElement;
  updateRecent();
  updateUnread();
  const rows = new Map(Array.from(strip.children, row => [row.dataset.id, row]));
  next.tabs.forEach((tab, index) => {
    const {id, name} = tab;
    const row = rows.get(id) || createTab(id);
    rows.delete(id);
    if (strip.children[index] !== row) strip.insertBefore(row, strip.children[index] || null);
    const [button, menu] = row.children;
    row.classList.toggle("active", id === next.active);
    row.classList.toggle("shown", !!next.split?.includes(id));
    button.setAttribute("aria-pressed", String(id === next.active));
    if (changed) {
      updateButton(button, tab);
      menu.textContent = alone ? "×" : "▾";
      menu.title = alone ? `Close ${name}` : `Actions for ${name}`;
      if (alone) menu.removeAttribute("aria-haspopup");
      else menu.setAttribute("aria-haspopup", "menu");
      menu.setAttribute("aria-label", menu.title);
      if (tabsChanged) {
        const keys = ["Shift+F10","Escape","Control+Shift+F6","Control+Shift+ArrowLeft","Control+Shift+ArrowRight","Control+Shift+Home","Control+Shift+End"];
        if (index < 8) keys.push("Control+" + (index + 1));
        if (index === next.tabs.length - 1) keys.push("Control+9");
        button.setAttribute("aria-keyshortcuts",keys.join(" "));
      }
    }
  });
  for (const row of rows.values()) row.remove();
  const active = strip.querySelector(".active");
  if (document.hasFocus() && focused !== document.body && document.activeElement !== focused)
    (focused.isConnected ? focused : active?.firstChild || document.querySelector("#launcher")).focus();
  if (!finder.hidden) findTab();
  if (selected) active?.scrollIntoView({inline:"nearest"});
  else if (tabsChanged && strip.contains(focused))
    focused.closest(".tab").scrollIntoView({inline:"nearest"});
}

strip.onkeydown = event => {
  if (!event.target.matches(".name") || event.altKey || event.metaKey || event.isComposing || pending) return;
  if (event.shiftKey && !event.ctrlKey && event.key === "F10") {
    event.preventDefault();
    if (!event.repeat) openMenuBelow(event.target);
    return;
  }
  if (event.ctrlKey && event.shiftKey) {
    const id = event.target.closest(".tab").dataset.id;
    const index = state.tabs.findIndex(tab => tab.id === id);
    let destination;
    switch (event.key) {
      case "ArrowLeft": destination = index - 1; break;
      case "ArrowRight": destination = index + 1; break;
      case "Home": destination = 0; break;
      case "End": destination = state.tabs.length - 1; break;
      default: return;
    }
    event.preventDefault();
    if (event.repeat || index < 0 || destination < 0 || destination >= state.tabs.length || destination === index) return;
    // Native reordering inserts *before* another stable tab ID or appends.
    const before = destination < index ? destination : destination + 1;
    invoke("reorder", id, state.tabs[before]?.id);
    return;
  }
  if (event.ctrlKey || event.shiftKey) return;
  const buttons = Array.from(strip.querySelectorAll(".name"));
  const index = buttons.indexOf(event.target);
  let target;
  switch (event.key) {
    case "ArrowLeft": target = buttons[index - 1] || buttons.at(-1); break;
    case "ArrowRight": target = buttons[index + 1] || buttons[0]; break;
    case "Home": target = buttons[0]; break;
    case "End": target = buttons.at(-1); break;
    default: return;
  }
  event.preventDefault();
  // Selecting a profile transfers native focus to its game webview.
  // Keep navigation here until Enter or Space activates the button.
  target.focus();
};

strip.onwheel = event => {
  if (event.ctrlKey || event.deltaX || !event.deltaY) return;
  strip.scrollLeft += event.deltaY * (event.deltaMode === 0 ? 1 : 16);
};

// A cancelled HTML drag can look just like a drop on the desktop. Only
// detach on a captured Shift gesture with a deliberate release off the bar.
let tear, ignoreTearClick = false;
function cancelTear() {
  if (!tear) return;
  const {pointer} = tear;
  tear = null;
  delete main.dataset.tear;
  if (strip.hasPointerCapture(pointer)) strip.releasePointerCapture(pointer);
}
function outsideBar(event) {
  const rect = main.getBoundingClientRect();
  return event.clientY < rect.top - 12 || event.clientY > rect.bottom + 12;
}
strip.onpointerdown = event => {
  ignoreTearClick = false;
  const button = event.target.closest(".name");
  if (!button || !event.shiftKey || event.ctrlKey || event.altKey || event.metaKey ||
      event.pointerType !== "mouse" || event.buttons !== 1 || event.button !== 0 ||
      state.tabs.length < 2 || pending || tear) return;
  event.preventDefault();
  ignoreTearClick = true;
  strip.setPointerCapture(event.pointerId);
  tear = {id:button.closest(".tab").dataset.id, pointer:event.pointerId};
  main.dataset.tear = "start";
};
strip.onpointermove = event => {
  if (tear?.pointer !== event.pointerId) return;
  if (event.buttons !== 1 || !event.shiftKey) return cancelTear();
  main.dataset.tear = outsideBar(event) ? "release" : "start";
};
strip.onpointerup = event => {
  if (tear?.pointer !== event.pointerId) return;
  const {id} = tear;
  const detach = strip.hasPointerCapture(event.pointerId) && event.button === 0 &&
    event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey &&
    outsideBar(event) && state.tabs.length > 1 && state.tabs.some(tab => tab.id === id);
  cancelTear();
  if (detach) invoke("detach", id);
};
strip.onpointercancel = strip.onlostpointercapture = event => {
  if (tear?.pointer === event.pointerId) cancelTear();
};
window.addEventListener("blur", cancelTear);
window.addEventListener("keyup", event => {
  if (event.key === "Shift") cancelTear();
});

function clearDrop() {
  strip.querySelector(".before")?.classList.remove("before");
  strip.classList.remove("append");
}
strip.ondragover = event => {
  if (!event.dataTransfer.types.includes("text/plain")) return;
  event.preventDefault();
  event.dataTransfer.dropEffect = "move";
  clearDrop();
  const row = event.target.closest(".tab");
  if (row) row.classList.add("before");
  else strip.classList.add("append");
};
strip.ondragleave = event => {
  if (!strip.contains(event.relatedTarget)) clearDrop();
};
strip.ondragend = clearDrop;
strip.ondrop = event => {
  event.preventDefault();
  clearDrop();
  const id = event.dataTransfer.getData("text/plain");
  const target = event.target.closest(".tab")?.dataset.id || "";
  if (!id || id === target) return;
  invoke(state.tabs.some(tab => tab.id === id) ? "reorder" : "receive", id, target);
};

// Games side by side lie over this page and leave gaps, where these show. The host
// says where they are, in screen pixels, and moves the games. A divider goes with
// the mouse or the arrow keys; a double click or Enter shares the room evenly.
const dividers = document.querySelector("#dividers");
let held;
function renderDividers() {
  const wanted = state.dividers || [];
  // A game that closes meanwhile takes its divider along.
  if (held && !wanted.some(divider => divider.id === held.id)) held = null;
  while (dividers.children.length > wanted.length) dividers.lastChild.remove();
  wanted.forEach((divider, index) => {
    const bar = dividers.children[index] || dividers.appendChild(document.createElement("div"));
    const [left, top, width, height] = divider.place.map(side => side / devicePixelRatio + "px");
    Object.assign(bar.style, {left, top, width, height});
    bar.className = "divider" + (divider.upright ? " upright" : "") + (held?.id === divider.id ? " held" : "");
    bar.dataset.id = divider.id;
    bar.tabIndex = 0;
    bar.title = "Drag to resize, double-click for even sizes";
    const percent = part => String(Math.round(part * 100));
    for (const [name, value] of Object.entries({
      role:"separator", "aria-label":divider.upright ? "Width of the games" : "Height of the games",
      "aria-orientation":divider.upright ? "vertical" : "horizontal",
      "aria-valuemin":percent(divider.least), "aria-valuemax":percent(divider.most), "aria-valuenow":percent(divider.at)
    })) bar.setAttribute(name, value);
  });
}
const dividerOf = event => state.dividers?.find(divider => divider.id === event.target.closest?.(".divider")?.dataset.id);
// Where the pointer is within the room of the games, below the tabs.
function pointerPart(event, upright) {
  const top = main.hidden ? 36 : main.offsetHeight;
  return upright ? event.clientX / innerWidth : (event.clientY - top) / (innerHeight - top);
}
function letGo(event) {
  if (held?.pointer !== event.pointerId) return;
  const moved = held.last !== undefined;
  held = null;
  renderDividers();
  if (moved) invoke("keepSizes");
  // The keyboard goes back to the game, except from a question.
  if (!pending) invoke("focusGame");
}
dividers.onpointerdown = event => {
  const divider = dividerOf(event);
  if (!divider || event.button !== 0 || held) return;
  // Not the focus: letting go gives it back to the game.
  event.preventDefault();
  // By the divider itself: a double click goes to what has the pointer.
  event.target.closest(".divider").setPointerCapture(event.pointerId);
  held = {id:divider.id, upright:divider.upright, pointer:event.pointerId, from:divider.at,
    offset:divider.at - pointerPart(event, divider.upright)};
  renderDividers();
};
dividers.onpointermove = event => {
  if (held?.pointer !== event.pointerId) return;
  const at = pointerPart(event, held.upright) + held.offset;
  // Browsers also report a pointer that rests.
  if (Math.abs(at - (held.last ?? held.from)) < 1e-6) return;
  held.last = at;
  invoke("size", held.id, String(at));
};
dividers.onpointerup = dividers.onpointercancel = dividers.onlostpointercapture = letGo;
dividers.ondblclick = event => {
  const divider = dividerOf(event);
  if (!divider) return;
  invoke("size", divider.id, "even");
  invoke("keepSizes");
};
dividers.onkeydown = event => {
  const divider = dividerOf(event);
  if (!divider || pending || event.ctrlKey || event.altKey || event.metaKey) return;
  const [back, on] = divider.upright ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
  const places = {[back]:divider.at - .02, [on]:divider.at + .02, Home:divider.least, End:divider.most, Enter:"even"};
  if (!(event.key in places)) return;
  event.preventDefault();
  invoke("size", divider.id, String(places[event.key]));
  invoke("keepSizes");
};
// The games follow the window at once, the dividers when the host has told where they are.
let resized;
window.addEventListener("resize", () => {
  clearTimeout(resized);
  resized = setTimeout(invoke, 60);
});

invoke();
// Only in case a call of the host got lost.
setInterval(() => invoke(), 30000);
