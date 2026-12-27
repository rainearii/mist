"use strict";
// The game's offer to install a package. The name and description are the
// game's own words, so they are only ever shown as plain text. The panel is not
// modal: play goes on, and typing stays in the command line.
var PackageOffer;
(function (PackageOffer) {
    const panel = document.createElement("section");
    panel.id = "package-offer";
    panel.className = "game-offer";
    panel.popover = "manual";
    panel.setAttribute("role", "dialog");
    panel.setAttribute("aria-labelledby", "package-offer-title");
    const heading = document.createElement("h2");
    heading.id = "package-offer-title";
    const facts = document.createElement("div");
    facts.id = "package-offer-facts";
    const choices = document.createElement("div");
    choices.id = "package-offer-choices";
    choices.className = "game-offer-choices";
    const later = document.createElement("p");
    panel.append(heading, facts, choices, later);
    // Directly after the command line, so Tab from there reaches it.
    document.getElementById("entry").after(panel);
    const labels = [
        ["later", "Not this time", "Nothing is installed. The game may ask again next time you start M*st."],
        ["never", "Never install this one", "Nothing is installed. This game cannot ask about this package again."],
        ["once", "Install this time", "Installs it now. You will be asked again when a new version comes out."],
        ["always", "Always install from this game", "Installs it now, and later versions from the same place without asking. If your connection to the game is not encrypted, M*st still asks."],
        ["noproxy", "Ignore all offers while I use a proxy", "Nothing is installed. No game can offer or update packages while you reach it through a proxy."],
    ];
    // A key or click already on its way when the panel appears must not answer it.
    const SETTLE = 1000;
    let shown = 0, answered = 0, ready = 0, latest;
    function paragraph(text, name = "") {
        const node = document.createElement("p");
        node.append(...typeof text === "string" ? [text] : text);
        node.className = name;
        facts.append(node);
        return node;
    }
    // A name in right-to-left letters must not reorder the words around it.
    function fill(text, value) {
        const [before, after] = MenuLanguage.text(text).split("{name}"), name = document.createElement("bdi");
        name.textContent = value;
        return [new Text(before), name, new Text(after)];
    }
    function draw(offer) {
        const text = MenuLanguage.text;
        panel.lang = MenuLanguage.code();
        heading.replaceChildren(...fill("The game wants to install “{name}”", offer.name));
        facts.replaceChildren();
        if (offer.version)
            paragraph(fill("Version {name}", offer.version));
        paragraph(fill("It comes from {name}", offer.site), "site");
        if (offer.description) {
            paragraph(text("The game describes it like this:"));
            const quote = document.createElement("blockquote");
            quote.textContent = offer.description;
            quote.lang = "";
            facts.append(quote);
        }
        if (offer.actual)
            paragraph(fill("The downloaded file is really named “{name}”.", offer.actual), "warning");
        if (offer.replaces)
            paragraph(fill("This would replace “{name}”, a package you already have from somewhere else.", offer.replaces), "warning");
        if (!offer.secure)
            paragraph(text("This download is not protected. Someone else on the network could change the file before it reaches you."), "warning");
        if (offer.direct)
            paragraph(text("The download does not go through your proxy, so the website sees your own address."), "warning");
        paragraph(text("A package can change how M*st looks and can run scripts on this computer. Install it only if you trust this game."));
        choices.replaceChildren();
        for (const [answer, label, help] of labels) {
            if (answer === "always" && !offer.always || answer === "never" && !offer.remember
                || answer === "noproxy" && !(offer.direct && offer.remember))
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
        later.textContent = offer.remember ? text(offer.direct ? "You can change this later in Package Manager, under Game choices." : "You can change “always” and “never” later in Package Manager.") : "";
    }
    function send(id, answer) {
        const inside = panel.contains(document.activeElement);
        answered = id;
        hide();
        if (inside)
            field.focus();
        void post({ type: "packageoffer", id, answer }).catch(() => {
            // Still undecided: show the question again rather than guess.
            if (answered === id)
                answered = 0;
            notice(MenuLanguage.text("Your choice did not reach M*st. Please choose again."));
            update(latest);
        });
    }
    function hide() {
        if (panel.matches(":popover-open"))
            panel.hidePopover();
        shown = 0;
    }
    document.addEventListener("close", () => update(latest), true);
    function update(offer) {
        latest = offer;
        if (!offer || offer.id === answered)
            return hide();
        if (offer.id === shown)
            return;
        // Behind an open window nobody could read or answer it.
        if (document.querySelector("dialog:modal"))
            return hide();
        const free = !document.activeElement || document.activeElement === document.body;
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
    PackageOffer.update = update;
})(PackageOffer || (PackageOffer = {}));
