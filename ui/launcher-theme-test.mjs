import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const context = await browser.newContext({colorScheme:"light",viewport:{width:880,height:710}});
  context.setDefaultTimeout(8000);
  await context.addInitScript(()=>{
    window.__TAURI_INTERNALS__={invoke:async (name,args)=>{
      if(name==="connect") window.launchRequest=args;
      if(name==="saved_login") return {supported:false,name:null};
      if(name==="update_profile") return [args.new];
      if(name==="profile_tabs") return {active:"a",tabs:[{id:"a",name:"Alpha"}],windows:[]};
      if(name==="profiles" || name==="encodings") return [];
      if(name==="sessions") return {};
      return null;
    }};
  });
  const open = async name=>{
    const page=await context.newPage();
    await page.goto(new URL("../desktop/launcher/"+name+".html",import.meta.url).href);
    return page;
  };
  const launch=await open("index"), strip=await open("tabs");
  const picker=launch.locator("#launcher-theme");
  const check=async (page,mode)=>{
    await page.waitForFunction(want=>getComputedStyle(document.documentElement).colorScheme===want, mode);
    assert.equal(await page.getAttribute("html","data-theme"),mode);
  };
  assert.equal(await picker.inputValue(),"auto");
  await check(launch,"light");
  await check(strip,"light");
  await launch.emulateMedia({colorScheme:"dark"});
  await check(launch,"dark");
  await picker.selectOption("light");
  await launch.reload();
  await check(launch,"light");
  assert.equal(await picker.inputValue(),"light");
  await picker.selectOption("dark");
  await check(strip,"dark");
  await launch.emulateMedia({colorScheme:"light"});
  await check(launch,"dark");
  await picker.selectOption("auto");
  await check(launch,"light");
  await check(strip,"light");
  await launch.setViewportSize({width:360,height:540});
  assert.ok(await picker.isVisible());
  assert.ok(await launch.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
  await picker.selectOption("light");
  await launch.fill("#name","Theme");
  await launch.fill("#host","example.org");
  await launch.fill("#port","443");
  await launch.click("#connect");
  await launch.waitForFunction(()=>window.launchRequest);
  assert.equal(await launch.evaluate(()=>window.launchRequest.theme),"light");
  assert.equal(await launch.evaluate(()=>window.launchRequest.profile.theme),undefined);
  console.log("Launcher and tab strip theme defaults, live system changes and overrides passed");
} finally { await browser.close(); }
