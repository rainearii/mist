"use strict";
// Script windows and map views in desktop windows of their own.
//
// The separate window is an empty about:blank page that this page opens. This
// page moves the element into it and goes on drawing it, so there is still one
// session, one set of handlers and one place that knows the console's token.
// Elements keep the handlers and classes of this page after the move, but
// events and focus belong to the window they are in: use ownerDocument and
// nodeType there, not document and instanceof.
var OwnWindow;
(function (OwnWindow) {
    OwnWindow.most = 8;
    const reopenAfter = 10000;
    const out = new Map();
    // Brought back, but still in the last snapshot.
    const held = new Set();
    const parked = new Set();
    const nextTry = new Map();
    let blocked = false, leaving = false;
    let retry;
    let waiting = [];
    const hooks = [];
    const changes = [];
    // The desktop app opens these windows itself and tells where they are.
    const shell = () => !!window.mistWindow?.windows;
    OwnWindow.isOut = (key) => out.has(key);
    // Its style sheets are loaded, so its size can be measured.
    OwnWindow.settled = (key) => !!out.get(key)?.ready;
    OwnWindow.outKeys = () => [...out.keys()];
    OwnWindow.reopenable = () => waiting.length;
    OwnWindow.onChange = (run) => { changes.push(run); };
    const changed = () => { for (const run of changes)
        run(); };
    function documents() {
        return [document, ...[...out.values()].flatMap(({ doc }) => doc ? [doc] : [])];
    }
    OwnWindow.documents = documents;
    function queryAll(selector) {
        return documents().flatMap(doc => [...doc.querySelectorAll(selector)]);
    }
    OwnWindow.queryAll = queryAll;
    OwnWindow.element = (target) => target?.nodeType === 1 ? target : null;
    OwnWindow.home = (node) => (node.ownerDocument?.defaultView ?? window);
    OwnWindow.focused = () => documents().some(doc => !doc.hidden && doc.hasFocus());
    // Listen here and in every separate window, also those opened later.
    function onDocument(type, run, capture = false) {
        document.addEventListener(type, run, capture);
        hooks.push((_, doc) => doc.addEventListener(type, run, capture));
    }
    OwnWindow.onDocument = onDocument;
    function onWindow(type, run) {
        window.addEventListener(type, run);
        hooks.push(view => view.addEventListener(type, run));
    }
    OwnWindow.onWindow = onWindow;
    // Browsers slow the timers of a hidden page. A separate window may still be
    // in view then, so the first timer to fire counts.
    // Call the result to run it at once instead.
    function later(run, ms) {
        let armed = [];
        const fire = () => {
            for (const [view, id] of armed)
                view.clearTimeout(id);
            if (armed.length)
                run();
            armed = [];
        };
        armed = [window, ...[...out.values()].filter(({ view }) => !view.closed).map(({ view }) => view)]
            .map(view => [view, view.setTimeout(fire, ms)]);
        return fire;
    }
    OwnWindow.later = later;
    function toMain() {
        window.focus();
        const from = [...out.values()].find(({ doc }) => doc?.hasFocus());
        if (shell() && from)
            ask(from.view, "main");
    }
    OwnWindow.toMain = toMain;
    // The app refuses this navigation and does what it asks for.
    function ask(view, what) {
        try {
            view.location.replace("about:blank?mist-" + what);
        }
        catch { /* Already gone. */ }
    }
    function shut(view) {
        if (shell())
            ask(view, "close");
        else
            view.close();
    }
    function addFont(face, docs = documents()) {
        for (const doc of docs) {
            try {
                doc.fonts.add(face);
            }
            catch { /* One of a style sheet, which is copied itself. */ }
        }
    }
    OwnWindow.addFont = addFont;
    function removeFont(face) {
        for (const doc of documents())
            doc.fonts.delete(face);
    }
    OwnWindow.removeFont = removeFont;
    function copyLook(from, to, own = "") {
        for (const { name } of [...to.attributes])
            if (!from.hasAttribute(name))
                to.removeAttribute(name);
        for (const { name, value } of from.attributes)
            if (!["style", "class", "data-pane"].includes(name))
                to.setAttribute(name, value);
        to.className = (from.className + " " + own).trim();
        to.style.cssText = from.style.cssText; // The page's policy forbids a style attribute.
    }
    function look(doc) {
        copyLook(document.documentElement, doc.documentElement);
        copyLook(document.body, doc.body, "own-window");
        copyColors(doc);
    }
    // The chat panel's colors are set on the element around the script windows.
    function copyColors(doc) {
        const from = document.getElementById("panels")?.style, to = doc.getElementById("panels")?.style;
        if (!from || !to)
            return;
        for (const name of [...from])
            if (name.startsWith("--console-"))
                to.setProperty(name, from.getPropertyValue(name));
        for (const name of [...to])
            if (!from.getPropertyValue(name))
                to.removeProperty(name);
    }
    const looks = new MutationObserver(() => { for (const { doc } of out.values())
        if (doc)
            look(doc); });
    for (const node of [document.documentElement, document.body])
        looks.observe(node, { attributes: true });
    function mark(o, node) {
        o.marks.set(node, { top: node.scrollTop, left: node.scrollLeft,
            end: node.matches(".miniconsole") && node.scrollTop + node.clientHeight >= node.scrollHeight - 2 });
    }
    function markAll(o) {
        for (const node of [o.guest.node, ...o.guest.node.querySelectorAll("*")])
            if (node.scrollTop || node.scrollLeft || node.matches(".miniconsole"))
                mark(o, node);
    }
    function restore(o, ends = false) {
        for (const node of [o.guest.node, ...o.guest.node.querySelectorAll("*")]) {
            const old = o.marks.get(node);
            if (!old || (ends && !old.end))
                continue;
            node.scrollLeft = old.left;
            node.scrollTop = old.end ? node.scrollHeight : old.top;
        }
    }
    // The first document of a new window may be replaced once by the browser, so
    // this runs again when it finds another one.
    function dress(o) {
        const { view, guest } = o, doc = view.document;
        if (o.doc === doc || !doc.body)
            return;
        o.doc = doc;
        o.ready = false;
        look(doc);
        doc.title = guest.title;
        const sheets = [...document.querySelectorAll("link[rel=stylesheet]")].map(({ href }) => {
            const link = doc.createElement("link");
            link.rel = "stylesheet";
            link.href = href;
            const loaded = new Promise(done => { link.onload = link.onerror = done; });
            doc.head.append(link);
            return loaded;
        });
        for (const face of document.fonts)
            addFont(face, [doc]);
        // The same id as here, so that the same style rules apply.
        const host = doc.createElement("div");
        host.id = guest.key.startsWith("w:") ? "panels" : "extra-maps";
        doc.body.replaceChildren(host);
        host.append(guest.node);
        copyColors(doc);
        for (const hook of hooks)
            hook(view, doc);
        doc.addEventListener("scroll", event => {
            const node = OwnWindow.element(event.target);
            if (o.ready && node)
                mark(o, node);
        }, true);
        view.addEventListener("resize", () => {
            if (!o.ready)
                return;
            restore(o, true);
            guest.resized();
            moved(o);
        });
        view.addEventListener("pagehide", () => {
            if (o.ready && out.get(guest.key) === o)
                markAll(o);
            setTimeout(watch);
        });
        void Promise.race([Promise.all(sheets), new Promise(done => view.setTimeout(done, 3000))]).then(() => {
            if (o.doc !== doc || out.get(guest.key) !== o)
                return;
            restore(o);
            o.ready = true;
            guest.resized();
        });
    }
    // Without the app, the window itself knows roughly where it is.
    function moved(o, place) {
        if (!shell())
            place = [o.view.screenX, o.view.screenY, o.view.innerWidth, o.view.innerHeight];
        if (!place || !place[2] || !place[3])
            return;
        o.place = place.map(Math.round);
        if (o.sent === o.place.join())
            return;
        clearTimeout(o.timer);
        o.timer = window.setTimeout(() => {
            if (out.get(o.guest.key) !== o || o.sent === o.place.join())
                return;
            o.sent = o.place.join();
            o.guest.placed(o.place);
        }, 400);
    }
    let watching;
    function watch() {
        for (const o of [...out.values()]) {
            if (out.get(o.guest.key) !== o)
                continue; // Ended by an earlier turn of this loop.
            let gone = o.view.closed;
            try {
                if (!gone) {
                    dress(o);
                    moved(o);
                }
            }
            catch {
                gone = true;
            } // It shows another site.
            if (gone && !leaving)
                end(o, 1000);
        }
        if (out.size)
            watching ??= window.setInterval(watch, 500);
        else {
            clearInterval(watching);
            watching = undefined;
        }
    }
    // Closing the whole program closes the separate windows first. Wait a moment
    // before forgetting one, so that they are still remembered next time.
    function end(o, forgetAfter) {
        const { guest } = o;
        if (o.ready && !o.view.closed)
            markAll(o);
        out.delete(guest.key);
        clearTimeout(o.timer);
        guest.back();
        restore(o);
        shut(o.view);
        if (forgetAfter !== undefined) {
            held.add(guest.key);
            setTimeout(() => { if (!leaving && !out.has(guest.key))
                guest.forget(); }, forgetAfter);
        }
        watch();
        changed();
    }
    // Only a click or key of the player leads here, or a place remembered from one.
    function open(guest, place, byPlayer = true) {
        if (out.has(guest.key))
            return false;
        if (out.size >= OwnWindow.most) {
            if (byPlayer)
                notice(MenuLanguage.text("Up to 8 separate windows can be open at a time."));
            return false;
        }
        const used = new Set([...out.values()].map(({ n }) => n));
        let n = 1;
        while (used.has(n))
            n++;
        const box = guest.node.getBoundingClientRect();
        const [w, h] = place ? place.slice(2) : [Math.max(200, Math.round(box.width)), Math.max(120, Math.round(box.height))];
        const at = place?.slice(0, 2);
        const view = (shell()
            ? window.open("about:blank#mist-window=" + [n, Number(byPlayer), w, h, ...at ?? []].join(), "_blank")
            : window.open("about:blank", "_blank", "popup,width=" + w + ",height=" + h + (at ? ",left=" + at[0] + ",top=" + at[1] : "")));
        if (!view) {
            if (byPlayer)
                notice(MenuLanguage.text("The browser blocked the new window. Allow pop-ups for this page, then try again."));
            else
                blocked = true;
            return false;
        }
        const o = { guest, n, view, ready: false, sent: "", marks: new WeakMap(),
            place: place ?? [view.screenX || 0, view.screenY || 0, w, h] };
        markAll(o);
        out.set(guest.key, o);
        held.delete(guest.key);
        parked.delete(guest.key);
        // First of all, so that the size it had in the page is kept.
        o.sent = o.place.join();
        guest.placed(o.place);
        dress(o);
        watch();
        changed();
        return true;
    }
    OwnWindow.open = open;
    function bringBack(key) {
        const o = out.get(key);
        if (o)
            end(o, 0);
    }
    OwnWindow.bringBack = bringBack;
    // The script closed or replaced it. It stays remembered.
    function drop(key) {
        const o = out.get(key);
        if (!o)
            return;
        out.delete(key);
        clearTimeout(o.timer);
        shut(o.view);
        watch();
        changed();
    }
    OwnWindow.drop = drop;
    function show(key) {
        const o = out.get(key);
        o?.view.focus();
        if (o && shell())
            ask(o.view, "show");
        return !!o;
    }
    OwnWindow.show = show;
    function retitle(key, title) {
        const o = out.get(key);
        if (!o || o.guest.title === title)
            return;
        o.guest.title = title;
        if (o.doc)
            o.doc.title = title;
    }
    OwnWindow.retitle = retitle;
    // The app may reopen remembered windows. A browser wants a click for each.
    // A script that keeps hiding and showing one gets it back only now and then:
    // `again` calls this with the state of that time.
    function recall(known, shown, again) {
        for (const key of held)
            if (!known.has(key))
                held.delete(key);
        const before = waiting.length;
        waiting = [];
        for (const item of shown) {
            if (out.has(item.key) || held.has(item.key))
                continue;
            const now = performance.now(), next = nextTry.get(item.key) ?? 0;
            if (shell() && now < next)
                retry ??= window.setTimeout(() => {
                    retry = undefined;
                    again();
                }, next - now + 50);
            if (shell() && !blocked && out.size < OwnWindow.most && now >= next) {
                nextTry.set(item.key, now + reopenAfter);
                const guest = item.guest();
                if (guest && open(guest, item.place, false))
                    continue;
            }
            if (!parked.has(item.key)) {
                parked.add(item.key);
                item.park();
            }
            waiting.push(item);
        }
        if (waiting.length === before)
            return;
        if (!before && !shell())
            notice(MenuLanguage.text("Some windows were separate last time. The Window menu can reopen them."));
        changed();
    }
    OwnWindow.recall = recall;
    function reopen() {
        for (const item of [...waiting]) {
            const guest = item.guest();
            if (guest && !out.has(item.key) && !open(guest, item.place))
                return;
        }
    }
    OwnWindow.reopen = reopen;
    window.addEventListener("mist-own-window", event => {
        const [n, ...place] = event.detail;
        const o = [...out.values()].find(o => o.n === n);
        if (!o)
            return;
        if (place.length)
            moved(o, place);
        else
            end(o, 1000); // The player closed it.
    });
    window.addEventListener("pagehide", () => {
        leaving = true;
        for (const { view } of out.values())
            shut(view);
    });
    // Shown again from the browser's cache, after its windows were closed.
    window.addEventListener("pageshow", event => {
        if (!event.persisted)
            return; // The first load may come after a window opened.
        leaving = false;
        for (const o of [...out.values()])
            end(o);
    });
})(OwnWindow || (OwnWindow = {}));
