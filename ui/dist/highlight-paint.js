"use strict";
// Text offsets are UTF-16 units throughout, like DOM ranges and the log search.
var HighlightPaint;
(function (HighlightPaint) {
    const defaults = {
        fg: "#101820", bg: "#ffda79", bold: false, italic: false,
        underline: false, strike: false, caseSensitive: false, wholeLine: false, firstOnly: false, mode: "contains",
    };
    function resolve(style, parent) {
        return { ...defaults, ...parent, ...style };
    }
    HighlightPaint.resolve = resolve;
    let active = [];
    let previous = "";
    const painted = new WeakMap();
    HighlightPaint.maxRules = 1024;
    // The caller caps the pattern at 512 scalars. Rebuild the class so only
    // verified ranges and the six shorthands contribute regex operators.
    function readClass(chars, start) {
        let i = start + 1;
        const inverted = chars[i] === "^";
        if (inverted)
            i++;
        const first = i;
        function atom() {
            let ch = chars[i++];
            if (!ch || ch === "[" || ch === "]")
                return null;
            if (ch === "\\") {
                ch = chars[i++];
                if (!ch)
                    return null;
                if (/[dDsSwW]/.test(ch))
                    return { body: "\\" + ch, code: null };
                if (/[a-zA-Z0-9]/.test(ch))
                    return null;
            }
            if (/[\x00-\x1f\x7f-\x9f]/.test(ch))
                return null;
            const code = ch.codePointAt(0);
            return { body: "\\u{" + code.toString(16) + "}", code };
        }
        let body = inverted ? "[^" : "[";
        while (i < chars.length && chars[i] !== "]") {
            if (chars[i] === "-" && i !== first && chars[i + 1] !== "]")
                return null;
            const left = atom();
            if (!left)
                return null;
            body += left.body;
            if (chars[i] === "-" && chars[i + 1] !== "]") {
                i++;
                const right = atom();
                if (!right || left.code === null || right.code === null || left.code > right.code)
                    return null;
                body += "-" + right.body;
            }
        }
        return i === first || chars[i] !== "]" ? null : { body: body + "]", end: i };
    }
    // Only emit fixed-width atoms and bounded choices. A sequence multiplies
    // its groups' path counts, while alternatives add them. No captures,
    // references, variable repetition or repeated groups reach the renderer.
    function simplePattern(input) {
        const chars = Array.from(input);
        if (!chars.length || chars.length > 512 || /[\x00-\x1f\x7f-\x9f]/.test(input))
            return null;
        const branch = () => ({ choices: 0, paths: 1, consuming: false });
        const stack = [];
        let current = branch(), body = "", flexible = 0, width = 0;
        for (let i = 0; i < chars.length; i++) {
            const ch = chars[i];
            if (ch === "(") {
                if (chars[i + 1] === "?" && chars[i + 2] === ":")
                    i += 2;
                stack.push(current);
                current = branch();
                body += "(?:";
                continue;
            }
            if (ch === "|" || ch === ")") {
                if (!current.consuming)
                    return null;
                const paths = current.choices + current.paths;
                if (paths > 16)
                    return null;
                if (ch === "|") {
                    current = branch();
                    current.choices = paths;
                }
                else {
                    const parent = stack.pop();
                    if (!parent || parent.paths * paths > 16)
                        return null;
                    current = parent;
                    current.paths *= paths;
                    current.consuming = true;
                }
                body += ch;
                continue;
            }
            if (ch === "^" || ch === "$") {
                body += ch;
                continue;
            }
            let atom = ch, variable = false;
            if (ch === "[") {
                const group = readClass(chars, i);
                if (!group)
                    return null;
                atom = group.body;
                i = group.end;
                variable = true;
            }
            else if (ch === "\\") {
                const next = chars[++i];
                if (!next)
                    return null;
                if (next === "b" || next === "B") {
                    body += "\\" + next;
                    continue;
                }
                if (/[dDsSwW]/.test(next)) {
                    atom = "\\" + next;
                    variable = true;
                }
                else {
                    if (/[a-zA-Z0-9]/.test(next))
                        return null;
                    atom = "\\u{" + next.codePointAt(0).toString(16) + "}";
                }
            }
            else if (ch === ".")
                variable = true;
            else if ("*+?]{}".includes(ch))
                return null;
            let count = 1;
            if (chars[i + 1] === "{") {
                const repeat = /^\{([1-9][0-9]?)\}/.exec(chars.slice(i + 1, i + 5).join(""));
                if (!repeat || Number(repeat[1]) > 16)
                    return null;
                count = Number(repeat[1]);
                i += repeat[0].length;
            }
            width += count;
            if (variable)
                flexible += count;
            if (width > 512 || flexible > 16)
                return null;
            body += atom + (count === 1 ? "" : "{" + count + "}");
            current.consuming = true;
        }
        return stack.length || !current.consuming || current.choices + current.paths > 16 ? null : "(?:" + body + ")";
    }
    HighlightPaint.simplePattern = simplePattern;
    function validWildcard(pattern) {
        return !!pattern && Array.from(pattern).length <= 512 && !/[\x00-\x1f\x7f-\x9f]/.test(pattern) && pattern.split("*").length <= 10;
    }
    HighlightPaint.validWildcard = validWildcard;
    function compile(rule, parent) {
        if (rule.pattern.length > 1024)
            return [];
        const style = resolve(rule.style, parent);
        if (style.mode === "wildcard") {
            if (!validWildcard(rule.pattern))
                return [];
            // Search literal pieces in order, anchoring both ends. A late miss
            // never retries earlier stars or allows two pieces to share text.
            const pieces = rule.pattern.split("*").map((part, i, all) => new RegExp((i === 0 ? "^" : "") + part.replace(/[.*+?^$()|[\]{}\\]/g, "\\$&") + (i === all.length - 1 ? "$" : ""), style.caseSensitive ? "gu" : "giu"));
            return [{ style, literal: /^.+$/gsu, accepts(text) {
                        let offset = 0;
                        for (const piece of pieces) {
                            piece.lastIndex = offset;
                            if (!piece.test(text))
                                return false;
                            offset = piece.lastIndex;
                        }
                        return true;
                    } }];
        }
        if (style.mode === "simple") {
            const pattern = simplePattern(rule.pattern);
            return pattern ? [{ literal: new RegExp(pattern, style.caseSensitive ? "gu" : "giu"), style }] : [];
        }
        // Only the renderer contributes operators. Keep spaces in each literal
        // and prefer the longest alternative when several begin at one position.
        const alternatives = [...new Set(rule.pattern.split(/\r?\n/).filter(Boolean))];
        if (!alternatives.length)
            return [];
        const body = alternatives.sort((a, b) => b.length - a.length)
            .map(s => s.replace(/[.*+?^$()|[\]{}\\]/g, "\\$&")).join("|");
        let pattern = "(?:" + body + ")";
        if (style.mode === "word") {
            const word = "[\\p{L}\\p{M}\\p{N}_]";
            pattern = "(?<!" + word + ")" + pattern + "(?!" + word + ")";
        }
        if (style.mode === "exact" || style.mode === "prefix")
            pattern = "^" + pattern;
        if (style.mode === "exact" || style.mode === "suffix")
            pattern += "$";
        return [{ literal: new RegExp(pattern, style.caseSensitive ? "gu" : "giu"), style }];
    }
    function configure(config) {
        const key = JSON.stringify(config);
        if (key === previous)
            return;
        previous = key;
        const groups = new Map(config?.groups.map(g => [g.id, g]));
        active = (config?.rules ?? []).slice(0, HighlightPaint.maxRules).flatMap(rule => {
            const parent = rule.group === null ? undefined : groups.get(rule.group);
            if (!rule.enabled || (rule.group !== null && !parent?.enabled))
                return [];
            return compile(rule, parent?.style);
        });
    }
    HighlightPaint.configure = configure;
    function decorate(span, style) {
        const css = span.style;
        if (/^#[0-9a-f]{6}$/i.test(style.fg))
            css.color = style.fg;
        if (/^#[0-9a-f]{6}$/i.test(style.bg))
            css.backgroundColor = style.bg;
        if (style.bold)
            css.fontWeight = "bold";
        if (style.italic)
            css.fontStyle = "italic";
        css.textDecoration = [style.underline && "underline", style.strike && "line-through"].filter(Boolean).join(" ");
    }
    function apply(row, rules) {
        const old = painted.get(row);
        if (old?.rules === rules)
            return;
        if (old?.spans.length) {
            for (const span of old.spans)
                span.replaceWith(...Array.from(span.childNodes));
            row.normalize();
        }
        const spans = [];
        painted.set(row, { rules, spans });
        if (!rules.length)
            return;
        const text = row.textContent ?? "";
        if (!text || text.length > 65536)
            return;
        // Reserve matched positions in rule order. Later rules can still paint
        // uncovered parts of overlapping matches, even across multiple ANSI runs.
        const owner = new Uint16Array(text.length);
        let remaining = text.length;
        let budget = 4096;
        for (const [index, { literal, style, accepts }] of rules.entries()) {
            if (accepts && !accepts(text))
                continue;
            for (const hit of text.matchAll(literal)) {
                const start = style.wholeLine ? 0 : hit.index;
                const end = style.wholeLine ? text.length : start + hit[0].length;
                for (let i = start; i < end; i++) {
                    if (!owner[i]) {
                        owner[i] = index + 1;
                        remaining--;
                    }
                }
                if (!--budget || !remaining || style.wholeLine || style.firstOnly)
                    break;
            }
            if (!budget || !remaining)
                break;
        }
        if (remaining === text.length)
            return;
        // Keep link elements, event handlers and ANSI styles intact. Walk the
        // original nodes before replacing any text, never parse console markup.
        const walker = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
        const nodes = [];
        for (let n = walker.nextNode(); n; n = walker.nextNode())
            nodes.push(n);
        let offset = 0;
        for (const node of nodes) {
            const end = offset + node.length;
            const fragment = document.createDocumentFragment();
            let cursor = offset;
            while (cursor < end) {
                const id = owner[cursor];
                const start = cursor++;
                while (cursor < end && owner[cursor] === id)
                    cursor++;
                if (!id) {
                    if (start > offset || cursor < end)
                        fragment.append(text.slice(start, cursor));
                    continue;
                }
                const span = document.createElement("span");
                decorate(span, rules[id - 1].style);
                span.textContent = text.slice(start, cursor);
                spans.push(span);
                fragment.append(span);
                if (spans.length === 512) {
                    if (cursor < end)
                        fragment.append(text.slice(cursor, end));
                    node.replaceWith(fragment);
                    return;
                }
            }
            if (fragment.childNodes.length)
                node.replaceWith(fragment);
            offset = end;
        }
    }
    function paint(row, refilled = false) {
        if (refilled)
            painted.delete(row);
        apply(row, active);
    }
    HighlightPaint.paint = paint;
    function preview(row, rule, parent) {
        apply(row, compile(rule, parent));
    }
    HighlightPaint.preview = preview;
})(HighlightPaint || (HighlightPaint = {}));
