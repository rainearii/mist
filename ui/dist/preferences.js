"use strict";
// Keep the same form mounted while navigating so unsaved values survive searches.
var Preferences;
(function (Preferences) {
    const byId = (id) => document.getElementById(id);
    const dialog = byId("display");
    const search = byId("pref-search");
    const pages = byId("pref-pages");
    const protocols = byId("protocol-options");
    const ircOptions = byId("irc-options");
    const categories = Array.from(dialog.querySelectorAll("#pref-nav button"), button => ({
        button, page: byId(button.getAttribute("aria-controls"))
    }));
    const form = byId("display-form");
    const control = (key) => form.elements.namedItem(key);
    const booleans = ["compactInput", "inputGrow", "f3Search", "inputConsoleFont", "avoidMap", "routePreview", "editorNumbers", "editorSyntax", "muteApi", "muteGame", "completion", "selectHistory", "unixEndings", "ignoreGa", "activity", "notifications", "alerts", "autoClear", "toolbar", "menuBar", "sendButton", "passwordButton", "editorWrap", "announcements", "reduceMotion", "blink", "focusOutline", "shortcuts"];
    const numbers = ["inputSize", "inputRows", "spacing", "iconSize", "editorSize", "editorTab"];
    const logging = ["logHtml", "logTime"];
    const families = {
        default: 'Consolas,"DejaVu Sans Mono",monospace',
        system: 'ui-monospace,monospace',
        courier: '"Courier New","Liberation Mono",monospace'
    };
    const family = control("family");
    const localFont = control("localFont");
    const fontSearch = byId("font-search");
    const matches = byId("font-matches");
    const source = byId("font-source");
    const testDrive = byId("font-preview");
    let catalog = [];
    const validName = (name) => !!name && !/["\\\x00-\x1f\x7f-\x9f]/.test(name) &&
        new TextEncoder().encode(name).length <= 96;
    function stack(key, name) {
        if (key === "portable")
            return validName(name) ? '"Mist Profile ' + name + '",monospace' : families.system;
        if (key !== "local")
            return families[key];
        return validName(name) ? '"' + name + '",monospace' : families.system;
    }
    function describeFont(name) {
        const ctx = document.createElement("canvas").getContext("2d");
        if (!ctx)
            return MenuLanguage.text("Check the preview below for alignment.");
        const width = (font, text) => {
            ctx.font = "48px " + font;
            return ctx.measureText(text).width;
        };
        const quoted = '"' + name + '",';
        const probe = "iiWW 00@.#";
        if (width(quoted + "serif", probe) !== width(quoted + "monospace", probe))
            return MenuLanguage.text("Font unavailable. Using monospace until installed. Check the family name or restart M*st after installation.");
        const font = quoted + "monospace";
        const cell = width(font, " ");
        for (let i = 33; i <= 126; i++)
            if (Math.abs(width(font, String.fromCharCode(i)) - cell) > 0.01)
                return MenuLanguage.text("Character widths vary. Maps and tables may not line up.");
        return MenuLanguage.text("Available on this computer. Printable ASCII characters have equal widths.");
    }
    const packs = new Map();
    const installed = new Set();
    const loaded = new Map();
    const ready = byId("font-ready");
    const install = byId("font-install");
    const remove = byId("font-remove");
    const portable = form.querySelector('[name=family] option[value=portable]');
    let busy = false;
    let activeFont = "";
    let manifest;
    function loadPacks() {
        return manifest ??= (async () => {
            const response = await fetch("/font-packs", { headers: auth });
            if (!response.ok)
                throw Error(MenuLanguage.text("Cannot read the profile font list."));
            const data = await response.json();
            for (const pack of data.packs)
                packs.set(pack.name, pack);
            for (const name of data.installed)
                installed.add(name);
        })().catch(e => { manifest = undefined; throw e; });
    }
    let fontStatus = () => "";
    function progress(message, name) {
        fontStatus = name === undefined ? () => message : () => fontMessage(message, name);
        renderProgress();
    }
    function renderProgress() {
        const text = fontStatus();
        byId("font-progress").textContent = text;
        byId("font-progress").hidden = !text;
    }
    async function requestFont(name, action) {
        const response = await fetch("/font-packs", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: JSON.stringify({ name, action }) });
        if (!response.ok)
            throw Error(await response.text() || MenuLanguage.text("Could not open this font."));
        return response;
    }
    async function registerFont(name, action) {
        await loadPacks();
        const pack = packs.get(name);
        if (!pack)
            throw Error(MenuLanguage.text("This profile font is unavailable in this version."));
        if (loaded.has(name))
            return;
        const bytes = await (await requestFont(name, action)).arrayBuffer();
        installed.add(name);
        // The first member is the original license. Only the following TTFs
        // enter the font parser, after host-side size and digest checks.
        let offset = pack.files[0].size;
        const faces = await Promise.all(pack.files.slice(1).map(({ file, size }) => {
            const data = bytes.slice(offset, offset + size);
            offset += size;
            const weight = file.includes("wght") ? "100 900" : file.includes("Bold") ? "700" : "400";
            return new FontFace('Mist Profile ' + name, data, { weight, style: file.includes("Italic") ? "italic" : "normal" }).load();
        }));
        if (loaded.has(name))
            return;
        for (const face of faces)
            OwnWindow.addFont(face);
        // The browser does not tell of fonts that were loaded before they were added.
        document.fonts.dispatchEvent(new Event("loadingdone"));
        loaded.set(name, faces);
    }
    function operationError(e) {
        progress(e instanceof Error ? e.message : MenuLanguage.text("Font operation failed."));
    }
    function fontMessage(template, name) {
        return MenuLanguage.text(template).replace("{name}", () => name);
    }
    function selectPortable(name) {
        portable.textContent = fontMessage("{name} (profile)", name);
        family.value = "portable";
        localFont.value = name;
    }
    async function manageFont(removing) {
        const face = matches.selectedIndex < 0 ? undefined : catalog[Number(matches.value)];
        if (!face || busy)
            return;
        const name = face.name;
        if (removing && (activeFont === name || !confirm(fontMessage("Remove {name} from this profile?", name))))
            return;
        busy = matches.disabled = fontSearch.disabled = ready.disabled = install.disabled = remove.disabled = true;
        progress(removing ? "Removing {name}…" : "Loading {name}…", name);
        try {
            if (removing) {
                await requestFont(name, "remove");
                installed.delete(name);
                for (const item of loaded.get(name) ?? [])
                    for (const doc of OwnWindow.documents())
                        doc.fonts.delete(item);
                loaded.delete(name);
                if (family.value === "portable" && localFont.value === name)
                    family.value = "default";
                progress("{name} removed.", name);
            }
            else {
                await registerFont(name, installed.has(name) ? "load" : "install");
                if (dialog.open) {
                    selectPortable(name);
                    search.value = "";
                    navigate(categories.find(c => c.button.id === "pref-appearance"));
                    byId("pref-sample").scrollIntoView({ block: "nearest" });
                }
                progress("{name} installed for this profile. Save for profile to use it next time.", name);
            }
            preview();
            if (dialog.open)
                updateChanges();
        }
        catch (e) {
            operationError(e);
        }
        finally {
            busy = matches.disabled = fontSearch.disabled = ready.disabled = install.disabled = remove.disabled = false;
            showMatch();
        }
    }
    install.onclick = () => manageFont(false);
    remove.onclick = () => manageFont(true);
    ready.onchange = () => { progress(""); filterFonts(); };
    function showMatch() {
        const face = matches.selectedIndex < 0 ? undefined : catalog[Number(matches.value)];
        byId("font-actions").hidden = !face;
        byId("font-count").textContent = face ? MenuLanguage.text("{count} of {total} fonts").replace("{count}", String(matches.length)).replace("{total}", String(catalog.length)) : MenuLanguage.text("No matching fonts");
        const pack = face && packs.get(face.name);
        byId("font-license").hidden = install.hidden = !pack;
        remove.hidden = !pack || !installed.has(pack.name);
        if (!face)
            return;
        if (pack) {
            const present = installed.has(face.name);
            const size = Math.ceil(pack.files.reduce((n, f) => n + f.size, 0) / 1024);
            install.textContent = present ? fontMessage("Use {name}", face.name) : MenuLanguage.text("Install for profile");
            remove.disabled = busy || activeFont === face.name;
            const origin = pack.id === "hack" ? MenuLanguage.text("Included offline · MIT and Bitstream Vera") :
                (present ? "SIL Open Font License" : MenuLanguage.text("Google Fonts via GitHub") + " · " + size + " KiB · SIL Open Font License");
            byId("font-license").textContent = origin + (present ? " · " + MenuLanguage.text("Installed") : "") +
                (present && activeFont === face.name ? " · " + MenuLanguage.text("Select and save another font before removing this one.") : "");
        }
        testDrive.href = face.preview;
        source.hidden = !face.source;
        if (face.source) {
            source.href = face.source;
            source.textContent = MenuLanguage.text("Get font") + " ↗ " + new URL(face.source).hostname.replace(/^www\./, "");
        }
    }
    const normalize = (s) => s.toLowerCase().replace(/[^a-z0-9]/g, "");
    function filterFonts() {
        const q = normalize(fontSearch.value);
        const options = [];
        catalog.forEach((face, i) => {
            if (ready.checked && !packs.has(face.name))
                return;
            if (normalize(face.name).includes(q) || normalize(face.family).includes(q))
                options.push(new Option(face.name, String(i)));
        });
        matches.replaceChildren(...options);
        if (!q && !busy) {
            const preferred = catalog.findIndex(f => f.name === (activeFont || "Hack"));
            if (options.some(o => o.value === String(preferred)))
                matches.value = String(preferred);
        }
        matches.disabled = !options.length;
        showMatch();
    }
    byId("font-copy").onclick = async () => {
        const url = source.hidden ? testDrive.href : source.href;
        try {
            await navigator.clipboard.writeText(url);
            byId("font-count").textContent = MenuLanguage.text("Link copied");
        }
        catch {
            byId("font-count").textContent = url;
        }
    };
    fontSearch.oninput = () => { progress(""); filterFonts(); };
    fontSearch.onkeydown = e => { if (e.key === "Enter") {
        e.preventDefault();
        matches.focus();
    } };
    matches.onchange = () => { progress(""); showMatch(); };
    byId("font-use").onclick = () => {
        if (matches.selectedIndex < 0)
            return;
        family.value = "local";
        localFont.value = catalog[Number(matches.value)].family;
        search.value = "";
        navigate(categories.find(c => c.button.id === "pref-appearance"));
        preview();
        localFont.select();
        byId("pref-sample").scrollIntoView({ block: "nearest" });
    };
    async function loadFonts() {
        try {
            await loadPacks();
        }
        catch (e) {
            operationError(e);
        }
        if (catalog.length) {
            showMatch();
            return;
        }
        try {
            const response = await fetch("fonts.json");
            if (!response.ok)
                throw Error();
            catalog = await response.json();
            filterFonts();
        }
        catch {
            byId("font-count").textContent = MenuLanguage.text("Font list unavailable. You can still enter an installed family name.");
        }
    }
    Preferences.ansi = ["#000000", "#800000", "#008000", "#808000", "#000080", "#800080", "#008080", "#c0c0c0",
        "#808080", "#ff0000", "#00ff00", "#ffff00", "#0000ff", "#ff00ff", "#00ffff", "#ffffff"];
    const labels = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];
    const swatches = Preferences.ansi.map((color, i) => {
        const label = document.createElement("label");
        const sample = document.createElement("span");
        const input = document.createElement("input");
        input.type = "color";
        input.id = "ansi-" + i;
        input.oninput = () => { input.dataset.custom = "true"; };
        const name = (i < 8 ? "" : "Bright ") + labels[i % 8];
        const caption = document.createTextNode(name);
        sample.textContent = "Aa";
        label.append(caption, sample, input);
        byId("ansi-colors").append(label);
        return { sample, input, color, caption, name };
    });
    Preferences.lightAnsi = ["#000000", "#821922", "#116129", "#735400", "#142e83", "#762478", "#00585e", "#344354",
        "#646b75", "#bb222a", "#00813a", "#906200", "#164fc9", "#b01888", "#007a85", "#4f5e74"];
    function loadAnsi(saved) {
        swatches.forEach(({ input, color, caption, name }, i) => {
            caption.data = MenuLanguage.text(name);
            input.setAttribute("aria-label", caption.data + " (ANSI " + i + ")");
            input.value = saved[i] || (draftPalette("foreground") === lightDefaults ? Preferences.lightAnsi[i] : color);
            input.dataset.custom = String(!!saved[i]);
        });
    }
    byId("reset-ansi").onclick = () => { loadAnsi([]); preview(); };
    const consoleColors = ["foreground", "background"];
    const commandColors = ["inputForeground", "inputBackground", "inputCaret", "inputSelection", "inputSelected"];
    const editorColors = ["luaText", "luaBackground", "luaGutter", "luaKeyword", "luaString", "luaNumber", "luaCall", "luaComment"];
    const lightEditor = { luaText: "#202831", luaBackground: "#fafbfe", luaGutter: "#596676", luaKeyword: "#722899",
        luaString: "#924700", luaNumber: "#0c5194", luaCall: "#00635c", luaComment: "#38612a" };
    const chatColors = ["chatForeground", "chatBackground"];
    const colors = [...consoleColors, ...chatColors, ...commandColors, ...editorColors];
    const defaults = { foreground: "#dce7e9", background: "#000000", chatForeground: "#dce7e9", chatBackground: "#000000", inputForeground: "#dce7e9", inputBackground: "#000000",
        inputCaret: "#dce7e9", inputSelection: "#2454a6", inputSelected: "#ffffff",
        luaText: "#e1ebed", luaBackground: "#1a1c20", luaGutter: "#96a6b8", luaKeyword: "#ce9aff",
        luaString: "#f3c585", luaNumber: "#9ddcff", luaCall: "#6de0d6", luaComment: "#92bc84" };
    const lightDefaults = { ...defaults, ...lightEditor, foreground: "#192934", background: "#ffffff",
        chatForeground: "#192934", chatBackground: "#ffffff",
        inputForeground: "#192934", inputBackground: "#ffffff", inputCaret: "#192934" };
    const mode = control("theme");
    const inherited = mode.options[0];
    inherited.hidden = !!sharedMode || initialMode === "auto";
    byId("theme-shared").hidden = !sharedMode;
    const played = (settings) => sharedMode ?? settings?.theme ?? initialMode;
    function draftLight() {
        return resolveTheme((mode.value || initialMode)) === "light";
    }
    function draftPalette(key) {
        const custom = (name) => control(name).dataset.custom === "true" ? control(name).value : "";
        if (key.startsWith("input") && (custom("inputBackground") || custom("inputForeground"))) {
            return lightConsole(custom("inputForeground"), custom("inputBackground")) ? lightDefaults : defaults;
        }
        if (key.startsWith("chat")) {
            const text = custom("chatForeground"), back = custom("chatBackground");
            if (text || back)
                return lightConsole(text, back) ? lightDefaults : defaults;
            // Otherwise the panel looks like the console.
            const base = draftPalette("foreground");
            return { ...base, chatForeground: custom("foreground") || base.foreground, chatBackground: custom("background") || base.background };
        }
        if (key.startsWith("lua") && (custom("luaBackground") || custom("luaText"))) {
            return lightConsole(custom("luaText"), custom("luaBackground")) ? lightDefaults : defaults;
        }
        if (!draftLight() && !custom("background") && !custom("foreground"))
            return defaults;
        // Keep existing custom dark pairs legible when only one member was saved.
        if (key === "foreground" || key === "background") {
            return lightConsole(custom("foreground"), custom("background")) ? lightDefaults : defaults;
        }
        return draftLight() ? lightDefaults : defaults;
    }
    function lightConsole(foreground, background) {
        if (background)
            return contrast(background, "#000000") > contrast(background, "#ffffff");
        return !foreground || contrast(foreground, "#ffffff") >= contrast(foreground, "#000000");
    }
    Preferences.lightConsole = lightConsole;
    function refreshDefaults() {
        for (const key of colors)
            if (control(key).dataset.custom !== "true")
                setColor(key, "");
        swatches.forEach(({ input, color }, i) => {
            if (input.dataset.custom !== "true")
                input.value = draftPalette("foreground") === lightDefaults ? Preferences.lightAnsi[i] : color;
        });
        preview();
    }
    mode.onchange = refreshDefaults;
    function setColor(key, value) {
        control(key).value = value || draftPalette(key)[key];
        control(key).dataset.custom = String(!!value);
    }
    for (const key of colors)
        control(key).oninput = () => {
            control(key).dataset.custom = "true";
            if (["foreground", "background", "luaBackground", "luaText", "inputForeground", "inputBackground", "chatForeground", "chatBackground"].includes(key))
                refreshDefaults();
        };
    byId("reset-colors").onclick = () => {
        for (const key of consoleColors)
            setColor(key, "");
        refreshDefaults();
    };
    byId("reset-chat-colors").onclick = () => {
        for (const key of chatColors)
            setColor(key, "");
        refreshDefaults();
    };
    byId("reset-input-colors").onclick = () => {
        for (const key of commandColors)
            setColor(key, "");
        preview();
    };
    byId("reset-editor-colors").onclick = () => {
        for (const key of editorColors)
            setColor(key, "");
        preview();
    };
    byId("light-editor-colors").onclick = () => {
        for (const key of editorColors)
            setColor(key, lightEditor[key]);
        preview();
    };
    function contrast(a, b) {
        function luminance(color) {
            const [r, g, b] = [1, 3, 5].map(i => {
                const value = parseInt(color.slice(i, i + 2), 16) / 255;
                return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
            });
            return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        }
        const x = luminance(a), y = luminance(b);
        return (0.05 + Math.max(x, y)) / (0.05 + Math.min(x, y));
    }
    function previewEditor() {
        const sample = byId("lua-sample");
        const syntax = control("editorSyntax").checked;
        const gutter = control("editorNumbers").checked;
        sample.classList.toggle("plain", !syntax);
        sample.classList.toggle("no-gutter", !gutter);
        sample.style.fontSize = Math.min(32, Math.max(11, control("editorSize").valueAsNumber || 14)) + "px";
        sample.style.tabSize = String(Math.min(8, Math.max(1, control("editorTab").valueAsNumber || 2)));
        sample.style.whiteSpace = control("editorWrap").checked ? "pre-wrap" : "pre";
        const issues = [];
        for (const key of editorColors) {
            const input = control(key);
            sample.style.setProperty("--" + key, input.value);
            if (key === "luaBackground" || (key === "luaGutter" ? !gutter : key !== "luaText" && !syntax))
                continue;
            if (contrast(input.value, control("luaBackground").value) < 4.5)
                issues.push(input.labels[0].textContent);
        }
        const warning = byId("lua-contrast");
        warning.hidden = !issues.length;
        warning.textContent = issues.length ? MenuLanguage.text("Low contrast against the background for {items}.").replace("{items}", issues.join(", ")) : "";
    }
    function previewLogName() {
        const field = control("logTemplate");
        const pattern = field.value;
        const valid = pattern.length <= 48 && /^(?:[A-Za-z0-9_-]|%[YmdHMS])*$/.test(pattern);
        const warning = MenuLanguage.text("Use letters A–Z, digits, hyphens, underscores and the listed date fields.");
        field.setCustomValidity(valid ? "" : warning);
        const now = new Date().toISOString();
        const parts = {
            Y: now.slice(0, 4), m: now.slice(5, 7), d: now.slice(8, 10),
            H: now.slice(11, 13), M: now.slice(14, 16), S: now.slice(17, 19)
        };
        const label = pattern.replace(/%([YmdHMS])/g, (_, field) => parts[field]);
        const extension = control("logHtml").value === "true" ? ".html" : ".txt";
        byId("log-name-preview").textContent = valid ?
            MenuLanguage.text("Example: ") + "session-" + (label ? label + "--" : "") + "123456-0" + extension : warning;
    }
    // Text as a game sends it, with the basic 16 and some exact colors.
    const visionSample = [
        [["Guard", "#800000"], [" hits you. ", ""], ["You heal.", "#008000"]],
        [["HP 21", "#ff0000"], ["  ", ""], ["SP 80", "#00ff00"], ["  ", ""], ["XP 140", "#ffff00"]],
        [["[Tell]", "#800080"], ["  ", ""], ["[Party]", "#000080"], ["  ", ""], ["[Say]", "#008080"]],
        [["a rusty key", "#d7875f"], ["  ", ""], ["a healing herb", "#87af5f"]],
        [[" DANGER ", "#ffffff", "#af0000"], ["  ", ""], [" SAFE ", "#ffffff", "#005f00"]],
    ];
    function previewVision() {
        const kind = control("colorVision").value, strength = control("colorVisionStrength");
        strength.disabled = kind === "off";
        byId("vision-strength").textContent = strength.value + "%";
        const view = { fg: control("foreground").value, bg: control("background").value, light: draftPalette("foreground") === lightDefaults,
            ansi: swatches.map(({ input }) => input.dataset.custom === "true" ? input.value : "") };
        dialog.querySelectorAll("#vision-samples pre").forEach((box, after) => {
            box.style.color = view.fg;
            box.style.backgroundColor = view.bg;
            box.replaceChildren(...visionSample.flatMap((line, i) => [...i ? ["\n"] : [], ...line.map(([text, fg, bg]) => {
                    const span = document.createElement("span");
                    const run = { fg, bg: bg ?? "#000000", defaultFg: !fg, defaultBg: !bg };
                    const seen = after && kind !== "off" ? ColorVision.text(run, view, kind, strength.valueAsNumber / 100) : {};
                    span.textContent = text;
                    span.style.color = seen.fg ?? ColorVision.normal(run, view);
                    span.style.backgroundColor = seen.bg ?? bg ?? "";
                    return span;
                })]));
        });
    }
    const preview = () => {
        previewLogName();
        previewEditor();
        previewVision();
        const sample = byId("pref-sample");
        sample.style.color = control("foreground").value;
        sample.style.backgroundColor = control("background").value;
        for (const { sample, input, color } of swatches) {
            sample.style.backgroundColor = control("background").value;
            sample.style.color = input.dataset.custom === "true" || draftPalette("foreground") === lightDefaults ? input.value : darkPalette[color] ?? color;
            input.title = input.value + MenuLanguage.text(input.dataset.custom === "true" ? " (custom)" : " (default)");
        }
        const local = family.value === "local";
        byId("local-font-row").hidden = byId("font-check").hidden = localFont.disabled = !local;
        const name = localFont.value.trim();
        const error = local && !validName(name) ? MenuLanguage.text("Enter an installed font family name without quotes or backslashes (up to 96 bytes).") : "";
        localFont.setCustomValidity(error);
        if (local)
            byId("font-check").textContent = error || describeFont(name);
        sample.style.fontFamily = stack(family.value, name);
        sample.style.fontSize = Math.min(26, Math.max(11, control("font").valueAsNumber || 18)) + "px";
        const command = byId("input-sample");
        const selected = command.querySelector("span");
        command.style.fontFamily = control("inputConsoleFont").checked ? sample.style.fontFamily : families.default;
        command.style.fontSize = Math.min(32, Math.max(11, control("inputSize").valueAsNumber || 18)) + "px";
        command.style.lineHeight = control("compactInput").checked ? "1.1" : "1.35";
        command.style.color = control("inputForeground").value;
        command.style.backgroundColor = control("inputBackground").value;
        const caret = control("inputCaret");
        if (caret.dataset.custom !== "true")
            caret.value = control("inputForeground").value;
        command.style.setProperty("--preview-caret", caret.value);
        selected.style.color = control("inputSelected").value;
        selected.style.backgroundColor = control("inputSelection").value;
        const warning = byId("input-contrast");
        const issues = [];
        if (contrast(control("inputForeground").value, control("inputBackground").value) < 4.5)
            issues.push("command text");
        if (contrast(control("inputSelected").value, control("inputSelection").value) < 4.5)
            issues.push("selected text");
        if (contrast(caret.value, control("inputBackground").value) < 3)
            issues.push("caret");
        warning.hidden = !issues.length;
        warning.textContent = issues.length ? MenuLanguage.text("Low contrast for {items}. Try lighter or darker colors.").replace("{items}", issues.map(MenuLanguage.text).join(", ")) : "";
        sample.style.lineHeight = String(Math.min(200, Math.max(100, control("spacing").valueAsNumber || 122)) / 100);
    };
    form.addEventListener("input", preview);
    const keyChoices = new Map();
    const savedKeys = new Map();
    const isHidden = (select) => select.parentElement.hidden;
    function checkKeys() {
        // A key of screen reader mode whose row does not show gives way: the player could not change it here.
        const shown = [...keyChoices.values()].filter(select => !isHidden(select)).map(select => select.value);
        for (const [id, select] of keyChoices)
            if (isHidden(select))
                select.value = shown.includes(savedKeys.get(id)) ? "" : savedKeys.get(id);
        const conflicts = new Set();
        const used = new Set();
        for (const select of keyChoices.values()) {
            const key = select.value;
            if (key && used.has(key))
                conflicts.add(key);
            used.add(key);
        }
        for (const select of keyChoices.values()) {
            const conflict = conflicts.has(select.value);
            select.setCustomValidity(conflict ? MenuLanguage.text("Choose a different shortcut or clear the other assignment.") : "");
            select.setAttribute("aria-invalid", String(conflict));
        }
        byId("key-conflicts").textContent = conflicts.size ? MenuLanguage.text("Assigned more than once: ") + [...conflicts].join(", ") : "";
    }
    function keyTemplate() {
        const select = document.createElement("select");
        select.add(new Option("", ""));
        const functions = document.createElement("optgroup");
        // Leave browser, output review, search and menu keys alone.
        for (const prefix of ["", "Shift+"]) {
            for (const number of [4, 8, 9, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24]) {
                const key = prefix + "F" + number;
                functions.append(new Option(key, key));
            }
        }
        select.add(functions);
        for (const prefix of ["Alt", "Ctrl+Alt", "Alt+Shift", "Ctrl+Alt+Shift"]) {
            const group = document.createElement("optgroup");
            group.label = prefix;
            const digits = prefix.endsWith("Shift") ? "" : "0123456789";
            for (const letter of "ABCDEFGHIJKLMNOPQRSTUVWXYZ" + digits) {
                const key = prefix + "+" + letter;
                if (key !== "Ctrl+Alt+S")
                    group.append(new Option(key, key));
            }
            select.add(group);
        }
        return select;
    }
    function editKeys(overrides) {
        const keys = byId("pref-keys");
        if (!keyChoices.size) {
            const template = keyTemplate();
            for (const { button, original } of menuBindings) {
                const title = document.createElement("dt"), value = document.createElement("dd");
                keys.append(title, value);
                if (button.id === "emergency" || button.id === "palette-open") {
                    value.textContent = original;
                    continue;
                }
                const select = template.cloneNode(true);
                select.id = "bind-" + button.id;
                select.onchange = checkKeys;
                keyChoices.set(button.id, select);
                value.append(select);
            }
        }
        const titles = keys.querySelectorAll("dt");
        for (const [i, { button, original, label }] of menuBindings.entries()) {
            // The keys of screen reader mode show with it.
            titles[i].hidden = titles[i].nextElementSibling.hidden =
                button.hidden && button.id.startsWith("reader-");
            titles[i].textContent = MenuLanguage.text(label);
            const select = keyChoices.get(button.id);
            if (select) {
                select.setAttribute("aria-label", MenuLanguage.text("Shortcut for {name}").replace("{name}", MenuLanguage.text(label)));
                select.options[0].text = MenuLanguage.text("Unassigned");
                select.querySelector("optgroup").label = MenuLanguage.text("Function keys");
                select.value = overrides[button.id] ?? original;
                savedKeys.set(button.id, select.value);
            }
        }
        checkKeys();
    }
    byId("reset-menu-keys").onclick = () => {
        editKeys({});
        control("scrollClick").value = "middle";
    };
    function readIrc() {
        const host = control("ircHost").value.trim(), nick = control("ircNick").value.trim();
        const channels = [...new Set(control("ircChannels").value.split(",").map(s => s.trim()).filter(Boolean))];
        return { host, nick, channels, port: control("ircPort").valueAsNumber, tls: control("ircTls").checked };
    }
    function validateIrc() {
        const { host, nick, channels } = readIrc();
        const target = (s) => !/[\s,:\p{Cc}]/u.test(s) && new TextEncoder().encode(s).length <= 100;
        const validHost = host.includes(":") ? (() => { try {
            new URL("https://[" + host + "]");
            return /^[A-Fa-f0-9:.]+$/.test(host);
        }
        catch {
            return false;
        } })()
            : host.split(".").every(label => /^[a-z0-9-]{1,63}$/i.test(label) && !/^-|-$/.test(label));
        control("ircHost").setCustomValidity(validHost ? "" : MenuLanguage.text("Enter a hostname or IP address without a port."));
        control("ircNick").setCustomValidity(target(nick) && !/^[#&+]|[!@]/.test(nick) ? "" : MenuLanguage.text("Enter a single nickname of up to 100 bytes."));
        control("ircChannels").setCustomValidity(channels.length <= 32 && channels.every(s => target(s) && /^[#&+!]/.test(s)) ? "" : MenuLanguage.text("Enter up to 32 channel names of at most 100 bytes, starting with #, &, + or !."));
    }
    byId("irc-options").addEventListener("input", validateIrc);
    function open(settings) {
        mode.value = sharedMode ?? settings.theme ?? (initialMode === "auto" ? "auto" : "");
        control("menuLanguage").value = settings.menuLanguage ?? "en";
        const irc = settings.irc ?? { host: "irc.libera.chat", nick: "", tls: true, port: 6697, channels: [] };
        control("ircHost").value = irc.host;
        control("ircPort").value = String(irc.port);
        control("ircTls").checked = irc.tls;
        control("ircNick").value = irc.nick;
        control("ircChannels").value = irc.channels.join(", ");
        validateIrc();
        for (const key of booleans)
            control(key).checked = settings[key];
        for (const key of numbers)
            control(key).value = String(settings[key]);
        control("openInTab").checked = settings.openInTab ?? true;
        control("splitScroll").checked = settings.splitScroll ?? true;
        control("webSearch").value = settings.webSearch ?? "off";
        control("logTemplate").value = settings.logTemplate || "";
        control("discordId").value = settings.discordId;
        control("discordStatus").value = settings.discordStatus;
        for (const key of logging)
            control(key).value = String(settings[key] ?? "");
        loadAnsi(settings.ansi ?? []);
        for (const key of colors)
            setColor(key, settings[key] ?? "");
        control("chatPanel").value = settings.chatPanel ?? "auto";
        control("colorVision").value = settings.colorVision ?? "off";
        control("colorVisionStrength").value = String(settings.colorVisionStrength ?? 100);
        control("sentText").value = settings.sentText;
        control("editorAuto").checked = settings.editorAuto;
        control("editorApi").checked = settings.editorApi;
        control("editorMin").value = String(settings.editorMin);
        control("bufferLines").value = String(settings.bufferLines);
        control("blankLines").value = settings.blankLines;
        control("controlPictures").checked = settings.controlPictures;
        control("speechCaptions").checked = settings.speechCaptions;
        control("reviewKey").value = settings.reviewKey ?? "off";
        const reader = settings.reader ?? Speak.defaults;
        control("readerMode").checked = reader.mode === true;
        control("readerSpeak").value = reader.speak;
        control("readerPrompts").value = reader.prompts;
        control("readerDecoration").checked = reader.decoration;
        control("readerOwn").checked = reader.own;
        control("readerFocused").checked = reader.focused;
        control("columns").value = settings.columns == null ? "" : String(settings.columns);
        portable.textContent = MenuLanguage.text("Profile font");
        if (settings.family === "portable")
            selectPortable(settings.localFont);
        else
            family.value = settings.family;
        localFont.value = settings.localFont || "";
        void loadFonts();
        editKeys(settings.menuKeys ?? {});
        control("scrollClick").value = settings.scrollClick ?? "middle";
        refreshDefaults();
    }
    Preferences.open = open;
    function read(before) {
        const settings = { ...before };
        // Saving unrelated controls must not pin the launcher's inherited mode.
        // The shared mode is saved on its own and leaves the profile's old one alone.
        if (!sharedMode)
            settings.theme = !mode.value || (mode.value === "auto" && initialMode === "auto" && !before.theme)
                ? null : mode.value;
        settings.menuLanguage = control("menuLanguage").value;
        settings.irc = readIrc();
        settings.menuKeys = Object.fromEntries(Array.from(keyChoices, ([id, select]) => [id, select.value]));
        settings.ansi = swatches.map(({ input }) => input.dataset.custom === "true" ? input.value : "");
        for (const key of booleans)
            settings[key] = control(key).checked;
        for (const key of numbers)
            settings[key] = control(key).valueAsNumber;
        settings.openInTab = control("openInTab").checked ? undefined : false;
        settings.splitScroll = control("splitScroll").checked ? undefined : false;
        const click = control("scrollClick").value;
        settings.scrollClick = click === "middle" ? undefined : click;
        settings.webSearch = control("webSearch").value;
        settings.logTemplate = control("logTemplate").value;
        settings.discordId = control("discordId").value.trim();
        settings.discordStatus = control("discordStatus").value;
        for (const key of logging)
            settings[key] = control(key).value === "" ? null : control(key).value === "true";
        for (const key of colors)
            settings[key] = control(key).dataset.custom === "true" ? control(key).value : "";
        const panel = control("chatPanel").value;
        settings.chatPanel = panel === "auto" ? undefined : panel;
        for (const key of chatColors)
            settings[key] ||= undefined;
        const vision = control("colorVision").value, strength = control("colorVisionStrength").valueAsNumber;
        settings.colorVision = vision === "off" ? undefined : vision;
        settings.colorVisionStrength = strength === 100 ? undefined : strength;
        settings.sentText = control("sentText").value;
        settings.editorAuto = control("editorAuto").checked;
        settings.editorApi = control("editorApi").checked;
        settings.editorMin = control("editorMin").valueAsNumber;
        settings.bufferLines = control("bufferLines").valueAsNumber;
        settings.blankLines = control("blankLines").value;
        settings.controlPictures = control("controlPictures").checked;
        settings.speechCaptions = control("speechCaptions").checked;
        settings.reviewKey = control("reviewKey").value;
        const spoken = before.reader ?? Speak.defaults, readerMode = control("readerMode").checked;
        settings.reader = {
            mode: readerMode === (spoken.mode === true) ? spoken.mode : readerMode,
            speak: control("readerSpeak").value,
            prompts: control("readerPrompts").value,
            decoration: control("readerDecoration").checked,
            own: control("readerOwn").checked,
            focused: control("readerFocused").checked,
        };
        if (!before.reader && JSON.stringify(settings.reader) === JSON.stringify(Speak.defaults))
            settings.reader = undefined;
        if (readerMode && !spoken.mode) {
            settings.announcements = true;
            if (settings.reviewKey === "off")
                settings.reviewKey = "f7";
        }
        settings.columns = control("columns").value ? control("columns").valueAsNumber : null;
        settings.family = control("family").value;
        settings.localFont = validName(localFont.value.trim()) ? localFont.value.trim() : "";
        return settings;
    }
    Preferences.read = read;
    let applied = "";
    let live;
    function repaint() {
        if (live) {
            apply(live);
            applyConsoleColors(live);
        }
        else
            document.documentElement.dataset.theme = resolveTheme(played());
        if (dialog.open)
            refreshDefaults();
    }
    systemTheme.addEventListener("change", repaint);
    let saves = 0;
    /** Counts the saves, so that a reply from before one is not taken for a change. */
    function themeSaves() { return saves; }
    Preferences.themeSaves = themeSaves;
    /** The mode that all games share, or nothing. */
    function shared() { return sharedMode; }
    Preferences.shared = shared;
    /** Follows a change made in the connection manager or another game. */
    function follow(theme, since) {
        if (!sharedMode || since !== saves || theme === sharedMode || theme !== "auto" && theme !== "light" && theme !== "dark")
            return;
        // An unsaved choice in the open dialog stays.
        if (mode.value === sharedMode) {
            mode.value = theme;
            rebase(mode);
        }
        sharedMode = theme;
        repaint();
    }
    Preferences.follow = follow;
    /** Saves the chosen mode for the connection manager and all games. */
    async function saveTheme(auth) {
        const theme = mode.value;
        if (!sharedMode || theme === sharedMode)
            return;
        const result = await fetch("/theme", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: JSON.stringify(theme), signal: AbortSignal.timeout(6000) });
        if (!result.ok)
            throw Error();
        saves++;
        sharedMode = theme;
        rebase(mode);
        repaint();
    }
    Preferences.saveTheme = saveTheme;
    function apply(settings) {
        live = settings;
        const theme = resolveTheme(played(settings));
        const stamp = theme + JSON.stringify(settings);
        if (stamp === applied)
            return;
        applied = stamp;
        const turned = document.documentElement.dataset.theme !== theme;
        document.documentElement.dataset.theme = theme;
        if (turned)
            queueMicrotask(() => { drawMap(); Atlas.repaint(); });
        MenuLanguage.apply(settings.menuLanguage);
        renderProgress();
        inherited.textContent = MenuLanguage.text("Launcher default") + " (" +
            MenuLanguage.text(initialMode === "auto" ? "Automatic" : initialMode === "light" ? "Light" : "Dark") + ")";
        activeFont = settings.family === "portable" ? settings.localFont : "";
        if (activeFont)
            void registerFont(activeFont, "load").catch(operationError);
        const { style, classList } = document.body;
        byId("log").dataset.blanks = settings.blankLines;
        style.setProperty("--console-family", stack(settings.family, settings.localFont));
        style.setProperty("--console-leading", String(settings.spacing / 100));
        style.setProperty("--input-size", settings.inputSize + "px");
        const input = byId("line");
        const commandPalette = settings.inputForeground || settings.inputBackground
            ? lightConsole(settings.inputForeground, settings.inputBackground) ? lightDefaults : defaults
            : theme === "light" ? lightDefaults : defaults;
        style.setProperty("--input-fg", settings.inputForeground || commandPalette.inputForeground);
        style.setProperty("--input-bg", settings.inputBackground || commandPalette.inputBackground);
        style.setProperty("--input-caret", settings.inputCaret || "");
        classList.toggle("input-console-font", settings.inputConsoleFont);
        classList.toggle("compact-input", settings.compactInput);
        input.classList.toggle("custom-selection", !!(settings.inputSelection || settings.inputSelected));
        style.setProperty("--selected-bg", settings.inputSelection || defaults.inputSelection);
        style.setProperty("--selected-fg", settings.inputSelected || defaults.inputSelected);
        const brightEditor = settings.luaText || settings.luaBackground
            ? lightConsole(settings.luaText, settings.luaBackground) : theme === "light";
        for (const key of editorColors)
            style.setProperty("--" + key, settings[key] || (brightEditor ? lightEditor : defaults)[key]);
        document.body.dataset.luaAuto = String(settings.editorAuto ? settings.editorMin : 0);
        document.body.dataset.luaApi = String(settings.editorApi);
        style.setProperty("--editor-size", settings.editorSize + "px");
        style.setProperty("--editor-tab", String(settings.editorTab));
        style.setProperty("--editor-wrap", settings.editorWrap ? "pre-wrap" : "pre");
        classList.toggle("editor-no-syntax", settings.editorSyntax === false);
        classList.toggle("editor-no-numbers", settings.editorNumbers === false);
        classList.toggle("override-console-font", settings.family !== "default");
        classList.toggle("less-motion", settings.reduceMotion);
        classList.toggle("no-blink", !settings.blink);
        style.setProperty("--icon-zoom", String(settings.iconSize / 100));
        classList.toggle("focus-outline", settings.focusOutline);
        classList.toggle("menu-keys-off", !settings.shortcuts);
        byId("send").hidden = !settings.sendButton;
        byId("toolbar").hidden = !settings.toolbar;
        // One of the two always stays, so Preferences can still be reached.
        classList.toggle("no-menubar", settings.toolbar && !settings.menuBar);
        bindMenuKeys(settings.menuKeys ?? {}, settings.shortcuts, settings.scrollClick);
    }
    Preferences.apply = apply;
    const first = categories.find(({ button }) => button.id === "pref-appearance");
    let selected = first;
    // Track only the controls submitted by the display form. MCP, protocol
    // changes and font management have independent confirmation paths.
    const review = byId("pref-changes");
    const baseline = new Map();
    let reviewing = false;
    function fieldValue(field) {
        if (field instanceof HTMLInputElement && field.type === "checkbox")
            return String(field.checked);
        if (field.type === "color" && field.dataset.custom !== "true")
            return "inherited";
        return field.value;
    }
    function updateChanges() {
        let count = 0;
        for (const [field, value] of baseline) {
            const changed = fieldValue(field) !== value;
            field.toggleAttribute("data-edited", changed);
            if (changed)
                count++;
        }
        review.textContent = MenuLanguage.text("Changes") + " (" + count + ")";
    }
    function rebase(field) {
        if (baseline.has(field))
            baseline.set(field, fieldValue(field));
        updateChanges();
    }
    // Keep the current groups mounted while editing, even when the last
    // change in a group is reverted. Refilter on explicit navigation only.
    form.addEventListener("input", updateChanges);
    form.addEventListener("change", updateChanges);
    form.addEventListener("click", e => {
        if (e.target.closest("button"))
            updateChanges();
    });
    review.onclick = () => {
        reviewing = !reviewing;
        search.value = "";
        updateChanges();
        render();
    };
    // Match translated labels even when the user cannot type the accents.
    function searchable(text) {
        return text.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "");
    }
    function render() {
        const query = searchable(search.value.trim());
        review.setAttribute("aria-pressed", String(reviewing));
        const words = query.split(/\s+/);
        let any = false;
        for (const category of categories) {
            const { button, page } = category;
            const active = selected === category && !query && !reviewing;
            button.setAttribute("aria-pressed", String(active));
            let matching = false;
            for (const group of page.querySelectorAll("fieldset,details")) {
                const accessible = Array.from(group.querySelectorAll("[aria-label]"), el => el.getAttribute("aria-label"));
                const text = searchable([button.textContent, group.dataset.keywords, group.textContent, ...accessible].join(" "));
                // Only the desktop app has tabs.
                const available = group === protocols ? !protocols.hidden : group === ircOptions ? !ircOptions.disabled :
                    group.id !== "tab-options" || "mistWindow" in window;
                const found = available && (reviewing ? !!group.querySelector("[data-edited]") : words.every(word => text.includes(word)));
                // The protocol panel uses its own hidden state for "not available".
                if (group === protocols) {
                    protocols.classList.toggle("filtered", !found);
                    if (query && found)
                        protocols.open = true;
                }
                else
                    group.hidden = !found;
                matching ||= found;
            }
            page.hidden = button.hidden || !(query || reviewing ? matching : active);
            any ||= !page.hidden;
        }
        byId("pref-empty").hidden = any;
        byId("pref-empty").textContent = MenuLanguage.text(reviewing ? "No changes since you opened Preferences." : "No matching settings. Try a different search.");
        pages.scrollTop = 0;
    }
    function navigate(category) {
        reviewing = false;
        selected = category;
        search.value = "";
        render();
    }
    for (const category of categories)
        category.button.onclick = () => navigate(category);
    /** Opens the page with this setting and focuses it. */
    function show(key) {
        const field = control(key), category = categories.find(({ page }) => page.contains(field));
        if (!dialog.open || !category)
            return;
        navigate(category);
        field.focus();
    }
    Preferences.show = show;
    new MutationObserver(() => {
        if (!dialog.open)
            return;
        baseline.clear();
        for (const field of pages.querySelectorAll("input[name],select[name],#ansi-colors input,#pref-keys select")) {
            if (!field.closest("#settings-mcp,#protocol-options,#font-library"))
                baseline.set(field, fieldValue(field));
        }
        updateChanges();
        byId("pref-profile").textContent = byId("profile").textContent;
        // Scripts can only use IRC when M*st starts with --irc. A disabled group
        // is also left out of the form's checks.
        ircOptions.disabled = !current?.irc;
        navigate(first);
    }).observe(dialog, { attributes: true, attributeFilter: ["open"] });
    // A group may match its heading or keywords. Prefer the enabled field
    // whose label matches the most words, preserving document order for ties.
    function focusResult() {
        const words = searchable(search.value).split(/\s+/).filter(Boolean);
        let best, score = -1;
        for (const field of pages.querySelectorAll("input:enabled,select:enabled")) {
            if (!field.getClientRects().length || field.closest("[inert]"))
                continue;
            const labels = Array.from(field.labels ?? [], label => label.textContent);
            const binding = field.id.startsWith("bind-") ? field.value : "";
            const text = searchable([field.getAttribute("aria-label"), binding, ...labels].join(" "));
            const hits = words.filter(word => text.includes(word)).length;
            if (hits > score) {
                score = hits;
                best = field;
                if (hits === words.length)
                    break;
            }
        }
        best?.focus();
    }
    byId("pref-nav").addEventListener("keydown", e => {
        if (e.isComposing || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey)
            return;
        const visible = categories.filter(({ button }) => !button.hidden && !button.disabled);
        const index = visible.findIndex(({ button }) => button === e.target);
        if (index < 0)
            return;
        let next;
        switch (e.key) {
            case "ArrowUp":
                next = (index + visible.length - 1) % visible.length;
                break;
            case "ArrowDown":
                next = (index + 1) % visible.length;
                break;
            case "Home":
                next = 0;
                break;
            case "End":
                next = visible.length - 1;
                break;
            default: return;
        }
        e.preventDefault();
        navigate(visible[next]);
        visible[next].button.focus();
    });
    search.oninput = () => { reviewing = false; render(); };
    dialog.addEventListener("keydown", e => {
        if (e.isComposing)
            return;
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
            e.preventDefault();
            search.select();
        }
        else if (e.target === search && e.key === "Enter") {
            e.preventDefault();
            focusResult();
        }
        else if (e.key === "Escape" && (search.value || reviewing)) {
            e.preventDefault();
            navigate(selected);
            search.focus();
        }
    });
    // Reveal an invalid control before the browser tries to focus it on submit.
    dialog.addEventListener("invalid", e => {
        const first = dialog.querySelector("input:invalid,select:invalid");
        if (first !== e.target)
            return;
        const category = categories.find(({ page }) => page.contains(first));
        if (category)
            navigate(category);
    }, true);
})(Preferences || (Preferences = {}));
