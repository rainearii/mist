"use strict";
// The game's offer of a map of its world. Like the package offer, the panel is
// not modal, and nothing is downloaded before the player says so here.
var MapOffer;
(function (MapOffer) {
    const panel = document.createElement("section");
    panel.id = "map-offer";
    panel.className = "game-offer";
    panel.popover = "manual";
    panel.setAttribute("role", "dialog");
    panel.setAttribute("aria-labelledby", "map-offer-title");
    const heading = document.createElement("h2");
    heading.id = "map-offer-title";
    const facts = document.createElement("div");
    const choices = document.createElement("div");
    choices.id = "map-offer-choices";
    choices.className = "game-offer-choices";
    panel.append(heading, facts, choices);
    // Directly after the command line, so Tab from there reaches it.
    document.getElementById("entry").after(panel);
    const menu = document.getElementById("map-download");
    menu.onclick = event => {
        if (!event.isTrusted)
            return;
        // The player asked, so the question takes the focus.
        wanted = true;
        void post({ type: "mapdownload" }).catch(() => {
            wanted = false;
            notice(MenuLanguage.text("Your choice did not reach M*st. Please choose again."));
        });
    };
    // A key or click already on its way when the panel appears must not answer it.
    const SETTLE = 1000;
    let shown = 0, answered = 0, ready = 0, wanted = false, latest;
    function paragraph(text, name = "") {
        const node = document.createElement("p");
        node.textContent = text;
        node.className = name;
        facts.append(node);
    }
    function draw(offer) {
        const text = MenuLanguage.text;
        panel.lang = MenuLanguage.code();
        heading.textContent = text("The game offers a map of its world");
        facts.replaceChildren();
        paragraph(text("It comes from {name}").replace("{name}", () => offer.site), "site");
        if (offer.rooms)
            paragraph(text("It would replace your own map (rooms: {count}). M*st saves a copy of yours first.")
                .replace("{count}", String(offer.rooms)), "warning");
        if (!offer.secure)
            paragraph(text("This download is not protected. Someone else on the network could change the file before it reaches you."), "warning");
        if (offer.direct)
            paragraph(text("The download does not go through your proxy, so the website sees your own address."), "warning");
        choices.replaceChildren();
        const labels = [
            ["later", "Not this time", "Nothing is downloaded. The game may ask again next time you start M*st."],
            ["never", "Never ask for this game", "Nothing is downloaded. You can still download the map from the map panel."],
            offer.rooms ? ["download", "Back up my map and replace it", "Downloads the game's map. Your own map stays if the download fails."]
                : ["download", "Download the map", "Downloads it now and shows it in the map panel."],
        ];
        for (const [answer, label, help] of labels) {
            if (answer === "never" && !offer.remember)
                continue;
            const row = document.createElement("button"), name = document.createElement("b"), note = document.createElement("span");
            row.type = "button";
            row.dataset.answer = answer;
            row.setAttribute("aria-disabled", "true");
            name.textContent = text(label);
            note.textContent = text(help);
            row.append(name, note);
            row.onclick = event => {
                if (!event.isTrusted || performance.now() < ready)
                    return;
                send(offer.id, answer);
            };
            choices.append(row);
        }
    }
    function send(id, answer) {
        const inside = panel.contains(document.activeElement);
        answered = id;
        hide();
        if (inside)
            field.focus();
        void post({ type: "mapoffer", id, answer }).catch(() => {
            // Still undecided: show the question again rather than guess.
            if (answered === id)
                answered = 0;
            notice(MenuLanguage.text("Your choice did not reach M*st. Please choose again."));
            show();
        });
    }
    function hide() {
        if (panel.matches(":popover-open"))
            panel.hidePopover();
        shown = 0;
    }
    function show() {
        const offer = latest;
        if (!offer || offer.id === answered)
            return hide();
        if (offer.id === shown)
            return;
        // Behind an open window nobody could read or answer it.
        if (document.querySelector("dialog:modal"))
            return hide();
        const free = wanted || !document.activeElement || document.activeElement === document.body;
        wanted = false;
        draw(offer);
        shown = offer.id;
        ready = performance.now() + SETTLE;
        if (!panel.matches(":popover-open"))
            panel.showPopover();
        panel.scrollTop = 0;
        if (free)
            choices.querySelector("button").focus();
        const id = offer.id;
        setTimeout(() => {
            if (shown !== id || performance.now() < ready)
                return;
            for (const row of choices.children)
                row.removeAttribute("aria-disabled");
        }, SETTLE + 20);
    }
    document.addEventListener("close", show, true);
    function update(offer, site) {
        latest = offer;
        menu.hidden = !site;
        menu.title = site ?? "";
        show();
    }
    MapOffer.update = update;
})(MapOffer || (MapOffer = {}));
