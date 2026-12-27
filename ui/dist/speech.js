"use strict";
// Rust owns queue advancement. This renderer only holds the active utterance.
var SpeechOutput;
(function (SpeechOutput) {
    let active = 0, paused = false, listening = false;
    const synth = window.speechSynthesis;
    const local = () => synth?.getVoices().filter(v => v.localService && v.name && !/[\x00-\x1f\x7f-\x9f]/.test(v.name)
        && new TextEncoder().encode(v.name).length <= 256).slice(0, 128) ?? [];
    // Only caption the active speech frame. Never restore an utterance that
    // was present during a password prompt, even if it is still playing.
    let blocked;
    function caption(state) {
        const view = document.getElementById("speech-caption");
        const frame = state?.speech;
        if (state?.secret)
            blocked = frame?.id;
        const text = state?.connected && !state.secret && state.display?.interface.speechCaptions &&
            frame && frame.id !== blocked ? frame.text ?? "" : "";
        if (view.textContent !== text) {
            view.textContent = text;
            view.scrollTop = 0;
        }
        view.hidden = !text;
    }
    SpeechOutput.caption = caption;
    function update(frame, post) {
        if (frame && !listening && synth) {
            listening = true;
            const voices = () => void post({ type: "voices", names: local().map(v => v.name) }).catch(() => { });
            synth.addEventListener("voiceschanged", voices);
            voices();
        }
        const id = frame?.text ? frame.id : 0;
        if (id !== active) {
            const old = active;
            active = id;
            if (old && synth) {
                synth.cancel();
                if (paused)
                    synth.resume();
            }
            paused = false;
            if (frame?.text) {
                const report = (status) => {
                    if (active === id)
                        void post({ type: "speech", id, status }).catch(() => { });
                };
                try {
                    const voices = local();
                    const voice = voices.find(v => v.name === frame.voice) ?? voices[0];
                    if (!voice || !synth || !window.SpeechSynthesisUtterance) {
                        report("error");
                        return;
                    }
                    const line = new SpeechSynthesisUtterance(frame.text);
                    line.pitch = 1 + frame.pitch;
                    line.rate = 2 ** frame.rate;
                    line.volume = frame.volume;
                    line.voice = voice;
                    line.onstart = () => report("start");
                    line.onend = () => report("end");
                    line.onerror = () => report("error");
                    synth.speak(line);
                }
                catch {
                    report("error");
                    return;
                }
            }
        }
        if (id && frame && synth && paused !== frame.paused) {
            paused = frame.paused;
            if (paused)
                synth.pause();
            else
                synth.resume();
        }
    }
    SpeechOutput.update = update;
})(SpeechOutput || (SpeechOutput = {}));
