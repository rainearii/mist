"use strict";
// Shows a note formatted while it is written. The words on the page are always the whole Markdown
// text: one element for each line, with the signs (**, #, |) inside it, hidden until the cursor is at them.
// The browser changes nothing here except while it composes a word. Everything else is an edit of the text.
var NoteEditor;
(function (NoteEditor) {
    /** Longer notes stay plain: every line is an element here. */
    NoteEditor.fits = (text) => text.length <= 100_000 && text.split("\n", 4001).length <= 4000;
    const BARS = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;
    /** The cells of a table row: where each begins (with its bar) and ends. */
    function cells(line) {
        const bars = [...line.matchAll(/\\.|\|/g)].filter(m => m[0] === "|").map(m => m.index), end = line.trimEnd().length;
        const starts = bars.filter(at => at < end - 1);
        if (line.slice(0, bars[0]).trim() || !starts.length)
            starts.unshift(0);
        else
            starts[0] = 0;
        return starts.map((at, i) => [at, starts[i + 1] ?? line.length]);
    }
    /** What each line is. A line can depend on the ones above it. */
    function shapes(lines) {
        const all = [];
        for (let i = 0; i < lines.length; i++) {
            const line = lines[i], heading = /^(#{1,6})\s+\S/.exec(line);
            if (/^\s*```[^`]*$/.test(line)) {
                const group = i;
                all.push({ kind: "fence", group });
                while (++i < lines.length && !/^\s*```\s*$/.test(lines[i]))
                    all.push({ kind: "code", group });
                if (i < lines.length)
                    all.push({ kind: "fence", group });
            }
            else if (line.includes("|") && lines[i + 1]?.includes("-") && BARS.test(lines[i + 1]) && cells(line).length === cells(lines[i + 1]).length) {
                const group = i, sides = cells(lines[i + 1]).map(([from, to]) => {
                    const rule = lines[i + 1].slice(from, to).replace(/[\s|]/g, "");
                    return rule.endsWith(":") ? rule.startsWith(":") ? "center" : "right" : "";
                });
                all.push({ kind: "head", group, sides }, { kind: "bars", group, sides });
                for (i += 2; i < lines.length && lines[i].includes("|"); i++)
                    all.push({ kind: "row", sides });
                i--;
            }
            else if (!line.trim())
                all.push({ kind: "blank" });
            else if (heading)
                all.push({ kind: "heading", level: heading[1].length });
            else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line))
                all.push({ kind: "rule" });
            else if (/^\s*([-*+]|\d{1,9}[.)])\s+/.test(line))
                all.push({ kind: "item" });
            else
                all.push({ kind: "words" });
        }
        return all;
    }
    NoteEditor.shapes = shapes;
    // Built from nodes, never from HTML, so a note cannot run anything.
    const make = (name, kind = "", inside = "") => {
        const node = document.createElement(name);
        if (kind)
            node.className = kind;
        if (inside)
            node.textContent = inside;
        return node;
    };
    const SIGNS = /`([^`]+)`|\*\*(?=\S)(.+?)\*\*|(?<![\w*])([*_])(?=\S)(.+?)(?<=\S)\3(?![\w*])|\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)|https?:\/\/[^\s<>"]*[^\s<>".,;:!?)\]*_]/g;
    function inline(node, words, from, parts) {
        let done = 0;
        // Looking for pairs of signs takes very long in a line this long, which nobody writes.
        for (const match of words.length > 20_000 ? [] : words.matchAll(SIGNS)) {
            const at = match.index, whole = match[0];
            node.append(words.slice(done, at));
            done = at + whole.length;
            const link = match[5] ?? (match[1] || match[2] || match[4] ? undefined : whole);
            const body = match[1] ?? match[2] ?? match[4] ?? link;
            const element = link ? make("a") : make(match[1] ? "code" : match[2] ? "strong" : "em");
            if (element instanceof HTMLAnchorElement) {
                element.href = match[6] ?? whole;
                element.title = `Open ${element.href}`;
            }
            // Not a search for the words: in ____ or ***** they look like their signs.
            const before = match[2] ? 2 : link === whole ? 0 : 1;
            if (before)
                element.append(make("span", "sign", whole.slice(0, before)));
            if (match[2] || match[4])
                inline(element, body, from + at + before, parts);
            else
                element.append(body);
            if (before)
                element.append(make("span", "sign", whole.slice(before + body.length)));
            node.append(element);
            parts.push({ element, from: from + at, to: from + done });
        }
        if (done < words.length)
            node.append(words.slice(done));
    }
    function build(line, shape) {
        const element = make("div", shape.kind), parts = [], row = { element, line, look: "", shape, parts };
        const all = { element, from: 0, to: line.length };
        if (shape.kind === "blank")
            line ? element.append(line) : element.append(document.createElement("br"));
        else if (shape.kind === "code")
            line ? element.append(line) : element.append(document.createElement("br"));
        else if (shape.kind === "fence" || shape.kind === "rule") {
            element.append(make("span", "sign", line));
            if (shape.kind === "rule")
                parts.push(all);
        }
        else if (shape.kind === "heading") {
            const sign = /^#+\s+/.exec(line)[0];
            element.classList.add("h" + shape.level);
            element.append(make("span", "sign", sign));
            inline(element, line.slice(sign.length), sign.length, parts);
            parts.push(all);
        }
        else if (shape.kind === "item") {
            const [sign, space, bullet, box] = /^(\s*)(?:[-*+]|(\d+[.)]))\s+(?:\[([ xX])\]\s+)?/.exec(line);
            element.style.marginLeft = Math.min(6, Math.floor(space.replace(/\t/g, "  ").length / 2)) * 1.4 + "em";
            if (bullet) {
                // A number is worth reading, so it stays.
                element.classList.add("number");
                element.append(sign);
            }
            else {
                if (box) {
                    const holder = make("span", "box");
                    holder.contentEditable = "false";
                    row.box = holder.appendChild(make("input"));
                    row.box.type = "checkbox";
                    row.box.checked = box !== " ";
                    row.box.ariaLabel = line.slice(sign.length) || "Done";
                    element.classList.add("task");
                    element.append(holder);
                }
                element.append(make("span", "sign", sign));
                parts.push({ element, from: 0, to: sign.length });
            }
            inline(element, line.slice(sign.length), sign.length, parts);
        }
        else if (shape.sides) {
            cells(line).forEach(([from, to], i) => {
                const cell = make("span", "cell"), words = line.slice(from, to);
                // An empty cell keeps its spaces, or there would be no place for the cursor.
                const before = /^\s*\|?/.exec(words)[0], rest = words.slice(before.length), inside = rest.replace(/(?<!\\)\|\s*$/, "");
                const blank = !inside.trim(), lead = blank ? 0 : inside.length - inside.trimStart().length;
                const body = blank ? inside : inside.trim(), start = before.length + lead;
                cell.style.textAlign = shape.sides[i] ?? "";
                if (start)
                    cell.append(make("span", "sign", words.slice(0, start)));
                inline(cell, body, from + start, parts);
                if (start + body.length < words.length)
                    cell.append(make("span", "sign", words.slice(start + body.length)));
                element.append(cell);
            });
            if (shape.kind !== "bars")
                parts.push(all);
        }
        else
            inline(element, line, 0, parts);
        return row;
    }
    /** Where two texts differ: the place, what was there, and what is there now. */
    function difference(old, now) {
        const most = Math.min(old.length, now.length);
        let start = 0, end = 0;
        while (start < most && old[start] === now[start])
            start++;
        while (end < most - start && old[old.length - 1 - end] === now[now.length - 1 - end])
            end++;
        return [start, old.slice(start, old.length - end), now.slice(start, now.length - end)];
    }
    class Editor {
        root;
        changed;
        value = "";
        /** Where the cursor or the chosen words are, also while the keyboard is elsewhere. */
        place = [0, 0];
        past = { done: [], undone: [] };
        /** Shows the signs at the cursor although the keyboard is elsewhere, for Find. */
        pointing = false;
        rows = [];
        starts = [];
        shown = new Set();
        composing = false;
        pressed = false;
        locked = true;
        constructor(root, changed) {
            this.root = root;
            this.changed = changed;
            try {
                root.contentEditable = "plaintext-only";
            }
            catch {
                root.contentEditable = "true";
            }
            root.addEventListener("beforeinput", event => this.input(event));
            root.addEventListener("input", () => { if (!this.composing)
                this.read(); });
            root.addEventListener("compositionstart", () => {
                this.look();
                // The browser would take the hidden signs of these lines with it, unseen.
                const [from, to] = this.place;
                if (this.at(from) !== this.at(to))
                    this.edit(from, to, "");
                this.composing = true;
                root.classList.remove("blank");
            });
            root.addEventListener("compositionend", () => {
                this.composing = false;
                this.read();
            });
            for (const kind of ["copy", "cut"])
                root.addEventListener(kind, event => {
                    this.look();
                    const [from, to] = this.place;
                    event.preventDefault();
                    if (from === to)
                        return;
                    event.clipboardData?.setData("text/plain", this.value.slice(from, to));
                    if (kind === "cut")
                        this.edit(from, to, "");
                });
            root.addEventListener("paste", event => {
                event.preventDefault();
                this.look();
                const words = event.clipboardData?.getData("text/plain");
                if (words)
                    this.edit(...this.place, words);
            });
            // Words from another program may be dropped here. Moving them inside the note would first need them gone.
            root.addEventListener("dragstart", event => event.preventDefault());
            root.addEventListener("keydown", event => {
                const command = (event.ctrlKey || event.metaKey) && !event.altKey && !event.isComposing ? event.key.toLowerCase() : "";
                if (command === "z" || command === "y")
                    this.back(command === "y" || event.shiftKey);
                else if (command === "enter")
                    this.follow();
                else if (command === "a" && !event.shiftKey && this.focused) {
                    this.place = [0, this.value.length];
                    this.select();
                }
                else
                    return;
                event.preventDefault();
                event.stopPropagation();
            });
            root.addEventListener("pointerdown", () => {
                // The signs wait until the button is up, or the words would move under it.
                this.pressed = true;
                const done = () => {
                    this.pressed = false;
                    for (const name of ["pointerup", "pointercancel"])
                        removeEventListener(name, done);
                    setTimeout(() => { this.look(); this.reveal(); });
                };
                for (const name of ["pointerup", "pointercancel"])
                    addEventListener(name, done);
            });
            root.addEventListener("mousedown", event => {
                if (!event.button && !event.shiftKey && this.link(event))
                    event.preventDefault();
            });
            root.addEventListener("click", event => {
                const link = !event.shiftKey && this.link(event);
                if (link)
                    return this.open(link);
                const row = this.rows.find(row => row.box && row.box === event.target);
                if (!row)
                    return;
                event.preventDefault();
                // After the click is over. Until then the browser holds the old state of the box.
                setTimeout(() => this.tick(row));
            });
            root.addEventListener("focus", () => { if (!this.pressed)
                this.select(); });
            root.addEventListener("blur", () => this.reveal());
            document.addEventListener("selectionchange", () => {
                if (this.composing || !this.focused)
                    return;
                this.look();
                if (!this.pressed)
                    this.reveal();
            });
        }
        get focused() { return document.activeElement === this.root; }
        /** Takes the text of a note, with its own list of edits to undo. */
        set(value, place, past) {
            this.past = past;
            this.value = value;
            this.place = [Math.min(place[0], value.length), Math.min(place[1], value.length)];
            this.paint();
        }
        set readOnly(value) {
            this.locked = value;
            this.root.setAttribute("aria-readonly", String(value));
        }
        edit(from, to, words, typed = false) {
            if (this.locked)
                return;
            words = words.replace(/\r\n?/g, "\n");
            const old = this.value.slice(from, to);
            if (old === words)
                return this.move(from + words.length);
            this.remember({ at: from, old, now: words, before: this.place, after: [from + words.length, from + words.length], typed });
            this.value = this.value.slice(0, from) + words + this.value.slice(to);
            this.move(from + words.length);
            this.changed();
        }
        move(to, from = to) {
            this.place = [from, to];
            this.paint();
            this.scroll();
        }
        remember(change) {
            const last = this.past.done.at(-1);
            this.past.undone = [];
            // The letters of one word are one step.
            if (last?.typed && change.typed && !last.old && !change.old && last.at + last.now.length === change.at
                && change.before[0] === last.after[0] && !change.now.includes("\n") && !(/\s$/.test(last.now) && /^\S/.test(change.now))) {
                last.now += change.now;
                last.after = change.after;
                return;
            }
            this.past.done.push(change);
            if (this.past.done.length > 500)
                this.past.done.shift();
        }
        back(again) {
            const change = (again ? this.past.undone : this.past.done).pop();
            if (!change || this.locked)
                return;
            (again ? this.past.done : this.past.undone).push(change);
            const [old, now] = again ? [change.old, change.now] : [change.now, change.old];
            this.value = this.value.slice(0, change.at) + now + this.value.slice(change.at + old.length);
            const [from, to] = again ? change.after : change.before;
            this.move(to, from);
            this.changed();
        }
        input(event) {
            if (event.inputType === "insertCompositionText" || event.isComposing || !event.cancelable)
                return;
            event.preventDefault();
            this.look();
            let [from, to] = this.place;
            const kind = event.inputType, range = event.getTargetRanges()[0];
            const target = range && [this.offset(range.startContainer, range.startOffset), this.offset(range.endContainer, range.endOffset)];
            if (kind.startsWith("delete")) {
                if (from === to) {
                    const forward = kind.endsWith("Forward"), row = this.at(from), start = this.starts[row], end = start + this.rows[row].line.length;
                    // Between two lines only the line break goes. The browser may count lines it does not show.
                    if (forward ? from === end : from === start)
                        forward ? to++ : from--;
                    else if (/Word|Line/.test(kind)) {
                        // Chromium does not say what it would delete, but it can select it.
                        getSelection().modify("extend", forward ? "forward" : "backward", kind.includes("Word") ? "word" : "lineboundary");
                        this.look();
                        [from, to] = [Math.max(start, this.place[0]), Math.min(end, this.place[1])];
                    }
                    else {
                        // A sign can be several characters long, such as a flag.
                        const signs = [...new Intl.Segmenter().segment(this.value.slice(forward ? from : start, forward ? end : from))];
                        if (forward)
                            to += signs[0].segment.length;
                        else
                            from -= signs.at(-1).segment.length;
                    }
                }
                if (from >= 0 && to <= this.value.length)
                    this.edit(from, to, "");
                return;
            }
            if (kind.startsWith("history"))
                return this.back(kind === "historyRedo");
            if (kind === "insertParagraph" || kind === "insertLineBreak")
                return this.edit(from, to, "\n");
            const words = event.data ?? event.dataTransfer?.getData("text/plain");
            if (!kind.startsWith("insert") || !words)
                return;
            if (target && (kind === "insertReplacementText" || kind === "insertFromDrop"))
                [from, to] = target;
            this.edit(from, to, words, kind === "insertText" && words.length < 3);
        }
        /** Takes over what the browser wrote by itself, as it does while a word is composed. */
        read() {
            const lines = [];
            for (const node of this.root.childNodes)
                lines.push(...(node.textContent ?? "").split("\n"));
            const now = lines.join("\n");
            if (now === this.value && this.root.childNodes.length === this.rows.length)
                return this.reveal();
            const selection = getSelection();
            let place = this.value.length;
            if (selection?.focusNode && this.root.contains(selection.focusNode))
                place = this.measure(selection.focusNode, selection.focusOffset);
            const [at, old, words] = difference(this.value, now);
            if (this.locked)
                return this.paint();
            if (old || words)
                this.remember({ at, old, now: words, before: this.place, after: [place, place], typed: true });
            this.value = now;
            this.move(Math.min(place, now.length));
            this.changed();
        }
        /** Builds the lines that changed, and leaves the others alone. */
        paint() {
            const lines = this.value.split("\n"), all = shapes(lines), old = this.rows, looks = all.map(({ group, ...shape }) => JSON.stringify(shape));
            const same = (row, i) => row && row.line === lines[i] && row.look === looks[i] && row.element.parentNode === this.root && row.element.textContent === lines[i];
            const most = Math.min(old.length, lines.length);
            let start = 0, end = 0;
            while (start < most && same(old[start], start))
                start++;
            while (end < most - start && same(old[old.length - 1 - end], lines.length - 1 - end))
                end++;
            const fresh = lines.slice(start, lines.length - end).map((line, i) => Object.assign(build(line, all[start + i]), { look: looks[start + i] }));
            const kept = new Set([...old.slice(0, start), ...old.slice(old.length - end)].map(row => row.element));
            for (const node of [...this.root.childNodes])
                if (!kept.has(node))
                    node.remove();
            const page = document.createDocumentFragment();
            page.append(...fresh.map(row => row.element));
            this.root.insertBefore(page, end ? old[old.length - end].element : null);
            this.rows = [...old.slice(0, start), ...fresh, ...old.slice(old.length - end)];
            this.rows.forEach((row, i) => row.shape = all[i]);
            let at = 0;
            this.starts = lines.map(line => (at += line.length + 1) - line.length - 1);
            this.root.classList.toggle("blank", !this.value);
            this.select();
        }
        /** Shows the signs at the cursor, and hides those it left. */
        reveal() {
            if (this.composing)
                return;
            const now = new Set(), [from, to] = this.place, first = this.at(from);
            if ((this.focused || this.pointing) && first === this.at(to)) {
                const row = this.rows[first], start = this.starts[first], { group } = row.shape;
                for (const part of row.parts)
                    if (to - start >= part.from && from - start <= part.to)
                        now.add(part.element);
                if (group !== undefined)
                    for (let i = group; this.rows[i]?.shape.group === group; i++)
                        if (["fence", "bars"].includes(this.rows[i].shape.kind))
                            now.add(this.rows[i].element);
            }
            // A block of code without a line would be nowhere to be seen.
            this.rows.forEach((row, i) => {
                const { kind, group } = row.shape;
                if (kind === "fence" && group === i && this.rows[i + 1]?.shape.kind !== "code")
                    now.add(row.element);
            });
            for (const element of this.shown)
                if (!now.has(element))
                    element.classList.remove("on");
            for (const element of now)
                element.classList.add("on");
            this.shown = now;
        }
        /** The line that holds a place in the text. */
        at(place) {
            let low = 0, high = this.starts.length - 1;
            while (low < high) {
                const middle = Math.ceil((low + high) / 2);
                if (this.starts[middle] <= place)
                    low = middle;
                else
                    high = middle - 1;
            }
            return low;
        }
        /** From a place on the page to one in the text. */
        offset(node, inside) {
            if (node === this.root)
                return this.starts[inside] ?? this.value.length;
            const row = this.rows.findIndex(row => row.element.contains(node));
            if (row < 0)
                return this.value.length;
            return this.starts[row] + this.length(this.rows[row].element, node, inside);
        }
        length(row, node, inside) {
            const range = document.createRange();
            range.setStart(row, 0);
            range.setEnd(node, inside);
            return range.toString().length;
        }
        /** The same while the lines are not the ones built here. */
        measure(node, inside) {
            let at = 0;
            const all = [...this.root.childNodes];
            if (node === this.root)
                return all.slice(0, inside).reduce((sum, one) => sum + (one.textContent ?? "").length + 1, 0);
            for (const one of all) {
                if (one.contains(node))
                    return at + (one === node ? inside : this.length(one, node, inside));
                at += (one.textContent ?? "").length + 1;
            }
            return at;
        }
        point(place) {
            const row = this.at(place), { element } = this.rows[row], walk = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
            let left = place - this.starts[row], best;
            for (let node; (node = walk.nextNode());) {
                const size = node.textContent.length;
                if (left <= size) {
                    best ??= [node, left];
                    if (node.parentElement.checkVisibility?.() ?? true)
                        return [node, left];
                    // The end of hidden words is also the start of the next ones.
                    if (left < size)
                        break;
                }
                left -= size;
                if (left < 0)
                    break;
            }
            return best ?? [element, 0];
        }
        /** A part of the text as a range on the page, for marking it. */
        range(from, to) {
            const range = document.createRange();
            range.setStart(...this.point(from));
            range.setEnd(...this.point(to));
            return range;
        }
        /** Learns the place from the page. */
        look() {
            const chosen = getSelection();
            if (!chosen?.rangeCount || !this.focused || !this.root.contains(chosen.anchorNode) || !this.root.contains(chosen.focusNode))
                return;
            const range = chosen.getRangeAt(0);
            let from = this.offset(range.startContainer, range.startOffset), to = this.offset(range.endContainer, range.endOffset);
            const first = this.at(from), last = this.at(to);
            if (first !== last) {
                // Who chooses all they see of a line also means its hidden signs.
                const start = this.starts[last], end = start + this.rows[last].line.length;
                if (from < this.starts[first] + this.rows[first].line.length && this.hidden(first, this.starts[first], from))
                    from = this.starts[first];
                if (to > start && this.hidden(last, to, end))
                    to = end;
            }
            this.place = [from, to];
        }
        /** Whether the player sees nothing of a part of a line. */
        hidden(row, from, to) {
            const walk = document.createTreeWalker(this.rows[row].element, NodeFilter.SHOW_TEXT);
            let at = this.starts[row];
            for (let node; at < to && (node = walk.nextNode());) {
                const end = at + node.textContent.length;
                if (end > from && (node.parentElement.checkVisibility?.() ?? true))
                    return false;
                at = end;
            }
            return true;
        }
        /** Puts the cursor of the page at the place. */
        select() {
            this.reveal();
            if (!this.focused || this.composing)
                return;
            const [from, to] = this.place;
            getSelection()?.setBaseAndExtent(...this.point(from), ...this.point(to));
        }
        /** Shows a part of the text, for Find. */
        show(from, to) {
            this.place = [from, to];
            this.select();
            this.scroll();
        }
        scroll() {
            const [at] = this.place, row = this.rows[this.at(at)].element, box = this.root.getBoundingClientRect();
            const spot = this.range(at, at).getBoundingClientRect(), mark = spot.height ? spot : row.getBoundingClientRect();
            if (mark.top < box.top + 8)
                this.root.scrollTop -= box.top + 8 - mark.top;
            else if (mark.bottom > box.bottom - 8)
                this.root.scrollTop += mark.bottom - box.bottom + 8;
        }
        /** A link that is not being written. */
        link(event) {
            const link = event.target.closest?.("a");
            return link && !link.classList.contains("on") ? link : undefined;
        }
        open(link) {
            const other = document.createElement("a");
            other.href = link.href;
            other.target = "_blank";
            other.rel = "noopener noreferrer";
            other.click();
        }
        /** Ctrl+Enter opens the link at the cursor, or ticks the box of its line. */
        follow() {
            this.look();
            const row = this.rows[this.at(this.place[0])], at = this.place[0] - this.starts[this.at(this.place[0])];
            const link = row.parts.find(part => part.element.localName === "a" && at >= part.from && at <= part.to);
            if (link)
                this.open(link.element);
            else if (row.box)
                this.tick(row);
        }
        tick(row) {
            const index = this.rows.indexOf(row);
            if (index < 0)
                return;
            const at = this.starts[index] + /\[[ xX]\]/.exec(row.line).index + 1, held = this.place, inside = document.activeElement === row.box;
            this.edit(at, at + 1, this.value[at] === " " ? "x" : " ");
            this.place = held;
            this.select();
            if (inside)
                this.rows[index].box?.focus({ preventScroll: true });
        }
    }
    NoteEditor.Editor = Editor;
})(NoteEditor || (NoteEditor = {}));
