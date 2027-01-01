"use strict";
// Connected package review. Only a confirmed candidate can reach install.
// Package metadata is untrusted text, including descriptions and diagnostics.
var PackageManager;
(function (PackageManager) {
    // Not a package: the switch for every game reached through a proxy.
    const viaProxy = { game: "", name: "Games through a proxy", choice: "ask" };
    const get = (key) => document.getElementById("pm-" + key);
    const button = (key) => get(key);
    const open = document.getElementById("package-manager-open");
    const dialog = document.getElementById("package-manager");
    const search = get("search");
    const file = get("file");
    const trust = get("trust");
    const tabs = ["explore", "installed", "updates", "choices"];
    let tab = "installed", generation, request = 0, busy = false;
    let view, selected, catalogue = [], listed = "";
    let reviewing = false, removing = false, untested = false;
    let remembered = [], choice;
    let reopen = window.mistBoot?.packages === true;
    const key = (item) => item.name.trim().toLowerCase();
    // A package that is switched off: the profile keeps its file but does not load it.
    const disabled = (item) => view.available.some(other => key(other) === key(item) && other.sha256 === item.sha256);
    const installed = (item) => view.packages.find(other => key(other) === key(item));
    // Only a version that was tested with M*st comes with a checksum.
    const unknown = (item) => !!item.file && !item.sha256;
    // Guess only exact filename stems and unambiguous numeric version pairs.
    function newer(candidate) {
        const before = installed(candidate);
        if (!before || candidate.sha256 === before.sha256)
            return false;
        const versions = [candidate.version, before.version];
        if (!versions.every(v => v && /^v?\d+(\.\d+)*$/i.test(v)))
            return false;
        const [a, b] = versions.map(v => v.replace(/^v/i, "").split(".").map(Number));
        if (![...a, ...b].every(Number.isSafeInteger))
            return false;
        for (let i = 0; i < Math.max(a.length, b.length); i++) {
            if ((a[i] || 0) !== (b[i] || 0))
                return (a[i] || 0) > (b[i] || 0);
        }
        return false;
    }
    function updates() {
        return catalogue.filter(item => newer(item) &&
            catalogue.filter(other => key(other) === key(item)).length === 1 &&
            view.packages.filter(other => key(other) === key(item)).length === 1);
    }
    // A name in right-to-left letters must not reorder the words around it.
    function isolate(name) {
        const node = document.createElement("bdi");
        node.textContent = name;
        return node;
    }
    const title = (item) => item.label ?? item.name;
    function say(text, error = false) {
        get("message").textContent = text;
        get("message").classList.toggle("error", error);
    }
    function actions() {
        button("make").disabled = reviewing || removing;
        const off = tab === "installed" && !!selected && !selected.file && disabled(selected);
        button("preview").hidden = tab === "choices" || tab === "installed" && (!off || reviewing);
        button("preview").disabled = !selected || reviewing || removing;
        button("preview").textContent = off ? "Enable" : "Review";
        button("install").hidden = !reviewing;
        button("install").disabled = !reviewing || !selected || !trust.checked;
        button("install").textContent = selected && disabled(selected) ? "Enable" : "Install";
        button("remove").disabled = !selected || removing || reviewing || tab !== "installed" || off;
    }
    function description(item) {
        if (view.available.includes(item))
            return "Disabled";
        return item.description?.trim().split("\n")[0] || [unknown(item) && "Not tested with M*st", item.title || (item.file ? "Community catalogue" : item.author),
            !item.title && item.version && "Version " + item.version]
            .filter(Boolean).join(" · ") || "Profile package";
    }
    function detail() {
        actions();
        const item = selected;
        const info = get("info");
        info.replaceChildren();
        info.scrollTop = 0;
        function line(tag, text) {
            const child = document.createElement(tag);
            child.textContent = text;
            info.append(child);
        }
        get("name").textContent = item ? title(item) : (search.value ? "No matches" : "Package Manager");
        get("name").title = item ? title(item) : "";
        get("author").textContent = item?.author || (item?.file ? "Community catalogue" : "");
        get("version").textContent = item?.version ? "Version " + item.version : "";
        get("subtitle").textContent = reviewing ? "Ready for review" : item ? description(item) : "";
        get("review").hidden = !reviewing && !removing;
        trust.closest("label").hidden = !reviewing;
        button("confirm").hidden = !removing;
        if (!item) {
            line("h4", search.value ? "Try a different search" : tab === "installed" ? "No packages installed" :
                tab === "updates" ? "No matching updates" : "No packages available");
            line("p", tab === "updates" ? "Updates compares matching names and numeric versions against the list that Explore last loaded. Other packages may have updates elsewhere." :
                "Choose Explore to browse community packages or Install from file to review a local .mpackage, .zip or .xml file.");
            return;
        }
        const prior = installed(item);
        if (reviewing || removing) {
            const old = removing ? null : item.replaces;
            const action = removing ? "Disable " : old ? "Replace the " + (prior ? "installed" : "disabled") + " copy of " : disabled(item) ? "Enable " : "Install ";
            const renamed = old && old !== title(item) ? [" with ", isolate(title(item))] : [];
            get("warning").replaceChildren(action, isolate(old ?? title(item)), ...renamed, (current?.safeStart ? "? This reloads your profile. Nothing in it runs until you open the game without safe start." :
                "? This reloads your profile and runs its startup scripts. The game stays connected.") +
                (untested ? " This version was not tested with M*st, and there was no checksum to compare it with." : "") +
                (removing ? " Its file stays in this profile, so you can enable it again here." : ""));
        }
        line("h4", title(item));
        if (item.description)
            line("p", item.description);
        if (view.available.includes(item))
            line("p", "This package is disabled. Its file is kept but its scripts do not run. Choose Enable to review it and turn it on again.");
        if (item.file) {
            line("p", item.file);
            if (prior)
                line("p", "Installed version " + (prior.version || "unknown"));
            line("p", unknown(item) ? "Not tested with M*st. This package is new or has changed since M*st's own list was made, so there is no checksum to compare the download with. Choose Review to download it and see what it contains before you install it." :
                "Choose Review to download this community package and verify its checksum against the list that comes with M*st. A matching checksum does not guarantee safe code.");
        }
        else {
            const counts = ["scripts", "triggers", "aliases", "timers", "keys", "buttons", "files"]
                .filter(k => item[k] != null).map(k => item[k] + " " + k);
            if (counts.length)
                line("p", counts.join(" · "));
            if (item.skipped?.length)
                line("p", "Skipped\n" + item.skipped.join("\n"));
        }
        if (item.sha256)
            line("code", "SHA-256 " + item.sha256);
    }
    function choiceDetail() {
        actions();
        const info = get("info"), item = choice;
        info.replaceChildren();
        get("name").textContent = item?.name ?? "Game choices";
        get("name").title = item?.name ?? "";
        get("author").textContent = get("version").textContent = "";
        get("subtitle").textContent = item ? "Offered by " + item.game : "";
        get("review").hidden = true;
        const line = (text) => {
            const child = document.createElement("p");
            child.textContent = text;
            info.append(child);
        };
        if (!item) {
            line("Games can offer you packages. When you answer “always” or “never”, your choice is listed here and you can change it.");
            return;
        }
        if (item === viaProxy)
            get("subtitle").textContent = "Every game that uses a proxy";
        const label = document.createElement("label"), select = document.createElement("select");
        label.className = "pm-choice";
        label.append(item === viaProxy ? "When you use a proxy and a game offers a package" : "When " + item.game + " offers this package", select);
        const answers = item === viaProxy ? [["ask", "Do the same as without a proxy"], ["never", "Ignore it"]]
            : [["ask", "Ask me"], ["always", "Always install it"], ["never", "Never install it"]];
        for (const [value, text] of answers) {
            // Trust starts in the question itself, where the site is shown.
            if (value === "always" && !item.site)
                continue;
            select.add(new Option(text, value, false, value === item.choice));
        }
        select.onchange = () => void choices(item, select.value);
        info.append(label);
        if (item.site)
            line("“Always” covers only downloads from " + item.site + " while your connection to the game is encrypted. Anything else asks you first.");
        if (item === viaProxy)
            return line("Package downloads do not go through the proxy, so the website sees your own address. “Ignore it” also stops packages you chose to always install.");
        line("This does not remove a package you already have. Use Installed for that.");
    }
    function renderChoices() {
        const list = get("results"), match = search.value.trim().toLowerCase();
        list.replaceChildren();
        const visible = remembered.filter(item => (item.name + " " + item.game).toLowerCase().includes(match));
        if (!visible.includes(choice))
            choice = visible[0];
        for (const item of visible) {
            const row = document.createElement("button");
            const name = document.createElement("b"), summary = document.createElement("span");
            name.textContent = item.name;
            summary.textContent = item === viaProxy ? (item.choice === "never" ? "Offers are ignored" : "Offers are allowed") : (item.choice === "always" ? "Always from " : "Never from ") + item.game;
            row.append(name, summary);
            row.setAttribute("aria-pressed", String(choice === item));
            row.onclick = () => { choice = item; renderChoices(); };
            list.append(row);
        }
        if (!visible.length) {
            const empty = document.createElement("p");
            empty.textContent = "No results";
            list.append(empty);
        }
        choiceDetail();
    }
    async function choices(item, value) {
        if (busy || !dialog.open || !current || open.disabled)
            return;
        const id = ++request;
        busy = true;
        get("content").inert = true;
        try {
            const response = await fetch("/packages", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify(item === viaProxy ? { action: "offerproxy", generation, allow: value === "ask" }
                    : item ? { action: "choose", generation, game: item.game, name: item.name, choice: value } : { action: "choices", generation }),
                signal: AbortSignal.timeout(30000) });
            if (!response.ok)
                throw Error(await response.text());
            const next = await response.json();
            if (id !== request)
                return;
            viaProxy.choice = next.proxy ? "ask" : "never";
            remembered = [...next.choices, viaProxy];
            choice = item && remembered.find(other => other.game === item.game && other.name === item.name);
            say(item ? "Choice saved." : "");
        }
        catch (error) {
            if (id === request)
                say(error instanceof Error && error.message || "Your choices are unavailable.", true);
        }
        finally {
            if (id === request) {
                busy = false;
                get("content").inert = open.disabled;
                if (tab === "choices")
                    renderChoices();
            }
        }
    }
    function render(preferred) {
        const available = updates();
        button("updates").textContent = "Updates" + (available.length ? " (" + available.length + ")" : "");
        for (const t of tabs)
            button(t).setAttribute("aria-pressed", String(tab === t));
        if (tab === "choices")
            return renderChoices();
        const list = get("results");
        list.replaceChildren();
        const items = tab === "installed" ? [...view.packages, ...view.available] : tab === "updates" ? available : catalogue;
        const match = search.value.trim().toLowerCase();
        const visible = items.filter(item => [item.name, item.author, item.title, item.description, item.version]
            .some(text => text?.toLowerCase().includes(match)));
        selected = reviewing ? view.candidate : preferred && visible.includes(preferred) ? preferred : visible[0];
        for (const item of visible) {
            const row = document.createElement("button");
            const name = document.createElement("b"), summary = document.createElement("span");
            name.textContent = title(item);
            summary.textContent = description(item);
            row.append(name, summary);
            row.title = title(item);
            row.setAttribute("aria-pressed", String(selected === item));
            row.onclick = () => {
                resetReview();
                selected = item;
                list.querySelector('[aria-pressed="true"]')?.setAttribute("aria-pressed", "false");
                row.setAttribute("aria-pressed", "true");
                detail();
            };
            list.append(row);
        }
        if (!visible.length) {
            const empty = document.createElement("p");
            empty.textContent = match ? "No results" : tab === "updates" ? "No updates found" : "No packages";
            list.append(empty);
        }
        detail();
    }
    function discard(revision, profile) {
        void fetch("/packages", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
            body: JSON.stringify({ action: "discard", generation: profile, revision }) }).catch(() => { });
    }
    function resetReview(release = true) {
        if (reviewing && release)
            discard(view.revision, generation);
        reviewing = removing = untested = trust.checked = false;
        say("");
    }
    function switchTab(next) {
        resetReview();
        tab = next;
        search.value = "";
        render();
        if (tab === "choices")
            void choices();
        // Only this asks Mudlet's list, and M*st does that once a day at most.
        if (tab === "explore")
            void loadCatalogue(true);
    }
    button("make").onclick = () => {
        if (!current || open.disabled || busy)
            return;
        dialog.close();
        void PackageMaker.start(current.profileGeneration);
    };
    for (const t of tabs)
        button(t).onclick = () => switchTab(t);
    search.oninput = () => { resetReview(); render(); };
    button("cancel").onclick = () => { resetReview(); render(selected); };
    trust.onchange = actions;
    button("remove").onclick = () => {
        removing = true;
        detail();
        button("cancel").focus();
    };
    button("browse").onclick = () => file.click();
    file.onchange = () => {
        const archive = file.files?.[0];
        file.value = "";
        if (!archive)
            return;
        // The browser version holds less. Its page.js says how much.
        const most = Number(document.documentElement.dataset.packageMebibytes) || 2048;
        const limit = /\.(mpackage|zip)$/i.test(archive.name) ? most : 48;
        if (archive.size > limit * 1024 * 1024) {
            resetReview();
            render();
            return say(`Choose a file of at most ${limit} MiB.`, true);
        }
        void run("review", archive);
    };
    button("install").onclick = () => {
        if (reviewing && trust.checked && selected)
            void run("install");
    };
    button("preview").onclick = () => {
        if (selected && !button("preview").disabled)
            void run(selected.file ? "catalogue" : "restore");
    };
    button("confirm").onclick = () => { if (removing)
        void run("remove"); };
    function clear() {
        resetReview();
        remembered = [];
        view = { packages: [], available: [], revision: "" };
        search.value = "";
        tab = "installed";
        render();
    }
    async function run(action, upload) {
        if (busy || !dialog.open || !current || open.disabled)
            return;
        if (current.profileGeneration !== generation)
            return say("Profile changed. Reopen Package Manager.", true);
        const id = ++request;
        busy = true;
        get("content").inert = true;
        const unverified = !!selected && unknown(selected);
        const changing = action === "install" || action === "remove";
        button("close").disabled = changing;
        say(action === "list" ? "Loading packages…" : action === "catalogue" ? "Downloading for review…" :
            changing ? "Reloading profile…" : "Reading package…");
        try {
            const params = { action, generation };
            const details = action === "catalogue" ? { file: selected.file } : action === "install" ?
                { revision: view.revision, sha256: selected.sha256 } : action === "remove" || action === "restore" ?
                { revision: view.revision, name: selected.name } : {};
            const response = await fetch(upload ?
                "/package-review?" + new URLSearchParams({ generation: String(generation), filename: upload.name }) : "/packages", {
                method: "POST", headers: { ...auth, "Content-Type": upload ? "application/octet-stream" : "application/json" },
                body: upload ?? JSON.stringify({ ...params, ...details }), signal: AbortSignal.timeout(action === "list" || action === "catalogue" ? 120000 : 660000)
            });
            if (!response.ok)
                throw Error(await response.text() || "Package operation unavailable.");
            const next = await response.json();
            if (id !== request) {
                if (next.candidate)
                    discard(next.revision, params.generation);
                return;
            }
            // A successful operation has already consumed or replaced the candidate.
            resetReview(false);
            view = next;
            if (action === "list" || changing) {
                const name = selected?.name;
                tab = "installed";
                search.value = "";
                render([...view.packages, ...view.available].find(p => p.name === name));
            }
            else {
                if (!next.candidate)
                    throw Error("Review did not return a package.");
                reviewing = true;
                untested = action === "catalogue" && unverified;
                render();
            }
            say(next.message || (changing ? "Profile reloaded." : ""));
        }
        catch (error) {
            if (id !== request)
                return;
            resetReview();
            render();
            say(error instanceof Error ? error.message : "Request unconfirmed. Reopen Package Manager.", true);
        }
        finally {
            if (id === request) {
                get("content").inert = open.disabled;
                button("close").disabled = busy = false;
                if (reviewing)
                    trust.focus();
                else
                    search.focus();
            }
        }
    }
    async function loadCatalogue(check = false) {
        try {
            const response = await fetch("/package-catalogue" + (check ? "?check=true" : ""), { headers: auth, signal: AbortSignal.timeout(30000) });
            if (!response.ok)
                throw Error();
            const text = await response.text();
            if (text === listed)
                return;
            const entries = JSON.parse(text);
            listed = text;
            catalogue = entries.map(item => ({ ...item, sha256: item.sha256 ?? "", name: item.file.replace(/\.(mpackage|zip|xml)$/i, "") }));
            // The player may be reading or reviewing a package from the list before.
            if (!dialog.open || reviewing || removing)
                return;
            const list = get("results"), top = list.scrollTop, inside = list.contains(document.activeElement);
            render(selected?.file ? catalogue.find(item => item.file === selected.file) : selected);
            list.scrollTop = top;
            if (inside)
                list.querySelector('[aria-pressed="true"]')?.focus();
        }
        catch {
            if (dialog.open && !catalogue.length)
                say("Community catalogue unavailable. Local files are still supported.", true);
        }
    }
    function reset() {
        request++;
        busy = false;
        get("content").inert = button("close").disabled = false;
        clear();
    }
    open.onclick = () => {
        if (!current || open.disabled || dialog.open)
            return;
        generation = current.profileGeneration;
        get("profile").textContent = "· " + current.profile;
        // The event of the last close may still be queued.
        reset();
        dialog.showModal();
        void run("list");
        void loadCatalogue();
    };
    button("close").onclick = () => dialog.close();
    dialog.oncancel = e => { if (button("close").disabled)
        e.preventDefault(); };
    dialog.onclose = () => {
        if (dialog.open)
            return;
        reset();
        field.focus();
    };
    function update(enabled, transient = false) {
        open.disabled = !enabled;
        PackageMaker.update(enabled, transient);
        // A large archive check can pause the game loop past the poll timeout.
        // Keep the review visible but inert until a fresh status arrives.
        if (dialog.open) {
            if (!enabled && !transient)
                dialog.close();
            else
                get("content").inert = busy || !enabled;
        }
        if (reopen && enabled) {
            reopen = false;
            open.click();
        }
    }
    PackageManager.update = update;
})(PackageManager || (PackageManager = {}));
