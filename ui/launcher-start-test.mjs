import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  for (const width of [880,420]) {
    const page = await browser.newPage({viewport:{width,height:width===880 ? 710 : 540}});
    page.setDefaultTimeout(5000);
    // sessionStorage stands in for the launcher process, which outlives a page load.
    await page.addInitScript(() => {
      const game = {host:"game.example",port:23,transport:"tcp",reconnect:false};
      window.profiles = [{...game,name:"Alpha",open_at_start:true},{...game,name:"Beta"},
        {...game,name:"Broken",open_at_start:true},
        {...game,name:"Locked",open_at_start:true,proxy:{kind:"socks5",host:"proxy.example",port:1080,login:true}},
        {...game,name:"Secret",open_at_start:true,sign_in:"saved"},
        {...game,name:"Zeta",open_at_start:true}];
      window.calls = [];
      window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
        if (name === "profiles") return structuredClone(window.profiles);
        if (name === "sessions") return {};
        if (name === "saved_login") return {supported:true,name:null};
        if (name === "started") {
          if (sessionStorage.started) return null;
          sessionStorage.started = "1";
          return {games:["Unsaved","Alpha","Broken","Locked","Secret","Zeta"]};
        }
        if (name === "connect") {
          if (window.opening) throw "Opened two games at the same time.";
          window.opening = true;
          await new Promise(done => setTimeout(done,20));
          window.opening = false;
          window.calls.push(args.profile.name);
          if (args.profile.name === "Broken") throw "The map file is missing.";
          return null;
        }
        if (name === "update_profile") {
          window.saved = args.new;
          window.profiles = window.profiles.filter(p => p.name !== args.old?.name).concat(args.new);
          return structuredClone(window.profiles);
        }
        if (["portable_data","requested_profile","saved_proxy_login"].includes(name)) return null;
        return [];
      }};
    });
    const url = new URL("../desktop/launcher/index.html",import.meta.url).href;
    await page.goto(url);
    // One after another. A failure is shown and does not stop the next game.
    await page.waitForFunction(() => document.querySelector("#status").classList.contains("error"));
    assert.deepEqual(await page.evaluate(() => window.calls),["Alpha","Broken","Zeta"]);
    assert.equal(await page.textContent("#status"),
      "There is no saved game named \"Unsaved\".\nBroken: The map file is missing.\nLocked: Enter the proxy password, then select Connect.\n" +
      "Secret: Enter your password, then select Connect.");
    assert.equal(await page.inputValue("#name"),"Broken");
    if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/start-errors-${width}.png`});

    // The same launcher loads its page again: nothing opens.
    await page.reload();
    await page.waitForFunction(() => document.querySelector("#list button"));
    await page.waitForTimeout(300);
    assert.deepEqual(await page.evaluate(() => window.calls),[]);

    // The check box shows and changes the mark of each game.
    const open = async name => {
      if (width === 420) await page.click("#profiles-toggle");
      await page.locator("#list button").filter({hasText:name}).click();
      await page.click("#options");
    };
    const box = page.getByLabel("Open this game when M*st starts");
    await open("Alpha");
    assert.ok(await box.isChecked());
    await open("Beta");
    assert.ok(!await box.isChecked());
    await page.click("#save");
    await page.waitForFunction(() => window.saved);
    assert.ok(!("open_at_start" in await page.evaluate(() => window.saved)));
    await page.click("#options");
    await box.check();
    await box.scrollIntoViewIfNeeded();
    if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/start-session-${width}.png`});
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await page.click("#save");
    await page.waitForFunction(() => window.saved.open_at_start === true);
    await page.close();
  }
  console.log("Games opened at the start of the app: checks passed");
} finally {
  await browser.close();
}
