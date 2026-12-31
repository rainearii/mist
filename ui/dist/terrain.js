"use strict";
// Isometric cutaway of one known floor. Keep this view independent of
// movement and of the profile's Lua-controlled perspective camera.
var TerrainView;
(function (TerrainView) {
    // Both cameras use a temporary copy of the player room. Never let a
    // server label become an atlas key or change the persisted map.
    function resolve(scene) {
        const hint = scene.liveTerrain;
        const home = scene.rooms[0];
        if (!hint || hint.id !== home.id || !["plain", "forest", "water", "road", "building"].includes(hint.kit))
            return scene;
        const rooms = scene.rooms.slice();
        rooms[0] = { ...home, kit: hint.kit, live: true };
        return { ...scene, rooms };
    }
    TerrainView.resolve = resolve;
    // A door is directional. Keep the symbol on the source half of a
    // two-way link so different locks on either side remain distinguishable.
    function doorText(room, to) {
        return (room.doors ?? []).filter(([id]) => to === undefined || id === to)
            .map(([, dir, door, locked]) => " · " + dir + ["", " open door", " closed door", " locked door"][door] +
            (locked ? " route locked" : "")).join("");
    }
    function countText(scene) {
        const { players, npcs } = scene.occupants ?? {};
        const label = (n, noun) => n == null ? "" : " · " + n + " " + noun + (n === 1 ? "" : "s");
        return label(players, "player") + label(npcs, "NPC");
    }
    TerrainView.countText = countText;
    function exitText(room) {
        return doorText(room) + (room.oneWay?.length ? " · One-way to " + room.oneWay.map(id => "#" + id).join(", ") : "");
    }
    TerrainView.exitText = exitText;
    function drawExits(c, scene, points) {
        c.save();
        c.lineJoin = "round";
        c.lineCap = "round";
        for (const room of scene.rooms) {
            const p = points.get(room.id);
            if (!p)
                continue;
            const mark = (id, symbol) => {
                const q = points.get(id);
                if (!q)
                    return;
                const dx = q.x - p.x, dy = q.y - p.y;
                const length = Math.hypot(dx, dy);
                if (length < 12)
                    return;
                const arrow = symbol === 0;
                const fraction = arrow ? 0.6 : 0.38;
                const size = Math.min(6, length * 0.115);
                c.save();
                c.translate(p.x + dx * fraction, p.y + dy * fraction);
                c.rotate(Math.atan2(dy, dx));
                c.beginPath();
                if (arrow) {
                    c.moveTo(-size * 0.45, -size * 0.78);
                    c.lineTo(size * 0.35, 0);
                    c.lineTo(-size * 0.45, size * 0.78);
                }
                else {
                    c.moveTo(0, -size);
                    if (symbol === 1) {
                        c.lineTo(0, -size * 0.6);
                        c.moveTo(0, size * 0.6);
                    }
                    c.lineTo(0, size);
                    if (symbol === 3) {
                        c.moveTo(-size * 0.55, 0);
                        c.lineTo(size * 0.55, 0);
                    }
                }
                c.strokeStyle = "#10161f";
                c.lineWidth = size * 0.4 + 2;
                c.stroke();
                c.strokeStyle = ColorVision.mark(["#fffceb", "#7be3aa", "#ffd182", "#ff8585"][symbol]);
                c.lineWidth = size * 0.4;
                c.stroke();
                c.restore();
            };
            for (const id of room.oneWay ?? [])
                mark(id, 0);
            if (!room.doors)
                continue;
            const states = new Map();
            for (const [id, , door, locked] of room.doors)
                states.set(id, Math.max(states.get(id) ?? 0, locked ? 3 : door));
            for (const [id, state] of states)
                mark(id, state);
        }
        c.restore();
    }
    TerrainView.drawExits = drawExits;
    function path(c, fill, ...xy) {
        c.beginPath();
        for (let i = 0; i < xy.length; i += 2)
            c.lineTo(xy[i], xy[i + 1]);
        c.closePath();
        c.fillStyle = fill;
        c.fill();
    }
    // A finite atlas of handmade materials. The coordinate system is a
    // diamond 96 units across, with 2x sampling for high DPI displays.
    const atlas = new Map();
    const lighting = {
        Day: ["#203e47", "#09141e"],
        Dusk: ["#784755", "#161c38"],
        Night: ["#152653", "#040b1b"],
    };
    // A static screen-space layer keeps redraws identical during idle updates.
    // Paint before navigation markers and keep work independent of room count.
    function drawWeather(c, w, h, weather) {
        if (weather === "Clear")
            return;
        c.save();
        if (weather === "Fog") {
            const veil = c.createLinearGradient(0, 0, 0, h);
            veil.addColorStop(0, "#d3e4ee20");
            veil.addColorStop(1, "#d3e4ee60");
            c.fillStyle = veil;
            c.fillRect(0, 0, w, h);
        }
        else {
            c.strokeStyle = "#acdfff66";
            c.fillStyle = "#f0faffb0";
            c.lineWidth = 1;
            c.beginPath();
            const count = Math.min(600, Math.ceil(w * h / 1800));
            for (let i = 1; i <= count; i++) {
                const x = ((i * 0.754877666) % 1) * w;
                const y = ((i * 0.569840291) % 1) * h;
                if (weather === "Snow") {
                    c.moveTo(x, y);
                    c.arc(x, y, 1 + (i % 3) / 3, 0, Math.PI * 2);
                }
                else {
                    c.moveTo(x, y);
                    c.lineTo(x - 3, y + 8);
                }
            }
            if (weather === "Snow")
                c.fill();
            else
                c.stroke();
        }
        c.restore();
    }
    // Bake illumination into shared sprites once per light setting. Navigation
    // marks are painted afterwards and keep full contrast in every scene.
    function illuminate(c, light, kit, prop, variant) {
        if (light === "Day")
            return;
        const dusk = light === "Dusk";
        c.save();
        c.globalCompositeOperation = "source-atop";
        const shade = c.createLinearGradient(-36, -12, 25, 25);
        shade.addColorStop(0, dusk ? "#ff884857" : "#476eb467");
        shade.addColorStop(1, dusk ? "#38144192" : "#081739b5");
        c.fillStyle = shade;
        c.fillRect(-48, -66, 96, 104);
        c.restore();
        function glow(x, y, radius, color) {
            const halo = c.createRadialGradient(x, y, 0, x, y, radius);
            halo.addColorStop(0, color + "bf");
            halo.addColorStop(1, color + "00");
            c.fillStyle = halo;
            c.fillRect(x - radius, y - radius, 2 * radius, 2 * radius);
        }
        if (prop && kit === "building") {
            glow(-10, -3, 17, "#ff9528");
            for (const x of [-13, -9]) {
                const y = -7 + (x + 13) / 2;
                path(c, "#fff5ac", x, y, x + 3, y + 1.5, x + 3, y + 7, x, y + 5.5);
            }
        }
        else if (prop && kit === "forest") {
            for (let i = 0; i < 3; i++) {
                const x = (variant * 17 + i * 19) % 44 - 22;
                const y = -4 - ((i + variant) * 7) % 19;
                glow(x, y, 5, "#bcf57e");
                c.fillStyle = "#fcffb7";
                c.fillRect(x, y, 1.5, 1.5);
            }
        }
        else if (kit === "road") {
            // A lamp at the verge leaves the tile centre clear for the player.
            const x = variant % 2 ? -25 : 25;
            c.fillStyle = "#252135";
            c.fillRect(x - 1, -13, 2, 15);
            path(c, "#3a2940", x - 4, -14, x, -18, x + 4, -14);
            glow(x, -12, 15, "#ffa933");
            c.fillStyle = "#ffefab";
            c.fillRect(x - 2, -14, 4, 5);
        }
        else if (kit === "water") {
            c.fillStyle = dusk ? "#ffcb85cb" : "#d6f5ffcf";
            for (let i = 0; i < 9; i++) {
                const x = (variant - 1.5) * 11 + 4 * Math.sin(3 * i);
                c.fillRect(x, i * 2 - 10, 2 + (i * 3) % 7, 1);
            }
        }
    }
    // Render a bounded sample of the room totals. Slots use no names or IDs.
    function drawOccupants(c, p, counts, size) {
        if (size < 100)
            return;
        c.save();
        c.translate(p.x, p.y);
        c.scale(Math.min(2, size / 120), Math.min(2, size / 120));
        c.strokeStyle = "#0c1822";
        c.lineWidth = 1.6;
        for (const side of [-1, 1]) {
            const total = (side < 0 ? counts.players : counts.npcs) ?? 0;
            for (let i = 0; i < Math.min(4, total); i++) {
                const x = side * [21, 32, 42, 26][i], y = [-9, -5, 1, 9][i];
                c.fillStyle = "#050d17aa";
                c.beginPath();
                c.ellipse(x, y, 6, 2.5, 0, 0, Math.PI * 2);
                c.fill();
                c.fillStyle = side < 0 ? "#7deaff" : "#ffa56d";
                c.beginPath();
                c.moveTo(x - 5, y);
                c.lineTo(x - 3, y - 9);
                c.lineTo(x + 3, y - 9);
                c.lineTo(x + 5, y);
                c.closePath();
                c.fill();
                c.stroke();
                c.beginPath();
                if (side < 0)
                    c.arc(x, y - 12, 3.5, 0, Math.PI * 2);
                else
                    c.rect(x - 3.5, y - 15, 7, 7);
                c.fill();
                c.stroke();
            }
        }
        c.restore();
    }
    function material(room, prop, light, cutaway = false) {
        const kit = room.kit ?? "unknown";
        if (prop && kit !== "forest" && kit !== "building")
            return;
        // Mix high bits into the variant so IDs spaced by four don't repeat.
        const variant = Math.imul(room.id ^ (room.id >>> 16), 0x9e3779b1) >>> 30;
        const interior = prop && kit === "building" && cutaway;
        const key = light + kit + variant + prop + interior;
        const found = atlas.get(key);
        if (found)
            return found;
        const tile = document.createElement("canvas");
        tile.width = 192;
        tile.height = 208;
        const c = tile.getContext("2d");
        c.scale(2, 2);
        c.translate(48, 66);
        let seed = 3247 + variant * 739;
        const rand = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
        const poly = (fill, ...pts) => path(c, fill, ...pts);
        c.save();
        if (!prop) {
            const water = kit === "water", stone = kit === "building" || kit === "road" || kit === "unknown";
            const [light, dark] = water
                ? ["#246282", "#10364c"]
                : stone
                    ? ["#665348", "#403b3b"]
                    : ["#64563d", "#3c3932"];
            poly(light, -47, 0, 0, 23, 0, 34, -47, 11);
            poly(dark, 47, 0, 0, 23, 0, 34, 47, 11);
            for (let i = 0; i < 35; i++) {
                const x = rand() * 90 - 45;
                c.fillStyle = i % 2 ? "#ffffff19" : "#00000030";
                c.fillRect(x, 24 - Math.abs(x) / 2 + rand() * 6, 1 + rand() * 2, 1 + rand() * 3);
            }
            const grad = c.createLinearGradient(-18, -19, 15, 23);
            const tones = {
                unknown: ["#8794a4", "#475664"],
                plain: ["#93b66a", "#567e4d"],
                forest: ["#508657", "#275b44"],
                road: ["#d4bd90", "#887463"],
                building: ["#acaaa0", "#68686a"],
                water: ["#47c4bc", "#125384"],
            }[kit];
            grad.addColorStop(0, tones[0]);
            grad.addColorStop(1, tones[1]);
            c.beginPath();
            c.moveTo(-47, 0);
            c.lineTo(0, -23.5);
            c.lineTo(47, 0);
            c.lineTo(0, 23.5);
            c.closePath();
            c.fillStyle = grad;
            c.fill();
            c.clip();
            if (kit === "unknown") {
                // Survey hatching keeps unclassified rooms distinct even in grayscale.
                c.strokeStyle = "#cce3f440";
                c.lineWidth = 2;
                c.beginPath();
                for (let x = -72; x <= 48; x += 10) {
                    c.moveTo(x, 24);
                    c.lineTo(x + 24, -24);
                }
                c.stroke();
            }
            else if (stone) {
                c.save();
                c.transform(1, 0.5, -1, 0.5, 0, 0);
                for (let i = -4; i <= 4; i++)
                    for (let j = -3; j <= 3; j++) {
                        c.fillStyle = rand() > 0.45 ? "#fff4cd44" : "#362f322e";
                        c.fillRect(j * 13 + (i % 2) * 6, i * 8, 12, 7);
                    }
                c.restore();
            }
            if (water) {
                // Leave the centre clear for exit lines and the player marker.
                for (let i = 0; i < 3; i++) {
                    const x = (i === 0 ? -1 : 1) * (12 + rand() * 13);
                    const y = i === 0 ? rand() * 12 - 6 : i === 1 ? -6 : 6;
                    c.beginPath();
                    c.ellipse(x, y, 5 + rand() * 4, 2, 0, 0.2, Math.PI * 1.75);
                    c.lineWidth = 1;
                    c.strokeStyle = "#bdfff4ac";
                    c.stroke();
                    if (i === variant) {
                        c.beginPath();
                        c.moveTo(x, y);
                        c.ellipse(x, y, 4, 2, 0, 0.5, Math.PI * 2);
                        c.fillStyle = "#a0c95e";
                        c.fill();
                        c.fillStyle = "#ffebca";
                        c.fillRect(x - 2, y - 2, 2, 2);
                    }
                }
            }
            for (let i = 0; i < (water ? 30 : kit === "unknown" ? 45 : 160); i++) {
                const x = rand() * 94 - 47, y = rand() * 48 - 24;
                c.fillStyle = i % 3 ? "#082e3933" : water ? "#bafffdbb" : "#f7e69966";
                c.fillRect(x, y, water ? 2 + rand() * 9 : 1 + rand() * 3, 1 + rand());
                if (!water && !stone && i % 7 === 0)
                    poly("#294b3799", x, y, x - 2, y - 4, x + 1, y - 1, x + 3, y - 3, x + 2, y);
            }
            poly("#ffffff33", -47, 0, 0, -23.5, 47, 0, 0, -21);
        }
        else if (kit === "forest") {
            for (const [x, y, h] of [
                [-12, -4, 22],
                [6, -2, 33],
                [17, 6, 21],
            ]) {
                c.save();
                c.translate(x + rand() * 5 - 3, y);
                poly("#071f2f66", -4, -3, 14, 2, 8, 5, -6, 3);
                c.fillStyle = "#593e2e";
                c.fillRect(-2, -10, 4, 11);
                for (let n = 0; n < 3; n++) {
                    const r = h * (0.37 - 0.06 * n), b = -4 - h * 0.2 * n;
                    poly(["#196055", "#297964", "#56a271"][n], -r, b, 0, b - h * 0.56, 0, b + 2);
                    poly("#123e3c", 0, b + 2, 0, b - h * 0.56, r, b);
                    poly("#b1d780", -r, b, 0, b - h * 0.56, -r * 0.55, b - 3);
                }
                c.restore();
            }
        }
        else if (interior) {
            poly("#614638", -29, 0, 0, -15, 29, 0, 0, 15);
            poly("#d0a674", -26, 0, 0, -13, 26, 0, 0, 13);
            poly("#f1cd92", -29, 0, -29, -10, 0, -25, 0, -15);
            poly("#967455", 0, -25, 29, -10, 29, 0, 0, -15);
            poly("#513d3b", -19, 0, 0, -9, 19, 0, 0, 9);
            poly(["#b95249", "#446a8c", "#a46648", "#686091"][variant], -15, 0, 0, -7, 15, 0, 0, 7);
        }
        else if (kit === "building") {
            const roof = ["#bf5842", "#487c95", "#965843", "#687695"][variant];
            poly("#141d3399", -19, 0, 7, 13, 30, 3, 5, -7);
            poly("#e9cc95", -16, -12, 0, -4, 0, 11, -16, 3);
            poly("#a78064", 0, -4, 17, -13, 17, 2, 0, 11);
            poly("#4c3434", 4, -1, 10, -4, 10, 6, 4, 9);
            poly("#ffe395", -13, -7, -6, -4, -6, 2, -13, -1);
            poly("#fff1bb", -16, -12, -8, -26, 0, -4);
            poly("#542f30", -21, -10, -8, -28, 10, -37, 22, -16, 0, -4, -8, -23);
            poly(roof, -8, -28, 10, -37, 22, -18, 1, -7);
            for (let i = 0; i < 4; i++)
                poly("#ffe0a34d", -7 + i * 2, -27 + i * 4, 10 + i * 2, -35 + i * 4, 11 + i * 2, -34 + i * 4, -6 + i * 2, -26 + i * 4);
            poly("#ffdca6", -20, -12, -8, -29, 10, -38, -7, -27);
        }
        c.restore();
        illuminate(c, light, kit, prop && !interior, variant);
        atlas.set(key, tile);
        return tile;
    }
    class Panel {
        canvas;
        container = document.createElement("div");
        controls = document.createElement("div");
        label = document.createElement("div");
        dialog = document.createElement("dialog");
        manualLight = "Day";
        lightSelect = document.createElement("select");
        get light() {
            return this.scene?.atmosphere?.light ?? this.manualLight;
        }
        zoom = 1;
        panX = 0;
        panY = 0;
        drag;
        moved = false;
        recenter() {
            this.panX = this.panY = 0;
            this.drag = undefined;
        }
        zoomBy(factor, x = 0, y = 0) {
            const zoom = Math.max(0.45, Math.min(3, this.zoom * factor));
            // Pan is expressed in tile widths. Keep the hovered tile fixed.
            if (this.cell > 0) {
                this.panX += x / this.cell * (this.zoom / zoom - 1);
                this.panY += y / this.cell * (this.zoom / zoom - 1);
            }
            this.zoom = zoom;
        }
        rotation = 0;
        floor = 0;
        scene = null;
        key = "";
        area = "";
        points = [];
        cell = 0;
        floorSelect = document.createElement("select");
        population = document.createElement("dialog");
        populationSources = document.createElement("div");
        populationTitle = document.createElement("strong");
        populationTotals = document.createElement("p");
        figures = { players: true, npcs: true };
        previewDialog = document.createElement("dialog");
        landings = [];
        landing;
        contextFloors = new Set();
        cutaway = document.createElement("button");
        names = document.createElement("button");
        stairsButton = document.createElement("button");
        expand = document.createElement("button");
        active = false;
        constructor(canvas = document.createElement("canvas")) {
            this.canvas = canvas;
            canvas.id = "terrain-canvas";
            canvas.setAttribute("role", "img");
            this.container.className = "tile-panel";
            this.dialog.className = "tile-dialog";
            this.dialog.setAttribute("aria-label", "Terrain map");
            this.label.className = "tile-location";
            this.controls.className = "tile-actions";
            this.floorSelect.setAttribute("aria-label", "View floor");
            this.floorSelect.onchange = () => {
                this.landing = undefined;
                this.recenter();
                this.floor = Number(this.floorSelect.value);
                this.paint();
            };
            const light = this.lightSelect;
            light.setAttribute("aria-label", "Terrain lighting");
            const choices = Object.keys(lighting);
            for (const name of choices)
                light.add(new Option(name, name));
            light.onchange = () => {
                this.manualLight = choices[light.selectedIndex] ?? "Day";
                this.paint();
            };
            this.controls.append(this.floorSelect, light);
            const button = (name, title, run, b = document.createElement("button")) => {
                b.type = "button";
                b.textContent = name;
                b.title = title;
                b.setAttribute("aria-label", title);
                b.onclick = () => {
                    run();
                    this.paint();
                };
                this.controls.append(b);
            };
            button("↶", "Rotate left", () => (this.rotation = (this.rotation + 3) % 4));
            button("↷", "Rotate right", () => (this.rotation = (this.rotation + 1) % 4));
            button("−", "Zoom out", () => this.zoomBy(0.8));
            button("+", "Zoom in", () => this.zoomBy(1.25));
            this.previewDialog.setAttribute("aria-label", "Stair landing preview");
            this.previewDialog.style.cssText =
                "width:min(320px,94vw);max-height:92dvh;overflow:auto;background:#10232d;color:#ddf3ef;border:1px solid #416171;border-radius:10px;padding:14px;font:14px/1.6 system-ui;overflow-wrap:anywhere";
            const population = this.population;
            population.setAttribute("aria-label", "Current room population");
            population.style.cssText = this.previewDialog.style.cssText;
            this.populationTotals.setAttribute("role", "status");
            population.append(this.populationTitle, this.populationTotals, this.populationSources);
            for (const key of ["players", "npcs"]) {
                const label = document.createElement("label");
                label.style.cssText = "display:flex;align-items:center;gap:8px;min-height:32px;color:" +
                    (key === "players" ? "#7deaff" : "#ffa56d");
                const toggle = document.createElement("input");
                toggle.type = "checkbox";
                toggle.checked = this.figures[key];
                toggle.onchange = () => {
                    this.figures[key] = toggle.checked;
                    this.paint();
                };
                label.append(toggle, key === "players" ? "Show player figures" : "Show NPC figures");
                population.append(label);
            }
            const help = document.createElement("p");
            help.textContent = "Zoom in to see up to four figures of each type on your floor. " +
                "The game may include you in the player count. To check missing totals, open " +
                "Log → Inspect room data → Preview sources and enable player and NPC counts in 3D. " +
                "The GMCP or MSDP room ID must match your current room.";
            const close = document.createElement("button");
            close.type = "button";
            close.textContent = "Done";
            close.onclick = () => population.close();
            population.append(help, close);
            document.body.append(this.previewDialog, population);
            const inspect = document.createElement("button");
            inspect.setAttribute("aria-haspopup", "dialog");
            button("Population", "Inspect current room population", () => {
                if (!this.active || !this.scene)
                    return;
                this.describePopulation(this.scene);
                population.showModal();
            }, inspect);
            button("Stairs", "Preview stair landings", () => this.preview(0), this.stairsButton);
            for (const delta of [1, -1]) {
                const name = delta === 1 ? "Above" : "Below";
                const toggle = document.createElement("button");
                toggle.setAttribute("aria-pressed", "false");
                button(name, "Outline rooms one floor " + name.toLowerCase(), () => {
                    if (!this.contextFloors.delete(delta))
                        this.contextFloors.add(delta);
                    toggle.setAttribute("aria-pressed", String(this.contextFloors.has(delta)));
                }, toggle);
            }
            this.cutaway.setAttribute("aria-pressed", "false");
            button("Cutaway", "Show buildings without roofs", () => {
                this.cutaway.setAttribute("aria-pressed", String(this.cutaway.getAttribute("aria-pressed") !== "true"));
            }, this.cutaway);
            this.names.setAttribute("aria-pressed", "false");
            button("Names", "Show room names", () => {
                this.names.setAttribute("aria-pressed", String(this.names.getAttribute("aria-pressed") !== "true"));
            }, this.names);
            button("Fit", "Fit current floor", () => {
                this.landing = undefined;
                this.recenter();
                this.zoom = 1;
                this.rotation = 0;
                this.floor = this.scene.rooms[0].z;
            });
            button("Expand", "Expand terrain map", () => {
                if (this.dialog.open) {
                    this.dialog.close();
                    return;
                }
                this.dialog.append(this.controls, this.canvas, this.label);
                this.dialog.showModal();
                this.expand.textContent = "×";
                this.expand.title = "Close terrain map";
                this.expand.setAttribute("aria-label", this.expand.title);
                this.expand.focus();
            }, this.expand);
            this.dialog.onclose = () => {
                if (this.dialog.open)
                    return;
                this.container.append(this.controls, this.label);
                if (this.scene)
                    this.label.before(this.canvas);
                this.expand.textContent = "Expand";
                this.expand.title = "Expand terrain map";
                this.expand.setAttribute("aria-label", this.expand.title);
                if (this.active)
                    this.expand.focus();
                this.paint();
            };
            canvas.tabIndex = 0;
            canvas.title = "Drag or use arrow keys to pan. Click to focus for wheel zoom. Home recenters.";
            canvas.setAttribute("aria-description", canvas.title);
            canvas.style.touchAction = "none";
            canvas.onkeydown = (e) => {
                if (!this.active || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || e.isComposing)
                    return;
                switch (e.key) {
                    case "ArrowLeft":
                        this.panX += 0.5;
                        break;
                    case "ArrowRight":
                        this.panX -= 0.5;
                        break;
                    case "ArrowUp":
                        this.panY += 0.25;
                        break;
                    case "ArrowDown":
                        this.panY -= 0.25;
                        break;
                    case "Home":
                        this.recenter();
                        break;
                    default: return;
                }
                e.preventDefault();
                e.stopPropagation();
                this.paint();
            };
            canvas.onwheel = (e) => {
                if (!this.active || (!this.dialog.open && document.activeElement !== canvas) ||
                    !e.deltaY || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey)
                    return;
                e.preventDefault();
                const rect = canvas.getBoundingClientRect();
                this.zoomBy(e.deltaY > 0 ? 0.8 : 1.25, e.clientX - rect.left - rect.width / 2, e.clientY - rect.top - rect.height / 2);
                this.paint();
            };
            canvas.onpointerdown = (e) => {
                if (!this.active || !e.isPrimary || e.button !== 0)
                    return;
                this.moved = false;
                this.drag = { id: e.pointerId, x: e.clientX, y: e.clientY };
                canvas.setPointerCapture(e.pointerId);
            };
            canvas.onlostpointercapture = (e) => {
                if (this.drag?.id === e.pointerId) {
                    this.drag = undefined;
                    canvas.style.cursor = "grab";
                }
            };
            this.canvas.onpointermove = (e) => {
                if (this.active && this.drag?.id === e.pointerId && this.cell > 0) {
                    const dx = e.clientX - this.drag.x, dy = e.clientY - this.drag.y;
                    if (!this.moved && Math.hypot(dx, dy) < 4)
                        return;
                    this.moved = true;
                    this.drag.x = e.clientX;
                    this.drag.y = e.clientY;
                    this.panX += dx / this.cell;
                    this.panY += dy / this.cell;
                    canvas.style.cursor = "grabbing";
                    this.paint();
                    return;
                }
                if (!this.active)
                    return;
                const point = this.pointAt(e);
                this.canvas.style.cursor = this.landings.some(([from]) => from === point?.room) ? "pointer" : "grab";
                this.describe(point?.room);
            };
            this.canvas.onclick = (e) => {
                if (this.moved)
                    return;
                const point = this.pointAt(e);
                this.preview(this.landings.findIndex(([from]) => from === point?.room));
            };
            this.canvas.onpointerleave = () => this.describe();
            this.container.append(this.controls, this.label);
            document.body.append(this.dialog);
            new ResizeObserver(() => {
                if (this.active)
                    this.paint();
            }).observe(canvas);
        }
        pointAt(event) {
            const rect = this.canvas.getBoundingClientRect();
            return this.points.find((p) => Math.abs(event.clientX - rect.left - p.x) + 2 * Math.abs(event.clientY - rect.top - p.y) <
                this.cell * 0.5);
        }
        // Inspection only. A link does not guarantee a walkable route.
        preview(index) {
            if (!this.active || !this.scene || !this.landings.length || index < 0)
                return;
            const dialog = this.previewDialog;
            const count = this.landings.length;
            const [from, room] = this.landings[index];
            const title = document.createElement("strong");
            title.textContent =
                (room.z > from.z ? "↑ " : "↓ ") + "Z " + room.z + " · " + (room.name || this.area) + " #" + room.id;
            const detail = document.createElement("div");
            detail.textContent = "Linked to " + (from.name || this.area) + " #" + from.id + " on Z " + from.z +
                (from.oneWay?.includes(room.id) ? " · One-way to landing" :
                    room.oneWay?.includes(from.id) ? " · Return only" : "") +
                doorText(from, room.id) + (doorText(room, from.id) ? " · Landing side" + doorText(room, from.id) : "");
            const thumb = document.createElement("canvas");
            thumb.width = 560;
            thumb.height = 336;
            thumb.style.cssText = "display:block;position:static;width:100%;height:auto;min-height:0";
            thumb.setAttribute("aria-label", "Landing terrain " + (room.kit ?? "unknown") + " · Env " + room.environment + " · " + this.light);
            thumb.setAttribute("role", "img");
            const c = thumb.getContext("2d");
            c.fillStyle = lighting[this.light][1];
            c.fillRect(0, 0, 560, 336);
            const nearby = [];
            for (const r of this.scene.rooms) {
                let x = r.x - room.x, y = r.y - room.y;
                if (r.z !== room.z || Math.max(Math.abs(x), Math.abs(y)) > 1)
                    continue;
                for (let i = 0; i < this.rotation; i++)
                    [x, y] = [y, -x];
                nearby.push({ room: r, x: 280 + (x + y) * 84, y: 176 + (x - y) * 42 });
            }
            for (const p of nearby.sort((a, b) => a.y - b.y)) {
                c.globalAlpha = room.id === p.room.id ? 1 : 0.62;
                for (const prop of [false, true]) {
                    const tile = material(p.room, prop, this.light, this.cutaway.getAttribute("aria-pressed") === "true");
                    if (tile)
                        c.drawImage(tile, p.x - 84, p.y - 115.5, 168, 182);
                }
            }
            c.globalAlpha = 1;
            c.strokeStyle = "#84ffe1";
            c.lineWidth = 5;
            c.beginPath();
            c.moveTo(280, 134);
            c.lineTo(364, 176);
            c.lineTo(280, 218);
            c.lineTo(196, 176);
            c.closePath();
            c.stroke();
            const controls = document.createElement("div");
            controls.className = "tile-actions";
            const action = (text, run) => {
                const b = document.createElement("button");
                b.type = "button";
                b.textContent = text;
                b.onclick = run;
                controls.append(b);
                return b;
            };
            if (count > 1) {
                action("‹", () => this.preview((index + count - 1) % count)).setAttribute("aria-label", "Previous landing");
                controls.append(index + 1 + " / " + count);
                action("›", () => this.preview((index + 1) % count)).setAttribute("aria-label", "Next landing");
            }
            action("View Z " + room.z, () => {
                dialog.close();
                this.recenter();
                this.floor = room.z;
                this.landing = room;
                this.paint();
            });
            action("Cancel", () => dialog.close());
            const focus = document.activeElement?.getAttribute("aria-label");
            dialog.replaceChildren(title, detail, thumb, controls);
            if (!dialog.open)
                dialog.showModal();
            else if (focus)
                Array.from(controls.querySelectorAll("button"))
                    .find((b) => b.getAttribute("aria-label") === focus)
                    ?.focus();
        }
        describePopulation(scene) {
            const home = scene.rooms[0];
            this.populationTitle.textContent = (home.name || this.area) + " #" + home.id + " · Z " + home.z;
            const missing = "unavailable";
            const text = "Players " + (scene.occupants?.players ?? missing) +
                " · NPCs " + (scene.occupants?.npcs ?? missing);
            const sources = [
                scene.occupants?.playerSource && "Players from " + scene.occupants.playerSource,
                scene.occupants?.npcSource && "NPCs from " + scene.occupants.npcSource,
            ].filter(Boolean).join(" • ");
            if (this.populationSources.textContent !== sources)
                this.populationSources.textContent = sources;
            if (this.populationTotals.textContent !== text)
                this.populationTotals.textContent = text;
        }
        lastScene = "";
        update(area, scene, open) {
            const signature = scene ? JSON.stringify([area, scene, open]) : "";
            if (signature === this.lastScene && this.container.hidden === !scene)
                return;
            this.lastScene = signature;
            if (this.previewDialog.open)
                this.previewDialog.close();
            this.landing = scene?.rooms.find((r) => r.id === this.landing?.id && r.z === this.floor);
            this.active = !!scene && open;
            this.container.hidden = !scene;
            if (!this.active)
                this.drag = undefined;
            if (!this.active && this.dialog.open)
                this.dialog.close();
            if (this.population.open) {
                if (!open || !scene || area !== this.area || scene.rooms[0].id !== this.scene?.rooms[0].id)
                    this.population.close();
                else
                    this.describePopulation(scene);
            }
            this.scene = scene;
            this.lightSelect.value = this.light;
            this.lightSelect.disabled = !!scene?.atmosphere?.light;
            this.lightSelect.title = this.lightSelect.disabled
                ? "Lighting follows room data. Change it in Log → Inspect room data."
                : "Preview lighting locally";
            if (!scene)
                this.canvas.remove();
            else if (!this.canvas.parentNode)
                this.label.before(this.canvas);
            if (!scene) {
                this.key = "";
                return;
            }
            const home = scene.rooms[0];
            const floors = [...new Set(scene.rooms.map((r) => r.z))].sort((a, b) => b - a);
            const key = JSON.stringify([area, home.id, home.z, floors]);
            if (key !== this.key) {
                this.recenter();
                this.landing = undefined;
                this.key = key;
                this.floor = home.z;
                this.floorSelect.replaceChildren(...floors.map((z) => new Option("Z " + z + (z === home.z ? " •" : ""), String(z))));
            }
            this.area = area;
            if (this.active)
                this.paint();
        }
        describe(room) {
            if (!this.active || !this.scene)
                return;
            const home = this.scene.rooms[0];
            const r = room ?? this.landing ?? (home.z === this.floor ? home : undefined);
            this.label.textContent = r
                ? (r.name || this.area) +
                    "  ·  #" +
                    r.id +
                    "  ·  " +
                    (r.kit ?? "unknown") +
                    (r.live ? " (live)" : "") +
                    "  ·  Env " +
                    r.environment + (r.id === home.id ? countText(this.scene) : "") + exitText(r)
                : this.area + "  ·  Floor " + this.floor;
        }
        paint() {
            if (!this.active || !this.scene)
                return;
            const { canvas, scene } = this;
            this.floorSelect.value = String(this.floor);
            const w = canvas.clientWidth, h = canvas.clientHeight;
            if (!w || !h)
                return;
            const ratio = Math.min(devicePixelRatio, 4096 / Math.max(w, h));
            canvas.width = w * ratio;
            canvas.height = h * ratio;
            const c = canvas.getContext("2d");
            c.scale(ratio, ratio);
            const sky = c.createRadialGradient(w / 2, h * 0.45, 0, w / 2, h * 0.45, Math.max(w, h) * 0.65);
            sky.addColorStop(0, lighting[this.light][0]);
            sky.addColorStop(1, lighting[this.light][1]);
            c.fillStyle = sky;
            c.fillRect(0, 0, w, h);
            const home = scene.rooms[0], centre = this.landing ?? home, projected = new Map();
            let minX = Infinity, minY = Infinity, right = -Infinity, bottom = -Infinity;
            let maxX = 0, maxY = 0;
            const outlines = [];
            for (const room of scene.rooms) {
                const delta = room.z - this.floor;
                if (delta !== 0 && !this.contextFloors.has(delta))
                    continue;
                let x = room.x - centre.x, y = room.y - centre.y;
                for (let i = 0; i < this.rotation; i++)
                    [x, y] = [y, -x];
                const p = { room, x: (x + y) * 0.5, y: (x - y) * 0.25 };
                if (delta !== 0) {
                    p.y -= delta * 0.65;
                    outlines.push(p);
                }
                else
                    projected.set(room.id, p);
                maxX = Math.max(maxX, Math.abs(p.x));
                maxY = Math.max(maxY, Math.abs(p.y));
                minX = Math.min(minX, p.x);
                minY = Math.min(minY, p.y);
                right = Math.max(right, p.x);
                bottom = Math.max(bottom, p.y);
            }
            this.cell = Math.min(135, (w - 8) / (2 * maxX + 1.2), (h - 10) / (2 * maxY + 1.2)) * this.zoom;
            if (this.cell <= 0)
                return;
            // Keep at least one tile center within each viewport axis.
            const limitX = (w / 2 - 4) / this.cell, limitY = (h / 2 - 4) / this.cell;
            this.panX = Math.max(-right - limitX, Math.min(limitX - minX, this.panX));
            this.panY = Math.max(-bottom - limitY - 0.1, Math.min(limitY - minY - 0.1, this.panY));
            this.points = [...projected.values()].sort((a, b) => a.y - b.y);
            const size = this.cell;
            // Context floors never take clicks, labels or exits from the active floor.
            if (outlines.length) {
                c.save();
                c.translate(w / 2 + this.panX * size, h / 2 + (this.panY + 0.1) * size);
                for (const p of outlines) {
                    const above = p.room.z > this.floor;
                    c.strokeStyle = above ? "#77dbffaf" : "#edc487af";
                    c.setLineDash(above ? [] : [4, 3]);
                    c.beginPath();
                    c.moveTo((p.x - 0.48) * size, p.y * size);
                    c.lineTo(p.x * size, (p.y - 0.24) * size);
                    c.lineTo((p.x + 0.48) * size, p.y * size);
                    c.lineTo(p.x * size, (p.y + 0.24) * size);
                    c.closePath();
                    c.stroke();
                }
                c.restore();
            }
            const stamp = (p, prop) => {
                const tile = material(p.room, prop, this.light, this.cutaway.getAttribute("aria-pressed") === "true");
                if (!tile)
                    return;
                c.drawImage(tile, p.x - size / 2, p.y - (size * 66) / 96, size, (size * 104) / 96);
            };
            for (const p of this.points) {
                p.x = w / 2 + (p.x + this.panX) * size;
                p.y = h * 0.5 + size * 0.1 + (p.y + this.panY) * size;
                stamp(p, false);
            }
            // Draw only actual exits, never infer a walkable link from adjacency.
            const levels = new Map(scene.rooms.map((r) => [r.id, r]));
            this.landings = [];
            const stairs = new Map();
            for (const [from, to] of scene.edges) {
                const p = projected.get(from), q = projected.get(to);
                if (p && q) {
                    c.beginPath();
                    c.moveTo(p.x, p.y);
                    c.lineTo(q.x, q.y);
                    c.strokeStyle = "#302618a6";
                    c.lineWidth = Math.max(2, size * 0.13);
                    c.stroke();
                    c.strokeStyle = "#efd69d";
                    c.lineWidth = Math.max(1, size * 0.075);
                    c.stroke();
                }
                else if (p || q) {
                    const remote = levels.get(p ? to : from);
                    if (remote !== undefined) {
                        const local = (p ?? q).room;
                        this.landings.push([local, remote]);
                        const id = local.id, sign = remote.z > this.floor ? "↑" : "↓";
                        stairs.set(id, stairs.has(id) && stairs.get(id) !== sign ? "↕" : sign);
                    }
                }
            }
            for (const p of this.points)
                stamp(p, true);
            const weather = scene.atmosphere?.weather;
            if (weather)
                drawWeather(c, w, h, weather);
            // Adjacent isometric rows are a quarter tile apart. Leave space
            // between labels even on dense floors, and keep the compass clear.
            const names = this.names.getAttribute("aria-pressed") === "true";
            this.names.title = names && size < 80 ? "Zoom in to see room names" : "Show room names";
            if (names && size >= 80) {
                c.save();
                c.font = "12px system-ui";
                c.textAlign = "center";
                c.textBaseline = "middle";
                const limit = Math.min(180, size * 0.78);
                for (const p of this.points) {
                    const name = p.room.name.trim();
                    const y = p.y + size * 0.16;
                    if (!name || p.x < 0 || p.x > w || y < 10 || y > h - 10 || (p.x > w - 130 && y < 32))
                        continue;
                    let label = name;
                    if (c.measureText(name).width > limit) {
                        const chars = Array.from(name);
                        let low = 0, high = chars.length;
                        while (low < high) {
                            const mid = Math.ceil((low + high) / 2);
                            if (c.measureText(chars.slice(0, mid).join("") + "…").width <= limit)
                                low = mid;
                            else
                                high = mid - 1;
                        }
                        label = chars.slice(0, low).join("") + "…";
                    }
                    const width = c.measureText(label).width + 8;
                    if (p.x < width / 2 || p.x + width / 2 > w)
                        continue;
                    c.fillStyle = "#0b1821e8";
                    c.fillRect(p.x - width / 2, y - 9, width, 18);
                    c.fillStyle = p.room.id === home.id ? "#ffdc80" : "#f1f6ff";
                    c.fillText(label, p.x, y);
                }
                c.restore();
            }
            drawExits(c, scene, projected);
            for (const p of this.points) {
                const stair = stairs.get(p.room.id);
                if (!stair)
                    continue;
                c.font = "bold 14px sans-serif";
                c.textAlign = "center";
                c.lineWidth = 3;
                c.strokeStyle = "#122533";
                c.strokeText(stair, p.x + size * 0.23, p.y + 4);
                c.fillStyle = "#fff3cd";
                c.fillText(stair, p.x + size * 0.23, p.y + 4);
            }
            this.stairsButton.hidden = !this.landings.length;
            if (this.landing) {
                const p = projected.get(this.landing.id);
                c.beginPath();
                c.ellipse(p.x, p.y, size * 0.44, size * 0.22, 0, 0, Math.PI * 2);
                c.strokeStyle = "#84ffe1";
                c.lineWidth = 2;
                c.stroke();
            }
            const player = projected.get(home.id);
            if (player) {
                if (scene.occupants)
                    drawOccupants(c, player, {
                        players: this.figures.players ? scene.occupants.players : null,
                        npcs: this.figures.npcs ? scene.occupants.npcs : null,
                    }, size);
                const r = Math.max(5, Math.min(16, size * 0.22));
                c.save();
                c.translate(player.x, player.y);
                c.beginPath();
                c.ellipse(0, 0, r, r * 0.55, 0, 0, 2 * Math.PI);
                c.lineWidth = 5;
                c.strokeStyle = "#472f23";
                c.stroke();
                c.strokeStyle = "#ffdc80";
                c.lineWidth = 2;
                c.stroke();
                path(c, "#fff3ac", 0, -r * 2.4, r * 0.57, -r * 1.4, 0, -2, -r * 0.57, -r * 1.4);
                path(c, "#f49339", 0, -r * 2.4, r * 0.57, -r * 1.4, 0, -2);
                c.restore();
            }
            if (player && scene.occupants) {
                const text = countText(scene).slice(3);
                c.save();
                c.font = "bold 12px system-ui";
                c.textBaseline = "middle";
                c.textAlign = "left";
                const width = c.measureText(text).width + 16;
                if (text && width + 60 <= w && h > 32) {
                    c.fillStyle = "#0b1821ee";
                    c.fillRect(6, 5, width, 21);
                    c.fillStyle = "#c2faf0";
                    c.fillText(text, 14, 16);
                }
                c.restore();
            }
            c.fillStyle = "#acd0c9";
            c.font = "bold 12px sans-serif";
            c.textAlign = "right";
            c.fillText(["↗", "↘", "↙", "↖"][this.rotation] + " N", w - 9, 18);
            canvas.setAttribute("aria-label", this.area +
                ", terrain, floor " +
                this.floor +
                ", " +
                this.points.length +
                " rooms, north " +
                ["northeast", "southeast", "southwest", "northwest"][this.rotation] +
                (home.live && home.z === this.floor ? ", live terrain " + home.kit : "") +
                ", " + this.light.toLowerCase() + " lighting" + (weather ? ", " + weather.toLowerCase() : "") +
                (home.z === this.floor ? exitText(home) + countText(scene) : ""));
            this.describe();
            if (names && size < 80)
                this.label.textContent = "Zoom in for names · " + this.label.textContent;
        }
    }
    TerrainView.Panel = Panel;
})(TerrainView || (TerrainView = {}));
