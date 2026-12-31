// The color correction: its numbers, and where the page uses it and where it does not.
// Build the Rust binary first. Set CHROMIUM to a local executable, SHOTS to a folder to keep screenshots.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

async function until(predicate, what) {
  for (let i = 0; i < 160; i++) {
    if (await predicate()) return;
    await pause(50);
  }
  throw Error("Timed out: " + what);
}

// What each eye sees, kept apart from the page's own numbers. Machado, Oliveira and Fernandes (2009) is a second
// opinion for red-green: the page only knows Viénot (1999) and Brettel (1997).
const apply = (rows, c) => rows.map(row => Math.min(1, Math.max(0, row[0] * c[0] + row[1] * c[1] + row[2] * c[2])));
const eyes = {
  normal: c => c,
  protan: c => apply([[.11238, .88762, 0], [.11238, .88762, 0], [.00401, -.00401, 1]], c),
  deutan: c => apply([[.29275, .70725, 0], [.29275, .70725, 0], [-.02234, .02234, 1]], c),
  tritan: c => apply(.03901 * c[0] - .02788 * c[1] - .01113 * c[2] >= 0
    ? [[1.01277, .13548, -.14826], [-.01243, .86812, .14431], [.07589, .805, .11911]]
    : [[.93678, .18979, -.12657], [.06154, .81526, .1232], [-.37562, 1.12767, .24796]], c),
  machadoProtan: c => apply([[.152286, 1.052583, -.204868], [.114503, .786281, .099216], [-.003882, -.048116, 1.051998]], c),
  machadoDeutan: c => apply([[.367322, .860646, -.227968], [.280085, .672501, .047413], [-.01182, .04294, .968881]], c),
};
const linear = color => (color.startsWith("#") ? [1, 3, 5].map(i => parseInt(color.slice(i, i + 2), 16)) : color.match(/[\d.]+/g).slice(0, 3).map(Number))
  .map(v => v / 255).map(v => v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4);
function lab([r, g, b]) {
  const f = t => t > 216 / 24389 ? Math.cbrt(t) : (24389 / 27 * t + 16) / 116;
  const x = f((.4124564 * r + .3575761 * g + .1804375 * b) / .95047), y = f(.2126729 * r + .7151522 * g + .072175 * b),
    z = f((.0193339 * r + .119192 * g + .9503041 * b) / 1.08883);
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}
function ciede2000([L1, a1, b1], [L2, a2, b2]) {
  const rad = Math.PI / 180, far = 25 ** 7;
  const mean = ((Math.hypot(a1, b1) + Math.hypot(a2, b2)) / 2) ** 7, G = 1.5 - .5 * Math.sqrt(mean / (mean + far));
  a1 *= G; a2 *= G;
  const c1 = Math.hypot(a1, b1), c2 = Math.hypot(a2, b2), hue = (a, b) => (Math.atan2(b, a) / rad + 360) % 360;
  const h1 = hue(a1, b1), h2 = hue(a2, b2), grey = !c1 || !c2;
  const turn = grey ? 0 : ((h2 - h1 + 540) % 360) - 180;
  const dL = L2 - L1, dC = c2 - c1, dH = 2 * Math.sqrt(c1 * c2) * Math.sin(turn * rad / 2), L = (L1 + L2) / 2, C = (c1 + c2) / 2;
  const h = grey ? h1 + h2 : Math.abs(h1 - h2) <= 180 ? (h1 + h2) / 2 : (h1 + h2 + (h1 + h2 < 360 ? 360 : -360)) / 2;
  const T = 1 - .17 * Math.cos((h - 30) * rad) + .24 * Math.cos(2 * h * rad) + .32 * Math.cos((3 * h + 6) * rad) - .2 * Math.cos((4 * h - 63) * rad);
  const l = dL / (1 + .015 * (L - 50) ** 2 / Math.sqrt(20 + (L - 50) ** 2)), c = dC / (1 + .045 * C), H = dH / (1 + .015 * C * T);
  const twist = -2 * Math.sqrt(C ** 7 / (C ** 7 + far)) * Math.sin(60 * rad * Math.exp(-(((h - 275) / 25) ** 2)));
  return Math.sqrt(l * l + c * c + H * H + twist * c * H);
}
// From the published test data of Sharma, Wu and Dalal (2005).
for (const [a, b, wanted] of [[[50, 2.6772, -79.7751], [50, 0, -82.7485], 2.0425], [[50, 2.5, 0], [73, 25, -18], 27.1492], [[2.0776, .0795, -1.135], [.9033, -.0636, -.5514], .9082]])
  assert(Math.abs(ciede2000(a, b) - wanted) < 1e-4);
const apart = (a, b, eye) => ciede2000(lab(eyes[eye](linear(a))), lab(eyes[eye](linear(b))));
const light = c => .2126 * c[0] + .7152 * c[1] + .0722 * c[2];
function contrast(a, b, eye = "normal") {
  const [x, y] = [a, b].map(color => light(eyes[eye](linear(color))) + .05);
  return Math.max(x, y) / Math.min(x, y);
}
const kinds = ["protan", "deutan", "tritan"];
const names = ["", "bright "].flatMap(bright => ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"].map(name => bright + name));

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-vision-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "vision.lua");
  fs.writeFileSync(script, `
    setBorderRight(300)
    createMiniConsole("mine",820,10,280,80)
    cecho("mine","<red>script red")
    openUserWindow("window")
    cecho("window","<green>window green")
    createLabel("bar",820,100,200,30,true)
    setLabelStyleSheet("bar","background-color:#ff0000;color:#00ff00;")
    echo("bar","label")
    local a=addAreaName("Harbour")
    for id=1,2 do addRoom(id); setRoomArea(id,a); setRoomCoordinates(id,id-1,0,0); setRoomEnv(id,270) end
    setCustomEnvColor(270,200,40,40,255)
    setExit(1,2,"east"); setExit(2,1,"west"); setDoor(1,"e",3)
    centerview(1)
    tempRegexTrigger("^Alarm",function()
      selectString("Alarm",1)
      local r,g,b=getFgColor()
      send("color "..r.." "..g.." "..b)
      cecho("mine","\\n<red>later red") cecho("window","\\n<green>later green")
    end)
    registerAnonymousEventHandler("sysSettingChanged",function(_,key,value)
      if key~="colorVision" then return end
      local c=mistVisionColors()
      send(table.concat({"vision",value,getConfig(key),c.good,c.warning,c.bad,c.info,c.neutral}," "))
    end)
  `);
  let socket, received = "", diagnostics = "";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString("latin1"));
    peer.write(Buffer.from([255, 251, 201]));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    { stdio: ["ignore", "ignore", "pipe"] });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics), "the client");
  const context = await browser.newContext({ viewport: { width: 1280, height: 860 }, colorScheme: "dark" });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const shot = async name => process.env.SHOTS && await page.screenshot({ path: path.join(process.env.SHOTS, name + ".png") });

  // Its numbers, for the basic 16 on both themes.
  const basic = (kind, light, strength = 1) => page.evaluate(([kind, light, strength]) => {
    const view = { fg: "#c0c0c0", bg: light ? "#ffffff" : "#000000", light, ansi: [] };
    return Preferences.ansi.map(fg => {
      const run = { fg, bg: "#000000", defaultBg: true }, before = ColorVision.normal(run, view);
      return [before, ColorVision.text(run, view, kind, strength).fg ?? before];
    });
  }, [kind, light, strength]);
  for (const kind of kinds) for (const isLight of [false, true]) {
    const where = kind + (isLight ? " on white" : " on black"), colors = await basic(kind, isLight);
    let mixed = 0, still = 0;
    for (let a = 0; a < 16; a++) for (let b = a + 1; b < 16; b++) {
      const before = apart(colors[a][0], colors[b][0], kind), after = apart(colors[a][1], colors[b][1], kind);
      const what = `${where}: ${names[a]} and ${names[b]}, ${before.toFixed(1)} to ${after.toFixed(1)}`;
      const greys = [0, 7, 8, 15].includes(a) && [0, 7, 8, 15].includes(b);
      if (greys) { assert(Math.abs(before - after) < .1, what); continue; }
      if (before < 10) { mixed++; if (after < 10) still++; assert(after > before + 2, what); }
      if (before >= 12) assert(after >= 10, what);
    }
    assert(mixed >= 5 && still <= 1, `${where}: ${mixed} pairs too close before, ${still} after`);
    const bg = isLight ? "#ffffff" : "#000000";
    for (const [before, after] of colors) {
      const wanted = Math.min(4.5, contrast(before, bg)) - .05;
      assert(contrast(after, bg) >= wanted && contrast(after, bg, kind) >= wanted, `${where}: ${before} to ${after}`);
    }
    // Half the strength is on the way there.
    const half = await basic(kind, isLight, .5);
    assert(half.some(([before, after], i) => after !== before && after !== colors[i][1]));
  }
  // The usual pairs as games send them, also seen through the other simulation.
  const pairs = {
    protan: [["red", "green", 1, 2], ["green", "yellow", 2, 3], ["red", "black", 1, 0], ["blue", "magenta", 4, 5], ["bright red", "bright green", 9, 10]],
    deutan: [["red", "green", 1, 2], ["green", "yellow", 2, 3], ["blue", "magenta", 4, 5], ["bright green", "bright yellow", 10, 11]],
  };
  for (const [kind, list] of Object.entries(pairs)) {
    const colors = await basic(kind, false);
    for (const [a, b, i, k] of list) for (const eye of [kind, "machado" + kind[0].toUpperCase() + kind.slice(1)]) {
      const after = apart(colors[i][1], colors[k][1], eye);
      assert(after >= 12, `${eye}: ${a} and ${b}, ${apart(colors[i][0], colors[k][0], eye).toFixed(1)} to ${after.toFixed(1)}`);
    }
  }
  // Every other color, by the 216 of the usual cube.
  const steps = ["00", "5f", "87", "af", "d7", "ff"], cube = steps.flatMap(r => steps.flatMap(g => steps.map(b => "#" + r + g + b)));
  for (const kind of kinds) {
    const shifted = await page.evaluate(([cube, kind]) => cube.map(color => ColorVision.shift(color, kind, 1)), [cube, kind]);
    let mixed = 0, better = 0, clear = 0, worse = 0, same = 0;
    for (let a = 0; a < 216; a++) for (let b = a + 1; b < 216; b++) {
      const before = apart(cube[a], cube[b], kind), after = apart(shifted[a], shifted[b], kind);
      if (before < 10 && apart(cube[a], cube[b], "normal") > 20) { mixed++; if (after >= 10) better++; }
      if (before >= 10) { clear++; if (after < before / 2 && after < 8) worse++; }
      if (shifted[a] === shifted[b]) same++;
    }
    console.log(`${kind}: ${better} of ${mixed} mixed-up pairs told apart, ${worse} of ${clear} clear ones too close`);
    assert(better >= mixed * .4 && worse <= clear * .012 && !same, `${kind}: ${better}/${mixed}, ${worse}/${clear}, ${same}`);
    // Greys stay, and text reads on any background.
    assert.deepEqual(cube.filter((color, i) => /^#(..)\1\1$/.test(color) && shifted[i] !== color), []);
    const some = cube.filter((_, i) => i % 7 === 0);
    const texts = await page.evaluate(([some, kind]) => some.flatMap(bg => some.map(fg => {
      const {fg: to, bg: under} = ColorVision.text({ fg, bg }, { fg: "#dce7e9", bg: "#000000", light: false, ansi: [] }, kind, 1);
      return [fg, bg, to, under];
    })), [some, kind]);
    for (const [fg, bg, to, under] of texts) {
      if (fg === bg) { assert.equal(to, under, "hidden text stays hidden"); continue; }
      const wanted = Math.min(4.5, contrast(fg, bg)) - .1;
      // Some backgrounds in the middle allow no more than black or white text does.
      const best = Math.max(...["#000000", "#ffffff"].map(end => Math.min(contrast(end, under), contrast(end, under, kind)))) - .1;
      const got = Math.min(contrast(to, under), contrast(to, under, kind));
      assert(got >= Math.min(wanted, best), `${kind}: ${fg} on ${bg} became ${to} on ${under}, ${got}`);
    }
  }

  // The same on a console of a color that the correction changes.
  const hidden = await page.evaluate(() => ColorVision.text({ fg: "#ff0000", bg: "#000000", defaultBg: true },
    { fg: "#ffffff", bg: "#ff0000", light: false, ansi: [] }, "deutan", 1).fg);
  assert.equal(hidden, "#ff0000");

  // The page, first without a correction.
  const gmcp = (name, body) => socket.write(Buffer.concat([Buffer.from([255, 250, 201]),
    Buffer.from(name + " " + JSON.stringify(body)), Buffer.from([255, 240])]));
  const sgr = (codes, text) => `\x1b[${codes}m${text}\x1b[0m`;
  const lines = [sgr(31, "Alarm") + " " + sgr(32, "fine") + " " + sgr("31;44", "banner") + " " + sgr("37;41", "white on red"),
    sgr("38;5;130", "indexed") + " " + sgr("38;2;200;60;60", "exact") + " " + sgr("48;2;0;95;0", "ground") + " plain",
    sgr("30;40", "hidden") + " " + sgr("38;2;90;90;90", "grey")];
  socket.write(lines.join("\r\n") + "\r\n");
  gmcp("Comm.Channel.Text", { channel: "newbie", talker: "Ada", text: sgr(31, "chat red") + " " + sgr(32, "chat green") });
  gmcp("Char.Vitals", { hp: 50, maxhp: 100, mana: 20, maxmana: 40 });
  const chat = page.locator('#panels .userwindow[data-name="mist-chat"]');
  await chat.waitFor();
  await page.locator("#vitals .track").first().waitFor({ state: "attached" });
  const looks = () => page.evaluate(() => {
    const at = {};
    for (const node of document.querySelectorAll("#log span,#panels .miniconsole span,#widgets .miniconsole span")) if (node.textContent.trim() && !node.children.length) {
      const css = getComputedStyle(node);
      at[node.textContent.trim()] = [css.color, css.backgroundColor];
    }
    for (const node of document.querySelectorAll(".label")) if (node.textContent === "label") at.label = [getComputedStyle(node).color, getComputedStyle(node).backgroundColor];
    at.bars = [...document.querySelectorAll("#vitals .track div")].map(bar => getComputedStyle(bar).backgroundColor);
    at.live = [getComputedStyle(document.querySelector("#status")).color];
    at.html = document.querySelector("#log").innerHTML.replace(/ data-row="[^"]*"/g, "");
    return at;
  });
  await until(async () => (await looks())["window green"], "the script window");
  const before = await looks();
  assert(before["script red"] && before.label && before["chat red"], Object.keys(before).join());
  assert(!/seen/.test(before.html), "nothing is added while it is off");
  await until(() => /color 128 0 0/.test(received), "the trigger");
  // The door and the room of the drawn map.
  const inks = () => page.evaluate(async () => {
    const used = new Set, proto = CanvasRenderingContext2D.prototype, {stroke, fill} = proto;
    proto.stroke = function(...a) { used.add(this.strokeStyle); return stroke.apply(this, a); };
    proto.fill = function(...a) { used.add(this.fillStyle); return fill.apply(this, a); };
    try { drawMap(); } finally { Object.assign(proto, {stroke, fill}); }
    return [...used];
  });
  await page.evaluate(() => { if (document.querySelector("#side").hidden) document.querySelector("#toggle").click(); });
  assert((await inks()).includes("#ff8585"), (await inks()).join());

  // Preferences show the difference before saving.
  const open = async () => {
    await page.evaluate(() => { document.querySelector("#display-open").click(); });
    await page.locator('#pref-nav button[aria-controls="settings-appearance"]').click();
  };
  const save = async () => {
    await page.click("#display-save");
    await page.locator("#display").waitFor({ state: "hidden" });
  };
  await open();
  const samples = () => page.locator("#vision-samples pre").evaluateAll(boxes => boxes.map(box =>
    [...box.querySelectorAll("span")].map(span => getComputedStyle(span).color + getComputedStyle(span).backgroundColor).join()));
  let [plain, seen] = await samples();
  assert.equal(plain, seen);
  assert(await page.locator('[name="colorVisionStrength"]').isDisabled());
  await page.locator('[name="colorVision"]').selectOption("deutan");
  [plain, seen] = await samples();
  assert.notEqual(plain, seen);
  await page.locator('[name="colorVisionStrength"]').fill("50");
  assert.equal(await page.locator("#vision-strength").textContent(), "50%");
  assert.notEqual((await samples())[1], seen, "the strength shows");
  assert.equal((await samples())[0], plain);
  await page.locator('[name="colorVisionStrength"]').fill("100");
  await page.locator("#vision-samples").scrollIntoViewIfNeeded();
  await shot("vision-preferences");

  // Read an older part of the log while the setting changes.
  await page.keyboard.press("Escape");
  await page.locator("#display").waitFor({ state: "hidden" });
  for (let i = 0; i < 80; i++) socket.write(`Line ${i} ${sgr(31, "row" + i)}\r\n`);
  await until(async () => (await page.locator("#log").textContent()).includes("row79"), "the lines");
  await page.locator("#log").evaluate(log => { log.scrollTop = 0; });
  await page.locator("#latest").waitFor();
  socket.write("Arrived while reading.\r\n");
  await pause(300);
  await open();
  await page.locator('[name="colorVision"]').selectOption("deutan");
  await save();
  await until(() => /vision deutan/.test(received), "the event");
  const after = await looks();
  assert(!(await page.locator("#log").textContent()).includes("Arrived"), "the log stays where the player reads");
  for (const text of ["Alarm", "fine", "banner", "white on red", "indexed", "exact", "ground", "row0", "chat red", "chat green"])
    assert.notDeepEqual(after[text], before[text] ?? ["rgb(253, 137, 134)", "rgba(0, 0, 0, 0)"], text);
  assert.notEqual(after.ground[1], before.ground[1], "explicit backgrounds too");
  assert.equal(after.Alarm[0], after["chat red"][0]);
  assert.equal(after.hidden[0], "rgb(0, 0, 0)");
  for (const text of ["plain", "grey", "script red", "window green", "label"]) assert.deepEqual(after[text], before[text], text);
  assert.notDeepEqual(after.bars, before.bars);
  assert.notDeepEqual(after.live, before.live);
  assert(apart(after.Alarm[0], after.fine[0], "deutan") > 2 * apart(before.Alarm[0], before.fine[0], "deutan"));
  const drawn = await inks();
  assert(!drawn.includes("#ff8585") && drawn.includes("#f47461"), drawn.join());
  assert(drawn.includes("#c82828"), "the color of a room is the map's: " + drawn.join());
  const heard = received.match(/vision deutan .*/)[0].trim().split(" ").slice(2);
  assert.equal(heard[0], "deutan");
  await shot("vision-deutan");

  // Copies carry the colors of the game.
  await page.evaluate(() => {
    window.rich = "";
    navigator.clipboard.writeText = async text => { window.rich = text; };
  });
  const select = () => page.evaluate(() => {
    const cell = [...document.querySelectorAll("#log span")].find(span => span.textContent === "exact");
    getSelection().selectAllChildren(cell);
    return cell.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
  });
  await select();
  await page.getByRole("menuitem", { name: "Copy as HTML", exact: true }).click();
  assert.match(await page.evaluate(() => window.rich), /rgb\(200, 60, 60\)/);
  await select();
  await page.keyboard.press("Escape");
  const native = page.evaluate(() => new Promise(done => {
    const box = document.createElement("div");
    box.contentEditable = "true";
    document.body.append(box);
    getSelection().selectAllChildren([...document.querySelectorAll("#log span")].find(span => span.textContent === "exact"));
    document.execCommand("copy");
    box.addEventListener("paste", event => { done(event.clipboardData.getData("text/html")); event.preventDefault(); box.remove(); });
    box.focus();
  }));
  await pause(200);
  await page.keyboard.press("Control+V");
  assert.match(await native, /rgb\(200, 60, 60\)/, "the browser's own copy");
  await until(async () => (await looks()).exact[0] === after.exact[0], "the shift after a copy");
  await page.evaluate(() => getSelection().removeAllRanges());

  // Scripts and triggers still see the game's color.
  received = "";
  socket.write(sgr(31, "Alarm") + " again\r\n");
  await until(() => /color 128 0 0/.test(received), "the trigger with a correction");
  // So does what a script writes to its own windows now.
  await until(async () => (await page.locator(".miniconsole span", { hasText: "later" }).count()) === 4, "new text in the windows of the script");
  const later = await looks();
  assert.deepEqual([later["later red"], later["later green"]], [before["script red"], before["window green"]]);
  await page.locator("#latest").click();
  await until(async () => (await page.locator("#log").textContent()).includes("Alarm again"), "the end of the log");

  // A color the player chose stays exactly that one.
  await open();
  await page.locator("#ansi-1").evaluate(input => { input.value = "#ab5421"; input.dispatchEvent(new Event("input", { bubbles: true })); });
  await save();
  await until(async () => (await looks()).Alarm[0] === "rgb(171, 84, 33)", "the chosen red");
  assert.equal((await looks())["chat red"][0], "rgb(171, 84, 33)");
  await open();
  await page.click("#reset-ansi");
  // Light, and another kind.
  await page.locator('[name="theme"]').selectOption("light");
  await page.locator('[name="colorVision"]').selectOption("tritan");
  received = "";
  await save();
  await until(() => /vision tritan/.test(received), "the second event");
  await until(async () => (await looks()).Alarm[0] === "rgb(108, 4, 19)", "the red for a light console");
  await shot("vision-tritan-light");

  // What packages get stays apart too, and shows on black.
  const named = { deutan: heard.slice(1), tritan: received.match(/vision tritan .*/)[0].trim().split(" ").slice(3) };
  await open();
  await page.locator('[name="theme"]').selectOption("dark");
  await page.locator('[name="colorVision"]').selectOption("protan");
  received = "";
  await save();
  await until(() => /vision protan/.test(received), "the third event");
  named.protan = received.match(/vision protan .*/)[0].trim().split(" ").slice(3);
  for (const kind of kinds) for (const eye of [kind, "normal"]) named[kind].forEach((a, i) => {
    assert(contrast(a, "#000000") >= 4, a);
    for (const b of named[kind].slice(i + 1)) assert(apart(a, b, eye) >= 20, `${eye}: ${a} and ${b}, ${apart(a, b, eye)}`);
  });

  // The chat panel in a window of its own is shifted too, and follows a change.
  const [popup] = await Promise.all([page.waitForEvent("popup"), chat.locator(".panel-bar select").selectOption("own")]);
  popup.on("pageerror", error => errors.push(error));
  const outside = popup.locator('#panels .userwindow[data-name="mist-chat"]');
  const red = () => outside.locator("span", { hasText: /^chat red$/ }).evaluate(node => getComputedStyle(node).color);
  await outside.waitFor();
  await until(async () => await red() === (await looks()).Alarm[0], "the shift in a window of its own");
  assert.notEqual(await red(), before["chat red"][0]);
  for (const kind of ["off", "protan"]) {
    await open();
    await page.locator('[name="colorVision"]').selectOption(kind);
    await save();
    await until(async () => (await red() === before["chat red"][0]) === (kind === "off"), kind + " in a window of its own");
  }
  await popup.close();
  await chat.waitFor();

  // The other one is as fast: the same flood of colors, drawn with and without it.
  const flood = kind => page.evaluate(kind => {
    const view = { fg: "#dce7e9", bg: "#000000", light: false, ansi: [] };
    const hex = n => "#" + (n * 2654435761 >>> 8).toString(16).padStart(6, "0");
    const log = document.createElement("div");
    document.body.append(log);
    ColorVision.use(kind, 100, view, view);
    const page = at => Array.from({ length: 200 }, (_, row) => Array.from({ length: 6 }, (_, i) => ({ text: "word" + at + row + i + " ",
      fg: i % 2 ? Preferences.ansi[(row + i) % 16] : hex((row * 6 + i) % 256), bg: "#000000", defaultBg: true, bold: false, italic: false })));
    const pages = Array.from({ length: 60 }, (_, at) => page(at)), times = [];
    for (const lines of pages) {
      const from = performance.now();
      drawRows(log, lines, 0);
      log.offsetHeight;
      times.push(performance.now() - from);
    }
    log.remove();
    return times.sort((a, b) => a - b)[30];
  }, kind);
  await flood();
  const off = await flood(), on = await flood("deutan"), again = await flood();
  console.log(`200 rows of 6 colors: ${off.toFixed(1)} and ${again.toFixed(1)} ms without, ${on.toFixed(1)} ms with it`);
  const first = await page.evaluate(() => {
    const from = performance.now();
    for (let i = 0; i < 2000; i++) ColorVision.text({ fg: "#" + (i * 7919 % 16777216).toString(16).padStart(6, "0"), bg: "#102030" }, { fg: "#dce7e9", bg: "#000000", light: false, ansi: [] }, "deutan", 1);
    return (performance.now() - from) / 2000;
  });
  console.log(`A new color takes ${(first * 1000).toFixed(0)} microseconds`);
  assert(on < Math.max(off, again) * 2 + 2, "fast enough for scrolling");

  // Off again leaves nothing behind.
  await page.goto("about:blank");
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.locator("#display-open").waitFor({ state: "attached" });
  await until(async () => (await looks()).Alarm, "the page again");
  assert.equal(await page.evaluate(() => document.documentElement.dataset.colorVision), "protan", "saved with the profile");
  await open();
  await page.locator('[name="colorVision"]').selectOption("off");
  await save();
  await until(async () => (await looks()).Alarm[0] === before.Alarm[0], "the normal color");
  const last = await looks();
  assert(!/seen/.test(last.html));
  assert.deepEqual([last.bars, last.live, last["chat red"]], [before.bars, before.live, before["chat red"]]);
  const saved = JSON.parse(fs.readFileSync(path.join(home, "display.json"), "utf8"));
  assert(!("colorVision" in saved.interface) && !("colorVisionStrength" in saved.interface));
  assert.deepEqual(errors, []);
  console.log("Color vision passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, { recursive: true, force: true });
}
