"use strict";
// Geyser.Label:echo emits a small HTML dialect. Build only known DOM nodes;
// never inject package HTML, event attributes, URLs or arbitrary style sheets.
var Widgets;
(function (Widgets) {
    // Fonts in packages. Their names start with "Mist Package" here, so that
    // they never change the client's own menus.
    let packaged = new Set();
    let fontsAdded = 0;
    const faces = new Map();
    function fontName(family) {
        return packaged.has(family.toLowerCase()) ? '"Mist Package ' + family + '"' : family;
    }
    function packageFonts([added, names]) {
        if (added === fontsAdded)
            return;
        fontsAdded = added;
        packaged = new Set(names.map(name => name.toLowerCase()));
        void loadFonts(added).catch(() => { });
    }
    async function loadFonts(added) {
        const get = async (query) => {
            const reply = await fetch("/package-fonts" + query, { headers: auth });
            if (!reply.ok)
                throw Error(String(reply.status));
            return reply;
        };
        const list = await (await get("")).json();
        await Promise.all(list.filter(font => !faces.has(font.id)).map(async (font) => {
            const data = await (await get("?id=" + font.id)).arrayBuffer();
            const loaded = await Promise.all(font.faces.map(({ family, weight, italic, stretch }) => new FontFace("Mist Package " + family, data, { weight, stretch, style: italic ? "italic" : "normal" }).load()));
            if (added !== fontsAdded || faces.has(font.id))
                return;
            faces.set(font.id, loaded);
            for (const face of loaded)
                OwnWindow.addFont(face);
        }).map(font => font.catch(() => { })));
        if (added !== fontsAdded)
            return;
        for (const [id, old] of faces)
            if (!list.some(font => font.id === id)) {
                for (const face of old)
                    OwnWindow.removeFont(face);
                faces.delete(id);
            }
        // The browser does not tell of fonts that were loaded before they were added.
        document.fonts.dispatchEvent(new Event("loadingdone"));
    }
    // Qt accepts alpha as a byte, CSS uses a fraction.
    function color(value) {
        const parts = /^rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)$/i.exec(value);
        if (parts)
            return "rgba(" + parts.slice(1, 4).join(",") + "," + Number(parts[4]) / 255 + ")";
        return /^(?:#[0-9a-f]{3,8}|[a-z]+|rgba?\([0-9,. %]+\))$/i.test(value) ? value : "";
    }
    // Qt gradients contain nested rgb() commas and stop: declarations. Parse
    // only known fields, then build a new CSS value from numbers and colors.
    function gradient(value) {
        if (value.length > 4096)
            return "";
        const match = /^q(linear|radial|conical)gradient\s*\(([\s\S]*)\)$/i.exec(value);
        if (!match)
            return "";
        const kind = match[1].toLowerCase();
        const fields = kind === "linear" ? ["x1", "y1", "x2", "y2"] :
            kind === "radial" ? ["cx", "cy", "radius", "fx", "fy"] : ["cx", "cy", "angle"];
        const coords = new Map();
        const stops = [];
        let spread = "pad";
        const number = (s) => /^[-+]?(?:\d+\.?\d*|\.\d+)$/.test(s) ? Number(s) : NaN;
        for (const part of match[2].split(/,(?=\s*[a-z0-9]+\s*:)/i)) {
            const colon = part.indexOf(":");
            if (colon < 0)
                return "";
            const key = part.slice(0, colon).trim().toLowerCase();
            const raw = part.slice(colon + 1).trim();
            if (key === "stop") {
                const split = raw.search(/\s/);
                const at = number(raw.slice(0, split));
                const ink = color(raw.slice(split).trim());
                if (split < 0 || !(at >= 0 && at <= 1) || !ink || !CSS.supports("color", ink) || stops.length >= 64)
                    return "";
                stops.push([at, ink]);
            }
            else if (key === "spread" && /^(pad|repeat|reflect)$/i.test(raw)) {
                spread = raw.toLowerCase();
            }
            else {
                const n = number(raw);
                if (!fields.includes(key) || !Number.isFinite(n) || Math.abs(n) > 3600)
                    return "";
                coords.set(key, n);
            }
        }
        if (stops.length < 2)
            return "";
        stops.sort(([a], [b]) => a - b);
        const pct = (n) => Number((100 * n).toFixed(6)) + "%";
        let axis;
        let start = 0, length = 1;
        if (kind === "linear") {
            // Project the Qt endpoints onto the CSS gradient line. CSS corner
            // keywords keep diagonal fills proportional when a gauge resizes.
            const x = coords.get("x1") ?? 0, y = coords.get("y1") ?? 0;
            const dx = (coords.get("x2") ?? 1) - x, dy = (coords.get("y2") ?? 1) - y;
            const span = Math.abs(dx) + Math.abs(dy);
            if (span < 0.000001)
                return "";
            start = (x * dx + y * dy - Math.min(0, dx) - Math.min(0, dy)) / span;
            length = (dx * dx + dy * dy) / span;
            axis = Math.abs(dx) === Math.abs(dy)
                ? "to " + (dy < 0 ? "top " : "bottom ") + (dx < 0 ? "left" : "right")
                : Math.atan2(dx, -dy) * 180 / Math.PI + "deg";
        }
        else {
            const center = " at " + pct(coords.get("cx") ?? 0.5) + " " + pct(coords.get("cy") ?? 0.5);
            if (kind === "radial") {
                const radius = coords.get("radius") ?? 0.5;
                if (radius <= 0)
                    return "";
                axis = "ellipse " + pct(radius) + " " + pct(radius) + center;
            }
            else {
                // Qt starts at the right and rotates counterclockwise.
                axis = "from " + (90 - (coords.get("angle") ?? 0)) + "deg" + center;
                stops.reverse();
                for (const stop of stops)
                    stop[0] = 1 - stop[0];
                spread = "pad";
            }
        }
        if (spread !== "pad") {
            if (stops[0][0] > 0)
                stops.unshift([0, stops[0][1]]);
            if (stops.at(-1)[0] < 1)
                stops.push([1, stops.at(-1)[1]]);
            if (spread === "reflect")
                for (const [at, ink] of stops.slice(0, -1).reverse())
                    stops.push([2 - at, ink]);
        }
        const name = kind === "conical" ? "conic" : kind;
        const list = stops.map(([at, ink]) => ink + " " + pct(start + length * at));
        return (spread === "pad" ? "" : "repeating-") + name + "-gradient(" + axis + ", " + list.join(", ") + ")";
    }
    function apply(node, css) {
        let labelText;
        // Inline declarations and non-label widget defaults.
        const rule = css.slice(css.indexOf("{") + 1).split("}")[0];
        for (const pair of rule.split(";")) {
            const colon = pair.indexOf(":");
            if (colon < 0)
                continue;
            const value = pair.slice(colon + 1).trim();
            if (!value)
                continue;
            const key = pair.slice(0, colon).trim().toLowerCase();
            switch (key) {
                case "background":
                case "background-color":
                    if (color(value) && CSS.supports("color", color(value))) {
                        node.style.backgroundColor = color(value);
                        node.style.backgroundImage = "none";
                    }
                    else {
                        const image = gradient(value);
                        if (image)
                            node.style.backgroundImage = image;
                    }
                    break;
                case "color":
                    if (color(value))
                        node.style.color = color(value);
                    break;
                case "font-size":
                case "border-top-left-radius":
                case "border-top-right-radius":
                case "border-bottom-left-radius":
                case "border-bottom-right-radius":
                case "border-radius":
                    if (/^\d{1,2}(?:px|pt)$/.test(value))
                        node.style.setProperty(key, value);
                    break;
                case "padding":
                case "padding-top":
                case "padding-right":
                case "padding-bottom":
                case "padding-left":
                    // Qt reads a plain number as pixels; only the shorthand takes several.
                    if (/^\d{1,4}(?:px)?(?:\s+\d{1,4}(?:px)?){0,3}$/.test(value) && (key === "padding" || !/\s/.test(value)))
                        node.style.setProperty(key, value.replace(/\d+(?!\d|px)/g, "$&px"));
                    break;
                case "margin":
                case "border-width":
                    if (/^\d{1,4}px(?:\s+\d{1,4}px){0,3}$/.test(value))
                        node.style.setProperty(key, value);
                    break;
                case "min-width":
                case "min-height":
                case "max-width":
                case "max-height":
                    if (/^\d{1,4}px$/.test(value))
                        node.style.setProperty(key, value);
                    break;
                case "border-style":
                    if (/^(none|solid|dashed|dotted|double)$/i.test(value))
                        node.style.setProperty(key, value);
                    break;
                case "border-color":
                    if (color(value))
                        node.style.setProperty(key, color(value));
                    break;
                case "font-family": {
                    const family = value.replace(/^(["'])([^"']+)\1$/, "$2");
                    if (/^(Consolas|DejaVu Sans Mono|Courier New|Liberation Mono|ui-monospace|monospace|sans-serif|serif)$/i.test(family) || packaged.has(family.toLowerCase()))
                        node.style.setProperty(key, fontName(family));
                    break;
                }
                case "qproperty-text":
                    labelText = /^(["'])(.{0,2048})\1$/.exec(value)?.[2];
                    break;
                case "qproperty-alignment":
                    if (/AlignTop/.test(value))
                        node.style.justifyContent = "flex-start";
                    if (/AlignBottom/.test(value))
                        node.style.justifyContent = "flex-end";
                    if (/AlignH?Center/.test(value))
                        node.style.textAlign = "center";
                    if (/AlignRight/.test(value))
                        node.style.textAlign = "right";
                    break;
                case "font-weight":
                case "font-style":
                case "text-align":
                case "text-decoration":
                    if (/^[a-z0-9 -]+$/i.test(value))
                        node.style.setProperty(key, value);
                    break;
                case "border-top":
                case "border-bottom":
                case "border-left":
                case "border-right":
                case "border": {
                    if (/^(?:none|0(?:px)?)$/i.test(value))
                        node.style.setProperty(key, "none");
                    const border = /^(\d{1,2}px)\s+(solid|dashed|dotted)\s+(.+)$/i.exec(value);
                    if (border && color(border[3]))
                        node.style.setProperty(key, border[1] + " " + border[2] + " " + color(border[3]));
                    break;
                }
            }
        }
        return labelText;
    }
    Widgets.apply = apply;
    // Match a small set of Qt class names and optional object names ourselves.
    // Neither the selector nor the source sheet goes into a browser stylesheet.
    const classes = {
        label: ["QLabel", "TLabel"],
        miniconsole: ["TConsole", "TTextEdit"],
        scrollbox: ["QScrollArea", "TScrollBox"],
        commandline: ["QLineEdit", "TCommandLine", "QPlainTextEdit"],
        userwindow: ["QDockWidget"],
        textedit: ["QTextEdit", "QPlainTextEdit"],
        toolbar: ["QToolBar"],
        button: ["QAbstractButton", "QPushButton", "QToolButton"],
    };
    const states = new Map([["hover", 1], ["pressed", 2], ["focus", 4]]);
    let appSheet = "", profileSheet = "";
    let mainFont = 14;
    let rules = [];
    Widgets.styleRevision = 0;
    let restoreLog = () => { };
    function setAppStyle(sheet = "", profile = "", points = 14) {
        if (sheet === appSheet && profile === profileSheet && points === mainFont)
            return;
        appSheet = sheet;
        profileSheet = profile;
        Widgets.styleRevision++;
        // Qt applies the closer widget sheet after the application sheet,
        // regardless of selector specificity across these two scopes.
        rules = parseRules(sheet).concat(parseRules(profile));
        const scratch = document.createElement("div");
        restoreLog();
        const log = el("log");
        if (mainFont !== points) {
            mainFont = points;
            log.style.fontSize = Math.min(96, points) + "pt";
        }
        applyApp(scratch, "miniconsole", "main");
        const prior = Array.from(scratch.style, key => {
            const value = scratch.style.getPropertyValue(key);
            const before = log.style.getPropertyValue(key);
            log.style.setProperty(key, value);
            // Preserve any independent zoom change made by the user after applying.
            return () => {
                if (log.style.getPropertyValue(key) === value)
                    log.style.setProperty(key, before);
            };
        });
        restoreLog = () => prior.forEach(restore => restore());
    }
    Widgets.setAppStyle = setAppStyle;
    function parseRules(sheet) {
        const rules = [];
        const scratch = document.createElement("div");
        const css = sheet.replace(/\/\*[\s\S]*?\*\//g, " ");
        const blocks = css.includes("{") ? css.split("}").slice(0, -1) : ["*{" + css];
        for (const block of blocks) {
            const [selectors, body, nested] = block.split("{");
            if (!body || nested !== undefined)
                continue;
            scratch.removeAttribute("style");
            const labelText = apply(scratch, body);
            // Only copy individual properties accepted by the existing QSS filter.
            const properties = Array.from(scratch.style, key => [key, scratch.style.getPropertyValue(key)]);
            if (!properties.length && labelText === undefined)
                continue;
            for (const selector of selectors.split(",")) {
                // Parse Qt selectors here. Never pass package strings to querySelector.
                const property = /\[text="([^"]*)"\]$/.exec(selector.trim());
                const source = property ? selector.trim().slice(0, property.index) : selector.trim();
                const [target, ...conditions] = source.replace(/::(!?hover)\b/g, ":$1").split(":");
                if ((!target && !conditions.length && !property) || conditions.length > 3)
                    continue;
                const chain = [];
                let direct = false;
                const tokens = (target || "*").replace(/>/g, " > ").trim().split(/\s+/);
                if (tokens.length > 31 || !tokens.every(token => {
                    if (token === ">") {
                        if (!chain.length || direct)
                            return false;
                        direct = true;
                        return true;
                    }
                    const match = /^(\*|[a-zA-Z][\w]*)?(?:#([\w-]+))?$/.exec(token);
                    if (!match || !token)
                        return false;
                    chain.push({ type: match[1] || "*", name: match[2], direct });
                    direct = false;
                    return true;
                }) || direct)
                    continue;
                let require = 0, exclude = 0;
                const valid = conditions.every(condition => {
                    const negative = condition.startsWith("!");
                    const bit = states.get(negative ? condition.slice(1) : condition);
                    if (!bit || (bit & (require | exclude)))
                        return false;
                    if (negative)
                        exclude |= bit;
                    else
                        require |= bit;
                    return true;
                });
                if (!valid)
                    continue;
                const rank = chain.reduce((n, t) => n + (t.name ? 1024 : 0) + Number(t.type !== "*"), 32 * (conditions.length + Number(!!property)));
                rules.push({ labelText, chain, text: property?.[1], properties, rank, require, exclude });
                if (rules.length >= 256)
                    break;
            }
            if (rules.length >= 256)
                break;
        }
        // Stable sorting preserves source order for selectors of equal specificity.
        return rules.sort((a, b) => a.rank - b.rank);
    }
    function matches(rule, kind, name, node) {
        if (rule.text !== undefined && (kind !== "label" || node.textContent !== rule.text))
            return false;
        const chain = rule.chain;
        let i = chain.length - 1;
        const accepts = (types, id) => {
            const t = chain[i];
            return (!t.name || t.name === id) &&
                (t.type === "*" || t.type === "QWidget" || types.includes(t.type));
        };
        if (!accepts(classes[kind], name))
            return false;
        if (!i)
            return true;
        const parents = [];
        let docked = kind === "userwindow";
        for (let p = node.parentElement?.closest(".widget"); p; p = p.parentElement?.closest(".widget")) {
            if (p.classList.contains("userwindow")) {
                parents.push([["TConsole"]], [classes.userwindow, p.dataset.name]);
                docked = true;
                break;
            }
            if (p.classList.contains("scrollbox"))
                parents.push([classes.scrollbox, p.dataset.name]);
        }
        if (!docked)
            parents.push([["TMainConsole", "TConsole"], "main"]);
        parents.push([["QMainWindow"]]);
        for (const [types, id] of parents) {
            const direct = chain[i--].direct;
            if (accepts(types, id)) {
                if (!i)
                    return true;
            }
            else if (direct)
                return false;
            else
                i++;
        }
        return false;
    }
    // A dock's local sheet follows its current subtree, including scroll boxes.
    function rulesFor(node) {
        const dock = node.closest(".widget.userwindow");
        const view = dock && views.get(dock.dataset.name);
        const sheet = view?.panel?.item.style;
        if (!view || !sheet)
            return rules;
        if (view.scope?.sheet !== sheet || view.scope.revision !== Widgets.styleRevision)
            view.scope = { sheet, revision: Widgets.styleRevision, rules: rules.concat(parseRules(sheet)) };
        return view.scope.rules;
    }
    function applyApp(node, kind, name) {
        for (const rule of rulesFor(node)) {
            if (rule.require || rule.exclude || !matches(rule, kind, name, node))
                continue;
            for (const [key, value] of rule.properties)
                node.style.setProperty(key, value);
        }
    }
    Widgets.applyApp = applyApp;
    // Keep geometry, image URLs and Lua callbacks independent from changing
    // pseudo-states. Restore only the filtered properties the sheet can touch.
    function styleLabel(view, item) {
        const node = view.node;
        view.styleEvents?.abort();
        view.styleEvents = undefined;
        view.refreshStyle = undefined;
        const shared = rulesFor(node).filter(rule => matches(rule, "label", item.name, node));
        const local = item.style ? parseRules(item.style).filter(rule => matches(rule, "label", item.name, node)) : [];
        const cascade = shared.concat(local);
        // Qt applies qproperty values at polish time, outside pseudo-state changes.
        for (const rule of cascade) {
            if (!rule.require && !rule.exclude && rule.labelText !== undefined && !item.movie)
                node.textContent = rule.labelText;
        }
        if (!cascade.some(rule => rule.require || rule.exclude)) {
            for (const rule of cascade)
                for (const [key, value] of rule.properties)
                    node.style.setProperty(key, value);
            return;
        }
        const base = new Map();
        const hasImage = item.image && !item.svg;
        for (const rule of cascade)
            for (const [key] of rule.properties)
                if (!(hasImage && key === "background-image"))
                    base.set(key, node.style.getPropertyValue(key));
        const events = view.styleEvents = new AbortController();
        const options = { signal: events.signal };
        let pressed = node.matches(":active");
        let last = -1;
        function update() {
            const state = Number(node.matches(":hover")) | (pressed || heldButton === view ? 2 : 0) | (node.matches(":focus") ? 4 : 0);
            if (state === last)
                return;
            last = state;
            for (const [key, value] of base)
                node.style.setProperty(key, value);
            for (const rule of cascade) {
                if ((state & rule.require) !== rule.require || state & rule.exclude)
                    continue;
                for (const [key, value] of rule.properties)
                    if (base.has(key))
                        node.style.setProperty(key, value);
            }
        }
        view.refreshStyle = update;
        node.addEventListener("mousedown", event => { pressed = event.button === 0; update(); }, options);
        for (const event of ["mouseup", "mouseleave", "pointercancel", "blur"])
            node.addEventListener(event, () => { pressed = false; update(); }, options);
        for (const event of ["mouseenter", "focus"])
            node.addEventListener(event, update, options);
        update();
    }
    const entities = {
        lt: "<",
        gt: ">",
        amp: "&",
        quot: '"',
        apos: "'",
        nbsp: "\u00a0",
        middot: "·",
        mdash: "—",
        ndash: "–",
        minus: "−",
        times: "×",
        bull: "•",
        hellip: "…",
    };
    function decode(token) {
        return token.replace(/&([a-z]+|#(?:[0-9]{1,7}|x[0-9a-fA-F]{1,6}));/g, (whole, key) => {
            if (!key.startsWith("#"))
                return Object.hasOwn(entities, key) ? entities[key] : whole;
            const n = key.startsWith("#x") ? parseInt(key.slice(2), 16) : Number(key.slice(1));
            return n >= 32 && n <= 0x10ffff && !(n >= 0xd800 && n <= 0xdfff) ? String.fromCodePoint(n) : whole;
        });
    }
    function attributes(child, source) {
        for (const attr of source.matchAll(/\b([a-z]+)\s*=\s*(["'])(.*?)\2/gi)) {
            const key = attr[1].toLowerCase(), value = attr[3];
            switch (key) {
                case "style":
                    apply(child, value);
                    break;
                case "align":
                    apply(child, "text-align:" + value);
                    break;
                case "color":
                    child.style.color = color(value);
                    break;
                case "bgcolor":
                    child.style.backgroundColor = color(value);
                    break;
                case "valign":
                    if (/^(top|bottom|middle)$/.test(value))
                        child.style.verticalAlign = value;
                    break;
                case "width":
                case "height":
                    if (/^\d{1,4}$/.test(value))
                        child.style[key] = value + "px";
                    else if (/^\d{1,3}(?:\.\d+)?%$/.test(value) && parseFloat(value) <= 100)
                        child.style[key] = value;
                    break;
                case "colspan":
                case "rowspan":
                    if (child instanceof HTMLTableCellElement && /^[1-9]$/.test(value))
                        child.setAttribute(key, value);
                    break;
                case "cellpadding":
                    if (child instanceof HTMLTableElement && /^\d$/.test(value))
                        child.style.setProperty("--cell-padding", value + "px");
                    break;
                case "cellspacing":
                    if (child instanceof HTMLTableElement && /^\d$/.test(value))
                        child.style.borderSpacing = value + "px";
                    break;
            }
        }
    }
    // The package may redraw an entire label for a change to one number.
    // Keep decoded images and pending requests across these text updates.
    async function loadInline(view, entry) {
        const blob = await widgetImage(entry.path);
        if (blob && view.inline?.includes(entry)) {
            const next = new Image();
            next.src = blob;
            try {
                await next.decode();
                if (view.inline?.includes(entry)) {
                    const old = entry.blob;
                    entry.blob = blob;
                    for (const attr of ["width", "height"]) {
                        const value = entry.image.getAttribute(attr);
                        if (value !== null)
                            next.setAttribute(attr, value);
                    }
                    next.alt = "";
                    next.draggable = false;
                    next.style.maxWidth = next.style.maxHeight = "512px";
                    entry.image.replaceWith(next);
                    entry.image = next;
                    if (old)
                        URL.revokeObjectURL(old);
                    return;
                }
            }
            catch {
                // Fall through to release invalid artwork.
            }
        }
        if (blob)
            URL.revokeObjectURL(blob);
        if (view.inline?.includes(entry)) {
            if (entry.blob)
                URL.revokeObjectURL(entry.blob);
            entry.blob = undefined;
            entry.image.removeAttribute("src");
            entry.path = ""; // Allow retry on the next paint.
        }
    }
    function inlineImage(parent, attributes, view, previous) {
        const images = view.inline ??= [];
        if (images.length >= 8)
            return;
        let path = "";
        let width, height;
        for (const attr of attributes.matchAll(/\s([a-z]+)\s*=\s*(["'])(.*?)\2/gi)) {
            const key = attr[1].toLowerCase();
            if (key === "src")
                path = decode(attr[3]);
            if (/^[1-9]\d{0,2}$/.test(attr[3])) {
                if (key === "width")
                    width = Math.min(512, Number(attr[3]));
                if (key === "height")
                    height = Math.min(512, Number(attr[3]));
            }
        }
        // Mudlet packages use file:///C:/... and file:////home/... for
        // rich text. Decode once, then ask the authenticated artwork endpoint.
        // Never navigate the browser to a file URL or resolve dot segments.
        if (/^[a-z]:[\\/]/i.test(path))
            path = path.replace(/\\/g, "/");
        if (path.startsWith("file:///")) {
            const local = path.slice(8);
            if (/%(?:2f|5c)/i.test(local))
                return;
            try {
                path = decodeURIComponent(local);
            }
            catch {
                return;
            }
            if (!/^(?:[a-z]:|\/)/i.test(path))
                path = "/" + path;
        }
        if (path.length > 4096 || !/^(?:[A-Za-z]:)?\/(?!\/).+\.(png|svg)$/i.test(path) ||
            /[\\?#\x00-\x1f\x7f]/.test(path) || /\/\.{1,2}\//.test(path))
            return;
        const old = previous[images.length];
        const image = old?.image ?? new Image();
        if (width === undefined)
            image.removeAttribute("width");
        else
            image.width = width;
        if (height === undefined)
            image.removeAttribute("height");
        else
            image.height = height;
        parent.append(image);
        if (old?.path === path) {
            images.push(old);
            return;
        }
        // Transfer ownership of the last good image until its successor is
        // decoded. Object identity prevents late completions replacing newer art.
        const entry = { path, image, blob: old?.blob };
        images.push(entry);
        void loadInline(view, entry);
    }
    /** What a label link does. Text from the game can end up in a label, so its links say so themselves. */
    function linkHint(target, command) {
        // Long gaps could push the rest of a command out of sight.
        const text = command.replace(/\s{3,}/g, gap => "[" + gap.length + " spaces]");
        return (/^send:/i.test(target) ? "Send" : "Type") +
            (text.length > 200 ? " (" + text.length + " characters)" : "") + ": " + text;
    }
    /** Browsers show a title for the mouse only. */
    function showHint(link) {
        const hint = link.ownerDocument.createElement("div"), box = link.getBoundingClientRect();
        hint.className = "link-hint";
        hint.popover = "manual";
        hint.setAttribute("aria-hidden", "true");
        hint.textContent = link.title;
        link.append(hint);
        hint.showPopover();
        const view = link.ownerDocument.documentElement;
        hint.style.left = Math.max(0, Math.min(box.left, view.clientWidth - hint.offsetWidth)) + "px";
        hint.style.top = Math.max(0, box.bottom + 4 + hint.offsetHeight > view.clientHeight ? box.top - 4 - hint.offsetHeight : box.bottom + 4) + "px";
    }
    function label(node, markup, item, view, previous) {
        const stack = [node];
        let count = 0;
        for (const token of markup.split(/(<\/?(?:a|div|span|font|b|i|u|s|center|br|p|table|tr|td|th|tbody|img)\b[^<>]*>)/gi)) {
            if (!token)
                continue;
            if (++count > 512)
                break;
            const parent = stack[stack.length - 1];
            const tag = /^<(\/?)(a|div|span|font|b|i|u|s|center|br|p|table|tr|td|th|tbody|img)\b([^<>]*)>$/i.exec(token);
            if (!tag) {
                parent.append(decode(token));
                continue;
            }
            if (tag[2].toLowerCase() === "img") {
                if (!tag[1])
                    inlineImage(parent, tag[3], view, previous);
                continue;
            }
            if (tag[1]) {
                if (parent instanceof HTMLTableCellElement && /^(?:[a-zA-Z]{1,4}|[+-]?\d[\d,.]{0,11}%?)$/.test(parent.textContent.trim()))
                    parent.classList.add("compact-cell");
                if (stack.length > 1)
                    stack.pop();
                continue;
            }
            const kind = tag[2].toLowerCase();
            const child = document.createElement(kind === "a" || kind === "font" ? "span" : kind === "center" ? "div" : kind);
            if (kind === "center")
                child.style.textAlign = "center";
            attributes(child, tag[3]);
            if (kind === "a") {
                const href = /^ href=(["'])(.*?)\1/i.exec(tag[3])?.[2];
                const anchor = item.anchors?.find(([target]) => target === href);
                if (anchor) {
                    const [target, visited, command] = anchor;
                    const [normal, past, underline] = item.linkStyle ?? ["", "", true];
                    child.style.color = color(visited && past ? past : normal) || "#66bfff";
                    child.style.textDecoration = underline ? "underline" : "none";
                    child.style.pointerEvents = "auto";
                    child.style.cursor = "pointer";
                    child.setAttribute("role", "link");
                    child.title = linkHint(target, command);
                    // The script's own tooltip comes after the command, never in place of it.
                    if (item.title)
                        child.title += "\n" + item.title;
                    child.onfocus = () => { if (child.matches(":focus-visible"))
                        showHint(child); };
                    child.onblur = () => child.querySelector(".link-hint")?.remove();
                    child.tabIndex = commandsEnabled ? 0 : -1;
                    if (!commandsEnabled)
                        child.setAttribute("aria-disabled", "true");
                    child.onpointerdown = child.onmousedown = child.onmouseup = (e) => e.stopPropagation();
                    child.onclick = e => {
                        e.stopPropagation();
                        if (commandsEnabled)
                            void post({ type: "labellink", name: item.name, target }).catch(() => { });
                    };
                    child.onkeydown = e => {
                        e.stopPropagation();
                        if (e.key === "Enter" && plainKey(e)) {
                            e.preventDefault();
                            if (!e.repeat && commandsEnabled)
                                child.click();
                        }
                    };
                }
            }
            parent.append(child);
            if (kind !== "br" && stack.length < 16)
                stack.push(child);
        }
    }
    const rowKeys = new WeakMap();
    function following(node, item) {
        return node.dataset.scrollRevision !== String(item.scrollRevision) ||
            node.scrollTop + node.clientHeight >= node.scrollHeight - 3;
    }
    // Shows the newest rows of a mini console or script window, also those the client has not sent
    // while a script keeps it at older ones.
    function toEnd(node) {
        // The rows of a script window are in a child without a name of its own.
        const name = node.closest("[data-name]")?.dataset.name;
        const item = latest?.items.find(item => item.rows && item.name === name);
        if (item?.pinned)
            void post({ type: "latest", revision: item.scrollRevision, name: item.name })
                .catch(() => notice("Could not resume live output"));
        node.scrollTop = node.scrollHeight;
    }
    Widgets.toEnd = toEnd;
    // TConsole sets the widget font. Matching Qt sheet declarations take
    // precedence, including after a later setMiniConsoleFontSize call.
    function consoleFont(node, item) {
        if (item.family)
            node.style.fontFamily = fontName(item.family) + ", monospace";
        if (item.font && item.font > 0)
            node.style.fontSize = Math.min(96, item.font) + "pt";
    }
    function consoleRows(node, item, follow = following(node, item)) {
        // The bounded tail slides forward as text arrives. Retain unchanged
        // lines in place so the browser can preserve selection across updates.
        const start = item.rowStart ?? 0;
        const oldStart = Number(node.dataset.rowStart ?? start);
        node.dataset.rowStart = String(start);
        const old = Array.from(node.children);
        const anchor = !follow && old.find(line => line.getBoundingClientRect().bottom > node.getBoundingClientRect().top);
        const offset = anchor ? anchor.getBoundingClientRect().top - node.getBoundingClientRect().top : 0;
        node.style.setProperty("scrollbar-width", item.scrollBar ? "auto" : "none");
        node.style.overflowY = item.scrolling ? "auto" : "hidden";
        node.dataset.scrollRevision = String(item.scrollRevision);
        const rows = item.rows ?? [];
        for (const [index, line] of old.entries()) {
            if (oldStart + index < start || oldStart + index >= start + rows.length || !rowKeys.has(line))
                line.remove();
        }
        for (const [index, row] of rows.entries()) {
            const key = JSON.stringify(row);
            const prior = old[start + index - oldStart];
            if (prior && rowKeys.get(prior) === key) {
                HighlightPaint.paint(prior);
                continue;
            }
            prior?.remove();
            const line = document.createElement("div");
            if (row[0]?.origin)
                line.dataset.origin = row[0].origin.join(",");
            for (const run of row) {
                const span = run.link ? linkButton(run.link) : document.createElement("span");
                span.textContent = run.text;
                span.style.color = run.fg;
                span.style.backgroundColor = run.bg;
                if (run.bold)
                    span.style.fontWeight = "bold";
                if (run.italic)
                    span.style.fontStyle = "italic";
                if (run.blink)
                    span.classList.add("blink-" + run.blink);
                span.style.textDecoration = (run.underline || run.link ? "underline " : "") + (run.strike ? "line-through" : "");
                line.append(span);
            }
            rowKeys.set(line, key);
            HighlightPaint.paint(line);
            node.insertBefore(line, node.children.item(index));
        }
        if (follow)
            node.scrollTop = node.scrollHeight;
        else if (anchor && anchor.parentElement === node)
            node.scrollTop += anchor.getBoundingClientRect().top - node.getBoundingClientRect().top - offset;
        else if (start > oldStart)
            node.scrollTop = 0;
        if (search?.output === node)
            search.prune();
    }
    class MoviePlayer {
        state;
        canvas = document.createElement("canvas");
        request = new AbortController();
        stop = () => { };
        bytes;
        index = 0;
        loops = 0;
        done = false;
        constructor(state) {
            this.state = state;
            this.index = state.frame;
            this.canvas.width = state.width;
            this.canvas.height = state.height;
            this.canvas.style.pointerEvents = "none";
            this.canvas.style.position = "relative";
            this.canvas.style.flexShrink = "0";
            void fetch("/movie?id=" + state.id, { headers: auth, signal: this.request.signal })
                .then(async (result) => {
                if (!result.ok)
                    return;
                const data = await result.arrayBuffer();
                if (this.request.signal.aborted || data.byteLength !== state.width * state.height * 4 * state.delays.length)
                    return;
                this.bytes = data;
                this.draw();
            }).catch(() => { });
        }
        update(state) {
            const style = this.canvas.style;
            style.width = style.height = state.scaled ? "100%" : "auto";
            if (this.state.seek !== state.seek || (this.done && this.state.starts !== state.starts)) {
                this.index = state.seek === this.state.seek ? 0 : state.frame;
                this.done = false;
                this.loops = 0;
            }
            this.state = state;
            this.draw();
        }
        draw() {
            this.stop();
            if (!this.bytes)
                return;
            const { width, height, speed, paused, delays, repeats } = this.state;
            const stride = width * height * 4;
            const rgba = new Uint8ClampedArray(this.bytes, stride * this.index, stride);
            this.canvas.getContext("2d").putImageData(new ImageData(rgba, width, height), 0, 0);
            if (this.done || paused || !speed || delays.length === 1)
                return;
            // Of the window it is shown in: a hidden window slows its timers.
            const clock = OwnWindow.home(this.canvas);
            const timer = clock.setTimeout(() => {
                if (this.index + 1 === delays.length) {
                    if (repeats !== null && this.loops >= repeats) {
                        this.done = true;
                        return;
                    }
                    this.loops++;
                    this.index = 0;
                }
                else
                    this.index++;
                this.draw();
            }, Math.max(10, delays[this.index] * 100 / speed));
            this.stop = () => clock.clearTimeout(timer);
        }
        dispose() {
            this.request.abort();
            this.stop();
        }
    }
    const views = new Map();
    let commandsEnabled = false;
    // Keep the original target while Lua moves it under the pointer. Use mouse
    // events for button and click count, pointer events for native capture.
    let drag;
    function stopDrag() {
        if (!drag)
            return;
        const { view, pointer } = drag;
        drag = undefined;
        if (view.node.hasPointerCapture(pointer))
            view.node.releasePointerCapture(pointer);
    }
    OwnWindow.onWindow("blur", stopDrag);
    function plainKey(e) {
        return !e.isComposing && !e.altKey && !e.metaKey && !e.ctrlKey && !e.shiftKey;
    }
    let heldButton;
    function cancelButton() {
        const previous = heldButton;
        heldButton = undefined;
        previous?.refreshStyle?.();
    }
    OwnWindow.onWindow("blur", cancelButton);
    function enableCommands(enabled) {
        if (enabled !== commandsEnabled) {
            cancelButton();
            // Offline transitions can happen without a new widget snapshot.
            for (const { node } of views.values()) {
                if (!node.classList.contains("label"))
                    continue;
                for (const target of [node, ...node.querySelectorAll('[role=link]')]) {
                    if (target !== node || node.onkeydown) {
                        target.tabIndex = enabled ? 0 : -1;
                        if (enabled)
                            target.removeAttribute("aria-disabled");
                        else
                            target.setAttribute("aria-disabled", "true");
                    }
                }
            }
        }
        commandsEnabled = enabled;
        if (!enabled || current?.secret)
            search?.dialog.close();
        if (!enabled) {
            stopDrag();
            placement.close();
            for (const view of views.values()) {
                if (view.node.classList.contains("textedit")) {
                    view.node.replaceChildren();
                    view.key = "";
                }
            }
        }
        for (const input of OwnWindow.queryAll(":is(#widgets,#panels) .commandline input")) {
            input.disabled = !enabled;
            if (!enabled) {
                input.value = "";
                cycles.delete(input);
                histories.delete(input);
            }
        }
    }
    Widgets.enableCommands = enableCommands;
    const cycles = new WeakMap();
    const editors = new WeakMap();
    const leaveField = new WeakSet();
    function commandActions(input, name, editor) {
        if (editor?.foreground)
            input.style.color = color("rgba(" + editor.foreground.join(",") + ")");
        if (editor?.background)
            input.style.backgroundColor = color("rgba(" + editor.background.join(",") + ")");
        const menu = editor?.menu;
        if (menuOwner === input) {
            const previous = editors.get(input)?.menu;
            if (menu?.length !== previous?.length || menu?.some(([, id], i) => id !== previous?.[i]?.[1]))
                closeLinkMenu();
        }
        if (!menu?.length) {
            if (menuOwner === input)
                closeLinkMenu();
            input.oncontextmenu = null;
            input.removeAttribute("aria-haspopup");
            input.removeAttribute("aria-expanded");
            return;
        }
        input.setAttribute("aria-haspopup", "menu");
        input.oncontextmenu = event => {
            if (!commandsEnabled || event.shiftKey)
                return;
            event.preventDefault();
            openActionMenu(input, "Command actions", menu.map(([label]) => label), index => {
                closeLinkMenu(true);
                if (!commandsEnabled || current?.secret)
                    return;
                post({ type: "commandmenu", name, id: menu[index][1] }).catch(() => notice("Menu action delivery unconfirmed."));
            });
        };
    }
    // Only explicit script edits replace the user's draft, once per revision.
    function sync(input, editor) {
        if (editor)
            editors.set(input, editor);
        else
            editors.delete(input);
        const edit = editor?.edit;
        if (!commandsEnabled || !edit || input.dataset.revision === edit.revision)
            return;
        input.dataset.revision = edit.revision;
        if (edit.revision === "0")
            return;
        cycles.delete(input);
        const history = histories.get(input);
        if (history)
            history.index = history.lines.length;
        input.value = edit.text;
        input.setSelectionRange(edit.selected ? 0 : edit.text.length, edit.text.length);
    }
    // Completion runs entirely in the renderer, including the prefix and caret.
    function complete(event, input) {
        // Escape followed by Tab must always allow keyboard navigation.
        if (event.key === "Escape")
            leaveField.add(input);
        else if (event.key !== "Shift" && leaveField.delete(input) && event.key === "Tab")
            return false;
        if (event.key !== "Tab") {
            if (event.key !== "Shift")
                cycles.delete(input);
            return false;
        }
        if (!commandsEnabled || event.isComposing || event.ctrlKey || event.altKey || event.metaKey ||
            input.selectionStart !== input.selectionEnd)
            return false;
        const caret = input.selectionStart ?? 0;
        const step = event.shiftKey ? -1 : 1;
        let cycle = cycles.get(input);
        if (!cycle || cycle.value !== input.value || cycle.caret !== caret) {
            const left = input.value.slice(0, caret);
            const prefix = left.match(/[\p{L}\p{M}\p{N}_]+$/u)?.[0];
            if (!prefix)
                return false;
            const editor = editors.get(input);
            const ignored = new Set(editor?.blacklist.map((word) => word.toLowerCase()));
            const words = new Set();
            const lower = prefix.toLowerCase();
            const remaining = 8192 - input.value.length + prefix.length;
            function add(word) {
                const key = word.toLowerCase();
                if (key.length > lower.length && key.startsWith(lower) && !ignored.has(key) &&
                    word.length <= Math.min(256, remaining))
                    words.add(word);
            }
            editor?.suggestions.forEach(add);
            for (const row of Array.from(logView.children).slice(-100).reverse()) {
                const tokens = row.textContent?.match(/[\p{L}\p{M}\p{N}_]+/gu);
                tokens?.reverse().forEach(add);
                if (words.size >= 512)
                    break;
            }
            if (!words.size)
                return false;
            cycle = { choices: [...words, prefix], index: words.size, before: left.slice(0, -prefix.length),
                after: input.value.slice(caret), value: input.value, caret };
            cycles.set(input, cycle);
        }
        event.preventDefault();
        cycle.index = (cycle.index + step + cycle.choices.length) % cycle.choices.length;
        const completed = cycle.before + cycle.choices[cycle.index];
        input.value = cycle.value = completed + cycle.after;
        cycle.caret = completed.length;
        input.setSelectionRange(cycle.caret, cycle.caret);
        return true;
    }
    Widgets.complete = complete;
    function mainField(input, data) {
        el("log").style.fontFamily = fontName(data.family) + ", monospace";
        el("scroll-area").style.boxShadow = data.borderColor ? "0 0 0 100vmax rgb(" + data.borderColor.join(",") + ")" : "";
        const editor = commandsEnabled ? data.main : null;
        input.placeholder = current?.secret ? MenuLanguage.text("Hidden input") : editor?.placeholder || MenuLanguage.text("Enter a command");
        input.setAttribute("aria-label", MenuLanguage.text(current?.secret ? "Password" : "Command"));
        input.removeAttribute("style");
        if (commandsEnabled)
            applyApp(input, "commandline", "main");
        if (editor?.style)
            apply(input, editor.style);
        commandActions(input, "main", editor);
        sync(input, editor);
        positionField(input, data);
    }
    Widgets.mainField = mainField;
    function positionField(input, data) {
        const form = el("entry");
        const box = commandsEnabled && !workspace.classList.contains("console-only") && data.geometry;
        const floating = box && box.width <= surface.clientWidth && box.height <= surface.clientHeight;
        const focused = input === document.activeElement;
        if (box && floating) {
            if (form.parentElement !== surface) {
                // Only the command field belongs in a package-defined rectangle.
                // Leave the search and recording controls in the console footer.
                const dock = document.createElement("div");
                dock.id = "detached-controls";
                form.after(dock);
                dock.append(el("find-dock"), el("console-foot"));
                surface.append(form);
            }
            Object.assign(form.style, {
                position: "absolute", zIndex: "4", margin: "0", padding: "0 6px",
                left: Math.max(0, Math.min(box.x, surface.clientWidth - box.width)) + "px",
                top: Math.max(0, Math.min(box.y, surface.clientHeight - box.height)) + "px",
                width: box.width + "px", height: box.height + "px",
            });
        }
        else if (form.parentElement === surface) {
            const dock = el("detached-controls");
            form.append(el("find-dock"), el("console-foot"));
            dock.replaceWith(form);
            form.removeAttribute("style");
        }
        if (focused && input !== document.activeElement)
            input.focus({ preventScroll: true });
    }
    Widgets.positionField = positionField;
    // Share the ordered pointer queue so a label that saves the editor observes
    // the latest keystroke. Coalesce waiting edits while a request is in flight.
    function textField(node, item) {
        const data = item.textEdit;
        if (!commandsEnabled || !data) {
            node.replaceChildren();
            return;
        }
        const field = node.querySelector("textarea") ?? document.createElement("textarea");
        if (!field.parentNode) {
            field.maxLength = 8192;
            field.autocomplete = "off";
            field.spellcheck = false;
            const writer = crypto.getRandomValues(new Uint32Array(1))[0] || 1;
            field.dataset.writer = String(writer);
            let queuedRevision;
            field.oninput = () => {
                if (!commandsEnabled || field.readOnly)
                    return;
                if (new TextEncoder().encode(field.value).length > 8192 || field.value.includes("\0")) {
                    field.value = field.dataset.last ?? "";
                    notice("Editor accepts up to 8192 UTF-8 bytes and no NUL characters.");
                    return;
                }
                field.dataset.last = field.value;
                const expected = field.dataset.revision;
                if (!expected || queuedRevision === expected)
                    return;
                queuedRevision = expected;
                pointerDelivery = pointerDelivery.then(async () => {
                    if (queuedRevision === expected)
                        queuedRevision = undefined;
                    if (!commandsEnabled || !field.isConnected || field.readOnly || field.dataset.revision !== expected)
                        return;
                    const revision = Number(expected);
                    try {
                        await post({ type: "edittext", name: item.name, revision, writer, text: field.value });
                    }
                    catch {
                        notice("Editor update unconfirmed.");
                    }
                });
            };
            field.onkeydown = (event) => {
                if (event.key !== "Tab" || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey ||
                    event.isComposing || field.readOnly || field.dataset.tab === "true")
                    return;
                event.preventDefault();
                field.setRangeText("\t", field.selectionStart, field.selectionEnd, "end");
                field.dispatchEvent(new Event("input"));
            };
            node.replaceChildren(field);
        }
        const revision = String(data.revision);
        if (field.dataset.revision !== revision || String(data.writer) !== field.dataset.writer) {
            if (field.value !== data.text)
                field.value = data.text;
            field.dataset.last = field.value;
            field.dataset.revision = revision;
        }
        field.dataset.tab = String(data.tabFocus);
        field.readOnly = data.readOnly;
        field.placeholder = data.placeholder;
        field.setAttribute("aria-label", item.title || data.placeholder || item.name);
        field.style.fontSize = data.size ? data.size + "pt" : "";
        field.style.fontFamily = fontName(data.font);
    }
    let selectRecalled = true;
    function recallSelection(enabled) { selectRecalled = enabled; }
    Widgets.recallSelection = recallSelection;
    // Up and Down as in Mudlet. With text typed, only lines that start with it
    // are recalled and the part it completed is selected. An empty or wholly
    // selected line walks every command, as does turning the selection off.
    function walkHistory(lines, walk, input, up) {
        // Editing a recalled line starts again from the edited text.
        if (walk.index >= lines.length || input.value !== walk.shown) {
            walk.index = lines.length;
            walk.draft = input.value;
            const all = input.selectionStart === 0 && input.selectionEnd === input.value.length;
            walk.prefix = selectRecalled && !all ? input.value : "";
        }
        let next = walk.index;
        do
            next += up ? -1 : 1;
        while (next >= 0 && next < lines.length && walk.prefix &&
            (lines[next] === input.value || !lines[next].startsWith(walk.prefix)));
        // Past the oldest match the line stays as it is.
        if (next < 0 || next > lines.length)
            return;
        walk.index = next;
        input.value = walk.shown = lines[next] ?? walk.draft;
        const end = input.value.length;
        input.setSelectionRange(next < lines.length && selectRecalled ? walk.prefix.length : end, end);
    }
    Widgets.walkHistory = walkHistory;
    const histories = new WeakMap();
    const newHistory = (lines) => ({ lines, index: lines.length, draft: "", prefix: "", shown: "" });
    function recall(event, input) {
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
            (event.key !== "ArrowUp" && event.key !== "ArrowDown"))
            return;
        const history = histories.get(input);
        if (!history || (history.index === history.lines.length && event.key === "ArrowDown"))
            return;
        event.preventDefault();
        walkHistory(history.lines, history, input, event.key === "ArrowUp");
    }
    function remember(input) {
        const history = histories.get(input) ?? newHistory([]);
        history.index = history.lines.length;
        history.draft = "";
        const line = input.value;
        if (!line.trim() || line.startsWith(" ") || credentialCommand(line) || line === history.lines.at(-1))
            return;
        history.lines.push(line);
        let length = history.lines.reduce((sum, row) => sum + row.length, 0);
        while (history.lines.length > 100 || length > 32768)
            length -= history.lines.shift().length;
        history.index = history.lines.length;
        histories.set(input, history);
    }
    function commandField(node, item) {
        let field = node.querySelector("input");
        if (!field) {
            const input = document.createElement("input");
            input.type = "text";
            input.autocomplete = "off";
            input.autocapitalize = "off";
            input.spellcheck = false;
            input.maxLength = 8192;
            input.onkeydown = (event) => {
                if (!commandsEnabled || event.isComposing || input.disabled || complete(event, input))
                    return;
                if (event.key !== "Enter")
                    return recall(event, input);
                if (event.repeat)
                    return;
                event.preventDefault();
                remember(input);
                sendWidgetCommand(item.name, input.value);
                input.value = "";
            };
            node.replaceChildren(input);
            field = input;
        }
        field.style.color = field.style.backgroundColor = "";
        if (item.editor?.savedCommands && !histories.has(field)) {
            histories.set(field, newHistory(item.editor.savedCommands.slice(-100)));
        }
        commandActions(field, item.name, item.editor);
        sync(field, item.editor);
        field.disabled = !commandsEnabled;
        field.placeholder = item.placeholder ?? "";
        field.setAttribute("aria-label", item.accessible || item.title || field.placeholder || item.name);
    }
    const workspace = document.getElementById("workspace");
    const panels = document.getElementById("panels");
    const cap = (n, max) => Math.max(0, Math.min(n, max));
    // Chrome height is outside the size reported to getUserWindowSize.
    const barHeight = 30;
    function reportWindow(panel, dock, position, size) {
        if (!commandsEnabled)
            return;
        const payload = { type: "window", name: panel.item.name, dock, position, size };
        const key = JSON.stringify(payload);
        if (panel.reported === key)
            return;
        panel.reported = key;
        // A resize from the previous edge can arrive during a manual move.
        // Wait for the host to confirm the new edge before sending geometry.
        if (dock !== panel.item.dock)
            panel.pendingDock = { side: dock, until: performance.now() + 4000 };
        post(payload).catch(() => {
            if (panel.reported !== key)
                return;
            panel.pendingDock = undefined;
            panel.reported = undefined;
            notice("Window placement could not be saved.");
        });
    }
    // A window of its own reports its size like a docked one, whose size also
    // comes from the player and not from the script.
    function reportOwn({ item, bar }) {
        const view = views.get(item.name), node = bar.parentElement;
        if (!view?.panel || !node || !OwnWindow.settled("w:" + item.name))
            return;
        const size = [node.clientWidth, node.clientHeight - barHeight];
        if (size[0] > 0 && size[1] > 0 && size.join() !== item.size.join())
            reportWindow(view.panel, item.dock, item.position, size);
    }
    function ownWindow(name) {
        const view = views.get(name), panel = view?.panel;
        if (!panel)
            return;
        const { node } = view;
        return {
            key: "w:" + name, title: panel.item.title || name, node,
            placed: place => postOwnWindow({ name }, place),
            resized() {
                panel.fitting ??= window.setTimeout(() => {
                    panel.fitting = undefined;
                    reportOwn(panel);
                }, 150);
            },
            back() {
                panel.reported = undefined;
                panels.append(node);
                if (latest)
                    render(latest); // In its old place among the others.
            },
            forget: () => postOwnWindow({ name }),
        };
    }
    Widgets.ownWindow = ownWindow;
    function toggleOwn(name) {
        const key = "w:" + name;
        if (OwnWindow.isOut(key))
            return OwnWindow.bringBack(key);
        const guest = commandsEnabled ? ownWindow(name) : undefined;
        if (guest)
            OwnWindow.open(guest);
    }
    Widgets.toggleOwn = toggleOwn;
    function ownChoice({ item, dock }) {
        const out = OwnWindow.isOut("w:" + item.name);
        dock.value = out ? "apart" : item.dock;
        for (const option of dock.options)
            if (option.value === "own")
                option.text = MenuLanguage.text(out ? "Bring back" : "Move to its own window");
            else if (option.value === "find")
                option.hidden = option.disabled = !!item.holdsMap;
            else
                option.disabled = out && option.value !== "find";
    }
    OwnWindow.onChange(() => {
        layoutPanels();
        for (const [name, { node, panel }] of views) {
            if (!panel)
                continue;
            ownChoice(panel);
            if (!OwnWindow.isOut("w:" + name))
                continue;
            node.inert = false; // It may have been behind another tab.
            node.setAttribute("role", "region");
        }
    });
    const placement = document.getElementById("panel-placement");
    let editingPanel;
    function editPlacement(panel, node) {
        if (!commandsEnabled || panel.dragging || placement.open)
            return;
        // A close event is queued. Finish the last edit now if its event is still
        // pending, and ignore that event if it arrives after this dialog opens.
        placement.onclose?.(new Event("close"));
        const form = placement.querySelector("form");
        const [left, top, width, height] = Array.from(form.querySelectorAll("input"));
        const bounds = () => {
            const w = workspace.clientWidth, h = workspace.clientHeight;
            width.min = String(Math.min(160, w));
            height.min = String(Math.min(60, h));
            width.max = String(w);
            height.max = String(h);
            left.max = String(cap(w - (width.valueAsNumber || 0), w));
            top.max = String(cap(h - (height.valueAsNumber || 0), h));
            document.getElementById("placement-hint").textContent =
                "Float " + (panel.item.title || panel.item.name) + " in the " + w + " × " + h +
                    " workspace. Sizes include the title bar. All values are in pixels.";
        };
        left.valueAsNumber = node.offsetLeft;
        top.valueAsNumber = node.offsetTop;
        width.valueAsNumber = Math.min(workspace.clientWidth, Math.max(160, node.offsetWidth));
        height.valueAsNumber = Math.min(workspace.clientHeight, Math.max(60, node.offsetHeight));
        bounds();
        left.valueAsNumber = Math.min(left.valueAsNumber, Number(left.max));
        top.valueAsNumber = Math.min(top.valueAsNumber, Number(top.max));
        form.oninput = bounds;
        document.getElementById("placement-center").onclick = () => {
            bounds();
            if (!width.reportValidity() || !height.reportValidity())
                return;
            left.valueAsNumber = Math.floor(Number(left.max) / 2);
            top.valueAsNumber = Math.floor(Number(top.max) / 2);
        };
        document.getElementById("placement-fit").onclick = () => {
            left.value = top.value = "0";
            width.valueAsNumber = workspace.clientWidth;
            height.valueAsNumber = workspace.clientHeight;
            bounds();
        };
        document.getElementById("placement-cancel").onclick = () => placement.close();
        form.onsubmit = event => {
            event.preventDefault();
            bounds();
            if (!form.reportValidity() || editingPanel !== panel || !node.isConnected)
                return;
            reportWindow(panel, "floating", [left.valueAsNumber, top.valueAsNumber], [width.valueAsNumber, Math.max(1, height.valueAsNumber - barHeight)]);
            placement.close();
        };
        const observer = new ResizeObserver(bounds);
        observer.observe(workspace);
        placement.onclose = () => {
            if (placement.open)
                return;
            observer.disconnect();
            editingPanel = undefined;
            form.onsubmit = form.oninput = placement.onclose = null;
            for (const button of form.querySelectorAll("button"))
                button.onclick = null;
        };
        editingPanel = panel;
        placement.showModal();
    }
    // Search only rendered console rows. Never include a command draft, child
    // widget, or HTML from the package. Retain row identity across tail rollover.
    let search;
    function findOutput(output, name) {
        if (!commandsEnabled || current?.secret || OwnWindow.queryAll("dialog[open]").length)
            return;
        const dialog = document.createElement("dialog");
        dialog.id = "widget-search";
        dialog.setAttribute("aria-labelledby", "widget-search-title");
        const heading = document.createElement("strong"), query = document.createElement("input"), close = document.createElement("button"), status = document.createElement("div"), results = document.createElement("div");
        heading.id = "widget-search-title";
        heading.textContent = "Find in " + name;
        query.type = "search";
        query.autocomplete = "off";
        query.spellcheck = false;
        query.maxLength = 256;
        query.placeholder = "Find text in recent output";
        query.setAttribute("aria-label", query.placeholder);
        close.textContent = "Close";
        close.onclick = () => dialog.close();
        status.setAttribute("role", "status");
        results.className = "widget-hits";
        const nav = document.createElement("div");
        nav.className = "widget-find-nav";
        const previous = document.createElement("button"), next = document.createElement("button");
        previous.textContent = "Previous";
        next.textContent = "Next";
        nav.append(previous, next);
        const hint = document.createElement("div");
        hint.id = "widget-find-hint";
        hint.textContent = "Use ↑ and ↓ to choose a line, then Enter to select it.";
        query.setAttribute("aria-describedby", hint.id);
        const lines = Array.from(output.children).filter(line => rowKeys.has(line));
        let hits = [];
        let currentHit = 0;
        function activate(index) {
            hits[currentHit]?.button.removeAttribute("aria-current");
            const n = hits.length;
            previous.disabled = next.disabled = n < 2;
            currentHit = n ? (index + n) % n : 0;
            const button = hits[currentHit]?.button;
            button?.setAttribute("aria-current", "true");
            button?.scrollIntoView({ block: "nearest" });
            status.textContent = !query.value ? "Search the last " + lines.length + " lines at opening." :
                n < 2 ? (n ? "1 matching line" : "0 matching lines") :
                    "Line " + (currentHit + 1) + " of " + n + " · " + button.textContent;
        }
        // Keep the selected line by identity as older rows drop out. Don't
        // silently jump to another match if the current line itself disappears.
        function prune() {
            if (!dialog.open || !hits.some(h => h.line.parentElement !== output))
                return;
            const chosen = hits[currentHit];
            hits = hits.filter(hit => {
                if (hit.line.parentElement === output)
                    return true;
                hit.button.remove();
                return false;
            });
            const index = hits.indexOf(chosen);
            if (index >= 0)
                return activate(index);
            currentHit = -1;
            previous.disabled = next.disabled = !hits.length;
            status.textContent = "Selected line scrolled out of the buffer. " + hits.length + " matching lines remain.";
        }
        function filter() {
            results.replaceChildren();
            hits = [];
            const term = query.value;
            if (!term)
                return activate(0);
            // Escaped literal matching gives offsets into the original string
            // even when lowercasing a character changes its UTF-16 length.
            const literal = new RegExp(term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "iu");
            for (const line of lines) {
                if (line.parentElement !== output)
                    continue;
                const text = line.textContent ?? "";
                const match = literal.exec(text);
                if (!match)
                    continue;
                const index = match.index, after = index + match[0].length;
                const hit = document.createElement("button"), mark = document.createElement("mark");
                const start = Math.max(0, index - 60), end = after + 100;
                mark.textContent = match[0];
                hit.append((start ? "…" : "") + text.slice(start, index), mark, text.slice(after, end) + (text.length > end ? "…" : ""));
                hit.setAttribute("aria-label", hit.textContent ?? "");
                hit.onclick = () => {
                    if (!dialog.open || !commandsEnabled || current?.secret)
                        return;
                    if (line.parentElement !== output)
                        return prune();
                    dialog.close();
                    output.scrollTop += line.getBoundingClientRect().top - output.getBoundingClientRect().top -
                        Math.max(0, (output.clientHeight - line.clientHeight) / 2);
                    OwnWindow.home(output).getSelection()?.selectAllChildren(line);
                };
                hits.push({ line, button: hit });
                results.append(hit);
            }
            results.scrollTop = 0;
            activate(0);
        }
        previous.onclick = () => { activate(Math.max(0, currentHit) - 1); query.focus(); };
        next.onclick = () => { activate(currentHit + 1); query.focus(); };
        query.oninput = filter;
        query.onkeydown = event => {
            if (event.isComposing || event.altKey || event.ctrlKey || event.metaKey)
                return;
            if (!["ArrowDown", "ArrowUp", "Enter"].includes(event.key))
                return;
            event.preventDefault();
            if (event.key === "Enter")
                hits[currentHit]?.button.click();
            else
                activate(event.key === "ArrowDown" ? currentHit + 1 : Math.max(0, currentHit) - 1);
        };
        dialog.onclose = () => {
            if (search?.dialog === dialog)
                search = undefined;
            dialog.remove();
        };
        search = { output, dialog, prune };
        dialog.append(heading, close, query, nav, hint, status, results);
        output.ownerDocument.body.append(dialog);
        filter();
        dialog.showModal();
        query.focus();
    }
    OwnWindow.onDocument("keydown", event => {
        if (event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey ||
            !(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "f")
            return;
        // A window of its own has only one console, so the key works anywhere in it.
        const host = OwnWindow.element(event.target)?.closest(".widget") ??
            (event.view === window ? null : event.view?.document.querySelector(".userwindow"));
        if (!host || !host.closest("#widgets,#panels"))
            return;
        const output = host.querySelector(":scope > .miniconsole:not([hidden])") ??
            (host.classList.contains("miniconsole") ? host : null);
        if (!output)
            return;
        event.preventDefault();
        findOutput(output, host.dataset.name ?? "console");
    }, true);
    function setupPanel(node, item) {
        const bar = document.createElement("div"), title = document.createElement("strong"), dock = document.createElement("select"), close = document.createElement("button"), output = document.createElement("div"), field = document.createElement("div"), content = document.createElement("div"), handle = document.createElement("div");
        const panel = { item, bar, title, dock, content, output, field, handle };
        bar.className = "panel-bar";
        bar.append(title, dock, close);
        for (const side of ["floating", "left", "right", "top", "bottom"]) {
            dock.add(new Option(side[0].toUpperCase() + side.slice(1), side));
        }
        dock.add(new Option("", "own"));
        const apart = new Option(MenuLanguage.text("Own window"), "apart"); // Only names the present state.
        apart.hidden = true;
        dock.add(apart);
        dock.add(new Option("Move…", "placement"));
        dock.add(new Option("Find…", "find"));
        dock.setAttribute("aria-label", "Dock " + item.name);
        close.textContent = "×";
        close.setAttribute("aria-label", "Close " + item.name);
        output.className = "miniconsole";
        output.tabIndex = -1;
        content.className = "panel-content";
        field.className = "commandline";
        handle.className = "panel-scale";
        node.append(bar, output, content, field, handle);
        const submit = (side) => {
            // Its place in the game is kept while it is in a window of its own.
            if (OwnWindow.isOut("w:" + panel.item.name))
                return reportWindow(panel, side, panel.item.position, panel.item.size);
            reportWindow(panel, side, [node.offsetLeft, node.offsetTop], [Math.max(1, node.offsetWidth), Math.max(1, node.offsetHeight - barHeight)]);
        };
        dock.onchange = () => {
            if (dock.value === "find") {
                ownChoice(panel);
                return findOutput(output, panel.item.title || panel.item.name);
            }
            if (dock.value === "own") {
                ownChoice(panel);
                return toggleOwn(panel.item.name);
            }
            if (dock.value !== "placement")
                return submit(dock.value);
            dock.value = panel.item.dock;
            editPlacement(panel, node);
        };
        close.onclick = () => submit("close");
        function drag(control, resize) {
            control.onpointerdown = event => {
                if (!commandsEnabled || event.button !== 0 || !event.isPrimary || OwnWindow.isOut("w:" + panel.item.name))
                    return;
                event.preventDefault();
                control.setPointerCapture(event.pointerId);
                const x = node.offsetLeft, y = node.offsetTop, w = node.offsetWidth, h = node.offsetHeight;
                const width = workspace.clientWidth, height = workspace.clientHeight;
                panel.dragging = true;
                control.onpointermove = move => {
                    if (move.pointerId !== event.pointerId)
                        return;
                    const dx = move.clientX - event.clientX, dy = move.clientY - event.clientY;
                    if (resize) {
                        node.style.width = cap(Math.max(170, w + dx), width - x) + "px";
                        node.style.height = cap(Math.max(72, h + dy), height - y) + "px";
                    }
                    else {
                        node.style.left = cap(x + dx, width - w) + "px";
                        node.style.top = cap(y + dy, height - h) + "px";
                    }
                };
                control.onpointerup = up => {
                    if (event.pointerId !== up.pointerId)
                        return;
                    panel.dragging = false;
                    let side = "floating";
                    if (!resize && panel.item.autoDock) {
                        const bounds = workspace.getBoundingClientRect();
                        if (up.clientX <= bounds.left + 12)
                            side = "left";
                        else if (up.clientX >= bounds.right - 12)
                            side = "right";
                        else if (up.clientY <= bounds.top + 12)
                            side = "top";
                        else if (up.clientY >= bounds.bottom - 12)
                            side = "bottom";
                    }
                    submit(side);
                };
                control.onlostpointercapture = () => {
                    control.onpointermove = control.onpointerup = null;
                    if (panel.dragging) {
                        panel.dragging = false;
                        layoutPanels();
                    }
                };
            };
        }
        drag(title, false);
        drag(handle, true);
        return panel;
    }
    function userWindow(view, item) {
        const node = view.node;
        node.className = "widget userwindow";
        if (!node.id)
            node.id = "user-window-" + (++panelId);
        node.dataset.name = item.name;
        node.setAttribute("role", "region");
        if (item.chat && item.title === "Chat")
            item = { ...item, title: MenuLanguage.text("Chat") };
        node.setAttribute("aria-label", item.title || item.name);
        const panel = view.panel ??= setupPanel(node, item);
        if (panel.item.dock !== item.dock || panel.item.size.join() !== item.size.join() ||
            panel.item.position.join() !== item.position.join())
            panel.reported = undefined;
        if (panel.pendingDock?.side === item.dock)
            panel.pendingDock = undefined;
        panel.item = item;
        panel.title.textContent = item.title || item.name;
        panel.handle.hidden = item.dock !== "floating";
        ownChoice(panel);
        OwnWindow.retitle("w:" + item.name, item.title || item.name);
        panel.bar.removeAttribute("style");
        applyApp(panel.bar, "userwindow", item.name);
        // The dock sheet is already included by rulesFor.
        const [r, g, b, a] = item.fill;
        panel.output.removeAttribute("style");
        panel.output.style.backgroundColor = a ? "rgba(" + [r, g, b, a / 255].join(",") + ")" : "";
        const output = panel.output;
        output.hidden = !!item.holdsMap;
        consoleFont(output, item);
        applyApp(output, "miniconsole", item.name);
        if (item.chat)
            chatRows(panel, node, item.chat);
        else
            consoleRows(output, item);
        panel.field.hidden = !item.command;
        if (item.command)
            commandField(panel.field, item);
        else
            panel.field.replaceChildren();
    }
    const atEnd = (output) => output.scrollTop + output.clientHeight >= output.scrollHeight - 3;
    const chatOrder = ["Channels", "Tells", "Say"];
    /** After a change of the color correction. */
    function redrawChat() {
        for (const view of views.values())
            if (view.panel?.chat?.repaint)
                view.panel.chat.repaint();
    }
    Widgets.redrawChat = redrawChat;
    function chatRows(panel, node, lines) {
        const output = panel.output;
        const newest = lines.length ? lines[lines.length - 1].id : 0;
        let chat = panel.chat;
        if (!chat) {
            const strip = document.createElement("div");
            strip.className = "chat-tabs";
            strip.setAttribute("role", "tablist");
            strip.setAttribute("aria-label", MenuLanguage.text("Chat"));
            strip.onkeydown = event => {
                const tabs = Array.from(strip.children), i = tabs.indexOf(event.target);
                const next = event.key === "ArrowLeft" ? i - 1 : event.key === "ArrowRight" ? i + 1 :
                    event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : undefined;
                if (i < 0 || next === undefined)
                    return;
                event.preventDefault();
                const tab = tabs[(next + tabs.length) % tabs.length];
                tab.click();
                tab.focus();
            };
            output.before(strip);
            chat = panel.chat = { strip, tab: "", seen: new Map, last: 0 };
            // A panel that gets lower or narrower keeps showing the newest line.
            let end = true;
            output.addEventListener("scroll", () => { end = atEnd(output); });
            new ResizeObserver(() => { if (end)
                output.scrollTop = output.scrollHeight; }).observe(output);
        }
        const view = chat;
        // A profile that loads again starts its numbers over.
        if (newest < view.last) {
            output.replaceChildren();
            view.seen.clear();
        }
        view.last = newest;
        const present = new Set(lines.map(line => line.tab));
        const names = [...chatOrder.filter(tab => present.has(tab)), ...[...present].filter(tab => !chatOrder.includes(tab))];
        if (view.tab && !present.has(view.tab))
            view.tab = "";
        const latest = new Map(lines.map(line => [line.tab, line.id]));
        const reading = output.offsetHeight > 0;
        const paint = () => {
            const follow = atEnd(output);
            if (reading)
                for (const [tab, id] of latest)
                    if (!view.tab || tab === view.tab)
                        view.seen.set(tab, id);
            node.classList.add("chat");
            node.classList.toggle("tabbed", names.length > 1);
            view.strip.hidden = names.length < 2;
            const all = ["", ...names];
            while (view.strip.children.length > all.length)
                view.strip.lastChild.remove();
            all.forEach((tab, i) => {
                let button = view.strip.children[i];
                if (!button) {
                    button = document.createElement("button");
                    button.type = "button";
                    button.setAttribute("role", "tab");
                    view.strip.append(button);
                }
                const unread = !!tab && (latest.get(tab) ?? 0) > (view.seen.get(tab) ?? 0);
                const label = !tab ? MenuLanguage.text("All") : chatOrder.includes(tab) ? MenuLanguage.text(tab) : tab;
                button.textContent = label;
                button.dataset.tab = tab;
                button.setAttribute("aria-selected", String(tab === view.tab));
                button.tabIndex = tab === view.tab ? 0 : -1;
                button.classList.toggle("unread", unread);
                if (unread)
                    button.setAttribute("aria-label", label + ", " + MenuLanguage.text("new messages"));
                else
                    button.removeAttribute("aria-label");
                button.onclick = () => {
                    view.tab = tab;
                    output.replaceChildren();
                    paint();
                    output.scrollTop = output.scrollHeight;
                };
            });
            const shown = lines.filter(line => !view.tab || line.tab === view.tab);
            const wanted = new Set(shown.map(line => String(line.id)));
            const anchor = !follow && Array.from(output.children).find(row => wanted.has(row.dataset.line) &&
                row.getBoundingClientRect().bottom > output.getBoundingClientRect().top);
            const at = anchor ? anchor.getBoundingClientRect().top : 0;
            for (const row of Array.from(output.children))
                if (!wanted.has(row.dataset.line))
                    row.remove();
            const drawn = Number(output.lastElementChild?.dataset.line ?? 0);
            for (const line of shown) {
                if (line.id <= drawn)
                    continue;
                const row = document.createElement("div");
                row.dataset.line = String(line.id);
                for (const run of line.spans) {
                    const span = document.createElement("span");
                    span.textContent = run.text;
                    if (run.fg)
                        span.style.color = consoleColor(run.fg, run.bg ? run.fg : darkPalette[run.fg] ?? run.fg, !run.bg);
                    if (run.bg)
                        span.style.backgroundColor = consoleColor(run.bg);
                    ColorVision.paint(span, "chat", { fg: run.fg ?? "", bg: run.bg ?? "#000000", defaultFg: !run.fg, defaultBg: !run.bg });
                    if (run.bold)
                        span.style.fontWeight = "bold";
                    if (run.italic)
                        span.style.fontStyle = "italic";
                    span.style.textDecoration = [run.underline ? "underline" : "", run.strike ? "line-through" : ""].join(" ").trim();
                    row.append(span);
                }
                HighlightPaint.paint(row);
                output.append(row);
            }
            if (follow)
                output.scrollTop = output.scrollHeight;
            else if (anchor)
                output.scrollTop += anchor.getBoundingClientRect().top - at;
            if (search?.output === output)
                search.prune();
        };
        output.style.overflowY = "auto";
        view.repaint = () => {
            const at = atEnd(output) ? undefined : output.scrollTop;
            output.replaceChildren();
            paint();
            output.scrollTop = at ?? output.scrollHeight;
        };
        paint();
    }
    const tabHeight = 32;
    let panelId = 0;
    class DockStrip {
        root = document.createElement("div");
        list = document.createElement("div");
        toggle = document.createElement("button");
        summary = document.createElement("span");
        active;
        members = [];
        split = true;
        constructor(side) {
            this.root.className = "panel-strip";
            this.root.dataset.side = side;
            this.list.setAttribute("role", "tablist");
            this.list.setAttribute("aria-label", side + " windows");
            this.toggle.onclick = () => {
                this.split = !this.split;
                layoutPanels();
                if (!this.split)
                    this.select(this.active);
            };
            this.root.append(this.list, this.summary, this.toggle);
        }
        select(node) {
            this.active = node;
            this.show();
            const tab = this.list.children[this.members.indexOf(node)];
            tab.focus({ preventScroll: true });
            tab.scrollIntoView({ block: "nearest", inline: "nearest" });
        }
        show() {
            this.members.forEach((node, i) => {
                const active = node === this.active;
                const tab = this.list.children[i];
                tab.setAttribute("aria-selected", String(active));
                tab.tabIndex = active ? 0 : -1;
                node.inert = !this.split && !active;
                node.setAttribute("role", this.split ? "region" : "tabpanel");
            });
        }
        update(group, x, y, width) {
            if (group.length < 2) {
                this.root.remove();
                this.members = [];
                this.active = group[0];
                this.list.replaceChildren();
                return;
            }
            if (!this.root.isConnected)
                panels.append(this.root);
            Object.assign(this.root.style, { left: x + "px", top: y + "px", width: width + "px", height: tabHeight + "px" });
            if (!group.includes(this.active)) {
                const oldIndex = this.members.indexOf(this.active);
                this.active = group[cap(oldIndex, group.length - 1)];
            }
            if (this.members.length !== group.length || group.some((node, i) => this.members[i] !== node)) {
                const restoreFocus = this.list.contains(document.activeElement);
                this.members = group;
                this.list.replaceChildren(...group.map((node, i) => {
                    const tab = document.createElement("button");
                    tab.setAttribute("role", "tab");
                    tab.setAttribute("aria-controls", node.id);
                    tab.onclick = () => this.select(node);
                    tab.onkeydown = event => {
                        const n = group.length;
                        const index = event.key === "ArrowLeft" ? (i + n - 1) % n :
                            event.key === "ArrowRight" ? (i + 1) % n :
                                event.key === "Home" ? 0 : event.key === "End" ? n - 1 : -1;
                        if (index < 0)
                            return;
                        event.preventDefault();
                        this.select(group[index]);
                    };
                    return tab;
                }));
                if (restoreFocus)
                    this.select(this.active);
            }
            group.forEach((node, i) => {
                const tab = this.list.children[i];
                const title = node.getAttribute("aria-label");
                if (tab.textContent !== title)
                    tab.textContent = title;
                tab.title = title;
            });
            this.summary.textContent = group.length + " windows";
            this.summary.hidden = !this.split;
            this.list.hidden = this.split;
            this.toggle.textContent = this.split ? "Tabs" : "Split";
            this.show();
        }
    }
    const strips = new Map();
    function revealWindow(name) {
        const view = views.get(name);
        if (!view?.panel)
            return false;
        const { node, panel } = view;
        if (OwnWindow.show("w:" + name))
            return true;
        if (node.inert)
            strips.get(panel.item.dock)?.select(node);
        node.tabIndex = -1;
        node.focus({ preventScroll: true });
        return true;
    }
    Widgets.revealWindow = revealWindow;
    // One separator for the whole edge, even when its windows share tabs.
    // Drag just the guide, so Lua receives one resize at release per window.
    class DockDivider {
        side;
        grip = document.createElement("div");
        preferred;
        current = 0;
        min = 0;
        max = 0;
        constructor(side) {
            this.side = side;
            const grip = this.grip;
            const vertical = side === "left" || side === "right";
            const sign = side === "left" || side === "top" ? 1 : -1;
            grip.className = "panel-divider";
            grip.tabIndex = 0;
            grip.setAttribute("role", "separator");
            grip.setAttribute("aria-label", "Resize " + side + " windows");
            grip.setAttribute("aria-orientation", vertical ? "vertical" : "horizontal");
            grip.title = "Drag or use arrow keys to resize. Double-click or press Enter to reset.";
            const applySize = (size) => {
                this.preferred = size;
                layoutPanels();
                saveDocks();
            };
            grip.ondblclick = () => applySize();
            grip.onkeydown = event => {
                const delta = event.key === (vertical ? "ArrowLeft" : "ArrowUp") ? -1 :
                    event.key === (vertical ? "ArrowRight" : "ArrowDown") ? 1 : 0;
                if (delta)
                    applySize(this.clamp(this.current + delta * sign * 10));
                else if (event.key === "Enter")
                    applySize();
                else if (event.key === "Home")
                    applySize(this.min);
                else if (event.key === "End")
                    applySize(this.max);
                else
                    return;
                event.preventDefault();
                event.stopPropagation();
            };
            grip.onpointerdown = event => {
                if (!event.isPrimary || event.button !== 0)
                    return;
                grip.setPointerCapture(event.pointerId);
                const start = this.current;
                const size = (e) => this.clamp(start + sign *
                    (vertical ? e.clientX - event.clientX : e.clientY - event.clientY));
                grip.onpointermove = e => {
                    if (e.pointerId !== event.pointerId)
                        return;
                    grip.style.transform = (vertical ? "translateX(" : "translateY(") +
                        sign * (size(e) - this.current) + "px)";
                };
                grip.onpointerup = e => {
                    if (e.pointerId === event.pointerId && size(e) !== start)
                        applySize(size(e));
                };
                grip.onlostpointercapture = () => {
                    grip.onpointermove = grip.onpointerup = null;
                    grip.style.transform = "";
                };
            };
        }
        clamp(value) {
            return Math.max(this.min, Math.min(this.max, Math.round(value)));
        }
        layout(extent, opposite, top, bottom) {
            const vertical = this.side === "left" || this.side === "right";
            const automatic = Math.min(vertical ? 360 : 260, Math.round(extent * (vertical ? 0.33 : 0.30)));
            this.min = Math.min(automatic, vertical ? 160 : 90);
            this.max = Math.floor(extent * (opposite ? 0.4 : 0.7));
            this.current = this.clamp(this.preferred ?? automatic);
            const grip = this.grip;
            if (!grip.isConnected)
                panels.append(grip);
            grip.setAttribute("aria-valuemin", String(this.min));
            grip.setAttribute("aria-valuemax", String(this.max));
            grip.setAttribute("aria-valuenow", String(this.current));
            grip.setAttribute("aria-valuetext", this.current + " pixels");
            if (vertical)
                Object.assign(grip.style, { top: top + "px", bottom: bottom + "px" });
            grip.style[this.side] = (this.current - 3) + "px";
            return this.current;
        }
        hide() {
            this.grip.remove();
            this.grip.style.transform = "";
        }
    }
    const dividers = new Map();
    function dividerOf(side) {
        const divider = dividers.get(side) ?? new DockDivider(side);
        dividers.set(side, divider);
        return divider;
    }
    let dockSave = "none";
    let dockTimer = 0, dockProfile, docksKnown = "";
    function saveDocks() {
        dockSave = "waiting";
        clearTimeout(dockTimer);
        dockTimer = setTimeout(sendDocks, 250); // Held arrow keys are one change.
    }
    function sendDocks() {
        dockSave = "due";
        if (!commandsEnabled || dockProfile === undefined)
            return; // recallDocks sends it once the game is back.
        dockSave = "sending";
        const sizes = {};
        for (const [side, { preferred }] of dividers)
            if (preferred)
                sizes[side] = preferred;
        const done = () => { if (dockSave === "sending")
            dockSave = "none"; };
        post({ type: "docksizes", profile: dockProfile, sizes }).then(done, () => {
            done();
            notice("Window placement could not be saved.");
        });
    }
    function recallDocks(sizes, profile) {
        if (dockProfile !== undefined && profile !== dockProfile) {
            clearTimeout(dockTimer);
            dockSave = "none";
        }
        dockProfile = profile;
        if (dockSave === "due")
            sendDocks();
        const key = JSON.stringify(sizes);
        if (dockSave !== "none" || key === docksKnown)
            return;
        docksKnown = key;
        for (const side of ["left", "right", "top", "bottom"])
            dividerOf(side).preferred = sizes[side];
        layoutPanels();
    }
    Widgets.recallDocks = recallDocks;
    // Off while the layout belongs to another page, which has other dock sizes.
    let reporting = true;
    function reportSizes(on) {
        if (on === reporting)
            return;
        reporting = on;
        if (!on)
            return;
        for (const { panel } of views.values())
            if (panel)
                panel.reported = undefined;
        layoutPanels();
    }
    Widgets.reportSizes = reportSizes;
    function layoutPanels() {
        const width = workspace.clientWidth, height = workspace.clientHeight;
        if (!width || !height)
            return;
        const nodes = Array.from(panels.children);
        const edge = (side) => nodes.filter(n => views.get(n.dataset.name)?.panel?.item.dock === side);
        function extent(side, opposite, axis, top = 0, bottom = 0) {
            if (!edge(side).length) {
                dividers.get(side)?.hide();
                return 0;
            }
            return dividerOf(side).layout(axis, edge(opposite).length > 0, top, bottom);
        }
        const top = extent("top", "bottom", height), bottom = extent("bottom", "top", height);
        const left = extent("left", "right", width, top, bottom), right = extent("right", "left", width, top, bottom);
        surface.style.inset = [top, right, bottom, left].map(n => n + "px").join(" ");
        function place(node, x, y, w, h) {
            const panel = views.get(node.dataset.name).panel;
            if (panel.dragging)
                return;
            const item = panel.item;
            Object.assign(node.style, { left: x + "px", top: y + "px", width: w + "px", height: h + "px" });
            if (panel.pendingDock && panel.pendingDock.until > performance.now())
                return;
            if (reporting && item.dock !== "floating" && h > barHeight && w > 0 &&
                (w !== item.size[0] || h - barHeight !== item.size[1])) {
                reportWindow(panel, item.dock, [x, y], [w, h - barHeight]);
            }
        }
        for (const side of ["left", "right", "top", "bottom"]) {
            const group = edge(side);
            if (!group.length && !strips.has(side))
                continue;
            const strip = strips.get(side) ?? new DockStrip(side);
            strips.set(side, strip);
            const vertical = side === "left" || side === "right";
            const x = side === "right" ? width - right : 0;
            const y = vertical ? top : side === "top" ? 0 : height - bottom;
            const w = side === "left" ? left : side === "right" ? right : width;
            const offset = group.length > 1 ? tabHeight : 0;
            const h = Math.max(0, (vertical ? height - top - bottom : side === "top" ? top : bottom) - offset);
            strip.update(group, x, y, w);
            group.forEach((node, index) => {
                if (group.length === 1) {
                    node.inert = false;
                    node.setAttribute("role", "region");
                }
                const slots = strip.split ? group.length : 1;
                const slot = strip.split ? index : 0;
                const cellWidth = vertical ? w : Math.floor(w / slots);
                const cellHeight = vertical ? Math.floor(h / slots) : h;
                place(node, x + (vertical ? 0 : cellWidth * slot), y + offset + (vertical ? cellHeight * slot : 0), cellWidth, cellHeight);
            });
        }
        for (const node of edge("floating")) {
            node.inert = false;
            node.setAttribute("role", "region");
            const item = views.get(node.dataset.name).panel.item;
            const w = Math.min(width, Math.max(item.size[0], 160));
            const h = Math.min(height, Math.max(item.size[1] + barHeight, 60));
            place(node, cap(item.position[0], width - w), cap(item.position[1], height - h), w, h);
        }
    }
    new ResizeObserver(layoutPanels).observe(workspace);
    const cursors = [
        "default", "n-resize", "crosshair", "wait", "text", "ns-resize", "ew-resize",
        "nesw-resize", "nwse-resize", "move", "none", "row-resize", "col-resize",
        "pointer", "not-allowed", "help", "progress", "grab", "grabbing", "copy", "move", "alias",
    ];
    function applyCustomCursor(view) {
        const cursor = view.cursor;
        if (!cursor?.blob)
            return;
        const { blob, x, y } = cursor;
        const hotspot = x < 0 || y < 0 ? "" : " " + x + " " + y;
        view.node.style.cursor = 'url("' + blob + '")' + hotspot + ", auto";
    }
    function paintCursor(view, item) {
        if (item.cursor !== undefined || item.customCursor)
            view.node.style.pointerEvents = "auto";
        if (item.cursor !== undefined)
            view.node.style.cursor = cursors[item.cursor];
        if (view.cursor && item.customCursor?.[0] !== view.cursor.path) {
            if (view.cursor.blob)
                URL.revokeObjectURL(view.cursor.blob);
            view.cursor = undefined;
        }
        if (!item.customCursor)
            return;
        const [path, x, y] = item.customCursor;
        if (view.cursor) {
            Object.assign(view.cursor, { x, y });
            applyCustomCursor(view);
            return;
        }
        const request = view.cursor = { path, x, y };
        void widgetImage(path).then(blob => {
            if (!blob)
                return;
            if (view.cursor !== request)
                return URL.revokeObjectURL(blob);
            Object.assign(request, { blob });
            applyCustomCursor(view);
        });
    }
    function revokeInline(view) {
        if (!view.inline)
            return;
        for (const entry of view.inline)
            if (entry.blob)
                URL.revokeObjectURL(entry.blob);
        view.inline = undefined;
    }
    function revoke(view) {
        if (search && view.node.contains(search.output))
            search.dialog.close();
        if (editingPanel && view.panel === editingPanel)
            placement.close();
        if (heldButton === view)
            cancelButton();
        revokeInline(view);
        view.movie?.dispose();
        if (view.cursor?.blob)
            URL.revokeObjectURL(view.cursor.blob);
        view.cursor = undefined;
        revokeImage(view);
    }
    function revokeImage(view) {
        view.loadingBackground = undefined;
        if (view.blob)
            URL.revokeObjectURL(view.blob);
        view.blob = undefined;
    }
    function paintBackground(view, url) {
        const source = 'url("' + url + '")';
        if (view.node.classList.contains("svg-art"))
            view.node.style.setProperty("--svg-source", source);
        else
            view.node.style.backgroundImage = source;
    }
    // A drag can rewrite the same SVG faster than the webview can fetch it.
    // Keep one request in flight and catch up to the latest revision after each swap.
    async function loadBackground(view, path) {
        const request = view.loadingBackground = {};
        while (view.loadingBackground === request) {
            const revision = view.imageRevision;
            const url = await widgetImage(path);
            if (url) {
                if (view.loadingBackground !== request)
                    return URL.revokeObjectURL(url);
                try {
                    const next = new Image();
                    next.src = url;
                    await next.decode();
                    if (view.loadingBackground !== request)
                        return;
                    const previous = view.blob;
                    paintBackground(view, url);
                    view.blob = url;
                    if (previous)
                        URL.revokeObjectURL(previous);
                }
                catch {
                    // A partially written SVG must not blank the last good frame.
                }
                finally {
                    if (view.blob !== url)
                        URL.revokeObjectURL(url);
                }
            }
            if (view.loadingBackground !== request)
                return;
            if (view.imageRevision === revision)
                view.loadingBackground = undefined;
        }
    }
    function paint(view, item) {
        if (heldButton === view)
            cancelButton();
        const previous = view.inline ?? [];
        view.inline = [];
        if (item.kind === "userwindow")
            return userWindow(view, item);
        const node = view.node;
        const [x, y] = item.position, [width, height] = item.size;
        const [r, g, b, a] = item.fill;
        const bottom = item.kind === "miniconsole" && !item.command && following(node, item);
        node.className = "widget " + item.kind;
        node.dataset.name = item.name;
        node.title = item.title;
        node.removeAttribute("style");
        Object.assign(node.style, {
            left: x + "px",
            top: y + "px",
            width: width + "px",
            height: height + "px",
            backgroundColor: "rgba(" + [r, g, b, a / 255].join(",") + ")",
        });
        if (item.kind === "miniconsole")
            consoleFont(node, item);
        if (item.kind !== "label") {
            applyApp(node, item.kind, item.name);
            if (item.kind === "commandline" && item.style.includes("{")) {
                for (const rule of parseRules(item.style)) {
                    if (!rule.require && !rule.exclude && matches(rule, item.kind, item.name, node))
                        for (const [key, value] of rule.properties)
                            node.style.setProperty(key, value);
                }
            }
            else
                apply(node, item.style);
        }
        // Reuse the input on style and geometry changes to retain its caret and draft.
        if (item.kind === "commandline")
            commandField(node, item);
        else if (item.kind === "textedit")
            textField(node, item);
        else if (item.kind === "miniconsole" && item.command) {
            let output = node.querySelector(":scope > .mini-output");
            let line = node.querySelector(":scope > .commandline");
            if (!output || !line) {
                output = document.createElement("div");
                output.className = "miniconsole mini-output";
                line = document.createElement("div");
                line.className = "commandline";
                node.replaceChildren(output, line);
            }
            node.classList.add("mini-field");
            consoleRows(output, item);
            commandField(line, item);
        }
        else if (item.kind === "miniconsole")
            consoleRows(node, item, bottom);
        else if (item.kind !== "scrollbox")
            node.replaceChildren();
        if (view.movie && view.movie.state.id !== item.movie?.id) {
            view.movie.dispose();
            view.movie = undefined;
        }
        if (item.movie) {
            view.movie ??= new MoviePlayer(item.movie);
            view.movie.update(item.movie);
            node.append(view.movie.canvas);
        }
        else if (item.kind === "label" && item.html) {
            // Keep inline runs together inside the vertically centred label.
            const content = document.createElement("div");
            label(content, item.html, item, view, previous);
            // Standalone tab labels must fit within the package's fixed pixel boxes.
            if (height <= 44 && width <= 120 && !content.querySelector("br,table")) {
                const chars = Array.from(content.textContent ?? "").length;
                if (chars > 0) {
                    const max = Math.max(9, Math.floor((width - 5) / (chars * 0.64)));
                    content.style.setProperty("--tab-max", max + "px");
                    content.className = "short-label";
                }
            }
            node.append(content);
        }
        if (item.kind === "label") {
            styleLabel(view, item);
            if (item.family)
                node.style.fontFamily = fontName(item.family);
        }
        for (const removed of previous.slice(view.inline?.length ?? 0))
            if (removed.blob)
                URL.revokeObjectURL(removed.blob);
        node.onpointerdown = node.onlostpointercapture = node.onpointercancel = null;
        if (drag?.view === view && !item.pointer?.some(k => k === "release" || k === "move"))
            stopDrag();
        node.onmousedown = node.onmouseup = node.onmousemove = null;
        node.onmouseenter = node.onmouseleave = node.onwheel = null;
        node.oncontextmenu = node.onkeydown = node.onkeyup = node.onclick = node.onblur = null;
        node.removeAttribute("role");
        node.removeAttribute("aria-disabled");
        const button = item.role === "button" && (item.click || item.pointer?.includes("release"));
        // Removing tabindex even briefly drops keyboard focus on repaint.
        if (!button && item.kind === "miniconsole")
            node.tabIndex = -1;
        else if (!button)
            node.removeAttribute("tabindex");
        node.removeAttribute("aria-label");
        if (item.pointer?.length) {
            node.style.pointerEvents = "auto";
            const kinds = item.pointer;
            if (kinds.includes("move") || kinds.includes("release")) {
                node.style.touchAction = "none";
                node.style.userSelect = "none";
                node.onpointerdown = (event) => {
                    if (!commandsEnabled || !event.isPrimary || event.button < 0 || event.button > 2)
                        return;
                    stopDrag();
                    node.setPointerCapture(event.pointerId);
                    const id = crypto.getRandomValues(new Uint32Array(1))[0] || 1;
                    drag = { view, pointer: event.pointerId, id, button: event.button };
                };
                node.onpointercancel = node.onlostpointercapture = (event) => {
                    if (drag?.view === view && drag.pointer === event.pointerId)
                        stopDrag();
                };
            }
            const report = (kind, event) => {
                const captured = drag?.view === view &&
                    (kind === "move" || (event.button === drag.button &&
                        (kind === "press" || kind === "double" || kind === "release"))) ? drag.id : 0;
                // Release-only and move-only labels still need a validated press.
                if (!kinds.includes(kind) && !(captured && kind !== "move"))
                    return;
                const box = node.getBoundingClientRect();
                const x = kind === "leave" ? 0 : Math.floor(event.clientX - box.left);
                const y = kind === "leave" ? 0 : Math.floor(event.clientY - box.top);
                if (!(captured && (kind === "move" || kind === "release")) &&
                    (x < 0 || y < 0 || x >= width || y >= height))
                    return;
                const button = kind === "press" || kind === "double" || kind === "release" ? event.button : 0;
                if (button < 0 || button > 2)
                    return;
                // A detached pane has its own coordinates.
                const base = node.ownerDocument === document && document.getElementById("surface")?.getBoundingClientRect();
                const delta = (value) => Math.max(-32768, Math.min(32767, Math.round(-value)));
                sendWidgetClick(item.name, x, y, {
                    kind, button, buttons: event.buttons & 7, drag: captured,
                    gx: Math.round(event.screenX), gy: Math.round(event.screenY),
                    ...(base ? { at: [Math.floor(event.clientX - base.left), Math.floor(event.clientY - base.top)] } : {}),
                    dx: kind === "wheel" ? delta(event.deltaX) : 0,
                    dy: kind === "wheel" ? delta(event.deltaY) : 0,
                });
            };
            node.onmousedown = (e) => report(e.detail === 2 && kinds.includes("double") ? "double" : "press", e);
            node.onmouseup = (e) => {
                report("release", e);
                if (drag?.view === view && e.button === drag.button)
                    stopDrag();
            };
            node.onmouseenter = (e) => report("enter", e);
            node.onmouseleave = (e) => report("leave", e);
            if (kinds.includes("move"))
                node.onmousemove = (e) => report("move", e);
            if (kinds.includes("wheel"))
                node.onwheel = (e) => {
                    e.preventDefault();
                    report("wheel", e);
                };
            if (item.click || kinds.includes("release") || kinds.includes("double")) {
                node.oncontextmenu = (e) => e.preventDefault();
                node.classList.add("clickable");
            }
            if (button) {
                node.tabIndex = commandsEnabled ? 0 : -1;
                node.style.outlineOffset = "-2px";
                node.setAttribute("aria-label", item.accessible || item.title || node.textContent || item.name);
                const activate = () => {
                    if (!commandsEnabled || !node.isConnected || !node.getClientRects().length)
                        return;
                    const x = Math.floor(width / 2), y = Math.floor(height / 2);
                    if (item.click)
                        sendWidgetClick(item.name, x, y);
                    if (kinds.includes("release"))
                        sendWidgetClick(item.name, x, y, { kind: "release", button: 0, buttons: 0, gx: 0, gy: 0, dx: 0, dy: 0 });
                };
                // Assistive technology may issue a click without mouse events.
                node.onclick = e => { if (e.detail === 0 && e.target === node)
                    activate(); };
                node.onblur = () => { if (heldButton === view)
                    cancelButton(); };
                node.onkeydown = e => {
                    if (!commandsEnabled || e.target !== node || !plainKey(e) || (e.key !== "Enter" && e.key !== " "))
                        return;
                    e.preventDefault();
                    if (e.repeat || heldButton)
                        return;
                    if (e.key === "Enter")
                        activate();
                    else {
                        heldButton = view;
                        view.refreshStyle?.();
                    }
                };
                node.onkeyup = e => {
                    if (e.key !== " " || heldButton !== view)
                        return;
                    cancelButton();
                    if (e.target === node && plainKey(e))
                        activate();
                };
            }
        }
        if (item.kind === "label") {
            node.setAttribute("aria-live", item.live || "off");
            if (item.accessible)
                node.setAttribute("aria-label", item.accessible);
            if (item.role === "graphic")
                node.setAttribute("role", "img");
            if (item.role === "button") {
                node.setAttribute("role", "button");
                if (!commandsEnabled || !button)
                    node.setAttribute("aria-disabled", "true");
            }
            for (const key of ["aria-valuenow", "aria-valuemin", "aria-valuemax"])
                node.removeAttribute(key);
            if (item.role === "progressbar" && item.value) {
                node.setAttribute("role", "progressbar");
                node.setAttribute("aria-valuenow", String(item.value[0]));
                node.setAttribute("aria-valuemin", String(item.value[1]));
                node.setAttribute("aria-valuemax", String(item.value[2]));
            }
        }
        paintCursor(view, item);
        if (item.svg) {
            const { rotation, shear: [x, y], tint } = item.svg;
            node.classList.add("svg-art");
            node.style.setProperty("--svg-transform", "rotate(" + rotation + "deg) matrix(1," + y + "," + x + ",1,0,0)");
            if (tint) {
                node.classList.add("svg-tinted");
                node.style.setProperty("--svg-tint", "rgb(" + tint.join(",") + ")");
            }
        }
        if (view.image !== item.image || view.imageRevision !== item.imageRevision) {
            // A different sprite cancels the old request but keeps its decoded
            // frame until the replacement is ready. An explicit clear is immediate.
            if (!item.image)
                revokeImage(view);
            else if (view.image !== item.image)
                view.loadingBackground = undefined;
            view.image = item.image;
            view.imageRevision = item.imageRevision;
            if (item.image && !view.loadingBackground)
                void loadBackground(view, item.image);
        }
        if (view.blob)
            paintBackground(view, view.blob);
    }
    // Reordering a connected subtree with insertBefore detaches its focused
    // descendant. Prefer an atomic move so IME and keyboard focus survive.
    // Older WebViews need focus restored before painting new scripted edits.
    function placeWidget(parent, node, before) {
        const dest = parent;
        if (node.isConnected && parent.isConnected && node.ownerDocument === parent.ownerDocument && dest.moveBefore) {
            dest.moveBefore(node, before);
            return;
        }
        const doc = parent.ownerDocument, active = doc.activeElement;
        const focused = commandsEnabled && node.contains(active) ? active : null;
        const input = focused?.matches("input,textarea") ? focused : null;
        const start = input?.selectionStart, end = input?.selectionEnd, direction = input?.selectionDirection;
        parent.insertBefore(node, before);
        if (focused && doc.activeElement === doc.body && focused.isConnected) {
            focused.focus({ preventScroll: true });
            if (input && start != null && end != null && doc.activeElement === input)
                input.setSelectionRange(start, end, direction ?? undefined);
        }
    }
    // Kept here, as it can be in the document of a window of its own.
    const mapper = document.getElementById("embedded-map");
    let nextSubtreeRevision = 0;
    let latest;
    function render(data) {
        latest = data;
        packageFonts(data.fonts);
        const root = document.getElementById("widgets");
        const live = new Set();
        const last = new Map();
        const mapParent = data.mapBox?.parent ?? "main";
        let siblings = 0;
        let aboveMap = null;
        for (const item of data.items) {
            const ancestor = views.get(item.parent);
            const parent = item.kind === "userwindow" ? panels :
                item.parent === "main" ? root : ancestor?.panel?.content ?? ancestor?.node;
            if (!parent)
                continue;
            live.add(item.name);
            let view = views.get(item.name);
            if (view && !view.node.classList.contains(item.kind)) {
                if (drag?.view === view)
                    stopDrag();
                revoke(view);
                OwnWindow.drop("w:" + item.name);
                view.node.remove();
                view = undefined;
            }
            if (!view) {
                view = { node: document.createElement("div"), key: "", image: null, imageRevision: 0 };
                views.set(item.name, view);
            }
            // One in a window of its own is drawn there, out of this order.
            const own = item.kind === "userwindow" && OwnWindow.isOut("w:" + item.name);
            let before = last.get(parent)?.nextElementSibling ?? (last.has(parent) ? null : parent.firstElementChild);
            // Skip the existing canvas during reconciliation so a stationary map
            // never forces the widgets above it to lose focus on every frame.
            if (before === mapper)
                before = mapper.nextElementSibling;
            if (item.kind !== "userwindow" && item.parent === mapParent && siblings++ === data.mapBox?.layer)
                aboveMap = view.node;
            if (!own) {
                if (view.node !== before)
                    placeWidget(parent, view.node, before);
                last.set(parent, view.node);
            }
            const key = Widgets.styleRevision + ":" + (ancestor?.subtreeRevision ?? 0) + ":" + JSON.stringify(item);
            if (key !== view.key) {
                paint(view, item);
                view.key = key;
                if (item.kind === "scrollbox" || item.kind === "userwindow")
                    view.subtreeRevision = ++nextSubtreeRevision;
                if (own)
                    reportOwn(view.panel);
            }
        }
        for (const [name, view] of views)
            if (!live.has(name)) {
                if (drag?.view === view)
                    stopDrag();
                revoke(view);
                views.delete(name);
                OwnWindow.drop("w:" + name);
                view.node.remove();
            }
        const mapHome = views.get(mapParent)?.panel?.content ?? root;
        if (mapper.parentElement !== mapHome || mapper.nextElementSibling !== aboveMap)
            mapHome.insertBefore(mapper, aboveMap);
        layoutPanels();
    }
    Widgets.render = render;
})(Widgets || (Widgets = {}));
