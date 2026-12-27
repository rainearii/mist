// Chromium counterparts of the 14 class D AProfileStyleSheetReach cases.
// Keep unsupported Qt behavior visible in the report. --strict fails on any gap.
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const label = 'QLabel { font-size: 23pt; qproperty-text: "from the window"; }';
const mini = 'TTextEdit { font-size: 20pt; }';
const ready = 'QLabel[text="ready"] { min-width: 311px; }';
const profile = css => `assert(setProfileStyleSheet([[${css}]]))`;
const panel = css => `assert(setUserWindowStyleSheet("deck", [[${css}]]))`;
const move = (name, parent) => `assert(setWindow("${parent}", "${name}", 0, 0, true))`;
// Each step writes a serial into a separate label in the same snapshot.
// Font expectations use points, dimensions use CSS pixels.
const cases = [
  ["profile labels", [
    [profile("QLabel { font-size: 23pt; min-width: 311px; min-height: 87px; }"),
      {a:{pt:23,w:311,h:87},b:{pt:23,w:311,h:87}}]]],
  ["user window scope", [
    [panel(label), {a:{pt:"base",text:"label text"},b:{pt:23,text:"from the window"}}]]],
  ["mini console text", [
    [profile("TTextEdit { font-size: 21pt; }"), {m:{pt:21},n:{pt:21}}]]],
  ["move mini console", [
    [panel(mini+" TTextEdit { padding: 7px; }")+move("m","deck"), {m:{pt:20,parent:"deck"}}],
    [move("m","main"), {m:{pt:8,parent:"main"}}]]],
  ["move label", [
    [panel(label)+move("a","deck"), {a:{pt:23,text:"from the window",parent:"deck"}}],
    [move("a","main"), {a:{pt:"base",parent:"main"}}]]],
  ["move scroll box", [
    [panel(label+" "+mini)+move("box","deck"), {box:{parent:"deck"},c:{pt:23},p:{pt:20}}],
    [move("box","main"), {box:{parent:"main"},c:{pt:"base"},p:{pt:8}}]]],
  ["ancestor selector", [
    [profile("QDockWidget QLabel { font-size: 23pt; }"), {a:{pt:"base"},b:{pt:23}}]]],
  ["property selector", [
    [profile('QLabel[text="label text"] { font-size: 23pt; }'), {a:{pt:23},b:{pt:23}}]]],
  ["reapply after echo", [
    [profile(ready)+panel(ready), {a:{w:100},b:{w:100}}],
    ['echo("a","ready") echo("b","ready") '+profile(ready)+panel(ready), {a:{w:311},b:{w:311}}]]],
  ["user window descendants", [
    [profile("QDockWidget TTextEdit { font-size: 21pt; }")+
      'assert(setCmdLineStyleSheet("cmd","QMainWindow > QDockWidget > TConsole > QPlainTextEdit { min-height: 80px; }"))',
      {m:{pt:8},n:{pt:21},cmd:{h:80}}]]],
  ["scroll box label", [
    [profile("TScrollBox QLabel { font-size: 23pt; }")+move("a","box"), {a:{pt:23,parent:"box"}}],
    [move("a","main"), {a:{pt:"base",parent:"main"}}]]],
  ["scroll box inputs", [
    [profile("TScrollBox TTextEdit { font-size: 21pt; }")+
      'assert(setCmdLineStyleSheet("cmd","TScrollBox TCommandLine { min-height: 80px; }"))'+
      move("m","box")+move("cmd","box"), {m:{pt:21,parent:"box"},cmd:{h:80,parent:"box"}}],
    [move("m","main")+move("cmd","main")+'resizeWindow("cmd",100,20)', {m:{pt:8},cmd:{h:20}}]]],
  ["main font", [
    ['setFontSize("main",12) '+profile("TMainConsole TTextEdit { font-size: 20pt; }"), {log:{pt:20}}],
    ['setFontSize("main",9)', {log:{pt:20}}],
    [profile(""), {log:{pt:9}}]]],
  ["mini font precedence", [
    [profile("TConsole { font-size: 21pt; }")+panel("QWidget { font-size: 21pt; }")+
      'setMiniConsoleFontSize("m",9) setMiniConsoleFontSize("n",9)', {m:{pt:21},n:{pt:21}}]]],
];

const reset = `
  setProfileStyleSheet("")
  setUserWindowStyleSheet("deck","")
  setCmdLineStyleSheet("cmd","")
  setWindow("main","box",240,20,true)
  setWindow("main","a",0,30,true)
  setWindow("main","m",0,60,true)
  setWindow("deck","cmd",0,160,true)
  echo("a","label text")
  echo("b","label text")
  setMiniConsoleFontSize("m",8)
  setMiniConsoleFontSize("n",8)
  -- As in Qt, a widget grown by min-width keeps its size once the sheet is gone.
  resizeWindow("a",100,20)
  resizeWindow("b",100,20)
`;
const script = `
  assert(openUserWindow("deck",false,false))
  createLabel("stage",0,0,100,20,1)
  createLabel("a",0,30,100,20,1)
  createLabel("deck","b",0,0,100,20,1)
  createMiniConsole("m",0,60,200,100)
  createMiniConsole("deck","n",0,30,200,100)
  createCommandLine("deck","cmd",0,160,100,20)
  createScrollBox("main","box",240,20,300,200)
  createLabel("box","c",0,0,100,20,1)
  echo("c","label text")
  createMiniConsole("box","p",0,30,200,100)
  setMiniConsoleFontSize("p",8)
  ${reset}
  setLabelStyleSheet("stage","font-size: 18pt;")
  echo("stage","start")
`;
let serial = 0;
const steps = cases.flatMap(([name, checks]) => checks.map(([lua, expected], i) => ({
  name, expected, tag:"probe"+(++serial), lua:(i ? "" : reset)+lua
})));
const triggers = steps.map(({tag,lua}) => `
  tempExactMatchTrigger("${tag}", function()
    ${lua}
    echo("stage","${tag}")
  end)
`).join("\n");

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mist-style-"));
const server = net.createServer();
let child, socket;
try {
  const file = path.join(home, "styles.lua");
  fs.writeFileSync(file, script+triggers);
  server.on("connection", peer => {
    socket = peer;
    peer.on("error", () => {});
    peer.resume();
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--script",file],
    {env:{...process.env,HOME:home},stdio:["ignore","ignore","pipe"]});
  let url, diagnostics="";
  child.stderr.on("data", bytes => {
    if (!url) {
      diagnostics += bytes;
      url = diagnostics.match(/Console: (\S+#[0-9a-f]{64})/)?.[1];
    }
  });
  for (let i=0; i<200 && !(socket && url) && child.exitCode===null; i++) await pause(50);
  assert.ok(socket && url,"Loopback console did not start");
  const errors=[];
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(url);
  const stage = tag => page.waitForFunction(t =>
    document.querySelector('.widget[data-name="stage"]')?.textContent === t, tag);
  await stage("start");
  const measure = names => page.evaluate(names => Object.fromEntries(names.map(name => {
    const el = document.querySelector(name==="log" ? "#log" : '.widget[data-name="'+name+'"]');
    if (!el) throw Error("Missing "+name);
    const rect = el.getBoundingClientRect();
    const parent=el.parentElement.closest(".widget")?.dataset.name ?? "main";
    return [name,{pt:Math.round(parseFloat(getComputedStyle(el).fontSize)*.75),text:el.textContent,
      w:rect.width,h:rect.height,parent}];
  })), names);
  const base = await measure(["a","b","c","stage"]);
  assert.equal(base.stage.pt,18,"local style control");
  assert.equal(base.a.text,"label text");
  const gaps = new Set();
  for (const {tag,name,expected} of steps) {
    socket.write(tag+"\n");
    await stage(tag);
    const observed = await measure(Object.keys(expected));
    if (name === "move mini console" || name === "move label") {
      const output = page.locator('.userwindow[data-name="deck"] > .miniconsole');
      assert.equal(await output.evaluate(n => n.style.padding), name === "move mini console" ? "7px" : "");
    }
    for (const [node,props] of Object.entries(expected)) {
      for (const [key,value] of Object.entries(props)) {
        const want = value==="base" ? base[node][key] : value;
        const actual = observed[node][key];
        if (actual!==want) {
          gaps.add(name);
          console.log(`GAP ${name} ${tag}: ${node}.${key} expected ${want}, observed ${actual}`);
        }
      }
    }
  }
  assert.deepEqual(errors,[]);
  console.log(`Profile style probes: ${cases.length-gaps.size} matched, ${gaps.size} gaps across ${cases.length} cases`);
  if (process.argv.includes("--strict")) assert.equal(gaps.size,0);
} finally {
  socket?.destroy();
  if (child?.exitCode===null && child.signalCode===null) {
    const done=once(child,"exit");
    child.kill();
    await done;
  }
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true,force:true});
}
