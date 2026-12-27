import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  const page = await browser.newPage({viewport:{width:420,height:600}});
  page.setDefaultTimeout(5000);
  await page.addInitScript(() => {
    window.saved = [];
    window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
      if (name === "review_script") return {bytes:23,script:{path:args.input,revision:"a".repeat(64)}};
      if (name === "profiles") return window.saved;
      if (name === "update_profile") return window.saved = [args.new];
      if (name === "portable_data" || name === "requested_profile") return null;
      if (name === "sessions") return {};
      if (name === "profile_opened") return !!window.opened;
      if (name === "saved_login") return {supported:false,name:null};
      if (name === "connect") window.connection = args;
      return [];
    }};
  });
  await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
  await page.waitForSelector("#name:focus");
  for (const [width,height] of [[880,710],[750,550],[420,540]]) {
    await page.setViewportSize({width,height});
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth &&
      document.documentElement.scrollHeight <= innerHeight &&
      [...document.querySelectorAll("[role=tab]")].every(tab=>tab.scrollWidth<=tab.clientWidth)));
    // A new game has nothing to script, map or replay yet.
    await page.keyboard.press("Control+3");
    assert.ok(await page.isHidden("#tab-scripts"));
    await page.keyboard.press("Control+2");
    await page.waitForSelector("#tab-session:focus");
    assert.ok(await page.isVisible("#later-note"));
    for (const tab of ["scripts","map","replay"]) assert.ok(await page.isHidden("#tab-"+tab));
    await page.keyboard.press("ArrowRight");
    await page.waitForSelector("#tab-connection:focus");
    await page.keyboard.press("End");
    await page.waitForSelector("#tab-session:focus");
    await page.keyboard.press("Home");
    await page.waitForSelector("#tab-connection:focus");
    assert.ok(await page.isVisible("#host"));
  }
  await page.fill("#name","Pilot");
  await page.fill("#host","game.example");
  assert.equal(await page.locator("#lua_compat").count(),0);
  {
    await page.click("#save");
    await page.waitForFunction(()=>window.saved.length === 1);
    assert.ok(await page.evaluate(()=>document.querySelector("#tab-map").hidden));
    await page.keyboard.press("Control+3");
    assert.equal(await page.getAttribute("#tab-scripts","aria-selected"),"false");
    // Once the game has been opened, its other settings appear.
    await page.evaluate(()=>{window.opened=true});
    await page.click("#profiles-toggle");
    await page.click("#refresh");
    await page.waitForFunction(()=>!document.querySelector("#tab-map").hidden);
    assert.ok(await page.evaluate(()=>document.querySelector("#later-note").hidden));
    await page.keyboard.press("Control+3");
    await page.waitForSelector("#tab-scripts:focus");
    await page.keyboard.press("End");
    await page.waitForSelector("#tab-replay:focus");
  }
  await page.focus("#tab-connection");
  await page.keyboard.press("ArrowRight");
  await page.waitForSelector("#tab-session:focus");
  assert.ok(await page.isHidden("#wrap_width"));
  await page.click("#automatic-logs summary");
  assert.ok(await page.isDisabled("#timestamps"));
  await page.selectOption("#transcript","html");
  await page.check("#timestamps");
  if (await page.isHidden("#option-tabs")) await page.click("#options");
  await page.click("#tab-map");
  await page.fill("#room","0");
  if (await page.isHidden("#option-tabs")) await page.click("#options");
  await page.click("#tab-session");
  await page.click("#save");
  await page.waitForSelector("#room:focus");
  assert.equal(await page.evaluate(()=>window.saved[0].transcript),"");
  await page.fill("#room","");
  await page.keyboard.press("Control+3");
  await page.click("#script-panel > summary");
  const script = "/tmp/<b>entry</b>.lua";
  await page.fill("#script",script);
  await page.click("#review-script");
  await page.waitForSelector("#script-dialog[open]");
  assert.equal(await page.locator("#script-path").textContent(),script);
  assert.equal(await page.locator("#script-path b").count(),0);
  await page.keyboard.press("Escape");
  await page.click("#save");
  await page.getByText("Review the Lua startup script first.").waitFor();
  assert.equal(await page.evaluate(()=>window.saved[0].transcript),"");
  await page.click("#review-script");
  await page.click("#trust-script");
  await page.getByText("Script trusted.",{exact:false}).first().waitFor();
  await page.click("#save");
  await page.waitForFunction(()=>window.saved[0].transcript === "html");
  await page.click("#profiles-toggle");
  await page.click("#add");
  assert.equal(await page.inputValue("#transcript"),"");
  assert.equal(await page.inputValue("#wrap_width"),"");
  assert.ok(!await page.isChecked("#timestamps"));
  await page.click("#profiles-toggle");
  await page.click("#list button");
  assert.ok(await page.isVisible("#name"));
  assert.equal(await page.inputValue("#transcript"),"html");
  assert.ok(await page.isChecked("#timestamps"));

  await page.click("#connect");
  const p = await page.evaluate(()=>window.connection.profile);
  assert.equal(p.transcript,"html");
  assert.equal(p.timestamps,true);
  assert.equal(p.lua_compat,false);
  assert.deepEqual(p.script,{path:script,revision:"a".repeat(64)});
  if (await page.isHidden("#option-tabs")) await page.click("#options");
  await page.click("#tab-scripts");
  await page.fill("#script",script+".changed");
  await page.click("#save");
  await page.getByText("Review the Lua startup script first.").waitFor();
  await page.fill("#script","");
  await page.keyboard.press("Control+s");
  await page.waitForFunction(()=>!window.saved[0].script);
  assert.equal(p.wrap_width,null);
  if (await page.isHidden("#option-tabs")) await page.click("#options");
  await page.click("#tab-session");
  await page.selectOption("#transcript","");
  assert.ok(!await page.isChecked("#timestamps") && await page.isDisabled("#timestamps"));
  assert.equal(await page.evaluate(()=>window.saved[0].script),undefined);
  await page.evaluate(()=>Object.assign(window.saved[0],{wrap_width:80,lua_compat:true}));
  await page.click("#profiles-toggle");
  await page.click("#refresh");
  await page.waitForFunction(()=>document.querySelector("#wrap_width").value==="80");
  if (await page.isHidden("#option-tabs")) await page.click("#options");
  await page.click("#tab-session");
  await page.fill("#wrap_width","");
  await page.click("#save");
  await page.waitForFunction(()=>window.saved[0].wrap_width===null);
  assert.equal(await page.evaluate(()=>window.saved[0].lua_compat),true);
  console.log("Startup script trust, settings and server wrap validation, reset and launch passed");
} finally {
  await browser.close();
}
