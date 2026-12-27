"use strict";
// Inspect the last recognized room fields without exposing raw protocol traffic.
var RoomInspector;
(function (RoomInspector) {
    const open = document.getElementById("room-inspect");
    const dialog = document.getElementById("room-inspector");
    const local = document.getElementById("room-local");
    const fields = document.getElementById("room-fields");
    const pause = document.getElementById("room-freeze");
    const compare = document.createElement("button");
    compare.type = "button";
    compare.id = "room-compare";
    compare.textContent = "Compare with live";
    compare.hidden = true;
    pause.after(compare);
    const search = document.createElement("input");
    search.type = "search";
    search.id = "room-filter";
    search.autocomplete = "off";
    search.spellcheck = false;
    search.placeholder = "Property, source or value";
    const label = document.createElement("label");
    label.append("Filter fields ", search);
    const preview = document.createElement("button");
    preview.type = "button";
    preview.id = "room-preview";
    preview.textContent = "Preview sources";
    preview.setAttribute("aria-pressed", "false");
    const issues = document.createElement("input");
    issues.id = "room-source-issues";
    issues.type = "checkbox";
    issues.onchange = () => { last = ""; render(); };
    const issueLabel = document.createElement("label");
    issueLabel.hidden = true;
    issueLabel.append(issues, " Only source issues");
    const clear = document.createElement("button");
    clear.type = "button";
    clear.textContent = "Reset sources";
    clear.hidden = true;
    const save = document.createElement("button");
    save.type = "button";
    save.id = "room-save";
    save.textContent = "Save sources";
    save.hidden = true;
    const hint = document.createElement("p");
    hint.hidden = true;
    hint.setAttribute("role", "status");
    const terrain = document.createElement("input");
    terrain.type = "checkbox";
    terrain.id = "room-live-terrain";
    const toggle = document.createElement("label");
    toggle.hidden = true;
    toggle.append(terrain, " Use live terrain in 3D");
    const scene = document.createElement("input");
    scene.type = "checkbox";
    scene.id = "room-live-scene";
    const sceneToggle = document.createElement("label");
    sceneToggle.hidden = true;
    sceneToggle.append(scene, " Use game lighting and weather on 3D tiles");
    const counts = document.createElement("input");
    counts.type = "checkbox";
    counts.id = "room-live-counts";
    const countsToggle = document.createElement("label");
    countsToggle.hidden = true;
    countsToggle.append(counts, " Show player and NPC counts in 3D");
    counts.onchange = scene.onchange = terrain.onchange = dirty;
    const guidance = "Missing sources stay blank. Live settings require a matching Room ID from the same feed. Saved kits take priority. Your map stays unchanged.";
    let saved;
    let pending = false;
    let version = 0;
    function dirty() {
        hint.textContent = saved ? guidance : "Preview only. Saving unavailable for this profile.";
        save.disabled = pending || !saved || (terrain.checked === !!saved.liveTerrain && scene.checked === !!saved.liveScene && counts.checked === !!saved.liveCounts && choices.size === Object.keys(saved.choices).length &&
            Object.entries(saved.choices).every(([key, path]) => choices.get(key) === path));
    }
    save.onclick = async () => {
        if (!saved || save.disabled || !dialog.open || !connected || current?.secret || current?.profileGeneration !== generation)
            return;
        const token = version;
        const sources = { revision: saved.revision, ...(terrain.checked ? { liveTerrain: true } : {}), ...(scene.checked ? { liveScene: true } : {}), ...(counts.checked ? { liveCounts: true } : {}), choices: Object.fromEntries(choices) };
        pending = true;
        save.disabled = true;
        hint.textContent = "Saving…";
        try {
            const result = await fetch("/display", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ generation, sources }), signal: AbortSignal.timeout(6000) });
            if (!result.ok)
                throw Error();
            if (token !== version || !dialog.open)
                return;
            saved = { ...sources, revision: sources.revision + 1 };
            pending = false;
            dirty();
            if (save.disabled)
                hint.textContent = "Source choices saved for this profile. Your map stays unchanged.";
        }
        catch {
            if (token !== version || !dialog.open)
                return;
            pending = false;
            dirty();
            hint.textContent = "Save unconfirmed. Reopen the inspector to check your sources.";
        }
    };
    fields.before(label, " ", preview, " ", issueLabel, " ", clear, " ", toggle, " ", sceneToggle, " ", countsToggle, " ", save, hint);
    const choices = new Map();
    let frozen;
    let comparing = false, last = "", generation = -1;
    function snapshot() {
        const chart = current?.map;
        const here = chart?.rooms.find(room => room.current);
        const summary = here && chart ? "Local map · #" + here.id + " " + here.name + " · " + chart.area +
            " · Z " + chart.z + " · Environment " + here.environment : "No local room selected";
        return { localId: here?.id, summary, data: current?.roomData ?? { gmcp: [], msdp: [] } };
    }
    // Match exact source paths within one protocol. Multiple paths can share a property.
    function differences(before, live) {
        const remaining = new Map(before.map(row => [row.path, row]));
        const changes = [];
        for (const row of live) {
            const old = remaining.get(row.path);
            remaining.delete(row.path);
            if (old?.value !== row.value) {
                changes.push([old ? "Changed" : "Added", row.field, old?.value ?? "—", row.value, row.path]);
            }
        }
        for (const row of remaining.values())
            changes.push(["Removed", row.field, row.value, "—", row.path]);
        return changes;
    }
    // A source includes its protocol. Never silently substitute another feed
    // when the chosen path disappears or changes case.
    function sources(data) {
        const result = new Map();
        for (const protocol of ["gmcp", "msdp"]) {
            for (const row of data[protocol]) {
                const paths = result.get(row.field) ?? new Map();
                paths.set(protocol.toUpperCase() + " · " + row.path, row.value);
                result.set(row.field, paths);
            }
        }
        return result;
    }
    function previewSources(data, query, localId) {
        const before = comparing && frozen ? sources(frozen.data) : new Map();
        const now = sources(data);
        const properties = new Set([...before.keys(), ...now.keys(), ...choices.keys()]);
        // Compare exact paths across snapshots. A path found only in the frozen
        // sample cannot supply a live value, even if the property still exists.
        function candidates(property) {
            const paths = new Set([...(before.get(property)?.keys() ?? []), ...(now.get(property)?.keys() ?? [])]);
            const chosen = choices.get(property);
            if (chosen)
                paths.add(chosen);
            return [...paths];
        }
        function selected(property, paths) {
            return choices.get(property) ?? (paths.length === 1 ? paths[0] : "");
        }
        const idPath = selected("Room ID", candidates("Room ID"));
        const id = now.get("Room ID")?.get(idPath);
        const sample = comparing ? "live sample" : frozen ? "frozen sample" : "sample";
        function issue(property, path) {
            if (!path)
                return "Multiple sources. Choose a path.";
            if (!now.get(property)?.has(path))
                return "Source missing from the " + sample + ".";
            if (property === "Room ID") {
                if (localId === undefined)
                    return "No local room to compare.";
                if (id !== String(localId))
                    return "Does not match local room #" + localId + ".";
            }
            else if (["Terrain", "Lighting", "Weather", "Players", "NPCs"].includes(property)) {
                if (!id)
                    return "Live 3D needs a Room ID from this feed.";
                if (idPath.split(" · ")[0] !== path.split(" · ")[0])
                    return "Different feed from Room ID. Live 3D skips this value.";
            }
            return "";
        }
        const table = document.createElement("table");
        table.createCaption().textContent = comparing ? "Source preview · frozen and live" : "Source preview";
        const heading = table.createTHead().insertRow();
        for (const name of comparing ? ["Property", "Frozen", "Live", "Source"] : ["Property", "Value", "Source"]) {
            const th = document.createElement("th");
            th.scope = "col";
            th.textContent = name;
            heading.append(th);
        }
        const body = table.createTBody();
        for (const property of properties) {
            const old = before.get(property), current = now.get(property);
            const paths = candidates(property);
            const path = selected(property, paths);
            const message = issue(property, path);
            if (issues.checked && !message)
                continue;
            const values = [...(old?.values() ?? []), ...(current?.values() ?? [])];
            if (![property, ...paths, ...values].some(item => item.toLowerCase().includes(query)))
                continue;
            const select = document.createElement("select");
            select.setAttribute("aria-label", property + " source");
            select.style.maxWidth = "100%";
            const single = paths.length === 1 ? paths[0] : "";
            select.add(new Option(single ? "Auto · " + single : "Choose source…", ""));
            for (const path of paths)
                select.add(new Option(path, path));
            select.value = choices.get(property) ?? "";
            const row = body.insertRow();
            row.insertCell().textContent = property;
            const prior = comparing ? row.insertCell() : null;
            const value = row.insertCell();
            const source = row.insertCell();
            source.append(select);
            if (message) {
                const note = document.createElement("small");
                note.textContent = message;
                note.id = "room-issue-" + row.rowIndex;
                select.setAttribute("aria-describedby", note.id);
                source.append(document.createElement("br"), note);
            }
            if (prior)
                prior.textContent = old?.get(path) ?? "—";
            value.textContent = current?.get(path) ?? "—";
            select.title = path;
            select.onchange = () => {
                if (select.value)
                    choices.set(property, select.value);
                else
                    choices.delete(property);
                dirty();
                last = "";
                render();
                if (!fields.contains(document.activeElement))
                    issues.focus({ preventScroll: true });
            };
        }
        clear.disabled = !choices.size;
        if (body.rows.length)
            fields.append(table);
        else
            fields.textContent = issues.checked && properties.size ? "No source issues match this filter." : properties.size ? "No fields match this filter." : "No sources available.";
    }
    function render() {
        if (!dialog.open)
            return;
        const { localId, summary, data } = frozen && !comparing ? frozen : snapshot();
        const query = search.value.trim().toLowerCase();
        const key = JSON.stringify([summary, data, query, comparing]);
        if (key === last)
            return;
        last = key;
        local.textContent = comparing ? "Live · " + summary : summary;
        const focused = fields.contains(document.activeElement) ? document.activeElement?.getAttribute("aria-label") : null;
        fields.replaceChildren();
        if (!hint.hidden) {
            previewSources(data, query, localId);
            if (focused)
                Array.from(fields.querySelectorAll("select")).find(el => el.getAttribute("aria-label") === focused)?.focus({ preventScroll: true });
            return;
        }
        let total = 0;
        for (const protocol of ["gmcp", "msdp"]) {
            const rows = comparing && frozen ? differences(frozen.data[protocol], data[protocol]) :
                data[protocol].map(row => [row.field, row.value, row.path]);
            total += rows.length;
            const matches = rows.filter(row => row.some(cell => cell.toLowerCase().includes(query)));
            if (!matches.length)
                continue;
            const table = document.createElement("table");
            table.createCaption().textContent = protocol.toUpperCase();
            const heading = table.createTHead().insertRow();
            const labels = comparing ? ["Change", "Property", "Frozen", "Live", "Source field"] : ["Property", "Value", "Source field"];
            for (const label of labels) {
                const th = document.createElement("th");
                th.scope = "col";
                th.textContent = label;
                heading.append(th);
            }
            const body = table.createTBody();
            for (const row of matches) {
                const tr = body.insertRow();
                for (const text of row)
                    tr.insertCell().textContent = text;
            }
            fields.append(table);
        }
        if (!fields.childElementCount) {
            fields.textContent = total ? "No fields match this filter." : comparing ? "No changes since freeze." :
                frozen ? "No fields were frozen. Resume live data to see updates." :
                    "Waiting for room data. Try looking around or moving. Some games require you to enable the room feed.";
        }
    }
    function freeze(value) {
        frozen = value ? structuredClone(snapshot()) : undefined;
        comparing = false;
        compare.hidden = !value;
        compare.textContent = "Compare with live";
        pause.textContent = value ? "Resume live data" : "Freeze values";
        pause.setAttribute("aria-pressed", String(value));
        last = "";
        render();
    }
    function reset() {
        choices.clear();
        issues.checked = false;
        version++;
        pending = false;
        saved = undefined;
        issueLabel.hidden = countsToggle.hidden = sceneToggle.hidden = toggle.hidden = hint.hidden = clear.hidden = save.hidden = true;
        preview.textContent = "Preview sources";
        preview.setAttribute("aria-pressed", "false");
        search.value = "";
        fields.replaceChildren();
        local.textContent = "";
        freeze(false);
    }
    open.onclick = () => {
        if (open.disabled)
            return;
        open.closest("details")?.removeAttribute("open");
        reset();
        saved = current?.roomSources ?? undefined;
        terrain.checked = !!saved?.liveTerrain;
        scene.checked = !!saved?.liveScene;
        counts.checked = !!saved?.liveCounts;
        counts.disabled = scene.disabled = terrain.disabled = !saved;
        for (const [field, path] of Object.entries(saved?.choices ?? {}))
            choices.set(field, path);
        dirty();
        dialog.showModal();
        render();
    };
    preview.onclick = () => {
        issueLabel.hidden = countsToggle.hidden = sceneToggle.hidden = toggle.hidden = hint.hidden = clear.hidden = save.hidden = !hint.hidden;
        preview.textContent = hint.hidden ? "Preview sources" : "Show all fields";
        preview.setAttribute("aria-pressed", String(!hint.hidden));
        last = "";
        render();
    };
    clear.onclick = () => {
        choices.clear();
        dirty();
        last = "";
        render();
    };
    search.oninput = render;
    pause.onclick = () => freeze(!frozen);
    compare.onclick = () => {
        comparing = !!frozen && !comparing;
        compare.textContent = comparing ? "Show frozen values" : "Compare with live";
        render();
    };
    dialog.onclose = () => {
        if (dialog.open)
            return;
        reset();
        if (connected && !current?.secret)
            field.focus();
    };
    function update() {
        open.disabled = !connected || !current || current.secret;
        if (open.disabled || current?.profileGeneration !== generation) {
            if (dialog.open)
                dialog.close();
            if (last || frozen || search.value)
                reset();
            generation = current?.profileGeneration ?? -1;
        }
        render();
    }
    RoomInspector.update = update;
})(RoomInspector || (RoomInspector = {}));
