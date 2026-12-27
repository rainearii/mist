"use strict";
// Search built-in controls locally. Search terms never enter command history,
// Lua, or the server. Keep only stable control IDs for pins and shortcuts.
var ActionPalette;
(function (ActionPalette) {
    const button = document.getElementById("palette-open");
    const dialog = document.createElement("dialog");
    dialog.id = "palette";
    dialog.setAttribute("aria-label", "Find an action");
    dialog.innerHTML = `
    <div class="palette-search">
      <input id="palette-query" role="combobox" aria-label="Search actions, settings and help"
        aria-expanded="true" aria-autocomplete="list" aria-controls="palette-results"
        placeholder="Search   > Menu   @ Settings   ? Help   * Pins   = Calculate" autocomplete="off" spellcheck="false" maxlength="120" autofocus>
      <button id="palette-close" aria-label="Close action search">Esc</button>
    </div>
    <div id="palette-results" role="listbox" aria-label="Results"></div>
    <div class="palette-footer"><span id="palette-count" role="status"></span>
      <span id="palette-profile"></span>
      <select id="palette-key" aria-label="Shortcut for this session" title="Assign a shortcut for this session. Choose Shortcuts to review assignments."></select>
      <button id="palette-pin" aria-keyshortcuts="Control+k" title="Pin or unpin this action for the session (Ctrl+K)">Pin</button>
    </div>
    <div class="palette-footer palette-storage">
      <span id="palette-feedback" role="status"></span>
      <button id="palette-bindings" title="Review assigned shortcuts (#)">Shortcuts</button>
      <button id="palette-restore" title="Undo session changes to pins and shortcuts">Restore saved</button>
      <button id="palette-save" title="Save pins and shortcuts for this profile">Save to profile</button>
    </div>`;
    document.body.append(dialog);
    const query = dialog.querySelector("#palette-query");
    const results = dialog.querySelector("#palette-results");
    const pin = dialog.querySelector("#palette-pin");
    const count = dialog.querySelector("#palette-count");
    const pins = new Set();
    const keyChoice = dialog.querySelector("#palette-key");
    const assignments = new Map(); // physical number-row code → action ID
    const keyName = (code) => "Ctrl+Shift+" + code.slice(-1);
    const keyFor = (id) => Array.from(assignments.keys()).find(code => assignments.get(code) === id);
    let recent = [];
    let generation;
    let index = 0;
    let matches = [];
    const save = dialog.querySelector("#palette-save");
    const restore = dialog.querySelector("#palette-restore");
    const feedback = dialog.querySelector("#palette-feedback");
    let saved;
    let saving = false;
    let epoch = 0;
    function load(value) {
        saved = value;
        pins.clear();
        assignments.clear();
        for (const id of value.pins)
            pins.add(id);
        for (const [code, id] of Object.entries(value.shortcuts))
            assignments.set(code, id);
    }
    function sync(message = "") {
        const same = saved && saved.pins.length === pins.size && saved.pins.every(id => pins.has(id)) &&
            assignments.size === Object.keys(saved.shortcuts).length &&
            Object.entries(saved.shortcuts).every(([code, id]) => assignments.get(code) === id);
        save.disabled = restore.disabled = saving || !saved || !!same;
        feedback.textContent = saving ? "Saving…" : message || (!saved ? "Session only" : same ? "" : "Session changes");
    }
    restore.onclick = () => {
        if (!saved || restore.disabled)
            return;
        load(saved);
        render();
        sync("Restored profile choices");
        query.focus();
    };
    save.onclick = async () => {
        update();
        if (!dialog.open || button.disabled || save.disabled || !saved)
            return;
        const token = epoch;
        const palette = { revision: saved.revision, pins: [...pins], shortcuts: Object.fromEntries(assignments) };
        saving = true;
        sync();
        try {
            const response = await fetch("/display", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ generation, palette }), signal: AbortSignal.timeout(6000) });
            if (!response.ok)
                throw Error();
            if (epoch !== token)
                return;
            saved = { ...palette, revision: palette.revision + 1 };
            saving = false;
            sync();
            if (save.disabled)
                sync("Saved to profile");
        }
        catch {
            if (epoch !== token)
                return;
            saving = false;
            sync("Save unconfirmed. Reload the profile to check.");
        }
    };
    function update() {
        button.disabled = !connected || !current || current.secret;
        if (generation !== current?.profileGeneration || !connected) {
            epoch++;
            saved = undefined;
            saving = false;
            pins.clear();
            assignments.clear();
            recent = [];
            generation = current?.profileGeneration;
            if (dialog.open)
                close();
        }
        if (!button.disabled && !saved && current?.palette)
            load(current.palette);
        if (button.disabled && dialog.open)
            close();
    }
    ActionPalette.update = update;
    function close() {
        query.value = "";
        results.replaceChildren();
        count.textContent = "";
        matches = [];
        keyChoice.replaceChildren();
        dialog.close();
        if (!field.disabled)
            field.focus({ preventScroll: true });
    }
    // Keep the introductory guide short and make the same topics available
    // both through Getting started and directly from action search.
    const topics = document.createElement("details");
    topics.innerHTML = `
    <summary>More help topics</summary>
    <h3 data-topic="actions">Action search and pins</h3>
    <p>Press <kbd>Ctrl+K</kbd> or choose Toolbox → Find an action. Start with ? for Help, @ for settings,
      &gt; for menu commands or * for pinned results. Press <kbd>Ctrl+K</kbd> again to pin or unpin a result
      for the session. Choose Shortcut to assign Ctrl+Shift and a number from 1 to 9 for this session.
      Choose Save to profile to keep pins and shortcuts after reconnecting.
      Choose Shortcuts or type # to review assignments in key order. Try =12*4 for a quick calculation.</p>
    <h3 data-topic="mapper">Mapper and room data</h3>
    <p>Choose Toolbox → Show map to toggle the sidebar. If the map is empty, check Log → Inspect room data
      for room IDs, coordinates and exits received through GMCP or MSDP. Freeze values before moving and
      compare with live data afterwards. A game may require its own mapper package.</p>
    <h3 data-topic="triggers">Triggers and highlights</h3>
    <p>Select text on one console line and right-click. Choose Add highlight for colors, or Add trigger
      to draft a rule. Review the trigger and its action in the script editor before you save it.
      Only run Lua you trust.</p>
    <h3 data-topic="aliases">Aliases, timers and scripts</h3>
    <p>Open Toolbox → Script editor to create an alias for a typed command, a timer for a scheduled action
      or a Lua script. Save and apply activates enabled rules immediately. Check Log → Show errors for recent Lua errors.</p>
    <h3 data-topic="packages">Installing a package</h3>
    <p>Choose Toolbox → Package Manager → Install from file and select the .mpackage file.
      Review its contents and source. Installing can run Lua on your computer. Cancel if you are unsure.</p>
    <h3 data-topic="output">Reading previous output</h3>
    <p>Choose Log → Review output to read loaded lines with the arrow keys.
      Use <kbd>Ctrl+F</kbd> to search and Enter or Shift+Enter to step through matches.
      Escape closes the search, then returns you to the command line.</p>`;
    document.querySelector("#game-help form").before(topics);
    document.getElementById("game-help").addEventListener("close", () => { topics.open = false; });
    function actions() {
        const all = [];
        for (const control of document.querySelectorAll("#menubar details button[id]")) {
            if (control === button || control.hidden)
                continue;
            const pressed = control.getAttribute("aria-pressed");
            const key = control.dataset.shortcut ?? (control.id === "menu-find" ? "Ctrl+F" : control.id === "history" ? "Ctrl+R" : "");
            all.push({
                id: control.id, label: control.textContent.trim(), control,
                path: control.closest("details").querySelector("summary").textContent,
                shortcut: key, detail: [pressed === null ? "" : pressed === "true" ? "On" : "Off", key].filter(Boolean).join(" · ")
            });
        }
        const settings = el("display-open");
        for (const category of document.querySelectorAll("#pref-nav button[aria-controls]")) {
            const page = el(category.getAttribute("aria-controls"));
            const name = category.textContent.trim();
            all.push({ id: category.id, label: name, path: "Preferences", control: settings, category });
            if (category.id === "pref-connection" && current?.protocols) {
                // Protocol controls are rebuilt when Preferences opens.
                for (const [protocol, available] of Object.entries(current.protocols.current)) {
                    all.push({ id: "protocol:" + protocol, label: protocol, path: "Preferences › " + name,
                        control: settings, category, protocol, detail: available ? "Allowed" : "Off" });
                }
            }
            for (const focus of page.querySelectorAll("label input[name],label select[name],#font-search,#font-ready")) {
                const label = focus.closest("label");
                if (focus.closest("#irc-options") && !current?.irc)
                    continue;
                if (label.hidden || focus.type === "password" || focus.type === "hidden")
                    continue;
                const title = Array.from(label.childNodes).filter(n => n.nodeType === Node.TEXT_NODE).map(n => n.textContent).join(" ").trim();
                if (!title)
                    continue;
                const group = focus.closest("fieldset");
                const display = current?.display;
                const value = display && (display.map[focus.name] ??
                    display.interface[focus.name] ?? display[focus.name]);
                const detail = typeof value === "boolean" ? value ? "On" : "Off" :
                    typeof value === "number" && focus.name !== "font" ? String(value) : "";
                // Search choice labels, never the contents of editable fields.
                const choices = focus instanceof HTMLSelectElement
                    ? Array.from(focus.options).filter(o => !o.hidden && !o.disabled).map(o => o.label).join(" ")
                    : "";
                all.push({ id: "pref:" + (focus.name || focus.id), label: title, path: "Preferences › " + name,
                    control: settings, category, focus, detail,
                    keywords: [choices, group?.dataset.keywords, group?.querySelector("legend")?.textContent].join(" ") });
            }
        }
        for (const focus of document.querySelectorAll("#game-help h3[data-topic]")) {
            const words = [];
            for (let p = focus.nextElementSibling; p?.tagName === "P"; p = p.nextElementSibling)
                words.push(p.textContent);
            all.push({ id: "help:" + focus.dataset.topic, label: focus.textContent, path: "Help", keywords: words.join(" "), focus,
                control: el("help-open") });
        }
        return all;
    }
    function enabled(a) {
        return a.control.isConnected && !a.control.hidden && !a.control.disabled;
    }
    // Keep unavailable actions out of the normal search and shortcut dispatch.
    // Their saved keys and pins must still be removable from the two lists.
    function listedActions(scope) {
        const all = actions();
        if (scope === "*" || scope === "#") {
            const ids = scope === "*" ? pins : assignments.values();
            const known = new Set(all.map(a => a.id));
            for (const id of ids) {
                if (!known.has(id))
                    all.push({ id, label: id, path: "Unavailable in this session",
                        control: document.createElement("button") });
            }
        }
        return all;
    }
    function select(i) {
        results.children[index]?.setAttribute("aria-selected", "false");
        index = i;
        const item = results.children[i];
        if (item) {
            item.setAttribute("aria-selected", "true");
            item.scrollIntoView({ block: "nearest" });
            query.setAttribute("aria-activedescendant", item.id);
        }
        else
            query.removeAttribute("aria-activedescendant");
        const id = matches[i]?.id;
        keyChoice.disabled = !id;
        keyChoice.replaceChildren(new Option(id && keyFor(id) ? "Remove shortcut" : "Shortcut…", ""));
        if (id) {
            for (let n = 1; n <= 9; n++) {
                const code = "Digit" + n;
                const owner = assignments.get(code);
                const taken = !!owner && owner !== id;
                const option = new Option(keyName(code) + (taken ? " (in use)" : ""), code);
                option.disabled = taken;
                keyChoice.add(option);
            }
            keyChoice.value = keyFor(id) ?? "";
        }
        pin.disabled = !item;
        pin.textContent = item && pins.has(matches[index].id) ? "Unpin" : "Pin";
    }
    // Parse only decimal arithmetic. Keep unknown tokens so trailing input
    // and invalid characters cannot silently change the calculation.
    function calculate(source) {
        if (source.length > 120)
            return;
        const tokens = source.match(/\d+(?:\.\d*)?|\.\d+|\S/g) ?? [];
        let i = 0;
        function factor(depth) {
            if (depth > 16)
                return NaN;
            const token = tokens[i++];
            if (token === "-" || token === "+") {
                const value = factor(depth + 1);
                return token === "-" ? -value : value;
            }
            if (token === "(") {
                const value = sum(depth + 1);
                return tokens[i++] === ")" ? value : NaN;
            }
            return Number(token);
        }
        function product(depth) {
            let value = factor(depth);
            while (tokens[i] === "*" || tokens[i] === "/") {
                const op = tokens[i++];
                const rhs = factor(depth);
                value = op === "*" ? value * rhs : value / rhs;
                if (!Number.isFinite(value))
                    return NaN;
            }
            return value;
        }
        function sum(depth) {
            let value = product(depth);
            while (tokens[i] === "+" || tokens[i] === "-") {
                const op = tokens[i++];
                const rhs = product(depth);
                value = op === "+" ? value + rhs : value - rhs;
                if (!Number.isFinite(value))
                    return NaN;
            }
            return value;
        }
        const result = sum(0);
        if (i === tokens.length && Number.isFinite(result))
            return result;
    }
    function render(keep) {
        const text = query.value.trim().toLowerCase();
        if (text.startsWith("=")) {
            matches = [];
            results.replaceChildren();
            select(0);
            const value = calculate(text.slice(1));
            count.textContent = text === "=" ? "Use numbers, + - * / and parentheses" :
                value === undefined ? "Invalid calculation" : "Result: " + value;
            return;
        }
        const scope = ["?", "@", ">", "*", "#"].includes(text[0]) ? text[0] : "";
        const term = text.slice(scope.length).trim();
        const words = term.split(/\s+/);
        const ranked = [];
        for (const action of listedActions(scope)) {
            if (scope === "?" && action.path !== "Help")
                continue;
            if (scope === "@" && !action.category)
                continue;
            if (scope === ">" && (action.category || action.focus))
                continue;
            if (scope === "*" && !pins.has(action.id))
                continue;
            const code = keyFor(action.id);
            if (scope === "#" && !code)
                continue;
            if (code) {
                action.detail = [action.detail, keyName(code)].filter(Boolean).join(" · ");
                action.keywords = [action.keywords, keyName(code)].join(" ");
            }
            const title = action.label.toLowerCase();
            const haystack = [title, action.path, action.keywords, action.shortcut].join(" ").toLowerCase();
            if (!words.every(w => haystack.includes(w)))
                continue;
            const exact = title === term || action.shortcut?.toLowerCase() === term;
            const rank = !term || exact ? 0 : title.startsWith(term) ? 1 : title.includes(term) ? 2 : 3;
            const position = recent.indexOf(action.id);
            // Disconnect is first in the menus. Unless asked for, it comes last.
            const last = !term && action.id === "quit" && !pins.has(action.id);
            const score = last ? 9 : scope === "#" ? Number(code.slice(-1)) : rank * 2 + (pins.has(action.id) ? 0 : 1) + (enabled(action) ? 0 : 10);
            ranked.push({ action, score, recency: position < 0 ? recent.length : position });
        }
        matches = ranked.sort((a, b) => a.score - b.score || a.recency - b.recency).map(r => r.action);
        results.replaceChildren();
        matches.forEach((a, i) => {
            const row = document.createElement("div");
            row.id = "palette-result-" + i;
            row.setAttribute("role", "option");
            const manage = scope === "#" || (scope === "*" && !enabled(a));
            row.setAttribute("aria-disabled", String(!manage && !enabled(a)));
            const title = document.createElement("span");
            title.textContent = (pins.has(a.id) ? "★ " : "") + a.label;
            const path = document.createElement("small");
            path.textContent = a.path + (recent.includes(a.id) ? " · Recent" : "");
            const detail = document.createElement("small");
            detail.textContent = enabled(a) ? a.detail ?? "" :
                [a.detail, "Unavailable"].filter(Boolean).join(" · ");
            row.append(title, path, detail);
            row.onclick = () => manage ? select(i) : activate(a);
            results.append(row);
        });
        count.textContent = matches.length ? matches.length + " results" :
            scope === "#" && !assignments.size ? "No shortcuts yet. Select a result and choose Shortcut." :
                scope === "*" && !pins.size ? "No pins yet. Select a result and press Ctrl+K to pin it." : "No matching actions";
        const kept = matches.findIndex(a => a.id === keep);
        // Enter must never disconnect a player who has not chosen or typed it.
        select(kept >= 0 ? kept : matches.findIndex(a => term || a.id !== "quit"));
    }
    function activate(a, fromConsole = false) {
        update();
        if ((!fromConsole && !dialog.open) || button.disabled || !a || !enabled(a))
            return;
        recent = [a.id, ...recent.filter(id => id !== a.id)].slice(0, 5);
        const session = generation;
        if (!fromConsole)
            close();
        a.control.click();
        if (!a.category && !a.focus)
            return;
        // Preferences resets its starting page in a MutationObserver on open.
        queueMicrotask(() => {
            if (session !== current?.profileGeneration || current?.secret)
                return;
            if (a.protocol)
                el("protocol-options").open = true;
            const input = a.protocol && Array.from(el("protocol-rows").querySelectorAll("select"))
                .find(option => option.name === a.protocol);
            const target = input || a.focus || a.category;
            if (!target.closest("dialog[open]"))
                return;
            a.category?.click();
            if (a.focus && !a.category) {
                topics.open = topics.contains(a.focus);
                a.focus.tabIndex = -1;
            }
            target.focus({ preventScroll: true });
            target.scrollIntoView({ block: a.category ? "nearest" : "start" });
        });
    }
    function togglePin() {
        update();
        if (!dialog.open)
            return;
        const action = matches[index];
        if (!action)
            return;
        if (!pins.delete(action.id))
            pins.add(action.id);
        sync();
        render(action.id);
        query.focus();
    }
    keyChoice.onchange = () => {
        update();
        const id = matches[index]?.id;
        const code = keyChoice.value;
        if (!dialog.open || !id || (code && assignments.has(code)))
            return;
        const old = keyFor(id);
        if (old)
            assignments.delete(old);
        if (code)
            assignments.set(code, id);
        sync();
        render(id);
        query.focus();
    };
    dialog.querySelector("#palette-bindings").onclick = () => {
        query.value = "#";
        render();
        query.focus();
    };
    pin.onclick = togglePin;
    dialog.querySelector("#palette-close").onclick = close;
    dialog.oncancel = event => {
        event.preventDefault();
        if (query.value) {
            query.value = "";
            render();
            query.focus();
        }
        else
            close();
    };
    query.oninput = () => render();
    query.onkeydown = event => {
        if (event.isComposing || event.altKey || event.metaKey)
            return;
        if (event.key === "Enter") {
            event.preventDefault();
            if (!event.repeat) {
                if (query.value.trimStart().startsWith("#"))
                    keyChoice.focus();
                else
                    activate(matches[index]);
            }
        }
        else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            const step = event.key === "ArrowDown" ? 1 : -1;
            if (matches.length)
                select((index + step + matches.length) % matches.length);
        }
        else if (event.ctrlKey && !event.shiftKey && event.key.toLowerCase() === "k") {
            event.preventDefault();
            if (!event.repeat)
                togglePin();
        }
    };
    button.onclick = () => {
        update();
        if (button.disabled || document.querySelector("dialog[open]"))
            return;
        dialog.querySelector("#palette-profile").textContent = current.profile;
        sync();
        dialog.showModal();
        render();
        query.focus();
    };
    // Register after the game's own key handlers, which may consume Ctrl+K.
    document.addEventListener("DOMContentLoaded", () => {
        update();
        document.addEventListener("keydown", event => {
            if (event.defaultPrevented || event.isComposing || event.altKey || event.metaKey ||
                !event.ctrlKey || current?.display?.interface.shortcuts === false ||
                button.disabled || document.querySelector("dialog[open]"))
                return;
            if (event.shiftKey) {
                if (event.target !== field && event.target !== document.body && event.target !== logView)
                    return;
                update();
                const id = assignments.get(event.code);
                if (!id || button.disabled)
                    return;
                event.preventDefault();
                // Look up the current control so hidden and disabled actions stay inert.
                if (!event.repeat)
                    activate(actions().find(action => action.id === id), true);
                return;
            }
            if (event.key.toLowerCase() !== "k")
                return;
            if (event.target !== field && event.target instanceof Element &&
                event.target.closest("input,textarea,select,[contenteditable]"))
                return;
            event.preventDefault();
            if (!event.repeat)
                button.click();
        });
    });
})(ActionPalette || (ActionPalette = {}));
