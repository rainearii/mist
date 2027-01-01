"use strict";
// Map coordinates are absolute. The caller has already translated the
// canvas origin to the player and applied the device scale.
var ExitLines;
(function (ExitLines) {
    const patterns = {
        solid: [], dash: [8, 4], dot: [1, 5], dashDot: [8, 4, 1, 4],
        dashDotDot: [8, 4, 1, 4, 1, 4],
    };
    // The same strokes in map units, for the 3D map: dashes and gaps in turn.
    const strides = {
        solid: [], dash: [.24, .12], dot: [.04, .12], dashDot: [.24, .12, .04, .12],
        dashDotDot: [.24, .12, .04, .12, .04, .12],
    };
    // half is half the width of a room. A line with more than most dashes is solid.
    function trace(line, half, most = 4096) {
        const legs = [];
        line.points.slice(1).forEach((to, i) => {
            const from = line.points[i];
            const length = Math.hypot(to[0] - from[0], to[1] - from[1]);
            if (length > 0 && Number.isFinite(length))
                legs.push([from, to, length]);
        });
        const stride = strides[line.style];
        const total = legs.reduce((sum, leg) => sum + leg[2], 0), period = stride.reduce((a, b) => a + b, 0);
        const dashes = [];
        if (!stride.length || total / period * stride.length / 2 + legs.length > most) {
            for (const [from, to] of legs)
                dashes.push([from, to]);
        }
        else {
            // The pattern runs on around a bend.
            let step = 0, left = stride[0];
            for (const [from, to, length] of legs) {
                const at = (d) => [from[0] + (to[0] - from[0]) * d / length, from[1] + (to[1] - from[1]) * d / length];
                for (let d = 0; d < length;) {
                    const end = Math.min(length, d + left);
                    if (step % 2 === 0)
                        dashes.push([at(d), at(end)]);
                    left -= end - d;
                    d = end;
                    if (left > 1e-9)
                        continue;
                    step = (step + 1) % stride.length;
                    left = stride[step];
                }
            }
        }
        const last = legs.at(-1);
        if (!line.arrow || !last)
            return { dashes };
        const [from, to, length] = last;
        const dx = (to[0] - from[0]) / length, dy = (to[1] - from[1]) / length;
        const inset = line.atRoom ? half / Math.max(Math.abs(dx), Math.abs(dy)) + .02 : 0;
        const size = Math.min(.3, length - inset);
        if (size < .05)
            return { dashes };
        const x = to[0] - dx * inset, y = to[1] - dy * inset, wide = size * .4;
        return { dashes, head: [[x, y], [x - dx * size - dy * wide, y - dy * size + dx * wide],
                [x - dx * size + dy * wide, y - dy * size - dx * wide]] };
    }
    ExitLines.trace = trace;
    function paint(ctx, lines, here, step, diameter = step * 0.5, round = false, light = false) {
        if (!lines.length || step <= 0)
            return;
        ctx.save();
        ctx.lineJoin = "round";
        ctx.lineCap = "round";
        for (const line of lines) {
            ctx.strokeStyle = ctx.fillStyle = ColorVision.mapLine(line.color, light);
            ctx.globalAlpha = line.alpha / 255;
            ctx.setLineDash(patterns[line.style]);
            ctx.beginPath();
            let x = 0, y = 0, dx = 0, dy = 0;
            for (const [i, point] of line.points.entries()) {
                const px = (point[0] - here.x) * step;
                const py = (here.y - point[1]) * step;
                if (!i)
                    ctx.moveTo(px, py);
                else if (px !== x || py !== y) {
                    ctx.lineTo(px, py);
                    dx = px - x;
                    dy = py - y;
                }
                x = px;
                y = py;
            }
            ctx.stroke();
            const distance = Math.hypot(dx, dy);
            if (!line.arrow || !distance)
                continue;
            dx /= distance;
            dy /= distance;
            // Intersect the final segment with the room boundary before placing its arrow.
            const radius = diameter / 2;
            const inset = line.atRoom ? 1 + (round ? radius : radius / Math.max(Math.abs(dx), Math.abs(dy))) : 0;
            const size = Math.min(10, step * 0.33, distance - inset);
            if (size < 2)
                continue;
            x -= dx * inset;
            y -= dy * inset;
            ctx.beginPath();
            ctx.moveTo(x, y);
            ctx.lineTo(x - dx * size + dy * size * 0.55, y - dy * size - dx * size * 0.55);
            ctx.lineTo(x - dx * size - dy * size * 0.55, y - dy * size + dx * size * 0.55);
            ctx.closePath();
            ctx.fill();
        }
        ctx.restore();
    }
    ExitLines.paint = paint;
})(ExitLines || (ExitLines = {}));
