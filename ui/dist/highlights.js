"use strict";
// A draft is local to the dialog. No Lua code or server commands are generated.
var Highlights;
(function (Highlights) {
    const get = (key) => document.getElementById("hl-" + key);
    const button = (key) => get(key);
    const dialog = document.getElementById("highlights");
    const launch = document.getElementById("highlights-open");
    const name = get("name");
    const enabled = get("enabled");
    const pattern = get("pattern");
    const group = get("group");
    const sample = get("sample");
    const message = get("message");
    let draft, selected;
    let generation = -1, pending = false, saved = "";
    let active = "";
    let confirmed;
    const isRule = (item) => "pattern" in item;
    const title = (item) => item.name.trim() || (isRule(item) ? item.pattern.split("\n")[0] || "New rule" : "Group " + item.id);
    const parent = (item) => isRule(item) ? draft.groups.find(g => g.id === item.group) : undefined;
    const effective = (item) => item.enabled && parent(item)?.enabled !== false;
    const modes = { contains: "Contains", word: "Whole word", prefix: "Starts with", suffix: "Ends with", exact: "Exact line", simple: "Simple regex", wildcard: "Wildcard line" };
    const flags = { caseSensitive: "Match case", firstOnly: "First match only", wholeLine: "Highlight entire line", bold: "Bold", italic: "Italic", underline: "Underline", strike: "Strikethrough" };
    const options = get("options");
    function selector(label, key, inherited) {
        const wrapper = document.createElement("label");
        wrapper.append(label);
        const select = document.createElement("select");
        select.id = "hl-" + key;
        select.add(new Option("Inherit · " + inherited, "inherit"));
        wrapper.append(select);
        options.append(wrapper);
        return select;
    }
    function settings(item) {
        options.replaceChildren();
        const inherited = HighlightPaint.resolve({}, parent(item)?.style);
        const style = item.style;
        const mode = selector("Match type", "mode", modes[inherited.mode]);
        for (const [key, label] of Object.entries(modes))
            mode.add(new Option(label, key));
        mode.value = style.mode ?? "inherit";
        mode.onchange = () => {
            if (mode.value === "inherit")
                delete style.mode;
            else
                style.mode = mode.value;
            preview();
        };
        for (const key of Object.keys(flags)) {
            const select = selector(flags[key], key, inherited[key] ? "On" : "Off");
            select.add(new Option("On", "true"));
            select.add(new Option("Off", "false"));
            select.value = String(style[key] ?? "inherit");
            select.onchange = () => {
                if (select.value === "inherit")
                    delete style[key];
                else
                    style[key] = select.value === "true";
                preview();
            };
        }
        for (const key of ["fg", "bg"]) {
            const label = key === "fg" ? "Text color" : "Background";
            const select = selector(label, key + "-mode", inherited[key] === "none" ? "Original" : inherited[key]);
            if (inherited[key] !== "none") {
                select.options[0].text = "Inherit";
                select.options[0].title = inherited[key];
            }
            select.add(new Option("Original", "none"));
            select.add(new Option("Custom", "custom"));
            const color = document.createElement("input");
            color.type = "color";
            color.id = "hl-" + key;
            color.setAttribute("aria-label", label + " picker");
            const wrap = document.createElement("div");
            wrap.className = "hl-color";
            select.replaceWith(wrap);
            wrap.append(select, color);
            const value = style[key];
            select.value = value === undefined ? "inherit" : value === "none" ? "none" : "custom";
            const actual = value ?? inherited[key];
            color.value = actual === "none" ? HighlightPaint.resolve({})[key] : actual;
            color.disabled = select.value !== "custom";
            color.title = color.value;
            select.onchange = color.oninput = () => {
                color.disabled = select.value !== "custom";
                if (select.value === "inherit") {
                    delete style[key];
                    color.value = inherited[key] === "none" ? HighlightPaint.resolve({})[key] : inherited[key];
                }
                else
                    style[key] = color.disabled ? "none" : color.value;
                color.title = color.value;
                preview();
            };
        }
    }
    function preview() {
        if (!selected)
            return;
        record();
        const item = selected;
        const rule = isRule(item) ? item : { ...item, pattern: "Example", group: null };
        const row = get("preview");
        const span = document.createElement("span");
        span.textContent = sample.value || rule.pattern.split("\n").find(Boolean) || "Example";
        row.replaceChildren(span);
        HighlightPaint.preview(row, rule, parent(item)?.style);
        const mode = HighlightPaint.resolve(item.style, parent(item)?.style).mode;
        get("note").textContent = isRule(item) && mode === "wildcard" ?
            (HighlightPaint.validWildcard(item.pattern) ? "Matches the entire line. Each * stands for zero or more characters." : "Enter one line with up to nine * wildcards.") :
            isRule(item) && mode === "simple" ?
                (HighlightPaint.simplePattern(item.pattern) ? "Use character classes, grouped alternatives and exact counts such as [0-9]{3}. Up to 16 paths and 16 dots or classes." : "Check the pattern and limits. Variable repeats, backreferences and lookarounds require a trigger.") :
                !effective(item) ? "Disabled. The preview still shows the chosen style." :
                    isRule(item) ? "One literal phrase per line. Unset options follow " + (parent(item) ? "the group." : "the defaults.") :
                        "Member rules inherit these settings unless they override them.";
    }
    const query = get("query");
    const collapsed = new Set();
    let icon;
    const undo = [], redo = [];
    let previous;
    let typing = null;
    const snapshot = () => ({
        data: JSON.stringify({ groups: draft.groups, rules: draft.rules }),
        rule: !!selected && isRule(selected), id: selected?.id
    });
    const tool = (id) => button("tool-" + id);
    function refreshTools() {
        if (!icon)
            return;
        const dirty = previous.data !== saved;
        tool("statistics").disabled = tool("import").disabled = pending;
        tool("activate").disabled = tool("delete").disabled = pending || !selected;
        icon(tool("activate"), "activate", selected?.enabled ? "Deactivate" : "Activate");
        tool("save").disabled = pending || launch.disabled || !dirty;
        tool("undo").disabled = pending || !undo.length;
        tool("redo").disabled = pending || !redo.length;
        for (const key of ["duplicate", "up", "down"])
            tool(key).disabled = pending || !selected || button(key).disabled;
        tool("add").disabled = pending || button("add-rule").disabled;
        tool("group").disabled = pending || button("add-group").disabled;
    }
    function record() {
        if (!icon)
            return;
        const next = snapshot();
        if (next.data !== previous.data) {
            const field = document.activeElement;
            const coalesce = field === name || field === pattern ? field : null;
            if (!coalesce || typing !== coalesce || previous.id !== next.id || previous.rule !== next.rule) {
                undo.push(previous);
                if (undo.length > 60)
                    undo.shift();
            }
            typing = coalesce;
            redo.length = 0;
            message.textContent = "Unsaved highlights. The first matching rule wins on overlapping text.";
        }
        previous = next;
        refreshTools();
    }
    function restore(from, to) {
        const state = from.pop();
        if (!state)
            return;
        to.push(previous);
        previous = state;
        typing = null;
        Object.assign(draft, JSON.parse(state.data));
        query.value = "";
        edit((state.rule ? draft.rules : draft.groups).find(item => item.id === state.id));
    }
    function statistics(editor) {
        // Share the automation report styling. These two toolbar actions are
        // mutually exclusive and each report exists only while it is open.
        const report = document.createElement("dialog");
        report.id = "ae-report";
        report.setAttribute("aria-labelledby", "hl-report-title");
        report.innerHTML = `
      <header><h2 id="hl-report-title">Highlight statistics</h2><button type="button" autofocus>Back</button></header>
      <p>Current draft, including unsaved edits and rules hidden by search.</p>
      <div><table aria-label="Rules by group">
        <thead><tr><th>Group</th><th>Rules</th><th>Ready</th><th>Off</th><th>Blocked</th><th>Empty</th></tr></thead>
        <tbody></tbody>
      </table></div>
      <p>Blocked rules are enabled in a disabled group. Empty counts every rule missing a phrase, including disabled rules.</p>
      <p id="hl-scope"></p>
      <section aria-label="Review highlights"></section>`;
        report.onkeydown = e => e.stopPropagation();
        report.oncancel = e => e.stopPropagation();
        report.onclose = () => report.remove();
        report.querySelector("button").onclick = () => report.close();
        const rows = report.querySelector("tbody");
        const review = report.querySelector("section");
        const empty = (rule) => !rule.pattern.split("\n").some(Boolean);
        const blocked = (rule) => rule.enabled && !effective(rule);
        const ready = (rule) => effective(rule) && !empty(rule);
        function row(label, rules) {
            const tr = rows.insertRow();
            const heading = document.createElement("th");
            heading.scope = "row";
            heading.textContent = label;
            heading.style.overflowWrap = "anywhere";
            tr.append(heading);
            for (const n of [rules.length, rules.filter(ready).length, rules.filter(r => !r.enabled).length,
                rules.filter(blocked).length, rules.filter(empty).length])
                tr.insertCell().textContent = String(n);
        }
        for (const g of draft.groups)
            row(title(g) + (g.enabled ? "" : " (off)"), draft.rules.filter(r => r.group === g.id));
        row("No group", draft.rules.filter(r => r.group === null));
        row("Total", draft.rules);
        const activeRules = draft.rules.filter(ready);
        const whole = activeRules.filter(r => {
            const style = HighlightPaint.resolve(r.style, parent(r)?.style);
            return style.wholeLine || style.mode === "wildcard";
        }).length;
        const phrases = activeRules.reduce((n, r) => n + new Set(r.pattern.split(/\r?\n/).filter(Boolean)).size, 0);
        report.querySelector("#hl-scope").textContent =
            "Groups · " + draft.groups.length + " (" + draft.groups.filter(g => !g.enabled).length + " off)" +
                " · Ready phrases · " + phrases + " · Whole line · " + whole + " · Matched text · " + (activeRules.length - whole);
        function link(label, item) {
            const button = document.createElement("button");
            button.textContent = label;
            button.onclick = () => {
                report.close();
                query.value = "";
                edit(item);
                (isRule(item) ? pattern : enabled).focus();
            };
            const line = document.createElement("div");
            line.append(button);
            review.append(line);
        }
        draft.rules.forEach((rule, i) => {
            const label = "#" + (i + 1) + " " + title(rule);
            if (empty(rule))
                link("Missing phrase · " + label, rule);
            if (blocked(rule)) {
                const owner = parent(rule);
                link(label + " · Open disabled group " + title(owner), owner);
            }
        });
        editor.append(report);
        report.showModal();
    }
    function readBundle(text) {
        function check(ok, reason) {
            if (!ok)
                throw Error(reason);
        }
        function object(value, keys) {
            check(value && typeof value === "object" && !Array.isArray(value) &&
                Object.keys(value).every(k => keys.includes(k)), "Unexpected field or object type.");
        }
        check(new TextEncoder().encode(text).length <= 524288, "Choose up to 512 KiB of JSON.");
        const data = JSON.parse(text);
        object(data, ["format", "groups", "rules"]);
        check(data.format === "mist-highlights-1" && Array.isArray(data.groups) && Array.isArray(data.rules), "Expected a M*st highlights export.");
        check(data.groups.length <= 32 && data.rules.length <= HighlightPaint.maxRules &&
            data.groups.length + data.rules.length > 0, "Empty file or too many highlights.");
        const common = ["id", "name", "enabled", "style"];
        function item(value, rule, seen) {
            object(value, rule ? [...common, "group", "pattern"] : common);
            const { id, name, enabled, style } = value;
            check(typeof id === "number" && Number.isInteger(id) && id >= 0 && id <= 0xffffffff && !seen.has(id), "Invalid or duplicate ID.");
            seen.add(id);
            check(typeof enabled === "boolean" && typeof name === "string" && Array.from(name).length <= 80 &&
                !/[\x00-\x1f\x7f-\x9f\ud800-\udfff]/u.test(name), "Invalid name or enabled setting.");
            object(style, ["mode", "fg", "bg", ...Object.keys(flags)]);
            for (const [key, v] of Object.entries(style)) {
                check(key === "mode" ? typeof v === "string" && Object.hasOwn(modes, v) :
                    key === "fg" || key === "bg" ? typeof v === "string" && /^(none|#[a-fA-F0-9]{6})$/.test(v) :
                        typeof v === "boolean", "Invalid style setting.");
            }
            return { id, name, enabled, style };
        }
        const groupIds = new Set(), ruleIds = new Set();
        const groups = data.groups.map(g => item(g, false, groupIds));
        const rules = data.rules.map(r => {
            const base = item(r, true, ruleIds);
            const { group, pattern } = r;
            const owner = groups.find(g => g.id === group);
            check(group === null || owner, "Missing group.");
            check(typeof pattern === "string" && Array.from(pattern).length <= 512 && /[^\n]/.test(pattern) &&
                !/[\x00-\x08\x0b-\x1f\x7f-\x9f\ud800-\udfff]/u.test(pattern), "Invalid match text.");
            const mode = HighlightPaint.resolve(base.style, owner?.style).mode;
            if (mode === "simple")
                check(HighlightPaint.simplePattern(pattern), "Unsupported simple regex.");
            if (mode === "wildcard")
                check(HighlightPaint.validWildcard(pattern), "Unsupported wildcard.");
            return { ...base, pattern, group };
        });
        return { groups, rules };
    }
    function appendBundle(batch) {
        if (draft.groups.length + batch.groups.length > 32 || draft.rules.length + batch.rules.length > HighlightPaint.maxRules)
            throw Error("Not enough room for this import.");
        function allocator(items) {
            const used = new Set(items.map(item => item.id));
            let next = 1;
            return () => { while (used.has(next))
                next++; return next++; };
        }
        const groupId = allocator(draft.groups), ruleId = allocator(draft.rules);
        const ids = new Map(batch.groups.map(g => [g.id, groupId()]));
        const groups = batch.groups.map(g => ({ ...g, id: ids.get(g.id) }));
        const rules = batch.rules.map(r => ({ ...r, id: ruleId(), group: r.group === null ? null : ids.get(r.group) }));
        const next = { ...draft, groups: draft.groups.concat(groups), rules: draft.rules.concat(rules) };
        if (new TextEncoder().encode(JSON.stringify({ generation, highlights: next })).length > 524288)
            throw Error("Combined highlights exceed the 512 KiB save limit.");
        draft = next;
        typing = null;
        query.value = "";
        edit(groups[0] ?? rules[0]);
        message.textContent = "Added " + groups.length + " groups and " + rules.length + " rules. Review before saving.";
    }
    function transfer(editor) {
        if (pending || launch.disabled)
            return;
        const box = document.createElement("dialog");
        box.id = "ae-report";
        box.setAttribute("aria-labelledby", "hl-transfer-title");
        box.innerHTML = `
      <header><h2 id="hl-transfer-title">Share highlights</h2><button autofocus>Back</button></header>
      <p>Export includes the current draft, even rules hidden by search. Check names and phrases for private information before sharing.</p>
      <section><div><button id="hl-export">Show draft JSON</button><button id="hl-download">Download JSON</button></div></section>
      <p>Choose a file or paste JSON. Import appends copies with their enabled settings. Save and apply separately after review.</p>
      <input type="file" aria-label="Highlights file" accept=".json,application/json">
      <p><textarea rows="7" aria-label="Highlights JSON" spellcheck="false" maxlength="524288"></textarea></p>
      <button id="hl-append">Add to draft</button>
      <p role="status"></p>`;
        const file = box.querySelector("input");
        const area = box.querySelector("textarea");
        const status = box.querySelector('[role="status"]');
        const add = box.querySelector("#hl-append");
        let serial = 0, draftPreview = false;
        box.onkeydown = e => e.stopPropagation();
        box.oncancel = e => e.stopPropagation();
        box.onclose = () => box.remove();
        box.querySelector("button").onclick = () => box.close();
        function error(e) {
            status.textContent = e instanceof SyntaxError ? "Invalid JSON." : e instanceof Error ? e.message : "Could not read highlights.";
        }
        function show(download) {
            if (launch.disabled || pending)
                return;
            try {
                const text = JSON.stringify({ format: "mist-highlights-1", groups: draft.groups, rules: draft.rules });
                readBundle(text);
                if (download) {
                    const link = document.createElement("a");
                    link.href = URL.createObjectURL(new Blob([text], { type: "application/json" }));
                    link.download = "mist-highlights.json";
                    link.click();
                    setTimeout(() => URL.revokeObjectURL(link.href), 30000);
                }
                else {
                    serial++;
                    file.value = "";
                    area.value = text;
                    area.focus();
                    area.select();
                    draftPreview = true;
                    add.disabled = true;
                    status.textContent = "Draft selected. Copy with Ctrl+C.";
                }
            }
            catch (e) {
                error(e);
            }
        }
        box.querySelector("#hl-export").onclick = () => show(false);
        box.querySelector("#hl-download").onclick = () => show(true);
        add.disabled = true;
        area.oninput = () => { serial++; draftPreview = false; file.value = ""; status.textContent = ""; add.disabled = !area.value.trim(); };
        file.onchange = async () => {
            const chosen = file.files?.[0];
            if (!chosen)
                return;
            const token = ++serial;
            add.disabled = true;
            try {
                if (chosen.size > 524288)
                    throw Error("Choose a file up to 512 KiB.");
                const bytes = await chosen.arrayBuffer();
                if (token !== serial || !box.open || launch.disabled)
                    return;
                const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
                readBundle(text);
                area.value = text;
                draftPreview = false;
                status.textContent = "";
                add.disabled = false;
            }
            catch (e) {
                if (token !== serial || !box.open)
                    return;
                file.value = "";
                add.disabled = draftPreview || !area.value.trim();
                error(e);
            }
        };
        add.onclick = () => {
            if (launch.disabled || pending || !box.open)
                return;
            try {
                appendBundle(readBundle(area.value));
                box.close();
            }
            catch (e) {
                error(e);
            }
        };
        editor.append(box);
        box.showModal();
    }
    function mount(host, paint) {
        icon = paint;
        undo.length = redo.length = 0;
        typing = null;
        collapsed.clear();
        selected = undefined;
        previous = snapshot();
        const editor = host.closest("#automation-editor");
        const share = document.createElement("button");
        share.id = "hl-share";
        share.textContent = "Share…";
        share.title = "Share highlights · import or export JSON";
        share.onclick = () => transfer(editor);
        const searchBar = document.createElement("div");
        searchBar.style.cssText = "display:flex;gap:4px";
        query.replaceWith(searchBar);
        searchBar.append(query, share);
        const tools = editor.querySelector("#ae-tools");
        editor.querySelector("#ae-footer").prepend(message);
        get("edit").append(get("example"));
        query.hidden = get("help").hidden = false;
        query.value = "";
        const actions = [
            ["activate", "Activate", () => enabled.click()],
            ["save", "Save and apply", () => button("save").click()],
            ["undo", "Undo", () => restore(undo, redo)],
            ["redo", "Redo", () => restore(redo, undo)],
            ["add", "New rule", () => button("add-rule").click()],
            ["group", "New group", () => button("add-group").click()],
            ["delete", "Delete", () => button("delete").click()],
            ["duplicate", "Duplicate", () => button("duplicate").click()],
            ["up", "Move up", () => button("up").click()],
            ["down", "Move down", () => button("down").click()],
            ["import", "Import XML", () => editor.querySelector("#ae-import").click()],
            ["help", "Help", () => {
                    const help = get("help");
                    help.hidden = !help.hidden;
                    tool("help").setAttribute("aria-expanded", String(!help.hidden));
                    if (!help.hidden)
                        get("edit").scrollTop = 0;
                }],
            ["statistics", "Statistics", () => statistics(editor)]
        ];
        const controls = actions.map(([key, label, action]) => {
            const control = document.createElement("button");
            control.id = "hl-tool-" + key;
            paint(control, key, label);
            control.onclick = action;
            tools.append(control);
            return control;
        });
        tool("save").title = "Save highlights only (Ctrl+S)";
        tool("help").setAttribute("aria-expanded", "true");
        tool("help").setAttribute("aria-controls", "hl-help");
        button("dismiss").onclick = () => tool("help").click();
        return () => {
            editor.querySelector("#ae-report")?.close();
            searchBar.replaceWith(query);
            icon = undefined;
            for (const control of controls)
                control.remove();
            dialog.querySelector(".hl-foot").prepend(message);
            query.after(get("example"));
            query.hidden = get("help").hidden = true;
            query.value = "";
            undo.length = redo.length = 0;
        };
    }
    function tree(list) {
        const heading = document.createElement("h3");
        heading.textContent = "Highlights";
        list.append(heading);
        const term = query.value.trim().toLowerCase();
        const matches = (item) => [title(item), isRule(item) ? item.pattern : ""].some(s => s.toLowerCase().includes(term));
        function row(item) {
            const entry = document.createElement("button");
            const marker = document.createElement("span");
            marker.setAttribute("aria-hidden", "true");
            marker.textContent = !isRule(item) ? "▰" : effective(item) ? "●" : "○";
            entry.append(marker, title(item));
            entry.title = title(item) + (effective(item) ? " (enabled)" : " (disabled)");
            if (isRule(item)) {
                const rank = document.createElement("small");
                rank.textContent = "#" + (draft.rules.indexOf(item) + 1);
                rank.title = "Match priority";
                entry.title += " · Priority " + rank.textContent;
                entry.prepend(rank);
            }
            entry.classList.toggle("ae-off", !effective(item));
            if (item === selected)
                entry.setAttribute("aria-current", "true");
            entry.onclick = e => { e.preventDefault(); edit(item); };
            return entry;
        }
        for (const owner of draft.groups) {
            const children = draft.rules.filter(r => r.group === owner.id && (matches(owner) || matches(r)));
            if (!children.length) {
                if (matches(owner))
                    list.append(row(owner));
                continue;
            }
            const branch = document.createElement("details");
            const summary = document.createElement("summary");
            summary.append(row(owner));
            branch.append(summary, ...children.map(row));
            branch.open = !!term || !collapsed.has(owner.id);
            branch.ontoggle = () => {
                if (term || !branch.isConnected)
                    return;
                if (branch.open)
                    collapsed.delete(owner.id);
                else
                    collapsed.add(owner.id);
            };
            list.append(branch);
        }
        for (const rule of draft.rules)
            if (rule.group === null && matches(rule))
                list.append(row(rule));
        if (term && list.childElementCount === 1) {
            const empty = document.createElement("p");
            empty.textContent = "No matching highlights";
            list.append(empty);
        }
    }
    query.oninput = library;
    query.onkeydown = e => {
        if (e.key === "Escape" && query.value) {
            query.value = "";
            library();
        }
        else if (e.key === "Enter")
            get("list").querySelector("button")?.click();
        else
            return;
        e.preventDefault();
    };
    dialog.addEventListener("focusout", () => { typing = null; });
    function library() {
        const list = get("list");
        list.replaceChildren();
        if (icon)
            tree(list);
        else
            for (const [label, items] of [["Groups", draft.groups], ["Rules", draft.rules]]) {
                const heading = document.createElement("h3");
                heading.textContent = label + " · " + items.length;
                list.append(heading);
                for (const item of items) {
                    const entry = document.createElement("button");
                    entry.setAttribute("aria-pressed", String(item === selected));
                    const owner = parent(item);
                    entry.title = title(item) + (owner ? " · " + title(owner) : "");
                    if (!effective(item) || owner) {
                        const tag = document.createElement("small");
                        tag.textContent = effective(item) && owner ? title(owner) : "Off";
                        entry.append(tag);
                    }
                    entry.append(title(item));
                    entry.onclick = () => edit(item);
                    list.append(entry);
                }
            }
        button("add-rule").disabled = draft.rules.length >= HighlightPaint.maxRules;
        button("add-group").disabled = draft.groups.length >= 32;
    }
    function edit(item) {
        selected = item;
        const owner = item && parent(item);
        if (owner)
            collapsed.delete(owner.id);
        library();
        if (icon) {
            get("list").querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" });
            get("empty").textContent = "Create a new highlight rule or a group to get started.";
        }
        else
            get("empty").textContent = "Select text in a console and right-click to add a highlight, or create a rule here.";
        message.textContent = "First matching rule wins on overlapping text.";
        get("empty").hidden = !!item;
        get("fields").hidden = get("example").hidden = !item;
        if (!item) {
            record();
            return;
        }
        get("edit").scrollTop = 0;
        const rule = isRule(item);
        get("kind").textContent = rule ? "Highlight rule" : "Group defaults";
        get("members").hidden = rule;
        if (!rule) {
            const members = draft.rules.filter(r => r.group === item.id);
            const n = members.length;
            get("count").textContent = n + (n === 1 ? " rule" : " rules") + " · " + members.filter(r => r.enabled).length + " enabled";
            button("first").disabled = members.every((r, i) => r === draft.rules[i]);
            button("last").disabled = members.every((r, i) => r === draft.rules[draft.rules.length - n + i]);
            button("remove-group").disabled = !n;
        }
        name.value = item.name;
        enabled.checked = item.enabled;
        pattern.value = rule ? item.pattern : "";
        sample.value = "";
        get("membership").hidden = get("text").hidden = !rule;
        group.replaceChildren(new Option("No group", ""));
        for (const g of draft.groups)
            group.add(new Option(title(g), String(g.id)));
        group.value = rule && item.group !== null ? String(item.group) : "";
        const items = rule ? draft.rules : draft.groups;
        button("up").disabled = items[0] === item;
        button("down").disabled = items.at(-1) === item;
        button("duplicate").disabled = items.length >= (rule ? HighlightPaint.maxRules : 32);
        settings(item);
        preview();
    }
    function add(rule, text = "", copy) {
        const items = rule ? draft.rules : draft.groups;
        if (items.length >= (rule ? HighlightPaint.maxRules : 32)) {
            message.textContent = "Limit reached. Remove an item first.";
            return;
        }
        let id = 1;
        while (items.some(it => it.id === id))
            id++;
        const base = { id, name: "", style: {}, enabled: true };
        const item = copy ? { ...structuredClone(copy), id, name: Array.from(title(copy)).slice(0, 75).join("") + " copy" } :
            rule ? { ...base, group: selected && !isRule(selected) ? selected.id : null, pattern: text } : base;
        query.value = "";
        items.push(item);
        edit(item);
        (rule && !text && !copy ? pattern : name).focus();
    }
    // Matching priority belongs to the global rule list, independent of
    // folder order. Preserve relative priority inside both partitions.
    for (const side of ["first", "last", "remove-group"]) {
        button(side).onclick = () => {
            if (!selected || isRule(selected) || pending)
                return;
            const owner = selected;
            const members = draft.rules.filter(r => r.group === owner.id);
            const others = draft.rules.filter(r => r.group !== owner.id);
            if (side === "remove-group") {
                const count = members.length;
                if (!confirm("Delete “" + title(owner) + "” and all " + count + (count === 1 ? " rule" : " rules") + " in it, including any hidden by search?"))
                    return;
                draft.rules = others;
                draft.groups.splice(draft.groups.indexOf(owner), 1);
                collapsed.delete(owner.id);
                query.value = "";
                edit(draft.groups[0] ?? others[0]);
            }
            else {
                draft.rules = side === "first" ? members.concat(others) : others.concat(members);
                edit(owner);
            }
        };
    }
    name.oninput = () => { if (selected) {
        selected.name = name.value;
        library();
        record();
    } };
    enabled.onchange = () => { if (selected) {
        selected.enabled = enabled.checked;
        library();
        preview();
    } };
    pattern.oninput = () => { if (selected && isRule(selected)) {
        selected.pattern = pattern.value;
        library();
        preview();
    } };
    group.onchange = () => {
        if (!selected || !isRule(selected))
            return;
        selected.group = group.value === "" ? null : Number(group.value);
        if (selected.group !== null)
            collapsed.delete(selected.group);
        library();
        settings(selected);
        preview();
    };
    sample.oninput = preview;
    button("add-group").onclick = () => add(false);
    button("add-rule").onclick = () => add(true);
    button("duplicate").onclick = () => { if (selected)
        add(isRule(selected), "", selected); };
    button("reset").onclick = () => { if (selected) {
        selected.style = {};
        settings(selected);
        preview();
    } };
    for (const [id, offset] of [["up", -1], ["down", 1], ["delete", 0]]) {
        button(id).onclick = () => {
            if (!selected)
                return;
            const item = selected;
            const items = isRule(item) ? draft.rules : draft.groups;
            const index = items.indexOf(item);
            if (!offset && !isRule(item)) {
                const children = draft.rules.filter(r => r.group === item.id);
                if (children.length && !confirm("Delete this group? Its rules will keep their current settings without a group."))
                    return;
                for (const r of children) {
                    r.enabled = effective(r);
                    r.style = { ...item.style, ...r.style };
                    r.group = null;
                }
            }
            items.splice(index, 1);
            if (offset)
                items.splice(index + offset, 0, item);
            edit(offset ? item : items[index] ?? items[index - 1] ?? draft.rules[0] ?? draft.groups[0]);
        };
    }
    // The connected editor borrows this same panel. Its profile revision and
    // save transaction remain independent of any open automation draft.
    let leaveEditor;
    function importColours(rows, fallback) {
        if (!icon || pending || !dialog.open || launch.disabled || !rows.length)
            return "Highlights unavailable.";
        const folderKey = (row) => row.folder?.trim() || "";
        const keys = new Set(rows.map(folderKey));
        if (draft.groups.length + keys.size > 32 || draft.rules.length + rows.length > HighlightPaint.maxRules)
            return "Not enough space. Select fewer rules or remove unused groups or rules.";
        if (rows.some(r => r.mode === "wildcard" ? !HighlightPaint.validWildcard(r.pattern) : !HighlightPaint.simplePattern(r.pattern)))
            return "Unsupported highlight pattern.";
        const folders = new Map();
        const names = new Set();
        let group = 1, id = 1;
        for (const key of keys) {
            const name = Array.from(key || fallback).slice(0, 80).join("").trimEnd();
            if (names.has(name))
                return "Imported group names overlap within 80 characters. Rename them or import without groups.";
            names.add(name);
            while (draft.groups.some(g => g.id === group))
                group++;
            folders.set(key, { id: group++, name, enabled: true, style: {} });
        }
        const used = new Set(draft.rules.map(r => r.id));
        for (const folder of folders.values()) {
            draft.groups.push(folder);
            collapsed.add(folder.id);
        }
        for (const row of rows) {
            while (used.has(id))
                id++;
            const { name, enabled, pattern, folder, ...style } = row;
            draft.rules.push({ group: folders.get(folder?.trim() || "").id, id: id++, name: Array.from(name).slice(0, 80).join(""), enabled, pattern, style });
        }
        query.value = "";
        edit(folders.get(folderKey(rows[0])));
        message.textContent = "Added " + rows.length + " highlights. Save to apply them.";
        return "";
    }
    Highlights.importColours = importColours;
    function finish() {
        dialog.close();
        if (leaveEditor) {
            document.body.append(dialog);
            const leave = leaveEditor;
            leaveEditor = undefined;
            leave();
        }
    }
    function open(text, host, leave, paint) {
        if (!current?.highlights || launch.disabled || pending || dialog.open)
            return;
        draft = structuredClone(confirmed ?? current.highlights);
        saved = snapshot().data;
        generation = current.profileGeneration;
        get("profile").textContent = current.profile;
        if (host && leave && paint) {
            const unmount = mount(host, paint);
            leaveEditor = () => { unmount(); leave(); };
            host.append(dialog);
            dialog.show();
        }
        else
            dialog.showModal();
        edit(text === undefined ? draft.rules[0] ?? draft.groups[0] : undefined);
        if (text !== undefined) {
            if (Array.from(text).length > 512) {
                add(true);
                message.textContent = "Selection exceeds 512 characters. Enter a shorter phrase.";
            }
            else
                add(true, text);
        }
    }
    Highlights.open = open;
    launch.onclick = () => open();
    function cancel() {
        if (pending || (saved !== snapshot().data && !confirm("Discard unsaved highlight changes?")))
            return false;
        finish();
        return true;
    }
    Highlights.cancel = cancel;
    button("close").onclick = button("cancel").onclick = cancel;
    dialog.oncancel = e => { e.preventDefault(); cancel(); };
    button("save").onclick = async () => {
        if (pending || !dialog.open || launch.disabled)
            return;
        const empty = draft.rules.find(r => !r.pattern.split("\n").some(Boolean));
        if (empty) {
            edit(empty);
            message.textContent = "Enter text to match or delete the empty rule.";
            pattern.focus();
            return;
        }
        const bad = draft.rules.find(r => {
            const mode = HighlightPaint.resolve(r.style, parent(r)?.style).mode;
            return mode === "wildcard" ? !HighlightPaint.validWildcard(r.pattern) : mode === "simple" && !HighlightPaint.simplePattern(r.pattern);
        });
        if (bad) {
            edit(bad);
            message.textContent = "Unsupported highlight pattern. Edit the pattern before saving.";
            pattern.focus();
            return;
        }
        const body = JSON.stringify({ generation, highlights: draft });
        if (new TextEncoder().encode(body).length > 512 * 1024) {
            message.textContent = "Highlights exceed the 512 KiB save limit. Remove some rules or shorten their patterns.";
            return;
        }
        pending = true;
        refreshTools();
        message.textContent = "Saving…";
        dialog.inert = true;
        try {
            const result = await fetch("/display", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body, signal: AbortSignal.timeout(6000) });
            if (!result.ok)
                throw Error();
            if (dialog.open) {
                // The POST can complete before the next /state poll. A second
                // right-click must already see newly saved groups and rules.
                confirmed = structuredClone({ ...draft, revision: draft.revision + 1 });
                if (current)
                    update(current);
                if (leaveEditor) {
                    draft.revision = confirmed?.revision ?? draft.revision + 1;
                    saved = snapshot().data;
                    typing = null;
                    message.textContent = "Highlights saved.";
                }
                else
                    finish();
            }
        }
        catch {
            message.textContent = "Could not confirm the save. Check the profile file and reopen Highlights before retrying.";
        }
        finally {
            dialog.inert = false;
            pending = false;
            refreshTools();
        }
    };
    function update(s) {
        launch.disabled = !s.highlights || s.secret || !s.connected || !!s.replay;
        if (dialog.open && (s.secret || generation !== s.profileGeneration))
            finish();
        const tab = document.getElementById("ae-highlights");
        if (tab)
            tab.disabled = launch.disabled;
        button("save").disabled = launch.disabled;
        if (confirmed && (s.profileGeneration !== generation || !s.highlights || s.highlights.revision >= confirmed.revision))
            confirmed = undefined;
        const settings = confirmed ?? s.highlights;
        const key = s.profileGeneration + "/" + (settings?.revision ?? "-");
        if (key === active)
            return;
        active = key;
        HighlightPaint.configure(settings ?? null);
        for (const row of OwnWindow.queryAll("#log > div,#tail > div,.miniconsole > div"))
            HighlightPaint.paint(row);
        if (!findPanel.hidden)
            searchLog();
    }
    Highlights.update = update;
})(Highlights || (Highlights = {}));
