"use strict";
// Notes for one saved game. The panel stays open during play, so it is not a <dialog>:
// an open dialog pauses menu shortcuts and other game controls.
var Notepad;
(function (Notepad) {
    const get = (id) => document.getElementById(id);
    const open = get("notepad-open");
    const panel = get("notepad");
    const head = get("notepad-head");
    const text = get("notepad-text");
    const status = get("notepad-status");
    let seen = "", saved = "", timer = 0, ready = false;
    let saving;
    async function ask(body) {
        const data = JSON.stringify(body);
        // Lets a save finish after its window closes. Browsers refuse this above 64 KiB.
        const keepalive = new Blob([data]).size < 60000;
        const result = await fetch("/notepad", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: data, keepalive, signal: AbortSignal.timeout(6000) });
        if (result.ok || result.status === 409) {
            const reply = await result.json();
            if (typeof reply === "string")
                throw Error(reply);
            return reply;
        }
        throw Error(result.status === 413 ? "Notes are limited to 1 MiB. Shorten them to save." : "Not saved yet. Your next edit tries again.");
    }
    async function write() {
        while (ready && text.value !== saved) {
            const value = text.value;
            status.textContent = "Saving…";
            try {
                seen = (await ask({ seen, text: value })).version;
                saved = value;
                status.textContent = "Saved";
            }
            catch (error) {
                status.textContent = error instanceof Error && error.name === "Error" ? error.message : "Not saved yet. Your next edit tries again.";
                return;
            }
        }
    }
    // One save at a time: each one must name the version left by the last.
    function save() {
        clearTimeout(timer);
        return saving ??= write().finally(() => { saving = undefined; });
    }
    async function show() {
        panel.hidden = false;
        open.setAttribute("aria-pressed", "true");
        // Unsaved text stays put, so a failed save can still be copied.
        if (!ready || text.value === saved) {
            ready = false;
            text.readOnly = true;
            status.textContent = "Opening…";
            try {
                const notes = await ask({});
                seen = notes.version;
                saved = text.value = notes.text ?? "";
                // The browser may normalize line endings. That alone is not an edit.
                saved = text.value;
                ready = true;
                text.readOnly = false;
                status.textContent = "Saved automatically with this game";
            }
            catch (error) {
                status.textContent = error instanceof Error && error.name === "Error" ? error.message : "Notes unavailable. Close the notepad and try again.";
            }
        }
        if (!panel.hidden)
            text.focus();
    }
    async function close() {
        await save();
        if (ready && text.value !== saved && !confirm("These notes are not saved. Close the notepad and lose the changes?"))
            return;
        if (text.value !== saved)
            text.value = saved;
        panel.hidden = true;
        open.setAttribute("aria-pressed", "false");
        if (connected)
            field.focus();
    }
    open.onclick = () => {
        open.closest("details")?.removeAttribute("open");
        void (panel.hidden ? show() : close());
    };
    get("notepad-close").onclick = () => void close();
    text.oninput = () => {
        status.textContent = "Editing…";
        clearTimeout(timer);
        timer = window.setTimeout(save, 800);
    };
    text.onblur = () => void save();
    panel.onkeydown = event => {
        if (event.key !== "Escape" || event.isComposing)
            return;
        event.preventDefault();
        event.stopPropagation();
        void close();
    };
    // Closing the window skips the pause above.
    window.addEventListener("pagehide", () => {
        if (ready && !saving && text.value !== saved)
            void ask({ seen, text: text.value }).catch(() => { });
    });
    dragBy(head, () => {
        const box = panel.getBoundingClientRect();
        return (dx, dy) => {
            panel.style.left = Math.max(0, Math.min(innerWidth - box.width, box.left + dx)) + "px";
            panel.style.top = Math.max(0, Math.min(innerHeight - head.offsetHeight, box.top + dy)) + "px";
            panel.style.right = "auto";
        };
    });
})(Notepad || (Notepad = {}));
