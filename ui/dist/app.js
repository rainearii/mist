"use strict";
// The console page: game output, command field, maps, menus and dialogs.
//
// It shows what the client says and keeps no game state of its own. boot.ts
// takes the key from the address and hands it over in window.mistBoot. poll()
// then asks /state for the next snapshot, which the client sends as soon as it
// has one, and update() spreads it over the page. Commands go to /input one at
// a time and in order. A replay is shown in the same way.
//
// This is a plain script without modules. It loads last, after the scripts
// that hold its larger parts: Widgets, Preferences, Highlights, Atlas, MapView
// and others. The order below is: the types of a snapshot, the command field,
// protocol and display options, package actions, history, sending, links,
// search and scrolling, routes, maps, logs, announcements, sharing, update()
// and poll(), shortcuts and menus.
// The page's elements, and the command field: one line, or a text area that
// grows when lines wrap.
const el = (id) => document.getElementById(id);
const logView = el("log");
const tailView = el("tail");
const surface = el("surface");
const singleCommand = el("line");
const wrappedCommand = document.createElement("textarea");
// NVDA says "star" for every letter in an element that ever was a password field, so passwords have their own.
// Not on a phone, where another field could close the keyboard.
const passwordCommand = document.createElement("input");
for (const attr of singleCommand.attributes)
    for (const input of [wrappedCommand, passwordCommand])
        input.setAttribute(attr.name, attr.value);
passwordCommand.type = "password";
let field = singleCommand;
let draftEpoch = 0;
for (const input of [singleCommand, wrappedCommand, passwordCommand]) {
    input.addEventListener("input", () => draftEpoch++);
    input.addEventListener("compositionstart", () => draftEpoch++);
}
// Older webviews lack field-sizing. Measure the real textarea so wrapping
// follows the player's font and the space left by the footer controls.
const nativeGrowth = CSS.supports("field-sizing", "content");
function fitCommand() {
    if (nativeGrowth || field !== wrappedCommand || !field.classList.contains("grow"))
        return;
    const style = field.style;
    const line = parseFloat(getComputedStyle(field).lineHeight);
    if (!Number.isFinite(line))
        return;
    const limit = current?.display?.interface.inputRows ?? 1;
    const scroll = field.scrollTop;
    const overflow = style.overflowY;
    // Hide the temporary scrollbar while measuring to avoid a spurious wrap.
    style.overflowY = "hidden";
    style.height = "0px";
    const rows = Math.max(1, Math.min(limit, Math.round(field.scrollHeight / line)));
    style.height = rows * line + "px";
    style.overflowY = overflow;
    field.scrollTop = scroll;
}
if (!nativeGrowth) {
    wrappedCommand.addEventListener("input", fitCommand);
    document.fonts.addEventListener("loadingdone", fitCommand);
    let width = 0;
    new ResizeObserver(([entry]) => {
        if (entry.contentRect.width === width)
            return;
        width = entry.contentRect.width;
        fitCommand();
    }).observe(wrappedCommand);
}
// A native password input stays single-line. A package-defined input box
// also retains its requested dimensions. Only ordinary commands soft-wrap.
function commandRows(settings, secret, customBox) {
    const rows = settings?.inputRows ?? 1;
    const next = secret && !matchMedia("(pointer:coarse)").matches ? passwordCommand
        : !secret && !customBox && rows > 1 ? wrappedCommand : singleCommand;
    if (field !== next) {
        const focused = field === document.activeElement;
        const keep = !secret && !current?.secret;
        next.value = keep ? field.value : "";
        // A field that comes back must not show the next password because the eye was held before.
        reveal.setAttribute("aria-pressed", "false");
        passwordCommand.type = "password";
        singleCommand.type = secret ? "password" : "text";
        if (keep)
            next.setSelectionRange(field.selectionStart ?? 0, field.selectionEnd ?? 0, field.selectionDirection ?? "none");
        field.value = "";
        next.className = field.className;
        next.disabled = field.disabled;
        next.onkeydown = field.onkeydown;
        next.onpaste = field.onpaste;
        if (field.dataset.revision !== undefined)
            next.dataset.revision = field.dataset.revision;
        else
            delete next.dataset.revision;
        field.replaceWith(next);
        field = next;
        if (focused)
            field.focus({ preventScroll: true });
    }
    el("entry").style.setProperty("--command-rows", String(rows));
    wrappedCommand.classList.toggle("grow", !!settings?.inputGrow);
}
// The key to the client, and the state of this view.
const token = window.mistBoot?.token ?? "";
delete window.mistBoot;
const auth = { Authorization: "Bearer " + token };
let current;
let connected = false;
let finished = false;
let lastSize = "", sentSize = "", lastView = "", sizeOurs = true;
let etag = "";
let fontSize = 18;
let paused = false;
let commands = [];
let historyInitialized = false;
let historyServer = "";
const walk = { index: 0, draft: "", prefix: "", shown: "" };
// Which protocols this client agrees to with the game.
var ProtocolOptions;
(function (ProtocolOptions) {
    const panel = el("protocol-options");
    const rows = el("protocol-rows");
    const save = el("protocol-save");
    const status = el("protocol-status");
    const names = {
        GMCP: "Structured game data", MSSP: "Server status", MSDP: "Variable updates",
        MSP: "Game sound", MXP: "Text markup", NAWS: "Window size", CHARSET: "Text encoding",
        "NEW-ENVIRON": "Environment exchange", MNES: "MUD environment variables",
        MTTS: "Terminal capabilities", MCCP: "Compression. Turn it off if the game's text arrives garbled or late.",
        "Screen reader": "Tell the game you use a screen reader via MTTS. Off by default.",
        "TTYPE version": "Include the client version in the terminal name. Off by default."
    };
    let profile;
    let saved;
    const inputs = new Map();
    let revision = 0;
    function open(s) {
        revision++;
        panel.open = false;
        panel.hidden = !s.protocols;
        if (!s.protocols)
            return;
        profile = s.profileGeneration;
        saved = s.protocols.saved;
        el("protocol-defaults").disabled = false;
        rows.replaceChildren();
        inputs.clear();
        save.disabled = false;
        status.textContent = "";
        for (const [key, allowed] of Object.entries(s.protocols.current)) {
            const label = document.createElement("label");
            const text = document.createElement("span");
            const detail = document.createElement("small");
            text.textContent = MenuLanguage.text(key);
            detail.textContent = MenuLanguage.text(names[key] ?? "");
            text.append(detail);
            const value = document.createElement("span");
            value.textContent = MenuLanguage.text(allowed ? "Allowed" : "Off");
            const input = document.createElement("select");
            input.name = key;
            input.setAttribute("aria-label", MenuLanguage.text("{protocol} on next launch").replace("{protocol}", MenuLanguage.text(key)));
            input.add(new Option(MenuLanguage.text("Default"), ""));
            input.add(new Option(MenuLanguage.text("Allow"), "yes"));
            input.add(new Option(MenuLanguage.text("Off"), "no"));
            input.value = saved[key] === undefined ? "" : saved[key] ? "yes" : "no";
            input.onchange = () => status.textContent = "";
            inputs.set(key, input);
            label.append(text, value, input);
            rows.append(label);
        }
    }
    ProtocolOptions.open = open;
    el("protocol-defaults").onclick = () => {
        for (const input of inputs.values())
            input.value = "";
        status.textContent = MenuLanguage.text("Save protocols to restore defaults on next launch.");
    };
    save.onclick = async () => {
        if (!current?.connected || current.secret || current.profileGeneration !== profile || save.disabled)
            return;
        const protocols = {};
        for (const [key, input] of inputs)
            if (input.value)
                protocols[key] = input.value === "yes";
        const started = revision;
        save.disabled = true;
        el("protocol-defaults").disabled = true;
        for (const input of inputs.values())
            input.disabled = true;
        status.textContent = MenuLanguage.text("Saving…");
        try {
            const result = await fetch("/display", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ profile, saved, protocols }), signal: AbortSignal.timeout(6000) });
            if (!result.ok)
                throw Error();
            if (started !== revision)
                return;
            saved = protocols;
            status.textContent = MenuLanguage.text("Saved for the next graphical launch.");
        }
        catch {
            if (started === revision)
                status.textContent = MenuLanguage.text("Save unconfirmed. Reopen settings to check the profile.");
        }
        finally {
            if (started === revision) {
                save.disabled = false;
                el("protocol-defaults").disabled = false;
                for (const input of inputs.values())
                    input.disabled = false;
            }
        }
    };
})(ProtocolOptions || (ProtocolOptions = {}));
// The display preferences dialog.
var DisplayOptions;
(function (DisplayOptions) {
    const button = el("display-open");
    const dialog = el("display");
    const form = el("display-form");
    const status = el("display-status");
    const control = (name) => form.elements.namedItem(name);
    const checks = ["grid", "ids", "round", "borders", "perspective", "tiles", "above", "below"];
    control("tiles").onchange = () => {
        if (control("tiles").checked)
            control("perspective").checked = true;
    };
    const sizes = ["size", "stroke", "exits"];
    const cameraFields = ["cameraDistance", "cameraTilt", "cameraAzimuth", "cameraRoll"];
    function showCamera(values) {
        cameraFields.forEach((name, i) => control(name).value = String(values[i]));
    }
    const magnification = form.elements.namedItem("cameraZoom");
    for (let step = -4; step <= 8; step++) {
        magnification.add(new Option(Math.round(100 * 2 ** (step / 4)) + "%", String(step)));
    }
    el("camera-defaults").onclick = () => {
        showCamera([1, 41, 270, 0]);
        magnification.value = "0";
    };
    let before;
    let changed = false;
    let pending = false;
    function update(s) {
        button.disabled = !s.connected || s.secret || !s.display;
        if (button.disabled)
            dialog.close();
        if (s.display)
            Preferences.apply(s.display.interface);
        // A map toggle is a preview until the player applies or saves preferences.
        // Do not reset local choices on each game update.
        if (s.display && (s.profileGeneration !== current?.profileGeneration ||
            s.display.map.above !== current?.display?.map.above || s.display.map.below !== current?.display?.map.below)) {
            floorsAbove.checked = s.display.map.above;
            floorsBelow.checked = s.display.map.below;
        }
        const columns = s.display?.interface.columns;
        logView.style.setProperty("--line-limit", columns ? columns + "ch" : "none");
        if (s.display && (!current || current.display?.font !== s.display.font || changed)) {
            fontSize = s.display.font;
            logView.style.fontSize = fontSize + "px";
            changed = false;
        }
    }
    DisplayOptions.update = update;
    button.onclick = () => {
        if (pending || button.disabled || !current?.display)
            return;
        ProtocolOptions.open(current);
        before = current.display;
        control("font").value = String(fontSize);
        control("width").value = before.width;
        Preferences.open(before.interface);
        const encoding = el("display-encoding");
        encoding.replaceChildren(new Option(MenuLanguage.text("Use launch setting"), ""), ...current.encodings.map(name => new Option(name, name)));
        encoding.value = before.encoding ?? "";
        el("current-encoding").textContent = MenuLanguage.text("Current") + " · " + current.encoding;
        control("rejoin").value = before.rejoin == null ? "" : String(before.rejoin);
        control("timestamps").checked = before.timestamps;
        control("scrollbar").checked = before.scrollbar;
        for (const key of checks)
            control(key).checked = before.map[key];
        control("above").checked = floorsAbove.checked;
        control("below").checked = floorsBelow.checked;
        const scene = current.map?.perspective;
        magnification.value = String(scene && !scene.tiles && !perspectiveCanvas.hidden ?
            cameraZoom : before.interface.cameraZoom ?? 0);
        const [distance, , , roll] = before.map.camera;
        // The overhead grid view forces its own angles. Keep the profile's values.
        showCamera(scene?.camera[1] && !perspectiveCanvas.hidden ?
            [distance, cameraTilt, cameraAngle, roll] : before.map.camera);
        for (const key of sizes)
            control(key).value = String(before.map[key]);
        status.textContent = "";
        dialog.showModal();
    };
    el("display-close").onclick = () => dialog.close();
    form.onsubmit = async (event) => {
        event.preventDefault();
        if (!current || button.disabled || pending || !dialog.open)
            return;
        const after = { interface: Preferences.read(before.interface), width: control("width").value, font: control("font").valueAsNumber, timestamps: control("timestamps").checked,
            encoding: control("encoding").value || null,
            rejoin: control("rejoin").value ? control("rejoin").valueAsNumber : null,
            scrollbar: control("scrollbar").checked, map: { ...before.map } };
        for (const key of checks)
            after.map[key] = control(key).checked;
        for (const key of sizes)
            after.map[key] = control(key).valueAsNumber;
        const [distance, tilt, azimuth, roll] = cameraFields.map(name => control(name).valueAsNumber);
        after.interface.cameraZoom = Number(magnification.value);
        after.map.camera = [distance, tilt, azimuth % 360, roll % 360];
        const persist = event.submitter === el("display-save");
        pending = true;
        status.textContent = MenuLanguage.text("Applying…");
        try {
            await Preferences.saveTheme(auth);
            const result = await fetch("/display", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ profile: current.profileGeneration, before, after, persist }), signal: AbortSignal.timeout(6000) });
            if (!result.ok)
                throw Error();
            if (!dialog.open)
                return;
            // A context menu opened immediately after closing reads current.display.
            // Wait for a state request started after the write, not an in-flight poll.
            if (!await nextDisplayPoll() || !dialog.open) {
                if (dialog.open)
                    throw Error();
                return;
            }
            // Also apply when the desired settings match the stored ones but
            // differ from the live preview.
            cameraZoom = after.interface.cameraZoom;
            floorsAbove.checked = after.map.above;
            floorsBelow.checked = after.map.below;
            if (current?.map?.perspective?.camera[1]) {
                cameraTilt = tilt;
                cameraAngle = after.map.camera[2];
            }
            drawPerspective(current?.map);
            if (before.font === after.font) {
                changed = true;
                update(current);
            }
            dialog.close();
            notice(MenuLanguage.text(persist ? "Display preferences saved for this profile." : "Display preferences applied for this session."));
        }
        catch {
            status.textContent = MenuLanguage.text("Change unconfirmed. Reopen display settings and check the profile file.");
        }
        finally {
            pending = false;
        }
    };
})(DisplayOptions || (DisplayOptions = {}));
function notice(message) {
    el("notice").textContent = message;
    el("notice").hidden = !message;
}
const extensions = el("extensions");
let actionStamp = "";
let buttonStamp = "";
function activateAction(id) {
    extensions.open = false;
    if (connected && !current?.secret) {
        post({ type: "activate", id }).catch(() => notice("Command delivery unconfirmed."));
    }
}
function renderActions(active) {
    const actions = current?.actions ?? [];
    const stamp = JSON.stringify([active, actions]);
    if (stamp === actionStamp)
        return;
    actionStamp = stamp;
    const bar = el("addon-buttons"), menu = el("addon-menu");
    bar.replaceChildren();
    menu.replaceChildren();
    const button = (item, toolbar) => {
        const node = document.createElement("button");
        node.disabled = !active || !item.enabled;
        node.title = item.tooltip;
        node.textContent = item.name;
        node.dataset.action = String(item.id);
        if (item.checked !== null)
            node.setAttribute("aria-pressed", String(item.checked));
        if (item.pinned)
            node.classList.add("pinned");
        if (item.icon && [...item.icon].length <= 3) {
            const glyph = document.createElement("span");
            glyph.setAttribute("aria-hidden", "true");
            glyph.textContent = item.icon + " ";
            node.prepend(glyph);
        }
        if (!toolbar && item.shortcut) {
            const key = document.createElement("kbd");
            key.textContent = item.shortcut;
            node.append(key);
        }
        if (toolbar && item.pulse && !node.disabled) {
            const [a, b, ms] = item.pulse;
            node.style.setProperty("--from", a);
            node.style.setProperty("--to", b);
            node.style.animationDuration = Math.max(ms, 300) + "ms";
            node.classList.add("pulsing");
        }
        node.onclick = () => activateAction(item.id);
        return node;
    };
    const groups = new Map();
    for (const item of [...actions].sort((a, b) => Number(b.pinned) - Number(a.pinned))) {
        if (item.toolbar)
            bar.append(button(item, true));
        if (!item.menu)
            continue;
        let parent = menu;
        const path = [];
        for (const part of item.path) {
            path.push(part);
            const id = JSON.stringify(path);
            let group = groups.get(id);
            if (!group) {
                group = document.createElement("details");
                const label = document.createElement("summary");
                label.textContent = part;
                group.append(label);
                groups.set(id, group);
                parent.append(group);
            }
            parent = group;
        }
        parent.append(button(item, false));
    }
    extensions.hidden = !menu.childElementCount;
    if (!active || extensions.hidden)
        extensions.open = false;
    el("addon-actions").hidden = !actions.length;
}
document.addEventListener("pointerdown", event => {
    if (!extensions.contains(event.target))
        extensions.open = false;
});
extensions.addEventListener("keydown", event => {
    if (event.key === "Escape") {
        extensions.open = false;
        extensions.querySelector("summary")?.focus();
    }
});
// History stays in this view unless the launcher opted into a history file.
// No query or command text is sent by the picker, even on removal.
var Recall;
(function (Recall) {
    const open = el("history");
    const dialog = el("recall");
    const filter = el("recall-filter");
    const list = el("recall-list");
    const saved = el("recall-saved");
    const limit = el("recall-limit");
    let displayedLimit;
    const apply = el("recall-apply");
    function updateLimit() {
        const visible = saved.checked && current?.historyLimit != null && current?.historyRevision != null;
        el("recall-policy").hidden = !visible;
        limit.disabled = !visible || busy;
        apply.disabled = limit.disabled || limit.valueAsNumber === current?.historyLimit;
    }
    const remove = el("recall-remove");
    const clear = el("recall-clear");
    let rows = [];
    let active = 0;
    let revision;
    let busy = false;
    function select(index) {
        active = index;
        for (const row of list.children)
            row.setAttribute("aria-selected", String(row === list.children[index]));
        const item = list.children[index];
        if (item) {
            filter.setAttribute("aria-activedescendant", item.id);
            item.scrollIntoView({ block: "nearest" });
        }
        else
            filter.removeAttribute("aria-activedescendant");
    }
    function refresh() {
        const query = filter.value.toLowerCase();
        const source = saved.checked ? (current?.savedCommands ?? []) : commands;
        // A delayed command acknowledgement updates the list revision while
        // the user is editing. Only a policy change should reset their draft.
        if (displayedLimit !== current?.historyLimit) {
            displayedLimit = current?.historyLimit;
            limit.value = String(displayedLimit ?? "");
        }
        revision = current?.historyRevision;
        updateLimit();
        rows = source.map((text, index) => ({ text, index })).reverse().filter(r => r.text.toLowerCase().includes(query));
        list.replaceChildren(...rows.map((r, i) => {
            const item = document.createElement("div");
            item.id = "recall-" + i;
            item.setAttribute("role", "option");
            item.textContent = r.text;
            item.onclick = () => use(i);
            return item;
        }));
        select(0);
        clear.disabled = !source.length || busy;
        remove.disabled = !rows.length || busy;
        saved.disabled = busy || revision == null;
        el("recall-message").textContent = rows.length ? rows.length + " of " + source.length : "No commands found";
    }
    function close() {
        dialog.close();
        list.replaceChildren();
        rows = [];
        filter.value = "";
        saved.checked = false;
        el("recall-message").textContent = "";
    }
    Recall.close = close;
    function use(i) {
        const row = rows[i];
        if (!row || busy || !dialog.open || !connected || current?.secret)
            return;
        close();
        walk.index = commands.length;
        field.value = row.text;
        fitCommand();
        field.focus();
        field.setSelectionRange(row.text.length, row.text.length);
    }
    function show() {
        if (open.disabled || busy || document.querySelector("dialog[open]"))
            return;
        closeFind();
        dialog.showModal();
        refresh();
        filter.focus();
    }
    function update(enabled) {
        open.disabled = !enabled;
        if (!enabled)
            close();
        else if (dialog.open && revision !== current?.historyRevision) {
            if (current?.historyRevision == null)
                saved.checked = false;
            refresh();
        }
    }
    Recall.update = update;
    async function forget(all) {
        if (!current || current.secret || !connected || !dialog.open || busy)
            return;
        const row = rows[active];
        if (!row && !all)
            return;
        const scope = saved.checked ? "the saved history file" : "this window’s recall list";
        if (!confirm("Remove " + (all ? "all commands, including filtered entries," : "the selected command") + " from " + scope + "?"))
            return;
        if (!saved.checked) {
            if (all)
                commands = [];
            else
                commands.splice(row.index, 1);
            walk.index = commands.length;
            refresh();
            filter.focus();
            return;
        }
        await editSaved(all ? "all" : { index: row.index });
    }
    async function editSaved(target) {
        if (!current || current.secret || !connected || !dialog.open || busy || !saved.checked || revision == null)
            return;
        const generation = current.profileGeneration;
        const expected = revision;
        const adjusting = typeof target === "object" && "limit" in target;
        busy = true;
        updateLimit();
        remove.disabled = clear.disabled = saved.disabled = true;
        try {
            const response = await fetch("/forget-history", {
                method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ generation, revision: expected, target }),
                signal: AbortSignal.timeout(5000),
            });
            if (!response.ok)
                throw Error();
            if (dialog.open)
                el("recall-message").textContent = adjusting ?
                    "Saved file limit updated." : "Removed from file. Window recall is separate.";
        }
        catch {
            if (dialog.open)
                el("recall-message").textContent = "Change unconfirmed. Check the file before retrying.";
        }
        finally {
            busy = false;
            if (dialog.open) {
                remove.disabled = !rows.length;
                clear.disabled = !current?.savedCommands?.length;
                saved.disabled = current?.historyRevision == null;
                updateLimit();
                filter.focus();
            }
        }
    }
    open.onclick = show;
    dialog.oncancel = e => { e.preventDefault(); close(); field.focus(); };
    el("recall-close").onclick = () => { close(); field.focus(); };
    saved.onchange = () => {
        limit.value = String(current?.historyLimit ?? "");
        refresh();
        filter.focus();
    };
    limit.oninput = updateLimit;
    apply.onclick = () => {
        if (!limit.reportValidity() || current?.historyLimit == null || apply.disabled)
            return;
        const n = limit.valueAsNumber;
        const count = (current.savedCommands?.length ?? 0) - n;
        const question = n === 0 ? "Clear all saved commands and stop saving to this file?" :
            current.historyLimit === 0 ? "Start saving up to " + n + " commands to this file?" :
                count > 0 ? "Permanently remove the oldest " + count + " saved command(s), including filtered entries?" : "";
        if (!question || confirm(question))
            void editSaved({ limit: n });
    };
    remove.onclick = () => void forget(false);
    clear.onclick = () => void forget(true);
    filter.oninput = refresh;
    filter.onkeydown = e => {
        if (e.isComposing)
            return;
        if (e.key === "Enter")
            use(active);
        else if (rows.length && (e.key === "ArrowDown" || (e.key === "r" && e.ctrlKey)))
            select((active + 1) % rows.length);
        else if (rows.length && e.key === "ArrowUp")
            select((active + rows.length - 1) % rows.length);
        else
            return;
        e.preventDefault();
    };
    function shortcut(e) {
        if (!e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || e.key.toLowerCase() !== "r" || e.isComposing || open.disabled)
            return false;
        e.preventDefault();
        show();
        return true;
    }
    Recall.shortcut = shortcut;
})(Recall || (Recall = {}));
// Only change the rendering. History, dispatch and shortcuts always use
// the server's secret flag, even while the user is holding the eye.
const reveal = el("reveal-password");
function showPassword(show) {
    if (show && (!connected || !current?.secret || reveal.hidden))
        return;
    if (show === (reveal.getAttribute("aria-pressed") === "true"))
        return;
    reveal.setAttribute("aria-pressed", String(show));
    const input = field === passwordCommand ? passwordCommand : singleCommand;
    input.type = show || !current?.secret ? "text" : "password";
}
function maskPassword() { showPassword(false); }
reveal.onpointerdown = event => {
    if (!event.isPrimary || event.button !== 0)
        return;
    event.preventDefault();
    reveal.setPointerCapture(event.pointerId);
    showPassword(true);
};
reveal.onpointerup = reveal.onpointercancel = reveal.onlostpointercapture = maskPassword;
reveal.onkeydown = event => {
    if (event.key !== " " && event.key !== "Enter")
        return;
    event.preventDefault();
    if (!event.repeat)
        showPassword(true);
};
reveal.onkeyup = maskPassword;
window.addEventListener("blur", maskPassword);
window.addEventListener("pagehide", maskPassword);
document.addEventListener("visibilitychange", maskPassword);
document.addEventListener("focusout", maskPassword);
for (const type of ["copy", "cut", "dragstart"])
    for (const input of [singleCommand, passwordCommand]) {
        input.addEventListener(type, event => {
            if (current?.secret)
                event.preventDefault();
        });
    }
// The browser copies text with the colors it shows. Those of the game belong there, not the corrected ones.
for (const type of ["copy", "cut", "dragstart"])
    OwnWindow.onDocument(type, event => {
        const { dataset } = event.target.ownerDocument.documentElement, kind = dataset.colorVision;
        if (!kind)
            return;
        delete dataset.colorVision;
        setTimeout(() => { if (current?.display?.interface.colorVision)
            dataset.colorVision ??= kind; });
    }, true);
// Reconnect and Disconnect share one place, in the Games menu and on the toolbar.
// It shows the one that applies, or the last one, disabled, while neither does.
const swapGuard = 400;
let swappedAt = -Infinity;
function swapConnection(applies) {
    const quit = el("quit"), redial = el("reconnect");
    const pair = () => [quit, redial, ...document.querySelectorAll("#toolbar .swap button")];
    const held = pair().find(button => button === document.activeElement);
    redial.disabled = applies !== "reconnect";
    // Its shortcut also ends a game that is offline.
    // While Mist is redialing it also stops that.
    quit.disabled = finished;
    const shown = applies === "quit" ? quit : redial, other = shown === quit ? redial : quit;
    if (!applies || !shown.hasAttribute("data-swapped"))
        return;
    shown.removeAttribute("data-swapped");
    other.setAttribute("data-swapped", "");
    swappedAt = performance.now();
    followToolbar();
    // The keyboard stays in this place.
    if (held)
        (held === other ? shown : document.querySelector(`#toolbar [data-for="${shown.id}"]`))?.focus();
}
// A click meant for the button that was just there must not do the opposite.
document.addEventListener("click", event => {
    if (event.detail > 0 && performance.now() - swappedAt < swapGuard && event.target instanceof Element &&
        event.target.closest("#quit,#reconnect,#toolbar .swap")) {
        event.preventDefault();
        event.stopImmediatePropagation();
    }
}, true);
// Most updates change none of this. Writing the same text again would still make
// the browser lay out the page once more before new game text shows.
function say(node, text) { if (node.textContent !== text)
    node.textContent = text; }
// The connection status, and the controls that need a connection.
function setStatus(active, message, transient = false, reconnectOnly = false) {
    reveal.hidden = !active || !current?.secret || current.display?.interface.passwordButton === false;
    if (reveal.hidden)
        maskPassword();
    if (!active || current?.secret)
        draftEpoch++;
    connected = active;
    if (!active)
        invalidateInspection();
    RoomInspector.update();
    Variables.update();
    Backups.update(transient);
    ConnectionHealth.update();
    SpeechOutput.caption(active ? current : undefined);
    if (current)
        ConsoleReview.update(active ? current : { ...current, connected: false });
    ActionPalette.update();
    const enabled = active && !current?.secret;
    PackageManager.update(enabled && !current?.replay, transient);
    for (const button of automationButtons)
        button.disabled = !enabled || !!current?.replay;
    Recall.update(enabled);
    MultiCommand.update(enabled);
    if (!enabled) {
        for (const button of OwnWindow.queryAll("#extra-maps button:not(.tile-actions button, .map-view button), .map-view [data-camera], .view-close"))
            button.disabled = true;
    }
    renderActions(enabled && !current?.automationPaused);
    renderButtons(enabled && !current?.automationPaused);
    if (!enabled && !current?.replay) {
        shareButton.disabled = true;
        shareDialog.close();
    }
    if (!enabled) {
        if (!menuOffline)
            closeLinkMenu();
        roomTools.close();
    }
    MxpReview.refresh();
    GameUrl.refresh();
    for (const button of OwnWindow.queryAll("#log button, #tail button, :is(#widgets,#panels) .miniconsole button")) {
        button.disabled = !enabled;
    }
    Atlas.refresh();
    renderWalk();
    Widgets.enableCommands(connected && !current?.secret);
    say(el("status"), MenuLanguage.text(message));
    el("status").classList.toggle("live", active);
    if (!transient)
        Speak.connected(active ? "on" : message === "Reconnecting" ? "retry" : "off");
    field.disabled = !active && !reconnectOnly;
    // One missed answer changes nothing about the connection.
    if (!transient)
        swapConnection(finished ? "" : active || current?.replay ? "quit" : reconnectOnly ? "reconnect" : "");
    el("send").disabled = field.disabled;
    refreshEmoji({ encoding: current?.encoding, off: !active || !!current?.secret || !!current?.replay });
    for (const btn of document.querySelectorAll("#pad button")) {
        btn.disabled = !active || !!current?.secret;
    }
    if (!active) {
        el("display").close();
        // A missed /state response disables sending but doesn't end the session.
        // Never carry password fields or credential commands through an outage.
        if (!reconnectOnly && (!transient || !current?.connected || current.secret || credentialCommand(field.value))) {
            field.value = "";
        }
        if (!current?.replay)
            lastSize = "";
        fitCommand();
    }
    RetryBar.update(transient || finished);
    StuckBar.update(transient || finished);
}
async function post(command) {
    await submitInput(command);
}
// Requests travel on several connections and can overtake each other, so each
// waits for the one before it. The time limit starts here: a command stuck
// behind a stalled host is dropped and reported, never sent late.
let inputDelivery = Promise.resolve();
function submitInput(command) {
    const body = JSON.stringify(command), signal = AbortSignal.timeout(4000);
    const delivery = inputDelivery.then(async () => {
        const result = await fetch("/input", {
            method: "POST",
            headers: { ...auth, "Content-Type": "application/json" },
            body,
            signal,
        });
        if (!result.ok)
            throw Error("Command rejected");
        return result;
    });
    inputDelivery = delivery.catch(() => { });
    return delivery;
}
// Skips that queue: the session may be stuck in a script and answer nothing else.
function sendNow(command) {
    return fetch("/input", {
        method: "POST",
        headers: { ...auth, "Content-Type": "application/json" },
        body: JSON.stringify(command),
        signal: AbortSignal.timeout(4000),
    });
}
async function emergencyStop(generation) {
    const call = StuckBar.doomed();
    if (call) {
        const ended = await sendNow({ type: "endmist", call });
        if (ended.ok)
            return over();
        // It has stopped after all, so an ordinary stop is what is left to do.
        if (ended.status !== 409)
            throw Error("Command rejected");
    }
    const result = await sendNow({ type: "pauseautomation", generation, paused: true });
    if (!result.ok)
        throw Error("Command rejected");
}
/** This game's M*st is ending. */
function over() {
    finished = true;
    setStatus(false, "Disconnected");
}
// The server reports a script that has held up the session for some seconds.
let scriptsBusy = false;
function showBusy(header) {
    StuckBar.report(header);
    if (scriptsBusy === (header !== null))
        return;
    scriptsBusy = header !== null;
    if (current)
        updateMenuState(current);
}
async function widgetImage(path) {
    try {
        const image = await fetch("/art?path=" + encodeURIComponent(path), {
            headers: auth,
            signal: AbortSignal.timeout(10000),
        });
        if (!image.ok)
            return null;
        const blob = await image.blob();
        return URL.createObjectURL(blob);
    }
    catch {
        return null;
    }
}
function sendWidgetCommand(name, text) {
    if (!connected || current?.secret)
        return;
    post({ type: "widgetcommand", name, text }).catch(() => notice("Widget command delivery unconfirmed."));
}
const MOVE_INTERVAL = 40;
let pointerDelivery = Promise.resolve();
let pointerPending = 0;
let heldMove;
let lastMove = -Infinity;
let moveTimer = 0;
function sendWidgetClick(...item) {
    const kind = item[3]?.kind;
    if (kind === "move") {
        heldMove = item;
        offerMove();
        return;
    }
    deliverMove();
    deliverWidgetEvent(item);
    // The first motion of a drag is not delayed by motion before the press.
    if (kind === "press" || kind === "double")
        lastMove = -Infinity;
}
function offerMove() {
    // A finished delivery offers the move again.
    if (!heldMove || moveTimer || pointerPending > 2)
        return;
    const wait = lastMove + MOVE_INTERVAL - performance.now();
    if (wait <= 0)
        return deliverMove();
    moveTimer = setTimeout(() => {
        moveTimer = 0;
        offerMove();
    }, wait);
}
function deliverMove() {
    if (!heldMove)
        return;
    const item = heldMove;
    heldMove = undefined;
    lastMove = performance.now();
    deliverWidgetEvent(item);
}
function deliverWidgetEvent([name, x, y, event]) {
    if (!connected || current?.secret || pointerPending >= 24)
        return;
    pointerPending++;
    pointerDelivery = pointerDelivery.then(async () => {
        try {
            if (connected && !current?.secret)
                await post({ type: "click", name, x, y, event });
        }
        catch {
            notice("Could not send widget event.");
        }
        finally {
            pointerPending--;
            offerMove();
        }
    });
}
// Scripts that query getMousePosition need surface coordinates even over
// blank space. Coalesce fast motion and keep only one request in flight.
let lastMotion;
let sendingMotion = false;
async function reportMotion() {
    sendingMotion = true;
    try {
        while (lastMotion && current?.trackMouse && !current.secret) {
            const point = lastMotion;
            lastMotion = undefined;
            await post({ type: "mouseposition", ...point }).catch(() => { });
            await new Promise(resolve => setTimeout(resolve, 25));
        }
    }
    finally {
        sendingMotion = false;
    }
}
surface.addEventListener("mousemove", event => {
    if (!current?.trackMouse || current.secret)
        return;
    const bounds = surface.getBoundingClientRect();
    const x = Math.floor(event.clientX - bounds.left);
    const y = Math.floor(event.clientY - bounds.top);
    if (x < 0 || y < 0 || x >= bounds.width || y >= bounds.height)
        return;
    lastMotion = { x, y };
    if (!sendingMotion)
        void reportMotion();
});
// Report the size of the output, in pixels and in characters.
const coarsePointer = matchMedia("(pointer: coarse)");
const canHover = matchMedia("(hover: hover)");
coarsePointer.addEventListener("change", resize);
canHover.addEventListener("change", resize);
window.addEventListener("resize", resize);
const pen = document.createElement("canvas").getContext("2d");
// The widths of characters, measured once for each font and screen.
const widths = new Map();
document.fonts.addEventListener("loadingdone", () => { widths.clear(); resize(); });
function widthOf(text, font) {
    const key = devicePixelRatio + " " + text.length + " " + font;
    let width = widths.get(key);
    if (width === undefined) {
        if (widths.size > 500)
            widths.clear();
        pen.font = font;
        widths.set(key, width = pen.measureText(text).width);
    }
    return width;
}
function resize() {
    if (!connected && !current?.replay)
        return;
    const css = getComputedStyle(logView);
    const width = logView.clientWidth - parseFloat(css.paddingLeft) - parseFloat(css.paddingRight);
    const height = logView.clientHeight - parseFloat(css.paddingTop) - parseFloat(css.paddingBottom);
    // A package can reserve almost all of a small window. Keep reporting
    // size changes so its resize handler gets a chance to adapt.
    if (!surface.clientWidth || !surface.clientHeight)
        return;
    const view = innerWidth + "x" + innerHeight;
    if (!sizeOurs && view === lastView)
        return;
    // Lines are wrapped at this width, so allow for the rounding of clientWidth.
    const fit = Math.max(1, Math.floor((width - .5) / widthOf("M", css.fontSize + " " + css.fontFamily)));
    const cols = Math.min(fit, current?.display?.interface.columns ?? fit);
    const rows = Math.max(1, Math.floor(height / parseFloat(css.lineHeight)));
    // Scripts wrap the text of their windows themselves, so they need the real width of a character. It does not
    // grow evenly with the size: some screens round it to whole pixels. The family is that of consoleFont().
    const advance = Array.from({ length: 24 }, (_, i) => Math.round(widthOf("M".repeat(64), (i + 1) + "pt Bitstream Vera Sans Mono, monospace") / 64 * 1e4) / 1e4);
    const device = { coarse: coarsePointer.matches, hover: canHover.matches, ratio: devicePixelRatio, advance };
    const size = { type: "resize", width: surface.clientWidth, height: surface.clientHeight, cols, rows, device };
    const key = JSON.stringify(size);
    if (key === lastSize)
        return;
    lastSize = key;
    lastView = view;
    sentSize = size.width + "," + size.height;
    sizeOurs = true;
    post(size).catch(() => {
        if (lastSize !== key)
            return; // A newer size is on its way.
        lastSize = lastView = ""; // Else the game's old size would stop the retry.
        setTimeout(resize, 1000);
    });
    // Only now, or the page that had the layout would still answer for its own docks.
    Widgets.reportSizes(true);
}
// Windows are laid out for one size. When the game is open in several pages,
// the page used or resized last decides. The others must not take it back.
function takeSize(size) {
    sizeOurs = !size || size.join() === sentSize;
    Widgets.reportSizes(sizeOurs);
}
function claimSize() {
    if (sizeOurs)
        return;
    sizeOurs = true;
    lastSize = "";
    resize();
}
OwnWindow.onDocument("pointerup", claimSize, true);
OwnWindow.onDocument("keydown", claimSize, true);
OwnWindow.onWindow("focus", claimSize);
// The original dim ANSI palette assumes a black background. Use brighter
// counterparts on the console background, leaving explicit backgrounds alone.
const darkPalette = {
    "#c0c0c0": "#dce7e9",
    "#800000": "#fd8986",
    "#008000": "#86dc9e",
    "#808000": "#efcd85",
    "#000080": "#8caeff",
    "#800080": "#d5a3ec",
    "#008080": "#72d4cb",
};
// The host owns the callback. Only the opaque ID and choice go back.
const linkMenu = document.createElement("div");
linkMenu.id = "link-menu";
linkMenu.setAttribute("role", "menu");
linkMenu.hidden = true;
document.body.append(linkMenu);
let menuOwner;
let menuRoom = { width: 0, height: 0 };
let menuOffline = false; // Only copies text, so it needs no connection.
function closeLinkMenu(restoreFocus = false) {
    // A dialog may be gone for good, with the menu that was open in it.
    if (linkMenu.parentElement?.closest("dialog,[popover]"))
        document.body.append(linkMenu);
    if (!menuOwner)
        return;
    const owner = menuOwner;
    menuOwner = undefined;
    if (menuOffline)
        owner.removeAttribute("aria-expanded"); // Any text can own that menu.
    else
        owner.setAttribute("aria-expanded", "false");
    linkMenu.hidden = true;
    linkMenu.replaceChildren();
    if (restoreFocus)
        owner.focus({ preventScroll: true });
}
function chooseLink(id, choice) {
    closeLinkMenu(true);
    if (!connected || current?.secret)
        return;
    post({ type: "link", id, choice }).catch(() => notice("Link action delivery unconfirmed."));
}
function openLinkMenu(owner, link) {
    openActionMenu(owner, link.hint || owner.textContent || "Link actions", link.actions, index => chooseLink(link.id, index));
}
function openActionMenu(owner, title, actions, choose, at, tips, offline = false) {
    const toggle = !at && owner === menuOwner;
    closeLinkMenu();
    if (toggle || !offline && (!connected || current?.secret))
        return;
    menuOffline = offline;
    menuOwner = owner;
    owner.setAttribute("aria-expanded", "true");
    linkMenu.setAttribute("aria-label", title);
    actions.forEach((label, index) => {
        const item = document.createElement("button");
        item.type = "button";
        item.setAttribute("role", "menuitem");
        item.tabIndex = -1;
        item.textContent = label || "Action " + (index + 1);
        if (tips?.[index])
            item.title = tips[index];
        item.onclick = () => choose(index);
        linkMenu.append(item);
    });
    // In the window that was clicked, which may be a separate one.
    const doc = owner.ownerDocument, { innerWidth, innerHeight } = OwnWindow.home(owner);
    // An open dialog covers everything outside it.
    const host = owner.closest("dialog[open],:popover-open") ?? doc.body;
    if (linkMenu.parentElement !== host)
        host.append(linkMenu);
    linkMenu.hidden = false;
    linkMenu.scrollTop = 0;
    menuRoom = { width: innerWidth, height: innerHeight };
    const box = at ? new DOMRect(at.clientX, at.clientY) : owner.getBoundingClientRect();
    const below = box.bottom + 4;
    const above = box.top - linkMenu.offsetHeight - 4;
    linkMenu.style.left = Math.max(8, Math.min(box.left, innerWidth - linkMenu.offsetWidth - 8)) + "px";
    linkMenu.style.top = Math.max(8, below + linkMenu.offsetHeight + 8 <= innerHeight ? below : above) + "px";
    linkMenu.querySelector("button").focus({ preventScroll: true });
}
// Capture selection before focus moves into the popup. The console buffer
// and DOM both count UTF-16 units. Mudlet's second endpoint is inclusive.
function consoleSelection(output) {
    const selection = OwnWindow.home(output).getSelection();
    if (!selection?.rangeCount || selection.isCollapsed)
        return null;
    const range = selection.getRangeAt(0);
    function point(node, offset, end) {
        if (!output.contains(node) || node === output)
            return;
        let row = node;
        while (row.parentNode && row.parentNode !== output)
            row = row.parentNode;
        const origin = row.dataset?.origin;
        if (!origin)
            return;
        const [y, base, marker] = origin.split(",").map(Number);
        const prefix = output.ownerDocument.createRange();
        prefix.selectNodeContents(row);
        prefix.setEnd(node, offset);
        const x = base + prefix.toString().length - Number(end);
        return x < 0 ? undefined : [x, y, marker];
    }
    const a = point(range.startContainer, range.startOffset, false);
    const b = point(range.endContainer, range.endOffset, true);
    return a && b ? [a, b] : null;
}
const searchReview = el("search-review");
const searchProviders = {
    google: ["Google", "https://www.google.com/search"],
    duckduckgo: ["DuckDuckGo", "https://duckduckgo.com/"],
    bing: ["Bing", "https://www.bing.com/search"]
};
function reviewSearch(provider, query, generation) {
    const [name, base] = provider;
    const preview = searchReview.querySelector("p");
    const [cancel, open] = searchReview.querySelectorAll("button");
    el("search-review-title").textContent = MenuLanguage.text("Review search") + " · " + name;
    preview.textContent = query;
    cancel.textContent = MenuLanguage.text("Cancel");
    open.textContent = MenuLanguage.text("Open in browser");
    open.onclick = event => {
        if (!event.isTrusted || !searchReview.open || !connected || !current || current.secret ||
            current.replay || current.profileGeneration !== generation)
            return;
        searchReview.close();
        window.open(base + "?" + new URLSearchParams({ q: query }), "_blank", "noopener,noreferrer");
    };
    searchReview.onclose = () => { if (searchReview.open)
        return; preview.textContent = ""; open.onclick = null; };
    searchReview.showModal();
}
// Freeze visible formatting before the menu takes focus. Build a new fragment
// from selected text only. Live nodes carry URLs, actions and row metadata.
function formattedSelection(output, range, text) {
    if (text.length > 65536)
        return;
    const pre = document.createElement("pre");
    pre.style.fontFamily = "monospace";
    const base = getComputedStyle(output);
    pre.style.backgroundColor = base.backgroundColor;
    pre.style.color = base.color;
    const walker = document.createTreeWalker(output, NodeFilter.SHOW_TEXT);
    let offset = 0, runs = 0;
    while (walker.nextNode()) {
        const node = walker.currentNode;
        if (!range.intersectsNode(node))
            continue;
        const part = node.data.slice(node === range.startContainer ? range.startOffset : 0, node === range.endContainer ? range.endOffset : undefined);
        if (!part)
            continue;
        // Selection.toString() includes line breaks between block rows. Refuse
        // rich copy if the text nodes and the browser selection disagree.
        while (text[offset] === "\n" && !part.startsWith("\n")) {
            pre.append("\n");
            offset++;
        }
        if (!text.startsWith(part, offset) || ++runs > 2048)
            return;
        offset += part.length;
        const span = document.createElement("span");
        span.textContent = part;
        const style = getComputedStyle(node.parentElement);
        span.style.color = style.color;
        if (Number(style.fontWeight) >= 600)
            span.style.fontWeight = "bold";
        if (style.fontStyle === "italic")
            span.style.fontStyle = "italic";
        const lines = new Set();
        for (let el = node.parentElement; el && el !== output; el = el.parentElement) {
            const css = getComputedStyle(el);
            if (!span.style.backgroundColor && css.backgroundColor !== "rgba(0, 0, 0, 0)")
                span.style.backgroundColor = css.backgroundColor;
            for (const line of ["underline", "line-through"])
                if (css.textDecorationLine.includes(line))
                    lines.add(line);
        }
        span.style.textDecoration = [...lines].join(" ");
        pre.append(span);
    }
    const tail = text.slice(offset);
    if (!runs || /[^\n]/.test(tail))
        return;
    pre.append(tail);
    return pre.outerHTML;
}
async function copyConsoleText(text, html, { navigator } = window) {
    try {
        if (html) {
            const data = { "text/plain": new Blob([text], { type: "text/plain" }),
                "text/html": new Blob([html], { type: "text/html" }) };
            await navigator.clipboard.write([new ClipboardItem(data)]);
        }
        else
            await navigator.clipboard.writeText(text);
    }
    catch {
        notice("Clipboard unavailable. Use Ctrl+C for plain text.");
    }
}
// Selected text anywhere else: help, dialogs, notices and labels.
function copyMenu(event, target) {
    const view = OwnWindow.home(target), selected = view.getSelection();
    if (event.defaultPrevented || !selected || selected.isCollapsed || !selected.containsNode(target, true))
        return;
    const text = selected.toString().replace(/\r\n?/g, "\n");
    if (!text.trim())
        return;
    event.preventDefault();
    const before = target.ownerDocument.activeElement;
    openActionMenu(target, "Selected text", ["Copy"], () => {
        closeLinkMenu();
        before?.focus({ preventScroll: true });
        void copyConsoleText(text, undefined, view);
    }, event, ["Copy selected text"], true);
}
OwnWindow.onDocument("contextmenu", event => {
    const target = OwnWindow.element(event.target);
    if (event.shiftKey || !target || target.closest("input,textarea,select,[contenteditable]"))
        return;
    const output = target.closest(".mini-output,#log,#tail,.miniconsole");
    if (!output)
        return copyMenu(event, target);
    // Without the game, or before it may see input, text can still be copied.
    const live = connected && !!current && !current.secret;
    const view = OwnWindow.home(output);
    const name = output === logView || output === tailView ? "main" : output.closest("[data-name]")?.dataset.name;
    const actions = name && !(output === logView && savedPage) && !target.closest("button,a")
        && live ? current?.mouseActions ?? [] : [];
    const selected = view.getSelection();
    const generation = current?.profileGeneration;
    const text = selected && !selected.isCollapsed &&
        output.contains(selected.anchorNode) && output.contains(selected.focusNode)
        ? selected.toString().replace(/\r\n?/g, "\n") : "";
    if (!text && (!actions.length || event.defaultPrevented))
        return;
    event.preventDefault();
    const usable = text && live && !current?.replay;
    const selection = consoleSelection(output);
    const labels = actions.map(a => a[1]), hints = actions.map(a => a[2]);
    const add = (label, hint) => {
        hints.push(hint);
        return labels.push(label) - 1;
    };
    const highlight = usable && current?.highlights ? add("Add highlight…", "Create a highlight rule from selected text") : -1;
    const trigger = usable && !/[\r\n]/.test(text) && text.length <= 4096 &&
        !el("automation-triggers").disabled
        ? add("Add trigger…", "Draft a trigger that matches this literal text") : -1;
    const engine = current?.display?.interface.webSearch;
    const provider = engine && engine !== "off" ? searchProviders[engine] : undefined;
    const query = text.trim();
    const web = usable && provider && query && query.length <= 512 && !/[\x00-\x1f\x7f]/.test(query)
        ? add(MenuLanguage.text("Search with {engine}…").replace("{engine}", provider[0]), provider[1]) : -1;
    const copy = text ? add("Copy", "Copy selected text") : -1;
    const html = text && selected?.rangeCount === 1
        ? ColorVision.original(output.ownerDocument, () => formattedSelection(output, selected.getRangeAt(0), text)) : undefined;
    const formatted = html && typeof ClipboardItem !== "undefined" && typeof navigator.clipboard?.write === "function"
        ? add("Copy with formatting", "Copy text and colours for rich text editors") : -1;
    const markup = html ? add("Copy as HTML", "Copy HTML source without links or commands") : -1;
    openActionMenu(output, "Console actions", labels, index => {
        closeLinkMenu(true);
        if (index === copy)
            return void copyConsoleText(text, undefined, view);
        if (index === formatted)
            return void copyConsoleText(text, html, view);
        if (index === markup && html)
            return void copyConsoleText(html, undefined, view);
        if (!connected || !current || current.secret || current.profileGeneration !== generation)
            return;
        if (index >= actions.length && current.replay)
            return;
        if (index === web || index === highlight || index === trigger)
            OwnWindow.toMain(); // Their dialogs open there.
        if (index === web && provider)
            return reviewSearch(provider, query, generation);
        if (index === highlight)
            return Highlights.open(text);
        if (index === trigger)
            return openAutomation(el("automation-triggers"), text);
        post({ type: "mousemenu", name, id: actions[index][0], selection })
            .catch(() => notice("Console action delivery unconfirmed."));
    }, event, hints, !actions.length && !usable);
});
linkMenu.onkeydown = (event) => {
    if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation(); // Not also the dialog the menu is in.
        closeLinkMenu(true);
        return;
    }
    const items = [...linkMenu.querySelectorAll("button")];
    const index = items.findIndex((item) => item === linkMenu.ownerDocument.activeElement);
    const next = new Map([
        ["ArrowUp", index - 1],
        ["ArrowDown", index + 1],
        ["Home", 0],
        ["End", items.length - 1],
    ]).get(event.key);
    if (next === undefined)
        return;
    event.preventDefault();
    items[(next + items.length) % items.length].focus();
};
for (const event of ["pointerdown", "focusin"]) {
    OwnWindow.onDocument(event, (ev) => {
        const target = ev.target;
        if (!menuOwner || !target.nodeType || linkMenu.contains(target))
            return;
        // Only a button closes its menu itself. The owner can also be a whole console.
        if (menuOwner.tagName !== "BUTTON" || !menuOwner.contains(target))
            closeLinkMenu();
    });
}
// A click in another pane or program is not seen here. Opening the menu in a
// separate window also blurs this one, so look once the focus has settled.
OwnWindow.onWindow("blur", () => setTimeout(() => {
    if (!linkMenu.ownerDocument.hasFocus())
        closeLinkMenu();
}));
// A phone's keyboard folds away when the menu takes the focus. The window only gets
// taller then, so the menu is still in its place.
OwnWindow.onWindow("resize", () => {
    const { innerWidth, innerHeight } = OwnWindow.home(linkMenu);
    if (innerWidth !== menuRoom.width || innerHeight < menuRoom.height)
        closeLinkMenu();
});
// Its window may be closing, so take the menu home first.
OwnWindow.onChange(() => {
    if (linkMenu.ownerDocument === document && !(menuOwner && menuOwner.ownerDocument !== document))
        return;
    closeLinkMenu();
    document.body.append(linkMenu);
});
function linkButton(link) {
    const button = document.createElement("button");
    button.type = "button";
    button.disabled = !connected || !!current?.secret;
    button.title = link.hint;
    if (link.popup || link.actions.length > 1) {
        button.setAttribute("aria-haspopup", "menu");
        button.setAttribute("aria-expanded", "false");
        button.setAttribute("aria-controls", linkMenu.id);
        button.onclick = () => openLinkMenu(button, link);
        button.onkeydown = (event) => {
            if (event.key === "ArrowDown") {
                event.preventDefault();
                openLinkMenu(button, link);
            }
        };
    }
    else
        button.onclick = () => chooseLink(link.id, 0);
    return button;
}
// Search the visible snapshot in place. Keeping its nodes alive preserves
// link handlers and lets a result span colour changes without rewriting HTML.
const findDock = el("find-dock");
const findCase = el("find-case");
const findWord = el("find-word");
const findRegex = el("find-regex");
const findPanel = el("find-panel");
const findOpen = el("find-open");
const findInput = el("find-input");
const findCount = el("find-count");
const findBack = el("find-back");
const findNext = el("find-next");
let findRanges = [];
const findLimit = 1000;
let findIndex = 0;
let findTop = 0;
let findWasPaused = false;
const styledFind = typeof Highlight !== "undefined" && "highlights" in CSS;
const earlierButton = el("find-earlier");
const returnButton = el("find-return");
let savedPage;
let searchBefore = 0;
let scan;
function refreshEarlier() {
    earlierButton.hidden = !searchBefore || !!current?.secret || (!current?.connected && !current?.replay);
    earlierButton.disabled = !findInput.value || findInput.ariaInvalid === "true";
    earlierButton.textContent = scan ? "Stop" : "Earlier";
    returnButton.hidden = !savedPage;
}
function stopScan() {
    scan?.abort();
    scan = undefined;
    refreshEarlier();
}
function restorePage() {
    stopScan();
    if (!savedPage)
        return;
    clearFind();
    logView.replaceChildren(savedPage);
    for (const row of logView.querySelectorAll(":scope > div"))
        HighlightPaint.paint(row);
    savedPage = undefined;
    searchBefore = displayedStart;
    refreshEarlier();
}
function findPattern(query, wrapped = false) {
    // Share the bounded grammar with Highlights. Never compile a raw query.
    let body = findRegex.ariaPressed === "true" ? HighlightPaint.simplePattern(query) :
        query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    // A line that is wrapped can lose the space and indent the next row.
    if (wrapped && body)
        body = body.replace(/ +/g, "(?: +| {0,8}\\n {0,8})");
    if (!body)
        return null;
    if (findWord.ariaPressed === "true") {
        const word = "[\\p{L}\\p{M}\\p{N}_]";
        body = "(?<!" + word + ")" + body + "(?!" + word + ")";
    }
    return new RegExp(body, findCase.ariaPressed === "true" ? "gu" : "giu");
}
// Finds a plain phrase that starts on one row and ends on the next.
function wrappedPattern(query) {
    return findRegex.ariaPressed !== "true" && /\S +\S/.test(query) ? findPattern(query, true) : null;
}
function rangePoint(row, pos, end) {
    const nodes = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
    let node = nodes.nextNode();
    while (pos > node.length || (!end && pos === node.length)) {
        pos -= node.length;
        node = nodes.nextNode();
    }
    return [node, pos];
}
// Fetch only a page at a time. Queries never leave this view. The host
// returns inert text without link callbacks or MXP commands.
async function findEarlier() {
    if (scan) {
        stopScan();
        selectFind(0);
        return;
    }
    if (!current || earlierButton.hidden || earlierButton.disabled)
        return;
    const { profileGeneration: generation, scrollRevision: revision } = current;
    const pattern = findPattern(findInput.value), wrapped = wrappedPattern(findInput.value);
    if (!pattern)
        return;
    const task = scan = new AbortController();
    refreshEarlier();
    try {
        let before = searchBefore;
        while (before > 0) {
            findCount.textContent = "Before row " + (before + 1);
            const response = await fetch("/scrollback", {
                method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ generation, revision, before }), signal: task.signal,
            });
            if (!response.ok)
                throw Error();
            const rows = await response.json();
            if (task.signal.aborted)
                return;
            if (!rows.length || rows.length > before)
                throw Error();
            before -= rows.length;
            if (!rows.some(text => pattern.test(text)) && !wrapped?.test(rows.join("\n")))
                continue;
            clearFind();
            if (!savedPage) {
                closeLinkMenu();
                savedPage = document.createDocumentFragment();
                savedPage.append(...Array.from(logView.childNodes));
            }
            logView.replaceChildren(...rows.map(text => {
                const row = document.createElement("div");
                row.textContent = text;
                HighlightPaint.paint(row);
                return row;
            }));
            searchBefore = before;
            searchLog();
            return;
        }
        findCount.textContent = "No earlier matches";
    }
    catch {
        if (!task.signal.aborted)
            findCount.textContent = "Search unavailable";
    }
    finally {
        if (scan === task)
            stopScan();
    }
}
earlierButton.onclick = findEarlier;
returnButton.onclick = () => { restorePage(); searchLog(); findInput.focus(); };
function clearFind() {
    if (styledFind) {
        CSS.highlights.delete("console-hits");
        CSS.highlights.delete("console-current");
    }
    else {
        const selection = getSelection();
        if (selection?.rangeCount && findRanges.includes(selection.getRangeAt(0)))
            selection.removeAllRanges();
    }
    findCount.title = "";
    findRanges = [];
}
function selectFind(step) {
    const count = findRanges.length;
    findNext.disabled = findBack.disabled = !count;
    if (scan)
        stopScan();
    if (!count) {
        findCount.textContent = findInput.ariaInvalid === "true" ? "Unsupported pattern" : findInput.value ? "No matches" : "";
        return;
    }
    findIndex = (findIndex + step + count) % count;
    findCount.textContent = (findIndex + 1) + " / " + count;
    findCount.title = count === findLimit ? "Showing the newest 1,000 matches" : "";
    const range = findRanges[findIndex];
    if (styledFind)
        CSS.highlights.set("console-current", new Highlight(range));
    else {
        const selection = getSelection();
        selection?.removeAllRanges();
        selection?.addRange(range);
    }
    const rect = range.getBoundingClientRect();
    const viewport = logView.getBoundingClientRect();
    logView.scrollTop += rect.top - viewport.top - (viewport.height - rect.height) / 2;
}
function searchLog() {
    stopScan();
    clearFind();
    const query = findInput.value;
    const pattern = findPattern(query);
    findInput.ariaInvalid = String(!!query && !pattern);
    refreshEarlier();
    if (pattern) {
        const wrapped = wrappedPattern(query);
        // Work from newest to oldest. Stop allocating ranges for very common queries.
        for (let i = logView.children.length - 1; i >= 0 && findRanges.length < findLimit; i--) {
            const row = logView.children[i];
            const text = row.textContent ?? "";
            const below = wrapped && logView.children[i + 1];
            if (below) {
                // Only the ends of both rows can hold a phrase that crosses them.
                const reach = query.length + 8;
                const from = Math.max(0, text.length - reach);
                const joined = text.slice(from) + "\n" + (below.textContent ?? "").slice(0, reach);
                for (const hit of joined.matchAll(wrapped)) {
                    const start = from + hit.index, end = start + hit[0].length - text.length - 1;
                    if (start >= text.length || end <= 0)
                        continue;
                    const range = new Range();
                    range.setStart(...rangePoint(row, start, false));
                    range.setEnd(...rangePoint(below, end, true));
                    findRanges.push(range);
                    break;
                }
                if (findRanges.length === findLimit)
                    break;
            }
            // Keep only the newest offsets. A one-character query on a long
            // line must not retain every RegExp result and its capture data.
            const limit = findLimit - findRanges.length;
            const recent = [];
            let count = 0;
            for (const hit of text.matchAll(pattern)) {
                recent[count++ % limit] = [hit.index, hit.index + hit[0].length];
            }
            const start = count % limit;
            const hits = count > limit ? recent.slice(start).concat(recent.slice(0, start)) : recent;
            if (!hits.length)
                continue;
            const nodes = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
            let node = nodes.nextNode();
            let offset = 0;
            function point(pos, end) {
                while (pos > offset + node.length || (!end && pos === offset + node.length)) {
                    offset += node.length;
                    node = nodes.nextNode();
                }
                return [node, pos - offset];
            }
            const ranges = hits.map(([from, to]) => {
                const range = new Range();
                range.setStart(...point(from, false));
                range.setEnd(...point(to, true));
                return range;
            });
            findRanges.push(...ranges.reverse());
        }
        findRanges.reverse();
        if (styledFind)
            CSS.highlights.set("console-hits", new Highlight(...findRanges));
    }
    findIndex = findRanges.length - 1;
    selectFind(0);
}
function openFind() {
    if (findOpen.disabled)
        return;
    if (findPanel.hidden) {
        searchBefore = displayedStart;
        findWasPaused = paused;
        el("latest").hidden = true;
        findTop = logView.scrollTop;
        findPanel.hidden = false;
        splitConsole();
        findOpen.setAttribute("aria-expanded", "true");
        searchLog();
    }
    findInput.focus();
    findInput.select();
}
function closeFind(restore = true, returnFocus = restore) {
    if (findPanel.hidden)
        return;
    restorePage();
    clearFind();
    findInput.value = "";
    findInput.ariaInvalid = "false";
    findWord.ariaPressed = findRegex.ariaPressed = "false";
    findCount.textContent = "";
    findPanel.hidden = true;
    findOpen.setAttribute("aria-expanded", "false");
    findNext.disabled = findBack.disabled = true;
    paused = restore && findWasPaused;
    el("latest").hidden = !paused && !current?.pinned;
    splitConsole();
    if (paused)
        logView.scrollTop = findTop;
    else if (current)
        renderLog(current.lines);
    if (returnFocus)
        (!field.disabled ? field : findOpen.checkVisibility() ? findOpen : document.querySelector("#window-menu summary")).focus({ preventScroll: true });
}
findOpen.onclick = openFind;
el("find-close").onclick = () => closeFind();
findInput.onfocus = () => { if (findPanel.hidden)
    openFind(); };
findInput.oninput = searchLog;
for (const toggle of [findCase, findWord, findRegex])
    toggle.onclick = () => {
        toggle.ariaPressed = String(toggle.ariaPressed !== "true");
        searchLog();
        findInput.focus();
    };
// Tabbing through the empty search field must not leave live output frozen.
findDock.addEventListener("focusout", event => {
    if (!findInput.value && event.relatedTarget instanceof Node && !findDock.contains(event.relatedTarget))
        closeFind(true, false);
});
findBack.onclick = () => selectFind(-1);
findNext.onclick = () => selectFind(1);
findDock.onkeydown = event => {
    if (event.isComposing)
        return;
    if (event.key === "Escape")
        closeFind();
    else if (event.key === "Enter" && (event.ctrlKey || event.metaKey))
        void findEarlier();
    else if (event.key === "Enter" && event.target === findInput)
        selectFind(event.shiftKey ? -1 : 1);
    else
        return;
    event.preventDefault();
};
function findShortcut(event) {
    if (event.defaultPrevented || event.isComposing || event.altKey || findOpen.disabled)
        return;
    const f3 = event.key === "F3" && !event.ctrlKey && !event.metaKey && current?.display?.interface.f3Search;
    if (!f3 && (event.shiftKey || !(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "f"))
        return;
    if (document.querySelector("dialog[open]"))
        return;
    if (event.target !== document.body && event.target !== field && event.target !== findInput &&
        !(event.target instanceof Node && logView.contains(event.target)))
        return;
    event.preventDefault();
    if (f3 && !findPanel.hidden && findInput.value)
        selectFind(event.shiftKey ? -1 : 1);
    else
        openFind();
}
// Page from the rows the user can see. A locally frozen snapshot can
// be several hundred rows behind the newest state received from the host.
const older = el("scroll-older");
const newer = el("scroll-newer");
let displayedStart = 0;
let displayedEnd = 0;
// A page on its way. `row` returns to `offset` pixels below the top of the log,
// then the log moves `by` more. Without a row, the log goes to its first line.
let turning;
function pageControls(s) {
    const unavailable = s.secret || (!s.replay && !s.connected);
    el("scroll-pages").hidden = unavailable || (!s.pinned && displayedStart === 0);
    older.disabled = unavailable || (!displayedStart && logView.scrollTop <= 0);
    newer.disabled = unavailable || (!s.pinned && !paused);
    const position = "Rows " + (displayedStart + 1) + "–" + displayedEnd + " of " + Math.max(displayedEnd, s.scrollTotal);
    older.title = "Jump to the oldest output · " + position;
    newer.title = "Jump to the newest output · " + position;
}
function loadPage(to, row, by = 0) {
    if (!current)
        return;
    const revision = current.scrollRevision;
    // One wheel turn sends many events. The first one asks.
    if (turning?.revision === revision && performance.now() - turning.at < 1000)
        return;
    const line = row === undefined ? undefined : logView.children[row - displayedStart];
    const offset = line ? line.getBoundingClientRect().top - logView.getBoundingClientRect().top : 0;
    turning = { revision, at: performance.now(), row, offset, by };
    post({ type: "page", revision, to }).catch(() => { turning = undefined; notice("Could not load scrollback."); });
}
function latestOutput() {
    if (current?.pinned)
        void post({ type: "latest", revision: current.scrollRevision }).catch(() => notice("Could not resume live output"));
    logView.scrollTop = logView.scrollHeight;
}
// Moves `by` pixels through the output, past the rows this page holds if needed.
// The wheel and touch scroll the log themselves and pass 0 at its edges.
function turnPage(up, by) {
    if (!current || current.secret || (!current.replay && !current.connected) || !findPanel.hidden)
        return false;
    const below = logView.scrollHeight - logView.scrollTop - logView.clientHeight;
    if (up ? logView.scrollTop > 0 : below > 5)
        logView.scrollTop += up ? -by : by;
    else if (up && displayedStart)
        loadPage({ before: displayedStart }, displayedStart, -by);
    else if (!up && current.pinned && displayedEnd < current.scrollTotal)
        loadPage("newer", displayedEnd - 1, by);
    else if (!up && current.pinned)
        latestOutput();
    else
        return false;
    return true;
}
older.onclick = () => {
    if (!findPanel.hidden)
        return;
    if (displayedStart)
        loadPage("oldest");
    else
        logView.scrollTop = 0;
};
newer.onclick = () => { if (findPanel.hidden)
    latestOutput(); };
logView.addEventListener("wheel", event => {
    if (event.deltaY && !event.ctrlKey)
        edgePage(event.deltaY < 0);
}, { passive: true });
let touchY = 0;
logView.addEventListener("touchstart", event => { touchY = event.touches[0].clientY; }, { passive: true });
logView.addEventListener("touchmove", event => {
    const move = event.touches[0].clientY - touchY;
    if (event.touches.length === 1 && Math.abs(move) > 10)
        edgePage(move > 0);
}, { passive: true });
// The log scrolls under the pane that covers its lower part.
tailView.addEventListener("wheel", event => {
    if (!event.deltaY || event.ctrlKey)
        return;
    edgePage(event.deltaY < 0);
    logView.scrollTop += event.deltaY * (event.deltaMode === 1 ? logLineHeight() : event.deltaMode === 2 ? logView.clientHeight : 1);
}, { passive: true });
tailView.addEventListener("touchstart", event => { touchY = event.touches[0].clientY; }, { passive: true });
tailView.addEventListener("touchmove", event => {
    const move = event.touches[0].clientY - touchY;
    if (event.touches.length !== 1 || !move)
        return;
    touchY += move;
    edgePage(move > 0);
    logView.scrollTop -= move;
}, { passive: true });
function edgePage(up) {
    const below = logView.scrollHeight - logView.scrollTop - logView.clientHeight;
    if (up ? logView.scrollTop <= 0 : below <= 5)
        turnPage(up, 0);
}
// Inherited colours update even while output is paused or a search owns the
// visible page. An exact palette override is independent of default colors.
function consoleColor(color, fallback = color, onDefault = false) {
    const index = Preferences.ansi.indexOf(color);
    if (index < 0)
        return fallback;
    const base = onDefault ? "var(--console-base-" + index + ", " + fallback + ")" : fallback;
    return "var(--console-ansi-" + index + ", " + base + ")";
}
function applyConsoleColors(settings) {
    const console = paintConsole(logView, settings);
    // The chat panel looks like the console unless it has a colour of its own.
    const { chatForeground, chatBackground } = settings ?? {};
    const chat = paintConsole(el("panels"), settings && (chatForeground || chatBackground)
        ? { ...settings, foreground: chatForeground ?? "", background: chatBackground ?? "" } : settings);
    if (!ColorVision.use(settings?.colorVision, settings?.colorVisionStrength, console, chat))
        return;
    // Rows on the page may not be the newest ones, so draw each again from its own text.
    for (const view of [logView, tailView]) {
        const rows = Array.from(view.children);
        const lines = rows.map(row => JSON.parse(row.dataset.row.replace(/live$/, "")));
        for (const row of rows)
            row.dataset.row = "";
        drawRows(view, lines, 0);
    }
    Widgets.redrawChat();
}
function paintConsole(view, settings) {
    // Use a readable fallback alongside a single saved custom color.
    const light = settings?.background || settings?.foreground
        ? Preferences.lightConsole(settings.foreground, settings.background)
        : document.documentElement.dataset.theme === "light";
    const foreground = settings?.foreground || (light ? "#192934" : "#dce7e9");
    const background = settings?.background || (light ? "#ffffff" : "#000000");
    Preferences.ansi.forEach((_, i) => view.style.setProperty("--console-base-" + i, light ? Preferences.lightAnsi[i] : ""));
    view.style.setProperty("--console-sent", light ? ColorVision.lightSent : "");
    view.style.setProperty("--console-sent-bg", light ? "transparent" : "");
    view.style.setProperty("--console-fg", foreground);
    view.style.setProperty("--console-bg", background);
    Preferences.ansi.forEach((_, i) => view.style.setProperty("--console-ansi-" + i, settings?.ansi?.[i] || ""));
    return { fg: foreground, bg: background, light, ansi: settings?.ansi ?? [] };
}
// Every main console row a player can click in.
function shownRows() { return [...current?.lines ?? [], ...current?.tail ?? []]; }
// Rows with working links differ from the same rows without them.
function rowKey(line) {
    return JSON.stringify(line) + (line.some(r => r.uri || r.look) && current?.connected && !current.secret && !current.replay ? "live" : "") +
        (Files.offering() && line.some(r => r.text.includes(".") || r.uri) ? "files" : "");
}
// Output has arrived since the log was drawn. Only its last rows can differ.
let missed = false;
function missedOutput(s) {
    if (s.scrollEnd !== displayedEnd)
        return true;
    const drawn = logView.children;
    return s.lines.slice(-10).some((line, i, last) => drawn[drawn.length - last.length + i]?.dataset.row !== rowKey(line));
}
function logLineHeight() { return parseFloat(getComputedStyle(logView).lineHeight) || 20; }
// Lines in the pane with the newest output, or 0 if this console has none.
function paneLines() {
    if (current?.display?.interface.splitScroll === false)
        return 0;
    const fit = logView.clientHeight / logLineHeight();
    return fit < 12 ? 0 : Math.min(40, Math.max(3, Math.round(fit * .25)));
}
function paneHeight() {
    const lines = paneLines();
    if (!lines)
        return 0;
    const css = getComputedStyle(logView);
    return Math.ceil(lines * logLineHeight() + parseFloat(css.paddingTop) + parseFloat(css.paddingBottom)) + 2;
}
// Keeps the newest output in view below older rows. The pane lies over the log,
// so the size reported to the game stays the same.
function splitConsole() {
    const rows = current?.pinned ? current.tail : paused ? current?.lines.slice(-40) : undefined;
    const height = rows && findPanel.hidden ? paneHeight() : 0;
    tailView.hidden = !height;
    logView.classList.toggle("split", !!height);
    if (!rows || !height) {
        el("scroll-area").style.removeProperty("--tail");
        tailView.replaceChildren();
    }
    else {
        el("scroll-area").style.setProperty("--tail", height + "px");
        tailView.style.cssText = logView.style.cssText;
        if (logView.dataset.blanks)
            tailView.dataset.blanks = logView.dataset.blanks;
        else
            delete tailView.dataset.blanks;
        tailView.style.height = height + "px";
        tailView.style.right = logView.offsetWidth - logView.clientWidth + "px";
        // Older rows must not show through.
        if (/^rgba|\/|transparent/.test(getComputedStyle(logView).backgroundColor))
            tailView.style.backgroundColor = "var(--console-bg,#000)";
        const drawn = [...tailView.children].map(row => row.dataset.row);
        const first = rows.slice(0, 3).map(rowKey);
        const gone = drawn.findIndex((_, i) => first.every((key, n) => drawn[i + n] === key));
        drawRows(tailView, rows, gone);
        tailView.scrollTop = tailView.scrollHeight;
    }
    if (menuOwner && !menuOwner.isConnected)
        closeLinkMenu();
}
new MutationObserver(splitConsole).observe(logView, { attributeFilter: ["style", "data-blanks"] });
function renderLog(lines) {
    if (paused || !findPanel.hidden || !current) {
        if (current)
            missed = missedOutput(current);
        splitConsole();
        return;
    }
    missed = false;
    const was = displayedStart;
    displayedEnd = current.scrollEnd;
    displayedStart = displayedEnd - lines.length;
    drawRows(logView, lines, displayedStart - was);
    splitConsole();
    pageControls(current);
    if (turning && turning.revision !== current.scrollRevision) {
        const { row, offset, by } = turning;
        turning = undefined;
        if (current.pinned) {
            // Very long lines can leave no shared row. Then the pages meet edge to edge.
            const line = row === undefined ? undefined : logView.children[row - displayedStart];
            if (line)
                logView.scrollTop += line.getBoundingClientRect().top - logView.getBoundingClientRect().top - offset + by;
            else
                logView.scrollTop = row === undefined || row < displayedStart ? 0 : logView.scrollHeight;
            paused = logView.scrollHeight - logView.scrollTop - logView.clientHeight > 5;
            pageControls(current);
            return;
        }
    }
    logView.scrollTop = logView.scrollHeight;
}
function dressRun(node, run) {
    const sent = ColorVision.isSent(run);
    node.style.color = run.defaultFg ? "var(--console-fg)" : sent ? `var(--console-sent, ${run.fg})` :
        consoleColor(run.fg, run.bg === "#000000" ? (darkPalette[run.fg] ?? run.fg) : run.fg, run.defaultBg);
    if (sent)
        node.style.backgroundColor = `var(--console-sent-bg, ${consoleColor(run.bg)})`;
    else if (!run.defaultBg)
        node.style.backgroundColor = consoleColor(run.bg);
    ColorVision.paint(node, "console", run);
    if (run.bold)
        node.style.fontWeight = "bold";
    if (run.italic)
        node.style.fontStyle = "italic";
    if (run.blink)
        node.classList.add("blink-" + run.blink);
    node.style.textDecoration = [run.underline || run.link || run.suggestion ? "underline" : "", run.strike ? "line-through" : ""].join(" ");
}
// Output review shows its line as the console does.
ConsoleReview.paint = (box, line) => {
    box.removeAttribute("style");
    for (const name of logView.style)
        if (name.startsWith("--console-"))
            box.style.setProperty(name, logView.style.getPropertyValue(name));
    box.replaceChildren(...line.map(run => {
        const node = document.createElement("span");
        node.textContent = run.text;
        dressRun(node, run);
        return node;
    }));
};
// Rows without links or anything else to click.
const plainRows = new WeakSet();
function drawRows(view, lines, gone) {
    // Rows are used again, because a stream of new ones takes a lot of memory
    // until the browser clears it up. Selected text must not change, though.
    const selected = OwnWindow.home(view).getSelection();
    const reuse = !selected || selected.isCollapsed;
    const spare = [];
    // Rows that scrolled off go first, so that the others keep their place.
    if (gone > 0 && gone < view.children.length)
        for (let i = 0; i < gone; i++) {
            const row = view.firstChild;
            row.remove();
            if (reuse && plainRows.has(row))
                spare.push(row);
        }
    // Keep unchanged rows in place, especially while selecting text.
    lines.forEach((line, index) => {
        const old = view.children[index];
        const key = rowKey(line);
        if (old?.dataset.row === key)
            return;
        const offered = Files.offering();
        if (offered)
            line = FileLinks.split(line);
        const plain = !line.some(run => run.link || run.suggestion || run.look || run.uri || run.file);
        const used = !plain || !reuse ? undefined : old ? plainRows.has(old) ? old : undefined : spare.pop();
        const row = used ?? document.createElement("div");
        if (used) {
            for (const name of row.getAttributeNames())
                row.removeAttribute(name);
            while (row.childNodes.length > line.length)
                row.lastChild.remove();
        }
        if (plain)
            plainRows.add(row);
        row.dataset.row = key;
        if (line.every(run => run.timestamp || !run.text))
            row.classList.add("empty-output");
        if (line[0]?.origin)
            row.dataset.origin = line[0].origin.join(",");
        // A link took its line off display. The row stays, so row numbers hold.
        if (line.length && line.every(run => run.gone))
            row.style.display = "none";
        const live = current?.connected && !current.secret && !current.replay;
        for (const [place, run] of line.entries()) {
            const before = used?.children[place];
            before?.removeAttribute("style");
            before?.removeAttribute("class");
            const look = run.link || run.suggestion ? undefined : run.look;
            const node = run.link ? linkButton(run.link) : run.suggestion ? MxpReview.button(run.suggestion) :
                look?.spoiler ? LinkLooks.spoiler(look) :
                    look?.commands?.length && live ? MxpReview.button([look.id, look.commands], look) :
                        run.file ? FileLinks.button(run.file, true) :
                            offered && run.uri && FileLinks.parse(run.uri) ? FileLinks.button(FileLinks.parse(run.uri)) :
                                run.uri && live ? GameUrl.label(run.uri, look?.id) : before ?? document.createElement("span");
            const text = node.childNodes.length === 1 ? node.firstChild : null;
            if (text instanceof Text)
                text.data = run.text;
            else
                node.textContent = run.text;
            dressRun(node, run);
            if (look)
                LinkLooks.apply(node, look, run);
            if (!before)
                row.append(node);
        }
        if (/\p{M}{8}/u.test(row.textContent ?? ""))
            row.classList.add("stacked-marks");
        HighlightPaint.paint(row, !!used);
        if (old && old !== row)
            old.replaceWith(row);
        else if (!old)
            view.append(row);
    });
    while (view.children.length > lines.length)
        view.lastChild.remove();
}
// Resizing the console moves its bottom edge, not the reader. A scroll event
// from the last output can still be queued then, and would look like someone
// scrolling up: the log would freeze.
let viewSize = "";
function followResize() {
    const size = logView.clientWidth + "x" + logView.clientHeight;
    if (size === viewSize)
        return false;
    viewSize = size;
    if (paused || !findPanel.hidden || current?.pinned)
        return false;
    logView.scrollTop = logView.scrollHeight;
    return true;
}
logView.onscroll = () => {
    closeLinkMenu();
    if (followResize())
        return;
    if (!findPanel.hidden)
        return;
    const previous = paused;
    // Back where the pane covers the same rows, nothing is left to read below.
    const covered = !tailView.hidden && !current?.pinned && !missed ? tailView.offsetHeight : 0;
    paused = logView.scrollHeight - logView.scrollTop - logView.clientHeight - covered > 5;
    if (paused && !previous)
        splitConsole();
    el("latest").hidden = !paused && !current?.pinned;
    if (previous && !paused && current)
        renderLog(current.lines);
    if (current)
        pageControls(current);
};
el("latest").onclick = () => {
    closeFind(false);
    latestOutput();
};
// Some explored maps use bracketed file paths in place of room names.
function roomLabel(name) {
    const leaf = name.match(/^\[[^\]]+\/([a-zA-Z0-9_-]+)\]$/)?.[1];
    return leaf ? leaf[0].toUpperCase() + leaf.slice(1).replaceAll("_", " ") : name;
}
const destination = el("destination");
const startWalk = el("walk");
const cancelWalk = el("cancel-walk");
function canPlan() {
    return connected && !current?.secret && current?.walk?.status !== "walking";
}
function requestRoute(to, walk = false) {
    const here = current?.map?.rooms.find((r) => r.current);
    if (!canPlan() || !here)
        return;
    if (here.id === to)
        return notice("You are already in that room.");
    destination.value = String(to);
    if (walk)
        notice("");
    post({ type: "preview", from: here.id, to, walk }).catch(() => notice("Could not request a route."));
}
el("route-form").onsubmit = (event) => {
    event.preventDefault();
    requestRoute(destination.valueAsNumber);
};
startWalk.onclick = () => {
    const plan = current?.walk;
    if (!canPlan() || plan?.status !== "preview")
        return;
    post({ type: "walk", id: plan.id }).catch(() => notice("Walk request unconfirmed."));
};
cancelWalk.onclick = () => {
    if (connected && current?.walk) {
        post({ type: "cancelwalk" }).catch(() => notice("Cancellation unconfirmed. Check your location."));
    }
};
const roomSearch = el("room-search");
const roomQuery = el("room-query");
el("search-form").onsubmit = (event) => {
    event.preventDefault();
    if (roomSearch.disabled)
        return;
    post({ type: "search", query: roomQuery.value.trim() }).catch(() => notice("Could not search the map."));
};
const areaBrowser = el("area-browser");
let lastGraph = "";
function browseAreas(area = null, page = 0) {
    if (!canPlan())
        return;
    post({ type: "areagraph", area, page }).catch(() => {
        areaBrowser.close();
        notice("Could not load the area graph.");
    });
}
el("open-areas").onclick = () => {
    if (!canPlan())
        return;
    lastGraph = "";
    el("area-overview").replaceChildren();
    el("area-rooms").replaceChildren();
    el("area-status").textContent = "Loading areas…";
    el("area-pages").hidden = true;
    areaBrowser.showModal();
    const cached = current?.search;
    const here = current?.map?.rooms.find(r => r.current)?.id;
    if (cached?.graph && cached.graph.from === here && cached.graph.selected === cached.graph.here && !cached.graph.page) {
        renderAreas(cached, here);
    }
    browseAreas();
};
el("area-home").onclick = () => browseAreas();
el("area-close").onclick = () => areaBrowser.close();
function drawAreas(graph) {
    const frame = el("area-overview");
    const board = document.createElement("div");
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    board.append(svg);
    // Compress large map distances into a scrollable grid, separating coincident pins.
    const columns = Math.ceil(Math.sqrt(graph.nodes.length));
    const xs = graph.nodes.map(n => n.x), ys = graph.nodes.map(n => n.y);
    const scale = (n, values) => Math.round((n - Math.min(...values)) *
        (columns - 1) / (Math.max(...values) - Math.min(...values) || 1));
    const cells = new Set();
    const pos = new Map();
    let focus;
    for (const node of graph.nodes) {
        let cell = scale(node.y, ys) * columns + scale(node.x, xs);
        while (cells.has(cell))
            cell = (cell + 1) % (columns * columns);
        cells.add(cell);
        const x = cell % columns * 152 + 76, y = Math.floor(cell / columns) * 90 + 45;
        pos.set(node.id, [x, y]);
        const button = document.createElement("button");
        button.style.left = x + "px";
        button.style.top = y + "px";
        button.dataset.id = String(node.id);
        button.textContent = node.name || "Area " + node.id;
        button.title = button.textContent + " #" + node.id + (node.pinned ? " (pinned)" : "");
        const detail = document.createElement("small");
        detail.textContent = node.rooms + (node.rooms === 1 ? " room" : " rooms") + (node.id === graph.here ? " · here" : "");
        button.append(detail);
        if (node.id === graph.selected) {
            button.setAttribute("aria-current", "true");
            focus = button;
        }
        button.onclick = () => browseAreas(node.id);
        board.append(button);
    }
    board.style.width = columns * 152 + "px";
    board.style.height = (Math.floor(Math.max(...cells) / columns) + 1) * 90 + "px";
    for (const [a, b, count] of graph.links) {
        const [x1, y1] = pos.get(a), [x2, y2] = pos.get(b);
        const line = document.createElementNS(svg.namespaceURI, "line");
        line.setAttribute("x1", String(x1));
        line.setAttribute("x2", String(x2));
        line.setAttribute("y1", String(y1));
        line.setAttribute("y2", String(y2));
        line.setAttribute("stroke-width", String(Math.min(6, 1 + Math.log2(count))));
        if (a === graph.selected || b === graph.selected)
            line.setAttribute("class", "active");
        const title = document.createElementNS(svg.namespaceURI, "title");
        title.textContent = count + (count === 1 ? " exit" : " exits");
        line.append(title);
        svg.append(line);
    }
    frame.replaceChildren(board);
    focus?.scrollIntoView({ block: "nearest", inline: "nearest" });
}
function renderAreas(search, here) {
    if (!areaBrowser.open)
        return;
    if (roomSearch.disabled || !here)
        return areaBrowser.close();
    const graph = search?.graph;
    if (!graph || !search)
        return;
    if (graph.from !== here)
        return areaBrowser.close();
    const key = JSON.stringify(search);
    if (key === lastGraph)
        return;
    lastGraph = key;
    drawAreas(graph);
    el("area-status").textContent = graph.nodes.length + " of " + graph.total + " areas" +
        (graph.truncated ? " · some links omitted" : "") + " · select an area, then a room to preview a route";
    const rooms = el("area-rooms");
    rooms.replaceChildren();
    const title = document.createElement("strong");
    title.textContent = (search.query || "Area " + graph.selected) + (search.results.length ? "" : " · no available rooms");
    rooms.append(title);
    for (const room of search.results) {
        const button = document.createElement("button");
        button.textContent = (roomLabel(room.name) || "Unnamed room") + " #" + room.id;
        button.disabled = room.id === here;
        button.onclick = () => {
            areaBrowser.close();
            requestRoute(room.id);
        };
        rooms.append(button);
    }
    rooms.scrollTop = 0;
    el("area-pages").hidden = !graph.page && !search.more;
    const prev = el("area-prev"), next = el("area-next");
    prev.disabled = graph.page === 0;
    next.disabled = !search.more;
    prev.onclick = () => browseAreas(graph.selected, graph.page - 1);
    next.onclick = () => browseAreas(graph.selected, graph.page + 1);
}
let lastSearch = "";
function renderSearch() {
    roomSearch.hidden =
        !current?.map || current.walk?.status === "preview" || current.walk?.status === "walking";
    roomSearch.disabled = roomSearch.hidden || !canPlan();
    if (!connected || current?.secret)
        roomQuery.value = "";
    const search = connected && !current?.secret ? current?.search : null;
    const here = current?.map?.rooms.find((r) => r.current)?.id;
    renderAreas(search ?? null, here);
    // Retain focus and scroll position across ordinary game updates.
    const key = JSON.stringify([search, here]);
    if (key === lastSearch)
        return;
    lastSearch = key;
    const results = el("search-results");
    const summary = el("search-summary");
    results.replaceChildren();
    summary.textContent = "";
    if (!search || search.graph)
        return;
    const count = search.results.length;
    summary.textContent =
        (search.more ? "First " : "") +
            count +
            (count === 1 ? " match" : " matches") +
            " for “" +
            search.query +
            "”";
    for (const room of search.results) {
        const button = document.createElement("button");
        button.disabled = room.id === here;
        button.title = room.name;
        button.textContent = (roomLabel(room.name) || "Unnamed room") + (button.disabled ? " (here)" : "");
        const detail = document.createElement("small");
        detail.textContent = "#" + room.id + (room.area ? " · " + room.area : "");
        button.append(detail);
        button.onclick = () => {
            if (!roomSearch.disabled)
                requestRoute(room.id);
        };
        results.append(button);
    }
}
// A failed walk is reported once outside a closed sidebar. An expired preview is not.
let quietRoute = 0;
function renderWalk() {
    renderSearch();
    const plan = current?.walk;
    el("route").hidden = !current?.map && !plan;
    const preview = plan?.status === "preview";
    const walking = plan?.status === "walking";
    if (preview)
        quietRoute = plan.id;
    else if (walking)
        quietRoute = 0;
    else if (plan?.status === "stopped" && quietRoute !== plan.id) {
        quietRoute = plan.id;
        if (el("side").hidden)
            notice(plan.message);
    }
    el("route-form").hidden = preview || walking || !current?.map;
    destination.disabled = !canPlan();
    el("preview").disabled = !canPlan();
    el("route-info").hidden = !plan;
    if (!plan)
        return;
    el("route-info").dataset.status = plan.status;
    startWalk.hidden = !preview;
    startWalk.disabled = !canPlan();
    cancelWalk.disabled = !connected;
    cancelWalk.textContent = walking ? "Stop walk" : preview ? "Cancel" : "Dismiss";
    const target = plan.rooms.at(-1);
    const count = plan.directions.length;
    const progress = walking ? plan.completed + "/" + count : count + (count === 1 ? " step" : " steps");
    const label = (plan.destination ? roomLabel(plan.destination) + " " : "") + "#" + target;
    const summary = (target && count ? label + " · " + progress + " · " : "") + plan.message;
    const status = el("route-status");
    status.title = plan.destination;
    if (status.textContent !== summary)
        status.textContent = summary;
    const directions = el("directions");
    const remaining = preview || walking ? plan.directions.slice(plan.completed).join(" → ") : "";
    directions.hidden = !remaining;
    if (directions.textContent !== remaining)
        directions.textContent = remaining;
}
// The sidebar starts with the entire nine-by-nine preview in view.
// Package mappers retain their own layout independently.
let mapZoom = 100;
let lastArea;
let lastZoom;
let pendingZoom = [];
let zoomRequests = Promise.resolve();
const sidebarMap = el("map");
const secondMap = el("second-map");
let hidePackageMap = false;
const hideMapButton = el("hide-package-map");
hideMapButton.onclick = () => {
    hidePackageMap = !hidePackageMap;
    hideMapButton.setAttribute("aria-pressed", String(hidePackageMap));
    drawMap();
};
el("menu-find").onclick = () => findOpen.click();
el("menu-console").onclick = () => focusLog.click();
let showSecondMap = false;
secondMap.onclick = () => {
    showSecondMap = !showSecondMap;
    drawMap();
};
// The room dialog: edit a room of the map and its exits.
const roomTools = el("room-tools");
const roomButton = el("open-room-tools");
let roomContext = "";
function contextKey(chart) {
    return chart && JSON.stringify([chart.generation, chart.revision, chart.areaId, chart.z,
        chart.rooms.find(r => r.current)?.id, chart.selected]);
}
// Indexes follow Mudlet's direction codes (one-based on the wire).
const exitNames = ["North", "Northeast", "Northwest", "East", "West", "South",
    "Southeast", "Southwest", "Up", "Down", "In", "Out"];
const oppositeIndex = [5, 7, 6, 4, 3, 0, 2, 1, 9, 8, 11, 10];
function populateRemoval(room, chart, submit) {
    const panel = el("room-removal");
    const check = el("remove-check");
    const apply = el("remove-apply");
    panel.hidden = true;
    panel.open = check.checked = false;
    apply.disabled = true;
    const review = chart.removal;
    if (room || !review)
        return;
    const rooms = chart.rooms.filter(r => chart.selected.includes(r.id));
    if (rooms.length !== chart.selected.length || rooms.some(r => r.current))
        return;
    el("remove-list").replaceChildren(...rooms.map(r => {
        const li = document.createElement("li");
        li.textContent = roomInfo(r);
        return li;
    }));
    el("remove-impact").textContent = "Outgoing exits lost: " + review.outgoing +
        ". Other rooms affected: " + review.affected + ". Incoming exits " +
        (review.stubs ? "converted to stubs" : "removed") + ": " + review.ordinary +
        ". Incoming special exits removed: " + review.special + ".";
    apply.textContent = "Delete " + rooms.length + (rooms.length === 1 ? " room" : " rooms");
    check.onchange = () => { apply.disabled = !check.checked; };
    apply.onclick = () => {
        if (!check.checked || !panel.open)
            return;
        if (current?.map?.removal?.stamp !== review.stamp) {
            roomTools.close();
            notice("Selected rooms or exits changed. Review the selection again.");
            return;
        }
        submit({ operation: "delete", stamp: review.stamp });
    };
    panel.hidden = false;
}
function populateBatch(room, chart, submit) {
    const form = el("batch-rooms");
    form.hidden = !!room || !chart.batchStamp;
    if (form.hidden)
        return;
    form.reset();
    const input = (id) => el("batch-" + id);
    const x = input("x"), y = input("y"), weight = input("weight"), env = input("env");
    const lock = el("batch-lock");
    const apply = el("batch-apply");
    const hint = el("batch-hint");
    const selected = chart.rooms.filter(r => chart.selected.includes(r.id));
    const here = chart.rooms.find(r => r.current);
    const movingOrigin = chart.selected.includes(here.id);
    x.disabled = y.disabled = !chart.batchMove;
    el("batch-summary").textContent = selected.length + " rooms · " + selected.map(r => "#" + r.id).join(", ");
    const update = () => {
        apply.disabled = true;
        const dx = x.valueAsNumber, dy = y.valueAsNumber;
        if (![x, y, weight, env].every(field => field.validity.valid)) {
            hint.textContent = "Check the number ranges. Use whole numbers.";
            return;
        }
        if (!dx && !dy && !weight.value && !env.value && !lock.value) {
            hint.textContent = "Change at least one value. Negative shifts move west or south.";
            return;
        }
        if (dx || dy) {
            const cx = here.x + (movingOrigin ? dx : 0), cy = here.y + (movingOrigin ? dy : 0);
            for (const r of selected) {
                const a = r.x + dx, b = r.y + dy;
                if (Math.abs(a - cx) > 4 || Math.abs(b - cy) > 4 || Math.min(a, b) < -2147483648 || Math.max(a, b) > 2147483647) {
                    hint.textContent = "Keep every selected room in the local map after moving.";
                    return;
                }
                const occupant = chart.rooms.find(other => other.x === a && other.y === b);
                const blocked = occupant ? !chart.selected.includes(occupant.id) :
                    chart.freeCells && Math.abs(a - here.x) <= 4 && Math.abs(b - here.y) <= 4 &&
                        !chart.freeCells.some(([u, v]) => u === a && v === b);
                if (blocked) {
                    hint.textContent = "Position (" + a + ", " + b + ") is occupied. Choose another shift.";
                    return;
                }
            }
        }
        hint.textContent = "Applies to all " + selected.length + " rooms. Check the map after applying.";
        apply.disabled = false;
    };
    form.oninput = form.onchange = update;
    update();
    form.onsubmit = event => {
        event.preventDefault();
        if (apply.disabled)
            return;
        if (current?.map?.batchStamp !== chart.batchStamp) {
            roomTools.close();
            notice("Selected rooms changed. Reopen room tools to review them.");
            return;
        }
        submit({ operation: "batch", edit: { stamp: chart.batchStamp, dx: x.valueAsNumber, dy: y.valueAsNumber,
                weight: weight.value ? weight.valueAsNumber : null, environment: env.value ? env.valueAsNumber : null,
                locked: lock.value ? lock.value === "yes" : null } });
    };
}
function populateCreation(room, chart, submit) {
    const panel = el("create-room");
    panel.open = false;
    panel.hidden = !room || !chart.freeCells;
    if (!room || !chart.freeCells)
        return;
    const name = el("create-name");
    const position = el("create-position");
    const link = el("create-link");
    const apply = el("create-apply");
    const hint = el("create-hint");
    name.value = "";
    position.replaceChildren();
    const cells = [[0, 1], [1, 1], [-1, 1], [1, 0], [-1, 0], [0, -1], [1, -1], [-1, -1]]
        .map(([dx, dy]) => [room.x + dx, room.y + dy]);
    cells.forEach(([x, y], i) => {
        if (chart.freeCells?.some(([a, b]) => x === a && y === b)) {
            position.add(new Option(exitNames[i] + " · (" + x + ", " + y + ", " + chart.z + ")", String(i)));
        }
    });
    const allowed = () => { apply.disabled = !position.value || !name.value.trim(); };
    name.oninput = allowed;
    position.onchange = () => {
        allowed();
        const i = Number(position.value);
        const slot = room.exits?.[i];
        const connect = !!position.value && (slot === -1 || slot === 0);
        link.replaceChildren(new Option("No connection", "none"));
        link.disabled = !connect;
        if (connect) {
            link.add(new Option("One way from #" + room.id, "one"));
            link.add(new Option("Both ways", "both"));
        }
        hint.textContent = !position.value ? "No adjacent spaces available in this view." :
            !connect ? "Exit occupied or protected. The room will be unconnected." :
                slot === 0 ? "Connecting will replace an unexplored stub." : "Changes affect the loaded map.";
        apply.onclick = () => {
            if (apply.disabled)
                return;
            const [x, y] = cells[i];
            const live = current?.map;
            const source = live?.rooms.find(r => r.id === room.id);
            if (!source || source.x !== room.x || source.y !== room.y || live?.exitsRevision !== chart.exitsRevision ||
                !live.freeCells?.some(([a, b]) => x === a && y === b) ||
                (link.value !== "none" && source.exits?.[i] !== slot)) {
                roomTools.close();
                notice("Map changed. Reopen room tools to check available positions.");
                return;
            }
            submit({ operation: "create", room: { name: name.value.trim(), position: [x, y, chart.z], dir: i + 1,
                    revision: chart.exitsRevision, before: link.value === "none" ? null : slot, reverse: link.value === "both" } });
        };
    };
    position.dispatchEvent(new Event("change"));
}
function populateExits(room, chart, submit) {
    const panel = el("room-exits");
    panel.open = false;
    panel.hidden = !room?.exits;
    if (!room?.exits)
        return;
    const slots = room.exits;
    const protection = room.exitProtection;
    const sourceId = room.id;
    const direction = el("exit-direction");
    const destination = el("exit-destination");
    const both = el("exit-reverse");
    const apply = el("exit-apply");
    const hint = el("exit-hint");
    const preview = el("exit-preview");
    const targetName = (id) => {
        if (id === -1)
            return "No exit";
        if (id === 0)
            return "Unexplored stub";
        const target = chart.rooms.find(r => r.id === id);
        return target ? (roomLabel(target.name) || "Unnamed room") + " #" + id : "#" + id;
    };
    const change = (from, index, prior, next) => targetName(from) + " · " + exitNames[index] + "\n" + targetName(prior) +
        (prior === next ? " (unchanged)" : " → " + (next === -1 ? "Remove exit" : targetName(next)));
    const describe = (id) => id === null ? "Managed by script" :
        id === -1 ? "None" : id === 0 ? "Unexplored" : "#" + id;
    direction.replaceChildren(...slots.map((id, i) => new Option(exitNames[i] + " · " + (protection?.[i] ?? describe(id)), String(i))));
    function refresh() {
        const i = direction.selectedIndex;
        const before = slots[i];
        const to = Number(destination.value);
        const back = oppositeIndex[i];
        const reverse = chart.rooms.find(r => r.id === to)?.exits?.[back];
        both.disabled = before === null || to <= 0 || reverse == null || reverse > 0;
        if (both.disabled)
            both.checked = false;
        const reciprocal = both.checked && !both.disabled ? reverse : null;
        apply.disabled = before === null || (to === before && reciprocal === null);
        preview.textContent = before === null ? "" : change(sourceId, i, before, to) +
            (reciprocal === null ? "" : "\n" + change(to, back, reciprocal, sourceId));
        hint.textContent = before === null ? (protection?.[i] ?? "Custom settings") + " · Protected. Use Lua to edit it." :
            to <= 0 ? "Only this direction changes. Existing return exits stay in place." :
                reverse === sourceId ? "A return exit already exists." :
                    both.disabled ? "Return direction occupied or protected. Only this direction can change." :
                        reciprocal !== null ? "Add the return exit in the same edit." :
                            "Optional return from " + targetName(to) + " · " + exitNames[back] + " · " + targetName(reverse);
        apply.onclick = apply.disabled ? null : () => {
            const live = current?.map;
            const at = (id, index) => live?.rooms.find(r => r.id === id)?.exits?.[index];
            if (live?.exitsRevision !== chart.exitsRevision || at(sourceId, i) !== before ||
                (to > 0 && at(to, back) !== reverse)) {
                roomTools.close();
                notice("Map exits changed. Reopen room tools to review them.");
                return;
            }
            submit({ operation: "exit", edit: { revision: chart.exitsRevision, dir: i + 1, before, to,
                    reverse: reciprocal } });
        };
    }
    let selectedDirection = -1;
    direction.oninput = direction.onchange = () => {
        // Native selects can fire both events for a single choice.
        if (selectedDirection === direction.selectedIndex)
            return;
        selectedDirection = direction.selectedIndex;
        const before = slots[selectedDirection];
        destination.replaceChildren(new Option("None", "-1"), new Option("Unexplored stub", "0"));
        for (const other of chart.rooms) {
            if (other.id !== room.id && other.exits)
                destination.add(new Option(roomInfo(other), String(other.id)));
        }
        if (before !== null && before > 0 && !Array.from(destination.options).some(o => o.value === String(before))) {
            const existing = new Option("Current exit #" + before, String(before));
            existing.disabled = true;
            destination.add(existing);
        }
        destination.value = String(before ?? -1);
        destination.disabled = before === null;
        both.checked = false;
        refresh();
    };
    destination.oninput = destination.onchange = () => { both.checked = false; refresh(); };
    both.oninput = both.onchange = refresh;
    direction.dispatchEvent(new Event("change"));
}
function mapCopy(chart) {
    const panel = el("map-copy");
    const form = el("copy-options");
    const button = el("copy-save");
    const message = el("copy-status");
    panel.open = false;
    message.textContent = "";
    form.reset();
    form.onsubmit = async (e) => {
        e.preventDefault();
        if (button.disabled || !current || !canPlan() || contextKey(current.map) !== roomContext)
            return;
        const request = { profile: current.profileGeneration, generation: chart.generation,
            name: el("copy-name").value.trim(), format: el("copy-format").value };
        button.disabled = true;
        message.textContent = "Saving…";
        try {
            const result = await fetch("/map-copy", {
                method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify(request), signal: AbortSignal.timeout(31000),
            });
            const text = await result.json();
            if (roomTools.open && current?.map?.generation === chart.generation)
                message.textContent = text;
        }
        catch {
            message.textContent = "Save unconfirmed. Check the profile map folder.";
        }
        finally {
            button.disabled = false;
        }
    };
}
function mapGames(chart) {
    const panel = el("map-games");
    const list = el("games-list");
    const button = el("games-save");
    const message = el("games-status");
    const ask = async (games) => {
        const result = await fetch("/map-games", {
            method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: JSON.stringify({ profile: current.profileGeneration, generation: chart.generation, games }),
            signal: AbortSignal.timeout(31000),
        });
        if (!result.ok && result.status !== 409)
            throw Error();
        return await result.json();
    };
    const stale = () => !roomTools.open || current?.map?.generation !== chart.generation;
    panel.open = false;
    message.textContent = "";
    list.replaceChildren();
    button.hidden = true;
    panel.ontoggle = async () => {
        if (!panel.open || !current)
            return;
        button.hidden = true;
        message.textContent = "";
        list.replaceChildren();
        try {
            const reply = await ask();
            if (stale())
                return;
            if (typeof reply === "string") {
                message.textContent = reply;
                return;
            }
            const games = reply.games ?? [];
            list.replaceChildren(...games.map(game => {
                const label = document.createElement("label");
                const box = document.createElement("input");
                box.type = "checkbox";
                box.value = game.name;
                box.disabled = !!game.blocked;
                label.append(box, game.name + (game.blocked ? " (" + game.blocked + ")" : ""));
                return label;
            }));
            button.hidden = !games.some(game => !game.blocked);
            if (!games.length)
                message.textContent = "No other games yet. A saved game appears here after you have opened it once.";
        }
        catch {
            message.textContent = "Could not list your games. Close this section and try again.";
        }
    };
    el("games-form").onsubmit = async (event) => {
        event.preventDefault();
        if (button.disabled || !current || !canPlan() || contextKey(current.map) !== roomContext)
            return;
        const games = [...list.querySelectorAll("input:checked")].map(box => box.value);
        if (!games.length) {
            message.textContent = "Choose at least one game.";
            return;
        }
        button.disabled = true;
        message.textContent = "Copying…";
        try {
            const reply = await ask(games);
            if (stale())
                return;
            if (typeof reply === "string")
                message.textContent = reply;
            else
                message.textContent = [
                    reply.copied?.done.length ? "Copied to " + reply.copied.done.join(", ") + "." : "",
                    ...(reply.copied?.failed ?? []).map(game => "Not copied to " + game.name + ": " + game.blocked + "."),
                ].filter(Boolean).join(" ");
        }
        catch {
            message.textContent = "Copy unconfirmed. Check the map folders of the games you chose.";
        }
        finally {
            button.disabled = false;
        }
    };
}
function openTools(target) {
    const chart = current?.map;
    const here = chart?.rooms.find(r => r.current);
    if (!canPlan() || !chart || !here)
        return;
    roomContext = contextKey(chart);
    mapCopy(chart);
    mapGames(chart);
    const picker = el("tool-room");
    picker.replaceChildren(new Option(chart.selected.length ? "Selected rooms (" + chart.selected.length + ")" : "Map actions", ""));
    for (const room of chart.rooms)
        picker.add(new Option(roomInfo(room), String(room.id)));
    picker.value = target ? String(target.id) : "";
    const submit = (command) => {
        if (!canPlan() || contextKey(current?.map) !== roomContext)
            return;
        const request = { generation: chart.generation, revision: chart.revision, area: chart.areaId,
            from: here.id, target: picker.value ? Number(picker.value) : null, command };
        roomTools.close();
        post({ type: "maptool", request }).catch(() => notice("Map update unconfirmed. Check the room before retrying."));
    };
    const undo = el("room-undo");
    undo.hidden = !chart.undo;
    if (chart.undo) {
        const [id, description] = chart.undo;
        undo.textContent = "Undo last " + description;
        undo.onclick = () => {
            if (current?.map?.undo?.[0] !== id) {
                roomTools.close();
                notice("Map changed. Open room tools again.");
                return;
            }
            picker.value = "";
            submit({ operation: "undo", id });
        };
    }
    const actions = (parent, entries) => {
        for (const item of entries) {
            if (item.key !== null) {
                const button = document.createElement("button");
                button.textContent = item.display || item.key;
                button.onclick = () => submit({ operation: "invoke", key: item.key, selected: chart.selected });
                parent.append(button);
            }
            else {
                const group = document.createElement("details");
                const summary = document.createElement("summary");
                summary.textContent = item.display;
                group.append(summary);
                actions(group, item.children);
                parent.append(group);
            }
        }
    };
    const tree = el("room-actions");
    tree.replaceChildren();
    actions(tree, chart.tools);
    const form = el("edit-room");
    const input = (key) => form.elements.namedItem(key);
    const fields = ["name", "symbol", "environment", "weight", "x", "y", "z"];
    const populate = () => {
        const room = chart.rooms.find(r => r.id === Number(picker.value));
        populateExits(room, chart, submit);
        populateCreation(room, chart, submit);
        populateBatch(room, chart, submit);
        const repair = el("layout-review");
        const plan = chart.layout;
        repair.hidden = !!room || !plan;
        repair.open = false;
        if (plan && !room) {
            const list = el("layout-list");
            list.replaceChildren();
            el("layout-summary").textContent = plan.issue || (plan.moves.length
                ? "Keep #" + plan.anchor + " fixed and move " + plan.moves.length + " room(s) along two-way compass exits."
                : "These rooms already line up.");
            for (const [id, x, y] of plan.moves) {
                const source = chart.rooms.find(r => r.id === id);
                const item = document.createElement("li");
                item.textContent = "#" + id + " " + source.name + " (" + source.x + ", " + source.y + ") → (" + x + ", " + y + ")";
                list.append(item);
            }
            const apply = el("layout-apply");
            apply.hidden = !plan.moves.length;
            apply.onclick = () => {
                if (current?.map?.batchStamp !== chart.batchStamp || !current?.map?.layout?.moves.length) {
                    roomTools.close();
                    notice("Map changed. Review the layout again.");
                    return;
                }
                submit({ operation: "layout", stamp: chart.batchStamp });
            };
        }
        populateRemoval(room, chart, submit);
        const before = room?.edit;
        form.hidden = !before;
        el("tool-hint").hidden = !!room || !!chart.removal || !!chart.batchStamp || chart.tools.length > 0;
        el("tool-hint").textContent = chart.selected.length > 1 ?
            "Select visible, editable rooms on the current floor to change them together." : "Choose a room to edit its details.";
        if (!before)
            return;
        for (const key of fields)
            input(key).value = String(before[key]);
        for (const key of ["x", "y", "z"])
            input(key).disabled = !chart.moveAllowed;
        input("locked").checked = before.locked;
        form.onsubmit = event => {
            event.preventDefault();
            const live = current?.map?.rooms.find(r => r.id === room?.id);
            if (JSON.stringify(live?.edit) !== JSON.stringify(before)) {
                roomTools.close();
                notice("Room changed while editing. Open the room again to review it.");
                return;
            }
            const after = Object.fromEntries(fields.map(key => [key, input(key).type === "number"
                    ? input(key).valueAsNumber : input(key).value]));
            const locked = input("locked").checked;
            submit({ operation: "edit", before, after: { ...after, locked } });
        };
    };
    picker.onchange = populate;
    populate();
    roomTools.showModal();
    // A soft keyboard can shrink and pan the visual viewport without resizing the page.
    const viewport = window.visualViewport;
    if (viewport) {
        const fit = () => {
            roomTools.style.maxHeight = Math.floor(viewport.height * 0.88) + "px";
            roomTools.style.top = viewport.offsetTop + "px";
            roomTools.style.bottom = (innerHeight - viewport.offsetTop - viewport.height) + "px";
        };
        fit();
        viewport.addEventListener("resize", fit);
        viewport.addEventListener("scroll", fit);
        roomTools.addEventListener("close", () => {
            viewport.removeEventListener("resize", fit);
            viewport.removeEventListener("scroll", fit);
        }, { once: true });
    }
}
roomButton.onclick = () => {
    const chart = current?.map;
    openTools(chart?.selected.length ? undefined : chart?.rooms.find(r => r.current));
};
el("close-room-tools").onclick = () => roomTools.close();
function roomInfo(room) {
    const barriers = room.barriers?.map(([dir, , , door, locked]) => " · " + dir + (["", " open door", " closed door", " locked door"][door] ?? "") +
        (locked ? " route locked" : "")).join("") ?? "";
    const transitions = room.transitions?.map(([name, , , area, z]) => " · " + name + " → " + (area ? area + ", " : "") + "floor " + z).join("") ?? "";
    const vertical = room.up && room.down ? " · Up/down" : room.up ? " · Up" : room.down ? " · Down" : "";
    const unknown = room.stubs?.length ? " · Unexplored: " + room.stubs.map(([name]) => name).join(", ") : "";
    return [room.symbol, roomLabel(room.name), "#" + room.id].filter(Boolean).join(" ") + vertical + unknown + transitions + barriers + (room.highlight ? " · Highlighted" : "");
}
const roomTests = new WeakMap();
const mapViews = "#map, #embedded-map, #extra-maps canvas, .map-view canvas, #atlas-canvas, .map3d";
const viewName = (target) => target.matches("#atlas-canvas, .map3d:not(.map-view *)") ? "atlas" : "map";
let pointed;
let toldRoom;
let roomTimer;
let roomTested = 0;
// Tests at most 8 times a second, always against the latest pointer position.
function checkPointedRoom() {
    roomTimer ??= window.setTimeout(() => {
        roomTimer = undefined;
        roomTested = performance.now();
        if (!connected || !current || current.secret)
            return;
        const profile = current.profileGeneration;
        if (toldRoom?.profile !== profile)
            toldRoom = undefined;
        const room = pointed && roomTests.get(pointed.target)?.(pointed);
        if (room === toldRoom?.room)
            return;
        const view = pointed ? viewName(pointed.target) : toldRoom.view;
        toldRoom = room === undefined ? undefined : { profile, room, view };
        mapDelivery = mapDelivery.then(async () => {
            if (connected && !current?.secret)
                await post({ type: "maphover", room: room ?? null, view });
        }).catch(() => { });
    }, Math.max(0, roomTested + 125 - performance.now()));
}
// A view repainted: another room may now be under a still pointer.
function repaintedMap(target) {
    if (pointed?.target === target)
        checkPointedRoom();
}
function leftMap(target) {
    if (!target || pointed?.target !== target)
        return;
    pointed = undefined;
    checkPointedRoom();
}
OwnWindow.onDocument("mousemove", event => {
    const target = OwnWindow.element(event.target);
    if (!target?.matches(mapViews))
        return leftMap(pointed?.target);
    pointed = { target, offsetX: event.offsetX, offsetY: event.offsetY };
    checkPointedRoom();
});
OwnWindow.onDocument("mouseout", event => {
    if (!event.relatedTarget)
        leftMap(pointed?.target);
});
let hoveredId;
function hoverRoom(room, canvas = sidebarMap) {
    hoveredId = room?.id;
    const here = current?.map?.rooms.find((r) => r.current);
    const detail = room ?? here;
    if (detail) {
        const info = el("map-detail");
        info.textContent = roomInfo(detail) + " · Env " + detail.environment;
        info.title = info.textContent;
        el("map-chip").style.backgroundColor = detail.color;
    }
    const name = room?.transitions?.length || room?.stubs?.length || room?.barriers?.length || room?.highlight
        ? roomInfo(room) : room ? room.name || "Room " + room.id : "";
    const selectable = canPlan() && room && (selecting || !room.current);
    const action = selecting ? "Toggle selection" : room?.direction ? "Move " + room.direction :
        current?.display?.interface.routePreview ? "Preview route" : "Walk here";
    canvas.title = selectable ? name + " · " + action : name;
    canvas.classList.toggle("can-step", !!selectable);
}
// Gestures use the painted camera's CSS coordinates, even when the other
// map has a different zoom or device pixels differ from CSS pixels.
const recenter = el("map-recenter");
const embedded = el("embedded-map");
let cameraKey = "";
let embeddedZoom = 100;
let embeddedSource = "";
function mapCamera(canvas, zoom) {
    const primary = canvas === sidebarMap;
    const camera = {
        x: 0, y: 0,
        hit: (_at) => undefined,
        reset() {
            if (drag)
                dragged = true;
            drag = undefined;
            canvas.classList.remove("panning", "can-step");
            canvas.title = "";
            camera.x = camera.y = 0;
            if (primary)
                recenter.hidden = true;
        },
    };
    let drag;
    let dragged = false;
    const step = () => Math.min(canvas.clientWidth, canvas.clientHeight) * zoom() / 1000;
    function point(event, toggle) {
        const scale = step();
        if (!scale)
            return;
        mapPoint([camera.x + (event.offsetX - canvas.clientWidth / 2) / scale,
            camera.y + (canvas.clientHeight / 2 - event.offsetY) / scale], toggle);
    }
    function panTo(x, y) {
        camera.x = Math.max(-4, Math.min(4, x));
        camera.y = Math.max(-4, Math.min(4, y));
        if (primary)
            recenter.hidden = !camera.x && !camera.y;
        hoverRoom(undefined, canvas);
        paintMap(canvas, current?.map, zoom());
    }
    if (primary) {
        recenter.onclick = () => {
            panTo(0, 0);
            canvas.focus({ preventScroll: true });
        };
    }
    else {
        canvas.tabIndex = 0;
        canvas.onwheel = event => {
            if (event.ctrlKey || event.metaKey || !event.deltaY || drag)
                return;
            event.preventDefault();
            embeddedZoom = Math.min(250, Math.max(100, embeddedZoom - 25 * Math.sign(event.deltaY)));
            panTo(camera.x, camera.y);
            mapPoint();
        };
    }
    canvas.onkeydown = event => {
        if (drag || !current?.map || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey)
            return;
        switch (event.key) {
            case "ArrowLeft":
                panTo(camera.x - 1, camera.y);
                break;
            case "ArrowRight":
                panTo(camera.x + 1, camera.y);
                break;
            case "ArrowUp":
                panTo(camera.x, camera.y + 1);
                break;
            case "ArrowDown":
                panTo(camera.x, camera.y - 1);
                break;
            case "Home":
                if (!primary)
                    embeddedZoom = current.map.embeddedZoom ?? current.map.zoom ?? 100;
                panTo(0, 0);
                break;
            default: return;
        }
        event.preventDefault();
        mapPoint();
    };
    canvas.onpointerdown = event => {
        if (!event.isPrimary || event.button !== 0 || drag)
            return;
        dragged = false;
        if (!current?.map)
            return;
        drag = { id: event.pointerId, x: event.clientX, y: event.clientY, startX: camera.x, startY: camera.y };
        canvas.setPointerCapture(event.pointerId);
    };
    canvas.onpointermove = event => {
        if (event.pointerId !== drag?.id)
            return;
        const dx = event.clientX - drag.x, dy = event.clientY - drag.y;
        if (!dragged && Math.hypot(dx, dy) < 5)
            return;
        const scale = step();
        if (!scale)
            return;
        if (!dragged) {
            dragged = true;
            canvas.classList.add("panning");
            mapPoint();
        }
        panTo(drag.startX - dx / scale, drag.startY + dy / scale);
    };
    canvas.onlostpointercapture = event => {
        if (event.pointerId !== drag?.id)
            return;
        drag = undefined;
        canvas.classList.remove("panning");
    };
    canvas.onmousemove = event => {
        if (drag && dragged)
            return;
        hoverRoom(camera.hit(event), canvas);
        point(event);
    };
    canvas.onmouseleave = () => {
        hoverRoom(undefined, canvas);
        mapPoint();
    };
    canvas.oncontextmenu = event => {
        event.preventDefault();
        openTools(camera.hit(event));
    };
    canvas.onclick = event => {
        if (dragged || !canPlan())
            return;
        const room = camera.hit(event);
        const here = current?.map?.rooms.find(r => r.current);
        if (!room || !here)
            return;
        if (selecting || event.shiftKey)
            return point(event, room.id);
        if (room.current)
            return;
        if (!room.direction) {
            const review = !!current?.display?.interface.routePreview && current.builtInMap !== false;
            if (review && !primary && el("side").hidden) {
                sidebarChosen = true;
                sidebar(true);
            }
            return requestRoute(room.id, !review);
        }
        post({ type: "step", from: here.id, to: room.id, direction: room.direction }).catch(() => notice("Movement unconfirmed. Check your location before retrying."));
    };
    return camera;
}
const primaryCamera = mapCamera(sidebarMap, () => mapZoom);
const embeddedCamera = mapCamera(embedded, () => embeddedZoom);
const choose = el("map-select");
const clearSelection = el("map-clear");
let selecting = false;
let hoverTimer;
let hoverDelivery;
let mapDelivery = Promise.resolve();
// Any button, on any view of the map. Scripts may ask where the mouse is, so
// a waiting pointer position goes first.
OwnWindow.onDocument("mousedown", event => {
    const target = OwnWindow.element(event.target);
    if (!target?.matches(mapViews))
        return;
    // Taken now: a drag or a menu may move the map before this is delivered.
    const room = roomTests.get(target)?.(event);
    const button = ["left", "middle", "right"][event.button];
    const click = room !== undefined && button ? { room, button, view: viewName(target) } : undefined;
    clearTimeout(hoverTimer);
    hoverDelivery?.();
    mapDelivery = mapDelivery.then(async () => {
        if (connected && !current?.secret)
            await post({ type: "mappress", click });
    }).catch(() => { });
});
function mapPoint(position = null, toggle, clear = false) {
    clearTimeout(hoverTimer);
    hoverDelivery = undefined;
    const chart = current?.map;
    const here = chart?.rooms.find(r => r.current);
    if (!here || !chart || !connected || current?.secret)
        return;
    const command = { type: "mappoint", generation: chart.generation, from: here.id, position, toggle, clear };
    const deliver = () => {
        hoverDelivery = undefined;
        mapDelivery = mapDelivery.then(async () => {
            if (connected && !current?.secret)
                await post(command);
        }).catch(() => {
            if (toggle || clear)
                notice("Map selection could not be updated.");
        });
    };
    if (position && !toggle)
        hoverTimer = window.setTimeout(hoverDelivery = deliver, 40);
    else
        deliver();
}
choose.onclick = () => {
    selecting = !selecting;
    drawMap();
};
clearSelection.onclick = () => mapPoint(undefined, undefined, true);
const zoomIn = el("zoom-in");
const zoomOut = el("zoom-out");
function setZoom(percent) {
    mapZoom = Math.min(250, Math.max(100, percent));
    zoomIn.disabled = mapZoom === 250;
    zoomOut.disabled = mapZoom === 100;
    el("zoom-reset").textContent = mapZoom + "%";
    hoverRoom();
    paintMap(sidebarMap, current?.map, mapZoom);
}
function manualZoom(percent) {
    const area = current?.map?.areaId;
    if (area === undefined)
        return;
    setZoom(percent);
    const value = mapZoom;
    pendingZoom = [...pendingZoom.slice(-31), value];
    // Keep rapid clicks ordered even if several land between snapshots.
    zoomRequests = zoomRequests.then(async () => {
        if (current?.map?.areaId !== area)
            return;
        try {
            await post({ type: "zoom", area, percent: value });
        }
        catch {
            pendingZoom = [];
            notice("Map zoom could not be saved.");
        }
    });
}
zoomIn.onclick = () => manualZoom(mapZoom + 25);
zoomOut.onclick = () => manualZoom(mapZoom - 25);
el("zoom-reset").onclick = () => manualZoom(100);
// Pictures that maps refer to, fetched once and dropped when no map wants them.
const mapImages = new Map();
function syncImages(chart) {
    const wanted = new Set();
    for (const view of [chart, ...(current?.views ?? []).map(v => v.chart)]) {
        for (const label of [...view?.labels ?? [], ...view?.perspective?.labels ?? []])
            if ("image" in label)
                wanted.add(label.image);
    }
    for (const [id, entry] of mapImages) {
        if (wanted.has(id))
            continue;
        entry.controller.abort();
        entry.bitmap?.close();
        mapImages.delete(id);
    }
    for (const id of wanted) {
        if (mapImages.has(id))
            continue;
        const controller = new AbortController();
        mapImages.set(id, { controller });
        void fetch("/map-image?id=" + encodeURIComponent(id), { headers: auth, signal: controller.signal })
            .then(async (response) => {
            if (!response.ok)
                return;
            const bitmap = await createImageBitmap(await response.blob());
            const entry = mapImages.get(id);
            if (entry?.controller !== controller)
                return bitmap.close();
            entry.bitmap = bitmap;
            drawMap();
        })
            .catch(() => { });
    }
}
const extraMaps = document.createElement("div");
extraMaps.id = "extra-maps";
el("map-footer").after(extraMaps);
// Terrain markers remain upright when the camera turns. The underlying
// environment colour and the outline denoting the floor are unchanged.
const terrainIcons = {
    water: new Path2D("M-7 -2 Q-3 -6 0 -2 T7 -2 M-7 3 Q-3 -1 0 3 T7 3"),
    road: new Path2D("M-5 5 L-3 -5 M5 5 L3 -5 M0 -5 V-3 M0 0 V3"),
    forest: new Path2D("M0 -7 L5 0 H3 L6 4 H-6 L-3 0 H-5 Z M0 4 V7"),
    building: new Path2D("M-6 -1 L0 -6 L6 -1 M-4 -2 V5 H4 V-2 M0 5 V2"),
};
const perspectivePanel = document.createElement("details");
const perspectiveTitle = document.createElement("summary");
const perspectiveCanvas = document.createElement("canvas");
perspectivePanel.id = "perspective";
perspectivePanel.open = true;
perspectivePanel.hidden = true;
perspectiveCanvas.setAttribute("role", "img");
const terrainView = new TerrainView.Panel();
// Mirror the live camera choices in Preferences without changing map geometry.
const perspectiveFloors = document.createElement("div");
perspectiveFloors.setAttribute("role", "group");
perspectiveFloors.setAttribute("aria-label", "Show floors");
perspectiveFloors.append("Show floors");
function perspectiveSwitch(text) {
    const label = document.createElement("label");
    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = true;
    input.onchange = () => drawPerspective(current?.map);
    label.append(input, text);
    perspectiveFloors.append(label);
    return input;
}
const floorsAbove = perspectiveSwitch("Above");
const floorsBelow = perspectiveSwitch("Below");
// Inspect the loaded scene locally. A new Lua camera takes precedence.
const perspectiveTools = document.createElement("div");
perspectiveTools.className = "view-camera";
perspectiveTools.setAttribute("role", "group");
perspectiveTools.setAttribute("aria-label", "Perspective camera");
const perspectiveKeys = [
    ["ArrowLeft", "↶", "Rotate left"], ["ArrowRight", "↷", "Rotate right"],
    ["ArrowUp", "↑", "Tilt toward overhead"], ["ArrowDown", "↓", "Tilt toward horizon"],
    ["-", "−", "Zoom out"], ["+", "+", "Zoom in"], ["Home", "Reset", "Reset camera"],
];
let cameraSource = "";
let cameraTilt = 0, cameraAngle = 0, cameraZoom = 0;
function adjustPerspective(key) {
    const camera = current?.map?.perspective?.camera;
    if (!camera || perspectiveCanvas.hidden || (key.startsWith("Arrow") && !camera[1]))
        return false;
    switch (key) {
        case "ArrowLeft":
            cameraAngle = (cameraAngle + 345) % 360;
            break;
        case "ArrowRight":
            cameraAngle = (cameraAngle + 15) % 360;
            break;
        case "ArrowUp":
            cameraTilt = Math.max(0.01, cameraTilt - 10);
            break;
        case "ArrowDown":
            cameraTilt = Math.min(82, cameraTilt + 10);
            break;
        case "-":
            cameraZoom = Math.max(-4, cameraZoom - 1);
            break;
        case "=":
        case "+":
            cameraZoom = Math.min(8, cameraZoom + 1);
            break;
        case "Home":
            cameraSource = "";
            break;
        default: return false;
    }
    drawPerspective(current?.map);
    return true;
}
for (const [key, label, action] of perspectiveKeys) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = label;
    button.title = action + " (" + key + ")";
    button.setAttribute("aria-label", action);
    button.onclick = () => adjustPerspective(key);
    if (key.startsWith("Arrow"))
        button.className = "orbit";
    perspectiveTools.append(button);
}
perspectiveCanvas.tabIndex = 0;
perspectiveCanvas.title = "Drag or use arrow keys to rotate and tilt, + or − to zoom, Home to reset";
perspectiveCanvas.onkeydown = event => {
    if (event.isComposing || event.altKey || event.metaKey || event.ctrlKey ||
        (event.shiftKey && event.key !== "+"))
        return;
    if (adjustPerspective(event.key))
        event.preventDefault();
};
let perspectiveDrag;
perspectiveCanvas.onpointerdown = event => {
    if (event.button || !event.isPrimary || !current?.map?.perspective?.camera[1])
        return;
    perspectiveDrag = { id: event.pointerId, x: event.clientX, y: event.clientY, tilt: cameraTilt, angle: cameraAngle };
    perspectiveCanvas.setPointerCapture(event.pointerId);
};
perspectiveCanvas.onpointermove = event => {
    const drag = perspectiveDrag;
    if (drag?.id !== event.pointerId)
        return;
    // Whole degrees, as in Preferences.
    const turn = Math.round((event.clientX - drag.x) * 0.4), lift = Math.round((event.clientY - drag.y) * 0.4);
    if (turn)
        cameraAngle = ((drag.angle - turn) % 360 + 360) % 360;
    if (lift)
        cameraTilt = Math.min(82, Math.max(0.01, drag.tilt - lift));
    if (turn || lift)
        drawPerspective(current?.map);
};
perspectiveCanvas.onlostpointercapture = () => perspectiveDrag = undefined;
// Solid rooms, drawn by the graphics card under perspectiveCanvas. That
// canvas then holds only the symbols, and stays the one people operate.
const perspectiveView = document.createElement("div");
perspectiveView.className = "perspective-view";
let solidRooms;
let solidScene = "", solidBroken = false, solidLoading = false;
function closeSolid() {
    solidRooms?.close();
    solidRooms = undefined;
    solidScene = "";
}
// Returns the 3D view once it is there. Until then, or without WebGL2, the
// rooms are drawn flat.
function openSolid() {
    if (solidRooms || solidBroken || solidLoading)
        return solidRooms;
    const flat = () => {
        solidBroken = true;
        closeSolid();
        drawPerspective(current?.map);
    };
    solidLoading = true;
    Atlas.loadThree().then(() => {
        solidLoading = false;
        if (perspectivePanel.hidden || !perspectivePanel.open || perspectiveCanvas.hidden)
            return;
        solidRooms = MapView.open(perspectiveView, "", { select() { }, fallback: flat, model: Atlas.modelFile });
        if (!solidRooms)
            return;
        solidRooms.canvas.tabIndex = -1;
        solidRooms.canvas.setAttribute("aria-hidden", "true");
        perspectiveView.append(perspectiveCanvas);
        drawPerspective(current?.map);
    }, () => {
        solidLoading = false;
        flat();
    });
    return undefined;
}
// A custom line replaces the straight one on its floor. Between floors the
// stairs stay too, because the line itself does not climb.
function withLines(scene) {
    const floors = new Map(scene.rooms.map(room => [room.id, room.z]));
    const pair = (a, b) => Math.min(a, b) + ":" + Math.max(a, b);
    const replaced = new Set((scene.lines ?? []).filter(({ from, to }) => floors.get(from) === floors.get(to))
        .map(({ from, to }) => pair(from, to)));
    if (!replaced.size)
        return scene;
    return { ...scene, edges: scene.edges.filter(([from, to]) => !replaced.has(pair(from, to))),
        rooms: scene.rooms.map(room => ({ ...room, oneWay: room.oneWay?.filter(id => !replaced.has(pair(room.id, id))) })) };
}
// Lettering a label is slow, so keep the signs while nothing in them changes.
let signs = [], signsKey = "";
function signsFor(scene, visible) {
    const labels = (scene.labels ?? []).filter(label => visible(label.z) &&
        (!("image" in label) || mapImages.get(label.image)?.bitmap));
    const key = JSON.stringify(labels);
    if (key !== signsKey) {
        signsKey = key;
        signs = labels.flatMap(label => ("image" in label ? MapView.picture(label, mapImages.get(label.image).bitmap)
            : MapView.letters({ ...label, height: label.fixed ? 0 : label.height })) ?? []);
    }
    return signs;
}
// The rooms on the 3D canvas, in the form the symbols need.
function showSolid(view, chart, scene, visible) {
    const origin = scene.rooms[0], levels = [...new Set(scene.rooms.map(room => room.z))].filter(visible);
    const key = JSON.stringify([current?.profileGeneration, chart.areaId, scene.rooms.map(r => [r.id, r.x, r.y, r.z, r.color]),
        scene.edges, scene.lines, levels, scene.looks, scene.areaLook, scene.models, chart.background]);
    if (key !== solidScene) {
        solidScene = key;
        const exits = new Map(scene.rooms.map(room => [room.id, []]));
        for (const [from, to] of scene.edges)
            exits.get(from)?.push(["", to, chart.areaId]);
        view.canvas.style.background = chart.background || "#101e28";
        view.show(scene.rooms.map(room => ({ ...room, locked: false, exits: exits.get(room.id) })), visible, scene.looks, scene.areaLook, scene.models, true, scene.lines);
    }
    const labels = signsFor(scene, visible);
    if (view.signs !== labels)
        view.hang(labels);
    view.ink(chart.exitColor || "#64838c");
    view.emphasise(origin.z);
    view.pin(current?.overlay, chart.areaId);
    view.setCamera(MapView.scriptCamera([scene.camera[0], cameraTilt, cameraAngle, scene.camera[3]], cameraZoom, origin));
}
perspectiveView.append(perspectiveCanvas);
perspectivePanel.append(perspectiveTitle, terrainView.container, perspectiveTools, perspectiveFloors, perspectiveView);
extraMaps.prepend(perspectivePanel);
perspectivePanel.ontoggle = () => {
    // Opening the panel again retries a lost graphics context.
    if (!perspectivePanel.open)
        solidBroken = false;
    drawPerspective(current?.map);
};
// Use a pinhole camera aimed at the current room. Keep this projection
// independent of movement and hit-testing on the top-down map.
function drawPerspective(chart) {
    const scene = chart?.perspective && TerrainView.resolve(chart.perspective);
    perspectivePanel.hidden = !scene;
    terrainView.update(chart?.area ?? "", scene?.tiles ? scene : null, perspectivePanel.open);
    perspectiveCanvas.hidden = !!scene?.tiles;
    if (!scene || scene.tiles || !perspectivePanel.open)
        closeSolid();
    if (!chart || !scene)
        return;
    const origin = scene.rooms[0];
    const canvas = perspectiveCanvas;
    const levels = new Set(scene.rooms.map(room => room.z));
    perspectiveFloors.hidden = !!scene.tiles || levels.size < 2;
    const visible = (z) => z === origin.z || (z > origin.z ? floorsAbove.checked : floorsBelow.checked);
    const rooms = scene.tiles || (floorsAbove.checked && floorsBelow.checked)
        ? scene.rooms : scene.rooms.filter(room => visible(room.z));
    const count = scene.tiles ? levels.size : [...levels].filter(visible).length;
    const floorText = count < levels.size ? count + " of " + levels.size + " floors"
        : count + (count === 1 ? " floor" : " floors");
    perspectiveTitle.textContent = "3D map · " + floorText +
        (origin.live ? " · Live terrain: " + origin.kit : "") + TerrainView.countText(scene);
    perspectiveTools.hidden = scene.tiles;
    const [radius, baseTilt, baseAngle, roll] = scene.camera;
    const baseZoom = current?.display?.interface.cameraZoom ?? 0;
    const source = [current?.profileGeneration, chart.areaId, baseZoom, ...scene.camera].join("/");
    if (source !== cameraSource) {
        cameraSource = source;
        cameraTilt = baseTilt;
        cameraAngle = baseAngle;
        cameraZoom = baseZoom;
        // Grid areas use a fixed overhead camera with zero tilt.
        for (const button of perspectiveTools.querySelectorAll(".orbit"))
            button.hidden = !baseTilt;
    }
    const tilt = cameraTilt, azimuth = cameraAngle, zoom = 2 ** (cameraZoom / 4);
    canvas.setAttribute("aria-label", "3D map of " + chart.area + ", floor " + origin.z +
        ", " + rooms.length + (rooms.length === 1 ? " room" : " rooms") + ", tilt " + tilt + "°, azimuth " + azimuth + "°, roll " + roll + "°, zoom " + Math.round(100 * zoom) + "%" +
        (origin.kit ? ", current terrain " + origin.kit + (origin.live ? " (live)" : "") : "") + TerrainView.exitText(origin) + TerrainView.countText(scene));
    if (!perspectivePanel.open || scene.tiles)
        return;
    const w = canvas.clientWidth, h = canvas.clientHeight;
    if (!w || !h)
        return;
    const scale = Math.min(devicePixelRatio, 4096 / Math.max(w, h));
    canvas.width = w * scale;
    canvas.height = h * scale;
    const ctx = canvas.getContext("2d");
    ctx.scale(scale, scale);
    const traced = withLines(scene), solid = openSolid();
    if (solid) {
        showSolid(solid, chart, traced, visible);
        const spots = solid.spots();
        TerrainView.drawExits(ctx, traced, new Map([...spots].map(([id, [x, y]]) => [id, { x, y }])));
        // A symbol on another floor would show through the rooms in front of it.
        for (const { id, z, kit } of rooms) {
            const spot = spots.get(id);
            if (spot && z === origin.z && !scene.models?.[id])
                drawKit(ctx, kit, spot[0], spot[1], Math.min(40, 0.28 * spot[2]));
        }
        const home = spots.get(origin.id);
        if (home)
            drawPlayer(ctx, home[0], home[1], home[2]);
        return;
    }
    ctx.fillStyle = chart.background || "#101e28";
    ctx.fillRect(0, 0, w, h);
    ctx.translate(w / 2, h / 2);
    const [t, a, r] = [tilt, azimuth, roll].map(v => v * Math.PI / 180);
    const focal = Math.min(w, h) * 1.2 * zoom;
    const points = new Map();
    const project = (mapX, mapY, mapZ) => {
        const x = mapX - origin.x, y = mapY - origin.y, z = (mapZ - origin.z) * 1.5;
        const radial = x * Math.cos(a) + y * Math.sin(a);
        const right = y * Math.cos(a) - x * Math.sin(a);
        const up = z * Math.sin(t) - radial * Math.cos(t);
        const depth = 12 * radius - radial * Math.sin(t) - z * Math.cos(t);
        if (depth < 0.3)
            return;
        return { depth, x: (right * Math.cos(r) + up * Math.sin(r)) * focal / depth,
            y: (right * Math.sin(r) - up * Math.cos(r)) * focal / depth };
    };
    for (const { id, x, y, z, color, kit } of rooms) {
        const at = project(x, y, z);
        if (at)
            points.set(id, { ...at, z, color, kit });
    }
    const labels = signsFor(scene, visible);
    MapView.paintSigns(ctx, labels, false, origin.z, project);
    ctx.lineWidth = 2;
    for (const [from, to] of traced.edges) {
        const p = points.get(from), q = points.get(to);
        if (!p || !q)
            continue;
        ctx.strokeStyle = p.z === q.z ? chart.exitColor || "#64838c" : ColorVision.mark("#e7ca96");
        ctx.setLineDash(p.z === q.z ? [] : [4, 3]);
        ctx.beginPath();
        ctx.moveTo(p.x, p.y);
        ctx.lineTo(q.x, q.y);
        ctx.stroke();
    }
    ctx.setLineDash([]);
    MapView.paintLines(ctx, scene.lines ?? [], id => points.get(id)?.z, project);
    TerrainView.drawExits(ctx, traced, points);
    const sorted = Array.from(points.values()).sort((a, b) => b.depth - a.depth);
    for (const p of sorted) {
        const size = Math.min(40, Math.max(2, 0.28 * focal / p.depth));
        ctx.fillStyle = p.color;
        ctx.strokeStyle = ColorVision.mark(p.z === origin.z ? "#86d7d0" : "#e7ca96");
        ctx.beginPath();
        ctx.arc(p.x, p.y, size, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
        drawKit(ctx, p.kit, p.x, p.y, size);
    }
    MapView.paintSigns(ctx, labels, true, origin.z, project);
    drawPlayer(ctx, 0, 0, focal / (12 * radius));
}
function drawKit(ctx, kit, x, y, size) {
    if (!kit || kit === "plain" || size < 5)
        return;
    const icon = terrainIcons[kit];
    ctx.save();
    ctx.translate(x, y);
    ctx.scale(size / 10, size / 10);
    ctx.lineJoin = "round";
    ctx.lineCap = "round";
    ctx.strokeStyle = "#10202d";
    ctx.lineWidth = 3.6;
    ctx.stroke(icon);
    ctx.strokeStyle = "#fff";
    ctx.lineWidth = 1.8;
    ctx.stroke(icon);
    ctx.restore();
}
// unit is the number of pixels per map step.
function drawPlayer(ctx, x, y, unit) {
    ctx.lineWidth = 2;
    ctx.strokeStyle = "#fff";
    ctx.beginPath();
    ctx.arc(x, y, Math.min(40, Math.max(2, 0.28 * unit)) + 4, 0, Math.PI * 2);
    ctx.stroke();
}
/** Gives the player a file. The Android app has no downloads of its own, so it asks where the file goes. */
function saveFile(name, data) {
    const android = window.MistAndroid;
    if (android) {
        const reader = new FileReader();
        reader.onload = () => android.saveFile(name, data.type, String(reader.result).split(",")[1] ?? "");
        reader.readAsDataURL(data);
        return;
    }
    const link = document.createElement("a");
    link.href = URL.createObjectURL(data);
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
}
function dragBy(handle, begin) {
    handle.addEventListener("pointerdown", event => {
        const button = event.target.closest("button");
        if (event.button || !event.isPrimary || (button && button !== handle))
            return;
        const move = begin(), { pointerId, clientX, clientY } = event;
        handle.setPointerCapture(pointerId);
        handle.onpointermove = e => { if (e.pointerId === pointerId)
            move(e.clientX - clientX, e.clientY - clientY); };
        handle.onlostpointercapture = () => { handle.onpointermove = null; };
    });
}
const viewPanels = new Map();
const floatingMaps = document.createElement("div");
floatingMaps.id = "floating-maps";
document.body.append(floatingMaps);
let topView = 0;
const viewOut = (view) => OwnWindow.isOut("v:" + view.id);
const viewsLive = () => connected && !!current && !current.secret && !current.replay;
function adjustView(id, action) {
    const view = current?.views?.find(v => v.id === id);
    if (!viewsLive() || !view)
        return;
    void post({ type: "viewcamera", profile: current.profileGeneration, generation: view.generation, view: id, action })
        .catch(() => notice("Could not update the map camera."));
}
// The space below the menu bar, toolbar and tabs. Views stay inside it.
function viewSpace() {
    const top = Math.min(innerHeight / 2, Math.max(0, el("menubar").getBoundingClientRect().bottom, el("toolbar").getBoundingClientRect().bottom, el("tab-gap").getBoundingClientRect().bottom));
    return { top, width: innerWidth, height: innerHeight - top };
}
function placeView(view, box = view.box) {
    if (!view.floating || viewOut(view))
        return;
    const space = viewSpace();
    const w = Math.min(space.width, Math.max(260, box.w)), h = Math.min(space.height, Math.max(240, box.h));
    view.box = box;
    Object.assign(view.panel.style, {
        width: w + "px", height: h + "px",
        left: Math.max(0, Math.min(space.width - w, box.x)) + "px",
        top: Math.max(space.top, Math.min(innerHeight - h, box.y)) + "px",
    });
}
// Changes start from what is on screen, not from a place outside the window.
function shiftView(view, resize) {
    const { left: x, top: y, width: w, height: h } = view.panel.getBoundingClientRect();
    return (dx, dy) => placeView(view, resize ?
        { x, y, w: Math.min(innerWidth - x, w + dx), h: Math.min(innerHeight - y, h + dy) } : { x: x + dx, y: y + dy, w, h });
}
function dockView(view, floating) {
    view.floating = floating;
    view.folded = false;
    view.panel.removeAttribute("style");
    (floating ? floatingMaps : extraMaps).append(view.panel);
    if (floating)
        view.panel.style.zIndex = String(++topView);
    else if (el("side").hidden) {
        sidebarChosen = true;
        sidebar(true);
    }
    mapControls();
    placeView(view);
    drawViews();
    view.panel.scrollIntoView({ block: "nearest" });
    view.buttons.dock.focus();
}
function viewGuest(view) {
    const host = view.panel.parentNode, next = view.panel.nextSibling;
    return {
        key: "v:" + view.id, title: view.title.textContent, node: view.panel,
        placed: place => postOwnWindow({ view: view.id }, place),
        resized() {
            drawViews();
            view.solid?.draw();
        },
        back() {
            host.insertBefore(view.panel, next?.parentNode === host ? next : null);
            if (host === extraMaps)
                mapControls();
            drawViews();
            placeView(view);
        },
        forget: () => postOwnWindow({ view: view.id }),
    };
}
function toggleOwnView(view) {
    if (viewOut(view))
        return OwnWindow.bringBack("v:" + view.id);
    if (!viewsLive())
        return;
    view.folded = false;
    if (OwnWindow.open(viewGuest(view)))
        mapControls();
}
function closeViewSolid(view) {
    view.task?.abort();
    view.task = undefined;
    clearTimeout(view.timer);
    view.timer = undefined;
    view.tries = view.next = 0;
    view.survey = undefined;
    if (!view.solid)
        return;
    const focused = view.panel.ownerDocument.activeElement === view.solid.canvas;
    leftMap(view.solid.canvas);
    view.solid.close();
    view.solid = undefined;
    view.canvas.style.visibility = "";
    if (focused)
        view.buttons.solid.focus();
}
function removeView(view) {
    const focused = view.panel.contains(view.panel.ownerDocument.activeElement);
    OwnWindow.drop("v:" + view.id);
    view.wanted = false;
    closeViewSolid(view);
    leftMap(view.canvas);
    viewResizes.unobserve(view.stage);
    view.panel.remove();
    viewPanels.delete(view.id);
    if (focused && connected)
        field.focus();
}
// The map in 3D is the whole area, as in the area map. It is read again when
// the rooms in sight no longer match it.
function drawViewSolid(view, chart) {
    const centre = chart?.rooms.find(room => room.current);
    if (!view.wanted || !chart || !centre || !view.stage.clientWidth)
        return closeViewSolid(view);
    const area = [current.profileGeneration, current.views.find(v => v.id === view.id).generation, chart.areaId].join();
    const seen = {
        place: [centre.id, chart.zoom, chart.range].join(),
        rooms: JSON.stringify([chart.rooms.map(room => ({ ...room, player: 0, current: 0, highlight: 0 })), chart.edges, chart.customLines, chart.labels]),
    };
    if (view.area !== area) {
        // Another area's rooms must not stay on screen.
        closeViewSolid(view);
        view.area = area;
    }
    const survey = view.survey;
    const known = new Map(survey?.rooms.map(room => [room.id, room]));
    const stale = !survey || (seen.rooms !== view.seen.rooms && (seen.place === view.seen.place ||
        chart.rooms.some(room => {
            const old = known.get(room.id);
            return old ? old.x !== room.x || old.y !== room.y || old.z !== chart.z : !survey.truncated || room === centre;
        })));
    if (stale && !view.task)
        readViewArea(view, chart.areaId, centre.id, seen);
    if (!survey)
        return;
    if (!view.solid) {
        view.solid = MapView.open(view.stage, "Map view " + view.id + " in 3D", {
            select() { },
            fallback: () => {
                view.wanted = false;
                closeViewSolid(view);
                view.note.textContent = MenuLanguage.text("3D view unavailable. Showing the 2D map.");
                view.buttons.solid.setAttribute("aria-pressed", "false");
            },
            painted: () => { if (view.solid)
                repaintedMap(view.solid.canvas); },
            model: Atlas.modelFile,
        });
        if (!view.solid)
            return;
        const opened = view.solid;
        roomTests.set(opened.canvas, at => opened.idAt(at.offsetX, at.offsetY));
        leftMap(view.canvas);
        view.canvas.style.visibility = "hidden";
        Atlas.render(opened, survey);
        view.camera = "";
    }
    const solid = view.solid;
    view.note.textContent = "";
    solid.canvas.setAttribute("aria-description", view.canvas.getAttribute("aria-label") ?? "");
    solid.canvas.style.background = chart.background || "#101e28";
    solid.ink(chart.exitColor || "#64838c");
    solid.emphasise(chart.z);
    solid.wear(chart.marker);
    solid.mark(current?.map?.rooms.find(room => room.current)?.id, centre.id);
    solid.pin(current?.overlay, chart.areaId);
    // Follow the view, but leave the camera alone while the view stays put.
    const camera = [centre.id, centre.x, centre.y, chart.z, chart.zoom].join();
    if (camera !== view.camera) {
        view.camera = camera;
        solid.setCamera({ ...solid.cameraState, target: MapView.world({ ...centre, z: chart.z }), distance: 1200 / (chart.zoom ?? 100) });
    }
}
function readViewArea(view, area, focus, seen) {
    if (!viewsLive())
        return;
    const wait = view.next - performance.now();
    if (wait > 0) {
        view.timer ??= window.setTimeout(() => {
            view.timer = undefined;
            drawViews();
        }, wait);
        return;
    }
    // The client only reads areas out for a player whose room is known.
    const here = current.map?.rooms.some(room => room.current);
    if (!view.survey)
        view.note.textContent = MenuLanguage.text(here ? "Loading 3D map…" :
            "3D needs your current room on the map. Showing the 2D map.");
    if (!here)
        return;
    const job = view.task = new AbortController();
    void Atlas.loadThree().then(() => Atlas.survey(area, focus, job.signal).catch(() => undefined), () => null).then(survey => {
        if (job.signal.aborted)
            return;
        view.task = undefined;
        if (survey === null) {
            view.wanted = false;
            view.note.textContent = MenuLanguage.text("3D view unavailable. Showing the 2D map.");
        }
        else {
            // The map may have changed, or the client may be busy. Ask again later.
            view.tries = survey ? 0 : Math.min(view.tries + 1, 5);
            view.next = performance.now() + 1000 * 2 ** view.tries;
        }
        if (survey) {
            view.survey = survey;
            view.seen = seen;
            if (view.solid)
                Atlas.render(view.solid, survey);
        }
        drawViews();
    });
}
let viewFrame = 0;
const viewResizes = new ResizeObserver(() => {
    cancelAnimationFrame(viewFrame);
    viewFrame = requestAnimationFrame(drawViews);
});
window.addEventListener("resize", () => { for (const view of viewPanels.values())
    placeView(view); });
function openView(id) {
    const make = (tag, className) => {
        const node = document.createElement(tag);
        node.className = className;
        return node;
    };
    const panel = make("section", "map-view"), head = make("div", "view-head"), title = make("h2", "view-title");
    const stage = make("div", "view-stage"), canvas = document.createElement("canvas"), note = make("p", "view-note");
    const areas = document.createElement("select"), controls = make("div", "view-camera");
    panel.dataset.view = String(id);
    note.setAttribute("role", "status");
    const tool = (name, text, run) => {
        const button = make("button", "view-" + name);
        button.type = "button";
        button.textContent = text;
        if (run)
            button.onclick = run;
        return button;
    };
    const last = [...viewPanels.values()].filter(v => v.floating).length;
    const game = el("surface").getBoundingClientRect(), w = 400, h = Math.min(500, Math.round(innerHeight * 0.6));
    const view = {
        id, panel, head, title, stage, canvas, note, areas,
        profile: current.profileGeneration,
        buttons: {
            fold: tool("fold", "▾", () => { view.folded = !view.folded; drawViews(); }),
            move: tool("move", "✥"),
            solid: tool("solid", "3D", () => {
                view.wanted = !view.wanted;
                view.note.textContent = "";
                drawViews();
            }),
            dock: tool("dock", "", () => dockView(view, !view.floating)),
            own: tool("own", "", () => toggleOwnView(view)),
            close: tool("close", "✕", () => adjustView(id, "close")),
            size: tool("size", ""),
        },
        floating: true, folded: false,
        box: { x: game.right - w - 16 - 28 * last, y: game.top + 16 + 28 * last, w, h },
        wanted: false, seen: { place: "", rooms: "" }, camera: "", tries: 0, next: 0,
    };
    const { fold, move, solid, dock, own, close, size } = view.buttons;
    head.append(fold, title, move, solid, dock, own, close);
    controls.setAttribute("role", "group");
    controls.setAttribute("aria-label", "Camera for map view " + id);
    for (const [action, label, tip] of [
        ["out", "−", "Zoom out"], ["reset", "100%", "Reset zoom"],
        ["in", "+", "Zoom in"], ["above", "▲", "Go up one floor"], ["below", "▼", "Go down one floor"],
        ["player", "Player", "Center on player"]
    ]) {
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = label;
        button.dataset.camera = action;
        button.title = tip;
        button.setAttribute("aria-label", tip + " in view " + id);
        button.onclick = () => adjustView(id, action);
        controls.append(button);
    }
    areas.setAttribute("aria-label", "Area in view " + id);
    areas.onchange = () => {
        const area = Number(areas.value);
        // The next drawing puts the old choice back if the client refuses.
        if (areas.value)
            adjustView(id, { area });
    };
    controls.append(areas);
    stage.append(canvas);
    panel.append(head, stage, note, controls, size);
    head.onclick = event => {
        if (!view.floating && !viewOut(view) && !event.target.closest("button"))
            fold.click();
    };
    dragBy(head, () => view.floating && !viewOut(view) ? shiftView(view, false) : () => { });
    dragBy(move, () => shiftView(view, false));
    dragBy(size, () => shiftView(view, true));
    for (const [button, resize] of [[move, false], [size, true]])
        button.onkeydown = event => {
            const x = Number(event.key === "ArrowRight") - Number(event.key === "ArrowLeft");
            const y = Number(event.key === "ArrowDown") - Number(event.key === "ArrowUp");
            if ((!x && !y) || event.ctrlKey || event.altKey || event.metaKey)
                return;
            event.preventDefault();
            event.stopPropagation();
            shiftView(view, resize)(x * 20, y * 20);
        };
    const raise = () => {
        if (view.floating && panel.style.zIndex !== String(topView))
            panel.style.zIndex = String(++topView);
    };
    panel.addEventListener("pointerdown", raise);
    panel.addEventListener("focusin", raise);
    viewPanels.set(id, view);
    floatingMaps.append(panel);
    raise();
    placeView(view);
    viewResizes.observe(stage);
    return view;
}
function drawViews() {
    const views = current?.views ?? [];
    for (const view of viewPanels.values()) {
        if (view.profile !== current?.profileGeneration || !views.some(({ id }) => id === view.id))
            removeView(view);
    }
    for (const { id, chart } of views) {
        const view = viewPanels.get(id) ?? openView(id);
        const { panel, title, canvas, areas, folded, buttons } = view;
        const out = viewOut(view), floating = view.floating && !out;
        const centre = chart?.rooms.find(r => r.current);
        const name = chart && centre ? chart.area + " · Z " + chart.z + " · " + (centre.name || "#" + centre.id) : "Waiting for rooms";
        title.textContent = "View " + id + " · " + name;
        title.title = name;
        OwnWindow.retitle("v:" + id, title.textContent);
        panel.setAttribute("aria-label", "Map view " + id);
        panel.classList.toggle("floating", floating);
        panel.classList.toggle("folded", folded);
        const say = (button, text) => {
            button.title = MenuLanguage.text(text);
            button.setAttribute("aria-label", button.title + " · " + MenuLanguage.text("Map view") + " " + id);
        };
        say(buttons.fold, "Show or hide this map");
        say(buttons.move, "Drag to move, or use the arrow keys");
        say(buttons.size, "Drag to resize, or use the arrow keys");
        say(buttons.solid, "Show this map in 3D");
        say(buttons.dock, floating ? "Dock in the sidebar" : "Float over the game");
        say(buttons.own, out ? "Bring back" : "Move to its own window");
        say(buttons.close, "Close");
        buttons.dock.textContent = MenuLanguage.text(floating ? "Dock" : "Float");
        buttons.own.textContent = out ? "↙" : "↗";
        buttons.own.disabled = !out && !viewsLive();
        buttons.dock.hidden = out;
        buttons.fold.hidden = floating || out;
        buttons.move.hidden = buttons.size.hidden = !floating;
        buttons.fold.setAttribute("aria-expanded", String(!folded));
        buttons.close.disabled = !viewsLive();
        canvas.hidden = !chart;
        const zoom = chart?.zoom ?? 100;
        for (const button of panel.querySelectorAll("[data-camera]")) {
            const action = button.dataset.camera;
            if (action === "reset") {
                button.textContent = Math.round(zoom) + "%";
                button.setAttribute("aria-label", "Reset zoom in view " + id + ", currently " + button.textContent);
            }
            button.disabled = !viewsLive() ||
                (action === "player" ? !current?.map : !chart) ||
                (action === "above" && !chart?.above) || (action === "below" && !chart?.below) ||
                (action === "in" && zoom >= 400) || (action === "out" && zoom <= 25);
        }
        const list = current?.viewAreas ?? [];
        const key = JSON.stringify(list);
        // Rebuilding the options would close a list that is open.
        if (areas.dataset.list !== key) {
            areas.dataset.list = key;
            areas.replaceChildren(...list.map(([area, name]) => new Option(name || "Area " + area, String(area))));
        }
        const shown = chart && list.some(([area]) => area === chart.areaId) ? String(chart.areaId) : "";
        if (areas.value !== shown)
            areas.value = shown;
        areas.disabled = !viewsLive() || !list.length;
        if (view.stage.clientWidth && chart)
            paintMap(canvas, chart, chart.zoom, true);
        drawViewSolid(view, chart);
        buttons.solid.setAttribute("aria-pressed", String(view.wanted));
    }
}
// Work in surface pixels, leaving Lua's requested borders and mapper geometry
// intact. The reduced log area also drives the reported terminal columns/rows.
function layoutConsole(state) {
    const width = surface.clientWidth, height = surface.clientHeight;
    // Profile borders reserve console space for overlays. Leave a readable
    // center even when a package was designed for a much larger display.
    const borders = state.widgets.borders.map(n => Math.max(0, n));
    // Preserve asymmetric layouts when one panel uses more than half
    // the surface but the opposite panel still leaves room for text.
    for (const axis of [0, 1]) {
        const size = axis ? width : height;
        if (borders[axis] + borders[axis + 2] > size * 0.96) {
            for (const i of [axis, axis + 2])
                borders[i] = Math.min(borders[i], Math.floor(size * 0.48));
        }
    }
    const request = state.widgets.mapBox;
    // A map in a user window is clipped by it and takes no room from the log.
    const inWindow = !!request && request.parent !== "main";
    const room = inWindow ? embedded.parentElement : surface;
    const map = request && (request.fill || !hidePackageMap) && state.map && request.width > 0 && request.height > 0 &&
        (room.ownerDocument !== document || !workspace.classList.contains("console-only")) ? {
        x: request.x, y: request.y, width: Math.min(request.width, room.clientWidth), height: Math.min(request.height, room.clientHeight)
    } : null;
    const padded = borders.some(n => n > 0);
    if (map && !inWindow && state.display?.interface.avoidMap) {
        const [top, right, bottom, left] = borders;
        const w = width - left - right, h = height - top - bottom;
        const x = Math.max(left, map.x), y = Math.max(top, map.y);
        const endX = Math.min(width - right, map.x + map.width), endY = Math.min(height - bottom, map.y + map.height);
        if (endX > x && endY > y) {
            const gap = 4;
            // Each candidate keeps three original edges. Require enough space for
            // a readable line and several rows before comparing usable areas.
            const choices = [
                [top, width - map.x + gap, bottom, left],
                [top, right, bottom, map.x + map.width + gap],
                [top, right, height - map.y + gap, left],
                [map.y + map.height + gap, right, bottom, left],
            ];
            let best = 0;
            for (const edges of choices) {
                const cw = width - edges[1] - edges[3], ch = height - edges[0] - edges[2];
                if (cw < Math.min(300, w * 0.45) || ch < Math.min(110, h * 0.45) || cw * ch <= best)
                    continue;
                best = cw * ch;
                borders.splice(0, 4, ...edges);
            }
            if (!best && w > gap && h > gap) {
                // A full-size overlay can cover every edge. Keep the map inside
                // its original box and split along the longer available axis.
                const horizontal = w >= h;
                const start = horizontal ? x : y, end = horizontal ? endX : endY;
                const center = horizontal ? left + w / 2 : top + h / 2;
                const keepEnd = (start + end) / 2 >= center;
                const split = keepEnd ? Math.ceil(center) : Math.floor(center);
                const pos = keepEnd ? split : start;
                const length = keepEnd ? end - split : split - start;
                if (horizontal) {
                    map.x = pos;
                    map.width = length;
                    borders[keepEnd ? 1 : 3] = (keepEnd ? width - split : split) + gap;
                }
                else {
                    map.y = pos;
                    map.height = length;
                    borders[keepEnd ? 2 : 0] = (keepEnd ? height - split : split) + gap;
                }
            }
        }
    }
    const area = el("scroll-area");
    const inset = borders.map(n => n + "px").join(" ");
    if (area.dataset.layout !== inset) {
        area.dataset.layout = inset;
        area.style.inset = inset;
        if (!paused && findPanel.hidden && !state.pinned)
            logView.scrollTop = logView.scrollHeight;
    }
    logView.style.padding = padded ? "6px 10px" : "";
    return map;
}
// Draw the current maps.
function drawMap() {
    drawPerspective(current?.map);
    drawViews();
    const chart = current?.map;
    const key = chart ? JSON.stringify([chart.generation, chart.areaId, chart.z, chart.rooms.find(r => r.current)?.id]) : "";
    if (key !== cameraKey) {
        cameraKey = key;
        primaryCamera.reset();
        embeddedCamera.reset();
    }
    syncImages(chart);
    roomButton.disabled = !canPlan() || !(chart?.tools.length || chart?.rooms.some(r => r.edit));
    if (roomTools.open && (!canPlan() || roomContext !== contextKey(chart)))
        roomTools.close();
    const count = chart?.selected.length ?? 0;
    choose.disabled = clearSelection.disabled = !canPlan();
    choose.setAttribute("aria-pressed", String(selecting));
    say(choose, selecting ? "Done" : "Select");
    clearSelection.hidden = !count;
    say(clearSelection, "Clear " + count);
    el("map-footer").hidden = !chart;
    el("room-stale").hidden = current?.roomConfirmed !== false;
    const zoom = chart?.zoom ?? 100;
    if (chart && (chart.areaId !== lastArea || zoom !== lastZoom)) {
        // Keep the latest local click visible while earlier clicks are in flight.
        const ack = chart.areaId === lastArea ? pendingZoom.lastIndexOf(zoom) : -1;
        if (ack === -1) {
            pendingZoom = [];
            setZoom(zoom);
        }
        else {
            pendingZoom.splice(0, ack + 1);
        }
        lastZoom = zoom;
        lastArea = chart.areaId;
    }
    const title = chart?.title || "Local map";
    say(el("map-title"), title);
    el("map-title").title = title;
    say(el("area"), chart?.area ?? "");
    el("area").title = chart?.area ?? "";
    el("floor").hidden = !chart;
    say(el("floor"), chart ? "Z " + chart.z : "");
    el("map-details").hidden = !chart;
    hoverRoom(chart?.rooms.find((r) => r.id === hoveredId));
    el("empty").hidden = !!chart;
    if (!chart) {
        const tsunami = /^(tsunami\.)?thebigwave\.net$/i.test(current?.host ?? "");
        el("empty").textContent = tsunami && current?.gmcp && current.transport !== "Telnet"
            ? "Waiting for a mapped room. After login, try gmcp enable room, then look."
            : "Waiting for a mapped room";
    }
    const box = current ? layoutConsole(current) : null;
    const source = current?.widgets.mapBox && chart ? JSON.stringify([chart.generation, chart.areaId, chart.embeddedZoom ?? zoom]) : "";
    if (source !== embeddedSource) {
        embeddedSource = source;
        embeddedZoom = chart?.embeddedZoom ?? zoom;
        embeddedCamera.reset();
    }
    const fill = current?.widgets.mapBox?.fill; // The map window has a close button instead.
    hideMapButton.hidden = !current?.widgets.mapBox || fill || !chart;
    embedded.hidden = !box || !chart;
    secondMap.hidden = embedded.hidden;
    secondMap.textContent = showSecondMap ? "Hide second map" : "Show second map";
    secondMap.setAttribute("aria-expanded", String(showSecondMap));
    el("chart").hidden = el("zoom").hidden = !embedded.hidden && !showSecondMap;
    if (box && chart) {
        // A package may use a translucent mapper over the console. Paint its
        // RGBA background once on the canvas, without the opaque CSS grid below.
        Object.assign(embedded.style, {
            background: chart.background ? "transparent" : "",
            left: box.x + "px",
            top: box.y + "px",
            width: fill ? "100%" : box.width + "px",
            height: fill ? "100%" : box.height + "px",
        });
        paintMap(embedded, chart, embeddedZoom);
    }
    paintMap(sidebarMap, chart, mapZoom);
    Atlas.repin();
}
function paintMap(canvas, chart, zoom = 100, secondary = false) {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    canvas.setAttribute("role", "img");
    canvas.setAttribute("aria-label", "Waiting for a mapped room");
    const scale = Math.min(OwnWindow.home(canvas).devicePixelRatio, 4096 / Math.max(w, h, 1));
    canvas.width = w * scale;
    canvas.height = h * scale;
    const camera = canvas === sidebarMap ? primaryCamera : canvas === embedded ? embeddedCamera : undefined;
    if (!chart || !w || !h) {
        roomTests.delete(canvas);
        repaintedMap(canvas);
        if (camera) {
            camera.hit = () => undefined;
            hoverRoom(undefined, canvas);
        }
        return;
    }
    const here = chart.rooms.find((r) => r.current);
    const stale = current?.roomConfirmed === false;
    const summary = [chart.title || "Local map", chart.area, "Floor " + chart.z,
        (secondary ? "Centred room " : stale ? "Last known location " : "Current room ") + roomInfo(here)];
    for (const room of chart.rooms) {
        if (room.direction)
            summary.push(room.direction + " to " + roomInfo(room));
    }
    const player = secondary && chart.rooms.find((r) => r.player);
    if (player)
        summary.push(player.current ? (stale ? "Your last known location" : "You are here")
            : (stale ? "Last known location " : "You are at ") + (player.name || "#" + player.id));
    for (const id of here.oneWay ?? [])
        summary.push("One-way exit to #" + id);
    for (const label of chart.labels)
        summary.push("image" in label ? "Map image" : label.text);
    for (const info of chart.info)
        summary.push(info.text);
    canvas.setAttribute("aria-label", summary.filter(Boolean).join(". "));
    if (!secondary) {
        el("room").title = roomInfo(here);
        el("room").textContent = roomLabel(here.name) || "Room " + here.id;
    }
    const ctx = canvas.getContext("2d");
    // A map that a package places in the console keeps its dark ground.
    const light = canvas !== embedded && !chart.background && ColorVision.lightGround();
    const mark = (color) => ColorVision.mapMark(color, light);
    ctx.scale(scale, scale);
    if (chart.background) {
        ctx.fillStyle = chart.background;
        ctx.fillRect(0, 0, w, h);
    }
    const step = (Math.min(w, h) / 10) * (zoom / 100);
    const originX = w / 2 - (camera?.x ?? 0) * step;
    const originY = h / 2 + (camera?.y ?? 0) * step;
    ctx.save();
    ctx.translate(originX, originY);
    const appearance = current?.display?.map;
    const d = step * (appearance?.size ?? 5) / 10;
    if (appearance?.grid && step >= 5) {
        ctx.save();
        ctx.beginPath();
        const edge = (chart.range ?? 4) + 0.5;
        for (let i = -edge; i <= edge; i++) {
            ctx.moveTo(i * step, -edge * step);
            ctx.lineTo(i * step, edge * step);
            ctx.moveTo(-edge * step, i * step);
            ctx.lineTo(edge * step, i * step);
        }
        ctx.strokeStyle = "#8eb4c04a";
        ctx.lineWidth = 1;
        ctx.stroke();
        ctx.restore();
    }
    // Text labels anchor at their top left. Keep them out of room hit testing.
    const labels = (top) => {
        ctx.save();
        ctx.textAlign = "left";
        ctx.textBaseline = "top";
        ctx.lineJoin = "round";
        for (const label of chart.labels) {
            if (label.top !== top)
                continue;
            if ("image" in label) {
                const bitmap = mapImages.get(label.image)?.bitmap;
                if (bitmap)
                    ctx.drawImage(bitmap, (label.x - here.x) * step, (here.y - label.y) * step, label.width * step, label.height * step);
                continue;
            }
            const rows = label.text.split(/\r?\n/).slice(0, 12);
            const size = label.fixed || !label.height
                ? label.points * (96 / 72) : label.height * step / (1.2 * rows.length);
            const font = Math.min(96, Math.max(3, size));
            const x = (label.x - here.x) * step;
            const y = (here.y - label.y) * step;
            ctx.font = font + "px sans-serif";
            const width = Math.max(...rows.map(row => ctx.measureText(row).width));
            ctx.fillStyle = label.bg;
            ctx.fillRect(x, y, width + 4, font * 1.2 * rows.length + 2);
            ctx.lineWidth = Math.max(1, font / 10);
            ctx.strokeStyle = label.outline;
            const hidden = ColorVision.mapHides(label.fg, label.bg, light);
            ctx.fillStyle = hidden ? mark("#dbebec") : label.fg;
            rows.forEach((row, i) => {
                const baseline = y + 1 + i * font * 1.2;
                if (label.outline !== label.fg && !hidden)
                    ctx.strokeText(row, x + 2, baseline);
                ctx.fillText(row, x + 2, baseline);
            });
        }
        ctx.restore();
    };
    labels(false);
    const points = new Map();
    for (const r of chart.rooms)
        points.set(r.id, [(r.x - here.x) * step, (here.y - r.y) * step]);
    // Script highlights sit below paths and rooms so they cannot obscure the player or exit lines.
    ctx.save();
    for (const room of chart.rooms) {
        if (!room.highlight)
            continue;
        const [x, y] = points.get(room.id);
        const [units, inner, outer] = room.highlight;
        const radius = units * step;
        if (radius < 0.5)
            continue;
        const glow = ctx.createRadialGradient(x, y, 0, x, y, radius);
        glow.addColorStop(0, inner);
        glow.addColorStop(1, outer);
        ctx.fillStyle = glow;
        ctx.beginPath();
        ctx.arc(x, y, radius, 0, Math.PI * 2);
        ctx.fill();
    }
    ctx.restore();
    // Hit-test in the same CSS pixels as the drawing, independent of device scale.
    const hit = (at) => chart.rooms.find((r) => {
        const [x, y] = points.get(r.id);
        const dx = Math.abs(at.offsetX - originX - x), dy = Math.abs(at.offsetY - originY - y);
        return (appearance?.round ? Math.hypot(dx, dy) : Math.max(dx, dy)) <= Math.max(d / 2, step * 0.22);
    });
    if (camera)
        camera.hit = hit;
    roomTests.set(canvas, at => hit(at)?.id);
    repaintedMap(canvas);
    ctx.lineWidth = (appearance?.exits ?? 10) / 5;
    ctx.strokeStyle = ColorVision.mapLine(chart.exitColor || "#64838c", light);
    for (const [from, to] of chart.edges) {
        ctx.beginPath();
        ctx.moveTo(...points.get(from));
        ctx.lineTo(...points.get(to));
        ctx.stroke();
    }
    // Put a chevron halfway along an asymmetric link, pointing toward
    // its destination. It describes the map, not permission to walk.
    ctx.save();
    ctx.lineJoin = "round";
    ctx.lineCap = "round";
    for (const room of chart.rooms) {
        const [x, y] = points.get(room.id);
        for (const id of room.oneWay ?? []) {
            const [tx, ty] = points.get(id);
            const length = Math.hypot(tx - x, ty - y);
            const size = Math.min(6, step * 0.17, (length - d) / 3);
            if (size < 1.5)
                continue;
            const dx = (tx - x) / length, dy = (ty - y) / length;
            const mx = (x + tx) / 2, my = (y + ty) / 2;
            ctx.beginPath();
            ctx.moveTo(mx - size * (dx * 0.5 + dy), my - size * (dy * 0.5 - dx));
            ctx.lineTo(mx + size * dx * 0.5, my + size * dy * 0.5);
            ctx.lineTo(mx - size * (dx * 0.5 - dy), my - size * (dy * 0.5 + dx));
            ctx.stroke();
        }
    }
    ctx.restore();
    // A short outward arrow leads off this floor or into another area.
    ctx.save();
    ctx.strokeStyle = mark("#75dfce");
    ctx.lineWidth = Math.min(2, step / 10);
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    for (const room of chart.rooms) {
        if (!room.transitions)
            continue;
        const [x, y] = points.get(room.id);
        for (const [, dx, dy] of room.transitions) {
            if (!dx && !dy)
                continue;
            const reach = Math.min(step * 0.72, d / 2 + step * 0.32);
            const head = Math.min(4, step * 0.12) / Math.hypot(dx, dy);
            const tx = x + dx * reach, ty = y + dy * reach;
            ctx.beginPath();
            ctx.moveTo(x, y);
            ctx.lineTo(tx, ty);
            ctx.moveTo(tx - (dx + dy) * head, ty - (dy - dx) * head);
            ctx.lineTo(tx, ty);
            ctx.lineTo(tx - (dx - dy) * head, ty - (dy + dx) * head);
            ctx.stroke();
        }
    }
    ctx.restore();
    // Short, capped spokes stop before the next cell. They have no hit target.
    ctx.save();
    ctx.lineCap = "round";
    for (const room of chart.rooms) {
        if (!room.stubs?.length)
            continue;
        const [x, y] = points.get(room.id);
        const reach = Math.min(step * 0.68, Math.max(step * 0.56, d / 2 + step * 0.18));
        for (const [, dx, dy] of room.stubs) {
            if (!dx && !dy)
                continue;
            const endX = x + dx * reach, endY = y + dy * reach;
            const cap = Math.min(3, step * 0.09) / Math.hypot(dx, dy);
            ctx.beginPath();
            ctx.moveTo(x, y);
            ctx.lineTo(endX, endY);
            ctx.moveTo(endX - dy * cap, endY + dx * cap);
            ctx.lineTo(endX + dy * cap, endY - dx * cap);
            ctx.stroke();
        }
    }
    ctx.restore();
    ExitLines.paint(ctx, chart.customLines ?? [], here, step, d, appearance?.round, light);
    const plan = camera ? current?.walk : null;
    const route = plan && (plan.status === "preview" || plan.status === "walking") ? plan.rooms.slice(plan.completed) : [];
    ctx.strokeStyle = mark("#7cdeca");
    ctx.lineWidth = 3;
    for (let i = 1; i < route.length; i++) {
        const a = points.get(route[i - 1]);
        const b = points.get(route[i]);
        if (!a || !b)
            continue;
        ctx.beginPath();
        ctx.moveTo(...a);
        ctx.lineTo(...b);
        ctx.stroke();
    }
    ctx.lineWidth = 2;
    const marker = chart.marker;
    let marked;
    for (const r of chart.rooms) {
        const [x, y] = points.get(r.id);
        const onRoute = route.includes(r.id);
        if (marker && (secondary ? r.player : r.current))
            marked = [x, y];
        const ringed = r.current && (secondary || !marker);
        ctx.beginPath();
        if (appearance?.round)
            ctx.arc(x, y, d / 2, 0, Math.PI * 2);
        else
            ctx.roundRect(x - d / 2, y - d / 2, d, d, Math.min(3, d / 4));
        ctx.strokeStyle = mark(ringed ? "#fbd695" : onRoute ? "#7cdeca" : "#77b6bd");
        ctx.fillStyle = r.color;
        ctx.globalAlpha = r.alpha / 255;
        ctx.fill();
        ctx.globalAlpha = 1;
        ctx.lineWidth = ringed || onRoute ? 2 : (appearance?.stroke ?? 10) / 10;
        if (ringed || onRoute || appearance?.borders !== false)
            ctx.stroke();
        const symbol = appearance?.ids ? String(r.id) : r.symbol;
        if (symbol && d >= 7) {
            ctx.font = "bold " + Math.floor(d * 0.8) + "px sans-serif";
            ctx.textAlign = "center";
            ctx.textBaseline = "middle";
            ctx.fillStyle = r.symbolColor;
            ctx.fillText(symbol, x, y, d * 0.88);
        }
        if ((r.up || r.down) && step >= 12) {
            ctx.save();
            ctx.fillStyle = mark("#75dfce");
            ctx.strokeStyle = "#0b1925";
            ctx.lineWidth = 1;
            const size = Math.min(4.5, step * 0.14);
            for (const sign of [-1, 1]) {
                if (sign < 0 ? !r.up : !r.down)
                    continue;
                const cx = x + d / 2, cy = y + sign * d / 2;
                ctx.beginPath();
                ctx.moveTo(cx, cy + sign * size);
                ctx.lineTo(cx - size, cy - sign * size * 0.7);
                ctx.lineTo(cx + size, cy - sign * size * 0.7);
                ctx.closePath();
                ctx.fill();
                ctx.stroke();
            }
            ctx.restore();
        }
        if (onRoute && r.id === route.at(-1) && !r.current) {
            ctx.save();
            ctx.beginPath();
            ctx.moveTo(x, y - d / 2 - 1);
            ctx.lineTo(x - 5, y - d / 2 - 8);
            ctx.lineTo(x + 5, y - d / 2 - 8);
            ctx.closePath();
            ctx.fillStyle = mark("#fbd695");
            ctx.fill();
            ctx.restore();
        }
        // In another view the ring marks its centre, so the player gets a dot.
        if (r.player && !marker) {
            ctx.save();
            ctx.beginPath();
            ctx.arc(x, y, Math.max(2.5, d * 0.28), 0, Math.PI * 2);
            ctx.fillStyle = mark("#ff5a4f");
            ctx.strokeStyle = "#fff";
            ctx.lineWidth = 1.5;
            ctx.fill();
            ctx.stroke();
            ctx.restore();
        }
        if (ringed) {
            ctx.beginPath();
            ctx.arc(x, y, Math.min(step * 0.49, d * 0.84), 0, Math.PI * 2);
            ctx.stroke();
        }
    }
    if (marker && marked)
        MapPins.player(ctx, ...marked, d, marker);
    // Draw on the source side. Two directions of a link may have different doors.
    ctx.save();
    ctx.lineCap = "round";
    for (const room of chart.rooms) {
        if (!room.barriers?.length || step < 10)
            continue;
        const [x, y] = points.get(room.id);
        for (const [, dx, dy, door, locked] of room.barriers) {
            if (!dx && !dy)
                continue;
            const offset = Math.min(step * 0.46, d / 2 + step * 0.10);
            const half = Math.min(6, step * 0.16);
            ctx.save();
            ctx.translate(x + dx * offset, y + dy * offset);
            ctx.rotate(Math.atan2(dy, dx));
            ctx.strokeStyle = mark(locked || door === 3 ? "#ff8585" : door === 2 ? "#ffd182" : "#7be3aa");
            ctx.lineWidth = Math.max(2, Math.min(2.5, step * 0.09));
            ctx.beginPath();
            ctx.moveTo(0, -half);
            if (door === 1 && !locked) {
                ctx.lineTo(0, -half * 0.55);
                ctx.moveTo(0, half * 0.55);
            }
            ctx.lineTo(0, half);
            if (locked || door === 3) {
                ctx.moveTo(-half * 0.5, -half);
                ctx.lineTo(-half * 0.5, half);
            }
            ctx.stroke();
            ctx.restore();
        }
    }
    ctx.restore();
    labels(true);
    MapPins.paint(ctx, current?.overlay, MapPins.floor(chart.areaId, chart.z, -here.x * step, here.y * step, step), light);
    for (const id of chart.selected) {
        const point = points.get(id);
        if (!point)
            continue;
        const [x, y] = point;
        const side = step * 0.84;
        ctx.strokeStyle = mark("#ff91e0");
        ctx.lineWidth = 2;
        ctx.strokeRect(x - side / 2, y - side / 2, side, side);
    }
    ctx.restore();
    // Information stays fixed as rooms move underneath it.
    ctx.translate(w / 2, h / 2);
    // Keep the centre playable, including in small embedded mappers.
    let top = 4;
    ctx.textAlign = "left";
    ctx.textBaseline = "top";
    for (const info of chart.info) {
        ctx.font = (info.italic ? "italic " : "") + (info.bold ? "bold " : "") + "12px sans-serif";
        for (const line of info.text.split(/\r?\n/)) {
            if (!line)
                continue;
            if (top + 17 > h * 0.36 || w < 48)
                return;
            ctx.fillStyle = "rgba(8, 18, 28, 0.84)";
            ctx.fillRect(4, top, Math.min(w - 8, ctx.measureText(line).width + 12), 17);
            ctx.fillStyle = info.color ?? "#e5edf6";
            ctx.fillText(line, 10, top + 2, w - 20);
            top += 17;
        }
    }
}
// Health and other gauges in the sidebar.
function vitals(v) {
    const panel = el("vitals");
    panel.replaceChildren();
    if (v)
        for (const [key, label, color] of [
            ["hp", "Health", "#f08a81"],
            [v.mp != null ? "mp" : "mana", "Mana", "#85b8f6"],
            [v.moves != null ? "moves" : "mv", "Movement", "#7cdeca"],
            ["sp", "SP", "#f1c888"],
        ]) {
            if (v[key] == null)
                continue;
            const max = v["max" + key];
            const row = document.createElement("div"), title = document.createElement("div"), value = document.createElement("span");
            title.className = "value";
            title.textContent = label;
            value.textContent = String(v[key]) + (max > 0 ? " / " + max : "");
            title.append(value);
            row.append(title);
            if (max > 0) {
                const track = document.createElement("div"), bar = document.createElement("div");
                track.className = "track";
                bar.style.background = ColorVision.mark(color);
                bar.style.width = Math.min(100, Math.max(0, (100 * v[key]) / max)) + "%";
                track.append(bar);
                row.append(track);
            }
            panel.append(row);
        }
    el("vitals-health").hidden = panel.children.length > 0;
    if (!panel.children.length)
        panel.textContent = !connected ? "Not connected, so there are no vitals"
            : current?.gmcp ? "Waiting for GMCP vitals" : "GMCP is off, so there are no vitals";
}
// The transcript, and the recording and replay of a session.
function logDefaults(s) {
    const t = s.transcript, defaults = s.display?.interface;
    return t.active ? t : { html: defaults?.logHtml ?? t.html, timestamps: defaults?.logTime ?? t.timestamps };
}
const recordingControls = (() => {
    const button = el("record");
    const dialog = el("record-dialog");
    const format = el("transcript-format");
    const timestamps = el("transcript-timestamps");
    let previous, previousLog, profile;
    el("record-cancel").onclick = () => dialog.close();
    button.onclick = () => {
        const s = current;
        if (!s?.recording || button.disabled || button.hidden || document.querySelector("dialog[open]"))
            return;
        const r = s.recording, t = s.transcript;
        const defaults = logDefaults(s);
        format.value = defaults.html ? "html" : "text";
        timestamps.checked = defaults.timestamps;
        format.disabled = timestamps.disabled = t.active;
        el("transcript-path").textContent = t.error || t.path || "";
        el("transcript-toggle").textContent = t.active ? "Stop transcript" : "Start transcript";
        el("transcript-toggle").onclick = () => {
            if (!dialog.open)
                return;
            dialog.close();
            void post({ type: "transcript", generation: s.profileGeneration, revision: t.revision,
                start: !t.active, html: format.value === "html", timestamps: timestamps.checked })
                .catch(() => notice("Transcript change unconfirmed. Check Record."));
        };
        el("record-last").textContent = r.path ? (r.active ? "Recording to " : "Last recording: ") + r.path : "";
        el("record-start").textContent = r.active ? "Stop recording" : "Start recording";
        el("record-start").onclick = () => {
            if (!dialog.open)
                return;
            dialog.close();
            void post({ type: "record", generation: s.profileGeneration, revision: r.revision,
                start: !r.active }).catch(() => notice("Recording change unconfirmed. Check Record."));
        };
        dialog.showModal();
    };
    return (s) => {
        const r = s.recording, t = s.transcript;
        button.hidden = !r || !!s.replay;
        button.disabled = !s.connected;
        if (profile !== s.profileGeneration) {
            profile = s.profileGeneration;
            previous = previousLog = undefined;
        }
        if (dialog.open && (button.hidden || button.disabled || previous !== r?.revision || previousLog !== t.revision))
            dialog.close();
        if (!r || s.replay)
            return;
        const active = r.active || t.active;
        menuText(button, (active ? "● " : "") + MenuLanguage.text("Record"));
        button.classList.toggle("recording", active);
        const detail = r.path ? r.path + " (" + r.bytes.toLocaleString() + " bytes)" : "";
        const label = [r.active && "Replay recording", t.active && "Transcript"].filter(Boolean).join(" and ");
        button.title = active ? label + " active. Manage recordings" : "Record a replay or transcript";
        button.setAttribute("aria-label", button.title);
        if (previous !== r.revision) {
            if (r.error)
                notice(r.error);
            else if (r.active)
                notice("Recording to " + detail + ". Keep this file private.");
            else if (r.path)
                notice((r.bytes ? "Recording saved to " : "No packets recorded in ") + detail);
            previous = r.revision;
        }
        if (previousLog !== t.revision) {
            if (t.error)
                notice("Transcript failed. " + t.error);
            else if (t.active)
                notice("Writing transcript to " + t.path + ". Keep this file private.");
            else if (previousLog !== undefined)
                notice("Transcript stopped.");
            previousLog = t.revision;
        }
    };
})();
const rate = el("replay-rate");
const idleCap = el("replay-idle-cap");
idleCap.onchange = () => {
    const target = idleCap.value === "" ? undefined : Number(idleCap.value);
    void post({ type: "replay", action: "idleCap", target, generation: current?.profileGeneration })
        .catch(() => notice("Replay controls unavailable."));
};
for (const speed of [0.25, 0.5, 1, 2, 4, 8, 16, 32])
    rate.add(new Option(speed + "×", String(speed)));
function controlReplay(action, speed) {
    void post({ type: "replay", action, speed, generation: current?.profileGeneration }).catch(() => notice("Replay controls unavailable."));
}
el("replay-toggle").onclick = () => controlReplay(current?.replay?.paused && !current.replay.skipping ? "play" : "pause");
el("replay-forward10").onclick = () => controlReplay("forward10");
el("replay-forward60").onclick = () => controlReplay("forward60");
el("replay-step").onclick = () => controlReplay("step");
rate.onchange = () => controlReplay("speed", Number(rate.value));
const replayTime = el("replay-time");
const replayError = el("replay-error");
function parseReplayTime(text) {
    const match = /^(\d+)(?::([0-5]\d))?(?::([0-5]\d))?(?:\.(\d{1,3}))?$/.exec(text.trim());
    if (!match)
        return null;
    let seconds = Number(match[1]);
    if (match[2])
        seconds = seconds * 60 + Number(match[2]);
    if (match[3])
        seconds = seconds * 60 + Number(match[3]);
    const ms = seconds * 1000 + Number((match[4] ?? "").padEnd(3, "0"));
    return Number.isSafeInteger(ms) ? ms : null;
}
function seekMessage(message) {
    replayError.textContent = message;
    replayTime.setAttribute("aria-invalid", String(!!message));
}
replayTime.oninput = () => seekMessage("");
const rewindDialog = el("rewind");
const restartButton = el("replay-restart");
el("rewind-cancel").onclick = () => rewindDialog.close();
let restartFailed = false;
function requestRewind(target) {
    if (!current?.replay || current.replay.skipping || document.querySelector("dialog[open]"))
        return;
    const generation = current.profileGeneration;
    el("rewind-target").textContent = target === 0 ? "Pause before the first packet." :
        "Replay from the start and pause at " + (target / 1000) + " seconds.";
    el("rewind-confirm").onclick = () => {
        if (!rewindDialog.open || current?.profileGeneration !== generation)
            return;
        rewindDialog.close();
        seekMessage("");
        void post({ type: "replay", action: "rewind", target, generation }).catch(() => notice("Restart unconfirmed. Check the replay before retrying."));
    };
    rewindDialog.showModal();
    el("rewind-cancel").focus();
}
restartButton.onclick = () => requestRewind(0);
el("replay-seek").onsubmit = event => {
    event.preventDefault();
    const frame = current?.replay;
    if (!frame || frame.skipping)
        return;
    const target = parseReplayTime(replayTime.value);
    if (target === null)
        seekMessage("Enter seconds, m:ss or h:mm:ss.");
    else if (target < frame.elapsed || (target === 0 && frame.index > 0))
        return requestRewind(target);
    else if (target === frame.elapsed)
        seekMessage("Already at this time.");
    else if (target > frame.duration)
        seekMessage("Time exceeds recording length.");
    else {
        seekMessage("");
        void post({ type: "replay", action: "seek", target, generation: current?.profileGeneration }).catch(() => notice("Replay controls unavailable."));
        return;
    }
    replayTime.focus();
    replayTime.select();
};
function updateReplay(frame) {
    const done = frame.index === frame.count;
    const clock = (ms) => Math.floor(ms / 60000) + ":" + String(Math.floor(ms / 1000) % 60).padStart(2, "0");
    el("replay-controls").hidden = false;
    el("entry").hidden = true;
    if (findDock.parentElement === el("entry"))
        el("entry").after(findDock);
    menuText(el("history"), frame.index + " / " + frame.count + " packets");
    el("host").textContent = "Offline replay";
    el("transport").textContent = "Replay";
    el("transport").classList.remove("plain");
    el("quit").textContent = "Close";
    el("status").textContent = done ? "Finished" : frame.skipping ? "Advancing" : frame.paused ? "Paused" : "Playing";
    el("replay-toggle").textContent = frame.skipping ? "Stop skip" : frame.paused ? "Play" : "Pause";
    const progress = el("replay-progress");
    progress.max = frame.count;
    progress.value = frame.index;
    const precise = (ms) => clock(ms) + (ms % 1000 ? "." + String(ms % 1000).padStart(3, "0") : "");
    el("replay-clock").textContent = (frame.paused || done ? precise : clock)(frame.elapsed) + " / " + precise(frame.duration);
    const speed = String(frame.speed);
    if (![...rate.options].some(o => o.value === speed))
        rate.add(new Option(speed + "×", speed));
    rate.value = speed;
    const cap = String(frame.idle_cap_ms ?? "");
    if (![...idleCap.options].some(o => o.value === cap)) {
        idleCap.add(new Option("Max gap " + Number(cap) / 1000 + "s", cap));
    }
    idleCap.value = cap;
    idleCap.disabled = done || frame.skipping;
    for (const button of document.querySelectorAll("#replay-controls button"))
        button.disabled = done;
    replayTime.disabled = el("replay-jump").disabled = frame.skipping;
    restartButton.disabled = frame.skipping || (!frame.index && !frame.elapsed);
    if (frame.restart_failed && !restartFailed)
        notice("Replay restart failed. Check your scripts, automation and the client diagnostics.");
    restartFailed = frame.restart_failed;
    rate.disabled = done;
}
const pageTitle = document.title;
let alertTimer;
let lastNotice = 0;
const noticeTimers = new Map();
function dismissNotice(card) {
    window.clearTimeout(noticeTimers.get(card));
    noticeTimers.delete(card);
    card.remove();
}
let focusPending = false;
let sentFocus;
const viewFocused = OwnWindow.focused;
function clearAttention() {
    window.clearTimeout(alertTimer);
    document.title = pageTitle;
}
async function reportFocus() {
    if (viewFocused())
        clearAttention();
    if (focusPending || finished || !(current?.connected || current?.startupIdle || current?.replay))
        return;
    focusPending = true;
    try {
        // Keep at most one request in flight. A fast switch back must win.
        while (sentFocus !== viewFocused() && !finished) {
            const focused = viewFocused();
            await post({ type: "focus", focused });
            sentFocus = focused;
        }
    }
    catch {
        sentFocus = undefined;
    }
    finally {
        focusPending = false;
    }
}
OwnWindow.onWindow("focus", reportFocus);
OwnWindow.onWindow("blur", reportFocus);
OwnWindow.onDocument("visibilitychange", reportFocus);
function renderAttention(s) {
    if (current?.connected !== s.connected)
        sentFocus = undefined;
    const expiry = s.display?.interface.alerts === false ? null : s.attention?.alert;
    clearAttention();
    if (!viewFocused() && s.connected && !s.secret && !s.replay && s.attention?.unread) {
        document.title = "● " + pageTitle;
    }
    else if (!viewFocused() && expiry != null && (!expiry || expiry > Date.now())) {
        document.title = "● " + pageTitle;
        if (expiry)
            alertTimer = window.setTimeout(clearAttention, expiry - Date.now());
    }
    const stack = el("notifications");
    const hidden = s.display?.interface.notifications === false;
    if (hidden)
        Array.from(stack.children).forEach(dismissNotice);
    for (const [id, title, message, until] of s.attention?.notices ?? []) {
        if (id <= lastNotice || until <= Date.now())
            continue;
        lastNotice = id;
        if (hidden)
            continue;
        const card = document.createElement("div");
        const dismiss = document.createElement("button");
        dismiss.type = "button";
        dismiss.setAttribute("aria-label", "Dismiss notification");
        dismiss.textContent = "×";
        const heading = document.createElement("strong");
        heading.textContent = title;
        card.append(dismiss, heading);
        if (title !== message)
            card.append(document.createTextNode(message));
        if (stack.childElementCount >= 4)
            dismissNotice(stack.firstElementChild);
        stack.append(card);
        noticeTimers.set(card, window.setTimeout(() => dismissNotice(card), until - Date.now()));
        dismiss.onclick = () => dismissNotice(card);
    }
}
// A script can offer a URL or text, never open a tab or read system clipboard
// contents on its own. Keep previews stable for the duration of a decision.
const shareDialog = el("sharing");
const shareButton = el("share");
const outgoing = el("share-out");
const incoming = el("share-in");
const address = el("share-address");
const shareResult = el("share-result");
let preview;
const inviteAddress = el("share-invite-address");
let reviewedInvite;
let reviewedRevision = -1;
function renderSharing(s) {
    const data = s.sharing;
    shareButton.disabled = !data || s.secret || !(s.connected || s.replay);
    const inviteChanged = reviewedInvite?.[0] !== s.discordInvite?.[0] || reviewedInvite?.[1] !== s.discordInvite?.[1];
    const pending = !!data && ((inviteChanged && !!s.discordInvite) || !!data.link || (!!data.text && data.revision !== reviewedRevision));
    shareButton.classList.toggle("pending", pending);
    shareButton.title = pending ? "Review a script request" : "Session clipboard and links";
    if (shareDialog.open && (shareButton.disabled || inviteChanged || s.gameLink || preview?.revision !== data?.revision ||
        preview?.link?.[0] !== data?.link?.[0])) {
        shareDialog.close();
    }
}
shareButton.onclick = () => {
    const data = current?.sharing;
    if (!data || shareButton.disabled)
        return;
    preview = data;
    reviewedInvite = current?.discordInvite;
    el("share-invite").hidden = !reviewedInvite;
    el("share-game").textContent = reviewedInvite?.[1] ?? "";
    inviteAddress.value = reviewedInvite?.[0] ?? "";
    el("share-open-invite").hidden = "__TAURI_INTERNALS__" in window;
    reviewedRevision = data.revision;
    shareResult.textContent = "";
    outgoing.value = data.text ?? "";
    incoming.value = "";
    address.value = data.link?.[1] ?? "";
    el("share-link").hidden = !data.link;
    el("share-copy-area").hidden = !data.text;
    if (data.link) {
        el("share-origin").textContent = new URL(address.value).origin;
        el("share-open").hidden = "__TAURI_INTERNALS__" in window;
    }
    shareDialog.showModal();
};
shareDialog.onclose = () => {
    if (shareDialog.open)
        return;
    preview = null;
    inviteAddress.value = "";
    el("share-game").textContent = "";
    outgoing.value = incoming.value = address.value = "";
    el("share-origin").textContent = "";
    if (current)
        renderSharing(current);
};
el("share-close").onclick = () => shareDialog.close();
async function copyPreview(text, field) {
    const snapshot = preview;
    try {
        await navigator.clipboard.writeText(text);
        if (preview === snapshot)
            shareResult.textContent = "Copied to your clipboard.";
    }
    catch {
        if (preview !== snapshot)
            return;
        field.select();
        shareResult.textContent = "Use Copy on the selected text.";
    }
}
el("share-copy").onclick = () => {
    if (preview?.text)
        void copyPreview(preview.text, outgoing);
};
el("share-copy-link").onclick = () => {
    if (preview?.link)
        void copyPreview(preview.link[1], address);
};
function dismissLink() {
    const id = preview?.link?.[0];
    if (!id)
        return;
    shareDialog.close();
    post({ type: "dismisslink", id }).catch(() => notice("Could not dismiss link."));
}
el("share-dismiss").onclick = dismissLink;
el("share-copy-invite").onclick = () => {
    if (reviewedInvite && shareDialog.open)
        void copyPreview(reviewedInvite[0], inviteAddress);
};
el("share-open").onclick = () => openReviewed(preview?.link?.[1]);
el("share-open-invite").onclick = () => openReviewed(reviewedInvite?.[0]);
function openReviewed(target) {
    if (!target || !shareDialog.open || "__TAURI_INTERNALS__" in window)
        return;
    const url = new URL(target);
    if (!["http:", "https:"].includes(url.protocol) || url.username || url.password)
        return;
    window.open(url.href, "_blank", "noopener,noreferrer");
    shareResult.textContent = "If no tab opened, copy the address into your browser.";
}
function shareText(text) {
    if (!preview || !shareDialog.open)
        return;
    if (new TextEncoder().encode(text).length > 8192 || text.includes("\0")) {
        shareResult.textContent = "Use up to 8,192 UTF-8 bytes without NUL.";
        return;
    }
    const revision = preview.revision;
    shareDialog.close();
    post({ type: "sharetext", revision, text }).catch(() => notice("Could not share clipboard text."));
}
el("share-import").onclick = () => shareText(incoming.value);
el("share-clear").onclick = () => shareText("");
const gameDialog = el("game-link");
let offeredGame = 0;
function answerGame(accept) {
    if (!gameDialog.open)
        return;
    gameDialog.close();
    post({ type: "gamelink", id: offeredGame, accept }).catch(() => {
        notice("Could not confirm the server choice.");
    });
}
el("decline-game").onclick = () => answerGame(false);
el("accept-game").onclick = () => answerGame(true);
gameDialog.oncancel = (event) => {
    event.preventDefault();
    answerGame(false);
};
function offerGame(s) {
    if (!s.connected || s.secret || !s.gameLink) {
        gameDialog.close();
        return;
    }
    const [id, target] = s.gameLink;
    if (id === offeredGame)
        return;
    offeredGame = id;
    const host = target.host.includes(":") ? "[" + target.host + "]" : target.host;
    el("game-destination").textContent = host + ":" + target.port;
    el("game-security").textContent = target.tls ? "TLS with certificate verification" :
        "Unencrypted Telnet. Do not send passwords.";
    if (!gameDialog.open)
        gameDialog.showModal();
    el("decline-game").focus();
}
// Give the whole window to the game output for a while.
const workspace = el("workspace");
const focusLog = el("focus-log");
function focusConsole(on) {
    workspace.classList.toggle("console-only", on);
    focusLog.setAttribute("aria-pressed", String(on));
    el("menu-console").setAttribute("aria-pressed", String(on));
    focusLog.title = on ? "Restore package panels" : "Temporarily hide package panels and expand game output";
    // Keep layout updates flowing to scripts and preserve dock and overlay state.
    el("widgets").inert = on;
    el("panels").inert = on;
    drawMap();
}
focusLog.onclick = () => {
    if (!current)
        return;
    const held = document.activeElement === focusLog;
    focusConsole(!workspace.classList.contains("console-only"));
    // With the toolbar on, the button goes once the panels are back.
    if (held && !focusLog.checkVisibility())
        field.focus({ preventScroll: true });
    Widgets.positionField(field, current.widgets);
    if (!paused && findPanel.hidden)
        logView.scrollTop = logView.scrollHeight;
    resize();
};
// Spread one new state over the page.
function update(s) {
    // A disconnected snapshot has no active transport. Compare live sessions.
    const server = JSON.stringify([s.host, s.port, s.transport]);
    if (s.profileGeneration !== current?.profileGeneration || historyServer !== server)
        MultiCommand.update(false);
    findDock.hidden = findOpen.disabled = s.secret;
    if (s.secret || s.connected !== current?.connected || (s.connected && historyServer !== server) || s.scrollRevision !== current?.scrollRevision)
        closeFind(false);
    if (s.connected && historyServer !== server) {
        Recall.close();
        historyServer = server;
        commands = [];
        walk.index = 0;
        field.value = "";
        historyInitialized = false;
    }
    renderSharing(s);
    offerGame(s);
    PackageOffer.update(s.packageOffer);
    Files.update(s.texts, s.files);
    MapOffer.update(s.mapOffer, s.mapDownload);
    DiscordNote.update(s.discordNote);
    SafeStart.update(!!s.safeStart);
    renderAttention(s);
    Speak.update(s);
    if (!historyInitialized && s.connected && !s.secret) {
        historyInitialized = true;
        if (s.savedCommands)
            commands = s.savedCommands.slice(-100);
        walk.index = commands.length;
    }
    const currentBeforePoll = current;
    const reconnectOnly = !!s.startupIdle?.canDial && !s.connected && !s.secret && !s.replay;
    // Preserve a partly typed /reconnect as fresh disconnected frames arrive.
    const enteringIdle = reconnectOnly && !current?.startupIdle?.canDial;
    const focus = enteringIdle || (!connected && (!reconnectOnly || field.disabled)) || s.secret !== current?.secret;
    if (s.scrollRevision !== current?.scrollRevision)
        paused = false;
    if (s.secret)
        turning = undefined;
    if (s.secret || !s.connected || s.automationPaused || s.profileGeneration !== current?.profileGeneration)
        pendingShortcut = undefined;
    if (paused || !findPanel.hidden)
        pageControls(s);
    el("latest").hidden = !findPanel.hidden || (!paused && !s.pinned);
    logView.style.setProperty("scrollbar-width", s.scrollBar ? "auto" : "none");
    commandRows(s.display?.interface, s.secret, !!s.widgets.geometry);
    DisplayOptions.update(s);
    updateMenuState(s);
    if (s.secret || s.replay || s.profileGeneration !== current?.profileGeneration)
        invalidateInspection();
    if (searchReview.open && (s.secret || s.replay || !s.connected || s.profileGeneration !== current?.profileGeneration ||
        s.display?.interface.webSearch !== current?.display?.interface.webSearch))
        searchReview.close();
    current = s;
    Highlights.update(s);
    Widgets.setAppStyle(s.widgets.appStyle, s.widgets.profileStyle, s.widgets.mainFont);
    void reportFocus();
    SpeechOutput.update(s.connected ? s.speech : undefined, post);
    if (focus) {
        // A 304 after a missed poll can reuse the same connected snapshot.
        // Only a real transport or input-mode transition invalidates a draft.
        if (enteringIdle || !currentBeforePoll?.connected || s.secret || currentBeforePoll.secret) {
            field.value = "";
            walk.index = commands.length;
        }
        if (field !== passwordCommand)
            singleCommand.type = s.secret ? "password" : "text";
        field.autocomplete = s.secret ? "new-password" : "off";
    }
    const historyLabel = MenuLanguage.text(s.secret || s.startupIdle ? "History off" : "History");
    if (el("history").textContent !== historyLabel)
        menuText(el("history"), historyLabel);
    setStatus(s.connected, s.connected ? "Connected" : s.startupIdle && !s.retry ? "Disconnected" : "Reconnecting", false, reconnectOnly);
    Files.hiding(s.connected && s.secret);
    // Somebody writing in Files or in a note goes on there.
    const writing = !!document.activeElement?.closest(".sheet-window");
    if (!gameDialog.open && focus && !writing && !RetryBar.focused() && !StuckBar.focused() && !field.disabled && !matchMedia("(pointer:coarse)").matches)
        field.focus();
    say(el("profile"), s.profile);
    // A long address breaks before the port, never inside it.
    if (el("host").textContent !== s.host + ":" + s.port)
        el("host").replaceChildren(s.host, document.createElement("wbr"), ":" + s.port);
    say(el("transport"), s.transport === "Telnet" ? "Unencrypted Telnet" : s.transport);
    el("transport").classList.toggle("plain", s.transport === "Telnet");
    recordingControls(s);
    if (s.replay)
        updateReplay(s.replay);
    say(el("gmcp"), s.gmcp ? "GMCP on" : "GMCP off");
    say(el("packages"), s.packages + " package" + (s.packages === 1 ? "" : "s"));
    // Give an embedded mapper the full width until the user chooses a layout.
    if (s.widgets.mapBox && !sidebarChosen && !el("side").hidden)
        sidebar(false);
    const [top, , bottom] = s.widgets.borders;
    // Use requested margins rather than the resulting row count so compact
    // controls cannot immediately switch themselves off after freeing space.
    document.body.classList.toggle("compact-game", top + bottom >= 380);
    focusLog.hidden = !(s.widgets.items.length || s.widgets.mapBox || s.widgets.borders.some(n => n > 0));
    el("menu-console").hidden = focusLog.hidden;
    el("menu-find").disabled = findOpen.disabled;
    if (focusLog.hidden && workspace.classList.contains("console-only"))
        focusConsole(false);
    Widgets.recallSelection(s.display?.interface.selectHistory === true);
    takeSize(s.windowSize);
    Widgets.render(s.widgets);
    recallOwnWindows(s);
    updateWindowList(s);
    MediaOutput.update(s.connected ? s.media ?? [] : [], auth, post, s.display?.interface.muteApi, s.display?.interface.muteGame);
    Widgets.mainField(field, s.widgets);
    if (reconnectOnly)
        field.placeholder = "/reconnect";
    fitCommand();
    if (menuOwner && !menuOwner.isConnected)
        closeLinkMenu();
    applyConsoleColors(s.display?.interface);
    drawMap();
    showOwnMap(s.builtInMap !== false); // After drawing, which docks new views.
    renderLog(s.lines);
    vitals(s.vitals);
    resize();
}
// The preferences form allows one pending save. Reuse the serial poll loop
// so a separate refresh cannot race its ETag or overwrite newer game data.
let displayWaiter;
// Ends a request that the client may hold for seconds.
let endRest;
let answered = false;
function nextDisplayPoll() {
    if (finished)
        return Promise.resolve(false);
    return new Promise(resolve => { displayWaiter = resolve; endRest?.(); });
}
async function poll() {
    if (finished)
        return;
    const notifyDisplay = displayWaiter;
    displayWaiter = undefined;
    const themeSaves = Preferences.themeSaves();
    let pause = 0;
    // The client answers when there is something new, or after a moment. That is
    // seconds for a page with nothing to wait for, so that it rests.
    const rest = answered && !scriptsBusy && !notifyDisplay && { "X-Rest": Preferences.shared() || "" };
    const request = new AbortController(), limit = window.setTimeout(() => request.abort(), 6000);
    let woken = false;
    if (rest)
        endRest = () => { woken = true; request.abort(); };
    try {
        const response = await fetch("/state", {
            headers: { ...auth, "If-None-Match": etag || '"none"', ...rest },
            signal: request.signal,
        });
        endRest = undefined;
        answered = true;
        // The game ended while the client held the request.
        if (finished)
            return notifyDisplay?.(false);
        const began = performance.now();
        if (response.ok || response.status === 304) {
            showBusy(response.headers.get("X-Scripts-Busy"));
            Preferences.follow(response.headers.get("X-Theme"), themeSaves);
        }
        if (response.status === 304) {
            void reportFocus();
            if (current && !connected && current.connected)
                update(current);
        }
        else {
            if (!response.ok)
                throw Error("Console unavailable");
            const next = await response.json();
            // A fresh Lua VM can reuse widget IDs, media handles and revisions.
            if (next.lines && current && next.profileGeneration !== current.profileGeneration) {
                finished = true;
                history.replaceState({ packages: el("package-manager").open }, "", location.pathname + "#" + token);
                location.reload();
                return;
            }
            if (next.lines && !finished)
                update(next);
            etag = response.headers.get("ETag") || "";
        }
        notifyDisplay?.(true);
        // Leave a slow page as much time for the player as it takes to draw. The
        // client's own pauses, up to 80 ms in a stream, are enough for a quick one.
        const took = performance.now() - began;
        pause = took > 40 ? Math.min(130, took) : 0;
    }
    catch {
        if (!woken) {
            answered = false;
            pause = 900;
            notifyDisplay?.(false);
            if (current?.startupIdle)
                etag = ""; // Restore idle permissions from a fresh state after an outage.
            if (!finished)
                setStatus(false, "Offline", true);
        }
    }
    finally {
        window.clearTimeout(limit);
        endRest = undefined;
    }
    if (!finished)
        OwnWindow.later(poll, pause);
}
// Mirror mud_client::auth::credential_command for local recall.
function credentialCommand(text) {
    return /(?:^|[;\r\n])\s*[@/]*(?:connect|con|login|auth|authenticate|password|passwd|passphrase|token|pin|otp|totp|newpassword|changepassword)\s+\S/i.test(text);
}
async function send(text, secret, entry = false) {
    try {
        const server = historyServer;
        await post({ type: "send", text, secret, entry });
        if (historyServer !== server)
            return;
        notice("");
        if (!secret && !current?.secret && !credentialCommand(text) && text && commands.at(-1) !== text) {
            commands.push(text);
            if (commands.length > 100)
                commands.shift();
        }
        walk.index = commands.length;
        return true;
    }
    catch {
        notice("Delivery unconfirmed. Check the connection before retrying.");
        return false;
    }
}
// Keep multiline drafts separate from the single-line password and Lua editor.
// Each command uses the ordinary /input path, including its server-side echo guard.
var MultiCommand;
(function (MultiCommand) {
    const open = el("multi-open");
    const dialog = el("multi");
    const editor = el("multi-text");
    const submit = el("multi-send");
    const status = el("multi-status");
    const cancel = el("multi-cancel");
    let revision = 0;
    function lines() {
        return editor.value.split("\n").filter(line => line.trim().length);
    }
    function validate() {
        const count = lines().length;
        const invalid = count > 100 || new TextEncoder().encode(editor.value).length > 8192 || editor.value.includes("\0");
        status.textContent = invalid ? "Use up to 100 commands and 8192 bytes, without null characters." :
            count + (count === 1 ? " command" : " commands");
        submit.disabled = invalid || !count || editor.readOnly;
    }
    function close() {
        revision++;
        editor.value = "";
        editor.readOnly = false;
        status.textContent = "";
        dialog.close();
    }
    function update(enabled) {
        open.disabled = !enabled;
        if (dialog.open && !enabled)
            close();
    }
    MultiCommand.update = update;
    function show(insert) {
        if (open.disabled || dialog.open)
            return;
        editor.value = field.value;
        editor.setSelectionRange(field.selectionStart ?? 0, field.selectionEnd ?? 0);
        if (insert !== undefined)
            editor.setRangeText(insert.replace(/\r\n?/g, "\n"), editor.selectionStart, editor.selectionEnd, "end");
        cancel.textContent = "Cancel";
        validate();
        dialog.showModal();
        editor.focus();
    }
    MultiCommand.show = show;
    open.onclick = () => show();
    editor.oninput = validate;
    editor.onkeydown = event => {
        if (event.key === "Enter" && (event.ctrlKey || event.metaKey) && !event.isComposing) {
            event.preventDefault();
            if (!event.repeat)
                submit.click();
        }
    };
    field.onpaste = event => {
        if (open.disabled)
            return;
        const text = event.clipboardData?.getData("text/plain");
        if (text && /[\r\n]/.test(text)) {
            event.preventDefault();
            show(text);
        }
    };
    cancel.onclick = close;
    dialog.oncancel = event => { event.preventDefault(); close(); };
    submit.onclick = async () => {
        if (open.disabled || submit.disabled || !dialog.open)
            return;
        const batch = lines();
        const id = ++revision;
        cancel.textContent = "Stop";
        editor.readOnly = submit.disabled = true;
        field.value = "";
        fitCommand();
        for (const [i, text] of batch.entries()) {
            status.textContent = "Sending " + (i + 1) + " of " + batch.length;
            const ok = await send(text, false, true);
            if (id !== revision)
                return;
            if (!ok) {
                status.textContent = "Stopped at line " + (i + 1) + ". Delivery unconfirmed. Copy any unsent commands before closing.";
                cancel.textContent = "Close";
                return;
            }
        }
        close();
        field.focus();
    };
})(MultiCommand || (MultiCommand = {}));
// Reconnect, and send what is in the command field.
function reconnect() {
    field.value = "";
    fitCommand();
    notice("");
    void post({ type: "startupreconnect" }).catch(() => notice("Delivery unconfirmed. Check the connection before retrying."));
}
el("reconnect").onclick = reconnect;
const refreshEmoji = EmojiPicker.start(el("emoji-open"), el("emoji-panel"), {
    text: MenuLanguage.text,
    insert(text) {
        if (field.disabled)
            return;
        field.focus();
        if (!text || current?.secret)
            return;
        const start = field.selectionStart ?? field.value.length, end = field.selectionEnd ?? start;
        if (new TextEncoder().encode(field.value.slice(0, start) + text + field.value.slice(end)).length > 8192) {
            notice("Insert would exceed the command length limit.");
            return;
        }
        field.setRangeText(text, start, end, "end");
        walk.index = commands.length;
        field.dispatchEvent(new Event("input", { bubbles: true }));
    },
});
el("entry").onsubmit = (event) => {
    draftEpoch++;
    maskPassword();
    event.preventDefault();
    if (!current || finished || field.disabled)
        return;
    const text = field.value;
    if (!connected) {
        if (!current.startupIdle?.canDial || current.secret || current.replay)
            return;
        if (text !== "/reconnect") {
            const key = menuKeys.has(el("reconnect").dataset.shortcut ?? "") && el("reconnect").dataset.shortcut;
            notice(key ? `Disconnected. Type /reconnect or press ${key}.` : "Disconnected. Type /reconnect.");
            field.select();
            return;
        }
        reconnect();
        return;
    }
    if (/[\r\n]/.test(text)) {
        MultiCommand.show();
        return;
    }
    field.focus({ preventScroll: true });
    if (!current.secret && !credentialCommand(text))
        Speak.sent(text);
    // A screen reader would read a selected command once more, after every Enter.
    if (current.secret || credentialCommand(text) || current.display?.interface.autoClear || Speak.on())
        field.value = "";
    else
        field.select();
    fitCommand();
    void send(text, current.secret, true);
};
// Translate DOM logical keys to Qt::Key. Match the live snapshot locally so
// unbound text and passwords never generate shortcut requests.
const qtKeys = new Map([
    ["Escape", 0], ["Tab", 1], ["Backspace", 3], ["Enter", 4], ["Insert", 6],
    ["Delete", 7], ["Pause", 8], ["PrintScreen", 9], ["Clear", 11], ["Home", 16],
    ["End", 17], ["ArrowLeft", 18], ["ArrowUp", 19], ["ArrowRight", 20],
    ["ArrowDown", 21], ["PageUp", 22], ["PageDown", 23], ["CapsLock", 36],
    ["NumLock", 37], ["ScrollLock", 38], ["ContextMenu", 85],
]);
let pendingShortcut;
window.addEventListener("blur", () => { pendingShortcut = undefined; });
function shortcut(event) {
    if (!connected || !current || current.automationPaused || current.secret || event.isComposing || event.defaultPrevented)
        return;
    const keypad = event.location === KeyboardEvent.DOM_KEY_LOCATION_NUMPAD;
    const modifiers = (event.shiftKey ? 0x02000000 : 0) | (event.ctrlKey ? 0x04000000 : 0) |
        (event.altKey ? 0x08000000 : 0) | (event.metaKey ? 0x10000000 : 0) | (keypad ? 0x20000000 : 0);
    let special = qtKeys.get(event.key);
    if (keypad && event.key === "Enter")
        special = 5;
    if (event.shiftKey && event.key === "Tab")
        special = 2;
    if (/^F([1-9]|[12]\d|3[0-5])$/.test(event.key))
        special = 47 + Number(event.key.slice(1));
    const upper = event.key.toUpperCase();
    const code = special === undefined ? ([...upper].length === 1 ? upper.codePointAt(0) : undefined) : 0x01000000 + special;
    if (code === undefined)
        return;
    const pending = pendingShortcut && performance.now() < pendingShortcut.expires ? pendingShortcut : undefined;
    pendingShortcut = undefined;
    const binding = current.keys?.find(([, key, mask]) => key === code && mask === modifiers);
    if (!binding) {
        const actions = current.actions ?? [];
        let step = pending?.step ?? 0;
        const matches = (a) => a.enabled && a.sequence[step]?.[0] === code && a.sequence[step][1] === modifiers;
        let candidates = pending ? actions.filter(a => pending.ids.includes(a.id) && matches(a)) : [];
        if (!candidates.length) {
            step = 0;
            candidates = actions.filter(matches);
        }
        if (!candidates.length)
            return;
        event.preventDefault();
        const action = candidates.find(a => a.sequence.length === step + 1);
        if (action)
            activateAction(action.id);
        else
            pendingShortcut = { ids: candidates.map(a => a.id), step: step + 1, expires: performance.now() + 1000 };
        return true;
    }
    event.preventDefault();
    // Only the key chord goes over the bridge. Apply an explicit edit solely
    // to the unchanged draft in the console that requested it.
    const input = field, before = input.value, epoch = draftEpoch, profile = current.profileGeneration;
    const start = input.selectionStart, end = input.selectionEnd;
    submitInput({ type: "key", id: binding[0], code, modifiers }).then(async (response) => {
        if (response.status === 204)
            return;
        const text = await response.json();
        if (!connected || current?.secret || current?.profileGeneration !== profile || current?.automationPaused ||
            epoch !== draftEpoch || input !== field || input.disabled || input.readOnly || input.value !== before ||
            start === null || end === null || input.selectionStart !== start || input.selectionEnd !== end ||
            typeof text !== "string" || !text || /[\x00-\x1f\x7f-\x9f]/.test(text))
            return;
        if (new TextEncoder().encode(before.slice(0, start) + text + before.slice(end)).length > 8192) {
            notice("Insert would exceed the command length limit.");
            return;
        }
        input.setRangeText(text, start, end, "end");
        walk.index = commands.length;
        input.dispatchEvent(new Event("input", { bubbles: true }));
    }).catch(() => notice("Key action delivery unconfirmed."));
    return true;
}
/** Keys that change the command, also while the input line does not have the focus. */
const writes = (event) => event.key === "Backspace" || [...event.key].length === 1;
// In a separate window, keys that nothing there uses work as in the game.
OwnWindow.onDocument("keydown", event => {
    if (event.view === window || event.defaultPrevented ||
        OwnWindow.element(event.target)?.closest("input,textarea,select,button,a,dialog,#link-menu"))
        return;
    if (shortcut(event) || event.defaultPrevented || !connected || event.isComposing || event.ctrlKey || event.metaKey ||
        event.altKey || event.key === " " || !writes(event) || document.querySelector("dialog[open]"))
        return;
    event.preventDefault();
    OwnWindow.toMain();
    field.focus({ preventScroll: true });
    if (field.disabled || field.readOnly)
        return;
    if (event.key === "Backspace") {
        document.execCommand("delete");
        return;
    }
    field.setRangeText(event.key, field.selectionStart, field.selectionEnd, "end");
    field.dispatchEvent(new Event("input", { bubbles: true }));
});
// The Linux desktop window has no keys of its own to undo in a text field, and only one history for all the fields
// of the page. So each field has its own here.
if ("__TAURI_INTERNALS__" in window && navigator.userAgent.includes("Linux")) {
    const pasts = new Map();
    let busy = false;
    const takes = (field) => field instanceof HTMLTextAreaElement ||
        field instanceof HTMLInputElement && field.type !== "password" && field.selectionStart !== null;
    /** Before each edit: a field that the program has filled meanwhile begins anew. */
    const look = (event) => {
        if (busy)
            return;
        for (const [field, past] of pasts)
            if (!field.isConnected || !takes(field) || field.value !== past.value)
                pasts.delete(field);
        for (const field of [event.target, document.activeElement])
            if (takes(field) && !pasts.has(field))
                pasts.set(field, { value: field.value, done: [], undone: [] });
    };
    for (const name of ["focusin", "keydown", "pointerdown", "beforeinput", "paste", "drop"])
        document.addEventListener(name, look, true);
    document.addEventListener("input", event => {
        const field = event.target, past = takes(field) && pasts.get(field);
        if (busy || !past)
            return;
        const old = past.value, now = field.value, most = Math.min(old.length, now.length);
        let at = 0, end = 0;
        // What was written ends at the cursor, also among the same letters.
        const after = Math.min(most, now.length - field.selectionEnd);
        while (end < after && old[old.length - 1 - end] === now[now.length - 1 - end])
            end++;
        while (at < most - end && old[at] === now[at])
            at++;
        const edit = { at, out: old.slice(at, old.length - end), in: now.slice(at, now.length - end) }, last = past.done.at(-1);
        past.value = now;
        if (!edit.out && !edit.in)
            return;
        // A word goes in one step, and so do letters deleted in a row.
        if (last && !past.undone.length && !edit.out && !last.out && edit.in.length === 1 && at === last.at + last.in.length && !(/\s$/.test(last.in) && /\S/.test(edit.in)))
            last.in += edit.in;
        else if (last && !past.undone.length && !edit.in && !last.in && edit.out.length === 1 && at + 1 === last.at) {
            last.at = at;
            last.out = edit.out + last.out;
        }
        else
            past.done.push(edit);
        if (past.done.length > 500)
            past.done.shift();
        past.undone = [];
    }, true);
    document.addEventListener("keydown", event => {
        const key = /^[a-z]$/i.test(event.key) ? event.key.toLowerCase() : { KeyZ: "z", KeyY: "y" }[event.code], field = event.target;
        if (event.defaultPrevented || event.isComposing || !event.ctrlKey || event.altKey || event.metaKey || key !== "z" && key !== "y" ||
            !takes(field) || field.readOnly)
            return;
        event.preventDefault();
        const past = pasts.get(field), redo = key === "y" || event.shiftKey, edit = (redo ? past?.undone : past?.done)?.pop();
        if (!past || !edit)
            return;
        (redo ? past.done : past.undone).push(edit);
        const [out, now] = redo ? [edit.out, edit.in] : [edit.in, edit.out], { at } = edit;
        busy = true;
        field.setSelectionRange(at, at + out.length);
        // This also scrolls there, but takes long for a long text.
        if (now.length > 10_000 || !document.execCommand(now ? "insertText" : "delete", false, now)) {
            field.setRangeText(now, at, at + out.length, "end");
            field.dispatchEvent(new Event("input", { bubbles: true }));
        }
        busy = false;
        past.value = field.value;
    });
}
document.addEventListener("keydown", (event) => {
    const consoleTarget = event.target === document.body || event.target === logView;
    if (consoleTarget)
        shortcut(event);
    // Allow the browser to insert the first character natively, including
    // replacing a selected command. Backspace deletes in the same way. Keep control keys and dialogs independent.
    if (consoleTarget && connected && !event.defaultPrevented && !event.isComposing &&
        !event.ctrlKey && !event.metaKey && !event.altKey && writes(event) &&
        !document.querySelector("dialog[open], #menubar details[open]") && linkMenu.hidden) {
        field.focus({ preventScroll: true });
    }
    findShortcut(event);
    if (event.defaultPrevented || !event.shiftKey || event.ctrlKey || event.metaKey || event.altKey || event.isComposing ||
        (event.target !== document.body && event.target !== field && event.target !== logView))
        return;
    if (event.key !== "PageUp" && event.key !== "PageDown")
        return;
    // Keep a little of the last screen in view, so the reader finds their place.
    if (turnPage(event.key === "PageUp", (logView.clientHeight - paneHeight()) * .9))
        event.preventDefault();
});
field.onkeydown = (event) => {
    if (!connected) {
        if (event.key === "Enter" && !event.isComposing) {
            event.preventDefault();
            if (!event.repeat)
                el("entry").requestSubmit();
        }
        return;
    }
    if (shortcut(event) || Recall.shortcut(event))
        return;
    if (event.key === "Enter" && event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey && !event.isComposing) {
        event.preventDefault();
        MultiCommand.show("\n");
        return;
    }
    if (field === wrappedCommand && event.key === "Enter" && !event.isComposing) {
        event.preventDefault();
        el("entry").requestSubmit();
        return;
    }
    if (current?.display?.interface.completion !== false && Widgets.complete(event, field)) {
        fitCommand();
        return;
    }
    if (current?.secret || event.isComposing || !["ArrowUp", "ArrowDown"].includes(event.key))
        return;
    event.preventDefault();
    Widgets.walkHistory(commands, walk, field, event.key === "ArrowUp");
    fitCommand();
};
for (const [label, text] of [
    ["↖ NW", "nw"],
    ["↑ N", "n"],
    ["NE ↗", "ne"],
    ["← W", "w"],
    ["Look", "look"],
    ["E →", "e"],
    ["↙ SW", "sw"],
    ["↓ S", "s"],
    ["SE ↘", "se"],
]) {
    const btn = document.createElement("button");
    btn.textContent = label;
    btn.disabled = true;
    btn.onclick = () => {
        if (connected && !current?.secret)
            void send(text, false);
    };
    el("pad").append(btn);
}
// The sidebar, and the list of package windows.
function sidebar(show) {
    if (!show && current?.map)
        mapPoint();
    el("side").hidden = !show;
    el("toggle").setAttribute("aria-expanded", String(show));
    el("show-map").setAttribute("aria-pressed", String(show));
    drawMap();
}
let sidebarChosen = false;
// A script with a map of its own can turn Mist's off (mistBuiltInMap). Map views it
// docks in the sidebar still show, so the Map button stays while one holds it open.
let ownMap = true;
let reopenMap = false;
const scriptMapDocked = () => [...extraMaps.children].some(view => view !== perspectivePanel);
function mapControls() {
    const empty = !ownMap && !scriptMapDocked();
    if (empty && !el("side").hidden)
        sidebar(false);
    el("toggle").hidden = el("show-map").hidden = empty;
}
function showOwnMap(show) {
    if (ownMap !== show) {
        ownMap = show;
        document.body.classList.toggle("no-own-map", !show);
        if (!show)
            reopenMap = !el("side").hidden;
        else if (reopenMap)
            sidebar(true);
    }
    mapControls();
}
// Open a fresh game in a full-width console. Keep explicit user choices
// across state updates, profile resets and in-session reconnects.
sidebar(false);
function postOwnWindow(target, place, keep = false) {
    if (!current || current.replay)
        return;
    const profile = current.profileGeneration;
    const send = () => void post({ type: "ownwindow", profile, ...target, place: place ?? null, keep })
        .catch(() => notice("Window placement could not be saved."));
    if (connected)
        send();
    else
        unsentWindows.set(JSON.stringify(target), { profile, send });
}
// The last change to each window while disconnected. The client takes it once
// the game is connected again; scripts started since then have their own windows.
const unsentWindows = new Map();
function sendUnsentWindows(s) {
    for (const { profile, send } of unsentWindows.values())
        if (profile === s.profileGeneration)
            send();
    unsentWindows.clear();
}
function recallOwnWindows(s) {
    if (s.ownWindows && !s.replay)
        Widgets.recallDocks(s.ownWindows.docks ?? {}, s.profileGeneration);
    if (!s.ownWindows || !s.connected || s.secret || s.replay)
        return;
    sendUnsentWindows(s);
    const { windows, views } = s.ownWindows;
    OwnWindow.recall(new Set([...Object.keys(windows).map(name => "w:" + name), ...Object.keys(views).map(id => "v:" + id)]), [
        ...s.widgets.items.filter(({ kind, name }) => kind === "userwindow" && Object.hasOwn(windows, name)).map(({ name }) => ({
            key: "w:" + name, place: windows[name],
            guest: () => Widgets.ownWindow(name),
            park: () => postOwnWindow({ name }, undefined, true),
        })),
        ...(s.views ?? []).filter(({ id }) => Object.hasOwn(views, id)).map(({ id }) => ({
            key: "v:" + id, place: views[id],
            guest: () => viewPanels.has(id) ? viewGuest(viewPanels.get(id)) : undefined,
            park: () => postOwnWindow({ view: id }, undefined, true),
        })),
    ], () => { if (current)
        recallOwnWindows(current); });
}
OwnWindow.onChange(() => {
    drawViews();
    if (current)
        updateWindowList(current);
});
let pendingWindow;
let windowListKey = "";
function updateWindowList(s) {
    const active = s.connected && !s.secret && !s.replay;
    if (pendingWindow && (!active || pendingWindow.profile !== s.profileGeneration ||
        performance.now() > pendingWindow.until || Widgets.revealWindow(pendingWindow.name)))
        pendingWindow = undefined;
    const entries = active ? [
        ...s.widgets.items.filter(item => item.kind === "userwindow").map(({ name, title }) => ({ name, title, hidden: false })),
        ...(s.widgets.hiddenWindows ?? []).map(([name, title]) => ({ name, title, hidden: true }))
    ] : [];
    const profile = s.profileGeneration;
    const views = active ? (s.views ?? []).map(({ id }) => id) : [];
    const key = JSON.stringify([active, profile, entries, views, OwnWindow.outKeys(), OwnWindow.reopenable()]);
    if (key === windowListKey)
        return;
    windowListKey = key;
    const list = el("panel-choices");
    list.replaceChildren();
    // Moves a window out of the page, or back into it.
    const ownButton = (key, title, toggle) => {
        const button = document.createElement("button"), action = document.createElement("small");
        button.textContent = title;
        button.dataset.own = key;
        action.textContent = MenuLanguage.text(OwnWindow.isOut(key) ? "Bring back" : "Move to its own window");
        button.append(action);
        button.onclick = toggle;
        list.append(button);
    };
    const waiting = OwnWindow.reopenable();
    if (waiting) {
        const button = document.createElement("button");
        button.id = "reopen-windows";
        button.textContent = MenuLanguage.text("Reopen separate windows") + " (" + waiting + ")";
        button.onclick = OwnWindow.reopen;
        list.append(button);
    }
    if (!entries.length && !views.length) {
        const message = document.createElement("span");
        message.textContent = active ? "No dockable windows" : "Unavailable";
        if (active)
            message.title = "Use the package’s own controls for panels drawn inside the console.";
        list.append(message);
        return;
    }
    entries.sort((a, b) => (a.title || a.name).localeCompare(b.title || b.name));
    for (const { name, title, hidden } of entries) {
        const button = document.createElement("button");
        button.textContent = title || name;
        button.title = name;
        const action = document.createElement("small");
        action.textContent = hidden ? "Reopen" : "Show";
        button.append(action);
        button.onclick = () => {
            if (workspace.classList.contains("console-only"))
                focusLog.click();
            pendingWindow = undefined;
            if (Widgets.revealWindow(name))
                return;
            pendingWindow = { name, profile, until: performance.now() + 5000 };
            post({ type: "revealwindow", name, profile }).catch(() => notice("Could not reopen the window."));
        };
        list.append(button);
        if (!hidden)
            ownButton("w:" + name, title || name, () => Widgets.toggleOwn(name));
    }
    for (const id of views)
        ownButton("v:" + id, MenuLanguage.text("Map view") + " " + id, () => {
            const view = viewPanels.get(id);
            if (view)
                toggleOwnView(view);
        });
}
// The menu bar.
const menus = Array.from(document.querySelectorAll("#menubar details"));
function closeGameMenus(except) {
    for (const menu of menus)
        if (menu !== except)
            menu.open = false;
}
for (const menu of menus) {
    const summary = menu.querySelector("summary");
    summary.onclick = () => closeGameMenus(menu);
    menu.addEventListener("toggle", () => {
        if (!menu.open)
            return;
        const panel = menu.querySelector("div");
        panel.style.left = "0";
        const box = panel.getBoundingClientRect();
        const overflow = Math.min(box.left, box.right - innerWidth + 4);
        // The menu bar can be zoomed. The box is in window pixels, the styles are not.
        const scale = panel.offsetWidth / box.width;
        if (overflow > 0)
            panel.style.left = -overflow * scale + "px";
        panel.style.maxHeight = (innerHeight - box.top - 4) * scale + "px";
    });
    summary.onpointerenter = event => {
        if (event.pointerType === "mouse" && menus.some(other => other.open)) {
            closeGameMenus(menu);
            menu.open = true;
        }
    };
    menu.addEventListener("keydown", event => {
        if (event.key === "Escape" && menu.open) {
            menu.open = false;
            summary.focus();
        }
        else if (event.key === "Escape") {
            field.focus();
        }
        else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
            const step = event.key === "ArrowLeft" ? -1 : 1;
            const next = menus[(menus.indexOf(menu) + menus.length + step) % menus.length];
            next.open = menu.open;
            next.querySelector("summary").focus();
        }
        else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            closeGameMenus(menu);
            menu.open = true;
            const buttons = Array.from(menu.querySelectorAll("button:enabled:not([hidden],[data-swapped])"));
            const i = buttons.findIndex(button => button === document.activeElement);
            const step = event.key === "ArrowDown" ? 1 : i < 0 ? 0 : -1;
            buttons[i < 0 && step === 0 ? buttons.length - 1 : (i + step + buttons.length) % buttons.length]?.focus();
        }
        else
            return;
        event.stopPropagation();
        event.preventDefault();
    });
}
for (const type of ["pointerdown", "focusin"]) {
    document.addEventListener(type, event => {
        const parent = event.target instanceof Element ? event.target.closest("#menubar details") : null;
        closeGameMenus(parent ?? undefined);
    }, true);
}
el("menubar").addEventListener("click", event => {
    if (event.target instanceof Element && event.target.closest("button"))
        closeGameMenus();
});
// The name is the last thing in a menu entry. Its icon stays.
function menuText(button, text) { button.lastChild.textContent = text; }
// The toolbar. Each button stands for a menu item and follows its state.
let followToolbar = () => { };
{
    const bar = el("toolbar");
    const items = Array.from(bar.querySelectorAll("button"), button => ({ button, source: el(button.dataset.for) }));
    const move = (to) => {
        for (const { button } of items)
            button.tabIndex = button === to ? 0 : -1;
    };
    const usable = () => items.map(item => item.button).filter(button => !button.disabled && !button.hidden && !button.hasAttribute("data-swapped"));
    const follow = () => {
        for (const { button, source } of items) {
            button.disabled = source.disabled;
            button.hidden = source.hidden;
            button.toggleAttribute("data-swapped", source.hasAttribute("data-swapped"));
            const pressed = source.getAttribute("aria-pressed");
            if (pressed === null)
                button.removeAttribute("aria-pressed");
            else
                button.setAttribute("aria-pressed", pressed);
            const name = button.textContent, key = source.dataset.shortcut;
            button.setAttribute("aria-label", name);
            button.title = key ? name + " (" + key + ")" : name;
        }
        const ready = usable();
        if (ready.length && !ready.some(button => button.tabIndex === 0))
            move(ready[0]);
    };
    const watch = new MutationObserver(follow);
    for (const { button, source } of items) {
        // The menu shows the same picture.
        source.prepend(button.querySelector("svg").cloneNode(true));
        button.onclick = () => source.click();
        button.onfocus = () => move(button);
        watch.observe(source, { attributes: true, attributeFilter: ["disabled", "hidden", "data-swapped", "aria-pressed", "data-shortcut"] });
        watch.observe(button.querySelector("span"), { characterData: true, childList: true, subtree: true });
    }
    move(items[0].button);
    followToolbar = follow;
    follow();
    // A click leaves the cursor in the command line.
    bar.addEventListener("mousedown", event => event.preventDefault());
    bar.addEventListener("keydown", event => {
        const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
        const ready = usable(), at = ready.indexOf(document.activeElement);
        if (!step || at < 0)
            return;
        event.preventDefault();
        event.stopPropagation();
        ready[(at + step + ready.length) % ready.length].focus();
    });
    const fit = () => {
        bar.classList.remove("tight");
        bar.classList.toggle("tight", bar.scrollWidth > bar.clientWidth);
    };
    new ResizeObserver(fit).observe(bar);
    new MutationObserver(fit).observe(bar, { subtree: true, characterData: true, attributes: true, attributeFilter: ["hidden"] });
}
let inspectionEpoch = 0;
function invalidateInspection() {
    inspectionEpoch++;
    AutomationEditor.clearInspection?.();
}
const automationButtons = document.querySelectorAll("#menubar [data-automation]");
for (const button of automationButtons)
    button.onclick = () => openAutomation(button);
function openAutomation(button, triggerText, errorId) {
    if (!connected || !current || current.secret || current.replay || button.disabled || document.querySelector("dialog[open]"))
        return;
    // Never apply an open draft to a different profile after a session reset.
    const generation = current.profileGeneration;
    void AutomationEditor.open(current.profile, async (_name, { revision, data, draft, name, preview, recording, signal }) => {
        const inspect = _name === "inspect_automation_variable" ? name : undefined;
        const epoch = inspectionEpoch;
        if (!connected || current?.secret || current?.replay)
            throw Error("Wait until you are logged in.");
        if (current?.profileGeneration !== generation)
            throw Error("Profile changed. Reopen the editor.");
        const result = await fetch("/automation", {
            method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: JSON.stringify({ generation, revision, data, draft, inspect, preview, recording }), signal: signal ?? AbortSignal.timeout(15000),
        }).catch(() => {
            throw Error(revision ? "Save unconfirmed. Reopen the editor to check." : "Could not load automation.");
        });
        if (!result.ok)
            throw Error(await result.text() || "Automation unavailable.");
        const response = await result.json();
        if ((errorId !== undefined || triggerText !== undefined) && !revision && (!connected || current?.secret || current?.replay || current?.profileGeneration !== generation))
            throw Error("Session changed. Reopen the editor.");
        if ((inspect !== undefined || preview !== undefined || recording !== undefined) && (epoch !== inspectionEpoch || !connected || current?.secret || current?.profileGeneration !== generation))
            throw Error("Session changed. Inspect again after login.");
        return draft === undefined && inspect === undefined && preview === undefined && recording === undefined ? response : response.data;
    }, { triggerText, errorId, isSecret: () => !connected || !!current?.secret || current?.profileGeneration !== generation, category: button.dataset.automation || undefined, onClose: () => field.focus(),
        highlights: {
            importColours: Highlights.importColours, simplePattern: HighlightPaint.simplePattern,
            open(host, leave, icon) {
                if (current?.profileGeneration !== generation)
                    return false;
                Highlights.open(undefined, host, leave, icon);
                return !!host.querySelector("#highlights[open]");
            },
            cancel: Highlights.cancel,
            save: () => el("hl-save").click()
        }
    });
}
let errorsKey = "";
const errorsDialog = el("lua-errors");
const timeButton = el("toggle-time");
const foot = (id) => el(id);
const quickActions = [
    ["foot-replay", "quick-replay", "Record replay", "Stop replay recording"],
    ["foot-log", "quick-log", "Record log", "Stop logging"],
    ["foot-stop", "emergency", "Emergency stop", "Resume automation"],
];
for (const [id, menu] of quickActions) {
    foot(menu).onclick = () => foot(id).click();
    foot(id).onclick = () => {
        const s = current;
        // Scripts also run offline and during a replay.
        if (!s || foot(id).disabled || (id !== "foot-stop" && (!connected || s.replay)))
            return;
        const generation = s.profileGeneration;
        if (id === "foot-stop") {
            (s.automationPaused && !scriptsBusy ? post({ type: "pauseautomation", generation, paused: false }) : emergencyStop(generation))
                .catch(() => notice("Automation change unconfirmed."));
        }
        else if (id === "foot-replay" && s.recording) {
            void post({ type: "record", generation, revision: s.recording.revision, start: !s.recording.active })
                .catch(() => notice("Replay change unconfirmed."));
        }
        else if (id === "foot-log") {
            const t = s.transcript;
            void post({ type: "transcript", generation, revision: t.revision, start: !t.active, html: logDefaults(s).html, timestamps: logDefaults(s).timestamps })
                .catch(() => notice("Log change unconfirmed."));
        }
        field.focus();
    };
}
foot("foot-time").onclick = () => { timeButton.click(); field.focus(); };
const displayKeys = ["muteApi", "muteGame", "compactInput"];
function updateMenuState(s) {
    for (const key of displayKeys) {
        const button = foot(key);
        button.disabled = !s.display || !s.connected || s.secret || !!s.replay;
        button.setAttribute("aria-pressed", String(!!s.display?.interface[key]));
    }
    timeButton.disabled = !s.display || !s.connected || s.secret || !!s.replay;
    timeButton.setAttribute("aria-pressed", String(!!s.display?.timestamps));
    foot("foot-time").disabled = timeButton.disabled;
    foot("foot-time").setAttribute("aria-pressed", String(!!s.display?.timestamps));
    for (const [id, menu, off, on] of quickActions) {
        const active = !!(id === "foot-replay" ? s.recording?.active : id === "foot-log" ? s.transcript.active : s.automationPaused && !s.safeStart && !scriptsBusy);
        const control = foot(id);
        control.disabled = foot(menu).disabled = id === "foot-stop" ? s.secret && active || !!s.safeStart && !scriptsBusy :
            !s.connected || !!s.replay || !s.recording || (s.secret && !active);
        control.setAttribute("aria-pressed", String(active));
        const key = foot(menu).dataset.shortcut;
        control.title = MenuLanguage.text(active ? on : off) + (key && (s.display?.interface.shortcuts !== false || menu === "emergency") ? " (" + key + ")" : "");
        menuText(foot(menu), MenuLanguage.text(active ? on : off));
    }
    const [network, system, marker] = s.timing ?? [0, 0, null];
    const timing = el("latency");
    timing.textContent = (marker ? "N:" + network.toFixed(3) : "<no GA>") + " S:" + system.toFixed(3);
    timing.title = (marker ? "Last prompt marker: " + marker : "Waiting for GA or EOR") +
        ". N: time to first incoming data after a send. S: processing time for the last read, including triggers. Both in seconds.";
    if (!!current?.automationPaused !== !!s.automationPaused && !s.safeStart) {
        notice(s.automationPaused ? "Automation paused. Typed commands go straight to the game." : "Automation resumed.");
    }
    const errors = s.secret ? [] : s.luaErrors ?? [];
    menuText(el("show-errors"), MenuLanguage.text("Show errors") + (errors.length ? " (" + errors.length + ")" : ""));
    if (errorsDialog.open) {
        const list = el("error-list");
        const allowLinks = s.connected && !s.secret && !s.replay;
        const key = JSON.stringify([s.profileGeneration, errors, allowLinks && s.luaSources]);
        if (errorsKey === key)
            return;
        errorsKey = key;
        list.replaceChildren();
        if (!errors.length)
            list.textContent = "No Lua errors to show.";
        for (let i = errors.length - 1; i >= 0; i--) {
            const entry = document.createElement("span");
            entry.textContent = errors[i];
            const source = allowLinks && s.luaSources?.[i];
            if (source) {
                const [serial, category] = source;
                const button = document.createElement("button");
                button.textContent = "Open " + ({ condition: "condition", triggers: "trigger", aliases: "alias", keys: "key", scripts: "script", timers: "timer", buttons: "button" }[category] ?? "rule");
                button.type = "button";
                button.onclick = () => {
                    if (current?.profileGeneration !== s.profileGeneration || current.secret || !connected || current.replay)
                        return;
                    errorsDialog.close();
                    openAutomation(foot("script-editor"), undefined, serial);
                };
                list.append(button, "\n");
            }
            list.append(entry, "\n\n");
        }
    }
}
for (const [id, target] of [["show-errors", "lua-errors"], ["about-open", "about-dialog"], ["shortcuts-open", "shortcut-dialog"]]) {
    const panel = el(target);
    el(id).onclick = () => {
        panel.showModal();
        if (current)
            updateMenuState(current);
    };
    panel.onclose = () => {
        if (panel.open)
            return;
        if (panel === errorsDialog) {
            errorsKey = "";
            el("error-list").textContent = "";
        }
        field.focus();
    };
}
el("show-map").onclick = () => el("toggle").click();
el("mute").onclick = () => {
    const muted = el("mute").getAttribute("aria-pressed") !== "true";
    MediaOutput.mute(muted);
    el("mute").setAttribute("aria-pressed", String(muted));
};
for (const key of displayKeys)
    foot(key).onclick = () => toggleDisplay(key);
timeButton.onclick = () => toggleDisplay("timestamps");
async function toggleDisplay(key) {
    if (!current?.display || timeButton.disabled)
        return;
    const before = current.display;
    const after = key === "timestamps" ? { ...before, timestamps: !before.timestamps } :
        { ...before, interface: { ...before.interface, [key]: !before.interface[key] } };
    try {
        const result = await fetch("/display", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: JSON.stringify({ profile: current.profileGeneration, before, after, persist: false }),
            signal: AbortSignal.timeout(6000) });
        if (!result.ok)
            throw Error();
    }
    catch {
        notice("Could not change this setting. Check Preferences.");
    }
}
;
el("fullscreen").disabled = !document.fullscreenEnabled;
el("fullscreen").onclick = async () => {
    try {
        if (document.fullscreenElement)
            await document.exitFullscreen();
        else
            await document.documentElement.requestFullscreen();
    }
    catch {
        notice("Fullscreen is unavailable in this window.");
    }
};
document.addEventListener("fullscreenchange", () => el("fullscreen").setAttribute("aria-pressed", String(!!document.fullscreenElement)));
const appWindow = () => window.mistWindow;
const showAppWindow = () => {
    const now = appWindow();
    el("on-top").hidden = el("tabs-open").hidden = !now;
    el("connections-open").hidden = !now?.manager;
    el("tab-move").hidden = !now?.others;
    el("on-top").setAttribute("aria-pressed", String(!!now?.onTop));
    if (now?.pane)
        document.documentElement.dataset.pane = now.pane;
    else
        delete document.documentElement.dataset.pane;
    TabGap.tell(now?.tabs ?? 0);
};
el("on-top").onclick = () => window.open(`about:blank#mist-${appWindow()?.onTop ? "NotOnTop" : "OnTop"}`, "_blank");
for (const [id, name] of [["connections-open", "Connections"], ["tab-move", "MoveTab"]])
    el(id).onclick = () => {
        field.focus(); // Where the player types on, back in this game.
        window.open(`about:blank#mist-${name}`, "_blank");
    };
// Preferences chooses its first page once it is open. This runs after that.
el("tabs-open").onclick = () => { el("display-open").click(); queueMicrotask(() => Preferences.show("openInTab")); };
window.addEventListener("mist-window", showAppWindow);
showAppWindow();
const menuKeys = new Map();
// Capture only built-in menu actions. Script-created window choices live
// inside a nested panel and must never acquire a saved menu shortcut.
const menuBindings = Array.from(document.querySelectorAll("#menubar details > div > button[id], #menubar .menu-group > button[id]"), button => ({ button, original: button.dataset.shortcut ?? "", label: button.textContent ?? "" }));
const scrollClicks = { middle: "Middle click", ctrlMiddle: "Ctrl+Middle click", shiftMiddle: "Shift+Middle click", altMiddle: "Alt+Middle click", off: "Off" };
let scrollClick = "middle";
function bindMenuKeys(overrides, enabled, click = "middle") {
    scrollClick = click;
    menuKeys.clear();
    const list = el("shortcut-list");
    list.replaceChildren();
    for (const { button, original, label } of menuBindings) {
        const key = overrides[button.id] ?? original;
        const active = !!key && (enabled || button.id === "emergency");
        if (key)
            button.dataset.shortcut = key;
        else
            delete button.dataset.shortcut;
        if (active) {
            menuKeys.set(key, button);
            button.setAttribute("aria-keyshortcuts", key.replace("Ctrl", "Control"));
        }
        else
            button.removeAttribute("aria-keyshortcuts");
        // Keep Help concise. Preferences also lists optional unbound actions.
        if (!key && !original || button.hidden && button.id.startsWith("reader-"))
            continue;
        const name = document.createElement("dt"), shortcut = document.createElement("dd");
        name.textContent = MenuLanguage.text(label);
        shortcut.textContent = active ? key : MenuLanguage.text(key ? "Disabled" : "Unassigned");
        list.append(name, shortcut);
    }
    const name = document.createElement("dt"), button = document.createElement("dd");
    name.textContent = MenuLanguage.text("Scroll to the newest line");
    button.textContent = MenuLanguage.text(scrollClicks[click]);
    list.append(name, button);
}
bindMenuKeys({}, true);
// Scrolls what is under the pointer to its end. Text fields keep the button, which pastes on Linux, and so
// do maps, web links and script labels that ask for it.
OwnWindow.onDocument("mousedown", event => {
    if (event.button !== 1 || event.defaultPrevented || event.metaKey || scrollClick === "off")
        return;
    const held = (event.ctrlKey ? "ctrl" : "") + (event.shiftKey ? "shift" : "") + (event.altKey ? "alt" : "");
    if (held !== scrollClick.replace(/middle/i, ""))
        return;
    const target = OwnWindow.element(event.target);
    if (!target || target.closest("input,textarea,select,a[href],[contenteditable]") || target.closest(mapViews))
        return;
    for (let node = target; node; node = node.parentElement) {
        const at = node;
        if (at.onmousedown)
            return;
        if (at === logView || at === tailView) {
            closeFind(false);
            latestOutput();
        }
        else if (at.matches(".miniconsole")) {
            if (at.style.overflowY === "hidden")
                return;
            Widgets.toEnd(at);
        }
        else if (at.scrollHeight > at.clientHeight + 1 && /auto|scroll/.test(OwnWindow.home(at).getComputedStyle(at).overflowY)) {
            at.scrollTop = at.scrollHeight;
        }
        else
            continue;
        // Windows would start scrolling with the pointer.
        event.preventDefault();
        return;
    }
});
OwnWindow.onDocument("keydown", event => {
    if (event.key === "F10" && event.view === window && !event.defaultPrevented && !event.isComposing && !event.altKey &&
        !event.ctrlKey && !event.shiftKey && !event.metaKey && !document.querySelector("dialog[open]")) {
        event.preventDefault();
        if (event.repeat)
            return;
        if (menus.some(menu => menu.open)) {
            closeGameMenus();
            field.focus();
        }
        else {
            // Open first: a hidden menu bar is only shown while a menu is open.
            menus[0].open = true;
            menus[0].querySelector("summary").focus();
        }
        return;
    }
    // Give profile key bindings first refusal. Never intercept AltGr text entry.
    if (event.metaKey || event.defaultPrevented || event.isComposing || current?.secret ||
        event.getModifierState("AltGraph") || event.location === KeyboardEvent.DOM_KEY_LOCATION_NUMPAD)
        return;
    if (event.altKey ? !/^[A-Za-z0-9]$/.test(event.key) : event.ctrlKey || !/^F\d+$/.test(event.key))
        return;
    if (OwnWindow.queryAll("dialog[open]").length)
        return;
    const prefix = (event.ctrlKey ? "Ctrl+" : "") + (event.altKey ? "Alt+" : "") + (event.shiftKey ? "Shift+" : "");
    const button = menuKeys.get(prefix + event.key.toUpperCase());
    if (!button || button.disabled || button.hidden)
        return;
    if (current?.display?.interface.shortcuts === false && button.id !== "emergency")
        return;
    event.preventDefault();
    if (event.repeat)
        return;
    if (event.view !== window)
        OwnWindow.toMain();
    button.click();
});
// After a click in a dialog, Chromium gives the command line its focus back but no place to type.
document.addEventListener("close", event => {
    if (event.target.localName !== "dialog" || document.activeElement !== field)
        return;
    field.blur();
    field.focus({ preventScroll: true });
}, true);
const gameHelp = el("game-help");
el("help-open").onclick = () => gameHelp.showModal();
gameHelp.onclose = () => field.focus();
el("toggle").onclick = () => {
    sidebarChosen = true;
    sidebar(el("side").hidden);
};
el("quit").onclick = async () => {
    if (!current?.replay && !confirm("Disconnect this session?" + Files.warning()))
        return;
    try {
        await post({ type: "quit" });
        over();
    }
    catch {
        notice("Console unavailable. Check the client in your terminal.");
    }
};
for (const [id, change] of [
    ["smaller", -1],
    ["larger", 1],
]) {
    el(id).onclick = () => {
        fontSize = Math.max(11, Math.min(26, fontSize + change));
        logView.style.fontSize = fontSize + "px";
        if (!paused)
            logView.scrollTop = logView.scrollHeight;
        resize();
    };
}
new ResizeObserver(() => {
    followResize();
    splitConsole();
    resize();
}).observe(logView);
new ResizeObserver(() => {
    if (current)
        Widgets.positionField(field, current.widgets);
    if (current?.display?.interface.avoidMap)
        drawMap();
    resize();
}).observe(surface);
new ResizeObserver(drawMap).observe(el("chart"));
new ResizeObserver(() => { if (current?.widgets.mapBox?.fill)
    drawMap(); }).observe(embedded);
if (/^[0-9a-f]{64}$/.test(token))
    void poll();
else {
    setStatus(false, "Offline");
    notice("Open the full private console link printed by the Rust client.");
}
function renderButtons(enabled) {
    const items = current?.buttons ?? [];
    const stamp = JSON.stringify([enabled, items, Widgets.styleRevision]);
    if (stamp === buttonStamp)
        return;
    buttonStamp = stamp;
    const prior = document.activeElement?.dataset.button;
    const strips = [0, 1, 2, 3].map(i => el("buttons-" + i));
    // A menu stays open when its own script changes the buttons.
    const expanded = strips.flatMap(n => [...n.querySelectorAll("[aria-expanded=true]")])
        .filter(n => !n.closest("dialog:not([open])")).map(n => Number(n.dataset.button));
    const expand = new Map();
    let focus;
    const click = (id) => {
        if (connected && !current?.secret)
            post({ type: "button", id }).catch(() => notice("Button delivery unconfirmed."));
    };
    strips.forEach(n => n.replaceChildren());
    const bars = new Map();
    const parents = new Set(items.map(item => item.parent));
    const menuRoots = new Map();
    // The next place in each bar with more than one row or column.
    const places = new Map();
    for (const item of items) {
        if (item.parent === null) {
            const bar = document.createElement("div");
            bar.setAttribute("role", "group");
            bar.setAttribute("aria-label", item.name);
            bar.title = item.name;
            bar.className = "legacy-bar" + (item.vertical ? " vertical" : "");
            Widgets.applyApp(bar, "toolbar", item.name);
            Widgets.apply(bar, item.css);
            if (item.columns > 1) {
                bar.classList.add("grid");
                places.set(item.id, { vertical: item.vertical, columns: item.columns, next: item.offset });
            }
            bars.set(item.id, bar);
            strips[item.location]?.append(bar);
        }
        else {
            const node = document.createElement("button");
            node.dataset.button = String(item.id);
            node.textContent = item.name;
            if (item.icon) {
                const icon = document.createElement("span");
                icon.textContent = item.icon + " ";
                icon.setAttribute("aria-hidden", "true");
                node.prepend(icon);
            }
            node.disabled = !enabled;
            if (item.toggle)
                node.setAttribute("aria-pressed", String(item.checked));
            if (item.rotation)
                node.style.writingMode = "vertical-rl";
            if (item.rotation === 2)
                node.style.transform = "rotate(180deg)";
            Widgets.applyApp(node, "button", item.name);
            Widgets.apply(node, item.css);
            const container = bars.get(item.parent);
            if (!container)
                continue;
            container.append(node);
            const place = places.get(item.parent);
            if (place) {
                const line = Math.floor(place.next / place.columns) + 1, slot = place.next % place.columns + 1;
                node.style.gridRow = String(place.vertical ? line : slot);
                node.style.gridColumn = String(place.vertical ? slot : line);
                place.next++;
            }
            const menu = menuRoots.get(item.parent);
            if (item.group) {
                node.disabled ||= !parents.has(item.id) && !item.script;
                node.setAttribute("aria-expanded", "false");
                if (menu) {
                    const branch = document.createElement("div");
                    branch.hidden = true;
                    branch.className = "legacy-branch";
                    branch.setAttribute("role", "group");
                    branch.setAttribute("aria-label", item.name);
                    const toggle = () => {
                        branch.hidden = !branch.hidden;
                        node.setAttribute("aria-expanded", String(!branch.hidden));
                    };
                    expand.set(item.id, toggle);
                    node.onclick = () => {
                        toggle();
                        if (!branch.hidden && item.script)
                            click(item.id);
                        if (!branch.hidden)
                            branch.querySelector("button:enabled")?.scrollIntoView({ block: "nearest" });
                    };
                    container.append(branch);
                    bars.set(item.id, branch);
                    menuRoots.set(item.id, menu);
                }
                else {
                    // Top-layer dialogs avoid clipping inside scrollable toolbar strips.
                    const popup = document.createElement("dialog");
                    popup.className = "legacy-menu";
                    popup.setAttribute("aria-label", item.name);
                    node.setAttribute("aria-haspopup", "dialog");
                    const open = () => {
                        popup.showModal();
                        node.setAttribute("aria-expanded", "true");
                        const rect = node.getBoundingClientRect();
                        popup.style.left = Math.max(6, Math.min(rect.left, innerWidth - popup.offsetWidth - 6)) + "px";
                        // Reserve space for expanding branches even when the initial menu is short.
                        popup.style.top = Math.max(6, Math.min(rect.bottom + 4, innerHeight * 0.45 - 6)) + "px";
                    };
                    expand.set(item.id, open);
                    node.onclick = () => {
                        open();
                        if (item.script)
                            click(item.id);
                    };
                    popup.onclose = () => node.setAttribute("aria-expanded", "false");
                    popup.onclick = event => {
                        if (event.target !== popup)
                            return;
                        const rect = popup.getBoundingClientRect();
                        if (event.clientX < rect.left || event.clientX > rect.right ||
                            event.clientY < rect.top || event.clientY > rect.bottom)
                            popup.close();
                    };
                    container.append(popup);
                    bars.set(item.id, popup);
                    menuRoots.set(item.id, popup);
                }
            }
            else {
                node.onclick = () => {
                    menu?.close();
                    click(item.id);
                };
            }
            if (node.dataset.button === prior)
                focus = node;
        }
    }
    if (enabled)
        for (const id of expanded)
            expand.get(id)?.();
    focus?.focus({ preventScroll: true });
}
// A blinking text cursor makes the browser draw all the time. As in the text fields of the system,
// it stands still after a while without a key or a click.
{
    let still;
    const blink = () => {
        clearTimeout(still);
        document.documentElement.classList.remove("caret-still");
        still = window.setTimeout(() => document.documentElement.classList.add("caret-still"), 10000);
    };
    for (const kind of ["keydown", "pointerdown", "focusin", "input"])
        addEventListener(kind, blink, { capture: true, passive: true });
    blink();
}
