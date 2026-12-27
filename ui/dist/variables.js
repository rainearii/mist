"use strict";
// Shows, changes and saves the variables scripts hold. The Rust side checks every request.
var Variables;
(function (Variables) {
    const PAGE = 200;
    const el = (id) => document.getElementById("variables-" + id);
    const open = el("open");
    const dialog = document.getElementById("variables");
    const search = el("search");
    const builtin = el("builtin");
    const hidden = el("hidden");
    const tree = el("tree");
    const status = el("status");
    const form = el("form");
    const heading = el("heading");
    const note = el("note");
    const label = el("name");
    const keyKind = el("key");
    const kind = el("type");
    const value = el("value");
    const truth = el("truth");
    const apply = el("apply");
    const revert = el("revert");
    const entry = el("entry");
    const remove = el("delete");
    const keep = el("save");
    const hide = el("hide");
    /** Loaded tables by path. The empty path holds the globals or the search results. */
    const tables = new Map();
    /** Opened tables and how many of their entries to show. */
    const opened = new Map();
    let shown;
    let focused = "";
    let generation = -1;
    // Replies that belong to a closed window, an older list or another selection are dropped.
    let epoch = 0, listing = 0, picking = 0;
    let busy = false;
    let timer;
    const id = (path) => JSON.stringify(path);
    const allowed = () => connected && !!current && !current.secret && !current.replay;
    const words = { string: "text", number: "number", boolean: "true or false", table: "table", nil: "empty" };
    /** Undefined means that nobody waits for the reply any more. */
    async function ask(action) {
        const token = epoch;
        if (!dialog.open || !allowed())
            return;
        let reply, body;
        try {
            reply = await fetch("/variables", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ generation, action }), signal: AbortSignal.timeout(6000) });
            body = await reply.json();
        }
        catch {
            if (token === epoch)
                throw Error("Mist did not answer. Refresh to see the current values.");
            return;
        }
        if (token !== epoch)
            return;
        if (!reply.ok)
            throw Error(typeof body === "string" ? body : "Mist refused the change.");
        return body;
    }
    const say = (text) => { status.textContent = text; };
    const failed = (error) => say(error instanceof Error ? error.message : String(error));
    async function fetchRows(path, count) {
        const result = { rows: [], total: 0, capped: false };
        do {
            const page = await ask({ list: { path, offset: result.rows.length, builtin: builtin.checked, hidden: hidden.checked } });
            if (!page)
                return;
            result.rows.push(...page.rows);
            result.total = page.total;
            result.capped = page.capped;
            if (!page.rows.length)
                break;
        } while (result.rows.length < Math.min(count, result.total));
        return result;
    }
    /** Loads the list again, with every table that is still open. */
    async function refresh() {
        const token = ++listing;
        const text = search.value.trim();
        const fresh = new Map();
        try {
            const top = text ? await ask({ search: { text, builtin: builtin.checked, hidden: hidden.checked } }) :
                await fetchRows([], opened.get("[]") ?? PAGE);
            if (!top || token !== listing)
                return;
            fresh.set("[]", top);
            const queue = text ? [] : [...top.rows];
            for (let row = queue.shift(); row; row = queue.shift()) {
                if (row.type !== "table" || !row.path || row.cycle)
                    continue;
                const count = opened.get(id(row.path));
                if (!count)
                    continue;
                let inside;
                // A script may have removed the table since its parent was listed.
                try {
                    inside = await fetchRows(row.path, count);
                }
                catch {
                    continue;
                }
                if (!inside || token !== listing)
                    return;
                fresh.set(id(row.path), inside);
                queue.push(...inside.rows);
            }
        }
        catch (error) {
            if (token === listing)
                failed(error);
            return;
        }
        tables.clear();
        for (const [path, rows] of fresh)
            tables.set(path, rows);
        render();
    }
    async function expand(row) {
        if (!row.path || row.type !== "table" || row.cycle || search.value.trim())
            return;
        opened.set(id(row.path), PAGE);
        await refresh();
    }
    function collapse(path) {
        opened.delete(id(path));
        tables.delete(id(path));
        render();
    }
    async function more(path) {
        const rows = tables.get(path)?.rows;
        const last = rows?.[rows.length - 1];
        opened.set(path, (rows?.length ?? 0) + PAGE);
        await refresh();
        const next = tables.get(path)?.rows[rows?.length ?? 0] ?? last;
        if (next?.path)
            focus(id(next.path));
    }
    const keyText = (key) => "s" in key ? key.s : "n" in key ? key.n : String(key.b);
    /** Shows text keys in quotes inside tables, so that 1 and "1" look different. */
    const keyLabel = (key, name, top) => !top && key && "s" in key ? JSON.stringify(name) : name;
    const where = (path) => path.map((key, at) => keyLabel(key, keyText(key), at === 0)).join(" › ");
    function describe(row) {
        if (row.type === "table") {
            const count = row.value + (row.more ? "+" : "");
            return row.cycle ? "contains itself" : count + (count === "1" ? " entry" : " entries");
        }
        return row.value + (row.more ? "…" : "");
    }
    function render() {
        const had = tree.contains(document.activeElement);
        const items = [];
        const flat = !!search.value.trim();
        const add = (path, level) => {
            const table = tables.get(path);
            if (!table)
                return;
            table.rows.forEach((row, at) => {
                const key = row.path ? id(row.path) : path + "#" + at;
                const inside = !!row.path && tables.has(key) && !flat && !row.cycle;
                const item = document.createElement("div");
                item.className = "vars-row";
                item.dataset.key = key;
                item.setAttribute("role", "treeitem");
                item.setAttribute("aria-level", String(level));
                item.setAttribute("aria-setsize", String(table.total));
                item.setAttribute("aria-posinset", String(at + 1));
                item.setAttribute("aria-selected", String(!!shown?.row && !!row.path && id(shown.path) === key));
                item.style.setProperty("--level", String(level));
                const twist = document.createElement("span");
                twist.className = "vars-twist";
                twist.setAttribute("aria-hidden", "true");
                if (row.type === "table" && row.path && !row.cycle && !flat) {
                    item.setAttribute("aria-expanded", String(inside));
                    twist.textContent = inside ? "▾" : "▸";
                    twist.onclick = event => {
                        event.stopPropagation();
                        focused = key;
                        if (inside)
                            collapse(row.path);
                        else
                            void expand(row);
                    };
                }
                const name = document.createElement("span");
                name.className = "vars-name";
                name.textContent = flat && row.path ? where(row.path) : keyLabel(row.path?.at(-1), row.name, level === 1);
                const type = document.createElement("span");
                type.className = "vars-type";
                type.textContent = words[row.type] ?? row.type;
                const text = document.createElement("span");
                text.className = "vars-value";
                text.textContent = describe(row);
                const flags = document.createElement("span");
                flags.className = "vars-flags";
                flags.textContent = [row.saved || row.script ? "saved" : "", row.hidden ? "hidden" : "", row.builtin ? "built-in" : ""].filter(Boolean).join(", ");
                // Spaces keep the parts apart when the row is read aloud.
                item.append(twist, name, " ", type, " ", text, " ", flags);
                item.onclick = () => { focus(key); void select(row); };
                items.push(item);
                if (inside)
                    add(key, level + 1);
            });
            const left = table.total - table.rows.length;
            if (left > 0) {
                const item = document.createElement("div");
                item.className = "vars-row vars-more";
                item.dataset.key = path + "+";
                item.dataset.more = path;
                item.setAttribute("role", "treeitem");
                item.setAttribute("aria-level", String(level));
                item.style.setProperty("--level", String(level));
                item.textContent = "Show more (" + left + " left)";
                item.onclick = () => void more(path);
                items.push(item);
            }
            if (table.capped) {
                const item = document.createElement("div");
                item.className = "vars-row vars-more";
                item.dataset.key = path + "!";
                item.setAttribute("role", "treeitem");
                item.setAttribute("aria-level", String(level));
                item.style.setProperty("--level", String(level));
                item.textContent = flat ? "More was found than is shown. Type more of the name." : "This table is too large to show all of it.";
                items.push(item);
            }
        };
        add("[]", 1);
        if (!items.length) {
            const empty = document.createElement("p");
            empty.textContent = flat ? "No variable has this name." : "No script has set a variable yet.";
            tree.replaceChildren(empty);
            return;
        }
        tree.replaceChildren(...items);
        if (!items.some(item => item.dataset.key === focused))
            focused = items[0].dataset.key;
        for (const item of items)
            item.tabIndex = item.dataset.key === focused ? 0 : -1;
        if (had)
            focus(focused);
    }
    const items = () => [...tree.querySelectorAll("[role=treeitem]")];
    function focus(key) {
        const all = items();
        const next = all.find(item => item.dataset.key === key);
        if (!next)
            return;
        focused = key;
        for (const item of all)
            item.tabIndex = item === next ? 0 : -1;
        next.focus();
    }
    function rowOf(key) {
        for (const { rows } of tables.values()) {
            const row = rows.find(row => row.path && id(row.path) === key);
            if (row)
                return row;
        }
        return;
    }
    tree.onkeydown = event => {
        if (event.ctrlKey || event.altKey || event.metaKey)
            return;
        const all = items();
        const at = all.findIndex(item => item.dataset.key === focused);
        const item = all[at];
        if (!item)
            return;
        const row = rowOf(focused);
        const level = Number(item.getAttribute("aria-level"));
        const state = item.getAttribute("aria-expanded");
        const go = (next) => { if (next)
            focus(next.dataset.key); };
        switch (event.key) {
            case "ArrowDown":
                go(all[at + 1]);
                break;
            case "ArrowUp":
                go(all[at - 1]);
                break;
            case "Home":
                go(all[0]);
                break;
            case "End":
                go(all.at(-1));
                break;
            case "ArrowRight":
                if (state === "false" && row)
                    void expand(row);
                else if (state === "true" && Number(all[at + 1]?.getAttribute("aria-level")) > level)
                    go(all[at + 1]);
                break;
            case "ArrowLeft":
                if (state === "true" && row?.path)
                    collapse(row.path);
                else
                    go(all.slice(0, at).reverse().find(other => Number(other.getAttribute("aria-level")) < level));
                break;
            case "Enter":
            case " ":
                item.click();
                break;
            case "Delete":
                if (row && shown?.row && id(shown.path) === focused && !remove.disabled)
                    remove.click();
                break;
            default: return;
        }
        event.preventDefault();
        event.stopPropagation();
    };
    const draft = () => kind.value === "boolean" ? truth.value : kind.value === "table" ? "" : value.value;
    const keyOf = () => keyKind.value === "n" ? { n: label.value.trim() } : keyKind.value === "b" ? { b: label.value.trim() === "true" } : { s: label.value };
    function changes() {
        if (!shown)
            return { name: false, value: false };
        if (!shown.row)
            return { name: !!label.value, value: !!draft() && kind.value !== "boolean" };
        if (shown.row.locked)
            return { name: false, value: false };
        const key = shown.path.at(-1);
        return {
            name: id([keyOf()]) !== id([key]),
            value: kind.value !== shown.row.type || (kind.value !== "table" && shown.text !== null && draft() !== shown.text),
        };
    }
    const dirty = () => { const change = changes(); return change.name || change.value; };
    const discard = () => !dirty() || confirm("Discard the change you have not saved?");
    /** Fits the form to the chosen type and enables what can be done now. */
    function fit() {
        const row = shown?.row;
        const locked = busy || !!row?.locked;
        const unreadable = !!row && shown.text === null && kind.value === row.type;
        label.readOnly = locked;
        keyKind.disabled = locked || !shown || shown.path.length < (row ? 2 : 1);
        kind.disabled = locked;
        value.hidden = kind.value === "boolean" || kind.value === "table";
        truth.hidden = kind.value !== "boolean";
        el("value-label").hidden = value.hidden && truth.hidden;
        value.readOnly = locked || unreadable;
        truth.disabled = locked;
        apply.textContent = row ? "Apply" : "Add";
        apply.disabled = locked || !shown || (row ? !dirty() : !label.value);
        revert.disabled = busy || !shown || (!!row && !dirty());
        const table = row?.type === "table" && !row.builtin && !row.cycle;
        entry.hidden = !table;
        entry.disabled = busy;
        remove.hidden = !row;
        remove.disabled = locked;
        const top = !!row && shown.path.length === 1 && !row.builtin;
        el("marks").hidden = !top;
        keep.disabled = busy || (!!row && !row.saved && !(row.type in words && row.type !== "nil"));
        hide.disabled = busy;
    }
    function show(next) {
        shown = next;
        form.hidden = !next;
        el("none").hidden = !!next;
        for (const option of kind.querySelectorAll("[data-other]"))
            option.remove();
        const row = next?.row;
        heading.textContent = !next ? "" : row ? where(next.path) : next.path.length ? "New entry in " + where(next.path) : "New variable";
        const key = row && next.path.at(-1);
        label.value = key ? keyText(key) : "";
        keyKind.value = key ? ("s" in key ? "s" : "n" in key ? "n" : "b") : "s";
        if (row && !["string", "number", "boolean", "table"].includes(row.type)) {
            const other = document.createElement("option");
            other.dataset.other = "";
            other.value = row.type;
            other.textContent = words[row.type] ?? row.type;
            kind.append(other);
        }
        kind.value = row?.type ?? "string";
        value.value = row ? next.text ?? row.value : "";
        truth.value = row?.type === "boolean" ? row.value : "true";
        keep.checked = !!row?.saved;
        hide.checked = !!row?.hidden;
        const first = next?.path[0];
        note.textContent = !row ? "" : [
            row.builtin ? "Mist or its script library uses this one, so it is read-only." :
                row.type === "nil" ? "This variable is saved but has no value now." :
                    row.locked ? "Functions and other program objects can only be looked at." :
                        next.text === null ? "The value is too long or has characters this box cannot hold. Only its start is shown." : "",
            row.type === "table" && !row.cycle ? "Holds " + describe(row) + "." : "",
            row.cycle ? "This table contains itself, so it is not opened again here." : "",
            row.script ? "A script saves this one with remember()." : "",
            first && "s" in first && first.s === "MistVars" ? "The scripts made with “Variables and buttons” set these to their starting values each time the profile starts." : "",
        ].filter(Boolean).join(" ");
        fit();
    }
    /** Reads one variable again. Failing that, the form closes. */
    async function read(path) {
        const token = ++picking;
        try {
            const reply = await ask({ read: { path } });
            if (!reply || token !== picking)
                return;
            show({ path, row: reply.row, text: reply.text });
        }
        catch (error) {
            if (token !== picking)
                return;
            show(undefined);
            throw error;
        }
    }
    async function select(row) {
        if (busy || !row.path || !discard())
            return;
        say("");
        try {
            await read(row.path);
        }
        catch (error) {
            failed(error);
            void refresh();
            return;
        }
        render();
    }
    /** Runs a change, then shows what is there now. */
    async function change(work) {
        if (busy || !shown)
            return;
        const token = epoch;
        const before = shown.row ? shown.path : undefined;
        const from = document.activeElement;
        let path = before, message = "";
        busy = true;
        fit();
        try {
            const done = await work();
            if (!done)
                return;
            path = done.path;
            message = done.text;
        }
        catch (error) {
            message = error instanceof Error ? error.message : String(error);
            // A refused new variable stays in the form, so that its name can be corrected.
            if (!before && token === epoch) {
                say(message);
                return;
            }
        }
        finally {
            if (token === epoch) {
                busy = false;
                fit();
            }
        }
        if (token !== epoch)
            return;
        if (path)
            focused = id(path);
        try {
            if (path)
                await read(path);
            else
                show(undefined);
        }
        catch { /* The list shows that it is gone. */ }
        await refresh();
        if (token !== epoch)
            return;
        say(message);
        // Disabling the control that had the focus drops it.
        if (from instanceof HTMLElement && dialog.contains(from) && !from.matches(":disabled") && from.offsetParent)
            from.focus();
        else
            focus(focused);
    }
    const told = (text, ...done) => done.map(reply => reply.note).find(Boolean) ?? text;
    form.onsubmit = event => {
        event.preventDefault();
        if (!shown || apply.disabled)
            return;
        const { row, path } = shown;
        const key = keyOf();
        const type = kind.value, text = draft();
        if (keyKind.value === "b" && !["true", "false"].includes(label.value.trim()))
            return say("Enter true or false as the name.");
        if (!row) {
            void change(async () => {
                const done = await ask({ add: { path, key, kind: type, value: text } });
                if (path.length && !opened.has(id(path)))
                    opened.set(id(path), PAGE);
                return done && { path: [...path, key], text: told("Added.", done) };
            });
            return;
        }
        const wanted = changes();
        if (wanted.value && row.type === "table" && row.value !== "0" &&
            !confirm("Replace this table? Its " + describe(row) + " will be lost."))
            return;
        void change(async () => {
            let at = path;
            const replies = [];
            if (wanted.name) {
                const done = await ask({ rename: { path, seen: row.seen, key } });
                if (!done)
                    return;
                replies.push(done);
                at = [...path.slice(0, -1), key];
                move(path, at);
            }
            if (wanted.value) {
                try {
                    const done = await ask({ set: { path: at, seen: row.seen, kind: type, value: text } });
                    if (!done)
                        return;
                    replies.push(done);
                }
                catch (error) {
                    if (!wanted.name)
                        throw error;
                    return { path: at, text: "Renamed, but the value stayed the same: " + (error instanceof Error ? error.message : error) };
                }
            }
            return { path: at, text: told("Changed.", ...replies) };
        });
    };
    /** Keeps a renamed table open. */
    function move(from, to) {
        for (const [key, count] of [...opened]) {
            const path = JSON.parse(key);
            if (path.length < from.length || id(path.slice(0, from.length)) !== id(from))
                continue;
            opened.delete(key);
            opened.set(id([...to, ...path.slice(from.length)]), count);
        }
    }
    remove.onclick = () => {
        const row = shown?.row;
        if (!row || row.locked || busy)
            return;
        const path = shown.path;
        if (!confirm("Delete “" + where(path) + "”" + (row.type === "table" && row.value !== "0" ? " and its " + describe(row) : "") + "?"))
            return;
        const all = items();
        const at = all.findIndex(item => item.dataset.key === id(path));
        const near = all.slice(at + 1).find(item => !item.dataset.key.startsWith(id(path).slice(0, -1))) ?? all[at - 1];
        void change(async () => {
            const done = await ask({ delete: { path, seen: row.seen } });
            if (!done)
                return;
            if (near)
                focused = near.dataset.key;
            return { text: told("Deleted.", done) };
        });
    };
    function mark(box, what, on, off) {
        box.onchange = () => {
            const row = shown?.row, wanted = box.checked;
            if (!row || busy) {
                box.checked = !wanted;
                return;
            }
            if (!discard()) {
                box.checked = !wanted;
                return;
            }
            const path = shown.path;
            void change(async () => {
                const done = await ask({ mark: { name: row.name, [what]: wanted } });
                return done && { path, text: told(wanted ? on : off, done) };
            });
        };
    }
    mark(keep, "saved", "This variable is saved with the profile and comes back at the next start.", "This variable is no longer saved.");
    mark(hide, "hidden", "Hidden. “Show hidden” lists it again.", "No longer hidden.");
    function start(path) {
        if (busy || !discard())
            return;
        say("");
        picking++;
        show({ path, text: "" });
        render();
        label.focus();
    }
    el("add").onclick = () => start([]);
    entry.onclick = () => { if (shown?.row)
        start(shown.path); };
    revert.onclick = () => {
        if (!shown)
            return;
        show(shown.row ? shown : undefined);
        if (shown)
            label.focus();
        else
            focus(focused);
    };
    label.oninput = value.oninput = truth.onchange = keyKind.onchange = fit;
    kind.onchange = () => {
        // Keep what still makes sense as the new type.
        if (shown?.row && kind.value === shown.row.type) {
            value.value = shown.text ?? shown.row.value;
        }
        else if (shown?.row && (shown.text === null || shown.row.type === "table"))
            value.value = "";
        else if (kind.value === "boolean")
            truth.value = value.value.trim() === "false" ? "false" : "true";
        fit();
    };
    async function reload() {
        say("");
        if (shown?.row && !dirty()) {
            try {
                await read(shown.path);
            }
            catch (error) {
                failed(error);
            }
        }
        await refresh();
    }
    el("refresh").onclick = () => void reload();
    builtin.onchange = hidden.onchange = () => void refresh();
    search.oninput = () => { clearTimeout(timer); timer = setTimeout(() => void refresh(), 150); };
    search.onkeydown = event => {
        if (event.key === "ArrowDown" || event.key === "Enter") {
            event.preventDefault();
            focus(focused);
        }
        else if (event.key === "Escape" && search.value) {
            event.preventDefault();
            search.value = "";
            void refresh();
        }
    };
    /** Forgets every name and value, including typed ones. */
    function clear() {
        epoch++;
        listing++;
        picking++;
        clearTimeout(timer);
        busy = false;
        tables.clear();
        opened.clear();
        focused = "";
        search.value = "";
        say("");
        show(undefined);
        tree.replaceChildren();
    }
    open.onclick = () => {
        if (open.disabled || !allowed())
            return;
        open.closest("details").open = false;
        clear();
        generation = current.profileGeneration;
        dialog.showModal();
        search.focus();
        void refresh();
    };
    dialog.oncancel = event => { if (!discard())
        event.preventDefault(); };
    el("close").onclick = () => { if (discard())
        dialog.close(); };
    dialog.onclose = () => { if (dialog.open)
        return; clear(); field.focus(); };
    function update() {
        open.disabled = !allowed();
        if (dialog.open && (open.disabled || current?.profileGeneration !== generation)) {
            clear();
            dialog.close();
        }
    }
    Variables.update = update;
})(Variables || (Variables = {}));
