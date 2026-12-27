"use strict";
// Lists the dated copies of the rules and the package list, and restores one.
// The Rust side makes the list, and a name from here only selects a copy in it.
var Backups;
(function (Backups) {
    const el = (id) => document.getElementById("backups-" + id);
    const open = el("open");
    const dialog = document.getElementById("backups");
    const kind = el("kind");
    const list = el("list");
    const restore = el("restore");
    const close = el("close");
    const status = el("status");
    let generation = -1, revision = "", busy = false;
    // A reply for a closed window or the other list is dropped.
    let epoch = 0;
    const allowed = () => connected && !!current && !current.secret && !current.replay;
    const say = (text) => { status.textContent = text; };
    const actions = () => {
        restore.disabled = busy || !list.value;
        kind.disabled = list.disabled = close.disabled = busy;
    };
    async function ask(name) {
        const rules = kind.value === "rules";
        const body = rules ? { generation, backup: name === undefined ? "list" : { restore: name } } :
            name === undefined ? { action: "backups", generation } : { action: "restorelist", generation, revision, name };
        const reply = await fetch(rules ? "/automation" : "/packages", { method: "POST",
            headers: { ...auth, "Content-Type": "application/json" }, body: JSON.stringify(body),
            signal: AbortSignal.timeout(name === undefined ? 15000 : 660000) });
        if (!reply.ok) {
            const text = await reply.text();
            let message;
            try {
                message = JSON.parse(text);
            }
            catch { /* plain text */ }
            throw Error(typeof message === "string" ? message : text || "Backups are not available here.");
        }
        return await reply.json();
    }
    async function refresh(done = "") {
        const token = ++epoch;
        list.replaceChildren();
        actions();
        say(done || "Loading…");
        try {
            const reply = await ask();
            if (token !== epoch)
                return;
            const found = kind.value === "rules" ? reply.data : reply.backups;
            revision = reply.revision;
            for (const entry of found) {
                list.add(new Option(`${entry.at} · ${Math.ceil(entry.bytes / 1024)} KB`, entry.name));
            }
            say(done || (found.length ? "" : "No backups yet. M*st makes one before your first change of a day."));
        }
        catch (error) {
            if (token === epoch)
                say(error instanceof Error ? error.message : String(error));
        }
        actions();
    }
    restore.onclick = async () => {
        const chosen = list.selectedOptions[0];
        if (!chosen || busy || !allowed())
            return;
        const date = chosen.text.split(" · ")[0];
        if (!confirm(kind.value === "rules" ?
            `Replace your present scripts, triggers, aliases, timers, keys and buttons with those from ${date}? Scripts in it can run at once. Your present ones are backed up first.` :
            `Replace your present package list with the one from ${date}? The profile reloads. Your present list is backed up first.`))
            return;
        const token = ++epoch;
        busy = true;
        actions();
        say("Restoring…");
        let message, done = false;
        try {
            const reply = await ask(chosen.value);
            message = reply.warning || reply.message || `Restored the backup from ${date}.`;
            done = true;
        }
        catch (error) {
            message = error instanceof Error ? error.message : String(error);
        }
        if (token !== epoch)
            return;
        busy = false;
        actions();
        // The package list reloads this page.
        if (done && kind.value === "rules") {
            await refresh(message);
            list.focus();
        }
        else {
            say(message);
            restore.focus();
        }
    };
    list.onchange = actions;
    kind.onchange = () => void refresh();
    open.onclick = () => {
        if (open.disabled || dialog.open || !allowed())
            return;
        open.closest("details").open = false;
        generation = current.profileGeneration;
        busy = false;
        dialog.showModal();
        void refresh();
    };
    close.onclick = () => dialog.close();
    dialog.oncancel = event => { if (busy)
        event.preventDefault(); };
    dialog.onclose = () => { if (dialog.open)
        return; epoch++; busy = false; field.focus(); };
    /** `transient`: the game loop is only slow to answer, so a restore may still be running. */
    function update(transient) {
        open.disabled = !allowed();
        if (dialog.open && !transient && (open.disabled || current?.profileGeneration !== generation))
            dialog.close();
    }
    Backups.update = update;
})(Backups || (Backups = {}));
