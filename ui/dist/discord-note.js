"use strict";
// Says once that Discord shows M*st, with a button to turn that off. It never
// takes the focus, and it waits while a game's question is open in its place.
var DiscordNote;
(function (DiscordNote) {
    const panel = document.createElement("section");
    panel.id = "discord-note";
    panel.className = "game-offer";
    panel.popover = "manual";
    panel.setAttribute("aria-live", "polite");
    const fieldset = document.getElementById("discord-settings");
    // After the command line, like the questions, so Tab from there reaches it.
    document.getElementById("entry").after(panel);
    let answered = false;
    function draw() {
        const text = MenuLanguage.text;
        const heading = document.createElement("h2"), about = document.createElement("p"), choices = document.createElement("div");
        panel.lang = MenuLanguage.code();
        heading.textContent = text("Discord now shows that you are using M*st");
        about.textContent = text("Your friends see how long you have been connected, and what the game shares, such as its name. You can change this later in Preferences, under Privacy and sharing.");
        choices.className = "discord-note-choices";
        for (const [keep, label] of [[true, "OK"], [false, "Turn it off"]]) {
            const button = document.createElement("button");
            button.type = "button";
            button.dataset.keep = String(keep);
            button.textContent = text(label);
            button.onclick = event => { if (event.isTrusted)
                send(keep); };
            choices.append(button);
        }
        panel.replaceChildren(heading, about, choices);
    }
    function send(keep) {
        const inside = panel.contains(document.activeElement);
        answered = true;
        panel.hidePopover();
        if (inside)
            field.focus();
        void post({ type: "discordnote", keep }).catch(() => {
            answered = false;
            notice(MenuLanguage.text("Your choice did not reach M*st. Please choose again."));
        });
    }
    /** `wanted` is null where M*st cannot reach a Discord program. */
    function update(wanted) {
        fieldset.hidden = wanted == null;
        if (!wanted)
            answered = false;
        const open = panel.matches(":popover-open");
        const show = !!wanted && !answered && !document.querySelector("dialog:modal, .game-offer:popover-open:not(#discord-note)");
        if (show === open)
            return;
        if (!show)
            return panel.hidePopover();
        panel.showPopover();
        // Filled once it shows, so that a screen reader says it.
        draw();
    }
    DiscordNote.update = update;
})(DiscordNote || (DiscordNote = {}));
