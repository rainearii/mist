"use strict";
// Survey one loaded area on demand. No camera or filter changes reach Lua.
var Atlas;
(function (Atlas) {
    const node = (id) => document.getElementById("atlas-" + id);
    const dialog = node("dialog");
    const launch = node("open");
    const canvas = node("canvas");
    const floor = node("floor");
    const filter = node("filter");
    const list = node("list");
    const route = node("route");
    const status = node("status");
    // The optional 3D view shares the 2D canvas's place. The canvas is only
    // hidden, so its size and camera stay usable.
    const toggle = node("3d");
    const wanted = () => dialog.open && toggle.getAttribute("aria-pressed") === "true";
    let view;
    let library;
    function loadThree() {
        return library ??= new Promise((done, fail) => {
            const script = document.createElement("script");
            const failed = () => { script.remove(); library = undefined; fail(); };
            script.onload = () => typeof MistThree === "undefined" ? failed() : done();
            script.onerror = failed;
            script.src = "three.min.js";
            document.head.append(script);
        });
    }
    Atlas.loadThree = loadThree;
    async function modelFile(path) {
        const reply = await fetch("/art?path=" + encodeURIComponent(path), { headers: auth, signal: AbortSignal.timeout(10000) });
        if (!reply.ok)
            throw Error("No such model");
        return reply.arrayBuffer();
    }
    Atlas.modelFile = modelFile;
    function flatMap() {
        leftMap(view?.canvas);
        view?.close();
        view = undefined;
        toggle.setAttribute("aria-pressed", "false");
        canvas.style.visibility = "";
        draw();
    }
    function unavailable() {
        // The graphics card gave up. A package's shader is the likely cause.
        const blamed = !!view && Object.keys(approved()).length > 0;
        flatMap();
        status.textContent = "3D view unavailable. Showing the 2D map.";
        if (blamed) {
            shadersOff = true;
            status.textContent += " Package shaders are off until Mist is reopened.";
            showConsent();
        }
        // A removed 3D canvas must not leave the keyboard outside the dialog.
        if (dialog.open && !dialog.contains(document.activeElement))
            canvas.focus();
    }
    const styles = ["solid", "dash", "dot", "dashDot", "dashDotDot"];
    // Rooms and custom lines for the 3D view. A line replaces its straight exit,
    // but stairs stay, because the line itself does not climb.
    function render(solid, data) {
        const rooms = new Map(data.rooms.map(room => [room.id, room]));
        const paths = new Map((data.paths ?? []).map(path => [edgeKey(path.id, path.dir), path]));
        const trails = [];
        for (const { id, dir, stroke } of paths.values()) {
            const source = rooms.get(id);
            if (!source)
                continue;
            const to = source.exits.find(exit => exit[0] === dir)?.[1] ?? 0;
            const target = rooms.get(to), end = stroke.points.at(-1);
            trails.push({ from: id, to, points: [[source.x, source.y], ...stroke.points], color: stroke.color, alpha: 255,
                style: styles[stroke.style] ?? "solid", arrow: stroke.arrow,
                atRoom: !!end && target?.z === source.z && end[0] === target.x && end[1] === target.y });
        }
        const cells = [...rooms.values()].map(room => ({ ...room, exits: room.exits.filter(([dir, id]) => !paths.has(edgeKey(room.id, dir)) || (rooms.get(id)?.z ?? room.z) !== room.z) }));
        solid.show(cells, undefined, data.looks, data.areaLook, data.models, false, trails);
        solid.hang((data.labels?.entries ?? []).flatMap(({ fields: f }) => MapView.letters({ ...f, z: Math.round(f.z),
            bg: f.bg + f.alpha.toString(16).padStart(2, "0") }) ?? []));
    }
    Atlas.render = render;
    const fill = (solid) => render(solid, { rooms: [...rooms.values()], paths: [...paths.values()], labels: sheet, looks, areaLook, models });
    // Read a whole area for another map view. Undefined when nothing can be read.
    async function survey(browse, focus, signal) {
        const chart = current?.map, here = chart?.rooms.find(room => room.current);
        if (!current || !chart || !here)
            return;
        const reply = await fetch("/atlas", {
            method: "POST", headers: { ...auth, "Content-Type": "application/json" }, signal,
            body: JSON.stringify({ profile: current.profileGeneration, generation: chart.generation, from: here.id, area: chart.areaId, browse, focus, preview: null }),
        });
        if (reply.ok)
            return reply.json();
    }
    Atlas.survey = survey;
    async function solidMap() {
        toggle.setAttribute("aria-pressed", "true");
        try {
            await loadThree();
        }
        catch {
            if (wanted())
                unavailable();
            return;
        }
        if (view || !wanted())
            return;
        view = MapView.open(node("body"), "Area map in 3D", {
            select: id => { const room = rooms.get(id); if (room) {
                filter.value = "";
                visit(room, false);
            } },
            fallback: unavailable,
            painted: () => { if (view)
                repaintedMap(view.canvas); },
            model: modelFile,
        });
        if (!view)
            return;
        const opened = view;
        roomTests.set(opened.canvas, at => opened.idAt(at.offsetX, at.offsetY));
        canvas.after(view.canvas, view.pins);
        canvas.style.visibility = "hidden";
        fill(view);
        view.shade(approved());
        view.pin(current?.overlay, viewed);
        view.emphasise(shownZ);
        view.wear(current?.map?.marker);
        view.mark(context?.from, selected?.id);
        view.fit();
    }
    toggle.onclick = () => { if (wanted())
        flatMap();
    else
        void solidMap(); };
    let shaders = {}, verdicts = [];
    let shadersOff = false, reviewing = false;
    let asking;
    const consent = node("shaders");
    const consentButton = document.createElement("button");
    consentButton.id = "atlas-shader-choices";
    consentButton.textContent = "Package shaders";
    consentButton.hidden = true;
    consentButton.setAttribute("aria-controls", consent.id);
    node("bar").insertBefore(consentButton, status);
    consentButton.onclick = () => { reviewing = !reviewing; showConsent(); };
    function approved() {
        if (shadersOff)
            return {};
        const sources = new Map(verdicts.map(v => [v.path, v.source]));
        return Object.fromEntries(Object.entries(shaders).flatMap(([id, { path, speed }]) => {
            const source = sources.get(path);
            return source === undefined ? [] : [[id, { source, speed }]];
        }));
    }
    function showConsent() {
        const packages = new Map();
        for (const verdict of verdicts)
            packages.set(verdict.package, [...packages.get(verdict.package) ?? [], verdict]);
        consentButton.hidden = !packages.size;
        const rows = [...packages].flatMap(([name, files]) => {
            const ask = files.some(file => file.state === "ask"), denied = files[0].state === "denied";
            if (!ask && !reviewing)
                return [];
            const row = document.createElement("div");
            const text = document.createElement("span");
            text.textContent = "“" + name + "” " + (ask ? "wants to draw" : denied ? "may not draw" : "may draw") + " rooms in 3D with its own shaders.";
            row.append(text);
            for (const allow of [false, true]) {
                const button = document.createElement("button");
                button.textContent = allow ? "Allow" : "Don't allow";
                button.setAttribute("aria-label", button.textContent + " shaders from " + name);
                button.disabled = !ask && allow !== denied;
                button.onclick = () => void consult({ package: name, allow, digests: [...new Set(files.map(file => file.digest))] });
                row.append(button);
            }
            return [row];
        });
        if (rows.length) {
            const note = document.createElement("p");
            note.textContent = "Shaders run on your graphics card. They cannot read files or use the network, but a bad one can freeze the map or the screen." +
                (shadersOff ? " They are off until Mist is reopened." : "");
            consent.replaceChildren(...rows, note);
        }
        else
            consent.replaceChildren();
        consent.hidden = !rows.length;
        consentButton.setAttribute("aria-expanded", String(!!rows.length));
    }
    function forgetShaders() {
        asking?.abort();
        shaders = {};
        verdicts = [];
        reviewing = false;
        showConsent();
    }
    // Ask the host about the shaders in this survey, or tell it the answer.
    async function consult(decision) {
        asking?.abort();
        const paths = [...new Set(Object.values(shaders).map(shader => shader.path))];
        if (!paths.length)
            return;
        const job = asking = new AbortController();
        try {
            const reply = await fetch("/map-shaders", {
                method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ paths, decision }), signal: job.signal,
            });
            // The package changed since it was shown. Show it again.
            if (reply.status === 409 && decision)
                return void consult();
            if (!reply.ok)
                throw Error();
            const answer = await reply.json();
            if (job.signal.aborted)
                return;
            verdicts = answer;
            if (decision)
                reviewing = false;
            showConsent();
            view?.shade(approved());
            if (decision && !consent.contains(document.activeElement))
                consentButton.focus();
        }
        catch {
            if (job.signal.aborted)
                return;
            status.textContent = decision ? "Your answer about shaders could not be saved." : "Package shaders are unavailable.";
        }
    }
    const repairButton = document.createElement("button");
    const rollbackButton = document.createElement("button");
    repairButton.id = "atlas-repair";
    repairButton.textContent = "Preview layout repair";
    rollbackButton.id = "atlas-rollback";
    rollbackButton.textContent = "Undo layout repair";
    repairButton.hidden = rollbackButton.hidden = true;
    node("bar").insertBefore(repairButton, status);
    node("bar").insertBefore(rollbackButton, status);
    const review = document.createElement("dialog");
    review.id = "atlas-review";
    review.setAttribute("aria-labelledby", "atlas-review-title");
    review.style.cssText = "background:var(--panel);color:var(--ink);width:min(34rem,94vw);max-height:90dvh;border:1px solid #426573;border-radius:10px;";
    dialog.append(review);
    function layoutRequest(action) {
        void request(undefined, undefined, viewed, undefined, undefined, undefined, action);
    }
    repairButton.onclick = () => { if (selected)
        layoutRequest({ kind: "preview", anchor: selected.id }); };
    function reviewLayout(plan) {
        const title = document.createElement("strong");
        title.id = "atlas-review-title";
        title.textContent = "Layout repair · Anchor #" + plan.anchor;
        const summary = document.createElement("p");
        summary.textContent = plan.moves.length + " proposed moves · " + plan.pinned + " fixed rooms · " + plan.conflicts +
            " blocked moves" + (plan.partial ? " · First 256 moves only" : "");
        const hint = document.createElement("p");
        hint.textContent = "Only checked rooms move. Leave hand-placed rooms unchecked. Compass exits suggest positions on this floor.";
        const rows = document.createElement("div");
        rows.style.cssText = "max-height:48dvh;overflow:auto;margin:10px 0";
        const choices = new Map();
        const confirm = document.createElement("button");
        confirm.id = "atlas-apply-repair";
        const ids = () => [...choices].filter(([, input]) => input.checked).map(([id]) => id);
        const count = () => { const n = ids().length; all.textContent = n === choices.size ? "Clear selection" : "Select all"; confirm.disabled = !n; confirm.textContent = "Move " + n + (n === 1 ? " room" : " rooms"); };
        for (const move of plan.moves) {
            const row = document.createElement("label");
            row.style.cssText = "display:flex;align-items:center;gap:8px;padding:6px 0;overflow-wrap:anywhere";
            const input = document.createElement("input");
            input.type = "checkbox";
            input.onchange = count;
            choices.set(move.id, input);
            const room = rooms.get(move.id);
            row.append(input, (room ? label(room) : "#" + move.id) + " · (" + move.from.join(", ") + ") → (" + move.to.join(", ") + ")");
            rows.append(row);
        }
        const all = document.createElement("button");
        all.textContent = "Select all";
        all.onclick = () => {
            const select = ids().length !== choices.size;
            for (const input of choices.values())
                input.checked = select;
            count();
        };
        const cancel = document.createElement("button");
        cancel.textContent = "Cancel";
        cancel.onclick = () => review.close();
        confirm.onclick = () => {
            if (confirm.disabled)
                return;
            review.close();
            layoutRequest({ kind: "apply", anchor: plan.anchor, stamp: plan.stamp, ids: ids() });
        };
        review.replaceChildren(title, summary);
        if (plan.moves.length)
            review.append(hint, rows, all, confirm);
        review.append(cancel);
        count();
        review.showModal();
    }
    let rooms = new Map();
    let looks = {}, areaLook = null, models = {};
    let shown = [];
    // Survey coordinates stay fixed until a refresh or edit. Resolve standard
    // exits once per floor, leaving custom strokes and live edits independent.
    const edges = [];
    const strokes = [];
    let shownZ;
    function showFloor(z) {
        if (shownZ === z)
            return;
        shownZ = z;
        shown = [];
        edges.length = 0;
        strokes.length = 0;
        // Cache the whole polyline, including bends that may cross the viewport
        // even when both rooms lie beyond the same edge.
        for (const path of paths.values()) {
            const source = rooms.get(path.id);
            if (!source || source.z !== z)
                continue;
            let left = source.x, right = source.x, bottom = source.y, top = source.y;
            for (const [x, y] of path.stroke.points) {
                left = Math.min(left, x);
                right = Math.max(right, x);
                bottom = Math.min(bottom, y);
                top = Math.max(top, y);
            }
            strokes.push({ source, path, left, right, bottom, top });
        }
        for (const from of rooms.values()) {
            if (from.z !== z)
                continue;
            shown.push(from);
            for (const [dir, id] of from.exits) {
                const to = rooms.get(id);
                if (to?.z === z && !paths.has(edgeKey(from.id, dir)))
                    edges.push({ from, to, dir });
            }
        }
    }
    let selected;
    let context;
    let revision = "";
    let viewed;
    const query = node("query");
    const go = node("go");
    const matches = node("matches");
    let hits = [];
    function showHits(data) {
        hits = data?.hits ?? [];
        const summary = data ? hits.length + " matches" + (data.truncated ? " · partial" : "") : "Leave blank to list areas";
        matches.replaceChildren(new Option(summary, ""));
        hits.forEach((hit, i) => {
            const area = hit.name || "Area #" + hit.area;
            const text = hit.room ? "#" + hit.room[0] + " " + roomLabel(hit.room[1]) + " · " + area : area + " · Area #" + hit.area;
            matches.add(new Option(text, String(i)));
        });
        matches.disabled = !hits.length;
    }
    node("world").onsubmit = e => {
        e.preventDefault();
        if (editor.hidden)
            void request(undefined, undefined, viewed, undefined, query.value);
    };
    matches.onchange = () => {
        if (matches.value === "")
            return;
        const hit = hits[Number(matches.value)];
        matches.selectedIndex = 0;
        if (hit)
            browseArea(hit.area, hit.room?.[0]);
    };
    function controls() {
        toggle.disabled = !editor.hidden || !!drawing;
        repairButton.disabled = !!task || !editor.hidden || !!drawing || !selected;
        rollbackButton.disabled = !!task || !editor.hidden || !!drawing;
        go.disabled = query.disabled = !!task || !editor.hidden || !!drawing;
        floor.disabled = !!task || !!drawing;
        filter.disabled = list.disabled = !!task;
        for (const id of ["here", "refresh", "labels"])
            node(id).disabled = !!task || !!drawing;
        for (const el of Array.from(pathForm.elements))
            el.disabled = !!task;
        matches.disabled = go.disabled || !hits.length;
        historyControls();
    }
    let camera = { x: 0, y: 0, step: 24 };
    let task;
    let drag;
    const label = (r) => "#" + r.id + " " + roomLabel(r.name);
    const past = [], future = [];
    const previous = document.createElement("button"), next = document.createElement("button");
    previous.id = "atlas-previous";
    previous.textContent = "Back";
    next.id = "atlas-next";
    next.textContent = "Forward";
    node("bar").prepend(previous, next);
    function historyControls() {
        for (const [button, stack] of [[previous, past], [next, future]]) {
            const target = stack.at(-1);
            button.disabled = !target || !!task || !!drawing || !editor.hidden;
            button.title = target ? (target.overview ? "Floor " + target.z : "Room #" + target.id) + " · Area #" + target.area : "No earlier view";
        }
    }
    function remember(stack) {
        const anchor = selected ?? shown[0];
        if (!anchor)
            return;
        const { id, x, y, z } = anchor;
        stack.push({ area: viewed, id, x, y, z, camera: { ...camera }, overview: !selected });
        if (stack.length > 64)
            stack.shift();
    }
    function visit(room, focus = true) {
        if (task || drawing || !editor.hidden)
            return;
        if (room.id !== selected?.id) {
            remember(past);
            future.length = 0;
        }
        select(room, false, focus);
        historyControls();
    }
    function browseArea(area, id, backwards) {
        void request(undefined, undefined, area, id, undefined, undefined, undefined, backwards === undefined ? "visit" : backwards ? "back" : "forward");
    }
    function navigate(backwards) {
        if ((backwards ? previous : next).disabled)
            return;
        const v = (backwards ? past : future).at(-1);
        if (!v)
            return;
        const room = viewed === v.area ? rooms.get(v.id) : undefined;
        if (!room)
            return browseArea(v.area, v.id, backwards);
        const restore = moveHistory(backwards);
        restoreRoom(room, restore);
    }
    function moveHistory(backwards) {
        remember(backwards ? future : past);
        return (backwards ? past : future).pop();
    }
    // The stored camera is the 2D one, so 3D follows the restored room or floor.
    function restoreRoom(room, v) {
        filter.value = "";
        const same = room.x === v.x && room.y === v.y && room.z === v.z;
        if (same)
            camera = v.camera;
        if (v.overview && same) {
            floor.value = String(v.z);
            select(undefined);
            view?.fit();
        }
        else {
            select(room, false, !same);
            view?.setCamera({ ...view.cameraState, target: MapView.world(room) });
        }
        historyControls();
    }
    previous.onclick = () => navigate(true);
    next.onclick = () => navigate(false);
    const pathForm = node("path");
    const pattern = node("pattern");
    const ink = node("ink");
    const arrow = node("arrow");
    const clearLine = node("clear-line");
    let drawing;
    let paths = new Map(), editable = false;
    const edgeKey = (id, dir) => id + ":" + dir;
    function editLine(source, target, dir) {
        if (task)
            return;
        flatMap();
        const path = paths.get(edgeKey(source.id, dir));
        const stroke = path ? structuredClone(path.stroke) :
            { color: "#68e2c6", style: 0, arrow: true, points: [[target.x, target.y]] };
        drawing = { source, target, dir, stamp: path?.stamp ?? null, revision, stroke };
        node("edge").textContent = "#" + source.id + " " + dir + " → #" + target.id;
        pattern.selectedIndex = stroke.style;
        ink.value = stroke.color;
        arrow.checked = stroke.arrow;
        clearLine.hidden = !path;
        clearLine.textContent = "Remove line";
        pathForm.hidden = false;
        node("panel").hidden = true;
        controls();
        draw();
    }
    function stopLine() {
        pathForm.hidden = true;
        drawing = undefined;
        node("panel").hidden = false;
        controls();
    }
    node("cancel-line").onclick = () => { stopLine(); draw(); };
    node("back").onclick = () => {
        const pts = drawing?.stroke?.points;
        if (pts && pts.length > 1)
            pts.splice(-2, 1);
        draw();
    };
    node("straight").onclick = () => {
        if (drawing?.stroke)
            drawing.stroke.points = [[drawing.target.x, drawing.target.y]];
        draw();
    };
    pathForm.oninput = () => {
        if (drawing?.stroke)
            Object.assign(drawing.stroke, { style: pattern.selectedIndex, color: ink.value, arrow: arrow.checked });
        draw();
    };
    pathForm.onsubmit = e => { e.preventDefault(); if (drawing)
        void request(undefined, undefined, viewed, undefined, undefined, drawing); };
    clearLine.onclick = () => {
        if (!drawing?.stamp)
            return;
        if (clearLine.textContent === "Remove line")
            clearLine.textContent = "Confirm removal";
        else
            void request(undefined, undefined, viewed, undefined, undefined, { ...drawing, stroke: null });
    };
    function paintPath(ctx, r, line) {
        ctx.save();
        ctx.strokeStyle = ctx.fillStyle = ColorVision.mapLine(line.color, ColorVision.lightGround());
        ctx.lineWidth = 2;
        ctx.setLineDash([[], [7, 4], [2, 4], [7, 3, 2, 3], [7, 3, 2, 3, 2, 3]][line.style]);
        let last = pixel(r), angle = 0;
        ctx.beginPath();
        ctx.moveTo(last.x, last.y);
        for (const [x, y] of line.points) {
            const p = pixel({ x, y });
            if (p.x !== last.x || p.y !== last.y)
                angle = Math.atan2(p.y - last.y, p.x - last.x);
            ctx.lineTo(p.x, p.y);
            last = p;
        }
        ctx.stroke();
        if (line.arrow) {
            ctx.translate(last.x, last.y);
            ctx.rotate(angle);
            const tip = -Math.min(14, camera.step * .34);
            ctx.beginPath();
            ctx.moveTo(tip, 0);
            ctx.lineTo(tip - 9, -5);
            ctx.lineTo(tip - 9, 5);
            ctx.fill();
        }
        ctx.restore();
    }
    const editor = node("editor");
    const mark = node("mark");
    const body = node("text");
    const field = (name) => node(name);
    const remove = node("remove");
    const apply = node("apply");
    let sheet = null;
    let original;
    let deleting = false;
    function resetRemoval() {
        deleting = false;
        remove.textContent = "Delete label";
    }
    function resetLabels(data) {
        sheet = data;
        mark.replaceChildren();
        editor.reset();
        original = undefined;
        editor.hidden = true;
        node("panel").hidden = false;
        node("labels").setAttribute("aria-pressed", "false");
        node("labels").hidden = !data || (data.next === null && !data.entries.length);
        controls();
        if (!data)
            return;
        if (data.next !== null)
            mark.add(new Option("New text label", String(data.next)));
        for (const m of data.entries)
            mark.add(new Option("#" + m.id + " · " + m.fields.text.slice(0, 50), String(m.id)));
    }
    function loadLabel() {
        if (!sheet)
            return;
        resetRemoval();
        original = sheet.entries.find(l => l.id === Number(mark.value));
        remove.hidden = !original;
        const value = original?.fields ?? {
            text: "", x: selected?.x ?? Math.round(camera.x), y: selected?.y ?? Math.round(camera.y),
            z: Number(floor.value), points: 13, fg: "#fff1d5", bg: "#163343", alpha: 196, top: true, fixed: true,
        };
        body.value = value.text;
        body.setCustomValidity("");
        for (const key of ["x", "y", "z", "points", "fg", "bg", "alpha"])
            field(key).value = String(value[key]);
        field("top").checked = value.top;
        field("fixed").checked = value.fixed;
        if (original) {
            const level = String(Math.round(value.z));
            if (Array.from(floor.options).some(o => o.value === level)) {
                floor.value = level;
                select(undefined);
                camera = { x: value.x, y: value.y, step: Math.max(22, camera.step) };
            }
        }
        draw();
    }
    function draft() {
        return {
            text: body.value, x: field("x").valueAsNumber, y: field("y").valueAsNumber, z: field("z").valueAsNumber,
            points: field("points").valueAsNumber, fg: field("fg").value, bg: field("bg").value,
            alpha: field("alpha").valueAsNumber, top: field("top").checked, fixed: field("fixed").checked,
        };
    }
    function submit(value) {
        if (!sheet || task || editor.hidden)
            return;
        void request(undefined, { id: Number(mark.value), stamp: original?.stamp ?? "", revision, value });
    }
    editor.onsubmit = e => {
        e.preventDefault();
        const data = draft();
        if (!data.text.trim() || Array.from(data.text).length > 256 || data.text.split("\n").length > 8) {
            body.setCustomValidity("Enter up to 256 characters on up to 8 lines.");
            body.reportValidity();
            return;
        }
        submit(data);
    };
    editor.oninput = () => { body.setCustomValidity(""); resetRemoval(); draw(); };
    remove.onclick = () => {
        if (!original)
            return;
        if (deleting)
            submit(null);
        else {
            deleting = true;
            remove.textContent = "Confirm deletion of #" + original.id;
        }
    };
    mark.onchange = loadLabel;
    node("labels").onclick = () => {
        editor.hidden = !editor.hidden;
        if (!editor.hidden)
            flatMap();
        node("panel").hidden = !editor.hidden;
        node("labels").setAttribute("aria-pressed", String(!editor.hidden));
        controls();
        if (!editor.hidden)
            loadLabel();
        else
            draw();
    };
    function paintLabels(ctx, top) {
        if (!sheet)
            return;
        const paint = (f, preview = false) => {
            if (f.top !== top || Math.round(f.z) !== Number(floor.value))
                return;
            const { x, y } = pixel(f);
            if (!Number.isFinite(x + y + f.points))
                return;
            const font = Math.min(90, Math.max(4, f.points * 4 / 3 * (f.fixed ? 1 : camera.step / 30)));
            ctx.font = font + "px sans-serif";
            const lines = f.text.split("\n").slice(0, 8);
            const width = Math.max(12, ...lines.map(t => ctx.measureText(t).width)) + 6;
            const height = lines.length * font * 1.2 + 4;
            if (x + width < 0 || y + height < 0 || x > canvas.clientWidth || y > canvas.clientHeight)
                return;
            ctx.fillStyle = f.bg + f.alpha.toString(16).padStart(2, "0");
            ctx.fillRect(x, y, width, height);
            ctx.fillStyle = ColorVision.mapHides(f.fg, "rgba(0,0,0," + f.alpha / 255 + ")", ColorVision.lightGround()) ? ColorVision.mapMark("#dbebec", true) : f.fg;
            lines.forEach((line, i) => ctx.fillText(line, x + 3, y + font * (1 + i * 1.2)));
            if (preview) {
                ctx.strokeStyle = "#68e2c6";
                ctx.strokeRect(x, y, width, height);
            }
        };
        ctx.save();
        ctx.textAlign = "left";
        for (const m of sheet.entries)
            if (editor.hidden || m !== original)
                paint(m.fields);
        if (!editor.hidden)
            paint(draft(), true);
        ctx.restore();
    }
    function live() {
        const chart = current?.map;
        const here = chart?.rooms.find(r => r.current);
        if (!canPlan() || !current || !chart || !here)
            return;
        return { profile: current.profileGeneration, generation: chart.generation, from: here.id, area: chart.areaId };
    }
    function refresh() {
        const now = live();
        launch.disabled = !now;
        if (dialog.open && (!now || JSON.stringify(context) !== JSON.stringify(now)))
            close();
    }
    Atlas.refresh = refresh;
    // Scripts move markers without a new survey.
    let pinned = "";
    function repaint() { if (dialog.open)
        draw(); }
    Atlas.repaint = repaint;
    function repin() {
        if (!dialog.open)
            return;
        const now = JSON.stringify([current?.overlay, current?.map?.marker]);
        if (now === pinned)
            return;
        pinned = now;
        view?.wear(current?.map?.marker);
        if (shownZ !== undefined)
            view?.pin(current?.overlay, viewed);
        draw();
    }
    Atlas.repin = repin;
    function close() {
        review.close();
        task?.abort();
        task = undefined;
        context = undefined;
        status.textContent = "";
        node("title").textContent = "Area map";
        query.value = "";
        showHits();
        dialog.close();
        leftMap(canvas);
        flatMap();
        clearSurvey();
    }
    function clearSurvey() {
        past.length = future.length = 0;
        repairButton.hidden = rollbackButton.hidden = true;
        stopLine();
        paths.clear();
        editable = false;
        drag = selected = undefined;
        resetLabels(null);
        rooms.clear();
        looks = models = {};
        areaLook = null;
        forgetShaders();
        view?.show([]);
        view?.hang([]);
        view?.pin(null);
        shownZ = undefined;
        shown = [];
        edges.length = 0;
        strokes.length = 0;
        filter.value = revision = node("count").textContent = "";
        floor.replaceChildren();
        list.replaceChildren();
        node("detail").replaceChildren();
        updateRoute();
        draw();
    }
    async function request(preview, change, browse = viewed, focus, search, line, repair, nav) {
        if (!context || task || !dialog.open)
            return;
        const job = task = new AbortController();
        controls();
        route.disabled = apply.disabled = remove.disabled = true;
        status.textContent = search !== undefined ? "Searching map…" : change ? "Updating labels…" : preview ? "Checking destination…" : "Loading rooms…";
        try {
            const result = await fetch("/atlas", {
                method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ ...context, browse, focus, search, change, line, repair, preview: preview ? { revision, room: preview } : null }), signal: job.signal,
            });
            if (!result.ok)
                throw Error();
            const data = await result.json();
            if (job.signal.aborted || !dialog.open || JSON.stringify(context) !== JSON.stringify(live()))
                return;
            if (data.repair) {
                status.textContent = "Layout preview · No changes applied";
                reviewLayout(data.repair);
                return;
            }
            if (search !== undefined) {
                showHits(data);
                status.textContent = matches.options[0].text + " · " + (hits.length ? "Choose a result" : "Try another name or ID");
                return;
            }
            if (preview) {
                destination.value = String(preview.id);
                close();
                return;
            }
            let restore;
            if (nav === "back" || nav === "forward") {
                if (!data.rooms.length || data.rooms[0].id !== focus)
                    throw Error();
                restore = moveHistory(nav === "back");
            }
            else if (nav === "visit" && selected?.id !== data.rooms[0]?.id) {
                remember(past);
                future.length = 0;
            }
            viewed = browse;
            if (!change)
                node("title").textContent = (data.name || "Area #" + viewed) + (viewed === context.area ? "" : " · Preview");
            resetLabels(data.labels);
            if (viewed !== context.area)
                node("labels").hidden = true;
            if (change) {
                status.textContent = change.value ? "Label applied." : "Label deleted.";
                draw();
                return;
            }
            repairButton.hidden = !data.repairable;
            const stamp = data.rollback;
            rollbackButton.hidden = !stamp;
            rollbackButton.onclick = () => { if (stamp)
                layoutRequest({ kind: "undo", stamp }); };
            stopLine();
            paths = new Map((data.paths ?? []).map(path => [edgeKey(path.id, path.dir), path]));
            editable = data.draw && !!data.paths;
            revision = data.revision;
            shownZ = undefined;
            rooms = new Map(data.rooms.map(r => [r.id, r]));
            looks = data.looks ?? {};
            areaLook = data.areaLook ?? null;
            models = data.models ?? {};
            if (view)
                fill(view);
            forgetShaders();
            shaders = data.shaders ?? {};
            void consult();
            view?.pin(current?.overlay, viewed);
            const floors = [...new Set(data.rooms.map(r => r.z))].sort((a, b) => b - a);
            floor.replaceChildren(...floors.map(z => new Option("Floor " + z, String(z))));
            status.textContent = data.rooms.length + (data.rooms.length === 1 ? " room" : " rooms") +
                (data.truncated ? " · partial area" : "") + " · " + floors.length + (floors.length === 1 ? " floor" : " floors");
            filter.value = "";
            if (repair) {
                status.textContent = repair.kind === "undo" ? "Layout restored." : "Layout applied.";
                select(repair.kind === "apply" ? rooms.get(repair.anchor) ?? data.rooms[0] : data.rooms[0], true);
            }
            else if (line) {
                status.textContent = "Line updated.";
                select(rooms.get(line.source.id) ?? data.rooms[0], false, false);
            }
            else if (restore)
                restoreRoom(data.rooms[0], restore);
            else
                select(data.rooms[0], focus === undefined);
        }
        catch {
            if (!job.signal.aborted) {
                status.textContent = "Map unavailable or changed. Refresh the area.";
                if (search === undefined)
                    clearSurvey();
            }
        }
        finally {
            if (task === job) {
                task = undefined;
                controls();
                apply.disabled = remove.disabled = false;
                updateRoute();
            }
        }
    }
    function updateRoute() {
        repairButton.disabled = !!task || !editor.hidden || !!drawing || !selected;
        route.disabled = !!task || !selected || selected.locked || selected.id === context?.from;
    }
    function results() {
        const term = filter.value.trim().toLowerCase();
        const matches = term ? [...rooms.values()].filter(r => label(r).toLowerCase().includes(term) || r.name.toLowerCase().includes(term)) : shown;
        const exact = rooms.get(Number(term.replace(/^#/, "")));
        const hits = matches.slice(0, 200);
        if (exact && matches.includes(exact)) {
            if (hits.includes(exact))
                hits.splice(hits.indexOf(exact), 1);
            hits.unshift(exact);
        }
        if (selected && !hits.includes(selected) && matches.includes(selected))
            hits.unshift(selected);
        list.replaceChildren(...hits.map(r => new Option(label(r) + " · Z " + r.z, String(r.id))));
        list.value = String(selected?.id ?? "");
        node("count").textContent = matches.length > hits.length ? hits.length + " of " + matches.length : matches.length + " rooms";
    }
    function select(r, fit = false, focus = true) {
        selected = r;
        if (r)
            floor.value = String(r.z);
        showFloor(Number(floor.value));
        if (!fit && r && focus)
            camera = { x: r.x, y: r.y, step: Math.max(22, camera.step) };
        results();
        const detail = node("detail");
        detail.replaceChildren();
        if (r) {
            const name = document.createElement("b");
            name.textContent = "#" + r.id + " " + r.name;
            const info = document.createElement("p");
            info.textContent = [r.x, r.y, r.z].join(", ") + " · Env " + r.environment + " · Weight " + r.weight + (r.locked ? " · Locked" : "");
            detail.append(name, info);
            for (const [dir, id, area] of r.exits) {
                const to = rooms.get(id);
                const button = document.createElement("button");
                button.textContent = dir + " → #" + id + (area === viewed ? "" : " · Area #" + area);
                button.title = to ? label(to) : "Open destination";
                button.onclick = () => { filter.value = ""; if (to)
                    visit(to);
                else
                    browseArea(area, id); };
                detail.append(button);
                if (editable && to && to.id !== r.id && to.z === r.z) {
                    const edit = document.createElement("button");
                    edit.textContent = "Line " + dir;
                    edit.onclick = () => editLine(r, to, dir);
                    detail.append(edit);
                }
            }
        }
        updateRoute();
        if (fit)
            fitAll();
        else
            draw();
        if (view) {
            view.emphasise(shownZ);
            view.wear(current?.map?.marker);
            view.mark(context?.from, r?.id);
            if (fit)
                view.fit();
            else if (r && focus)
                view.setCamera({ ...view.cameraState, target: MapView.world(r) });
        }
    }
    function fitAll() {
        if (!shown.length)
            return draw();
        const xs = shown.map(r => r.x), ys = shown.map(r => r.y);
        let [l, r, b, t] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
        for (const stroke of strokes) {
            if (drawing?.source === stroke.source && drawing.dir === stroke.path.dir)
                continue;
            l = Math.min(l, stroke.left);
            r = Math.max(r, stroke.right);
            b = Math.min(b, stroke.bottom);
            t = Math.max(t, stroke.top);
        }
        if (drawing?.stroke)
            for (const [x, y] of drawing.stroke.points) {
                l = Math.min(l, x);
                r = Math.max(r, x);
                b = Math.min(b, y);
                t = Math.max(t, y);
            }
        camera = { x: (l + r) / 2, y: (t + b) / 2, step: Math.min(56, canvas.clientWidth / (r - l + 2), canvas.clientHeight / (t - b + 2)) };
        draw();
    }
    function magnify(factor) {
        if (view)
            view.setCamera(MapView.zoom(view.cameraState, factor));
        else
            zoom(factor);
    }
    function zoom(factor, x = canvas.clientWidth / 2, y = canvas.clientHeight / 2) {
        const step = Math.min(110, Math.max(1e-10, camera.step * factor));
        camera.x += (x - canvas.clientWidth / 2) * (1 / camera.step - 1 / step);
        camera.y -= (y - canvas.clientHeight / 2) * (1 / camera.step - 1 / step);
        camera.step = step;
        draw();
    }
    let centerX = 0, centerY = 0;
    const pixel = (r) => ({
        x: centerX + (r.x - camera.x) * camera.step,
        y: centerY - (r.y - camera.y) * camera.step,
    });
    function draw() {
        if (!dialog.open) {
            canvas.width = 1;
            return;
        }
        const w = canvas.clientWidth, h = canvas.clientHeight;
        if (!w || !h)
            return;
        centerX = w / 2;
        centerY = h / 2;
        const ratio = Math.min(devicePixelRatio, 4096 / Math.max(w, h));
        const width = Math.round(w * ratio), height = Math.round(h * ratio);
        if (canvas.width !== width)
            canvas.width = width;
        if (canvas.height !== height)
            canvas.height = height;
        const ctx = canvas.getContext("2d");
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.clearRect(0, 0, width, height);
        ctx.scale(ratio, ratio);
        ctx.lineWidth = 1;
        const ink = (color) => ColorVision.mapMark(color, ColorVision.lightGround());
        // Mudlet's limit. An outline would cover the colour of a room this small.
        const tiny = camera.step < 4;
        const size = Math.max(2, Math.min(23, camera.step * .54));
        // Test in world coordinates before projecting. Keep connections crossing
        // the viewport even when both endpoints are outside it.
        const dx = (centerX + 1) / camera.step, dy = (centerY + 1) / camera.step;
        const left = camera.x - dx, right = camera.x + dx, bottom = camera.y - dy, top = camera.y + dy;
        paintLabels(ctx, false);
        ctx.strokeStyle = "#567784";
        ctx.beginPath();
        for (const { from, to, dir } of edges) {
            if ((from.x < left && to.x < left) || (from.x > right && to.x > right) ||
                (from.y < bottom && to.y < bottom) || (from.y > top && to.y > top) ||
                (drawing?.source === from && drawing.dir === dir) ||
                (tiny && Math.max(Math.abs(from.x - to.x), Math.abs(from.y - to.y)) * camera.step <= size))
                continue;
            const a = pixel(from), b = pixel(to);
            ctx.moveTo(a.x, a.y);
            ctx.lineTo(b.x, b.y);
        }
        ctx.stroke();
        // Keep up to 24 pixels for arrowheads and stroke joins. Paint surviving
        // paths intact so dashed lines retain their phase during pans.
        const pad = 24 / camera.step;
        for (const stroke of strokes) {
            if (stroke.right < left - pad || stroke.left > right + pad ||
                stroke.top < bottom - pad || stroke.bottom > top + pad)
                continue;
            const { source, path } = stroke;
            if (!(drawing?.source === source && drawing.dir === path.dir))
                paintPath(ctx, source, path.stroke);
        }
        if (drawing?.stroke)
            paintPath(ctx, drawing.source, drawing.stroke);
        ctx.textAlign = "center";
        ctx.font = "12px monospace";
        const margin = Math.max(30, camera.step / 2); // include partially visible room IDs
        const xLimit = (centerX + margin) / camera.step, yLimit = (centerY + margin) / camera.step;
        const blobs = new Map();
        for (const r of shown) {
            if (Math.abs(r.x - camera.x) > xLimit || Math.abs(r.y - camera.y) > yLimit)
                continue;
            const { x, y } = pixel(r);
            if (tiny) {
                const of = blobs.get(r.color) ?? new Path2D();
                blobs.set(r.color, of);
                of.rect(x - size / 2, y - size / 2, size, size);
                continue;
            }
            ctx.fillStyle = r.color;
            ctx.fillRect(x - size / 2, y - size / 2, size, size);
            ctx.strokeStyle = ink(r.locked ? "#ff9777" : "#91b8c2");
            if (r.locked && ColorVision.on())
                ctx.setLineDash([3, 2]); // Not by its color alone.
            ctx.strokeRect(x - size / 2, y - size / 2, size, size);
            ctx.setLineDash([]);
            if (camera.step >= 46) {
                ctx.fillStyle = ink("#dbebec");
                ctx.fillText("#" + r.id, x, y + size / 2 + 13, camera.step - 3);
            }
        }
        for (const [color, rooms] of blobs) {
            ctx.fillStyle = color;
            ctx.fill(rooms);
        }
        function mark(id, offset, color) {
            const room = id === undefined ? undefined : rooms.get(id);
            if (!room || room.z !== shownZ)
                return;
            const p = pixel(room);
            ctx.beginPath();
            ctx.arc(p.x, p.y, size * .72 + offset, 0, Math.PI * 2);
            ctx.strokeStyle = color;
            ctx.lineWidth = 2;
            ctx.stroke();
        }
        const look = current?.map?.marker, own = context && rooms.get(context.from);
        if (look && own && own.z === shownZ) {
            const { x, y } = pixel(own);
            MapPins.player(ctx, x, y, size, look);
        }
        else
            mark(context?.from, 3, ink("#fbd695"));
        mark(selected?.id, 7, ink("#68e2c6"));
        paintLabels(ctx, true);
        MapPins.paint(ctx, current?.overlay, MapPins.floor(viewed, shownZ, centerX - camera.x * camera.step, centerY + camera.y * camera.step, camera.step), ColorVision.lightGround());
        // Not at load time: app.js, which owns these, runs after this script.
        roomTests.set(canvas, at => roomUnder(at.offsetX, at.offsetY)?.id);
        repaintedMap(canvas);
    }
    function roomUnder(x, y) {
        let best, distance = Math.max(7, camera.step * .45);
        for (const room of shown) {
            const p = pixel(room);
            const d = Math.hypot(x - p.x, y - p.y);
            if (d < distance) {
                distance = d;
                best = room;
            }
        }
        return best;
    }
    function selectAt(x, y) {
        if (drawing?.stroke) {
            const pts = drawing.stroke.points;
            if (pts.length >= 128 || task)
                return;
            const px = camera.x + (x - canvas.clientWidth / 2) / camera.step;
            const py = camera.y - (y - canvas.clientHeight / 2) / camera.step;
            if (Math.max(Math.abs(px), Math.abs(py)) <= 1e6)
                pts.splice(-1, 0, [Math.round(px * 100) / 100, Math.round(py * 100) / 100]);
            draw();
            return;
        }
        if (!editor.hidden) {
            field("x").value = (camera.x + (x - canvas.clientWidth / 2) / camera.step).toFixed(2);
            field("y").value = (camera.y - (y - canvas.clientHeight / 2) / camera.step).toFixed(2);
            field("z").value = floor.value;
            resetRemoval();
            draw();
            return;
        }
        const best = roomUnder(x, y);
        if (best) {
            filter.value = "";
            visit(best, false);
        }
    }
    canvas.onpointerdown = e => {
        if (e.button !== 0 || !e.isPrimary)
            return;
        drag = { id: e.pointerId, x: e.offsetX, y: e.offsetY, cx: camera.x, cy: camera.y, moved: false };
        canvas.setPointerCapture(e.pointerId);
    };
    canvas.onpointermove = e => {
        if (drag?.id !== e.pointerId)
            return;
        const dx = e.offsetX - drag.x, dy = e.offsetY - drag.y;
        if (!drag.moved && Math.hypot(dx, dy) < 4)
            return;
        drag.moved = true;
        camera.x = drag.cx - dx / camera.step;
        camera.y = drag.cy + dy / camera.step;
        draw();
    };
    canvas.onpointerup = e => {
        if (drag?.id !== e.pointerId)
            return;
        if (!drag.moved)
            selectAt(e.offsetX, e.offsetY);
        drag = undefined;
    };
    canvas.onlostpointercapture = () => { drag = undefined; };
    canvas.onwheel = e => { e.preventDefault(); zoom(e.deltaY < 0 ? 1.25 : .8, e.offsetX, e.offsetY); };
    canvas.onkeydown = e => {
        switch (e.key) {
            case "ArrowLeft":
                camera.x -= 60 / camera.step;
                break;
            case "ArrowRight":
                camera.x += 60 / camera.step;
                break;
            case "ArrowUp":
                camera.y += 60 / camera.step;
                break;
            case "ArrowDown":
                camera.y -= 60 / camera.step;
                break;
            case "+":
            case "=":
                e.preventDefault();
                return zoom(1.4);
            case "-":
                e.preventDefault();
                return zoom(1 / 1.4);
            case "Home":
                e.preventDefault();
                return fitAll();
            default: return;
        }
        e.preventDefault();
        draw();
    };
    launch.onclick = () => {
        context = live();
        if (!context)
            return;
        viewed = context.area;
        node("title").textContent = current.map.area || "Area map";
        dialog.showModal();
        void request();
    };
    dialog.oncancel = e => { e.preventDefault(); close(); };
    node("close").onclick = close;
    node("refresh").onclick = () => void request();
    route.onclick = () => { if (selected && !route.disabled)
        void request(selected); };
    floor.onchange = () => {
        if (editor.hidden) {
            remember(past);
            future.length = 0;
        }
        filter.value = "";
        select(undefined, true);
        historyControls();
    };
    list.onchange = () => {
        const room = rooms.get(Number(list.value));
        if (room)
            visit(room);
    };
    filter.oninput = results;
    filter.onkeydown = e => {
        if (e.key === "Enter" && !e.isComposing && list.options.length) {
            e.preventDefault();
            const room = rooms.get(Number(list.options[0].value));
            if (room)
                visit(room);
        }
    };
    node("fit").onclick = () => { if (view)
        view.fit();
    else
        fitAll(); };
    node("in").onclick = () => magnify(1.4);
    node("out").onclick = () => magnify(1 / 1.4);
    node("here").onclick = () => {
        if (!context || task)
            return;
        filter.value = "";
        const here = rooms.get(context.from);
        if (here)
            visit(here);
        else
            browseArea(context.area, context.from);
    };
    new ResizeObserver(draw).observe(canvas);
})(Atlas || (Atlas = {}));
