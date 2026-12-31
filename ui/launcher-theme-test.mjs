import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const context = await browser.newContext({colorScheme:"light",viewport:{width:880,height:710}});
  context.setDefaultTimeout(8000);
  // Stands for the file that the launcher and the games share.
  let shared, broken = false, late;
  // The host calls when the file changed.
  const changed = () => Promise.all(context.pages().map(page=>
    page.evaluate(()=>window.dispatchEvent(new Event("mist-theme"))).catch(()=>{})));
  await context.exposeFunction("sharedTheme",(name,args)=>{
    if (broken) throw Error("no file");
    if (name==="set_theme") { shared=args.theme; void changed(); }
    shared ??= args.last;
    const answer=shared;
    if (name==="theme" && late) return late.then(()=>answer);
    return answer;
  });
  await context.addInitScript(()=>{
    window.__TAURI_INTERNALS__={invoke:async (name,args)=>{
      if(name==="theme" || name==="set_theme") return window.sharedTheme(name,args);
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
  // A game changes it.
  shared="dark";
  await changed();
  await check(launch,"dark");
  await check(strip,"dark");
  assert.equal(await picker.inputValue(),"dark");
  // Another profile in the form does not touch the picker.
  await launch.evaluate(()=>document.querySelector("#editor").reset());
  assert.equal(await picker.inputValue(),"dark");
  // A choice that cannot be saved goes back once the file can be read again.
  broken=true;
  await picker.selectOption("light");
  await check(launch,"light");
  broken=false;
  await changed();
  await check(launch,"dark");
  assert.equal(await picker.inputValue(),"dark");
  // An answer from before a choice does not undo it.
  let release;
  late=new Promise(done=>release=done);
  await launch.waitForTimeout(600);
  await launch.evaluate(()=>{
    window.seen=[];
    new MutationObserver(()=>window.seen.push(document.documentElement.dataset.theme))
      .observe(document.documentElement,{attributes:true,attributeFilter:["data-theme"]});
  });
  await picker.selectOption("light");
  release();
  late=undefined;
  await launch.waitForTimeout(600);
  assert.deepEqual([...new Set(await launch.evaluate(()=>window.seen))],["light"]);
  await picker.selectOption("dark");
  // The next window paints the saved mode before it hears of the file.
  broken=true;
  await strip.reload();
  await check(strip,"dark");
  broken=false;
  await changed();
  await launch.setViewportSize({width:360,height:540});
  assert.ok(await picker.isVisible());
  assert.ok(await launch.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
  await picker.selectOption("light");
  await launch.fill("#name","Theme");
  await launch.fill("#host","example.org");
  await launch.fill("#port","443");
  await launch.click("#connect");
  await launch.waitForFunction(()=>window.launchRequest);
  assert.equal(await launch.evaluate(()=>window.launchRequest.theme),undefined);
  assert.equal(shared,"light");
  assert.equal(await launch.evaluate(()=>window.launchRequest.profile.theme),undefined);
  console.log("Launcher and tab strip theme defaults, live system changes and the shared choice passed");
} finally { await browser.close(); }
