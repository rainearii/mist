"use strict";
// Notes for one saved game, one tab each. The panel stays open during play, so it is not a <dialog>:
// an open dialog pauses menu shortcuts and other game controls.
//
// The host keeps the notes and their order. A note saves by itself. Texts that belong to the game or
// to a script are not notes: they open in the Files window.
var Notepad;
(function (Notepad) {
    const get = (id) => document.getElementById("notepad" + id);
    const open = get("-open"), panel = get(""), head = get("-head"), bar = get("-tabs");
    const note = get("-note"), status = get("-status"), message = get("-message"), file = get("-file"), guide = get("-guide");
    const buttons = Object.fromEntries(["find-open", "help", "back"]
        .map(name => [name, get("-" + name)]));
    const LIMIT = 1024 * 1024;
    const PAUSE = 3000, LONGEST = 30_000, AGAIN = 10_000;
    let notes = [], tab, deleted = null;
    /** Names this page and the order of its saves, for the host. */
    const me = Math.random().toString(36).slice(2);
    let order = 0;
    const { ask, words, tidy } = Paper;
    const dirty = (t) => t.ready && t.value !== t.saved;
    const LATER = "Not saved yet. Trying again soon.";
    /** Shows a message: a few words in the bar, a problem on a line of its own. */
    function tell(words, problem = words.length > 12) {
        status.textContent = status.title = problem ? "" : words;
        message.textContent = problem ? words : "";
    }
    function say(t, words, problem) {
        if (!t)
            return;
        t.status = [words, problem];
        if (t === tab)
            tell(words, problem);
    }
    // Notes are shown formatted, but very long ones are plain.
    const plain = (t) => !!t.long;
    const editor = new NoteEditor.Editor(note, () => edited());
    const sheet = new Paper.Sheet("notepad", {
        shown: () => !note.hidden, value: () => editor.value, from: () => editor.place[0], show: (from, to) => editor.show(from, to),
        mark(matches, now) {
            // The browser marks the matches, where it can.
            if (typeof Highlight === "undefined" || !CSS.highlights)
                return;
            const ranges = matches.map(match => editor.range(...match));
            CSS.highlights.set("note-now", new Highlight(...ranges.splice(now, 1)));
            CSS.highlights.set("note-found", new Highlight(...ranges));
        },
    }), { text, paper } = sheet;
    /** The tabs whose words the editor and the plain field have. */
    let shown, painted;
    // The words on the screen belong to the open tab.
    function grab() {
        if (tab?.ready) {
            if (plain(tab)) {
                if (painted !== tab)
                    return;
                // The browser may normalize line endings. That alone is not an edit.
                if (text.value !== tab.value)
                    tab.value = text.value;
                tab.place = sheet.place;
            }
            else if (shown === tab) {
                tab.value = editor.value;
                tab.place = [...editor.place, note.scrollTop];
            }
        }
    }
    async function write(t) {
        while (dirty(t)) {
            const value = t.sent = t.value;
            say(t, "Saving…");
            try {
                t.seen = (await ask({ do: "save", id: t.key, seen: t.seen, by: [me, ++order], text: value }, LATER)).version;
                t.saved = value;
                say(t, "Saved");
            }
            catch (error) {
                const problem = words(error, LATER);
                say(t, problem);
                // No answer came. A refusal would only come again.
                if (problem === LATER)
                    t.timer = window.setTimeout(() => save(t), AGAIN);
                return;
            }
            if (t === tab)
                grab();
        }
    }
    // One save of a note at a time: each one must name the version left by the last.
    function save(t = tab) {
        grab();
        if (!t)
            return Promise.resolve();
        clearTimeout(t.timer);
        t.since = 0;
        return t.saving ??= write(t).finally(() => { t.saving = undefined; });
    }
    /** Reads a tab from the host, but never over words that are not saved. */
    async function load(t) {
        if (dirty(t) || t.saving)
            return;
        const turn = t.loading = (t.loading ?? 0) + 1, { value, saved, seen } = t;
        say(t, "Opening…");
        try {
            const reply = await ask({ do: "read", id: t.key });
            // The player may go on writing in a tab that was open before. Then this answer is too old.
            if (t === tab)
                grab();
            if (t.loading !== turn || t.value !== value || t.saved !== saved || t.seen !== seen)
                return;
            t.saved = tidy(reply.text);
            t.seen = reply.version ?? "";
            t.value = t.saved;
            const long = !NoteEditor.fits(t.value);
            if (!t.ready || t.value !== value || t.long !== long) {
                t.long = long;
                t.past = { done: [], undone: [] };
                if (shown === t)
                    shown = undefined;
                if (painted === t)
                    painted = undefined;
            }
            t.ready = true;
            say(t, "Saved", false);
        }
        catch (error) {
            say(t, words(error, "Notes unavailable. Close the notepad and try again."));
        }
    }
    function take(list) {
        deleted = list.deleted;
        notes = list.notes.map(label => {
            const old = notes.find(t => t.key === label.id);
            return Object.assign(old ?? { saved: "", value: "", seen: "", ready: false, status: [""], timer: 0, since: 0, past: { done: [], undone: [] }, place: [0, 0, 0], key: label.id }, { name: label.name });
        });
        if (tab && !notes.includes(tab))
            tab = undefined;
    }
    /** Asks the host for a change of the list. */
    async function change(body, done) {
        try {
            const list = await ask(body);
            take(list);
            if (list.opened)
                await choose(notes.find(t => t.key === list.opened));
            else if (!tab)
                await choose(notes[0]);
            paint();
            if (done)
                say(tab, done, false);
            return true;
        }
        catch (error) {
            say(tab, words(error, "That did not work. Try again."));
            return false;
        }
    }
    async function choose(t, keyboard = false) {
        if (!t)
            return;
        grab();
        tab = t;
        paint();
        await load(t);
        if (t !== tab)
            return;
        paint();
        // The first click of a double click comes here too, when the name may already be written.
        if (keyboard && !panel.hidden && !bar.querySelector("input"))
            focusText();
    }
    function focusText() {
        (note.hidden ? text : note).focus();
    }
    /** The tabs keep their elements, so a double click, a drag and the focus outlive a change. */
    function paintTabs(chosen) {
        const focused = bar.contains(document.activeElement), old = [...bar.children];
        const buttons = notes.map(one => {
            const button = old.find(b => b.dataset.key === one.key) ?? document.createElement("button");
            button.type = "button";
            button.role = "tab";
            button.dataset.key = one.key;
            if (button.textContent !== one.name)
                button.textContent = one.name;
            button.ariaSelected = String(one === chosen);
            button.tabIndex = one === chosen ? 0 : -1;
            button.setAttribute("aria-controls", "notepad-body");
            return button;
        });
        if (buttons.length !== old.length || buttons.some((b, i) => b !== old[i]))
            bar.replaceChildren(...buttons);
        const active = buttons[notes.indexOf(chosen)];
        if (!active)
            return;
        Paper.reach(bar);
        if (focused)
            active.focus({ preventScroll: true });
    }
    /** Shows the state of the open tab. Only touches the text if it differs. */
    function paint() {
        if (!tab)
            return;
        const t = tab, finding = sheet.finding;
        if (!bar.querySelector("input"))
            paintTabs(t);
        if (t.ready && !t.long && !NoteEditor.fits(t.value))
            t.long = true;
        const rich = !plain(t), typing = document.activeElement === (rich ? text : note);
        // The words come first: a change of the focus saves what is on the screen.
        const fresh = rich ? shown !== t || editor.value !== t.value : painted !== t || text.value !== t.value;
        if (fresh && rich) {
            shown = t;
            editor.set(t.value, [t.place[0], t.place[1]], t.past);
        }
        else if (fresh) {
            painted = t;
            text.value = t.value;
        }
        paper.hidden = rich;
        note.hidden = !rich;
        text.ariaLabel = "Notes: " + t.name;
        text.readOnly = !t.ready;
        note.ariaLabel = text.ariaLabel;
        editor.readOnly = !t.ready;
        editor.pointing = finding;
        if (typing)
            focusText();
        if (fresh && rich)
            note.scrollTop = t.place[2];
        else if (fresh)
            sheet.place = t.place;
        tell(...t.status);
        buttons["find-open"].ariaPressed = String(finding);
        buttons.help.hidden = !rich;
        if (!rich)
            explain(false);
        buttons.back.hidden = deleted === null;
        buttons.back.title = `Bring back “${deleted}”`;
        sheet.decorate();
    }
    new ResizeObserver(() => Paper.reach(bar)).observe(bar);
    function find(show) {
        grab();
        const chosen = tab ? tab.value.slice(tab.place[0], tab.place[1]) : "";
        editor.pointing = show;
        sheet.find(show, chosen);
        paint();
        if (!show)
            focusText();
    }
    buttons["find-open"].onclick = () => find(!sheet.finding);
    /** Shows or hides how notes are formatted. */
    function explain(show) {
        guide.hidden = !show;
        buttons.help.ariaExpanded = String(show);
    }
    buttons.help.onclick = () => explain(guide.hidden);
    buttons.back.onclick = () => void change({ do: "restore" }, "The note is back");
    async function show(keyboard = true) {
        panel.hidden = false;
        open.setAttribute("aria-pressed", "true");
        grab();
        try {
            take(await ask({ do: "list" }));
        }
        catch (error) {
            tell(words(error, "Notes unavailable. Close the notepad and try again."), true);
            if (!tab)
                return;
        }
        await choose(tab ?? notes[0], keyboard);
    }
    async function close() {
        grab();
        await Promise.all(notes.map(t => save(t)));
        const lost = notes.filter(dirty);
        if (lost.length && !confirm("These notes are not saved. Close the notepad and lose the changes?"))
            return;
        for (const t of lost)
            t.value = t.saved;
        if (tab && lost.includes(tab))
            paint();
        if (sheet.finding)
            sheet.find(false);
        panel.hidden = true;
        open.setAttribute("aria-pressed", "false");
        if (connected)
            field.focus();
    }
    open.onclick = () => {
        open.closest("details")?.removeAttribute("open");
        void (panel.hidden ? show() : close());
    };
    get("-close").onclick = () => void close();
    function edited() {
        if (!tab)
            return;
        const t = tab;
        grab();
        say(t, "Editing…");
        // Saves when the player stops for a moment, and now and then while they go on.
        const now = Date.now();
        t.since ||= now;
        clearTimeout(t.timer);
        t.timer = window.setTimeout(() => save(t), Math.max(0, Math.min(PAUSE, t.since + LONGEST - now)));
        if (!plain(t) && !NoteEditor.fits(t.value))
            paint();
        if (sheet.finding)
            sheet.gather();
        else
            sheet.decorate();
    }
    text.oninput = edited;
    text.onblur = note.onblur = () => void save();
    // A new note gets its name first, then the keyboard goes to its text.
    function rename(t, fresh = false) {
        const button = bar.querySelector(`[data-key="${CSS.escape(t.key)}"]`);
        if (!button)
            return;
        const input = document.createElement("input");
        input.value = t.name;
        input.maxLength = 60;
        input.ariaLabel = "Name of the note";
        input.enterKeyHint = "done";
        let over = false;
        const end = async (keep) => {
            if (over)
                return;
            over = true;
            const name = input.value.trim(), inside = input === document.activeElement;
            input.remove();
            if (keep && name && name !== t.name)
                await change({ do: "rename", id: t.key, name });
            paint();
            if (inside)
                fresh ? focusText() : bar.querySelector("[aria-selected=true]")?.focus();
        };
        input.onblur = () => void end(true);
        input.onkeydown = event => {
            event.stopPropagation();
            if (event.isComposing || !["Enter", "Escape"].includes(event.key))
                return;
            event.preventDefault();
            void end(event.key === "Enter");
        };
        button.replaceWith(input);
        input.focus();
        input.select();
    }
    async function add(name, value = "") {
        if (await change({ do: "new", name, text: value }) && tab)
            rename(tab, true);
    }
    get("-new").onclick = () => {
        const names = new Set(notes.map(t => t.name));
        let n = notes.length + 1;
        while (names.has("Note " + n))
            n++;
        void add("Note " + n);
    };
    file.onchange = async () => {
        const chosen = file.files?.[0];
        file.value = "";
        if (!chosen)
            return;
        if (chosen.size > LIMIT)
            return say(tab, "Notes are limited to 1 MiB.");
        try {
            const value = new TextDecoder("utf-8", { fatal: true }).decode(await chosen.arrayBuffer());
            const name = [...chosen.name.replace(/\.(md|markdown|txt)$/i, "")].slice(0, 60).join("").trim();
            await add(name || "Note", value);
        }
        catch {
            say(tab, "This file is not plain text.");
        }
    };
    function download(t) {
        const name = t.name.replace(/[<>:"/\\|?*\u0000-\u001f]/g, "-").replace(/^\.+|[. ]+$/g, "") || "note";
        saveFile(name + ".md", new Blob([t.value], { type: "text/markdown" }));
    }
    async function menu(t, event) {
        if (t !== tab)
            await choose(t);
        const button = bar.querySelector("[aria-selected=true]");
        if (!button || t !== tab)
            return;
        const place = notes.indexOf(t);
        const move = (to) => () => void change({ do: "move", id: t.key, to }).then(() => bar.querySelector("[aria-selected=true]")?.focus());
        const choices = [["Rename…", () => rename(t)],
            ...(place > 0 ? [["Move left", move(place - 1)]] : []),
            ...(place < notes.length - 1 ? [["Move right", move(place + 1)]] : []),
            ["Save as a file (.md)…", () => download(t)],
            ["New note from a file…", () => file.click()],
            ["Delete note", () => void remove(t)]];
        openActionMenu(button, t.name, choices.map(([label]) => label), index => {
            closeLinkMenu(true);
            grab();
            choices[index][1]();
        }, event, undefined, true);
    }
    async function remove(t) {
        await save(t);
        if (dirty(t))
            return;
        if (await change({ do: "delete", id: t.key }, `“${t.name}” is deleted`))
            buttons.back.focus();
    }
    const named = (event) => {
        const key = event.target.closest("[role=tab]")?.dataset.key;
        return notes.find(t => t.key === key);
    };
    bar.onclick = event => {
        const t = named(event);
        // A click from the keyboard keeps its place, so the arrow keys go on working.
        if (t)
            void choose(t, event.detail > 0);
    };
    bar.ondblclick = event => {
        const t = named(event);
        if (t)
            rename(t);
    };
    bar.oncontextmenu = event => {
        const t = named(event);
        if (!t)
            return;
        event.preventDefault();
        event.stopPropagation();
        // The menu key has no place of its own.
        void menu(t, event.button === 2 ? event : undefined);
    };
    bar.onkeydown = event => {
        const to = Paper.step(event, notes.indexOf(tab), notes.length);
        if (to !== undefined)
            void choose(notes[to]);
    };
    // Notes change places by dragging. A short way is still a click.
    bar.onpointerdown = event => {
        const t = named(event);
        if (!t || event.button || event.pointerType === "touch")
            return;
        const from = event.clientX, button = event.target.closest("[role=tab]");
        const over = (x) => {
            const others = [...bar.querySelectorAll("[role=tab]")].filter(b => b.dataset.key !== t.key);
            return others.filter(b => { const box = b.getBoundingClientRect(); return x > box.left + box.width / 2; }).length;
        };
        const move = (e) => {
            if (Math.abs(e.clientX - from) > 5)
                button.classList.add("moving");
            button.style.translate = button.classList.contains("moving") ? `${e.clientX - from}px` : "";
        };
        const up = (e) => {
            removeEventListener("pointermove", move);
            removeEventListener("pointerup", up);
            removeEventListener("pointercancel", up);
            const moved = button.classList.contains("moving"), to = over(e.clientX);
            button.classList.remove("moving");
            button.style.translate = "";
            if (moved && e.type === "pointerup" && to !== notes.indexOf(t))
                void change({ do: "move", id: t.key, to });
        };
        addEventListener("pointermove", move);
        addEventListener("pointerup", up);
        addEventListener("pointercancel", up);
    };
    panel.onkeydown = event => {
        if (event.isComposing || event.altKey)
            return;
        const command = (event.ctrlKey || event.metaKey) && !event.shiftKey ? event.key.toLowerCase() : "";
        if (event.key === "Escape" && !sheet.finding && !guide.hidden) {
            explain(false);
            if (!note.contains(document.activeElement))
                buttons.help.focus();
        }
        else if (event.key === "Escape")
            sheet.finding ? find(false) : void close();
        else if (command === "f")
            find(true);
        else if (command === "s")
            void save();
        else if (!sheet.key(event))
            return;
        event.preventDefault();
        event.stopPropagation();
    };
    // Closing the window skips the pause before a save.
    addEventListener("pagehide", () => {
        grab();
        for (const t of notes)
            if (dirty(t) && !(t.saving && t.sent === t.value))
                void ask({ do: "save", id: t.key, seen: t.seen, by: [me, ++order], text: t.value }).catch(() => { });
    });
    Paper.float(panel, head);
})(Notepad || (Notepad = {}));
