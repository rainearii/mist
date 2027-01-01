"use strict";
// Notes for one saved game, and texts that packages open here, one tab each. The panel stays open
// during play, so it is not a <dialog>: an open dialog pauses menu shortcuts and other game controls.
//
// The host keeps the notes and their order. A note saves by itself. The text of a package is saved
// only when the player says so, and then its script gets it.
var Notepad;
(function (Notepad) {
    const get = (id) => document.getElementById("notepad" + id);
    const open = get("-open"), panel = get(""), head = get("-head"), bar = get("-tabs");
    const text = get("-text"), note = get("-note"), paper = get("-paper");
    const lines = get("-lines"), marks = get("-marks"), status = get("-status"), message = get("-message"), file = get("-file");
    const guide = get("-guide"), finder = get("-find"), wanted = get("-find-text"), found = get("-found");
    const buttons = Object.fromEntries(["find-open", "help", "save", "shut", "back"]
        .map(name => [name, get("-" + name)]));
    const LIMIT = 1024 * 1024;
    const PAUSE = 3000, LONGEST = 30_000;
    let notes = [], texts = [], tab, deleted = null;
    let heard = "", first = true;
    /** Names this page and the order of its saves, for the host. */
    const me = Math.random().toString(36).slice(2);
    let order = 0;
    const all = () => [...notes, ...texts];
    const dirty = (t) => t.ready && t.value !== t.saved;
    const words = (error, other) => error instanceof Error && error.name === "Error" ? error.message : other;
    const LATER = "Not saved yet. Your next edit tries again.";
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
    async function ask(body) {
        const data = JSON.stringify(body);
        // Lets a save finish after its window closes. Browsers refuse this above 64 KiB.
        const keepalive = new Blob([data]).size < 60000;
        const result = await fetch("/notepad", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: data, keepalive, signal: AbortSignal.timeout(6000) });
        if (result.ok)
            return await result.json();
        if (result.status === 409)
            throw Error(await result.json());
        throw Error(result.status === 413 ? "Notes are limited to 1 MiB. Shorten them to save." : LATER);
    }
    // Notes are shown formatted. The texts of packages and very long notes are plain.
    const plain = (t) => !!t.text || !!t.long;
    const editor = new NoteEditor.Editor(note, () => edited());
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
                tab.place = [text.selectionStart, text.selectionEnd, text.scrollTop];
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
                t.seen = (await ask({ do: "save", id: t.key, seen: t.seen, by: [me, ++order], text: value })).version;
                t.saved = value;
                say(t, "Saved");
            }
            catch (error) {
                say(t, words(error, LATER));
                return;
            }
            if (t === tab)
                grab();
        }
    }
    // One save of a note at a time: each one must name the version left by the last.
    function save(t = tab) {
        grab();
        if (!t || t.text)
            return Promise.resolve();
        clearTimeout(t.timer);
        t.since = 0;
        return t.saving ??= write(t).finally(() => { t.saving = undefined; });
    }
    async function handOver() {
        grab();
        const t = tab;
        if (!t?.text || !t.ready)
            return;
        const value = t.sent = t.value;
        say(t, "Saving…");
        try {
            const reply = await ask({ do: "saveText", text: t.text.id, content: value });
            if (reply.saved)
                t.saved = value;
            say(t, reply.message || (dirty(t) ? "Not saved" : "Saved"), dirty(t) ? undefined : false);
        }
        catch (error) {
            say(t, words(error, "Not saved. Try again."));
        }
        paint();
    }
    /** Reads a tab from the host, but never over words that are not saved. */
    async function load(t) {
        if (dirty(t) || t.saving)
            return;
        const turn = t.loading = (t.loading ?? 0) + 1, { value, saved, seen } = t;
        say(t, "Opening…");
        try {
            const reply = await ask(t.text ? { do: "readText", text: t.text.id } : { do: "read", id: t.key });
            // The player may go on writing in a tab that was open before. Then this answer is too old.
            if (t === tab)
                grab();
            if (t.loading !== turn || t.value !== value || t.saved !== saved || t.seen !== seen)
                return;
            t.saved = tidy(reply.text);
            t.seen = reply.version ?? "";
            t.value = t.draft ?? t.saved;
            t.draft = undefined;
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
            say(t, !t.text ? "Saved" : dirty(t) ? "Not saved" : by(t), false);
        }
        catch (error) {
            say(t, words(error, "Notes unavailable. Close the notepad and try again."));
        }
    }
    const tidy = (value) => value.replace(/\r\n?/g, "\n");
    const by = (t) => "Opened by " + (t.text.from || "a script");
    function take(list) {
        deleted = list.deleted;
        notes = list.notes.map(label => {
            const old = notes.find(t => t.key === label.id);
            return Object.assign(old ?? { saved: "", value: "", seen: "", ready: false, status: [""], timer: 0, since: 0, past: { done: [], undone: [] }, place: [0, 0, 0], key: label.id }, { name: label.name });
        });
        if (tab && !all().includes(tab))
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
        const buttons = all().map(one => {
            const button = old.find(b => b.dataset.key === one.key) ?? document.createElement("button");
            const unsaved = !!one.text && dirty(one), label = one.name + (unsaved ? " ●" : "");
            button.type = "button";
            button.role = "tab";
            button.dataset.key = one.key;
            if (button.textContent !== label) {
                button.textContent = one.name;
                if (unsaved) {
                    const dot = document.createElement("span");
                    dot.className = "unsaved";
                    dot.textContent = "●";
                    button.append(" ", dot);
                }
            }
            button.ariaLabel = unsaved ? one.name + ", not saved" : null;
            button.ariaSelected = String(one === chosen);
            button.tabIndex = one === chosen ? 0 : -1;
            button.setAttribute("aria-controls", "notepad-body");
            return button;
        });
        if (buttons.length !== old.length || buttons.some((b, i) => b !== old[i]))
            bar.replaceChildren(...buttons);
        const active = buttons[all().indexOf(chosen)];
        if (!active)
            return;
        reach();
        if (focused)
            active.focus({ preventScroll: true });
    }
    /** Scrolls the bar, never the page around it, to the open tab: its start, if there is no room for all of it. */
    function reach() {
        const active = bar.querySelector("[aria-selected=true]");
        if (!active)
            return;
        const end = active.offsetLeft + active.offsetWidth - bar.clientWidth;
        bar.scrollLeft = Math.min(active.offsetLeft, Math.max(bar.scrollLeft, end));
    }
    /** Shows the state of the open tab. Only touches the text if it differs. */
    function paint() {
        if (!tab)
            return;
        const t = tab, finding = !finder.hidden;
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
        lines.hidden = !t.text;
        paper.classList.toggle("code", !!t.text);
        text.wrap = t.text ? "off" : "soft";
        text.spellcheck = !t.text;
        text.ariaLabel = t.text ? t.name : "Notes: " + t.name;
        text.readOnly = !t.ready;
        note.ariaLabel = text.ariaLabel;
        editor.readOnly = !t.ready;
        editor.pointing = finding;
        if (typing)
            focusText();
        if (fresh && rich)
            note.scrollTop = t.place[2];
        else if (fresh) {
            text.setSelectionRange(t.place[0], t.place[1]);
            text.scrollTop = t.place[2];
        }
        tell(...t.status);
        for (const name of ["save", "shut"])
            buttons[name].hidden = !t.text;
        buttons["find-open"].ariaPressed = String(finding);
        buttons.help.hidden = !rich;
        if (!rich)
            explain(false);
        buttons.back.hidden = deleted === null;
        buttons.back.title = `Bring back “${deleted}”`;
        decorate();
    }
    // Line numbers, and the matches of Find: they lie behind the text, which is see-through.
    let matches = [], at = 0, counted = -1;
    function decorate() {
        if (!lines.hidden) {
            const count = text.value.split("\n").length;
            if (count !== counted)
                lines.textContent = Array.from({ length: counted = count }, (_, i) => i + 1).join("\n");
        }
        marks.replaceChildren();
        if (!note.hidden)
            return highlight();
        if (!finder.hidden) {
            // A long text can hold very many. Only those around the current one are drawn.
            let done = 0;
            const from = Math.max(0, at - 300);
            matches.slice(from, at + 300).forEach(([start, end], i) => {
                const mark = document.createElement("mark");
                if (from + i === at)
                    mark.className = "now";
                mark.textContent = text.value.slice(start, end);
                marks.append(text.value.slice(done, start), mark);
                done = end;
            });
            marks.append(text.value.slice(done) + "\n");
        }
        follow();
    }
    /** In a formatted note the browser marks the matches, where it can. */
    function highlight() {
        if (typeof Highlight === "undefined" || !CSS.highlights)
            return;
        const from = Math.max(0, at - 300), near = finder.hidden ? [] : matches.slice(from, at + 300);
        const ranges = near.map(match => editor.range(...match));
        CSS.highlights.set("note-now", new Highlight(...ranges.splice(at - from, 1)));
        CSS.highlights.set("note-found", new Highlight(...ranges));
    }
    function follow() {
        marks.style.width = text.clientWidth + "px";
        marks.style.transform = `translate(${-text.scrollLeft}px,${-text.scrollTop}px)`;
        lines.style.transform = `translateY(${-text.scrollTop}px)`;
    }
    text.addEventListener("scroll", follow, { passive: true });
    new ResizeObserver(follow).observe(text);
    // The buttons beside the tabs come and go, and the player sizes the notepad.
    new ResizeObserver(reach).observe(bar);
    /** Finds the words again, for example after an edit, and leaves the cursor alone. */
    function gather() {
        const query = wanted.value, value = note.hidden ? text.value : editor.value;
        matches = [];
        if (query) {
            const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
            for (const match of value.matchAll(pattern))
                matches.push([match.index, match.index + match[0].length]);
        }
        at = matches.length ? (at + matches.length) % matches.length : 0;
        found.textContent = !query ? "" : matches.length ? `${at + 1} of ${matches.length}` : "Not found";
        decorate();
    }
    function search(step = 0) {
        at += step;
        gather();
        if (!step) {
            // The nearest match from the cursor on.
            const start = note.hidden ? text.selectionStart : editor.place[0], next = matches.findIndex(match => match[0] >= start);
            at = next < 0 ? 0 : next;
            gather();
        }
        if (!matches.length)
            return;
        if (!note.hidden)
            return editor.show(...matches[at]);
        const now = marks.querySelector(".now");
        text.setSelectionRange(...matches[at]);
        const box = text.clientHeight, top = now.offsetTop;
        if (top < text.scrollTop || top + 24 > text.scrollTop + box)
            text.scrollTop = Math.max(0, top - box / 3);
        const left = now.offsetLeft;
        if (left < text.scrollLeft || left + now.offsetWidth > text.scrollLeft + text.clientWidth)
            text.scrollLeft = Math.max(0, left - 40);
        follow();
    }
    function find(show) {
        grab();
        const chosen = tab ? tab.value.slice(tab.place[0], tab.place[1]) : "";
        finder.hidden = !show;
        paint();
        if (!show)
            return focusText();
        if (chosen && !chosen.includes("\n") && chosen.length < 100)
            wanted.value = chosen;
        wanted.focus();
        wanted.select();
        search();
    }
    wanted.oninput = () => search();
    get("-previous").onclick = () => search(-1);
    get("-next").onclick = () => search(1);
    buttons["find-open"].onclick = () => find(finder.hidden);
    /** Shows or hides how notes are formatted. */
    function explain(show) {
        guide.hidden = !show;
        buttons.help.ariaExpanded = String(show);
    }
    buttons.help.onclick = () => explain(guide.hidden);
    buttons.save.onclick = () => void handOver();
    buttons.shut.onclick = () => shut(tab);
    buttons.back.onclick = () => void change({ do: "restore" }, "The note is back");
    function shut(t) {
        if (!t?.text)
            return;
        grab();
        if (dirty(t) && !confirm(`“${t.name}” is not saved. Close it and lose the changes?`))
            return;
        void ask({ do: "closeText", text: t.text.id }).catch(() => { });
        texts = texts.filter(one => one !== t);
        if (tab === t) {
            tab = undefined;
            void choose(notes[0], true);
        }
        else
            paint();
    }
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
        finder.hidden = true;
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
        const t = tab, was = dirty(t);
        grab();
        if (t.text) {
            say(t, dirty(t) ? "Not saved" : by(t), false);
            if (was !== dirty(t))
                paint();
        }
        else {
            say(t, "Editing…");
            // Saves when the player stops for a moment, and now and then while they go on.
            const now = Date.now();
            t.since ||= now;
            clearTimeout(t.timer);
            t.timer = window.setTimeout(() => save(t), Math.max(0, Math.min(PAUSE, t.since + LONGEST - now)));
            if (!plain(t) && !NoteEditor.fits(t.value))
                paint();
        }
        if (!finder.hidden)
            gather();
        else
            decorate();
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
        saveFile(t.text ? name : name + ".md", new Blob([t.value], { type: t.text ? "text/plain" : "text/markdown" }));
    }
    async function menu(t, event) {
        if (t !== tab)
            await choose(t);
        const button = bar.querySelector("[aria-selected=true]");
        if (!button || t !== tab)
            return;
        const place = notes.indexOf(t);
        const move = (to) => () => void change({ do: "move", id: t.key, to }).then(() => bar.querySelector("[aria-selected=true]")?.focus());
        const choices = t.text
            ? [["Save", () => void handOver()], ["Save as a file…", () => download(t)], ["Close", () => shut(t)]]
            : [["Rename…", () => rename(t)],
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
        return all().find(t => t.key === key);
    };
    bar.onclick = event => {
        const t = named(event);
        // A click from the keyboard keeps its place, so the arrow keys go on working.
        if (t)
            void choose(t, event.detail > 0);
    };
    bar.ondblclick = event => {
        const t = named(event);
        if (t && !t.text)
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
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey)
            return;
        const tabs = all(), here = tabs.indexOf(tab);
        const to = { ArrowLeft: here - 1, ArrowRight: here + 1, Home: 0, End: tabs.length - 1 }[event.key];
        if (to === undefined)
            return;
        event.preventDefault();
        event.stopPropagation();
        void choose(tabs[(to + tabs.length) % tabs.length]);
    };
    // Notes change places by dragging. A short way is still a click.
    bar.onpointerdown = event => {
        const t = named(event);
        if (!t || t.text || event.button || event.pointerType === "touch")
            return;
        const from = event.clientX, button = event.target.closest("[role=tab]");
        const over = (x) => {
            const others = [...bar.querySelectorAll("[role=tab]")].slice(0, notes.length).filter(b => b.dataset.key !== t.key);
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
        if (event.key === "Escape" && finder.hidden && !guide.hidden) {
            explain(false);
            if (!note.contains(document.activeElement))
                buttons.help.focus();
        }
        else if (event.key === "Escape")
            finder.hidden ? void close() : find(false);
        else if (command === "f")
            find(true);
        else if (command === "s")
            void (tab?.text ? handOver() : save());
        else if (event.key === "Enter" && event.target === wanted)
            search(event.shiftKey ? -1 : 1);
        else if (event.key === "F3" && !finder.hidden)
            search(event.shiftKey ? -1 : 1);
        else
            return;
        event.preventDefault();
        event.stopPropagation();
    };
    // Unsaved texts of packages survive a reload of the page, but not the end of the game.
    const drafts = "mist-texts";
    // Closing the window skips the pause before a save.
    addEventListener("pagehide", () => {
        grab();
        for (const t of notes)
            if (dirty(t) && !(t.saving && t.sent === t.value))
                void ask({ do: "save", id: t.key, seen: t.seen, by: [me, ++order], text: t.value }).catch(() => { });
        try {
            const kept = texts.filter(dirty).map(t => ({ title: t.name, from: t.text.from, value: t.value }));
            if (kept.length)
                sessionStorage.setItem(drafts, JSON.stringify(kept));
            else
                sessionStorage.removeItem(drafts);
        }
        catch { /* Too long for the browser's storage. */ }
    });
    function draft(title, from) {
        try {
            const kept = JSON.parse(sessionStorage.getItem(drafts) ?? "[]");
            return kept.find(one => one.title === title && one.from === from)?.value;
        }
        catch {
            return undefined;
        }
    }
    /** Takes the texts that packages have open, with every state of the game. */
    function update(now = []) {
        const news = JSON.stringify(now);
        if (news === heard)
            return;
        heard = news;
        grab();
        let next;
        // One with unsaved words stays until the player closes it.
        texts = texts.filter(t => now.some(one => one.id === t.text.id) || dirty(t));
        for (const one of now) {
            const t = texts.find(t => t.text.id === one.id);
            if (!t) {
                texts.push(next = { key: "text " + one.id, name: one.title, text: one, saved: "", value: "", seen: "",
                    draft: first ? draft(one.title, one.from) : undefined, ready: false,
                    status: [""], timer: 0, since: 0, past: { done: [], undone: [] }, place: [0, 0, 0] });
                continue;
            }
            const [count, saved, message] = one.said, again = one.revision !== t.text.revision;
            if (count !== t.text.said[0]) {
                if (saved && t.sent !== undefined)
                    t.saved = t.sent;
                say(t, message || (saved ? "Saved" : "Not saved"), saved ? false : undefined);
            }
            t.text = one;
            if (!again)
                continue;
            next = t;
            if (dirty(t))
                say(t, "Opened again. Your changes are kept: close the tab to get the new text.");
        }
        if (tab && !all().includes(tab))
            tab = undefined;
        const typing = panel.contains(document.activeElement);
        if (next && !first && !(typing && tab)) {
            // The next words of a command that the player is writing must not land in the text.
            const keyboard = !field.value && (document.activeElement === field || document.activeElement === document.body);
            const t = next;
            if (panel.hidden) {
                tab = t;
                void show(keyboard);
            }
            else
                void choose(t, keyboard);
        }
        else if (!panel.hidden) {
            if (tab)
                paint();
            else
                void choose(notes[0]);
            if (next && !first)
                tell(`“${next.name}” was opened in a new tab`, false);
        }
        first = false;
    }
    Notepad.update = update;
    dragBy(head, () => {
        const box = panel.getBoundingClientRect();
        return (dx, dy) => {
            panel.style.left = Math.max(0, Math.min(innerWidth - box.width, box.left + dx)) + "px";
            panel.style.top = Math.max(0, Math.min(innerHeight - head.offsetHeight, box.top + dy)) + "px";
            panel.style.right = "auto";
        };
    });
})(Notepad || (Notepad = {}));
