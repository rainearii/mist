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
    window.model = {
      active:"a", tabs:[{id:"a",name:"Alpha"}, {id:"b",name:"<b>Beta</b>"}],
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
  await page.evaluate(()=>{ model.split = []; });
  await page.waitForFunction(()=>!document.querySelector(".tab.shown"));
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
  const marks = alpha.locator(".status span:visible");
  assert.equal(await marks.count(),0);
  await page.evaluate(() => {
    Object.assign(model.tabs[0], {unread:true, connected:false, alert:true});
    window.start = polls;
  });
  await page.waitForFunction(() => polls >= start + 2);
  assert.deepEqual(await marks.allTextContents(),["●","○","!"]);
  assert.equal(await alpha.getAttribute("title"),"Alpha\n● Unread output\n○ Offline\n! Script attention");
  assert.equal(await alpha.getAttribute("aria-description"),"Unread output, Offline, Script attention");
  assert.deepEqual(await alpha.boundingBox(),bounds);
  assert.ok(await menu.evaluate(el => el === document.activeElement));
  await page.evaluate(() => {
    Object.assign(model.tabs[0], {unread:false, connected:true, alert:false});
    window.start = polls;
  });
  await page.waitForFunction(() => polls > start);
  assert.equal(await marks.count(),0);
  assert.equal(await alpha.getAttribute("title"),"Alpha");
  assert.equal(await alpha.getAttribute("aria-description"),null);
  assert.deepEqual(await alpha.boundingBox(),bounds);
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
  assert.equal(await result.textContent(),"1/1 <b>Beta</b>");
  assert.equal(await result.locator("b").count(),0);
  await query.press("Enter");
  await check("select","b");
  await page.locator("#switch").focus();
  await page.keyboard.press("Control+f");
  assert.equal(await query.inputValue(),"");
  await query.press("ArrowDown");
  assert.equal(await result.textContent(),"1/2 Alpha");
  await query.press("ArrowUp");
  assert.equal(await result.textContent(),"2/2 <b>Beta</b>");
  await page.locator("#scope").selectOption("alert");
  assert.ok(await result.isDisabled());
  await page.evaluate(() => { model.tabs[0].alert = true; });
  await page.waitForFunction(() => document.querySelector("#match").textContent === "1/1 ! Alpha");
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
  await page.click("#accept");
  await check("closeWindow","","a,b");
  await check("answered");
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
    for (let i = 0; i < 12; i++) model.tabs.push({id:String(i),name:"Profile " + i});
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
  assert.match(await result.textContent(),/Profile 10$/);
  await page.evaluate(() => model.tabs.reverse());
  await page.waitForFunction(() => document.querySelector("#tabs .tab").dataset.id === "11");
  assert.match(await result.textContent(),/Profile 10$/);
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
  await page.evaluate(() => { model.tabs.push({id:"11",name:"Profile 11"}); });
  await page.waitForFunction(() => document.querySelector('[data-id="11"]'));
  // Returning a detached profile does not restore its history entry.
  await page.locator("#switch").focus();
  await page.keyboard.press("Control+Shift+f");
  const scope = page.locator("#scope");
  assert.equal(await scope.inputValue(),"recent");
  assert.match(await result.textContent(),/^1\/3 ! Alpha$/);
  await query.press("ArrowDown");
  assert.match(await result.textContent(),/^2\/3 Profile 10$/);
  await query.fill("profile");
  assert.equal(await result.textContent(),"1/1 Profile 10");
  await query.press("Escape");
  assert.deepEqual(await page.evaluate(() => calls),[]);
  await page.click("#switch");
  assert.equal(await scope.inputValue(),"all");
  assert.deepEqual(await scope.locator("option").evaluateAll(all=>all.map(o=>o.value)),
    ["all","recent","online","unread","alert","offline"]);
  await scope.selectOption("online");
  assert.equal(await result.textContent(),"1/1 ! Alpha");
  await scope.selectOption("recent");
  assert.match(await result.textContent(),/^1\/3 ! Alpha$/);
  await query.press("Escape");
  await recent.click();
  await check("select","a");
  const unread = page.locator("#unread");
  assert.ok(await unread.isDisabled());
  await page.evaluate(() => {
    for (const tab of model.tabs) {
      tab.unread = ["a","10","4"].includes(tab.id);
      tab.alert = tab.id === "11";
    }
  });
  await page.waitForFunction(() => document.querySelector("#unread").textContent === "● 2");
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
  await page.waitForFunction(() => document.querySelector("#unread").textContent === "● 1");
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
      if (args.action === "list") return real(command,args);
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
  await page.evaluate(() => { model.tabs.push({id:"b",name:"Beta"}); window.dispatchEvent(new Event("mist-refresh")); });
  await page.waitForFunction(() => document.querySelectorAll("#tabs .tab").length === 2);
  await page.click("#switch");
  await page.evaluate(() => { model.tabs.pop(); });
  await page.waitForFunction(() => document.querySelectorAll("#tabs .tab").length === 1);
  assert.ok(await page.isHidden("#finder"));
  assert.deepEqual(errors,[]);
} finally {
  await browser.close();
}
