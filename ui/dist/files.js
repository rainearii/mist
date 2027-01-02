"use strict";
// Files of the game and texts of scripts, one tab each, in a window of their own. They never mix with
// the notes. Nothing is saved before the player says so. The game decides what may be opened and
// saved; a game that offers its files gets a pane with its folders, and its file names become links.
var Files;
(function (Files) {
    const get = (id) => document.getElementById("files" + id);
    const open = get("-open"), panel = get(""), bar = get("-tabs"), message = get("-message"), status = get("-status");
    const middle = get("-middle"), list = get("-list"), where = get("-where"), trouble = get("-trouble"), empty = get("-empty");
    const path = get("-path"), place = get("-place"), actions = get("-actions"), body = get("-body");
    const buttons = Object.fromEntries(["save", "find-open", "folders", "back", "up", "refresh"]
        .map(name => [name, get("-" + name)]));
    const sheet = new Paper.Sheet("files"), { text, paper } = sheet, { ask, words } = Paper;
    let texts = [], tab, heard = "", first = true;
    let offer, unsaved, desktop = false;
    /** One game can be on several pages, each with its own changes. */
    const page = Math.floor(Math.random() * 2 ** 50);
    const dirty = (t) => t.draft !== undefined || t.ready && t.value !== t.saved;
    /** For the question before the game ends. */
    Files.warning = () => (grab(), texts.some(dirty)) ? " Changes in Files are not saved." : "";
    /** Kept for its words alone: the text is no longer there. */
    const orphan = (t) => t.text.id < 0;
    let lost = 0;
    const changed = (t) => t.text.live === undefined ? "Not saved: the script has a newer text than the one you opened." :
        "Not saved: the text has changed on the game since you opened it.";
    const LATER = "Not saved. Try again.", PATIENCE = 20_000;
    const lua = (t) => !!t && /\.lua$/i.test(t.name);
    const likeC = (t) => !!t && /\.(?:c|h|lpc|cc|cpp|hpp|cs|java|js|ts|php|inc|o)$/i.test(t.name);
    const by = (t) => t.text.readonly ? "Read only" : t.text.new ? "New file, not saved yet" : t.text.live === undefined ? "Opened by " + (t.text.from || "a script") : "Saved";
    const ended = (t) => t.text.live === undefined ? "The script that opened this text has ended. Copy your changes to keep them." :
        t.text.closed ? "The game closed this text. Your changes are kept here, not saved." :
            t.text.left ? "This text was closed in another window. Your changes are kept here, not saved." :
                dirty(t) ? "The connection ended. Your changes are kept: open this text in the game again." : "The connection ended";
    /** The tab of a file shows the name without its folders. */
    const short = (title) => /^\S*\/([^/\s]+)$/.exec(title)?.[1] ?? title;
    /** Shows a message: a few words at the bottom, a problem on a line of its own. */
    function tell(words, problem = words.length > 12) {
        status.textContent = problem ? tab && dirty(tab) ? "Not saved" : "" : words;
        message.textContent = problem ? words : "";
        const spot = problem ? tab?.spot : undefined;
        sheet.warn(spot?.[0]);
        if (!spot)
            return;
        const go = document.createElement("button");
        go.type = "button";
        go.textContent = "Go to line " + spot[0];
        go.onclick = () => sheet.goTo(...spot);
        message.append(" ", go);
    }
    function say(t, words = "", problem, spot) {
        if (!t)
            return;
        t.status = [words, problem];
        t.spot = spot;
        if (t === tab)
            tell(words, problem);
    }
    // The words on the screen belong to the open tab.
    let painted;
    function grab() {
        if (!tab?.ready || painted !== tab)
            return;
        // The browser may normalize line endings. That alone is not an edit.
        if (text.value !== tab.value)
            tab.value = text.value;
        tab.place = sheet.place;
    }
    async function save() {
        grab();
        const t = tab;
        if (!t?.ready)
            return;
        if (t.text.readonly)
            return dirty(t) ? say(t, "This text is read only now. Copy your changes to keep them.") : undefined;
        if (t.text.live === false)
            return say(t, `${t.text.closed ? "The game has closed this text" : t.text.left ? "This text was closed in another window" : "The connection that opened this text has ended"}. Open it again in the game, then save.`);
        if (orphan(t))
            return say(t, ended(t));
        // The answer of the game to one save must not be taken for that to the next.
        if (t.wait || t.handing)
            return say(t, "The game has not answered your last save yet.");
        if (t.stale && !confirm(`“${t.name}” has changed ${t.text.live === undefined ? "" : "on the game "}since you opened it. Save your text over the newer one?`))
            return;
        t.handing = true;
        const value = t.sent = t.value, before = t.text.said[0], { opened } = t.text, by = t.by = Math.floor(Math.random() * 2 ** 50);
        say(t, "Saving…");
        let again = false, reload = false;
        try {
            const send = (agree = false) => ask({ do: "saveText", text: t.text.id, content: value,
                revision: t.base, overwrite: !!t.stale, agree, by }, LATER);
            let reply = await send();
            if (reply.unencrypted && confirm("This connection is not encrypted. Others on the network could read or change what you save.\n\n" +
                "Save anyway? M*st will not ask again for this game."))
                reply = await send(true);
            if (reply.saved) {
                t.before = t.saved;
                t.saved = value;
                t.base = reply.revision;
                // The script can open the text again while it saves. Then that one is the newest.
                reload = t.text.opened !== opened;
                t.stale = reload && dirty(t);
            }
            if (reply.newer)
                again = t.stale = true;
            // Nothing is on its way, so an answer that comes is for the save of another page.
            if (reply.saved || t.text.live !== undefined && !reply.wait)
                t.sent = undefined;
            // The game may have answered before this page heard that the text was sent.
            if (t.text.said[0] === before) {
                // Opened again before this answer came: the tab already says that the changes are kept.
                if (reply.saved || t.text.opened === opened || !dirty(t))
                    say(t, reply.message || (dirty(t) ? "Not saved" : "Saved"), reply.saved && !dirty(t) ? false : undefined);
                if (reply.wait)
                    t.wait = window.setTimeout(() => {
                        t.wait = undefined;
                        say(t, "The game did not answer. Your text may not be saved there.");
                    }, reply.wait);
            }
        }
        catch (error) {
            t.sent = undefined;
            say(t, words(error, LATER));
        }
        t.handing = false;
        if (reload)
            await load(t);
        paint();
        if (again && t === tab)
            await save();
    }
    /** Lets the game do something with the file, such as loading it. It takes what is saved there. */
    async function act(t, action) {
        grab();
        if (dirty(t) || t.text.new)
            return say(t, `Save first: “${action.label}” uses the file as it is on the game.`);
        if (t.acting || action.confirm && !confirm(action.confirm))
            return;
        say(t, action.label + "…", false);
        const before = t.text.done?.[0];
        t.acting = window.setTimeout(() => {
            t.acting = undefined;
            say(t, `The game did not answer “${action.label}”.`);
        }, PATIENCE);
        try {
            await ask({ do: "act", text: t.text.id, action: action.name }, "The game did not get this. Try again.");
        }
        catch (error) {
            clearTimeout(t.acting);
            t.acting = undefined;
            if (t.text.done?.[0] === before)
                say(t, words(error, "The game did not get this. Try again."));
        }
    }
    /** Reads a tab from the host, but never over words that are not saved. */
    async function load(t) {
        if (orphan(t) || t.draft === undefined && dirty(t))
            return;
        const turn = t.loading = (t.loading ?? 0) + 1, { value, saved } = t, fresh = !t.ready || t.base !== t.text.revision;
        // The game can send the text again together with its answer. Then the answer is what the player wants to read.
        const answered = () => t.heard?.status === t.status && !dirty(t), keep = answered() && Date.now() - t.heard.at < 2000;
        if (fresh && !keep)
            say(t, "Opening…");
        try {
            const reply = await ask({ do: "readText", text: t.text.id });
            // The player may go on writing in a tab that was open before. Then this answer is too old.
            if (t === tab)
                grab();
            if (t.loading !== turn || t.value !== value || t.saved !== saved)
                return;
            t.saved = Paper.tidy(reply.text);
            t.base = reply.revision;
            t.value = t.draft ?? t.saved;
            t.draft = undefined;
            if (!t.ready || t.value !== value)
                painted = painted === t ? undefined : painted;
            t.ready = true;
            // These words, or the ones they began with, are what is there now.
            if (!dirty(t) || t.sent === t.saved)
                t.stale = false;
            if (!fresh || answered())
                return;
            if (!dirty(t))
                say(t, by(t), false);
            else if (t.text.live === false)
                say(t, ended(t), true);
            else
                say(t, t.stale ? changed(t) : "Not saved", t.stale);
        }
        catch (error) {
            if (t.draft !== undefined) {
                t.value = t.draft;
                t.draft = undefined;
                t.ready = true;
            }
            say(t, words(error, "This text is not available. Close its tab and try again."));
        }
    }
    async function choose(t, keyboard = false) {
        if (!t)
            return;
        const held = document.activeElement, command = field.value, hidden = !!current?.secret;
        grab();
        tab = t;
        panel.classList.remove("browsing");
        paint();
        await load(t);
        if (t !== tab)
            return;
        // The player may have gone on to the game in the meantime.
        const now = document.activeElement;
        // A password is for the game, not for the text.
        if (keyboard && !hidden && current?.secret) {
            keyboard = false;
            field.focus();
        }
        keyboard &&= now === held && (now !== field || field.value === command) || now === document.body || panel.contains(now);
        paint();
        if (t.goal && t.ready && !panel.hidden) {
            const line = t.goal;
            t.goal = undefined;
            sheet.goTo(line, 1, keyboard);
            locate();
        }
        else if (keyboard && !panel.hidden)
            text.focus();
        if (keyboard)
            taken = Date.now();
    }
    let taken = 0, hides = false;
    /** The game asks for a password. If a text has only just got the keyboard, the player is not writing in it. */
    function hiding(now) {
        if (now && !hides && document.activeElement === text && Date.now() - taken < 3000 && tab && text.value === tab.value && !dirty(tab))
            field.focus();
        hides = now;
    }
    Files.hiding = hiding;
    /** The tabs keep their elements, so the focus outlives a change. */
    function paintTabs() {
        const focused = bar.contains(document.activeElement), old = [...bar.children];
        const all = texts.map(one => {
            let item = old.find(b => b.dataset.key === one.key);
            if (!item) {
                item = document.createElement("div");
                item.role = "tab";
                item.append(document.createElement("span"), document.createElement("span"), document.createElement("span"));
                item.children[2].className = "shut";
                item.children[2].textContent = "×";
                // Delete closes it from the keyboard.
                item.children[2].ariaHidden = "true";
                item.children[2].title = "Close";
            }
            const unsaved = dirty(one);
            item.dataset.key = one.key;
            if (item.children[0].textContent !== one.name)
                item.children[0].textContent = one.name;
            item.children[1].textContent = unsaved ? " ●" : "";
            item.children[1].className = unsaved ? "unsaved" : "";
            item.ariaLabel = unsaved ? one.name + ", not saved" : one.name;
            item.title = one.text.title;
            item.ariaSelected = String(one === tab);
            item.tabIndex = one === tab ? 0 : -1;
            item.setAttribute("aria-controls", "files-body");
            return item;
        });
        if (all.length !== old.length || all.some((b, i) => b !== old[i]))
            bar.replaceChildren(...all);
        Paper.reach(bar);
        const active = all[texts.indexOf(tab)];
        if (focused)
            active?.focus({ preventScroll: true });
        report();
    }
    /** The desktop window asks before it closes the game. A browser does it itself, below. */
    function report() {
        const now = texts.some(dirty);
        if (now !== unsaved)
            void ask({ do: "unsaved", unsaved: unsaved = now, page }, "")
                // Another page of a game in the desktop program is an ordinary browser.
                .then(asks => desktop = asks && "__TAURI_INTERNALS__" in window)
                // Without it the window would close without its question.
                .catch(() => {
                if (unsaved !== now || finished)
                    return;
                unsaved = undefined;
                setTimeout(report, 3000);
            });
    }
    addEventListener("beforeunload", event => {
        grab();
        // Not if the page starts again by itself.
        if (!desktop && !finished && texts.some(dirty))
            event.preventDefault();
    });
    /** Shows the state of the open tab. Only touches the text if it differs. */
    function paint() {
        paintTabs();
        const t = tab;
        paper.hidden = !t;
        empty.hidden = !!t;
        place.hidden = buttons["find-open"].hidden = !t;
        buttons.save.hidden = !t || !!t.text.readonly;
        path.textContent = path.title = t?.text.title ?? "";
        buttons["find-open"].ariaPressed = String(sheet.finding);
        actions.replaceChildren(...t?.text.live && t.ready ? (t.text.actions ?? []).map(action => {
            const button = document.createElement("button");
            button.type = "button";
            button.textContent = button.title = action.label;
            button.onclick = () => void act(t, action);
            return button;
        }) : []);
        if (!t) {
            painted = undefined;
            if (sheet.finding)
                sheet.find(false);
            status.textContent = message.textContent = "";
            return paintList();
        }
        const fresh = painted !== t || text.value !== t.value;
        if (fresh) {
            painted = t;
            text.value = t.value;
        }
        paper.classList.toggle("lua", lua(t));
        sheet.paint(lua(t) ? AutomationEditor.paintLua : likeC(t) ? Paper.paintC : undefined);
        text.ariaLabel = t.name;
        text.readOnly = !t.ready || !!t.text.readonly;
        if (fresh)
            sheet.place = t.place;
        tell(...t.status);
        sheet.decorate();
        locate();
        paintList();
    }
    function locate() {
        const [line, column] = sheet.spotted, words = `Line ${line}, column ${column}`;
        if (place.textContent !== words)
            place.textContent = words;
    }
    document.addEventListener("selectionchange", () => { if (document.activeElement === text)
        locate(); });
    text.addEventListener("selectionchange", locate);
    // The buttons beside the tabs come and go, and the player sizes the window.
    new ResizeObserver(() => Paper.reach(bar)).observe(bar);
    function find(show) {
        if (!tab)
            return;
        grab();
        sheet.find(show, tab.value.slice(tab.place[0], tab.place[1]));
        paint();
        if (!show)
            text.focus();
    }
    buttons["find-open"].onclick = () => find(!sheet.finding);
    buttons.save.onclick = () => void save();
    // The browser leaves a button alone that is half in sight.
    actions.addEventListener("focusin", event => event.target.scrollIntoView({ block: "nearest", inline: "nearest" }));
    /** A small field in place of the line and column, for the line to go to. */
    function askLine() {
        if (!tab || place.hidden)
            return;
        const input = document.createElement("input");
        input.id = "files-line";
        input.inputMode = "numeric";
        input.ariaLabel = input.placeholder = "Go to line";
        const end = (go) => {
            input.onblur = null;
            const [, line, column] = /^\s*(\d+)(?:\s*[:,]\s*(\d+))?\s*$/.exec(input.value) ?? [], inside = input === document.activeElement;
            input.remove();
            place.hidden = !tab;
            if (go && line)
                sheet.goTo(Number(line), Number(column ?? 1));
            else if (inside)
                text.focus();
            locate();
        };
        input.onblur = () => end(false);
        input.onkeydown = event => {
            event.stopPropagation();
            if (event.isComposing || !["Enter", "Escape"].includes(event.key))
                return;
            event.preventDefault();
            end(event.key === "Enter");
        };
        place.hidden = true;
        place.after(input);
        input.focus();
    }
    place.onclick = askLine;
    /** Closed here. The host may not hear of it while the game is disconnected. */
    const gone = new Set();
    const forget = (id) => void ask({ do: "closeText", text: id }).catch(() => { });
    function shut(t, inBar = false) {
        grab();
        if (dirty(t) && !confirm(`“${t.name}” is not saved. Close it and lose the changes?`))
            return;
        clearTimeout(t.wait);
        clearTimeout(t.acting);
        gone.add(t.text.id);
        if (!orphan(t))
            forget(t.text.id);
        const at = texts.indexOf(t);
        texts = texts.filter(one => one !== t);
        if (tab === t) {
            tab = undefined;
            if (texts.length)
                return void choose(texts[Math.min(at, texts.length - 1)], !inBar);
            if (!offer)
                return void close();
            panel.classList.add("browsing");
        }
        paint();
        offered();
        if (!tab)
            where.focus();
    }
    // The folders of the game.
    let folder = { path: "", entries: [] }, shownFolder = -1, back = [];
    let wishes = [];
    const join = (name) => !folder.path || /^[/~]/.test(name) ? name : folder.path.replace(/\/$/, "") + "/" + name;
    /** One from the list. Its name can begin like a path: ~old.txt */
    const inside = (name) => folder.path && folder.path.replace(/\/?$/, "/") + name || name;
    const parent = (name) => /^(.*)\/[^/]+\/?$/.exec(name)?.[1] ?? "";
    const same = (a, b) => a.replace(/(.)\/$/, "$1") === b.replace(/(.)\/$/, "$1");
    /** Asks the game for a file or a folder. */
    async function request(name, { line, create = false, folder = false, typed = false } = {}) {
        if (!offer)
            return;
        const mine = { command: field.value, path: name, folder, create, typed, at: Date.now(), timer: window.setTimeout(() => {
                settle(mine);
                problem(`The game did not answer about ${name}.`, folder);
            }, PATIENCE) };
        wishes.push(mine);
        problem("");
        try {
            await ask({ do: "get", path: name, create, ...(line ? { line } : {}) }, "The game did not get this. Try again.");
        }
        catch (error) {
            settle(mine);
            problem(words(error, "The game did not get this. Try again."));
        }
    }
    function settle(wish) {
        clearTimeout(wish?.timer);
        wishes = wishes.filter(one => one !== wish);
        return wish;
    }
    /** What is wrong with a folder or a file that did not open. A folder that arrives takes back only the first. */
    let ofFolder = false;
    function problem(words, folder = false) {
        ofFolder = folder;
        trouble.textContent = words;
        if (words && panel.hidden)
            notice(words);
    }
    function visit(name, remember = true) {
        if (remember && folder.path && !same(name, folder.path))
            back = [...back.slice(-49), folder.path];
        void request(name, { folder: true });
    }
    async function receive(count) {
        shownFolder = count;
        try {
            const now = await ask({ do: "folder" });
            if (now.count !== shownFolder || !now.path)
                return;
            // A click on a folder in the game, or a path in the field, leads somewhere else too.
            const wish = settle(wishes.find(wish => wish.folder) ?? wishes[0]);
            if (folder.path && !same(folder.path, now.path) && wish && !wish.folder)
                back = [...back.slice(-49), folder.path];
            const order = new Intl.Collator(undefined, { numeric: true }).compare, flat = (name) => name.endsWith("/") ? 0 : 1;
            const moved = !same(folder.path, now.path), was = folder.path;
            folder = { path: now.path, entries: now.entries.sort((a, b) => flat(a) - flat(b) || order(a, b)) };
            if (ofFolder)
                problem("");
            // Not over a path that the player is writing.
            if (where.value !== folder.path && (where !== document.activeElement || [was, asked].includes(where.value))) {
                where.value = folder.path;
                // The next key replaces it, as it would have before the folder came.
                if (where === document.activeElement)
                    where.select();
            }
            listed = undefined;
            paintList();
            if (moved)
                list.scrollTop = 0;
            if (!panel.hidden && moved && list.contains(document.activeElement))
                list.firstElementChild?.focus();
        }
        catch {
            problem("The folder is not available. Try again.", true);
        }
    }
    let listed;
    function paintList() {
        buttons.back.disabled = !back.length;
        buttons.up.disabled = !folder.path || same(folder.path, "/") || folder.path === "~";
        const focused = list.contains(document.activeElement);
        if (listed !== folder.entries) {
            listed = folder.entries;
            list.replaceChildren(...folder.entries.map(name => {
                const row = document.createElement("div"), inside = name.endsWith("/");
                row.role = "option";
                row.className = inside ? "folder" : "";
                row.dataset.name = name;
                row.textContent = inside ? name.slice(0, -1) : name;
                row.title = name;
                if (inside)
                    row.ariaLabel = row.textContent + ", folder";
                row.tabIndex = -1;
                return row;
            }));
            if (folder.path && !folder.entries.length)
                problem("This folder is empty.", true);
        }
        const rows = [...list.children];
        for (const row of rows)
            row.ariaSelected = String(!!tab && inside(row.dataset.name) === tab.text.title);
        const active = rows.find(row => row.tabIndex === 0) ?? rows.find(row => row.ariaSelected === "true") ?? rows[0];
        if (active)
            active.tabIndex = 0;
        if (focused && !list.contains(document.activeElement))
            active?.focus();
    }
    function enter(row) {
        const name = row.dataset.name;
        if (name.endsWith("/"))
            visit(inside(name.slice(0, -1)));
        else
            openNamed(inside(name), undefined, true);
    }
    list.onclick = event => {
        const row = event.target.closest("[role=option]");
        if (row)
            enter(row);
    };
    list.onkeydown = event => {
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey)
            return;
        const rows = [...list.children], here = rows.indexOf(document.activeElement);
        const to = { ArrowUp: here - 1, ArrowDown: here + 1, Home: 0, End: rows.length - 1 }[event.key];
        if (to !== undefined) {
            const row = rows[Math.max(0, Math.min(rows.length - 1, to))];
            if (rows[here])
                rows[here].tabIndex = -1;
            if (row)
                row.tabIndex = 0;
            row?.focus();
        }
        else if (event.key === "Enter" && rows[here])
            enter(rows[here]);
        else if (event.key === "Backspace")
            up();
        else
            return;
        event.preventDefault();
        event.stopPropagation();
    };
    const up = () => { if (!buttons.up.disabled)
        visit(parent(folder.path) || "/"); };
    buttons.up.onclick = up;
    buttons.refresh.onclick = () => visit(folder.path || offer?.folder || "/", false);
    buttons.back.onclick = () => {
        const last = back.pop();
        if (last)
            visit(last, false);
    };
    buttons.folders.onclick = () => {
        const on = panel.classList.toggle("browsing");
        if (on)
            where.focus();
        else
            text.focus();
    };
    /** What the player asked for in the field last. */
    let asked = "";
    // The field takes a folder or a file. The game finds out which it is.
    where.onkeydown = event => {
        if (event.key !== "Enter" || event.isComposing)
            return;
        event.preventDefault();
        event.stopPropagation();
        asked = where.value;
        // A file can have a name like notes:2.
        const wanted = asked.trim(), known = folder.entries.some(one => join(one) === join(wanted));
        const [, name, line] = known ? [, wanted] : /^(.*?)(?::(\d+))?$/.exec(wanted) ?? [];
        if (name)
            openNamed(join(name), line ? Number(line) : undefined, true);
    };
    where.onfocus = () => where.select();
    /** Opens a file of the game. `typed`: the player named it here, so a missing one can be made. */
    function openNamed(name, line, typed = false) {
        grab();
        const old = texts.find(t => t.text.live && t.text.title === name);
        if (old) {
            old.goal = line;
            if (panel.hidden)
                tab = old;
            return void (panel.hidden ? show() : choose(old, true));
        }
        void request(name, { line, typed });
    }
    Files.openNamed = openNamed;
    Files.offering = () => !!offer && !!current?.connected && !current.secret && !current.replay;
    /** The entry in the menu is there while there is something to show. */
    function offered() {
        open.hidden = !offer && !texts.length && panel.hidden;
        middle.classList.toggle("alone", !offer);
        buttons.folders.hidden = !offer;
    }
    async function show(keyboard = true) {
        const was = panel.hidden;
        panel.hidden = false;
        open.setAttribute("aria-pressed", "true");
        offered();
        if (offer && !folder.path)
            visit(offer.folder, false);
        if (!tab)
            panel.classList.add("browsing");
        if (tab || texts.length)
            await choose(tab ?? texts[0], keyboard);
        else {
            paint();
            if (keyboard && was)
                where.focus();
        }
    }
    function close() {
        grab();
        if (sheet.finding)
            sheet.find(false);
        panel.hidden = true;
        open.setAttribute("aria-pressed", "false");
        offered();
        if (connected)
            field.focus();
    }
    open.onclick = () => {
        open.closest("details")?.removeAttribute("open");
        if (panel.hidden)
            void show();
        else
            close();
    };
    get("-close").onclick = close;
    /** When the player last wrote in a text. */
    let wrote = 0;
    function edited() {
        if (!tab)
            return;
        wrote = Date.now();
        const t = tab, was = dirty(t);
        grab();
        // The line with the problem stays in reach while the player mends it.
        if (t.spot)
            say(t, ...t.status, t.spot);
        else
            say(t, dirty(t) ? "Not saved" : by(t), false);
        if (was !== dirty(t))
            paintTabs();
        if (sheet.finding)
            sheet.gather();
        else
            sheet.decorate();
        locate();
    }
    text.oninput = edited;
    // A tab named like heal.lua gets the help of the Lua editor.
    const writer = {
        bracket: true,
        blocked: () => !lua(tab) || text.readOnly,
        tell: words => tell(words, false),
        layer: () => sheet.code,
        put(...edit) {
            sheet.put(...edit);
            grab();
        },
    };
    AutomationEditor.luaKeys(text, writer);
    AutomationEditor.completeLua(text, writer);
    text.addEventListener("beforeinput", event => { if (likeC(tab))
        Paper.indentC(event, sheet); });
    // What they take is not for the window or the game.
    text.addEventListener("keydown", event => { if (event.defaultPrevented)
        event.stopPropagation(); });
    function menu(t, event) {
        const button = bar.querySelector(`[data-key="${CSS.escape(t.key)}"]`);
        if (!button)
            return;
        const choices = [
            ...(t.text.readonly ? [] : [["Save", () => void choose(t).then(() => { if (t === tab)
                        void save(); })]]),
            ["Save as a file…", () => void choose(t).then(() => {
                    if (!t.ready)
                        return;
                    const name = t.name.replace(/[<>:"/\\|?*\u0000-\u001f]/g, "-").replace(/^\.+|[. ]+$/g, "") || "text";
                    saveFile(name, new Blob([t.value], { type: "text/plain" }));
                })],
            ["Close", () => shut(t)]
        ];
        openActionMenu(button, t.name, choices.map(([label]) => label), index => {
            closeLinkMenu(true);
            grab();
            choices[index][1]();
        }, event, undefined, true);
    }
    const named = (event) => {
        const key = event.target.closest("[role=tab]")?.dataset.key;
        return texts.find(t => t.key === key);
    };
    bar.onclick = event => {
        const t = named(event);
        if (!t)
            return;
        if (event.target.closest(".shut"))
            return shut(t);
        // A click from the keyboard keeps its place, so the arrow keys go on working.
        void choose(t, event.detail > 0);
    };
    // Holding a tab is not dragging the window.
    bar.onpointerdown = event => event.stopPropagation();
    // The middle button closes, as in a browser. It must not begin to scroll either.
    bar.onmousedown = event => { if (event.button === 1)
        event.preventDefault(); };
    bar.onauxclick = event => {
        const t = named(event);
        if (!t || event.button !== 1)
            return;
        event.preventDefault();
        shut(t);
    };
    bar.oncontextmenu = event => {
        const t = named(event);
        if (!t)
            return;
        event.preventDefault();
        event.stopPropagation();
        // The menu key has no place of its own.
        menu(t, event.button === 2 ? event : undefined);
    };
    bar.onkeydown = event => {
        const here = texts.indexOf(tab), to = Paper.step(event, here, texts.length);
        if (to !== undefined)
            return void choose(texts[to]);
        if (event.key === "Delete" && tab)
            shut(tab, true);
        else if (event.key === "Enter" || event.key === " ")
            text.focus();
        else
            return;
        event.preventDefault();
        event.stopPropagation();
    };
    panel.onkeydown = event => {
        if (event.isComposing || event.altKey)
            return;
        const command = (event.ctrlKey || event.metaKey) && !event.shiftKey ? event.key.toLowerCase() : "";
        if (event.key === "Escape")
            sheet.finding ? find(false) : close();
        else if (command === "f")
            find(true);
        else if (command === "s")
            void save();
        else if (command === "g")
            askLine();
        else if (command === "w" && tab)
            shut(tab);
        else if (!sheet.key(event))
            return;
        event.preventDefault();
        event.stopPropagation();
    };
    // Unsaved words survive a reload of the page, but not the end of the game.
    const drafts = "mist-texts";
    addEventListener("pagehide", () => {
        // A page that never showed the game, such as one without its key, knows of no words and must not drop them.
        if (first)
            return;
        grab();
        const kept = texts.filter(dirty).map(t => ({ title: t.text.title, from: t.text.from, value: t.draft ?? t.value, id: t.text.id, server: t.text.server,
            game: t.text.live !== undefined, version: t.text.version, base: t.base, stale: t.stale, said: t.text.said[0], by: t.by, ...(t.wait || t.handing || t.text.live === undefined ? { sent: t.sent } : {}) }));
        // The browser has room for a few million characters. Then the longest go first.
        kept.sort((a, b) => a.value.length - b.value.length);
        for (;;)
            try {
                if (kept.length)
                    sessionStorage.setItem(drafts, JSON.stringify({ token, kept }));
                else
                    sessionStorage.removeItem(drafts);
                return;
            }
            catch {
                kept.pop();
            }
    });
    // The page that comes next has a number of its own.
    addEventListener("pagehide", () => {
        if (unsaved)
            void ask({ do: "unsaved", unsaved: false, page }).catch(() => { });
        unsaved = undefined;
    });
    addEventListener("pageshow", event => { if (event.persisted)
        report(); });
    /** The unsaved words of this page before its reload. Another game or player in the same browser tab must not get them. */
    function unload() {
        try {
            const old = JSON.parse(sessionStorage.getItem(drafts) ?? "{}");
            return old.token === token && old.kept || [];
        }
        catch {
            return [];
        }
    }
    /** The tab from before the connection or the script ended. With changes in it, only if the game still has the same text. */
    function reopened(one) {
        if (one.live === undefined) {
            const t = texts.find(t => orphan(t) && t.text.live === undefined && t.text.title === one.title && t.text.from === one.from);
            if (t)
                t.key = "text " + one.id;
            return t;
        }
        // The game can use a title again for something else, so one that it closed stays apart.
        const t = texts.find(t => t.text.live === false && !t.text.closed && t.text.title === one.title && t.text.server === one.server &&
            (!dirty(t) || !t.stale && !!one.version && t.text.version === one.version));
        if (t) {
            if (!orphan(t)) {
                gone.add(t.text.id);
                forget(t.text.id);
            }
            t.key = "text " + one.id;
        }
        return t;
    }
    /** Takes what the game offers, and the texts that are open, with every state of the game. */
    function update(now = [], files) {
        browse(files ?? undefined);
        now = now.filter(one => one.live !== false || !gone.has(one.id));
        const news = JSON.stringify(now);
        if (news === heard)
            return;
        heard = news;
        grab();
        let next, created = false;
        const kept = first ? unload() : [];
        // After a restart the scripts count from the start, so a number alone can be that of another text.
        for (const t of texts)
            if (t.text.live === undefined && !orphan(t) &&
                !now.some(one => one.id === t.text.id && one.title === t.text.title && one.from === t.text.from)) {
                t.text = { ...t.text, id: --lost };
                t.key = "text " + lost;
                say(t, ended(t), true);
            }
        // One with unsaved words stays until the player closes it.
        texts = texts.filter(t => dirty(t) || now.some(one => one.id === t.text.id));
        for (const t of texts)
            if (t.text.live && !now.some(one => one.id === t.text.id)) {
                clearTimeout(t.wait);
                clearTimeout(t.acting);
                t.wait = t.acting = undefined;
                t.text = { ...t.text, live: false, left: true };
                say(t, ended(t), true);
            }
        const renewed = new Set();
        for (const one of now) {
            const t = texts.find(t => t.text.id === one.id) ?? (one.live === false ? undefined : reopened(one));
            if (!t) {
                // Two files of a game can have the same title.
                const at = kept.findIndex(old => old.title === one.title && old.from === one.from && old.game === (one.live !== undefined) && (!old.game || old.id === one.id));
                const old = at < 0 ? undefined : kept.splice(at, 1)[0];
                if (one.closed && !old) {
                    forget(one.id);
                    continue;
                }
                created = true;
                // The save that was on its way at the reload has arrived.
                const arrived = !!old && old.by !== undefined && one.by === old.by && one.said[0] > (old.said ?? 0) && one.said[1];
                // The game answered with a text of its own, which goes before these words.
                if (old && arrived && one.replaced && old.value === old.sent)
                    old.value = undefined;
                // A script or game that starts again counts anew, but the same text has the same version.
                const known = arrived && (!one.replaced || old.value === undefined) || !!old && !old.stale && (old.version && one.version ? old.version === one.version : old.base === one.revision);
                texts.push(next = { key: "text " + one.id, name: one.live === undefined ? one.title : short(one.title), text: one, saved: "", value: "",
                    draft: old?.value, base: known ? one.revision : old?.base, sent: old?.sent, by: old?.by,
                    stale: !!old && !known, ready: false, status: [""], place: [0, 0, 0], goal: one.at ?? undefined });
                continue;
            }
            const old = t.text, [count, saved, message] = one.said, same = old.id === one.id, told = same && count !== old.said[0];
            const newer = one.revision !== old.revision, again = !same || (one.opened ?? one.revision) !== (old.opened ?? old.revision);
            // A page that shows the same text can have saved it.
            const mine = one.by === t.by || one.live === undefined && !one.by;
            t.text = one;
            if (!same)
                t.sent = t.before = undefined;
            // The game opened it in answer to the save. A text that came after the answer is another change.
            const settled = told && mine && saved && one.replaced;
            if (told && !mine) {
                if (saved && dirty(t)) {
                    t.stale = true;
                    say(t, "This text was saved from another window. Your changes are kept here, not saved.");
                }
            }
            else if (told) {
                clearTimeout(t.wait);
                t.wait = undefined;
                if (saved && one.replaced) {
                    // The game keeps its own text. Words written since the save must not go over it unseen.
                    if (t.value === t.sent)
                        t.saved = t.value;
                }
                else if (saved && t.sent !== undefined) {
                    t.before = t.saved;
                    t.saved = t.sent;
                    if (t.draft === t.saved)
                        t.draft = undefined;
                }
                else if (!saved && newer && t.before !== undefined) {
                    // The answer before was for an older save.
                    t.saved = t.before;
                    t.before = undefined;
                }
                if (saved || one.live !== undefined && !one.waiting)
                    t.sent = undefined;
                // Of a text that the game replaced, this page has the words only after it has read them.
                if (!again && (saved ? !one.replaced : newer))
                    t.base = one.revision;
                t.stale = !!one.conflict || (saved ? one.replaced && dirty(t) : t.stale);
                const line = one.line ?? 0;
                say(t, message || (saved ? dirty(t) ? "Saved, and changed since" : "Saved" : one.conflict ? changed(t) : "Not saved"), saved ? false : line || one.conflict ? true : undefined, line ? [line, one.column ?? 1] : undefined);
                t.heard = { status: t.status, at: Date.now() };
            }
            else if (newer && !again && !mine && dirty(t)) {
                t.stale = true;
                say(t, "This text was saved from another window. Your changes are kept here, not saved.");
            }
            if (one.done && old.id === one.id && one.done[0] !== old.done?.[0]) {
                clearTimeout(t.acting);
                t.acting = undefined;
                const [, words, line, column] = one.done;
                say(t, words || (line ? "There is a problem." : "Done"), line ? true : words.length > 60, line ? [line, column ?? 1] : undefined);
                t.heard = { status: t.status, at: Date.now() };
            }
            if (old.live && one.live === false) {
                clearTimeout(t.wait);
                clearTimeout(t.acting);
                t.wait = t.acting = undefined;
                if (one.closed && !dirty(t)) {
                    forget(one.id);
                    texts = texts.filter(one => one !== t);
                    continue;
                }
                // Why the last save failed matters more.
                if (!told || !one.closed)
                    say(t, ended(t), dirty(t));
            }
            if (!again) {
                if ((newer || settled) && !dirty(t))
                    renewed.add(t);
                continue;
            }
            next = t;
            t.goal = one.at ?? undefined;
            if (one.live)
                t.name = short(one.title);
            if (!settled) {
                t.stale = dirty(t) && (t.stale || told && saved || !one.version || one.version !== old.version);
                if (dirty(t) && !t.stale)
                    t.base = one.revision;
            }
            if (!dirty(t))
                renewed.add(t);
            // Why a save failed is still worth knowing.
            if (dirty(t) && !settled)
                say(t, (told && !saved && message ? message + " " : "") + "Opened again. Your changes are kept: close the tab to get the new text.");
        }
        kept.forEach(old => {
            const text = { id: --lost, title: old.title, from: old.from, revision: 0, said: [0, false, ""], version: old.version, server: old.server, ...(old.game ? { live: false } : {}) };
            // Nobody knows what was saved there, but it was not this, even if all of it was deleted.
            const t = { key: "text " + text.id, name: old.game ? short(old.title) : old.title, text, saved: "\0", value: old.value, ready: true,
                base: old.base, stale: old.stale, status: [""], place: [0, 0, 0] };
            t.status = [ended(t), true];
            texts.push(t);
        });
        if (first && texts.some(dirty))
            notice("Your changes that are not saved are in Files.");
        const went = tab && !texts.includes(tab) ? tab : undefined;
        if (went)
            tab = undefined;
        // What the player asked for here comes to the front, wherever the keyboard is.
        const wish = next && settle(wishes.find(wish => !wish.folder)), typing = panel.contains(document.activeElement);
        // Somebody who has gone on writing in another text meanwhile must not find the rest in this one.
        const wished = !!wish && !(wish.at <= wrote && document.activeElement === text);
        if (next && !first && (wished || !(typing && tab && document.activeElement !== where))) {
            // The next words of a command that the player is writing must not land in the text.
            // The last command can stay there, selected.
            const idle = field.selectionStart === 0 && field.selectionEnd === field.value.length;
            const keyboard = !current?.secret && (wished && !(document.activeElement === field && field.value !== wish.command) && !document.activeElement?.closest("#notepad") ||
                idle && (document.activeElement === field || document.activeElement === document.body));
            const t = next;
            if (panel.hidden) {
                tab = t;
                void show(keyboard);
            }
            else
                void choose(t, keyboard);
        }
        else if (!panel.hidden) {
            // Nothing of the old text may be saved over the new one.
            if (tab && renewed.has(tab))
                void choose(tab);
            else if (tab)
                paint();
            else if (texts.length) {
                // What the player goes on writing is not for the next text.
                if (went && document.activeElement === text)
                    rest();
                void choose(texts[0]).then(() => { if (went && !next && tab && !dirty(tab))
                    say(tab, `The game closed “${went.name}”`, false); });
            }
            else if (offer)
                paint();
            else
                close();
            if (next && !first && next !== tab)
                tell(`“${next.name}” was opened ${created ? "in a new tab" : "again"}`, false);
        }
        offered();
        report();
        first = false;
    }
    Files.update = update;
    /** Takes the keyboard off the text, but leaves it in the window. */
    function rest() {
        body.tabIndex = -1;
        body.onblur = () => body.removeAttribute("tabindex");
        body.focus({ preventScroll: true });
    }
    function browse(now) {
        const before = offer;
        offer = now;
        if (!now) {
            if (!before)
                return;
            // The names on the next connection can be those of another player.
            folder = { path: "", entries: [] };
            back = [];
            shownFolder = -1;
            wishes.forEach(settle);
            trouble.textContent = where.value = "";
            if (!panel.hidden) {
                if (texts.length)
                    paint();
                else
                    close();
            }
            return offered();
        }
        if (!before) {
            shownFolder = now.count;
            offered();
            if (!panel.hidden)
                visit(now.folder, false);
        }
        else {
            if (now.count !== shownFolder)
                void receive(now.count);
            // Another start, for somebody who is still at the old one.
            else if (!same(now.folder, before.folder) && same(folder.path, before.folder) && !panel.hidden)
                visit(now.folder, false);
            if (now.said[0] !== before.said[0])
                refused(now.said);
        }
    }
    /** The game did not open what was asked for. */
    function refused([, name, words, missing]) {
        const wished = settle(wishes.find(wish => name && same(wish.path, name)) ?? (!name || wishes.length < 2 ? wishes[0] : undefined)), title = name || wished?.path || "";
        if (missing && wished?.typed &&
            confirm(`${title} does not exist. Make a new file? It is made when you save it.`))
            return void request(wished.path, { create: true });
        problem(words || `The game did not open ${title}.`);
        if (folder.path)
            where.value = where === document.activeElement ? where.value : folder.path;
    }
    Paper.float(panel, get("-head"));
})(Files || (Files = {}));
// File names in the text of the game. Exact ones come as links, like those of `ls --hyperlink`. Others
// are found by their ending, in games that offer their files.
var FileLinks;
(function (FileLinks) {
    const names = /(?:~?[\w.+-]*\/)*[\w+-][\w.+-]*\.(?:cpp|cfg|conf|csv|json|lpc|lua|txt|xml|scr|md|py|c|h)(?![\w/]|[.?]\w)(?::(\d{1,7})(?::\d{1,7})?|,? line (\d{1,7}))?/gi;
    /** The file in an address like file:///hall/door.c#8. The name of the computer does not matter. */
    function parse(raw) {
        const [, path, line] = /^file:\/\/[^/]*(\/[^#?]*)(?:\?[^#]*)?(?:#L?(\d{1,7}))?/i.exec(raw) ?? [];
        if (!path)
            return;
        try {
            // A home folder has no name of its own in an address.
            const name = decodeURIComponent(path).replace(/^\/~/, "~");
            return /[\p{Cc}\p{Cf}]/u.test(name) ? undefined : [name, line ? Number(line) : undefined];
        }
        catch {
            return undefined;
        }
    }
    FileLinks.parse = parse;
    /** Cuts a line where file names begin and end. */
    function split(line) {
        let found = 0;
        return line.flatMap(run => {
            if (run.link || run.suggestion || run.look || run.uri || run.timestamp || !run.text.includes(".") || run.text.length > 4000 || found >= 16)
                return [run];
            const parts = [];
            let done = 0;
            for (const match of run.text.matchAll(names)) {
                const [word, colon, after] = match, before = run.text.slice(0, match.index);
                // Not inside an address, a mail or a longer word, and not "Mr.C".
                if (/[\w@/.\\%=&?#~-]$|:\/\/\S*$|\w\.\w+:$/.test(before) || /^(?:\/\/|www\.)/i.test(word) || word.length > 512 || /[a-z][^/]*\.[CH]$/.test(word) || ++found > 16)
                    continue;
                if (match.index > done)
                    parts.push({ ...run, text: run.text.slice(done, match.index) });
                const name = word.replace(/(?::\d+){1,2}$|,? line \d+$/i, "");
                parts.push({ ...run, text: word, file: [name, Number(colon ?? after) || undefined] });
                done = match.index + word.length;
            }
            if (!parts.length)
                return [run];
            if (done < run.text.length)
                parts.push({ ...run, text: run.text.slice(done) });
            return parts;
        });
    }
    FileLinks.split = split;
    function button([name, line], guessed = false) {
        const button = document.createElement("button");
        button.type = "button";
        button.className = "file-link";
        button.title = `Open ${name}${line ? ", line " + line : ""}`;
        // A list of files would put hundreds of stops in the way of the Tab key.
        if (guessed)
            button.tabIndex = -1;
        button.onclick = () => { if (Files.offering())
            Files.openNamed(name, line); };
        return button;
    }
    FileLinks.button = button;
})(FileLinks || (FileLinks = {}));
