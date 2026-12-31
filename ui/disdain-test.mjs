// Optional integration test for the user's trusted DisdainUI package.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const archive = process.env.DISDAIN_UI_PACKAGE;
if (!archive) {
  console.log("Skipping DisdainUI. Set DISDAIN_UI_PACKAGE to the trusted archive.");
  process.exit(0);
}
const version = process.env.DISDAIN_UI_VERSION ?? "v433";
assert.match(version, /^v[0-9]+$/);
const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-disdain-"));
const server = net.createServer();
let child, socket, diagnostics = "";
try {
  server.on("connection", peer => {
    socket = peer;
    peer.on("error", () => {});
    peer.resume();
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  // An empty profile has no updater token. Keep the package's optional
  // asset downloads, IRC and process spawning disabled.
  const setup=path.join(home,"map.lua");
  fs.writeFileSync(setup,'local a=addAreaName("Harbour");addRoom(1,a);centerview(1)');
  child = spawn(path.resolve(binary), ["127.0.0.1", String(server.address().port), "--web", "--home", home,
    "--script", setup, "--package", path.resolve(archive)], {
    stdio:["ignore","ignore","pipe"],
    cwd:home,
    env:{HOME:home,PATH:process.env.PATH},
  });
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await once(child,"spawn");
  for (let i = 0; i < 400 && child.exitCode === null; i++) {
    if (socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics)) break;
    await pause(50);
  }
  const url = diagnostics.match(/Console: (\S+)/)?.[1];
  assert.ok(socket && url, "DisdainUI failed to start");
  const page = await browser.newPage({viewport:{width:1440,height:900}});
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(15000);
  await page.route("**/*", route => new URL(route.request().url()).origin === new URL(url).origin
    ? route.continue() : route.abort());
  await page.goto(url);
  const widget = name => page.locator('#widgets [data-name="'+name+'"]');
  await widget("ChatDock.tab.settings.version").getByText(version, {exact:true}).first().waitFor();
  // v435 moved the player name above the map and removed NAVIGATION.
  const separateName = Number(version.slice(1)) >= 435;
  const player = widget(separateName ? "TacticalUI.nameBar" : "TacticalUI.mapTitle");
  if (separateName) {
    await player.waitFor();
    assert.equal(await widget("TacticalUI.mapTitle").count(), 0);
  } else {
    await player.getByText("NAVIGATION").first().waitFor();
  }
  socket.write("Disdain loopback ready.\r\n");
  await page.locator("#log").getByText("Disdain loopback ready.").first().waitFor();
  const gmcp = (name, body) => socket.write(Buffer.concat([
    Buffer.from([255,250,201]), Buffer.from(name+" "+JSON.stringify(body)), Buffer.from([255,240])
  ]));
  socket.write(Buffer.from([255,251,201]));
  gmcp("char.status",{name:"Harbour",level:10,race:"Fey",class:"Ent",subclass:"Sproutling",gender:"Neuter"});
  gmcp("char.vitals",{hp:73,max_hp:100,sp:42,max_sp:80});
  gmcp("enemy.vitals",{name:"Reef crab",hp:25,max_hp:100,sp:40,max_sp:80});
  await player.getByText("Harbour").first().waitFor();
  gmcp("char.status",{name:"Navigator",level:10,race:"Fey",class:"Ent",subclass:"Sproutling",gender:"Neuter"});
  await player.getByText("Navigator").first().waitFor();
  assert.doesNotMatch(await player.textContent(),/Harbour/);
  await widget("TacticalUI.tab_character").click();
  await page.waitForFunction(() => {
    const images = [...document.querySelectorAll('[data-name="TacticalUI.detailText"] img')];
    const loaded = images.filter(img => img.src.startsWith("blob:") && img.naturalWidth);
    // The package adjusts the XP strip to available space. The compact
    // console uses a 6px strip where the taller toolbar used 7px.
    return loaded.some(img => img.naturalHeight > 100) &&
      loaded.some(img => img.width > 100 && [6,7].includes(img.height) && img.naturalHeight === img.height);
  });
  // Changing session XP repaints the score label every few seconds. Its
  // portrait and progress bar should remain decoded throughout the redraw.
  const detail = widget("TacticalUI.detailText");
  const art = () => detail.locator("img").evaluateAll(images =>
    images.map(image => image.naturalWidth ? image.src : null));
  const initialArt = await art();
  assert.ok(initialArt.length >= 2 && initialArt.every(Boolean));
  for (const exp_session of [341, 342]) {
    gmcp("char.status", {name:"Navigator",level:10,race:"Fey",class:"Ent",subclass:"Sproutling",gender:"Neuter",exp_session});
    await detail.getByText("+" + exp_session, {exact:true}).first().waitFor();
    assert.deepEqual(await art(), initialArt);
  }
  for (const key of ["hpOrb", "hpOrbLayer", "spOrb", "spOrbLayer"]) {
    const name = "TacticalUI." + key;
    await page.waitForFunction(name => {
      const label = document.querySelector('[data-name="' + name + '"]');
      return label && getComputedStyle(label, "::before").backgroundImage.includes("blob:");
    }, name);
    await widget(name).evaluate(async label => {
      const url = getComputedStyle(label, "::before").backgroundImage;
      const image = new Image();
      image.src = url.slice(5, -2);
      await image.decode();
    });
  }
  const map = page.locator("#embedded-map");
  await map.waitFor();
  const all = widget("ChatDock.tab.all");
  const chat = widget("ChatDock.console.all");
  if (await chat.isVisible()) await all.click();
  await chat.waitFor({state:"hidden"});
  const expectLayer = async expanded => {
    await page.waitForFunction(open => {
      const canvas = document.querySelector("#embedded-map");
      const box = canvas.getBoundingClientRect();
      const hit = document.elementFromPoint(box.x+box.width/2,box.y+box.height/2);
      return open ? hit?.closest("[data-name]")?.dataset.name === "ChatDock.console.all" : hit === canvas;
    }, expanded);
  };
  await expectLayer(false);
  await all.click();
  await chat.waitFor();
  await expectLayer(true);
  await all.click();
  await chat.waitFor({state:"hidden"});
  await expectLayer(false);
  const inv = widget("TacticalUI.tab_inventory");
  await inv.click();
  await page.locator("#widgets").getByText("Awaiting inventory.").first().waitFor();
  const header = widget("TacticalUI.header");
  const initial = await header.boundingBox();
  await page.setViewportSize({width:1120,height:780});
  await page.waitForFunction(width => {
    const header = document.querySelector('[data-name="TacticalUI.header"]');
    const map = document.querySelector('[data-name="TacticalUI.mapFrame"]');
    return header?.offsetWidth > 200 && header.offsetWidth < width &&
      map?.offsetLeft >= header.offsetWidth && map.offsetLeft + map.offsetWidth <= innerWidth;
  }, initial.width);
  await page.waitForFunction(() => {
    const img = document.querySelector('[data-name="TacticalUI.combatToggle"] img');
    return img?.src.startsWith("blob:") && img.naturalWidth > 0 && [7,8].includes(img.width) && img.width === img.height;
  });
  // The desktop once had just one output row at this size. Exercise
  // a crowded combat layout as well as the normal room and status panels.
  await page.setViewportSize({width:1152,height:800});
  await page.waitForFunction(() => {
    const box=document.querySelector('[data-name="TacticalUI.mapFrame"]');
    return box && Math.abs(box.getBoundingClientRect().right-innerWidth)<2;
  });
  const focus = page.locator("#menu-console");
  await page.fill("#line","unfinished");
  await focus.evaluate(button=>button.click());
  assert.equal(await focus.getAttribute("aria-pressed"),"true");
  assert.ok(await map.isHidden());
  assert.equal(await page.locator("#log").evaluate(n=>n.clientHeight),await page.locator("#workspace").evaluate(n=>n.clientHeight));
  socket.write("Output while expanded.\r\n");
  await page.locator("#log").getByText("Output while expanded.").first().waitFor();
  await focus.evaluate(button=>button.click());
  assert.equal(await page.inputValue("#line"),"unfinished");
  await map.waitFor();
  const combat=widget("TacticalUI.combatLog");
  if (await combat.isVisible()) await widget("TacticalUI.combatToggle").click();
  await combat.waitFor({state:"hidden"});
  await expectLayer(false);
  await page.waitForFunction(() => {
    const log=document.getElementById("log"), css=getComputedStyle(log);
    return (log.clientHeight-parseFloat(css.paddingTop)-parseFloat(css.paddingBottom))/parseFloat(css.lineHeight)>=4;
  });
  assert.ok(await page.locator("#widgets [data-name]").count() > 60);
  assert.doesNotMatch(diagnostics, /stack traceback|runtime error/i);
  assert.deepEqual(errors, []);
  console.log("DisdainUI", version, "chat, map, GMCP character changes, live console, inventory click, resize, portrait, XP, orbs and generated artwork passed");
} catch(error) {
  console.error(diagnostics.replace(/Console: .*/g,"").slice(-2000));
  throw error;
} finally {
  socket?.destroy();
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home, {recursive:true,force:true});
}
