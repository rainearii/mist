"use strict";
// The sheet of plain text in the notepad and in the Files window: line numbers, colors, Find, and
// the way to a line. Everything that is drawn lies behind the text, which is see-through.
var Paper;
(function (Paper) {
    class Sheet {
        rich;
        text;
        paper;
        code;
        lines;
        marks;
        finder;
        wanted;
        found;
        spot;
        matches = [];
        at = 0;
        counted = -1;
        /** The words in the layer of colors. Null: another painter drew it. */
        colored;
        painter;
        problem = 0;
        constructor(name, rich) {
            this.rich = rich;
            const get = (id) => document.getElementById(name + "-" + id);
            [this.paper, this.code, this.lines, this.marks, this.finder, this.found] = ["paper", "code", "lines", "marks", "find", "found"].map(id => get(id));
            this.text = get("text");
            this.wanted = get("find-text");
            this.spot = get("spot") ?? undefined;
            this.text.addEventListener("scroll", () => this.follow(), { passive: true });
            new ResizeObserver(() => this.follow()).observe(this.text);
            this.wanted.oninput = () => this.search();
            get("previous").onclick = () => this.search(-1);
            get("next").onclick = () => this.search(1);
        }
        get finding() { return !this.finder.hidden; }
        get place() { return [this.text.selectionStart, this.text.selectionEnd, this.text.scrollTop]; }
        set place([from, to, top]) {
            this.text.setSelectionRange(from, to);
            this.text.scrollTop = top;
        }
        /** Line and column of the cursor, from 1. */
        get spotted() {
            const before = this.text.value.slice(0, this.text.selectionDirection === "backward" ? this.text.selectionStart : this.text.selectionEnd);
            const start = before.lastIndexOf("\n") + 1;
            return [before.split("\n").length, before.length - start + 1];
        }
        /** The colors for these words. Nothing draws them plain. */
        paint(painter) {
            if (painter !== this.painter)
                this.colored = null;
            this.painter = painter;
        }
        /** Marks the line of a problem, or none. */
        warn(line = 0) {
            this.problem = line;
            this.follow();
        }
        /** Puts the cursor there, in sight, and the keyboard too if it is wanted. */
        goTo(line, column = 1, keyboard = true) {
            const { text } = this, rows = text.value.split("\n"), row = Math.max(1, Math.min(line, rows.length)) - 1;
            const start = rows.slice(0, row).reduce((sum, words) => sum + words.length + 1, 0);
            const at = start + Math.min(Math.max(column - 1, 0), rows[row].length);
            if (keyboard)
                text.focus();
            text.setSelectionRange(at, at);
            text.scrollTop = Math.max(0, row * parseFloat(getComputedStyle(text).lineHeight) - text.clientHeight / 3);
            text.scrollLeft = 0;
        }
        /** Scrolls to the cursor after a new line. */
        reveal() {
            const { text } = this, height = parseFloat(getComputedStyle(text).lineHeight), top = (this.spotted[0] - 1) * height;
            text.scrollLeft = 0;
            if (top < text.scrollTop)
                text.scrollTop = top;
            else
                text.scrollTop = Math.max(text.scrollTop, top + 2 * height - text.clientHeight);
        }
        /** Writes as if typed, so that the browser can undo it. */
        put(from, to, block, left, right = left, direction = "none") {
            const { text } = this, { scrollTop, scrollLeft } = text;
            text.setSelectionRange(from, to);
            if (!document.execCommand(block ? "insertText" : "delete", false, block)) {
                text.setRangeText(block, from, to);
                text.dispatchEvent(new Event("input"));
            }
            text.setSelectionRange(left, right, direction);
            text.scrollTo(scrollLeft, scrollTop);
        }
        decorate() {
            const { text, code, lines, marks } = this, painted = this.painter ? text.value : undefined;
            if (painted !== this.colored) {
                this.colored = painted;
                code.replaceChildren();
                this.paper.classList.toggle("painted", !!this.painter?.(text, code));
            }
            if (!lines.hidden) {
                const count = text.value.split("\n").length;
                if (count !== this.counted)
                    lines.textContent = Array.from({ length: this.counted = count }, (_, i) => i + 1).join("\n");
            }
            marks.replaceChildren();
            // A long text can hold very many matches. Only those around the current one are drawn.
            const from = Math.max(0, this.at - 300), near = this.finding ? this.matches.slice(from, this.at + 300) : [];
            if (this.rich?.shown())
                return this.rich.mark(near, this.at - from);
            if (this.finding) {
                let done = 0;
                near.forEach(([start, end], i) => {
                    const mark = document.createElement("mark");
                    if (from + i === this.at)
                        mark.className = "now";
                    mark.textContent = text.value.slice(start, end);
                    marks.append(text.value.slice(done, start), mark);
                    done = end;
                });
                marks.append(text.value.slice(done) + "\n");
            }
            this.follow();
        }
        follow() {
            const { text, marks, code, lines, spot } = this, moved = `translate(${-text.scrollLeft}px,${-text.scrollTop}px)`;
            marks.style.width = text.clientWidth + "px";
            marks.style.transform = code.style.transform = moved;
            lines.style.transform = `translateY(${-text.scrollTop}px)`;
            if (!spot)
                return;
            spot.hidden = !this.problem;
            if (!this.problem)
                return;
            const { lineHeight, paddingTop } = getComputedStyle(text), height = parseFloat(lineHeight);
            spot.style.height = height + "px";
            spot.style.transform = `translateY(${parseFloat(paddingTop) + (this.problem - 1) * height - text.scrollTop}px)`;
        }
        /** Opens Find, for these words if they are on one line, or closes it. */
        find(show, chosen = "") {
            this.finder.hidden = !show;
            if (!show)
                return this.decorate();
            if (chosen && !chosen.includes("\n") && chosen.length < 100)
                this.wanted.value = chosen;
            this.wanted.focus();
            this.wanted.select();
            this.search();
        }
        /** Finds the words again, for example after an edit, and leaves the cursor alone. */
        gather() {
            const query = this.wanted.value, value = this.rich?.shown() ? this.rich.value() : this.text.value;
            this.matches = [];
            if (query) {
                const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
                for (const match of value.matchAll(pattern))
                    this.matches.push([match.index, match.index + match[0].length]);
            }
            const { length } = this.matches;
            this.at = length ? (this.at + length) % length : 0;
            this.found.textContent = !query ? "" : length ? `${this.at + 1} of ${length}` : "Not found";
            this.decorate();
        }
        search(step = 0) {
            this.at += step;
            this.gather();
            const { text, marks, rich } = this;
            if (!step) {
                // The nearest match from the cursor on.
                const start = rich?.shown() ? rich.from() : text.selectionStart;
                this.at = Math.max(0, this.matches.findIndex(match => match[0] >= start));
                this.gather();
            }
            const match = this.matches[this.at];
            if (!match)
                return;
            if (rich?.shown())
                return rich.show(...match);
            const now = marks.querySelector(".now");
            text.setSelectionRange(...match);
            const box = text.clientHeight, top = now.offsetTop;
            if (top < text.scrollTop || top + 24 > text.scrollTop + box)
                text.scrollTop = Math.max(0, top - box / 3);
            const left = now.offsetLeft;
            if (left < text.scrollLeft || left + now.offsetWidth > text.scrollLeft + text.clientWidth)
                text.scrollLeft = Math.max(0, left - 40);
            this.follow();
        }
        /** The keys of Find: Enter and F3, and back with Shift. */
        key(event) {
            if (event.key !== "F3" && event.key !== "Enter" || !this.finding || event.key === "Enter" && event.target !== this.wanted)
                return false;
            this.search(event.shiftKey ? -1 : 1);
            return true;
        }
    }
    Paper.Sheet = Sheet;
    /** Scrolls a bar of tabs, never the page around it, to the open one: its start, if there is no room for all of it. */
    function reach(bar) {
        const active = bar.querySelector("[aria-selected=true]");
        if (!active)
            return;
        const end = active.offsetLeft + active.offsetWidth - bar.clientWidth;
        bar.scrollLeft = Math.min(active.offsetLeft, Math.max(bar.scrollLeft, end));
    }
    Paper.reach = reach;
    /** Where the arrow keys lead in a bar of tabs. */
    function step(event, here, count) {
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey)
            return;
        const to = { ArrowLeft: here - 1, ArrowRight: here + 1, Home: 0, End: count - 1 }[event.key];
        if (to === undefined)
            return;
        event.preventDefault();
        event.stopPropagation();
        return (to + count) % count;
    }
    Paper.step = step;
    /** A window that the player drags by its head. The one used last lies in front. */
    function float(panel, head) {
        const front = () => {
            for (const other of document.querySelectorAll(".sheet-window"))
                other.classList.toggle("front", other === panel);
        };
        panel.addEventListener("pointerdown", front, true);
        panel.addEventListener("focusin", front);
        dragBy(head, () => {
            const box = panel.getBoundingClientRect();
            return (dx, dy) => {
                panel.style.left = Math.max(0, Math.min(innerWidth - box.width, box.left + dx)) + "px";
                panel.style.top = Math.max(0, Math.min(innerHeight - head.offsetHeight, box.top + dy)) + "px";
                panel.style.right = "auto";
            };
        });
    }
    Paper.float = float;
    const LATER = "Not saved yet. Your next edit tries again.";
    /** Asks the host. A refusal becomes an error with its words, anything else one with `later`. */
    async function ask(body, later = LATER) {
        const data = JSON.stringify(body);
        // Lets a save finish after its window closes. Browsers refuse this above 64 KiB.
        const keepalive = new Blob([data]).size < 60000;
        const result = await fetch("/notepad", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: data, keepalive, signal: AbortSignal.timeout(6000 + data.length / 25) });
        if (result.ok)
            return await result.json();
        if (result.status === 409)
            throw Error(await result.json());
        throw Error(result.status === 413 ? "Texts are limited to 1 MiB. Shorten this one to save it." : later);
    }
    Paper.ask = ask;
    Paper.words = (error, other) => error instanceof Error && error.name === "Error" ? error.message : other;
    Paper.tidy = (value) => value.replace(/\r\n?/g, "\n");
    const KEYWORDS = new Set(("auto bool boolean break byte bytes case catch char class closure const continue default delete do double efun else enum " +
        "extends extern false final float for foreach function if implements import in inherit int interface long mapping mixed namespace new nil nolog " +
        "nomask nosave null object of package private protected public quad return short signed sizeof static status string struct super switch symbol " +
        "template this throw true try typedef typeof union unsigned using varargs virtual visible void volatile while").split(" "));
    /** Colors for C, LPC and the languages that look like them. */
    function paintC(source, layer) {
        const text = source.value;
        layer.replaceChildren();
        // One very long line takes the browser as long as many short ones.
        if (text.length > 250_000 || text.split("\n", 10_001).length > 10_000 || /.{10001}/.test(text))
            return false;
        const all = document.createDocumentFragment();
        // A string ends with its line, unless a backslash stands there. So one missing quote spoils one line.
        const rest = String.raw `\/\*(?:[^]*?\*\/|[^]*)|\/\/.*|"(?:[^"\\\n]|\\[^])*"?|^[ \t]*#[ \t]*\w+|\b(?:0[xXbBoO])?\d[\w.]*|[A-Za-z_]\w*`;
        const token = RegExp(rest + String.raw `|'(?:[^'\\\n]|\\[^])*('?)`, "gm"), bare = RegExp(rest + "|\\n", "gm");
        // LPC writes 'name for a symbol. Up to `open`, no quote has a partner, and looking again for each would take long.
        let done = 0, at = 0, open = 0;
        for (;;) {
            const look = at < open ? bare : token;
            look.lastIndex = at;
            const match = look.exec(text);
            if (!match)
                break;
            const { 0: word, 1: closed, index } = match;
            at = index + word.length;
            if (word[0] === "'" && !closed) {
                open = at;
                at = index + 1;
                continue;
            }
            const kind = /^\/[*\/]/.test(word) ? "comment" : /^["']/.test(word) ? "string" : /^\d/.test(word) ? "number" :
                /^\s*#/.test(word) || KEYWORDS.has(word) ? "keyword" : /^\s*\(/.test(text.slice(index + word.length, index + word.length + 20)) ? "call" : "";
            if (!kind)
                continue;
            const span = document.createElement("span");
            span.className = "lua-" + kind;
            span.textContent = word;
            all.append(text.slice(done, index), span);
            done = index + word.length;
        }
        all.append(text.slice(done) + "\n");
        layer.append(all);
        return true;
    }
    Paper.paintC = paintC;
    /** A new line keeps its place, and is deeper after an open brace. A brace that closes goes back out. */
    function indentC(event, sheet) {
        const line = event.inputType === "insertLineBreak", { text } = sheet;
        if (event.isComposing || !event.cancelable || text.readOnly || !line && event.data !== "}")
            return;
        const { value, selectionStart: from, selectionEnd: to } = text;
        const before = value.slice(value.lastIndexOf("\n", from - 1) + 1, from), space = /^[ \t]*/.exec(before)[0];
        // As the file itself does it.
        const deeper = space.includes("\t") ? "\t" : /^(?:\t| {2,8})(?=\S)/m.exec(value)?.[0] ?? "    ";
        if (line) {
            const block = "\n" + space + (/\{[ \t]*$/.test(before) ? deeper : "");
            sheet.put(from, to, block, from + block.length);
            sheet.reveal();
        }
        else if (from === to && before === space && space.endsWith(deeper)) {
            sheet.put(from - deeper.length, to, "}", from - deeper.length + 1);
        }
        else
            return;
        event.preventDefault();
    }
    Paper.indentC = indentC;
})(Paper || (Paper = {}));
