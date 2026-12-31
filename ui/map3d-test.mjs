// Run after building the UI. No browser, game, profile or Rust binary required.
// MAP3D_JS points at a map3d.js built elsewhere. WebGL drawing is not covered.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { setTimeout as pause } from "node:timers/promises";
import { sampleGlb } from "./sample-glb.mjs";

const load = file => vm.runInThisContext(fs.readFileSync(file, "utf8"), { filename: file });
load(path.join(import.meta.dirname, "vendor/three/three.min.js"));
load(process.env.MAP_PINS_JS ?? path.join(import.meta.dirname, "dist/map-pins.js"));
load(path.join(import.meta.dirname, "dist/exit-lines.js"));
load(path.join(import.meta.dirname, "dist/color-vision.js"));
load(process.env.MAP3D_JS ?? path.join(import.meta.dirname, "dist/map3d.js"));

const room = (id, x, y, z, exits = [], more = {}) =>
  ({ id, x, y, z, color: "#336699", locked: false, exits, ...more });
const list = a => Array.from(a);
const near = (actual, expected, message, slack = 1e-3) =>
  assert.ok(Math.abs(actual - expected) <= slack, `${message}: ${actual} != ${expected}`);
const finite = scene => ["positions", "flat", "climbs", "stubs", "locks", "min", "max", "origin"]
  .every(key => list(scene[key]).every(Number.isFinite));

// Empty input and one room.
const empty = MapView.layout([]);
assert.equal(empty.ids.length + empty.positions.length + empty.flat.length + empty.stubs.length, 0);
assert.ok(finite(empty));
assert.equal(MapView.roomAt(empty, 0), undefined);
assert.ok(Object.values(MapView.frame(MapView.home(), empty, 1.5)).flat().every(Number.isFinite));
const one = MapView.layout([room(7, 3, -4, 2, [], { color: "#ff8000", locked: true })]);
assert.deepEqual([list(one.ids), list(one.positions), list(one.colors), list(one.origin)],
  [[7], [0, 0, 0], [0xff8000], [3, -4, 3]]);
assert.deepEqual([list(one.min), list(one.max)], [[3, -4, 3], [3, -4, 3]]);
assert.equal(one.locks.length, 24, "four outline segments around a locked room");
assert.equal(MapView.roomAt(one, 0), 7);
assert.equal(MapView.roomAt(one, 1), undefined);
assert.equal(MapView.roomAt(one, undefined), undefined);
assert.equal(MapView.layout([room(1, 0, 0, 0, [], { color: "red" })]).colors[0], 0x808080);

// Links, levels, stubs and filtering, with a negative floor.
const rooms = [
  room(1, 0, 0, 0, [["e", 2, 1], ["down", 3, 1], ["n", 99, 2], ["up", 98, 1], ["in", 97, 1]]),
  room(2, 1, 0, 0, [["w", 1, 1], ["w", 2, 1]]),
  room(3, 0, 0, -2, [["up", 1, 1]]),
];
const all = MapView.layout(rooms);
assert.equal(all.flat.length, 6, "a two-way link is one segment; self links are dropped");
assert.equal(all.climbs.length, 6, "stairs");
assert.equal(all.stubs.length, 12, "stubs north and up; in has no direction");
assert.deepEqual([all.min[2], all.max[2]], [-3, 0], "negative z");
const world = (scene, ends) => list(ends).map((v, i) => Math.round((v + scene.origin[i % 3]) * 100) / 100);
assert.deepEqual(world(all, all.climbs), [0, 0, 0, 0, 0, -3]);
assert.deepEqual(world(all, all.stubs), [0, 0, 0, 0, .4, 0, 0, 0, 0, 0, 0, .4]);
const floor = MapView.layout(rooms, z => z === 0);
assert.deepEqual(list(floor.ids), [1, 2]);
assert.equal(floor.climbs.length, 0);
assert.equal(floor.stubs.length, 18, "a hidden floor leaves a stub");
assert.deepEqual(list(floor.origin), list(all.origin), "filtering does not move the scene");
assert.deepEqual([floor.min[2], floor.max[2]], [0, 0]);
assert.equal(MapView.layout(rooms, () => false).ids.length, 0);

// Duplicate positions keep both rooms.
const twins = MapView.layout([room(4, 1, 1, 1, [["e", 5, 1]]), room(5, 1, 1, 1)]);
assert.deepEqual([list(twins.ids), MapView.roomAt(twins, 0), MapView.roomAt(twins, 1)], [[4, 5], 4, 5]);
assert.ok(finite(twins));

// Custom exit lines: dashes in map units that run on around a bend.
const line = (points, more = {}) => ({ from: 1, to: 2, points, color: "#ff0000", alpha: 255, style: "solid", arrow: false, atRoom: false, ...more });
const trace = (points, more, ...rest) => ExitLines.trace(line(points, more), .3, ...rest);
const long = dashes => dashes.reduce((sum, [a, b]) => sum + Math.hypot(b[0] - a[0], b[1] - a[1]), 0);
assert.deepEqual(trace([[0, 0], [1, 0], [1, 0], [1, 2]]).dashes, [[[0, 0], [1, 0]], [[1, 0], [1, 2]]]);
assert.deepEqual(trace([[0, 0]], { arrow: true }), { dashes: [] });
const bent = trace([[0, 0], [.3, 0], [.3, 3.3]], { style: "dash" }).dashes;
near(long(bent), 2.4, "two thirds of a dashed line is ink");
near(bent[1][0][1], .06, "the gap runs on around the bend");
assert.equal(trace([[0, 0], [1.6, 0]], { style: "dashDotDot" }).dashes.length, 7);
assert.equal(trace([[0, 0], [1e6, 0]], { style: "dot" }).dashes.length, 1, "too many dots become a solid line");
assert.equal(trace([[0, 0], [1.6, 0]], { style: "dot" }, 3).dashes.length, 1);
const [tip, ...wings] = trace([[0, 0], [2, 0]], { arrow: true, atRoom: true }).head;
near(tip[0], 1.68, "the arrow stops at the room");
assert.ok(wings.every(([x]) => x < tip[0]) && wings[0][1] * wings[1][1] < 0);
near(trace([[0, 0], [2, 0]], { arrow: true }).head[0][0], 2, "or reaches a free end");
assert.equal(trace([[0, 0], [.3, 0]], { arrow: true, atRoom: true }).head, undefined, "no space for an arrow");

const lined = MapView.layout([room(3, 0, 0, 1), ...rooms.slice(0, 2)], z => z === 0, { 1: { height: 1 } }, [
  line([[0, 0], [1, 1]], { arrow: true, alpha: 51, color: "#ff8000" }),
  line([[0, 0], [5, 5]], { from: 3 }), line([[0, 0], [5, 5]], { from: 42 }),
]);
assert.equal(lined.trails.length, 6, "only lines from rooms on show");
assert.deepEqual([lined.heads.length, lined.trailInks.length, lined.headInks.length], [9, 8, 12]);
near(lined.trails[2] + lined.origin[2], 1, "a line leaves from its raised room");
near(lined.trailInks[0], 1, "red");
near(lined.trailInks[1], .2159, "in linear light");
near(lined.trailInks[3], .2, "with its alpha");
assert.ok(["trails", "trailInks", "heads", "headInks"].every(k => list(lined[k]).every(Number.isFinite)));

// NaN and huge coordinates.
const odd = MapView.layout([
  room(1, NaN, 0, 0), room(2, 0, Infinity, 0), room(3, 0, 0, 0, [["e", 1, 1]]),
  room(4, 2147483647, -2147483648, 2147483647),
]);
assert.deepEqual(list(odd.ids), [3, 4]);
assert.ok(finite(odd));
assert.deepEqual([list(odd.max), list(odd.min)], [[1e6, 0, 1.5e6], [0, -1e6, 0]]);
assert.equal(odd.stubs.length, 6, "an exit to a dropped room is a stub");
const wild = MapView.limit({ target: [NaN, 1e30, -1e30], distance: NaN, tilt: Infinity, azimuth: NaN, roll: NaN });
assert.ok(Object.values(wild).flat().every(Number.isFinite));
assert.deepEqual(wild.target, [0, 2e6, -2e6]);

// Camera clamps.
const home = MapView.home();
assert.equal(MapView.orbit(home, 0, 500).tilt, 82);
assert.equal(MapView.orbit(home, 0, -500).tilt, .01);
assert.equal(MapView.orbit(home, -285, 0).azimuth, 345);
assert.equal(MapView.zoom(home, 1e9).distance, 2);
assert.equal(MapView.zoom(home, 1e-9).distance, 8e6);
assert.equal(MapView.zoom(home, 2).distance, 12);
assert.equal(MapView.pan(home, 5, 5, 0), home);
near(MapView.eye(home)[1], -24 * Math.SQRT1_2, "home looks north");

// Drive the real three.js camera and raycaster, with a stand-in renderer.
const frames = [], calls = [], elements = [];
let fallbacks = 0, picked = [];
globalThis.devicePixelRatio = 1;
globalThis.getComputedStyle = () => ({ backgroundColor: "rgb(0, 0, 0)" });
globalThis.requestAnimationFrame = f => frames.push(f);
globalThis.cancelAnimationFrame = id => { frames[id - 1] = null; };
globalThis.ResizeObserver = class { observe() {} disconnect() { calls.push("unobserve"); } };
globalThis.document = { createElement() {
  const canvas = {
    clientWidth: 800, clientHeight: 600, listeners: {}, attributes: {},
    addEventListener(type, f) { this.listeners[type] = f; },
    removeEventListener(type) { delete this.listeners[type]; },
    setAttribute(name, value) { this.attributes[name] = value; },
    setPointerCapture() {}, getContext: () => null,
    remove() { elements.splice(elements.indexOf(this), 1); },
  };
  return canvas;
} };
const host = { append: c => elements.push(c) };
const events = { select: id => picked.push(id), fallback: () => fallbacks++ };

// The real renderer cannot start without a WebGL2 context.
const error = console.error;
console.error = () => {};
assert.equal(MapView.open(host, "Area map", events), undefined);
console.error = error;
assert.deepEqual([fallbacks, elements.length], [1, 0], "no WebGL2 falls back");

const real = MistThree;
globalThis.MistThree = { ...real, WebGLRenderer: class {
  debug = {};
  setPixelRatio() {} setSize() {}
  render() { calls.push("render"); this.onRender?.(); }
  dispose() { calls.push("dispose"); }
  forceContextLoss() { calls.push("lose"); }
} };
const flush = now => frames.splice(0).forEach(f => f?.(now));
const view = MapView.open(host, "Area map", events);
const canvas = view.canvas;
assert.deepEqual([canvas.tabIndex, canvas.attributes["aria-label"]], [0, "Area map"]);
view.show(rooms);
view.fit();
view.mark(1, 2);
assert.equal(frames.length, 1, "changes share one frame");
flush();
assert.deepEqual([calls.filter(c => c === "render").length, frames.length], [1, 0], "no animation loop");
// Its own marks follow the color correction; the rooms keep theirs.
const marks = () => [view.inks[1], view.inks[3], view.selected.material, view.player.material].map(m => m.color.getHexString());
const normal = marks(), { mark } = ColorVision, shades = JSON.stringify(list(view.data.colors));
ColorVision.mark = color => ColorVision.shift(color, "deutan", 1);
view.draw();
marks().forEach((color, i) => assert.notEqual(color, normal[i], "mark " + i));
assert.equal(JSON.stringify(list(view.data.colors)), shades);
ColorVision.mark = mark;
view.draw();
assert.deepEqual(marks(), normal);
flush();

const pixel = point => {
  view.aim();
  const v = new real.Vector3(...point.map((p, i) => p - view.data.origin[i])).project(view.camera);
  return [v.x * 400, -v.y * 300];
};
// The script camera matches the projection in app.ts, roll included.
const script = [1, 35, 120, 20], origin = rooms[0];
view.setCamera(MapView.scriptCamera(script, 0, origin));
for (const [x, y, z] of [[0, 0, 0], [3, 1, 0], [-2, 4, 1], [1, -3, -2]]) {
  const [radius, t, a, r] = [script[0], ...script.slice(1).map(v => v * Math.PI / 180)];
  const radial = x * Math.cos(a) + y * Math.sin(a), right = y * Math.cos(a) - x * Math.sin(a);
  const up = z * 1.5 * Math.sin(t) - radial * Math.cos(t);
  const scale = 600 * 1.2 / (12 * radius - radial * Math.sin(t) - z * 1.5 * Math.cos(t));
  const [sx, sy] = pixel(MapView.world({ x, y, z }));
  near(sx, (right * Math.cos(r) + up * Math.sin(r)) * scale, "script x", .01);
  near(sy, (right * Math.sin(r) - up * Math.cos(r)) * scale, "script y", .01);
}
assert.equal(MapView.scriptCamera(script, 4, origin).distance, 6, "four zoom steps double the size");

// A pan keeps the grabbed point under the pointer.
const before = view.cameraState;
view.setCamera(MapView.pan(before, 70, -40, 600));
const [px, py] = pixel(before.target);
near(px, 70, "pan x", .01);
near(py, -40, "pan y", .01);

// Clicking selects; dragging and shift-dragging do not.
view.setCamera(MapView.home());
view.fit();
const event = (x, y, more = {}) => ({ button: 0, isPrimary: true, pointerId: 1, offsetX: x, offsetY: y, ...more });
const [rx, ry] = pixel(MapView.world(rooms[1]));
canvas.onpointerdown(event(rx + 400, ry + 300));
canvas.onpointerup(event(rx + 400, ry + 300));
assert.deepEqual(picked, [2]);
canvas.onpointerdown(event(1, 1));
canvas.onpointerup(event(1, 1));
assert.deepEqual(picked, [2], "empty space selects nothing");
for (const more of [{}, { shiftKey: true }, { button: 2 }]) {
  const camera = view.cameraState;
  canvas.onpointerdown(event(rx + 400, ry + 300, more));
  canvas.onpointermove(event(rx + 450, ry + 320));
  canvas.onpointerup(event(rx + 450, ry + 320, more));
  const turned = view.cameraState.azimuth !== camera.azimuth;
  assert.equal(turned, !more.shiftKey && !more.button, "left drag orbits, shift and right drag pan");
  assert.notDeepEqual(view.cameraState, camera);
}
assert.deepEqual(picked, [2]);
const key = (name, more = {}) => {
  let handled = false;
  canvas.onkeydown({ key: name, preventDefault: () => handled = true, ...more });
  return handled;
};
view.setCamera(MapView.home());
// Plain arrows pan the way the 2D atlas does; shift and arrows orbit.
for (const [name, axis, sign] of [["ArrowRight", 0, 1], ["ArrowLeft", 0, -1], ["ArrowUp", 1, 1], ["ArrowDown", 1, -1]]) {
  view.setCamera(MapView.home());
  assert.ok(key(name) && view.cameraState.target[axis] * sign > 0, name);
  assert.deepEqual([view.cameraState.azimuth, view.cameraState.tilt], [270, 45]);
}
view.setCamera(MapView.home());
assert.ok(key("ArrowRight", { shiftKey: true }) && view.cameraState.azimuth === 285);
assert.ok(key("ArrowUp", { shiftKey: true }) && view.cameraState.tilt === 35);
assert.deepEqual(view.cameraState.target, [0, 0, 0]);
assert.ok(key("+") && view.cameraState.distance < 24);
assert.ok(key("Home"));
assert.ok(!key("x") && !key("+", { ctrlKey: true }));

// Emphasis fades other floors without rebuilding, and fit frames that floor.
assert.deepEqual(MapView.floorBounds(all, -2), { min: [0, 0, -3], max: [0, 0, -3] });
assert.deepEqual(MapView.floorBounds(all, 0), { min: [0, 0, 0], max: [1, 0, 0] });
assert.equal(MapView.floorBounds(all, 5), all);
assert.equal(MapView.floorBounds(all), all);
const mesh = view.drawn[0], drawnBefore = [...view.drawn];
const shade = i => { const c = new real.Color(); mesh.getColorAt(i, c); return c.r + c.g + c.b; };
const full = shade(2);
view.emphasise(0);
assert.deepEqual(view.drawn, drawnBefore, "a floor change keeps the instances");
near(shade(2), full * .2, "the other floor fades");
near(shade(0), full, "the chosen floor keeps its color");
view.fit();
assert.deepEqual(view.cameraState.target, [.5, 0, 0]);
view.emphasise(-2);
near(shade(2), full, "emphasis moves");
near(shade(0), full * .2, "the old floor fades");
view.show(rooms);
const rebuiltMesh = view.drawn[0], color = new real.Color();
rebuiltMesh.getColorAt(0, color);
near(color.r + color.g + color.b, full * .2, "a refresh keeps the emphasis");
view.emphasise(undefined);
flush();

// Signs lie on their floor, fade with it, and follow the scene's center.
{
  const art = { width: 40, height: 20 };
  const sign = (more = {}) => ({ x: 3, y: 2, z: 0, top: false, width: 2, height: 1, art, ...more });
  const signs = [sign(), sign({ z: -2, top: true })];
  view.show(rooms, undefined, null, null, null, false, [line([[0, 0], [1, 1]], { arrow: true })]);
  assert.equal(view.drawn.filter(o => o.geometry?.attributes.color?.itemSize === 4).length, 2, "a line and its arrow");
  view.hang(signs);
  const [low, high] = view.hung;
  const at = mesh => mesh.position.toArray().map((v, i) => v + view.data.origin[i]);
  near(at(low)[0], 3, "sign x"); near(at(low)[1], 2, "sign y");
  assert.ok(at(low)[2] < -.125 && at(high)[2] > -3 + .375, "below the rooms, or above them");
  low.geometry.computeBoundingBox();
  assert.deepEqual([low.geometry.boundingBox.min.toArray(), low.geometry.boundingBox.max.toArray()], [[0, -1, 0], [2, 0, 0]]);
  view.emphasise(0);
  assert.deepEqual([low.material.opacity, high.material.opacity], [1, .2]);
  view.show([room(1, 40, 0, 0)], undefined, null, null, null, true);
  assert.equal(view.hung[0], low, "a walk keeps the textures");
  near(at(low)[0], 3, "a sign stays in its place");
  let freed = 0;
  for (const part of [low.geometry, low.material, low.material.map]) part.addEventListener("dispose", () => freed++);
  view.hang([sign({ art: { width: 4000, height: 3000 } }), sign({ art: { width: 4000, height: 3000 } })]);
  assert.deepEqual([freed, view.hung.length], [3, 1], "old signs are freed, and big ones limited");
  view.hang([]);
  assert.ok(!view.scene.children.includes(low) && !view.hung.length);
  view.emphasise(undefined);
  view.show(rooms);
  flush();
}

// Package looks: geometry of the layout first.
const styled = [
  room(1, 0, 0, 0, [["e", 2, 1]], { locked: true }), room(2, 1, 0, 0), room(3, 0, 1, 0), room(4, 1, 1, 0), room(5, 3, 0, 0),
];
const looks = {
  1: { shape: "cone", scale: [2, 1, 3], height: 1 },
  2: { color: [1, 2, 3], opacity: .5, glow: 1 },
  3: { shape: "sphere", opacity: 0 },
  4: { shape: "cone", glow: .5 },
};
const plain = MapView.layout(styled), dressed = MapView.layout(styled, () => true, looks);
assert.deepEqual(list(plain.origin), list(dressed.origin), "looks do not move the scene");
assert.deepEqual(list(plain.positions).map((v, i) => i === 2 ? v + 1 : v), list(dressed.positions), "height raises one room");
assert.equal(dressed.flat[2] - plain.flat[2], 1, "the exit line follows the raised room");
assert.equal(dressed.flat[5], plain.flat[5]);
assert.equal(dressed.max[2], 1);
assert.deepEqual([dressed.colors[1], dressed.colors[0]], [0x010203, 0x336699], "color override");
near(dressed.locks[2], 1 - .125 + .5 * 3 + .015, "the lock outline sits on a tall cone");
near(dressed.locks[3] - dressed.locks[0], .6 * 2, "and is as wide");

// Then what the view builds from it.
view.show(styled, undefined, looks);
const drawnRooms = () => view.drawn.filter(o => o.isInstancedMesh);
const holding = id => {
  const index = view.data.ids.indexOf(id);
  const found = drawnRooms().find(m => m.userData.members.includes(index));
  return [found, found.userData.members.indexOf(index)];
};
assert.equal(drawnRooms().length, 4, "cones, clear box, clear sphere, plain box");
assert.equal(drawnRooms().reduce((n, m) => n + m.count, 0), 5);
assert.equal(holding(1)[0], holding(4)[0], "one mesh for both cones");
const seen = id => { const [m, at] = holding(id), a = m.geometry.attributes.look; return [a.getX(at), a.getY(at)]; };
assert.deepEqual([1, 2, 3, 4, 5].map(seen), [[1, 0], [.5, 1], [0, 0], [1, .5], [1, 0]], "opacity and glow");
for (const [id, clear] of [[1, false], [2, true], [3, true], [5, false]]) {
  const { material } = holding(id)[0];
  assert.deepEqual([material.transparent, material.depthWrite], [clear, !clear], "paint of room " + id);
}
const box = id => {
  const [m, at] = holding(id), matrix = new real.Matrix4();
  m.getMatrixAt(at, matrix);
  m.geometry.computeBoundingBox();
  return m.geometry.boundingBox.clone().applyMatrix4(matrix);
};
const floorOf = id => view.data.positions[view.data.ids.indexOf(id) * 3 + 2] - .125;
for (const id of [1, 2, 3, 4, 5]) near(box(id).min.z, floorOf(id), "every shape stands on its floor");
near(box(1).max.z - box(1).min.z, 1.5, "scaled height");
near(box(1).max.x - box(1).min.x, 1, "scaled width");
near(box(1).max.y - box(1).min.y, .5, "unscaled depth", .01);
near(box(5).max.z - box(5).min.z, .25, "a plain room keeps its size");
for (const shape of ["box", "sphere", "cylinder", "cone", "pyramid"]) {
  view.show([styled[4]], undefined, { 5: { shape } });
  const b = box(5);
  near(b.max.x - b.min.x, .5, shape + " width", .02);
  near(b.max.y - b.min.y, .5, shape + " depth", .02);
}

// Picking tells apart meshes, including a room too clear to see.
view.show(styled, undefined, looks);
view.setCamera({ ...MapView.home(), tilt: .01 });
view.fit();
for (const r of styled) {
  const [x, y] = pixel(MapView.world(r));
  assert.equal(view.idAt(x + 400, y + 300), r.id, "pick " + r.id);
}
view.mark(1, 5);
near(view.player.position.z, view.data.positions[2], "the ring rises with its room");
near(view.player.scale.x, .85 * 2, "and surrounds a wide one");
near(view.selected.scale.x, 1.15, "a plain room has the usual ring");
view.emphasise(3);
near(seen(4)[1], .1, "glow fades with its floor");
view.emphasise(undefined);

// Area looks, and back to none.
assert.deepEqual([view.scene.background, view.scene.fog], [null, null]);
const sun = view.sun.intensity, ambient = view.ambient.intensity;
view.show(styled, undefined, looks, { background: [255, 0, 0], light: .5, fog: .5 });
assert.equal(view.scene.background.getHex(), 0xff0000);
assert.equal(view.scene.fog.color.getHex(), 0xff0000, "fog matches the background");
assert.deepEqual([view.sun.intensity, view.ambient.intensity], [sun / 2, ambient / 2]);
view.aim();
near(view.scene.fog.near, view.cameraState.distance, "fog starts at the target");
near(view.scene.fog.far, view.cameraState.distance * 3, "fog depth");
view.show(rooms);
assert.deepEqual([view.scene.background, view.scene.fog, view.sun.intensity], [null, null, sun]);
assert.equal(drawnRooms().length, 1, "no looks, one mesh");
flush();

// Rebuilding and closing release what was made.
const released = new Set();
const watch = items => items.forEach(item => item.addEventListener("dispose", () => released.add(item)));
view.show(styled, undefined, looks);
const rebuilt = () => [...drawnRooms(), ...view.drawn.map(o => o.geometry)];
let made = rebuilt();
watch(made);
view.show([rooms[0]]);
assert.ok(made.length > 1 && made.every(item => released.has(item)), "a rebuild releases the old rooms and lines");
made = [...rebuilt(), ...Object.values(view.shapes), view.ring, view.solid, view.clearPaint, ...view.inks, view.player.material, view.selected.material];
watch(made);
view.close();
view.close();
assert.equal(made.filter(item => !released.has(item)).length, 0, "close releases everything");
assert.equal(calls.filter(c => c === "dispose").length, 1);
assert.ok(calls.includes("lose") && calls.includes("unobserve"));
assert.equal(elements.length, 0);
assert.equal(canvas.listeners.webglcontextlost, undefined);
flush();
view.setCamera(MapView.home());
assert.equal(frames.length, 0, "a closed view draws nothing");

// Package models. Loads are answered by hand, so their order is known.
const asked = [];
const furnished = MapView.open(host, "Area map", {
  ...events, model: file => new Promise((done, fail) => asked.push({ file, done, fail })),
});
const answer = async (file, data) => {
  const { done, fail } = asked.splice(asked.findIndex(a => a.file === file), 1)[0];
  if (data) done(new Uint8Array(data).buffer); else fail(Error("missing"));
  await pause(20);
};
const cells = Array.from({ length: 5 }, (_, i) => room(i + 1, i * 2, 0, i === 4 ? 1 : 0));
const model = (path, more = {}) => ({ path, scale: 1, rotation: 0, ...more });
const instances = () => furnished.meshes.map(m => [!!m.geometry.attributes.fade, [...m.userData.members]]);
const unfurnished = [[false, [0, 1, 2, 3, 4]]];
furnished.show(cells, undefined, null, null, {
  1: model("A/quad.glb"), 2: model("A/quad.glb", { scale: 2, rotation: 90 }), 3: model("A/mirror.glb"),
  4: model("A/none.glb"), 5: model("A/quad.glb"), 99: model("A/unseen.glb"),
});
assert.deepEqual(asked.map(a => a.file), ["A/quad.glb", "A/mirror.glb", "A/none.glb"], "each file once, shown rooms only");
assert.deepEqual(instances(), unfurnished, "plain until loaded");
await answer("A/quad.glb", sampleGlb({ nodes: [{ mesh: 0 }, { mesh: 0, translation: [.25, 0, 0] }] }));
await answer("A/none.glb");
assert.deepEqual(instances(), [[false, [2, 3]], [true, [0, 1, 4]], [true, [0, 1, 4]]], "a model replaces the plain shape");
await answer("A/mirror.glb", sampleGlb({ bounds: { min: [90, 0, 90], max: [91, 0, 91] }, nodes: [{ mesh: 0, translation: [.25, 0, 0], scale: [-1, 1, 1] }] }));
assert.deepEqual(instances().at(-1), [true, [2]]);
// Where a mesh's own point lands for one instance, from the room's position.
const lands = (mesh, at, point) => {
  const matrix = new real.Matrix4(), i = mesh.userData.members[at];
  mesh.updateMatrixWorld();
  mesh.getMatrixAt(at, matrix);
  const p = new real.Vector3(...point).applyMatrix4(matrix).applyMatrix4(mesh.matrixWorld);
  return p.toArray().map((v, k) => Math.round((v - furnished.data.positions[i * 3 + k]) * 1000) / 1000 + 0);
};
const [, straight, moved, mirror] = furnished.meshes;
assert.deepEqual(lands(straight, 0, [.4, .5, .1]), [.4, -.1, .375], "up is y in the file and z here");
assert.deepEqual(lands(moved, 1, [.4, .5, 0]), [0, 1.3, .875], "node, scale, then a quarter turn");
assert.deepEqual(lands(mirror, 0, [.4, .5, .1]), [-.15, -.1, .375], "mirrored about its node");
assert.ok(mirror.matrixWorld.determinant() < 0 && straight.matrixWorld.determinant() > 0,
  "three.js takes the winding from here");
furnished.setCamera({ ...MapView.home(), tilt: .01 });
furnished.fit();
for (const cell of cells) {
  furnished.aim();
  const p = new real.Vector3(...furnished.data.positions.slice(cell.id * 3 - 3, cell.id * 3)).project(furnished.camera);
  assert.equal(furnished.idAt((p.x + 1) * 400, (1 - p.y) * 300), cell.id, "pick model " + cell.id);
}
furnished.emphasise(0);
const fades = straight.geometry.attributes.fade;
assert.deepEqual([0, 1, 2].map(at => fades.getW(at) > 0), [false, false, true], "models on other floors fade");
furnished.emphasise(undefined);

// Everything a model holds goes with it.
const holds = () => furnished.meshes.filter(m => m.geometry.attributes.fade).flatMap(m => [m.geometry, m.material]);
let textures = 0;
mirror.material.map = { isTexture: true, dispose: () => textures++ };
let held = holds();
assert.equal(held.length, 6);
watch(held);
furnished.show(cells, undefined, null, null, { 1: model("A/late.glb"), 2: model("A/heavy.glb"), 3: model("A/heavy.glb") });
assert.ok(held.every(item => released.has(item)), "a new scene releases geometry and materials");
assert.equal(textures, 1, "and textures");
assert.deepEqual(instances(), unfurnished);
// 600,000 triangles each: the second room would pass the scene's budget.
await answer("A/heavy.glb", sampleGlb({ copies: 300000 }));
assert.deepEqual(instances(), [[false, [0, 2, 3, 4]], [true, [1]]], "a triangle budget");

// The sidebar keeps loaded models while the player walks, and only those in use.
furnished.show(cells, undefined, null, null, { 1: model("A/quad.glb"), 2: model("A/mirror.glb") });
await answer("A/quad.glb", sampleGlb());
await answer("A/mirror.glb", sampleGlb());
const [quad, spare] = [0, 1].map(at => furnished.meshes.find(m =>
  m.geometry.attributes.fade && m.userData.members[0] === at).material);
watch([quad, spare]);
const waiting = asked.length;
furnished.show(cells.slice(0, 3), undefined, null, null, { 3: model("A/quad.glb") }, true);
assert.equal(asked.length, waiting, "a model in use is not fetched again");
assert.deepEqual(instances(), [[false, [0, 1]], [true, [2]]], "and is drawn at once");
assert.ok(!released.has(quad) && released.has(spare), "unused models are released");
furnished.show(cells, undefined, null, null, { 1: model("A/quad.glb") });
assert.ok(released.has(quad), "without keep every model goes");
await answer("A/quad.glb", sampleGlb());

// Where rooms are on the canvas, for symbols drawn over them.
furnished.show(cells, z => z === 0);
furnished.setCamera({ target: [2, 0, 0], distance: 10, tilt: .01, azimuth: 270, roll: 0 });
{
  const spots = furnished.spots(), unit = 300 / Math.tan(MapView.FOV * Math.PI / 360) / 10;
  assert.deepEqual([...spots.keys()], [1, 2, 3, 4], "shown rooms only");
  [[1, -2], [2, 0], [4, 4]].forEach(([id, x]) =>
    [400 + x * unit, 300, unit].forEach((value, i) => near(spots.get(id)[i], value, `spot ${id}`, .2)));
  // Tilted right over, looking north from between rooms.
  furnished.show([room(1, 0, 0, 0), room(2, 0, -50, 0)]);
  furnished.setCamera({ target: [0, 0, 0], distance: 10, tilt: 82, azimuth: 270, roll: 0 });
  assert.deepEqual([...furnished.spots().keys()], [1], "a room behind the camera has no place");
}
furnished.ink("#0a141e");
assert.equal(furnished.inks[0].color.getHexString(), "0a141e");
furnished.show(cells);

// A model that arrives late, or cannot be drawn, changes nothing.
const parse = real.GLTFLoader.prototype.parseAsync;
let parsed = [];
real.GLTFLoader.prototype.parseAsync = async function (...input) {
  const result = await parse.apply(this, input);
  result.scene.traverse(part => { if (part.isMesh) parsed.push(part.geometry, part.material); });
  watch(parsed);
  return result;
};
furnished.show(cells);
await answer("A/late.glb", sampleGlb());
assert.deepEqual(instances(), unfurnished, "a late model is not drawn");
assert.ok(parsed.length === 2 && parsed.every(item => released.has(item)), "and is released");
for (const bad of [Buffer.from("glTF, but no"), sampleGlb({ corner: NaN }), sampleGlb({ nodes: [{}] })]) {
  furnished.show(cells, undefined, null, null, { 1: model("A/bad.glb") });
  console.error = () => {}; // three.js reports the bad positions
  await answer("A/bad.glb", bad);
  console.error = error;
  assert.deepEqual(instances(), unfurnished, "a bad model leaves the plain shape");
}
furnished.show(cells, undefined, null, null, { 1: model("A/quad.glb"), 2: model("A/late.glb") });
await answer("A/quad.glb", sampleGlb());
held = holds();
watch(held);
parsed = [];
furnished.close();
assert.ok(held.length === 2 && held.every(item => released.has(item)), "close releases models");
await answer("A/late.glb", sampleGlb());
assert.equal(furnished.drawn.length, 0, "nothing is drawn after close");
assert.ok(parsed.length === 2 && parsed.every(item => released.has(item)));
real.GLTFLoader.prototype.parseAsync = parse;

// Package shaders. Whether GLSL compiles is atlas-3d-test.mjs's business.
{
  let calm = false, drawn = 0;
  globalThis.matchMedia = () => ({ matches: calm });
  const painted = MapView.open(host, "Area map", { ...events, painted: () => drawn++, model: () => pause(1).then(() => new Uint8Array(sampleGlb()).buffer) });
  const sea = "void room(){/* $& $' $` */}", fire = "void room(){/* fire */}";
  const rows = Array.from({ length: 6 }, (_, i) => room(i + 1, i + 3, 0, i === 5 ? 1 : 0));
  const paints = () => painted.meshes.map(m => [!!m.geometry.attributes.look, !!m.geometry.attributes.fade, [...m.userData.members]]);
  painted.show(rows, undefined, { 3: { opacity: .5 } }, null, { 5: model("A/quad.glb") });
  await pause(30);
  const shaders = {
    1: { source: sea, speed: 0 }, 2: { source: sea, speed: 0 }, 3: { source: sea, speed: 0 },
    5: { source: sea, speed: 0 }, 6: { source: sea, speed: 0 }, 99: { source: sea, speed: 0 },
  };
  painted.shade(shaders);
  assert.deepEqual(paints(), [
    [true, true, [0, 1, 5]], [true, true, [2]], [true, false, [3]], [false, true, [4]],
  ], "one mesh per shader and kind of paint; a model keeps its room");
  assert.ok(painted.meshes[1].material.transparent && !painted.meshes[0].material.transparent, "opacity still counts");

  // The package's text goes in as it is, ahead of three.js's own main().
  const material = painted.meshes[0].material;
  const compiled = { uniforms: {}, vertexShader: "", fragmentShader: "void main() {\n}" };
  material.onBeforeCompile(compiled);
  assert.ok(compiled.fragmentShader.includes("\n" + sea + "\n"));
  assert.ok(compiled.fragmentShader.indexOf(sea) < compiled.fragmentShader.indexOf("void main()"));
  assert.deepEqual(compiled.uniforms.mistOrigin.value.toArray(), list(painted.data.origin), "shaders see map places");
  // three.js would otherwise reuse the first shader's program for the second.
  painted.shade({ 1: { source: sea, speed: 0 }, 2: { source: fire, speed: 0 } });
  assert.deepEqual(paints().slice(0, 2), [[true, true, [0]], [true, true, [1]]], "each shader has its own mesh");
  assert.notEqual(...painted.meshes.slice(0, 2).map(m => m.material.customProgramCacheKey()));
  painted.shade(shaders);

  // Floors fade after the shader, so the room's own color stays whole.
  painted.emphasise(0);
  const [first] = painted.meshes, whole = new real.Color(), other = new real.Color();
  first.getColorAt(0, whole);
  first.getColorAt(2, other);
  assert.ok(whole.equals(other));
  assert.deepEqual([0, 1, 2].map(at => first.geometry.attributes.fade.getW(at) > 0), [false, false, true]);
  painted.emphasise(undefined);

  // Still shaders draw once. Moving ones draw at about 30 a second and leave
  // pins and listeners alone.
  const renders = () => calls.filter(c => c === "render").length;
  flush(1000);
  assert.equal(frames.length, 0, "a still shader has no loop");
  painted.shade({ 1: { source: sea, speed: 2 }, 2: { source: sea, speed: 0 } });
  const start = renders();
  drawn = 0;
  flush(2000);
  const clock = painted.meshes.map(m => {
    const probe = { uniforms: {}, vertexShader: "", fragmentShader: "" };
    m.material.onBeforeCompile(probe);
    return probe.uniforms.mistTime;
  });
  assert.deepEqual(clock.slice(0, 3).map(time => time?.value), [4, 0, undefined], "time runs at each shader's speed");
  assert.deepEqual([renders() - start, drawn, frames.length], [1, 1, 1]);
  flush(2016);
  assert.equal(renders() - start, 1, "frames that come too soon are skipped");
  flush(2033);
  assert.deepEqual([renders() - start, drawn, clock[0].value], [2, 1, 4.066]);
  painted.mark(1);
  flush(2034);
  assert.deepEqual([renders() - start, drawn], [3, 2], "a change does not wait");
  calm = true;
  flush(3000);
  assert.deepEqual([frames.length, clock[0].value], [0, 4.068], "reduced motion holds time still");
  calm = false;

  // A shader that does not compile leaves its rooms plain, for good.
  const fail = text => {
    console.error = () => {};
    painted.renderer.debug.onShaderError({ getShaderSource: () => text, getProgramInfoLog: () => "" }, {}, {}, {});
    console.error = error;
  };
  const broken = { 1: { source: sea, speed: 1 }, 2: { source: fire, speed: 0 } };
  const shaded = () => painted.meshes.filter(m => m.geometry.attributes.look && m.geometry.attributes.fade).map(m => [...m.userData.members]);
  painted.shade(broken);
  fail("three.js's own");
  assert.deepEqual(shaded(), [[0], [1]]);
  flush(4000);
  assert.deepEqual(shaded(), [[0], [1]], "another program's error is not a package's");
  painted.shade(broken);
  painted.renderer.onRender = () => { painted.renderer.onRender = null; fail("// package shader\n" + sea + "\n// end of package shader\n"); };
  flush(5000);
  assert.deepEqual(shaded(), [[1]]);
  assert.equal(frames.length, 1, "drawn again without it");
  flush(6000);
  assert.equal(frames.length, 0);
  painted.shade(broken);
  assert.deepEqual(shaded(), [[1]], "and not tried again");
  painted.renderer.onRender = () => { painted.renderer.onRender = null; fail("// package shader\nrewritten"); };
  flush(7000);
  assert.deepEqual(shaded(), [], "a rewritten one cannot be told apart, so all go");

  // A new scene has no shaders, and each paint is released.
  const third = "void room(){}";
  painted.shade({ 1: { source: third, speed: 0 } });
  let paint = [painted.meshes[0].material];
  watch(paint);
  painted.show(rows);
  assert.deepEqual([shaded(), released.has(paint[0])], [[], true]);
  painted.shade({ 1: { source: third, speed: 1 } });
  paint = [painted.meshes[0].material];
  watch(paint);
  flush(8000);
  painted.close();
  assert.ok(released.has(paint[0]), "close releases paints");
  assert.equal(frames.filter(Boolean).length, 0, "and stops the loop");
  frames.length = 0;
}

const second = MapView.open(host, "Area map", events);
second.canvas.listeners.webglcontextlost();
assert.deepEqual([fallbacks, elements.length], [2, 0], "lost context closes and falls back");

// Pins: what a lens leaves out, and lines that run past the camera.
{
  const above = MapPins.floor(4, 1, 100, 50, 20);
  assert.deepEqual(above.at([4, 2, 3, 1]), [140, -10, 20]);
  assert.equal(above.at([5, 2, 3, 1]), undefined, "another area");
  assert.equal(above.at([4, 2, 3, 0]), undefined, "another floor");
  assert.equal(above.line([4, 0, 0, 1], [4, 0, 0, 0]), undefined, "a line needs both ends");
  assert.equal(MapPins.floor(4, undefined, 0, 0, 1).at([4, 0, 0, 0]), undefined, "no survey");

  // Ten units south of the origin, looking north. 400 by 200 pixels.
  const camera = new real.PerspectiveCamera(MapView.FOV, 2);
  camera.up.set(0, 0, 1);
  camera.position.set(0, -10, 0);
  camera.lookAt(0, 0, 0);
  camera.updateMatrixWorld();
  const seen = MapView.lens(camera, [5, 6, 0], 4, 400, 200);
  const unit = 100 / Math.tan(MapView.FOV * Math.PI / 360) / 10;
  const same = (actual, expected, message) =>
    expected.forEach((value, i) => near(actual[i], value, message, 1e-6));
  same(seen.at([4, 5, 6, 0]), [200, 100, unit], "the scene's origin");
  same(seen.at([4, 6, 6, 2]), [200 + unit, 100 - 3 * unit, unit], "right and two floors up");
  same(seen.at([4, 5, 16, 0]), [200, 100, unit / 2], "twice as far is half the size");
  assert.equal(seen.at([4, 5, -14, 0]), undefined, "behind the camera");
  assert.equal(seen.at([3, 5, 6, 0]), undefined, "another area in 3D");
  assert.equal(seen.line([4, 5, -14, 0], [4, 6, -15, 0]), undefined, "a line behind the camera");
  assert.equal(seen.line([4, 5, 6, 0], [3, 5, 6, 0]), undefined);
  const [front, cut] = seen.line([4, 5, 6, 0], [4, 7, -14, 0]);
  same(front, [200, 100, unit], "the visible end");
  assert.ok(cut.every(Number.isFinite) && cut[0] > 400, "leaves the canvas on the right, not mirrored");
  const back = seen.line([4, 7, -14, 0], [4, 5, 6, 0]);
  assert.deepEqual(back, [cut, front], "either direction");

  const calls = [];
  const ctx = new Proxy({}, {
    get: (_, name) => (...args) => calls.push([name, ...args]),
    set: (_, name, value) => (calls.push([name, value]), true),
  });
  const only = names => calls.filter(([name]) => names.includes(name));
  const spot = (x, z = 1) => [4, x, 0, z];
  const paint = overlay => { calls.length = 0; MapPins.paint(ctx, overlay, above); };
  paint(null);
  assert.equal(calls.length, 0);
  const path = points => ({ markers: [], paths: [{ color: "#010203ff", width: 6, points }] });
  paint(path([spot(0), spot(1), spot(2), null, spot(3), spot(4), spot(5, 0), spot(6), spot(7)]));
  assert.deepEqual(only(["moveTo", "lineTo"]), [
    ["moveTo", 100, 50], ["lineTo", 120, 50], ["lineTo", 140, 50],
    ["moveTo", 160, 50], ["lineTo", 180, 50],
    ["moveTo", 220, 50], ["lineTo", 240, 50],
  ], "a gap or a hidden end breaks the path");
  assert.equal(only(["stroke"]).length, 1, "one stroke per path");
  assert.deepEqual(only(["lineWidth"]), [["lineWidth", 6]]);
  const marker = (label, x, z) => ({ area: 4, x, y: 0, z, color: "#fff", size: 1, label });
  paint({ paths: [], markers: [marker("Shop", 1, 1), marker("Cellar", 1, 0), marker("", 2, 1)] });
  assert.deepEqual(only(["fillText"]), [["fillText", "Shop", 120, 18]]);
  assert.equal(only(["arc"]).length, 2);
  const depth = { at: s => [0, 0, s[1]], line: () => undefined };
  calls.length = 0;
  MapPins.paint(ctx, { paths: [], markers: [marker("near", 9, 1), marker("far", 1, 1)] }, depth);
  assert.deepEqual(only(["fillText"]).map(c => c[1]), ["far", "near"], "nearer pins on top");
}

// The largest survey.
const big = Array.from({ length: 8192 }, (_, i) => {
  const x = i % 64, y = Math.floor(i / 64) % 64, z = Math.floor(i / 4096) - 1;
  return room(i + 1, x, y, z, [["e", i + 2, 1], ["n", i + 65, 1], ["w", i, 1], ["s", i - 63, 1]]);
});
let start = performance.now();
const huge = MapView.layout(big);
const laid = performance.now() - start;
assert.equal(huge.ids.length, 8192);
assert.ok(finite(huge));
const third = MapView.open(host, "Area map", events);
start = performance.now();
third.show(big);
third.fit();
const built = performance.now() - start;
third.aim();
const target = new real.Vector3(...huge.positions.slice(-3)).project(third.camera);
picked = [];
start = performance.now();
third.pick((target.x + 1) * 400, (1 - target.y) * 300);
const pickTime = performance.now() - start;
assert.deepEqual(picked, [8192]);
third.close();
console.log(`map3d ok: 8192 rooms, layout ${laid.toFixed(1)} ms, meshes ${built.toFixed(1)} ms, pick ${pickTime.toFixed(1)} ms`);
