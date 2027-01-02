"use strict";
// Room for the profile tabs of the desktop app, below the toolbar.
//
// The tabs are a page of their own that lies over this one, so that a game page
// never holds the names of the others. This page leaves the room, and says where
// it is and what lies over it, such as an open menu. The app then moves the tabs
// there and cuts those parts out of them.
var TabGap;
(function (TabGap) {
    const gap = document.getElementById("tab-gap");
    const covers = "#menubar details[open] > div, dialog[open], :popover-open, #notifications > *, #notepad, #files, #tour, #link-menu, .link-hint, .map-view.floating";
    // The app reads no more.
    const most = 8;
    // In screen pixels, 0 without tabs.
    let height = 0, sent = "", frame = 0;
    function measure() {
        frame = 0;
        if (!height)
            return;
        const ratio = devicePixelRatio, size = height / ratio + "px";
        if (gap.style.height !== size) {
            gap.style.height = size;
            document.documentElement.style.setProperty("--tab-gap", size);
        }
        const room = gap.getBoundingClientRect();
        const holes = new Set();
        for (const node of document.querySelectorAll(covers)) {
            const box = node.getBoundingClientRect();
            const left = Math.max(0, Math.floor(box.left * ratio)), right = Math.min(Math.ceil(innerWidth * ratio), Math.ceil(box.right * ratio));
            const top = Math.max(0, Math.floor((box.top - room.top) * ratio)), bottom = Math.min(height, Math.ceil((box.bottom - room.top) * ratio));
            if (right > left && bottom > top && holes.size < most)
                holes.add([left, top, right - left, bottom - top].join("."));
        }
        const now = ["about:blank#mist-Tabs", Math.max(0, Math.round(room.top * ratio)), ...holes].join("-");
        if (now === sent)
            return;
        sent = now;
        window.open(now, "_blank");
    }
    const look = () => { if (height)
        frame ||= requestAnimationFrame(measure); };
    /** The app wants room for tabs this many screen pixels high. It may have
     *  forgotten the last answer, so it always gets one. */
    function tell(pixels) {
        const changed = !height !== !pixels;
        height = pixels;
        sent = "";
        gap.hidden = !pixels;
        if (pixels)
            measure();
        else
            document.documentElement.style.removeProperty("--tab-gap");
        // What keeps clear of the toolbar keeps clear of this too.
        if (changed)
            window.dispatchEvent(new Event("resize"));
    }
    TabGap.tell = tell;
    // Not the lines of the game: they come by the thousand and cover nothing.
    // Two observers, since a second observe() of the same node replaces the first.
    new MutationObserver(look).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["open", "hidden", "class", "style"] });
    const added = new MutationObserver(look);
    added.observe(document.body, { childList: true });
    added.observe(document.getElementById("notifications"), { childList: true });
    const sizes = new ResizeObserver(look);
    for (const id of ["menubar", "toolbar", "notifications", "notepad", "files"])
        sizes.observe(document.getElementById(id));
    document.addEventListener("toggle", look, true);
    addEventListener("resize", look);
})(TabGap || (TabGap = {}));
