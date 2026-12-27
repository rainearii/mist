// Build the Rust binary first. Set CHROMIUM to a local executable.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

async function until(predicate) {
  for (let i = 0; i < 200; i++) {
    if (predicate()) return;
    await pause(50);
  }
  throw Error("Timed out waiting for loopback client");
}
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-console-"));
const server = net.createServer();
let child;
try {
  const script = path.join(home, "svg.lua");
  const image = path.join(home, "icon.svg");
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="10"/></svg>';
  fs.writeFileSync(image,svg);
  for (const name of ["west","east"]) fs.writeFileSync(path.join(home,name+".svg"),svg);
  // Two 1x1 frames with a global red/green palette and an infinite loop.
  const gif = Buffer.from("47494638396101000100800000ff000000ff00"+
    "21ff0b4e45545343415045322e300301000000"+
    "21f904000a0000002c0000000001000100000202440100"+
    "21f904000a0000002c00000000010001000002024c01003b","hex");
  fs.writeFileSync(path.join(home,"lamp.gif"),gif);
  fs.writeFileSync(script,`
    local lamp=Geyser.Label:new{name="lamp",x=150,y=25,width=40,height=35}
    assert(not pauseMovie("lamp"))
    assert(lamp:setMovie(getMudletHomeDir().."/lamp.gif"))
    assert(lamp:pauseMovie() and lamp:scaleMovie())
    assert(not lamp:setMovieFrame(2) and lamp:setMovieFrame(1))
    assert(not lamp:setMovie(getMudletHomeDir().."/icon.svg"))
    tempExactMatchTrigger("Play",function()
      assert(lamp:setMovieSpeed(125) and lamp:startMovie())
    end)
    tempExactMatchTrigger("Clear",function() lamp:echo("Done") end)
    local icon = Geyser.Label:new{name="icon",x=25,y=25,width=90,height=80}
    icon:echo("North")
    assert(icon:setCursor("Cross"))
    assert(icon:setSvgTint("#123456"))
    assert(icon:setSvgRotation(90))
    assert(icon:setSvgShear(0.25,0))
    local path = ${JSON.stringify(image)}
    assert(setBackgroundImage("icon",path))
    tempExactMatchTrigger("Refresh",function() assert(setBackgroundImage("icon",path)) end)
    for _,direction in ipairs({"west","east"}) do
      tempExactMatchTrigger(direction,function()
        assert(setBackgroundImage("icon",getMudletHomeDir().."/"..direction..".svg"))
      end)
    end
    tempExactMatchTrigger("Remove",function() assert(resetBackgroundImage("icon")) end)
    tempExactMatchTrigger("Inline",function()
      local inline=Geyser.Label:new{name="inline",x=200,y=25,width=120,height=35}
      inline:echo('<img src="https://example.invalid/art.svg"><img src="/../unsafe.png">'..
        '<img src="file://remote/foo.svg"><img src="file:///C:/x/%2e%2e/y.svg">'..
        '<img src="file:///C:/foo%2fbar.svg"><img src="file:///C:/bad%ZZ.svg">'..
        '<img src="file:///C:/UI%20test/framed-icon.png.svg" width="8" height="8">'..
        [[<img src="C:\\UI test\\icon.svg" width="8" height="8">]]..
        string.rep('<img src="'..path..'" width="8" height="8" onload="bad()">',10))
      local function redraw(text, bar)
        inline:echo(text..'<img src="file:///C:/UI%20test/framed-icon.png.svg" width="9" height="9">'..
          '<img src="C:/UI test/'..bar..'.svg" width="8" height="8">')
      end
      tempExactMatchTrigger("Tick",function() redraw("XP 1", "icon") end)
      tempExactMatchTrigger("Progress",function() redraw("XP 2", "progress") end)
      tempExactMatchTrigger("Repeat",function() redraw("XP 3", "progress") end)
      tempExactMatchTrigger("Erase",function() inline:echo("Done") end)
    end)
    icon:setClickCallback(function()
      resetSvgTransform("icon")
      assert(setLabelCustomCursor("icon",path,5,7))
      send("clicked",false)
    end)
    tempExactMatchTrigger("Reset",function()
      icon:resetCursor()
      icon:resetSvgTint()
    end)
  `);
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString());
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  const errors=[];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  // Exercise the authenticated artwork consumer without granting arbitrary
  // local files to the real server or relying on a package installation.
  let requests=0;
  const paths = new Set();
  let releaseBar;
  const gate = new Promise(resolve => { releaseBar = resolve; });
  await page.route("**/art?*",async route=>{
    // Windows label backgrounds use native separators, inline images use URLs.
    paths.add(new URL(route.request().url()).searchParams.get("path").replaceAll("\\","/"));
    requests++;
    if (route.request().url().includes("progress.svg")) await gate;
    return route.fulfill({status:200,contentType:"image/svg+xml",body:svg});
  });
  const bytes=page.waitForResponse(r=>r.url().includes("/movie?id="));
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  const icon=page.locator("[data-name=icon]");
  await icon.waitFor();
  await page.waitForFunction(()=>getComputedStyle(document.querySelector("[data-name=icon]"),"::before").maskImage.includes("blob:"));
  const styles=()=>icon.evaluate(node=>{
    const outer=getComputedStyle(node), art=getComputedStyle(node,"::before");
    return {text:node.textContent,outer:outer.transform,rotation:art.transform,cursor:outer.cursor,
            tint:art.backgroundColor,background:art.backgroundImage};
  });
  const before=await styles();
  assert.equal(before.outer,"none");
  assert.equal(before.text,"North");
  assert.equal(before.cursor,"crosshair");
  assert.equal(before.tint,"rgb(18, 52, 86)");
  assert.equal(before.rotation,"matrix(0, 1, -1, 0.25, 0, 0)");
  await icon.click();
  await until(()=>received.includes("clicked"));
  await page.waitForFunction(()=>getComputedStyle(document.querySelector("[data-name=icon]")).cursor.includes("blob:"));
  const after=await styles();
  assert.equal(after.tint,before.tint);
  assert.match(after.cursor,/5 7/);
  assert.equal(after.rotation,"matrix(1, 0, 0, 1, 0, 0)");
  socket.write("Reset\r\n");
  await page.waitForFunction(()=>getComputedStyle(document.querySelector("[data-name=icon]"),"::before").backgroundImage.includes("blob:"));
  assert.equal((await styles()).cursor,"pointer");
  assert.equal(requests,2);
  const reply=await bytes;
  assert.equal(reply.status(),200);
  assert.equal((await page.request.get(reply.url())).status(),401);
  const lamp=page.locator("[data-name=lamp] canvas");
  const red=()=>document.querySelector("[data-name=lamp] canvas").getContext("2d").getImageData(0,0,1,1).data[0];
  assert.equal((await lamp.boundingBox()).width,40);
  assert.equal(await page.evaluate(red),0);
  assert.equal(await lamp.evaluate(c=>c.getContext("2d").getImageData(0,0,1,1).data[1]),255);
  socket.write("Play\r\n");
  await page.waitForFunction(red);
  socket.write("Clear\r\n");
  await lamp.waitFor({state:"detached"});
  socket.write("Inline\r\n");
  await page.waitForFunction(() => {
    const imgs = [...document.querySelectorAll("[data-name=inline] img")];
    return imgs.length === 8 && imgs.every(i => i.src.startsWith("blob:") &&
      i.naturalWidth && i.width === 8 && !i.hasAttribute("onload"));
  });
  const art = await page.locator("[data-name=inline] img").first().getAttribute("src");
  assert.equal(requests,10);
  // A Windows client run from WSL reports its own drive spelling.
  const plain = image.replaceAll("\\","/");
  const drive = plain.replace(/^\/mnt\/([a-z])\//,(_,d) => d.toUpperCase()+":/");
  assert.deepEqual(paths,new Set([paths.has(plain) ? plain : drive, "C:/UI test/framed-icon.png.svg", "C:/UI test/icon.svg"]));
  const inline = page.locator("[data-name=inline]");
  const beforeTick = await inline.locator("img").evaluateAll(imgs => imgs.slice(0,2).map(img => img.src));
  const retained = async () => inline.locator("img").evaluateAll(imgs => imgs.map(img => img.naturalWidth ? img.src : null));
  socket.write("Tick\r\n");
  await inline.getByText("XP 1").waitFor();
  assert.deepEqual(await retained(), beforeTick);
  assert.equal(await inline.locator("img").first().evaluate(img => img.width),9);
  assert.equal(requests,10);
  socket.write("Progress\r\n");
  await until(() => requests === 11);
  socket.write("Repeat\r\n");
  await inline.getByText("XP 3").waitFor();
  assert.deepEqual(await retained(), beforeTick);
  releaseBar();
  await page.waitForFunction(old => {
    const img = document.querySelectorAll("[data-name=inline] img")[1];
    return img.src !== old && img.naturalWidth;
  }, beforeTick[1]);
  assert.equal((await retained())[0],art);
  assert.equal(requests,11);
  assert.equal(await page.evaluate(url=>fetch(url).then(()=>true,()=>false),beforeTick[1]),false);
  socket.write("Erase\r\n");
  await page.locator("[data-name=inline] img").first().waitFor({state:"detached"});
  assert.equal(await page.evaluate(url=>fetch(url).then(()=>true,()=>false),art),false);
  const source = () => icon.evaluate(node => node.style.getPropertyValue("--svg-source"));
  const old = await source();
  assert.match(old,/blob:/);
  let resume;
  const stalled = new Promise(resolve => { resume = resolve; });
  let frames = 0;
  await page.route("**/art?*",async route => {
    frames++;
    if (frames === 1) await stalled;
    await route.fulfill({status:200,contentType:"image/svg+xml",body:svg});
  });
  socket.write("Refresh\r\n");
  await until(() => frames === 1);
  socket.write("Refresh\r\nRefresh\r\n");
  await page.waitForFunction(() => document.querySelector("#log").textContent.split("Refresh").length >= 4);
  assert.equal(await source(),old);
  assert.equal(frames,1);
  resume();
  await until(() => frames === 2);
  await page.waitForFunction(old => {
    const source = document.querySelector("[data-name=icon]").style.getPropertyValue("--svg-source");
    return source.includes("blob:") && source !== old;
  },old);
  // A moving sprite can change filenames faster than images arrive.
  // Hold both directions, then deliver the superseded frame last.
  let west, east;
  await page.route("**/art?*", route => {
    const url = route.request().url();
    if (url.endsWith("west.svg")) west = route;
    else if (url.endsWith("east.svg")) east = route;
    else return route.fallback();
  });
  socket.write("west\r\n");
  await until(() => west);
  const standing = await source();
  assert.match(standing,/blob:/);
  socket.write("east\r\n");
  await until(() => east);
  assert.equal(await source(),standing);
  const frame = {status:200,contentType:"image/svg+xml",body:svg};
  await east.fulfill(frame);
  await page.waitForFunction(previous => {
    const src = document.querySelector("[data-name=icon]").style.getPropertyValue("--svg-source");
    return src.includes("blob:") && src !== previous;
  },standing);
  const facingEast = await source();
  await west.fulfill(frame);
  await pause(100);
  assert.equal(await source(),facingEast);
  socket.write("Remove\r\n");
  await page.waitForFunction(() => !document.querySelector("[data-name=icon]").style.getPropertyValue("--svg-source"));
  assert.deepEqual(errors,[]);
  console.log("SVG tint, transforms, label click, cursor and GIF checks passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
