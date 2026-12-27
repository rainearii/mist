"use strict";
// The bar over the command line while there is no connection: when Mist tries
// again, or that it does not. The host decides, and no game text is shown here.
var RetryBar;
(function (RetryBar) {
    const bar = document.getElementById("retry-bar");
    const text = document.getElementById("retry-text");
    const again = document.getElementById("retry-now");
    const stop = document.getElementById("retry-stop");
    let timer = 0;
    RetryBar.focused = () => bar.contains(document.activeElement);
    function say(retry, canDial) {
        const t = MenuLanguage.text;
        if (!retry)
            return t(canDial ? "Disconnected." : "Disconnected. Restart the profile to sign in again.");
        const count = retry.attempt ? " " + t("Attempt %a of %b.").replace("%a", String(retry.attempt)).replace("%b", String(retry.of)) : "";
        if (retry.at === null)
            return t("Connecting…") + count;
        // A clock that was changed meanwhile must not show a longer wait.
        const left = Math.min(retry.seconds, Math.max(0, Math.ceil((retry.at - Date.now()) / 1000)));
        return t("Trying again in %s s.").replace("%s", String(left)) + count;
    }
    function label(button, english) {
        const now = MenuLanguage.text(english);
        if (button.textContent !== now)
            button.textContent = now;
    }
    function update(offline) {
        clearTimeout(timer);
        const s = current, retry = s?.retry ?? undefined, had = RetryBar.focused();
        const canDial = !!s?.startupIdle?.canDial;
        bar.hidden = offline || !s || s.connected || s.secret || !!s.replay || !(retry || s.startupIdle);
        if (!bar.hidden) {
            const now = say(retry, canDial);
            if (text.textContent !== now)
                text.textContent = now;
            const waiting = !!retry && retry.at !== null;
            label(again, waiting ? "Try now" : "Reconnect");
            label(stop, "Stop trying");
            // Not disabled or hidden while connecting: that would lose the focus.
            again.setAttribute("aria-disabled", String(!canDial));
            again.hidden = !retry && !canDial;
            stop.hidden = !retry;
            if (waiting)
                timer = window.setTimeout(() => update(false), 200);
        }
        // The browser may take the focus from a hidden control only later.
        if (!had || (RetryBar.focused() && !bar.hidden && !document.activeElement.hidden))
            return;
        if (!bar.hidden && !again.hidden)
            again.focus();
        else if (!matchMedia("(pointer:coarse)").matches)
            field.focus();
    }
    RetryBar.update = update;
    again.onclick = () => { if (again.getAttribute("aria-disabled") !== "true")
        reconnect(); };
    stop.onclick = () => {
        void post({ type: "stopretry" }).catch(() => notice("Could not stop. Check the connection and try again."));
    };
})(RetryBar || (RetryBar = {}));
