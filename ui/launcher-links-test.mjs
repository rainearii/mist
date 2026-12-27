import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const url = new URL("../desktop/launcher/index.html",import.meta.url).href;
async function open(width, setup, userAgent) {
  const page = await browser.newPage({viewport:{width,height:width===880 ? 710 : 540},userAgent});
  page.setDefaultTimeout(5000);
  await page.addInitScript(setup => {
    const game = {transport:"tls",reconnect:false,port:4000,open_at_start:true};
    window.calls = [];
    window.on = setup.on;
    window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
      window.calls.push(name);
      if (name === "profiles") return [{...game,name:"Alpha",host:"other.example"},
        {...game,name:"Harbour",host:"Game.Example"}];
      if (name === "sessions") return {};
      if (name === "saved_login") return {supported:true,name:null};
      if (name === "started") return setup.started ?? null;
      if (name === "telnet_links") {
        if (args.change !== null && setup.fails) throw "Could not change it.";
        if (args.change !== null) window.on = args.change;
        return window.on;
      }
      if (name === "debug_console") {
        if (args.change !== null && setup.fails) throw "Could not change it.";
        if (args.change !== null) window.debugConsole = args.change;
        return window.debugConsole ?? setup.debugConsole ?? null;
      }
      if (["portable_data","requested_profile","saved_proxy_login"].includes(name)) return null;
      return [];
    }};
  }, setup);
  await page.goto(url);
  await page.waitForFunction(() => window.calls.includes("sessions"));
  return page;
}
const form = page => page.evaluate(() => ["name","host","port","transport"].map(id => document.getElementById(id).value));
const link = (host,port) => ({started:{link:{host,port}}});
try {
  for (const width of [880,420]) {
    // An unknown address fills in a new game. The same host with another port is not the saved game.
    for (const [host,port,name] of [["new.example",23,"new.example"],["game.example",4001,"game.example"],
      ["other.example.evil.example",4000,"other.example.evil.example"],["2001:db8::1",4000,"New game"]]) {
      const page = await open(width, link(host,port));
      await page.waitForFunction(() => document.querySelector("#status").textContent);
      assert.deepEqual(await form(page),[name,host,String(port),"tcp"]);
      assert.equal(await page.textContent("#status"),
        `A web link filled in ${host} port ${port}. Check that you trust it, then select Connect.`);
      assert.ok(await page.evaluate(() => document.querySelector("#forget").hidden && document.querySelector("#editor").checkValidity()));
      await page.waitForTimeout(200);
      assert.ok(!(await page.evaluate(() => window.calls)).includes("connect"));
      if (process.env.SHOTS && port === 23) await page.screenshot({path:`${process.env.SHOTS}/link-new-${width}.png`});
      await page.close();
    }
    // The exact address of a saved game selects that game.
    let page = await open(width, link("game.example",4000));
    await page.waitForFunction(() => document.querySelector("#status").textContent);
    assert.deepEqual(await form(page),["Harbour","Game.Example","4000","tls"]);
    assert.match(await page.textContent("#status"),/chose this saved game at game\.example port 4000/);
    await page.waitForTimeout(200);
    assert.ok(!(await page.evaluate(() => window.calls)).includes("connect"));
    if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/link-saved-${width}.png`});
    await page.close();

    page = await open(width, {started:"refused"});
    await page.waitForFunction(() => document.querySelector("#status").classList.contains("error"));
    assert.equal(await page.textContent("#status"),"That web link is not a valid telnet:// address. Nothing was opened.");
    assert.ok(!(await page.evaluate(() => window.calls)).includes("connect"));
    await page.close();

    // The switch: off by default, follows the answer of the system.
    page = await open(width, {on:false}, "Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    if (width === 420) await page.click("#profiles-toggle");
    await page.click("#web-links summary");
    const box = page.getByLabel("Open telnet:// links with M*st");
    assert.ok(!await box.isChecked());
    assert.ok(await page.isVisible("#windows-links"));
    await box.check();
    await page.waitForFunction(() => window.on === true && !document.querySelector("#telnet-links").disabled);
    assert.ok(await box.isChecked());
    await page.locator("#windows-links").scrollIntoViewIfNeeded();
    if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/link-switch-${width}.png`});
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await box.uncheck();
    await page.waitForFunction(() => window.on === false);
    await page.close();
  }
  // A failure is shown and the box goes back.
  let page = await open(880, {on:false,fails:true});
  await page.click("#web-links summary");
  await page.click("#telnet-links");
  await page.waitForFunction(() => document.querySelector("#web-links-message").textContent === "Could not change it.");
  assert.ok(!await page.isChecked("#telnet-links"));
  assert.ok(!await page.isVisible("#windows-links"));
  await page.close();
  // Not supported here: no setting.
  page = await open(880, {on:null});
  await page.waitForTimeout(100);
  assert.ok(!await page.isVisible("#web-links"));
  assert.ok(!await page.isVisible("#troubleshooting"));
  await page.close();
  // The debug console has its own switch, also off until the player turns it on.
  for (const width of [880,420]) {
    page = await open(width, {on:null,debugConsole:false});
    if (width === 420) await page.click("#profiles-toggle");
    await page.click("#troubleshooting summary");
    const box = page.getByLabel("Open the debug console with M*st");
    assert.ok(!await box.isChecked());
    await box.check();
    await page.waitForFunction(() => window.debugConsole === true && !document.querySelector("#debug-console").disabled);
    assert.ok(await box.isChecked());
    assert.ok(await page.evaluate(() => window.on === null && document.documentElement.scrollWidth <= innerWidth));
    await page.locator("#troubleshooting p").first().scrollIntoViewIfNeeded();
    if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/debug-switch-${width}.png`});
    await box.uncheck();
    await page.waitForFunction(() => window.debugConsole === false);
    await page.close();
  }
  page = await open(880, {on:null,debugConsole:false,fails:true});
  await page.click("#troubleshooting summary");
  await page.click("#debug-console");
  await page.waitForFunction(() => document.querySelector("#troubleshooting-message").textContent === "Could not change it.");
  assert.ok(!await page.isChecked("#debug-console"));
  await page.close();
  console.log("Web links and debug console: checks passed");
} finally {
  await browser.close();
}
