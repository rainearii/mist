import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const page = await browser.newPage({viewport:{width:480, height:36}});
  page.setDefaultTimeout(3000);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.addInitScript(() => {
    window.calls = [];
    window.polls = 0;
    // The host calls when it has news.
    setInterval(() => window.dispatchEvent(new Event("mist-refresh")),200);
    window.model = {
      active:"a", tabs:[{id:"a",name:"Alpha",connected:true}, {id:"b",name:"<b>Beta</b>",connected:true}],
      windows:[{id:"dst",name:"Other"}]
    };
    window.__TAURI_INTERNALS__ = {invoke:async (command, args) => {
      if (command !== "profile_tabs" || typeof args.target !== "string" || typeof args.id !== "string")
        throw Error("Bad invocation");
      if (args.action === "list") window.polls++;
      else window.calls.push(args);
      if (args.action === "select") window.model.active = args.id;
      if (args.action === "reorder" && window.applyOrder) {
        const tabs = window.model.tabs;
        const [moved] = tabs.splice(tabs.findIndex(t => t.id === args.id),1);
        tabs.splice(args.target ? tabs.findIndex(t => t.id === args.target) : tabs.length,0,moved);
      }
      return structuredClone(window.model);
    }};
  });
  await page.goto(new URL("../desktop/launcher/tabs.html", import.meta.url).href);
  const check = async (action,id="",target="") =>
    assert.deepEqual(await page.evaluate(() => calls.shift()), {action,id,target});
  // The text that shows on a tab or in the finder, without the dot.
  const seen = async place => (await place.locator("span:visible").allTextContents()).filter(Boolean).join(" ");
  const alpha = page.getByRole("button",{exact:true,name:"Alpha"});
  const beta = page.getByRole("button",{exact:true,name:"<b>Beta</b>"});
  const menu = page.getByRole("button",{name:"Actions for Alpha"});
  // The host shows the menu itself and answers with an event.
  const choose = (action,target="",id="a") => page.evaluate(detail =>
    window.dispatchEvent(new CustomEvent("mist-tab-menu",{detail})),{action,id,target});
  // Asked for by `open`, for tab `id`, either inside `locator` or at its lower left corner.
  const opened = async (open,id,locator,below) => {
    const box = await locator.boundingBox();
    await open();
    const call = await page.evaluate(() => calls.shift());
    assert.deepEqual([call?.action,call?.id],["menu",id]);
    const [x,y] = call.target.split(",").map(Number);
    if (below) assert.deepEqual([x,y],[Math.round(box.x),Math.round(box.y + box.height)]);
    else assert.ok(x > box.x && x < box.x + box.width && y > box.y && y < box.y + box.height,call.target);
    assert.deepEqual(await page.evaluate(()=>calls),[]);
  };
  const recent = page.locator("#recent");
  assert.ok(await recent.isDisabled());
  await beta.click();
  await check("select","b");
  assert.equal(await beta.getAttribute("aria-pressed"),"true");
  assert.equal(await recent.getAttribute("aria-label"),"Return to Alpha");
  await recent.click();
  await check("select","a");
  assert.equal(await recent.getAttribute("aria-label"),"Return to <b>Beta</b>");
  await page.keyboard.press("Control+Shift+Space");
  await check("select","b");
  // Ctrl+Tab goes on from the last tab to the first, and with Shift back. Two tabs would not show the direction.
  const count = number => page.waitForFunction(number => document.querySelectorAll(".tab").length === number,number);
  await page.evaluate(() => { model.tabs.push({id:"c",name:"Third",connected:true}); });
  await count(3);
  for (const [keys,id] of [["Control+Tab","c"],["Control+Tab","a"],["Control+Shift+Tab","c"],["Control+Shift+Tab","b"]]) {
    await page.keyboard.press(keys);
    await check("select",id);
  }
  await page.evaluate(() => { model.tabs.pop(); });
  await count(2);
  await beta.focus();
  for (const [key, button] of [
    ["Home", alpha], ["ArrowLeft", beta], ["ArrowRight", alpha],
    ["End", beta], ["ArrowLeft", alpha], ["ArrowRight", beta]
  ]) {
    await page.keyboard.press(key);
    assert.ok(await button.evaluate(el => el === document.activeElement));
    assert.equal(await beta.getAttribute("aria-pressed"),"true");
    assert.deepEqual(await page.evaluate(()=>calls),[]);
  }
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Enter");
  await check("select","a");
  assert.equal(await alpha.getAttribute("aria-pressed"),"true");
  await alpha.focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Space");
  await check("select","b");
  // Several games in one window.
  await opened(()=>menu.click(),"a",menu,true);
  await choose("beside","b");
  await check("beside","a","b");
  assert.equal(await page.locator(".tab.shown").count(),0);
  await page.evaluate(()=>{ model.split = ["a","b"]; });
  await page.waitForFunction(()=>document.querySelectorAll(".tab.shown").length === 2);
  await choose("alone");
  await check("alone","a");
  // The dividers show in the gaps that the games leave: here one column and one row.
  await page.setViewportSize({width:1000,height:736});
  await page.evaluate(()=>{ model.dividers = [
    {id:"0.0",upright:false,place:[0,383,1000,6],at:.5,least:.25,most:.75},
    {id:"1.0",upright:true,place:[497,36,6,347],at:.5,least:.24,most:.76}]; });
  const upright = page.locator('.divider[data-id="1.0"]'), level = page.locator('.divider[data-id="0.0"]');
  await upright.waitFor();
  assert.deepEqual(await upright.boundingBox(),{x:497,y:36,width:6,height:347});
  assert.equal(await upright.getAttribute("aria-orientation"),"vertical");
  assert.equal(await upright.getAttribute("aria-valuenow"),"50");
  const sizes = () => page.evaluate(()=>calls.splice(0).map(({action,id,target}) => [action,id,target]));
  // A click alone moves nothing, and gives the keyboard back to the game.
  // Neither does a pointer that rests, which browsers report as well.
  await page.mouse.move(498,200);
  await page.mouse.down();
  await upright.dispatchEvent("pointermove",{pointerId:1,clientX:498,clientY:200});
  await page.mouse.up();
  assert.deepEqual(await sizes(),[["focusGame","",""]]);
  // The divider stays under the pointer, also when that was not in its middle or leaves it.
  await page.mouse.down();
  await page.mouse.move(298,700,{steps:3});
  await page.mouse.up();
  let done = await sizes();
  assert.ok(done.slice(0,-2).every(([action,id]) => action === "size" && id === "1.0"));
  assert.ok(Math.abs(Number(done.at(-3)[2]) - .3) < .001,done.at(-3)[2]);
  assert.deepEqual(done.slice(-2),[["keepSizes","",""],["focusGame","",""]]);
  await page.mouse.move(700,386);
  await page.mouse.down();
  await page.mouse.move(700,456);
  await page.mouse.up();
  done = await sizes();
  assert.deepEqual(done[0].slice(0,2),["size","0.0"]);
  assert.ok(Math.abs(Number(done[0][2]) - .6) < .001,done[0][2]);
  // While an answer is on the way only the newest place waits.
  await page.evaluate(()=>{
    const real = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async (...all) => { await new Promise(r => setTimeout(r,300)); return real(...all); };
    window.fast = () => { window.__TAURI_INTERNALS__.invoke = real; };
  });
  await page.mouse.move(500,200);
  await page.mouse.down();
  await page.mouse.move(400,200,{steps:20});
  await page.mouse.up();
  await page.waitForFunction(()=>calls.at(-1)?.action === "focusGame");
  await page.evaluate(()=>fast());
  done = await sizes();
  assert.ok(done.length <= 5,JSON.stringify(done));
  assert.ok(Math.abs(Number(done.at(-3)[2]) - .4) < .001,done.at(-3)[2]);
  await upright.dblclick();
  // A slow request from before can still be on the way.
  await page.waitForFunction(()=>calls.some(c => c.action === "keepSizes"));
  assert.deepEqual((await sizes()).filter(([action]) => action !== "focusGame"),[["size","1.0","even"],["keepSizes","",""]]);
  await upright.focus();
  for (const [key,at] of [["ArrowLeft",.48],["ArrowRight",.52],["Home",.24],["End",.76],["Enter","even"]]) {
    await page.keyboard.press(key);
    assert.deepEqual(await sizes(),[["size","1.0",String(at)],["keepSizes","",""]],key);
  }
  await page.keyboard.press("ArrowUp");
  assert.deepEqual(await sizes(),[]);
  await level.focus();
  await page.keyboard.press("ArrowDown");
  assert.deepEqual(await sizes(),[["size","0.0","0.52"],["keepSizes","",""]]);
  await page.keyboard.press("Escape");
  await check("focusGame");
  // A game that closes during a drag ends it, and the next drag works.
  await page.evaluate(()=>{ window.kept = model.dividers; });
  await page.mouse.move(500,200);
  await page.mouse.down();
  await page.evaluate(()=>{ model.split = []; model.dividers = []; });
  await page.waitForFunction(()=>!document.querySelector(".tab.shown,.divider"));
  await page.mouse.move(400,200,{steps:3});
  await page.mouse.up();
  assert.deepEqual(await sizes(),[]);
  await page.evaluate(()=>{ model.dividers = kept; });
  await upright.waitFor();
  await page.mouse.move(500,200);
  await page.mouse.down();
  await page.mouse.move(400,200);
  await page.mouse.up();
  assert.deepEqual((await sizes()).map(([action]) => action),["size","keepSizes","focusGame"]);
  await page.evaluate(()=>{ model.dividers = []; });
  await page.waitForFunction(()=>!document.querySelector(".divider"));
  await page.setViewportSize({width:480,height:36});
  // A right click opens the same menu, never the one of the browser with Print and Reload.
  await page.evaluate(()=>{
    window.browserMenus = [];
    window.addEventListener("contextmenu",event=>browserMenus.push(!event.defaultPrevented));
  });
  await opened(()=>beta.click({button:"right"}),"b",beta,false);
  await opened(()=>menu.click({button:"right"}),"a",menu,false);
  await page.evaluate(()=>getSelection().selectAllChildren(document.body));
  await page.locator("#launcher").click({button:"right"});
  assert.deepEqual(await page.evaluate(()=>[browserMenus,calls]),[[false,false,false],[]]);
  await page.evaluate(()=>getSelection().removeAllRanges());
  await menu.focus();
  await page.evaluate(()=>window.dispatchEvent(new Event("mist-focus-strip")));
  await page.waitForFunction(()=>document.activeElement.matches(".active .name"));
  assert.ok(await beta.evaluate(el=>el===document.activeElement));
  await page.keyboard.press("Escape");
  await check("focusGame");
  await opened(()=>alpha.press("Shift+F10"),"a",alpha,true);
  await menu.focus();
  await page.keyboard.press("Control+Shift+F6");
  await check("focusGame");
  assert.equal(await beta.getAttribute("aria-pressed"),"true");
  const bounds = await alpha.boundingBox();
  const tab = page.locator('[data-id="a"] .name');
  const dot = place => place.locator(".dot").evaluate(el => getComputedStyle(el).backgroundColor);
  const online = await dot(tab);
  const status = async change => {
    await page.evaluate(change => { Object.assign(model.tabs[0],change); window.start = polls; },change);
    await page.waitForFunction(() => polls >= start + 2);
  };
  assert.equal(await seen(tab),"Alpha");
  assert.ok(await tab.locator(".badge").isHidden());
  assert.equal(await tab.getAttribute("title"),"Alpha\nConnected");
  await status({unread:true, count:12, connected:false, alert:true});
  assert.equal(await seen(tab),"Alpha 12 !");
  assert.notEqual(await dot(tab),online);
  assert.equal(await dot(beta),online);
  assert.equal(await tab.getAttribute("title"),"Alpha\nOffline\nUnread: 12\nScript attention");
  assert.equal(await tab.getAttribute("aria-description"),"Offline, Unread: 12, Script attention");
  assert.ok(await menu.evaluate(el => el === document.activeElement));
  await status({count:99});
  assert.equal(await seen(tab),"Alpha 99 !");
  // A long name gives way, not the badge.
  await status({count:100, name:"A very long profile name that cannot fit"});
  assert.match(await seen(tab),/ 99\+ !$/);
  assert.ok(await tab.evaluate(el => {
    const [, label, badge, alert] = Array.from(el.children, part => part.getBoundingClientRect());
    return el.children[1].scrollWidth > el.children[1].clientWidth && label.right <= badge.left &&
      badge.right <= alert.left && alert.right <= el.getBoundingClientRect().right;
  }));
  await status({unread:false, count:0, connected:true, alert:false, name:"Alpha"});
  assert.equal(await seen(tab),"Alpha");
  assert.equal(await dot(tab),online);
  assert.equal(await tab.getAttribute("title"),"Alpha\nConnected");
  assert.equal(await tab.getAttribute("aria-description"),null);
  assert.deepEqual(await tab.boundingBox(),bounds);
  await choose("reorder");
  await check("reorder","a","");
  await choose("move","dst");
  await check("move","a","dst");
  await choose("detach");
  await check("detach","a");
  // The tab can be gone by the time the player chooses.
  await choose("detach","","gone");
  await choose("close");
  assert.equal(await page.textContent("#question"),"Close Alpha?");
  // The host shows a hidden strip for as long as something is asked.
  await check("asking");
  // An open question is answered first.
  await choose("detach");
  await page.keyboard.press("Escape");
  await check("answered");
  assert.deepEqual(await page.evaluate(()=>calls),[]);
  await choose("close");
  await check("asking");
  await page.click("#accept");
  await check("close","a");
  await check("answered");
  const startTear = async () => {
    await page.keyboard.down("Shift");
    await alpha.hover();
    await page.mouse.down();
    await page.mouse.move(80,90,{steps:4});
    assert.equal(await page.getAttribute("main","data-tear"),"release");
  };
  for (const cancel of ["Escape","Shift","back","blur"]) {
    await startTear();
    if (cancel==="Escape") await page.keyboard.press("Escape");
    if (cancel==="Shift") await page.keyboard.up("Shift");
    if (cancel==="back") await page.mouse.move(80,18);
    if (cancel==="blur") await page.evaluate(()=>window.dispatchEvent(new Event("blur")));
    await page.mouse.up();
    await page.keyboard.up("Shift");
    assert.equal(await page.getAttribute("main","data-tear"),null);
    assert.deepEqual(await page.evaluate(()=>calls),[]);
  }
  await page.keyboard.down("Shift");
  await alpha.hover();
  await page.mouse.down();
  await page.keyboard.up("Shift");
  await page.mouse.up();
  assert.deepEqual(await page.evaluate(()=>calls),[]);
  await startTear();
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await check("detach","a");
  await beta.dragTo(alpha);
  await check("reorder","b","a");
  const dataTransfer = await page.evaluateHandle(() => {
    const data = new DataTransfer();
    data.setData("text/plain","external");
    return data;
  });
  for (const [element,target] of [[alpha,"a"], [page.locator("#tabs"),""]]) {
    await element.dispatchEvent("dragover",{dataTransfer});
    await element.dispatchEvent("drop",{dataTransfer});
    await check("receive","external",target);
  }
  await page.getByRole("button",{name:"Find a profile"}).click();
  const query = page.locator("#filter");
  const result = page.locator("#match");
  await query.fill("beta");
  assert.equal(await seen(result),"1/1 <b>Beta</b>");
  assert.equal(await result.locator("b").count(),0);
  await query.press("Enter");
  await check("select","b");
  await page.locator("#switch").focus();
  await page.keyboard.press("Control+f");
  assert.equal(await query.inputValue(),"");
  await query.press("ArrowDown");
  assert.equal(await seen(result),"1/2 Alpha");
  await query.press("ArrowUp");
  assert.equal(await seen(result),"2/2 <b>Beta</b>");
  await page.locator("#scope").selectOption("alert");
  assert.ok(await result.isDisabled());
  await page.evaluate(() => { model.tabs[0].alert = true; });
  await page.waitForFunction(() => Array.from(document.querySelectorAll("#match > :not([hidden])"),part => part.textContent).filter(Boolean).join(" ") === "1/1 Alpha !");
  await result.click();
  await check("select","a");
  await page.click("#switch");
  await query.fill("not present");
  await query.press("Escape");
  assert.ok(await page.isHidden("#finder"));
  assert.equal(await query.inputValue(),"");
  await page.click("#launcher");
  await check("launcher");
  await page.click("#window");
  await check("asking");
  assert.doesNotMatch(await page.textContent("#prompt"),/Files/);
  await page.click("#accept");
  await check("closeWindow","","a,b");
  await check("answered");
  // Texts that are not saved are named, and a window with a single game asks too.
  const all = await page.evaluate(() => { const all = model.tabs; model.tabs[1].unsaved = true; window.start = polls; return all; });
  await page.waitForFunction(() => polls > start);
  await page.click("#window");
  await check("asking");
  assert.match(await page.textContent("#prompt"),new RegExp(`Changes in Files are not saved: ${all[1].name}\\.`));
  await page.click("#cancel");
  await check("cancelClose");
  await page.evaluate(() => { window.both = model.tabs; window.was = model.active; model.tabs = [both[1]]; model.active = both[1].id; window.start = polls; });
  await page.waitForFunction(() => polls > start);
  await page.click("#window");
  await check("asking");
  assert.match(await page.textContent("#prompt"),/Changes in Files are not saved\./);
  // F6 in the game comes to the question.
  await page.evaluate(() => {
    document.activeElement.blur();
    window.dispatchEvent(new Event("mist-focus-strip"));
  });
  await page.waitForFunction(() => document.activeElement.id === "cancel");
  await page.click("#cancel");
  await check("cancelClose");
  await page.evaluate(() => { both[1].unsaved = false; model.tabs = both; model.active = was; window.start = polls; });
  await page.waitForFunction(() => polls > start);
  await page.click("#switch");
  await query.fill("beta");
  await page.evaluate(() => { model.confirmClose = true; });
  await page.click("#cancel");
  await check("asking");
  await check("cancelClose");
  await page.evaluate(() => { window.start = polls; });
  await page.waitForFunction(() => polls > start);
  assert.ok(await page.isHidden("#prompt"));
  await page.evaluate(() => {
    model.confirmClose = false;
    model.tabs[0].name = "Long".repeat(100);
    window.start = polls;
  });
  await page.waitForFunction(() => polls > start);
  await page.evaluate(() => { model.confirmClose = true; });
  await page.click("#accept");
  await check("asking");
  await check("closeWindow","","a,b");
  await check("answered");
  assert.deepEqual(await page.evaluate(() => [document.documentElement.scrollHeight, calls]),[36,[]]);
  await page.evaluate(() => {
    model.confirmClose = false;
    for (let i = 0; i < 12; i++) model.tabs.push({id:String(i),name:"Profile " + i,connected:true});
    model.active = "11";
  });
  await page.waitForFunction(() => document.querySelector("#tabs").scrollLeft > 0);
  const strip = page.locator("#tabs");
  await strip.hover();
  await page.mouse.wheel(0,-3000);
  await page.waitForFunction(() => document.querySelector("#tabs").scrollLeft === 0);
  await strip.locator(".name").first().focus();
  await page.keyboard.press("End");
  assert.deepEqual(await page.evaluate(()=>calls),[]);
  assert.ok(await strip.evaluate(el => el.scrollLeft > 0 && el.lastElementChild.contains(document.activeElement)));
  await page.keyboard.press("Home");
  assert.deepEqual(await page.evaluate(()=>calls),[]);
  await page.keyboard.press("Enter");
  await check("select","a");
  assert.ok(await strip.evaluate(el => el.scrollLeft === 0 && el.firstElementChild.contains(document.activeElement)));
  assert.equal(await page.evaluate(() => document.documentElement.scrollHeight),36);
  assert.ok(await page.isHidden("#prompt"));
  await page.click("#switch");
  await query.fill("Profile 1");
  await query.press("ArrowDown");
  assert.match(await seen(result),/Profile 10$/);
  await page.evaluate(() => model.tabs.reverse());
  await page.waitForFunction(() => document.querySelector("#tabs .tab").dataset.id === "11");
  assert.match(await seen(result),/Profile 10$/);
  await query.press("Enter");
  await check("select","10");
  await page.evaluate(() => { window.applyOrder = true; model.tabs.find(t => t.id === "a").name = "Alpha"; });
  await page.locator("#switch").focus();
  await page.keyboard.press("Control+9");
  await check("select","a");
  await page.keyboard.press("Control+1");
  await check("select","11");
  await page.keyboard.press("Control+8");
  await check("select","4");
  await alpha.focus();
  const move = async (key,target,index) => {
    await page.keyboard.press("Control+Shift+" + key);
    await check("reorder","a",target);
    await page.waitForFunction(i => document.querySelector("#tabs").children[i].dataset.id === "a",index);
    assert.ok(await alpha.evaluate(el => el === document.activeElement));
    assert.equal(await alpha.getAttribute("aria-pressed"), "false");
    const rect = await alpha.boundingBox();
    const area = await strip.boundingBox();
    assert.ok(rect.x >= area.x-1 && rect.x + rect.width <= area.x + area.width + 1);
  };
  await move("Home","11",0);
  await page.keyboard.press("Control+Shift+ArrowLeft");
  await move("ArrowRight","10",1);
  await move("ArrowLeft","11",0);
  await move("End","",13);
  await page.keyboard.press("Control+Shift+ArrowRight");
  await page.click("#switch");
  await query.press("Control+1");
  await query.press("Control+Shift+Space");
  assert.ok(await query.isVisible());
  assert.deepEqual(await page.evaluate(() => calls),[]);
  // Reordering inactive tabs and previewing search results never change recency.
  await query.press("Escape");
  assert.equal(await recent.getAttribute("aria-label"),"Return to Profile 11");
  await page.evaluate(() => { model.tabs = model.tabs.filter(t => t.id !== "11"); });
  await page.waitForFunction(() => document.querySelector("#recent").ariaLabel === "Return to Alpha");
  await page.evaluate(() => { model.tabs.push({id:"11",name:"Profile 11",connected:true}); });
  await page.waitForFunction(() => document.querySelector('[data-id="11"]'));
  // Returning a detached profile does not restore its history entry.
  await page.locator("#switch").focus();
  await page.keyboard.press("Control+Shift+f");
  const scope = page.locator("#scope");
  assert.equal(await scope.inputValue(),"recent");
  assert.match(await seen(result),/^1\/3 Alpha !$/);
  await query.press("ArrowDown");
  assert.match(await seen(result),/^2\/3 Profile 10$/);
  await query.fill("profile");
  assert.equal(await seen(result),"1/1 Profile 10");
  await query.press("Escape");
  assert.deepEqual(await page.evaluate(() => calls),[]);
  await page.click("#switch");
  assert.equal(await scope.inputValue(),"all");
  assert.deepEqual(await scope.locator("option").evaluateAll(all=>all.map(o=>o.value)),
    ["all","recent","online","unread","alert","offline"]);
  await page.evaluate(() => { for (const tab of model.tabs) tab.connected = tab.id === "a"; window.start = polls; });
  await page.waitForFunction(() => polls >= start + 2);
  await scope.selectOption("online");
  assert.equal(await seen(result),"1/1 Alpha !");
  await scope.selectOption("recent");
  assert.match(await seen(result),/^1\/3 Alpha !$/);
  await query.press("Escape");
  await recent.click();
  await check("select","a");
  const unread = page.locator("#unread");
  assert.ok(await unread.isDisabled());
  assert.equal(await unread.locator(".badge").textContent(),"0");
  await page.evaluate(() => {
    for (const tab of model.tabs) {
      tab.unread = ["a","10","4"].includes(tab.id);
      tab.alert = tab.id === "11";
    }
  });
  await page.waitForFunction(() => document.querySelector("#unread").textContent === "2");
  await page.click("#switch");
  await query.press("Control+,");
  await query.press("Escape");
  assert.deepEqual(await page.evaluate(() => calls),[]);
  await unread.click();
  await check("select","10");
  assert.ok(await strip.locator('[data-id="10"] .name').evaluate(el=>el===document.activeElement));
  await page.evaluate(() => {
    model.tabs.find(t=>t.id==="10").unread=false;
    model.tabs.find(t=>t.id==="a").unread=false;
  });
  await page.waitForFunction(() => document.querySelector("#unread").textContent === "1");
  await page.keyboard.press("Control+,");
  await check("select","4");
  await page.waitForFunction(() => document.querySelector("#unread").disabled);
  await page.keyboard.press("Control+.");
  assert.deepEqual(await page.evaluate(() => calls),[]);
  await page.evaluate(() => { model.active="a"; model.tabs = model.tabs.filter(t => t.id === "a"); });
  await page.waitForFunction(() => document.querySelector("#recent").disabled);
  await page.keyboard.down("Shift");
  await alpha.hover();
  await page.mouse.down();
  assert.equal(await page.getAttribute("main","data-tear"),null);
  await page.mouse.move(80,90);
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await alpha.press("Control+Shift+f");
  assert.ok(await result.isDisabled());
  await query.press("Enter");
  await query.press("Escape");
  await alpha.press("Control+Shift+Space");
  assert.deepEqual(await page.evaluate(() => calls),[]);
  // The menu becomes a close button while Close is all it would offer.
  const only = strip.locator('[data-id="a"] .menu');
  assert.deepEqual([await only.textContent(),await only.getAttribute("aria-label"),await only.getAttribute("aria-haspopup")],
    ["▾","Actions for Alpha","menu"]);
  await page.evaluate(() => { model.windows = []; });
  await page.waitForFunction(() => document.querySelector("#tabs .menu").textContent === "×");
  assert.deepEqual([await only.getAttribute("aria-label"),await only.getAttribute("title"),await only.getAttribute("aria-haspopup")],
    ["Close Alpha","Close Alpha",null]);
  await only.click();
  assert.equal(await page.textContent("#question"),"Close Alpha?");
  await check("asking");
  await page.click("#accept");
  await check("close","a");
  await check("answered");
  await page.evaluate(() => { model.windows = [{id:"dst",name:"Other"}]; });
  await page.waitForFunction(() => document.querySelector("#tabs .menu").textContent === "▾");
  await opened(()=>only.click(),"a",only,true);
  // An error is asked about like the rest, but failing to say so is not a new error.
  await page.evaluate(() => {
    const real = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async (command,args) => {
      if (command !== "profile_tabs" || args.action === "list") return real(command,args);
      calls.push(args);
      throw Error("Refused");
    };
  });
  await page.click("#launcher");
  await page.waitForFunction(() => document.querySelector("#question").textContent === "Could not complete tab action");
  await check("launcher");
  await check("asking");
  await page.click("#cancel");
  await check("answered");
  assert.ok(await page.isHidden("#prompt"));
  assert.deepEqual(await page.evaluate(() => calls),[]);
  // The host asks for the tabs at once. The finder goes with the second tab.
  await page.evaluate(() => { model.tabs.push({id:"b",name:"Beta",connected:true}); window.dispatchEvent(new Event("mist-refresh")); });
  await page.waitForFunction(() => document.querySelectorAll("#tabs .tab").length === 2);
  await page.click("#switch");
  await page.evaluate(() => { model.tabs.pop(); });
  await page.waitForFunction(() => document.querySelectorAll("#tabs .tab").length === 1);
  assert.ok(await page.isHidden("#finder"));
  assert.deepEqual(errors,[]);
} finally {
  await browser.close();
}
