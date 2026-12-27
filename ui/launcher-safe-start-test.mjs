// The launcher's one-time safe start. SHOTS=folder keeps screenshots.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  for (const width of [880,420]) {
    const page = await browser.newPage({viewport:{width,height:width===880 ? 710 : 540},colorScheme:"dark"});
    page.setDefaultTimeout(5000);
    await page.addInitScript(() => {
      const game = {host:"game.example",port:23,transport:"tcp",reconnect:false};
      window.profiles = [{...game,name:"Alpha",script:{path:"/startup.lua",sha256:"0"}},{...game,name:"Beta"}];
      window.calls = [];
      window.saved = [];
      window.fail = "";
      window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
        if (name === "profiles") return structuredClone(window.profiles);
        if (name === "sessions") return {};
        if (name === "saved_login") return {supported:true,name:null};
        if (name === "connect") {
          window.calls.push(args);
          if (window.fail) throw window.fail;
          return null;
        }
        if (name === "update_profile") {
          window.saved.push(args.new);
          window.profiles = window.profiles.filter(p => p.name !== args.old?.name).concat(args.new);
          return structuredClone(window.profiles);
        }
        if (["portable_data","requested_profile","saved_proxy_login","started"].includes(name)) return null;
        return [];
      }};
    });
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    const open = async name => {
      if (width === 420) await page.click("#profiles-toggle");
      await page.locator("#list button").filter({hasText:name}).click();
    };
    const connect = async () => {
      const count = await page.evaluate(() => window.calls.length);
      await page.click("#connect");
      await page.waitForFunction(count => window.calls.length > count,count);
      return page.evaluate(() => window.calls.at(-1));
    };
    const box = page.getByLabel("Safe start"), note = page.locator("#startup-note");
    await open("Alpha");
    assert.ok(!await box.isChecked());
    assert.match(await note.innerText(),/On connect · Lua script/);

    // A failed start keeps the choice, so that the next try is still a safe one.
    await box.focus();
    await page.keyboard.press("Space");
    assert.match(await note.innerText(),/^Safe start · Scripts, triggers and packages do not run this time/);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/launcher-safe-start-${width}.png`});
    await page.evaluate(() => { window.fail = "The map file is missing."; });
    assert.equal((await connect()).safe,true);
    await page.waitForFunction(() => document.querySelector("#status").classList.contains("error"));
    assert.ok(await box.isChecked());

    // It is for one start, and the game's settings do not remember it.
    await page.evaluate(() => { window.fail = ""; });
    const args = await connect();
    assert.equal(args.safe,true);
    assert.ok(!("safe" in args.profile) && args.profile.script.path === "/startup.lua");
    await page.waitForFunction(() => !document.querySelector("#safe-start").checked);
    assert.match(await note.innerText(),/On connect · /);
    assert.ok(!("safe" in await connect()));

    // Another game does not inherit it.
    await box.check();
    await open("Beta");
    assert.ok(!await box.isChecked());

    // A new game is saved first, which must not lose the choice.
    if (width === 420) await page.click("#profiles-toggle");
    await page.click("#add");
    await page.fill("#name","Gamma");
    await page.fill("#host","game.example");
    await page.fill("#port","23");
    await box.check();
    await page.evaluate(() => { window.fail = "The game did not answer."; });
    assert.equal((await connect()).safe,true);
    await page.waitForFunction(() => document.querySelector("#status").classList.contains("error"));
    assert.ok(await box.isChecked());
    const saved = await page.evaluate(() => window.saved);
    assert.equal(saved.at(-1).name,"Gamma");
    assert.ok(saved.every(profile => !("safe" in profile)));
    await page.close();
  }
  console.log("Launcher safe start: checks passed");
} finally {
  await browser.close();
}
