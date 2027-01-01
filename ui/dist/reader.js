"use strict";
// Review only the current snapshot. Never request scrollback or follow new output.
var ConsoleReview;
(function (ConsoleReview) {
    let lines = [];
    let start = 0, cursor = 0, total = 0;
    let session = "";
    // Buffer indexes can be reused after a trim. Verify the text at that
    // index before allowing a jump, even while the panel is closed.
    const bookmarks = new Map();
    function lineText(line) {
        return line.map(span => span.text).join("");
    }
    let controls;
    // The page draws a line in the console's own colors.
    ConsoleReview.paint = (box, line) => { box.textContent = lineText(line); };
    function create(toggle) {
        const panel = document.createElement("section");
        panel.id = "console-review";
        panel.hidden = true;
        panel.setAttribute("aria-label", "Output review");
        const hint = document.createElement("div");
        hint.id = "review-keys";
        hint.className = "screen-reader-only";
        hint.textContent = "Output review · Up and Down move by line · Ctrl+Up and Ctrl+Down move by paragraph · Page Up and Page Down move ten lines · Home and End jump to first and latest · Ctrl+G goes to a line · Ctrl+F searches · Ctrl+B toggles a bookmark · F2 or Shift+F2 jumps between bookmarks · Esc closes";
        const search = document.createElement("div");
        search.id = "review-search";
        search.hidden = true;
        const query = document.createElement("input");
        query.type = "text";
        query.autocomplete = "off";
        query.spellcheck = false;
        const findLabel = "Find in loaded output";
        query.setAttribute("aria-label", findLabel);
        const instructions = document.createElement("div");
        instructions.id = "review-search-keys";
        const findHelp = "Enter finds next · Shift+Enter finds previous · Esc exits search";
        query.setAttribute("aria-describedby", instructions.id);
        search.append(query, instructions);
        const output = document.createElement("div");
        output.setAttribute("role", "status");
        output.setAttribute("aria-live", "polite");
        output.setAttribute("aria-atomic", "true");
        output.className = "screen-reader-only";
        // What the status says, for the eye.
        const head = document.createElement("div");
        head.className = "review-head";
        const title = document.createElement("b");
        title.textContent = "Output review";
        const place = document.createElement("span");
        head.append(title, place);
        const shown = document.createElement("div");
        shown.id = "review-line";
        const note = document.createElement("div");
        note.id = "review-note";
        head.ariaHidden = shown.ariaHidden = note.ariaHidden = "true";
        panel.append(hint, head, shown, note, search, output);
        document.body.append(panel);
        toggle.setAttribute("aria-controls", panel.id);
        toggle.setAttribute("aria-expanded", "false");
        let feedback = "";
        let copyRevision = 0;
        let byNumber = false;
        function lineRange() {
            return "Enter a line number from " + (start + 1) + " to " + (start + lines.length) + ".";
        }
        function clearSearch() {
            byNumber = false;
            go.setAttribute("aria-expanded", "false");
            query.setAttribute("aria-label", findLabel);
            query.inputMode = "text";
            instructions.textContent = findHelp;
            search.hidden = true;
            query.value = "";
            feedback = "";
            find.setAttribute("aria-expanded", "false");
        }
        function close() {
            if (panel.hidden)
                return;
            panel.hidden = true;
            clearSearch();
            output.textContent = "";
            shown.textContent = note.textContent = place.textContent = "";
            list.replaceChildren();
            marks.hidden = true;
            copyRevision++;
            copy.disabled = true;
            cursor = 0;
            toggle.setAttribute("aria-expanded", "false");
        }
        function dismiss() {
            close();
            document.getElementById("line")?.focus({ preventScroll: true });
        }
        function orderedRows() {
            return [...bookmarks.keys()].sort((a, b) => a - b);
        }
        function updateList() {
            copyRevision++;
            if (!bookmarks.size && marks.contains(document.activeElement))
                mark.focus();
            copy.disabled = marks.hidden = !bookmarks.size;
            const entries = [new Option("Jump to bookmark (" + bookmarks.size + ")", "")];
            for (const row of orderedRows()) {
                // Plain text only. Bound by code point so a cut never splits a surrogate pair.
                const chars = Array.from(bookmarks.get(row).trim().replace(/\s+/g, " "));
                const snippet = chars.slice(0, 60).join("") + (chars.length > 60 ? "…" : "");
                entries.push(new Option("Line " + (row + 1) + ". " + (snippet || "Blank line"), String(row)));
            }
            list.replaceChildren(...entries);
        }
        function toggleBookmark() {
            if (bookmarks.delete(cursor)) {
                updateList();
                return select(cursor, "Bookmark removed. ");
            }
            if (bookmarks.size >= 32)
                return select(cursor, "Remove a bookmark first. Limit 32. ");
            bookmarks.set(cursor, lineText(lines[cursor - start]));
            updateList();
            select(cursor);
        }
        function jump(backward) {
            const rows = [...bookmarks.keys()].sort((a, b) => backward ? b - a : a - b);
            if (!rows.length)
                return select(cursor, "No bookmarks in loaded output. ");
            const target = rows.find(row => backward ? row < cursor : row > cursor);
            select(target ?? rows[0], target === undefined ? "Wrapped. " : "");
        }
        function select(row, message = "") {
            cursor = Math.max(start, Math.min(row, start + lines.length - 1));
            feedback = cursor === row ? message : "";
            const text = lineText(lines[cursor - start]);
            const marked = bookmarks.has(cursor);
            if (markWord.data !== (marked ? "Remove" : "Add")) {
                markWord.data = marked ? "Remove" : "Add";
                mark.setAttribute("aria-label", markWord.data + " bookmark");
            }
            const where = "Line " + (cursor + 1) + " of " + (start + lines.length) + (marked ? " · bookmarked" : "");
            if (place.textContent !== where)
                place.textContent = where;
            if (note.textContent !== feedback.trim())
                note.textContent = feedback.trim();
            const label = feedback + (marked ? "Bookmarked. " : "") + "Line " + (cursor + 1) + ". " + (text.trim() ? text : "Blank line");
            if (output.textContent !== label) {
                output.textContent = label;
                ConsoleReview.paint(shown, lines[cursor - start]);
                shown.scrollTop = 0;
            }
        }
        function paragraph(backward) {
            // A timestamp can occupy an otherwise empty separator row. Ignore
            // only that metadata while navigating. Keep the spoken line intact.
            const content = (index) => lines[index].some(span => !span.timestamp && span.text.trim());
            const origin = cursor - start;
            if (backward) {
                let row = origin - 1;
                while (row >= 0 && !content(row))
                    row--;
                if (row < 0)
                    return select(cursor, "No earlier paragraph in loaded output. ");
                while (row > 0 && content(row - 1))
                    row--;
                select(start + row);
            }
            else {
                let row = origin;
                while (row < lines.length && content(row))
                    row++;
                while (row < lines.length && !content(row))
                    row++;
                if (row === lines.length)
                    return select(cursor, "No later paragraph in loaded output. ");
                select(start + row);
            }
        }
        function openSearch(numbered = false) {
            if (numbered !== byNumber)
                clearSearch();
            byNumber = numbered;
            query.inputMode = numbered ? "numeric" : "text";
            query.setAttribute("aria-label", numbered ? "Go to line number" : findLabel);
            instructions.textContent = numbered ? lineRange() + " Esc cancels." : findHelp;
            go.setAttribute("aria-expanded", String(numbered));
            search.hidden = false;
            find.setAttribute("aria-expanded", String(!numbered));
            query.focus();
            query.select();
        }
        query.oninput = () => select(cursor);
        function goToLine() {
            const value = query.value.trim();
            const target = Number(value) - 1;
            if (!/^\d+$/.test(value) || target < start || target >= start + lines.length) {
                query.select();
                return select(cursor, lineRange() + " ");
            }
            back(go);
            clearSearch();
            select(target);
        }
        function findMatch(backward) {
            const needle = query.value.toLowerCase();
            if (!needle)
                return select(cursor, "Enter text to find. ");
            const matches = [];
            lines.forEach((line, index) => {
                if (lineText(line).toLowerCase().includes(needle))
                    matches.push(start + index);
            });
            if (!matches.length)
                return select(cursor, "No matches in loaded output. ");
            const next = backward
                ? matches.filter(row => row < cursor).length - 1
                : matches.findIndex(row => row > cursor);
            const index = next >= 0 ? next : backward ? matches.length - 1 : 0;
            select(matches[index], (next < 0 ? "Wrapped. " : "") +
                "Match " + (index + 1) + " of " + matches.length + ". ");
        }
        // A small window keeps all rows but the first behind More.
        const extra = document.createElement("div");
        extra.id = "review-extra";
        function row(name, parent) {
            const line = document.createElement("div");
            line.className = "review-row";
            const label = document.createElement("span");
            label.textContent = name;
            label.ariaHidden = "true";
            const group = document.createElement("div");
            line.append(label, group);
            parent.append(line);
            return group;
        }
        function button(parent, word, name, key, action) {
            const control = document.createElement("button");
            control.type = "button";
            control.textContent = word;
            control.setAttribute("aria-label", name);
            if (key) {
                control.setAttribute("aria-keyshortcuts", key);
                const cap = document.createElement("kbd");
                cap.textContent = key.replace("Control", "Ctrl").replace("ArrowUp", "↑").replace("ArrowDown", "↓")
                    .replace("Escape", "Esc").replace(/\+([a-z])$/, (_, letter) => "+" + letter.toUpperCase());
                control.append(cap);
            }
            control.onclick = action;
            parent.append(control);
            return control;
        }
        // Its row can be put away. Focus must not leave the panel then, which would close it.
        function back(control) {
            (control.checkVisibility() ? control : more).focus();
        }
        const first = row("Line", panel);
        const previous = button(first, "Previous", "Previous", "ArrowUp", () => select(cursor - 1));
        previous.setAttribute("aria-describedby", hint.id);
        button(first, "Next", "Next", "ArrowDown", () => select(cursor + 1));
        const latest = () => select(start + lines.length - 1);
        button(first, "Latest", "Latest", "End", latest);
        const more = button(first, "More", "More", "", () => {
            more.setAttribute("aria-expanded", String(panel.toggleAttribute("data-more")));
        });
        more.id = "review-more";
        more.setAttribute("aria-controls", extra.id);
        more.setAttribute("aria-expanded", "false");
        panel.append(extra);
        const paragraphs = row("Paragraph", extra);
        button(paragraphs, "Previous", "Previous paragraph", "Control+ArrowUp", () => paragraph(true));
        button(paragraphs, "Next", "Next paragraph", "Control+ArrowDown", () => paragraph(false));
        const searches = row("Search", extra);
        const find = button(searches, "Find", "Find", "Control+f", () => openSearch());
        find.setAttribute("aria-controls", search.id);
        find.setAttribute("aria-expanded", "false");
        const go = button(searches, "Go to line", "Go to line", "Control+g", () => openSearch(true));
        go.setAttribute("aria-controls", search.id);
        go.setAttribute("aria-expanded", "false");
        const saved = row("Bookmarks", extra);
        const mark = button(saved, "Add", "Add bookmark", "Control+b", toggleBookmark);
        const markWord = mark.firstChild;
        // Of no use before the first bookmark.
        const marks = document.createElement("span");
        marks.id = "review-marks";
        marks.hidden = true;
        saved.append(marks);
        button(marks, "Previous", "Previous bookmark", "Shift+F2", () => jump(true));
        button(marks, "Next", "Next bookmark", "F2", () => jump(false));
        const list = document.createElement("select");
        list.setAttribute("aria-label", "Jump to bookmark");
        list.onchange = () => {
            if (!list.value || panel.hidden)
                return;
            const target = Number(list.value);
            if (!bookmarks.has(target))
                return;
            list.selectedIndex = 0;
            select(target);
            mark.focus();
        };
        marks.append(list);
        const copy = button(marks, "Copy", "Copy bookmarks", "", async () => {
            if (panel.hidden || !bookmarks.size)
                return;
            const revision = ++copyRevision, at = cursor;
            const rows = orderedRows();
            let message;
            try {
                await navigator.clipboard.writeText(rows.map(index => bookmarks.get(index)).join("\n"));
                message = "Copied " + rows.length + (rows.length === 1 ? " line. " : " lines. ");
            }
            catch {
                message = "Could not copy bookmarks to the clipboard. ";
            }
            // Clipboard permission prompts can outlive this review or session.
            if (revision === copyRevision && at === cursor)
                select(cursor, message);
        });
        copy.disabled = true;
        copy.title = "Copy the full marked lines to the clipboard in reading order";
        button(marks, "Clear", "Clear bookmarks", "", () => {
            bookmarks.clear();
            updateList();
            select(cursor, "Bookmarks cleared. ");
        });
        const keys = document.createElement("div");
        keys.id = "review-foot";
        keys.ariaHidden = "true";
        keys.innerHTML = "<span><kbd>Page Up</kbd> <kbd>Page Down</kbd> ten lines</span> <span><kbd>Home</kbd> first line</span>";
        extra.append(keys);
        const shut = button(panel, "Close", "Close", "Escape", dismiss);
        shut.id = "review-close";
        toggle.onclick = () => {
            if (toggle.disabled)
                return;
            if (!panel.hidden)
                return dismiss();
            panel.hidden = false;
            updateList();
            toggle.setAttribute("aria-expanded", "true");
            previous.focus({ preventScroll: true });
            latest();
        };
        document.addEventListener("keydown", event => {
            if (event.key !== "F7" || event.defaultPrevented || event.isComposing ||
                event.metaKey || event.shiftKey || event.altKey || toggle.disabled ||
                event.target !== document.getElementById("line") ||
                document.querySelector("dialog[open], #menubar details[open]"))
                return;
            if (toggle.getAttribute("aria-keyshortcuts") !== (event.ctrlKey ? "Control+F7" : "F7"))
                return;
            event.preventDefault();
            if (event.repeat)
                return;
            if (Speak.on())
                void Speak.review();
            else
                toggle.click();
        });
        panel.onkeydown = event => {
            if (event.target === list) {
                event.stopPropagation();
                if (!["Escape", "F2"].includes(event.key) && !event.ctrlKey && !event.metaKey)
                    return;
            }
            if (event.target === query)
                event.stopPropagation();
            if (event.isComposing || event.altKey)
                return;
            if (event.ctrlKey || event.metaKey) {
                if (event.shiftKey)
                    return;
                if (event.target !== query && event.target !== list && event.key === "ArrowUp")
                    paragraph(true);
                else if (event.target !== query && event.target !== list && event.key === "ArrowDown")
                    paragraph(false);
                else if (event.key.toLowerCase() === "f")
                    openSearch();
                else if (event.key.toLowerCase() === "g")
                    openSearch(true);
                else if (event.key.toLowerCase() === "b" && event.target !== query) {
                    if (!event.repeat)
                        toggleBookmark();
                }
                else
                    return;
            }
            else if (event.key === "F2") {
                jump(event.shiftKey);
            }
            else if (event.target === query && event.key === "Enter") {
                if (byNumber)
                    goToLine();
                else
                    findMatch(event.shiftKey);
            }
            else if (!event.shiftKey && event.key === "Escape" && !search.hidden) {
                back(byNumber ? go : find);
                clearSearch();
                select(cursor);
            }
            else {
                if (event.target === query || event.shiftKey)
                    return;
                switch (event.key) {
                    case "ArrowUp":
                        select(cursor - 1);
                        break;
                    case "ArrowDown":
                        select(cursor + 1);
                        break;
                    case "PageUp":
                        select(cursor - 10);
                        break;
                    case "PageDown":
                        select(cursor + 10);
                        break;
                    case "Home":
                        select(start);
                        break;
                    case "End":
                        latest();
                        break;
                    case "Escape":
                        dismiss();
                        break;
                    default: return;
                }
            }
            event.preventDefault();
            event.stopPropagation();
        };
        panel.addEventListener("focusout", event => {
            if (!panel.contains(event.relatedTarget))
                close();
        });
        // Announce counts only on explicit searches, never on incoming output.
        return { toggle, panel, close, updateList, refresh: () => {
                if (byNumber) {
                    const help = lineRange() + " Esc cancels.";
                    if (instructions.textContent !== help) {
                        instructions.textContent = help;
                        feedback = "";
                    }
                }
                select(cursor, feedback);
            } };
    }
    function update(s) {
        controls ??= create(document.getElementById("review-output"));
        const next = JSON.stringify([s.profileGeneration, s.profile, s.host, s.port, s.transport, !!s.replay]);
        lines = s.connected && !s.secret ? s.lines : [];
        start = s.scrollEnd - lines.length;
        controls.toggle.disabled = !lines.length;
        const key = s.display?.interface.reviewKey;
        if (!lines.length || !key || key === "off")
            controls.toggle.removeAttribute("aria-keyshortcuts");
        else
            controls.toggle.setAttribute("aria-keyshortcuts", key === "ctrlf7" ? "Control+F7" : "F7");
        if (!lines.length || session !== next || s.scrollTotal < total) {
            bookmarks.clear();
            controls.close();
        }
        else {
            const previousCount = bookmarks.size;
            for (const [row, text] of bookmarks) {
                const line = lines[row - start];
                if (!line || lineText(line) !== text)
                    bookmarks.delete(row);
            }
            if (!controls.panel.hidden && bookmarks.size !== previousCount)
                controls.updateList();
        }
        total = s.scrollTotal;
        session = next;
        // scrollEnd is exclusive. Clamp only when the selected row leaves the loaded window.
        if (!controls.panel.hidden)
            controls.refresh();
    }
    ConsoleReview.update = update;
})(ConsoleReview || (ConsoleReview = {}));
