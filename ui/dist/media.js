"use strict";
// Local media selected by Lua. A stale fetch cannot restart a removed track.
var MediaOutput;
(function (MediaOutput) {
    const players = new Map();
    let context;
    let muted = false, apiMuted = false, gameMuted = false;
    const silenced = (t) => muted || (t.msp ? gameMuted : apiMuted);
    function mute(value) {
        muted = value;
        for (const player of players.values())
            player.element.muted = silenced(player.track);
    }
    MediaOutput.mute = mute;
    function unlock() {
        if (context?.state === "suspended")
            void context.resume().catch(() => { });
    }
    // Some WebViews require another gesture if playback was requested on load.
    document.addEventListener("pointerdown", unlock);
    document.addEventListener("keydown", unlock);
    function glide(param, value, ms, now) {
        const current = param.value;
        param.cancelScheduledValues(now);
        if (ms > 0) {
            param.setValueAtTime(current, now);
            param.linearRampToValueAtTime(value, now + ms / 1000);
        }
        else
            param.setValueAtTime(value, now);
    }
    // Keep ordinary playback independent of Web Audio. A track can acquire a
    // direction while playing, so add its graph lazily and reuse it on resume.
    function mix(p, next) {
        const old = p.track;
        if (!p.mix) {
            if (next.pan == null && !(next.volume_duration && old.volume !== next.volume))
                return;
            try {
                context ??= new AudioContext();
                const stereo = context.createStereoPanner(), gain = context.createGain();
                stereo.pan.value = (old.pan ?? 0) / 100;
                gain.gain.value = old.volume / 100;
                const source = context.createMediaElementSource(p.element);
                source.connect(stereo).connect(gain).connect(context.destination);
                p.mix = { source, stereo, gain };
                unlock();
            }
            catch {
                return;
            } // No stereo panner available. Keep native playback.
        }
        const now = p.mix.source.context.currentTime;
        if (next.pan !== old.pan)
            glide(p.mix.stereo.pan, (next.pan ?? 0) / 100, next.pan_duration ?? 0, now);
        if (next.volume !== old.volume)
            glide(p.mix.gain.gain, next.volume / 100, next.volume_duration ?? 0, now);
    }
    function volume(p) {
        const t = p.track;
        const elapsed = p.element.currentTime * 1000;
        const end = t.finish || p.element.duration * 1000;
        const gain = Math.min(1, t.fadein ? (elapsed - t.start) / t.fadein : 1, t.fadeout && Number.isFinite(end) ? (end - elapsed) / t.fadeout : 1);
        p.element.volume = (p.mix ? 1 : t.volume / 100) * Math.max(0, gain);
    }
    function update(tracks, auth, post, muteAPI = false, muteGame = false) {
        apiMuted = muteAPI;
        gameMuted = muteGame;
        for (const [id, p] of players) {
            if (tracks.some(t => t.id === id))
                continue;
            players.delete(id);
            p.cancel.abort();
            if (p.mix) {
                p.mix.source.disconnect();
                p.mix.stereo.disconnect();
                p.mix.gain.disconnect();
            }
            p.element.pause();
            p.element.removeAttribute("src");
            p.element.remove();
            if (p.url)
                URL.revokeObjectURL(p.url);
        }
        // Widgets can be repainted between frames. Resolve keys as names, never selectors.
        const targets = new Map();
        if (tracks.some(t => t.kind === "video")) {
            document.querySelectorAll(".widget.label,.widget.miniconsole").forEach(node => {
                if (node.dataset.name)
                    targets.set(node.dataset.name, node);
            });
        }
        for (const t of tracks) {
            const id = t.id;
            const previous = players.get(id);
            const target = t.kind === "video" ? targets.get(t.key) : undefined;
            if (t.kind === "video" && !target) {
                if (!previous?.done) {
                    if (previous) {
                        previous.done = true;
                        previous.element.pause();
                    }
                    void post({ type: "media", id, status: "error" }).catch(() => { });
                }
                continue;
            }
            if (previous) {
                if (target && previous.element.parentNode !== target)
                    target.append(previous.element);
                const unpause = previous.track.paused && !t.paused;
                mix(previous, t);
                previous.track = t;
                previous.element.muted = silenced(t);
                volume(previous);
                if (t.paused)
                    previous.element.pause();
                else if (unpause)
                    previous.resume?.();
                continue;
            }
            const element = target ? document.createElement("video") : new Audio();
            element.muted = silenced(t);
            if (element instanceof HTMLVideoElement && target) {
                element.playsInline = true;
                Object.assign(element.style, { position: "absolute", inset: "0", width: "100%", height: "100%",
                    objectFit: "contain", background: "black", pointerEvents: "none" });
                target.append(element);
            }
            const p = { element, track: t, cancel: new AbortController(), done: false, loops: t.loops };
            mix(p, t);
            players.set(id, p);
            const report = (status) => {
                if (players.get(id) !== p || p.done)
                    return;
                if (status !== "start") {
                    p.done = true;
                    element.pause();
                }
                void post({ type: "media", id, status }).catch(() => { });
            };
            const play = () => {
                if (!p.track.paused && !p.done && players.get(id) === p)
                    void element.play().catch(() => { if (!p.track.paused)
                        report("error"); });
            };
            const finish = () => {
                if (p.loops === -1 || --p.loops > 0) {
                    element.currentTime = t.start / 1000;
                    volume(p);
                    play();
                }
                else
                    report("end");
            };
            element.onended = finish;
            element.onplaying = () => report("start");
            element.onerror = () => report("error");
            element.ontimeupdate = () => {
                if (t.finish && element.currentTime * 1000 >= t.finish)
                    finish();
                else
                    volume(p);
            };
            element.onloadedmetadata = () => {
                if (t.start >= element.duration * 1000) {
                    report("error");
                    return;
                }
                p.resume = play;
                element.currentTime = t.start / 1000;
                volume(p);
                play();
            };
            void fetch("/audio?id=" + id, { headers: auth, signal: p.cancel.signal }).then(async (response) => {
                if (!response.ok)
                    throw Error("Media unavailable");
                const data = await response.blob();
                if (players.get(id) !== p)
                    return;
                p.url = URL.createObjectURL(data);
                element.src = p.url;
            }).catch(() => report("error"));
        }
    }
    MediaOutput.update = update;
})(MediaOutput || (MediaOutput = {}));
