"use strict";
// Runs the client. Its files are kept in memory and copied to the browser's
// own database, so scripts, maps and settings stay on the player's device.
{
    // The client keeps what it trusts, such as server keys, outside the profile.
    const home = "/mist";
    // Saves the changed files together, never two saves at once.
    const keepSaved = () => {
        let timer, saving = false, again = false, began = -Infinity;
        const save = () => {
            timer = undefined;
            if (saving) {
                again = true;
                return;
            }
            saving = true;
            began = performance.now();
            FS.syncfs(false, (error) => {
                saving = false;
                // A file that went away during the save has queued the next one.
                if (error && !again)
                    postMessage({ problem: "Changes could not be saved in this browser: " + (error.message ?? error) });
                if (again) {
                    again = false;
                    save();
                }
            });
        };
        // At once, because the page can close at any time, but a busy script gets one save in 50 ms.
        IDBFS.queuePersist = () => { timer ??= setTimeout(save, Math.max(0, began + 50 - performance.now())); };
        // The page is being hidden or closed.
        addEventListener("message", ({ data }) => {
            if (!data.flush)
                return;
            clearTimeout(timer);
            save();
        });
        // Logs stay open while they grow, so closing a file is not enough.
        setInterval(save, 15000);
    };
    let running = false;
    // Closing gives the profile back, so that another tab can try while this one
    // shows the reason. It also ends the timers, which would save over that tab's files.
    const fail = (reason) => {
        postMessage({ exit: reason });
        close();
    };
    const load = () => {
        ENV.HOME = home;
        FS.mkdir(home);
        // Half a profile must never replace the whole one, so nothing is saved until it is loaded.
        IDBFS.queuePersist = () => {};
        FS.mount(IDBFS, { autoPersist: true }, home);
        addRunDependency("profile");
        FS.syncfs(true, (error) => {
            if (error) {
                fail("Your saved profile could not be read: " + (error.message ?? error));
                return;
            }
            keepSaved();
            removeRunDependency("profile");
        });
    };
    onmessage = ({ data }) => {
        const start = () => {
            // Requests that arrive before the client listens are kept by the page.
            self.Module = {
                arguments: [...data.args, "--home", `${home}/games/${data.profile}`],
                gateway: data.gateway,
                encrypted: data.encrypted,
                preRun: [load],
                onRuntimeInitialized: () => { running = true; },
                // Before it runs, this is a program that could not be loaded. Later the profile is in use.
                onAbort: (reason) => running || fail("M*st could not start: " + reason),
                printErr: (text) => console.warn(text),
            };
            importScripts("mist-client.js");
            return new Promise(() => {});
        };
        // Two clients would overwrite each other's files. A page that is just
        // reloading gives the profile back within a moment.
        navigator.locks.request("mist", { signal: AbortSignal.timeout(3000) }, start).catch((error) => {
            postMessage({ exit: error.name === "TimeoutError" ? "M*st is already open in another tab of this browser." : String(error) });
        });
    };
}
