"use strict";
// Shifts colors for players who mix some of them up. Only what is drawn changes:
// rows keep the colors of the game, and copies, logs and scripts never see the shift.
// docs/color-vision.md names the published work behind the numbers.
var ColorVision;
(function (ColorVision) {
    // The basic 16 are few, so each kind has its own set for a dark and a light background. These were found by a
    // search for sets whose pairs all stay apart when seen with that kind of color vision.
    const basic = {
        protan: {
            dark: "#000000 #fa9185 #50b5b2 #f88d11 #23a4fb #c980ad #8bd9ff #dce7e9 #808080 #fc5444 #1adb68 #ffff0b #0c22fe #fa2ef7 #8aecc1 #ffffff",
            light: "#000000 #550039 #3c7e56 #682000 #170681 #6400e2 #285f50 #344354 #646b75 #8f0c2f #058200 #914c0d #6e5dff #b40587 #0378aa #4f5e74",
        },
        deutan: {
            dark: "#000000 #f3847b #47f8bb #f1f3a1 #2fbbfe #c98cbe #39c5a7 #dce7e9 #808080 #f82723 #22e30b #fdff05 #1b12f6 #c71fdd #45f2fc #ffffff",
            light: "#000000 #5c1134 #003e0b #803906 #230385 #6a41ff #002241 #344354 #646b75 #d3005d #036643 #976c00 #0d09ee #bb2fad #00539b #4f5e74",
        },
        tritan: {
            dark: "#000000 #f7861c #8fbe6e #c9cc83 #6582d6 #c885df #01bdd7 #dce7e9 #808080 #f82036 #7ef931 #ffd000 #2d04fb #c710f2 #00ffff #ffffff",
            light: "#000000 #6c0413 #303400 #a13800 #000060 #40004f #0b838d #344354 #646b75 #eb0736 #7a7a34 #9d6c22 #7902cc #72317a #0000ff #4f5e74",
        },
    };
    // Every other color: what the eye misses moves to blue-yellow (or red-green) and to lightness.
    const moves = {
        protan: { hue: .2, light: -.3 }, deutan: { hue: .2, light: -.45 }, tritan: { hue: 0, light: .6 },
    };
    const linear = (v) => v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4;
    const curve = (v) => v <= .0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - .055;
    const parse = (hex) => [1, 3, 5].map(i => linear(parseInt(hex.slice(i, i + 2), 16) / 255));
    const hex = (c) => "#" + c.map(v => Math.round(curve(Math.min(1, Math.max(0, v))) * 255).toString(16).padStart(2, "0")).join("");
    const plain = (color) => /^#[0-9a-f]{6}$/i.test(color);
    // OKLab, by Björn Ottosson.
    function toLab([r, g, b]) {
        const l = Math.cbrt(.4122214708 * r + .5363325363 * g + .0514459929 * b), m = Math.cbrt(.2119034982 * r + .6806995451 * g + .1073969566 * b), s = Math.cbrt(.0883024619 * r + .2817188376 * g + .6299787005 * b);
        return [.2104542553 * l + .793617785 * m - .0040720468 * s,
            1.9779984951 * l - 2.428592205 * m + .4505937099 * s,
            .0259040371 * l + .7827717662 * m - .808675766 * s];
    }
    function fromLab(L, a, b) {
        const l = (L + .3963377774 * a + .2158037573 * b) ** 3, m = (L - .1055613458 * a - .0638541728 * b) ** 3, s = (L - .0894841775 * a - 1.291485548 * b) ** 3;
        return [4.0767416621 * l - 3.3077115913 * m + .2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - .3413193965 * s,
            -.0041960863 * l - .7034186147 * m + 1.707614701 * s];
    }
    /** The most colorful color of this lightness and hue that a screen can show. */
    function fit([L, a, b]) {
        L = Math.min(1, Math.max(0, L));
        const shows = (c) => c.every(v => v >= -1e-4 && v <= 1.0001);
        let best = fromLab(L, a, b), low = 0, high = 1;
        if (shows(best))
            return best;
        best = fromLab(L, 0, 0);
        for (let i = 0; i < 12; i++) {
            const part = (low + high) / 2, tried = fromLab(L, a * part, b * part);
            if (shows(tried)) {
                best = tried;
                low = part;
            }
            else
                high = part;
        }
        return best;
    }
    // Red-green after Viénot, Brettel and Mollon (1999), blue-yellow after Brettel, Viénot and Mollon (1997).
    const seen = {
        protan: () => [[.11238, .88762, 0], [.11238, .88762, 0], [.00401, -.00401, 1]],
        deutan: () => [[.29275, .70725, 0], [.29275, .70725, 0], [-.02234, .02234, 1]],
        tritan: ([r, g, b]) => .03901 * r - .02788 * g - .01113 * b >= 0
            ? [[1.01277, .13548, -.14826], [-.01243, .86812, .14431], [.07589, .805, .11911]]
            : [[.93678, .18979, -.12657], [.06154, .81526, .1232], [-.37562, 1.12767, .24796]],
    };
    /** Roughly what someone who lacks one kind of cone sees. */
    function simulated(c, kind) {
        return seen[kind](c).map(row => Math.min(1, Math.max(0, row[0] * c[0] + row[1] * c[1] + row[2] * c[2])));
    }
    const light = ([r, g, b]) => .2126 * r + .7152 * g + .0722 * b;
    function contrast(a, b) {
        const x = light(a) + .05, y = light(b) + .05;
        return Math.max(x, y) / Math.min(x, y);
    }
    function move(color, kind, strength) {
        // Greys say nothing by their color, so they stay.
        if (color[0] === color[1] && color[1] === color[2])
            return color;
        let [L, a, b] = toLab(color);
        const { hue, light } = moves[kind], room = 4 * L * (1 - L) * light * strength;
        if (kind === "tritan") {
            L += room * b;
            a += hue * strength * b;
        }
        else {
            L += room * a;
            b += hue * strength * a;
        }
        return fit([L, a, b]);
    }
    /** Lighter or darker until it reads as well as before, or well enough, also for the player's eyes. */
    function readable(color, bg, kind, wanted) {
        const ground = simulated(bg, kind);
        const reads = (c) => contrast(c, bg) >= wanted && contrast(simulated(c, kind), ground) >= wanted;
        if (reads(color))
            return color;
        const [L, a, b] = toLab(color);
        let near = 0, far = 1, best = light(bg) < .18 ? [1, 1, 1] : [0, 0, 0];
        const end = best[0];
        for (let i = 0; i < 10; i++) {
            const part = (near + far) / 2, tried = fit([L + (end - L) * part, a, b]);
            if (reads(tried)) {
                best = tried;
                far = part;
            }
            else
                near = part;
        }
        return best;
    }
    /** A color on its own: a mark on the map, a gauge or a background. */
    function shift(color, kind, strength) {
        return plain(color) ? hex(move(parse(color), kind, strength)) : color;
    }
    ColorVision.shift = shift;
    /** A sent command in the colors it has until the player or a script picks others (print_command in console.rs). */
    ColorVision.isSent = (run) => run.fg === "#717100" && run.bg === "#000000" && !run.defaultFg && !run.defaultBg;
    /** On a light console it has no black box, and this color. */
    ColorVision.lightSent = "#6b5b00";
    /** The text color without a correction, as consoleColor picks it. */
    function normal(run, view) {
        const at = Preferences.ansi.indexOf(run.fg);
        return run.defaultFg ? view.fg : view.ansi[at] || (run.defaultBg && view.light && Preferences.lightAnsi[at]) ||
            (run.bg === "#000000" && darkPalette[run.fg]) || run.fg;
    }
    ColorVision.normal = normal;
    /** What to draw for a piece of text. Nothing for a color that stays as it is. */
    function text(run, view, kind, strength) {
        if (view.light && ColorVision.isSent(run))
            run = { fg: ColorVision.lightSent, bg: view.bg, defaultBg: true };
        const at = Preferences.ansi.indexOf(run.fg), under = Preferences.ansi.indexOf(run.bg);
        const own = run.defaultBg || view.ansi[under] ? undefined : shift(run.bg, kind, strength);
        const before = run.defaultBg ? view.bg : view.ansi[under] || run.bg, bg = own ?? before;
        const shown = normal(run, view);
        if (!plain(shown) || !plain(bg) || !plain(before))
            return { bg: own };
        // Text that a game hides in its background stays hidden.
        if (shown.toLowerCase() === before.toLowerCase())
            return { fg: bg, bg: own };
        if (!run.defaultFg && view.ansi[at])
            return { bg: own };
        const from = parse(shown);
        let to = from;
        if (!run.defaultFg) {
            const set = at >= 0 && (run.defaultBg || run.bg === "#000000") &&
                basic[kind][run.defaultBg && view.light ? "light" : "dark"].split(" ")[at];
            if (set) {
                const a = toLab(from), b = toLab(parse(set));
                to = strength === 1 ? parse(set) : fit(a.map((v, i) => v + (b[i] - v) * strength));
            }
            else
                to = move(from, kind, strength);
        }
        // The player chose both colors, or the page did.
        else if (run.defaultBg)
            return {};
        const ground = parse(bg);
        return { fg: hex(readable(to, ground, kind, Math.min(4.5, contrast(from, parse(before))))), bg: own };
    }
    ColorVision.text = text;
    let kind, strength = 1;
    const views = {};
    let stamp = "";
    const found = new Map(), marks = new Map();
    /** Follow the settings. Returns whether rows on the page must be drawn again. */
    function use(wanted, percent, console, chat) {
        const next = wanted ? JSON.stringify([wanted, percent, console, chat]) : "";
        if (next === stamp)
            return false;
        stamp = next;
        kind = wanted;
        strength = (percent ?? 100) / 100;
        views.console = console;
        views.chat = chat;
        found.clear();
        marks.clear();
        const root = document.documentElement;
        if (kind)
            root.dataset.colorVision = kind;
        else
            delete root.dataset.colorVision;
        return true;
    }
    ColorVision.use = use;
    ColorVision.on = () => !!kind;
    /** A color of Mist's own, as this player should see it. */
    function mark(color) {
        if (!kind)
            return color;
        let shifted = marks.get(color);
        if (!shifted)
            marks.set(color, shifted = shift(color, kind, strength));
        return shifted;
    }
    ColorVision.mark = mark;
    // The marks of a map were chosen for a dark ground. These replace them on a light one.
    const onLight = {
        "#fbd695": "#a86400", "#ffd182": "#a86400", "#7cdeca": "#007a6c", "#75dfce": "#007a6c", "#68e2c6": "#007a6c",
        "#77b6bd": "#47727a", "#91b8c2": "#47727a", "#ff8585": "#b8322a", "#ff9777": "#b8322a", "#7be3aa": "#187a43",
        "#ff91e0": "#a8218a", "#dbebec": "#192934",
    };
    /** Whether a map without a background of its own has a light ground. */
    ColorVision.lightGround = () => document.documentElement.dataset.theme === "light";
    function mapMark(color, light) {
        return mark(light ? onLight[color] ?? color : color);
    }
    ColorVision.mapMark = mapMark;
    // Red, green, blue up to 255 and opacity up to 1.
    function channels(color) {
        const parts = color.startsWith("#") ? color.slice(1).match(/../g).map((v, i) => parseInt(v, 16) / (i === 3 ? 255 : 1))
            : (color.match(/[\d.]+/g) ?? []).map(Number);
        return parts.length > 3 ? parts : [...parts, 1];
    }
    /** Whether a light ground would hide this map label. One with a background of its own stays as it is. */
    function mapHides(color, background, light) {
        if (!light || channels(background)[3] >= .5)
            return false;
        return luminance(channels(color)) > PALEST;
    }
    ColorVision.mapHides = mapHides;
    // 3 to 1 against white.
    const PALEST = .3;
    const luminance = ([r, g, b]) => [r, g, b].reduce((sum, v, i) => sum + (v / 255) ** 2.2 * [.2126, .7152, .0722][i], 0);
    /** A line of the map or a script: in a darker shade when a light ground would hide it. */
    function mapLine(color, light) {
        if (!light)
            return color;
        const [r, g, b, a] = channels(color), found = luminance([r, g, b]);
        if (!(found > PALEST))
            return color;
        const darker = [r, g, b].map(v => Math.floor(v * (PALEST / found) ** (1 / 2.2)));
        return a < 1 ? `rgba(${darker.join()},${a})` : "#" + darker.map(v => v.toString(16).padStart(2, "0")).join("");
    }
    ColorVision.mapLine = mapLine;
    /** Give a node with the game's colors the ones to show. The stylesheet uses them only while a correction is on. */
    function paint(node, view, run) {
        if (!kind)
            return;
        const key = [view, run.fg, run.bg, run.defaultFg, run.defaultBg].join();
        let colors = found.get(key);
        if (!colors) {
            // A game can send any number of colors.
            if (found.size >= 8192)
                found.clear();
            found.set(key, colors = text(run, views[view], kind, strength));
        }
        node.classList.toggle("seen-fg", !!colors.fg);
        node.classList.toggle("seen-bg", !!colors.bg);
        if (colors.fg)
            node.style.setProperty("--seen-fg", colors.fg);
        if (colors.bg)
            node.style.setProperty("--seen-bg", colors.bg);
    }
    ColorVision.paint = paint;
    /** Copies carry the game's colors, so take the shift away while the browser reads them. */
    function original(document, read) {
        const { dataset } = document.documentElement, before = dataset.colorVision;
        delete dataset.colorVision;
        try {
            return read();
        }
        finally {
            if (before)
                dataset.colorVision = before;
        }
    }
    ColorVision.original = original;
})(ColorVision || (ColorVision = {}));
