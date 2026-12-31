"use strict";
// A short tour of the game window. Like the notepad it is not a <dialog>, so play can go on beside it.
var Tour;
(function (Tour) {
    const steps = [
        ["scroll-area", "The game's text", "Everything the game tells you appears here. Scroll up to read back. New text keeps arriving, and Latest output takes you back down to it."],
        ["line", "Where you type", "Type here and press Enter. Once you are in the game, try \"look\" to see the room or \"help\" for the game's own guide. The Up arrow brings back earlier commands."],
        ["toggle", "Map", "Opens the map, your health and movement buttons beside the text. How much it shows depends on what your game sends."],
        ["tools-menu", "Toolbox", "Shortcuts for long commands, automatic reactions to game text, packages made by other players, and a notepad for each game. You don't need any of it to play."],
        ["log-menu", "Log", "Read back what the game said, keep a record of your session, or see what went wrong in a script."],
        ["options-menu", "Options", "Preferences has the text size, colors, sounds and keyboard shortcuts. The command line, your command history and muting are here too."],
        ["games-menu", "Games", "Reconnect if the connection drops. To leave, log out in the game first, then choose Disconnect."],
        ["help-menu", "Help", "Getting started covers all this in more detail. You can take this tour again from here."],
    ];
    const card = document.createElement("section");
    card.id = "tour";
    card.hidden = true;
    card.setAttribute("role", "dialog");
    card.setAttribute("aria-labelledby", "tour-title");
    card.setAttribute("aria-describedby", "tour-text");
    card.innerHTML = `<h2 id="tour-title"></h2><p id="tour-text"></p>
    <div><span id="tour-place"></span><button id="tour-end" type="button"></button><button id="tour-back" type="button">Back</button><button id="tour-next" type="button"></button></div>`;
    document.body.append(card);
    const part = (name) => card.querySelector("#tour-" + name);
    const [title, text, place, end, back, next] = ["title", "text", "place", "end", "back", "next"].map(part);
    let route = [], at = -1, marked;
    // A menu's own box includes its open list, so point at its name instead.
    const target = (id) => {
        let found = document.getElementById(id);
        // With the toolbar on, Map is there and not in the menu bar.
        if (id === "toggle" && !found?.checkVisibility())
            found = document.querySelector('#toolbar [data-for="show-map"]');
        return found?.querySelector(":scope > summary") ?? found;
    };
    const visible = (id) => {
        const box = target(id)?.getBoundingClientRect();
        return !!box && box.width > 0 && box.height > 0;
    };
    function settle() {
        if (card.hidden)
            return;
        const own = card.getBoundingClientRect(), gap = 12;
        const box = marked?.getBoundingClientRect();
        let left = innerWidth - own.width - gap, top = innerHeight - own.height - 80;
        if (box) {
            left = box.left;
            top = box.bottom + gap + own.height <= innerHeight ? box.bottom + gap : box.top - own.height - gap;
            // Beside neither edge: a large area such as the game text holds the card itself.
            if (top < gap) {
                left = box.left + (box.width - own.width) / 2;
                top = box.top + (box.height - own.height) / 2;
            }
        }
        card.style.left = Math.max(gap, Math.min(innerWidth - own.width - gap, left)) + "px";
        card.style.top = Math.max(gap, Math.min(innerHeight - own.height - gap, top)) + "px";
    }
    function mark(element) {
        marked?.classList.remove("tour-mark");
        marked = element ?? undefined;
        marked?.classList.add("tour-mark");
    }
    function show(step) {
        at = step;
        const [anchor, name, words] = route[at];
        title.textContent = name;
        text.textContent = words;
        place.textContent = `${at + 1} of ${route.length}`;
        end.textContent = "End tour";
        back.hidden = at === 0;
        next.textContent = at === route.length - 1 ? "Done" : "Next";
        mark(target(anchor));
        card.hidden = false;
        settle();
        // A reader reads the card when the focus comes into it, but not when its text changes.
        if (card.contains(document.activeElement))
            Speak.tell(name + ". " + words, true);
        next.focus();
    }
    function start() {
        for (const menu of document.querySelectorAll("#menubar details[open]"))
            menu.removeAttribute("open");
        route = steps.filter(([anchor]) => visible(anchor));
        if (route.length)
            show(0);
    }
    function close() {
        const focused = card.contains(document.activeElement);
        card.hidden = true;
        at = -1;
        mark();
        if (focused && !field.disabled)
            field.focus({ preventScroll: true });
    }
    document.getElementById("tour-open").onclick = start;
    end.onclick = close;
    back.onclick = () => show(at - 1);
    next.onclick = () => at < 0 ? start() : at === route.length - 1 ? close() : show(at + 1);
    card.onkeydown = event => {
        if (event.key !== "Escape" || event.isComposing)
            return;
        event.preventDefault();
        event.stopPropagation();
        close();
    };
    window.addEventListener("resize", settle);
    // The client says yes once, in the first game a new player opens. Typing keeps its focus.
    void fetch("/tour", { method: "POST", headers: auth, signal: AbortSignal.timeout(6000) })
        .then(async (result) => {
        if (!result.ok || await result.json() !== true || at >= 0)
            return;
        title.textContent = "New here?";
        text.textContent = "A short tour shows you around this window. You can also find it later under Help.";
        place.textContent = "";
        end.textContent = "No thanks";
        back.hidden = true;
        next.textContent = "Show me around";
        card.hidden = false;
        settle();
        Speak.tell(title.textContent + " " + text.textContent);
    }).catch(() => { });
})(Tour || (Tour = {}));
