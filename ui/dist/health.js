"use strict";
// What works on this connection, what does not, and one next step for each.
var ConnectionHealth;
(function (ConnectionHealth) {
    const open = document.getElementById("health-open");
    const shortcut = document.getElementById("vitals-health");
    const dialog = document.getElementById("health-dialog");
    const list = document.getElementById("health-list");
    const status = document.getElementById("health-status");
    let shown = "";
    function go(id) {
        dialog.close();
        document.getElementById(id).click();
    }
    function protocolOptions() {
        go("display-open");
        // Preferences goes to its first page once it has opened.
        requestAnimationFrame(() => {
            document.getElementById("pref-connection").click();
            const options = document.getElementById("protocol-options");
            options.open = true;
            options.querySelector("summary").focus();
        });
    }
    async function askForText() {
        status.textContent = "Sending…";
        try {
            const result = await fetch("/display", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ gmcpText: current?.profileGeneration }), signal: AbortSignal.timeout(6000) });
            if (!result.ok)
                throw Error();
            status.textContent = "Sent “gmcp text on”. This panel changes when the first GMCP message arrives.";
        }
        catch {
            status.textContent = "Could not send the command. Check the connection and try again.";
        }
    }
    function rows(s, h) {
        const ssh = s.transport.startsWith("SSH"), shell = s.transport === "SSH shell";
        const result = [];
        if (!connected)
            result.push({ name: "Connection", state: "Not connected", advice: "Choose Reconnect in the Games menu." });
        else {
            result.push(s.transport === "Telnet"
                ? { name: "Connection", state: "Telnet, not encrypted", advice: "Use TLS or SSH if the game offers it." }
                : { name: "Connection", state: (ssh ? "SSH" : s.transport) + ", encrypted" });
            if (ssh) {
                const name = h.tsunami ? "telnet@thebigwave.net" : "the name the game gives";
                result.push({ name: "SSH channel", ...(!shell ? { state: "Subsystem in use" } : {
                        state: h.refused ? "Plain shell, because the game refused the SSH subsystem" : "Plain shell, no SSH subsystem set",
                        advice: h.refused || h.tsunami ? (h.refused ? "Check that SSH subsystem is " : "Set SSH subsystem to ") + name + " in the connection's settings, then connect again." : undefined
                    }) });
            }
            const gmcp = { name: "GMCP", state: h.gmcp === "text" ? "On, as text" : h.gmcp === "on" ? "On" : "Off" };
            if (h.gmcp === "off") {
                if (!h.gmcpAllowed) {
                    gmcp.state = "Switched off in M*st";
                    gmcp.advice = "Allow GMCP under Telnet protocols, then start the game again.";
                    gmcp.button = ["Open Telnet protocols", protocolOptions];
                }
                else if (h.canAskForText) {
                    gmcp.advice = "Tsunami can send it as text. Log in first, then press the button.";
                    gmcp.button = ["Type “gmcp text on”", () => void askForText()];
                }
                else
                    gmcp.advice = shell ? "A plain SSH shell cannot turn it on." : "The game has not offered it.";
            }
            result.push(gmcp);
            const missing = h.gmcp === "off" ? "None, because GMCP is off" : "None received yet";
            result.push({ name: "Vitals", state: h.vitals ? "Received" : missing });
            result.push({ name: "Room data", state: h.room ? "Received" : h.gmcp === "off" ? "None received" : missing,
                advice: s.roomConfirmed ? undefined : "The map shows your last known location, if it has one." });
            result.push({ name: "Window width", ...(h.width != null ? { state: "Reported as " + h.width + " columns" }
                    : shell ? { state: "Not reported", advice: "A plain SSH shell cannot tell the game your width." }
                        : s.protocols?.current.NAWS === false
                            ? { state: "Not reported, switched off in M*st", button: ["Open Telnet protocols", protocolOptions] }
                            : { state: "Not reported, the game has not asked" }) });
        }
        result.push({ name: "Packages", state: (s.packages ?? 0) + " loaded, " + h.disabled + " disabled",
            button: h.disabled && connected ? ["Open Package Manager", () => go("package-manager-open")] : undefined });
        result.push({ name: "Script errors", state: h.errors ? h.errors + " since the profile was loaded" : "None",
            button: h.errors ? ["Show errors", () => go("show-errors")] : undefined });
        return result;
    }
    function update() {
        const s = current, h = s?.health;
        const allowed = !!s && !!h && !s.secret && !s.replay;
        open.disabled = shortcut.disabled = !allowed;
        if (!allowed) {
            if (dialog.open)
                dialog.close();
            clear();
            return;
        }
        if (!dialog.open)
            return;
        const next = rows(s, h), key = JSON.stringify([s.profileGeneration, next]);
        if (key === shown)
            return;
        shown = key;
        // Rebuilding drops the focused button, so put focus back on its replacement.
        const focused = list.contains(document.activeElement) ? document.activeElement.textContent : null;
        list.replaceChildren(...next.map(row => {
            const item = document.createElement("div"), name = document.createElement("dt"), state = document.createElement("dd");
            name.textContent = row.name;
            state.textContent = row.state;
            item.append(name, state);
            if (row.advice) {
                const advice = document.createElement("dd");
                advice.className = "health-advice";
                advice.textContent = row.advice;
                item.append(advice);
            }
            if (row.button) {
                const holder = document.createElement("dd"), button = document.createElement("button");
                button.type = "button";
                [button.textContent, button.onclick] = row.button;
                holder.append(button);
                item.append(holder);
            }
            return item;
        }));
        if (focused != null)
            (Array.from(list.querySelectorAll("button")).find(b => b.textContent === focused)
                ?? dialog.querySelector("form button")).focus();
    }
    ConnectionHealth.update = update;
    function clear() {
        shown = "";
        list.replaceChildren();
        status.textContent = "";
    }
    open.onclick = () => { if (!dialog.open) {
        dialog.showModal();
        update();
    } };
    shortcut.onclick = () => open.click();
    dialog.onclose = () => {
        if (dialog.open)
            return;
        clear();
        if (!document.querySelector("dialog[open]"))
            field.focus();
    };
})(ConnectionHealth || (ConnectionHealth = {}));
