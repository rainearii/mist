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
import { quit } from "./quit.mjs";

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
let child, socket;
try {
  const saved = path.join(home, "commands.json");
  const script = path.join(home, "character.lua");
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  for(const round of [1,2]){
    fs.writeFileSync(script, `
      assert(getCharacterName()=="Pilot")
      tempKey(mudlet.key.F8,function() send("profileF8",false) end)
      if ${round} == 2 then
        local host, port, tls = getIrcServer()
        assert(host == "chat.example.org" and port == 7000 and tls)
        assert(getIrcNick() == "Pilot" and getIrcChannels()[2] == "#crew")
        assert(not openIRC())
      end
      assert(getServerEncoding()=="${round===1?"ISO-8859-1":"windows-1252"}",getServerEncoding())
      assert(getSaveCommandHistory("main"))
    `);
    let diagnostics="",received="";
    const peer=once(server,"connection");
    child=spawn(binary,["127.0.0.1",String(server.address().port),"--web","--home",home,...(round===1?["--irc"]:[]),
      "--encoding","latin1","--character","Pilot","--history",saved,"--script",script],
      {stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data",chunk=>diagnostics+=chunk.toString());
    await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
    [socket]=await peer;
    socket.on("data",chunk=>received+=chunk.toString("latin1"));
    const page=await browser.newPage({colorScheme:"dark"});
    page.setDefaultTimeout(5000);
    await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
    const field=page.locator("#line:enabled");
    await field.waitFor();
    async function failOnePoll() {
      await page.route("**/state",route=>route.abort(),{times:1});
      await page.waitForSelector("#line:disabled");
      await field.waitFor();
    }
    if(round===1){
      assert.ok(await page.isHidden("#side"));
      assert.equal(await page.locator("#surface").evaluate(n=>getComputedStyle(n).backgroundColor),"rgb(0, 0, 0)");
      assert.equal(await page.locator("#log").evaluate(n=>getComputedStyle(n).fontSize),"18px");
      assert.ok(await page.locator("#workspace").evaluate(n=>n.clientHeight>innerHeight-115 && n.clientWidth===innerWidth));
      // Every field in Preferences shows where to type.
      assert.deepEqual(await page.locator("#display fieldset input:not([type=checkbox],[type=color],[type=radio],[type=range],[type=file])")
        .evaluateAll(all=>all.filter(n=>getComputedStyle(n).borderTopWidth!=="1px").map(n=>n.name||n.id)),[]);
      await field.press("F10");
      assert.ok(await page.isVisible("#quit"));
      await page.keyboard.press("F10");
      await page.click("#log");
      await page.keyboard.type("look");
      assert.equal(await field.inputValue(),"look");
      await field.fill("login player fake-pass");
      await field.press("Enter");
      assert.equal(await field.inputValue(),"");
      await page.click("#help-menu summary");
      await page.click("#help-open");
      await page.waitForSelector("#game-help[open]");
      await page.keyboard.press("Escape");
      await page.waitForSelector("#line:focus");
      socket.write("Review test line\r\n");
      await page.waitForSelector("#review-output:enabled",{state:"attached"});
      await page.focus("#tools-menu summary");
      for (const id of ["palette-open","script-editor","automation-triggers","automation-aliases","automation-timers","automation-scripts","automation-keys","variables-open","highlights-open","package-manager-open","backups-open","notepad-open","show-map"]) {
        await page.keyboard.press("ArrowDown");
        await page.waitForSelector("#"+id+":focus");
      }
      await page.keyboard.press("Escape");
      assert.ok(await page.isHidden("#highlights-open"));
      await field.press("Alt+m");
      assert.ok(await page.isVisible("#side"));
      await page.click(':is(#toggle,#toolbar [data-for="show-map"]):visible');
    }
    await page.click("#options-menu summary");
    await page.locator("#display-open").click();
    const display = page.locator("#display");
    const font = display.locator("[name=font]");
    if(round===1){
      assert.equal(await display.locator("[name=bufferLines]").inputValue(),"10000");
      await page.click("#pref-main");
      await display.locator("[name=bufferLines]").fill("2500");
      await display.locator("[name=blankLines]").selectOption("collapse");
      await display.locator("[name=controlPictures]").check();
      await display.locator("[name=columns]").fill("72");
      await page.click("#pref-appearance");
      await font.fill("20");
      await page.click("#pref-privacy");
      const host = display.locator("[name=ircHost]");
      await host.fill("nick:password@chat.example.org");
      assert.ok(await host.evaluate(e=>!e.validity.valid));
      await host.fill("chat.example.org");
      await display.locator("[name=ircPort]").fill("7000");
      assert.ok(await display.locator("[name=ircTls]").isChecked());
      await display.locator("[name=ircNick]").fill("Pilot");
      const channels = display.locator("[name=ircChannels]");
      await channels.fill("#party password");
      assert.ok(await channels.evaluate(e=>!e.validity.valid));
      await channels.fill("#party, #crew, #party");
      await page.click("#pref-general");
      await display.locator("[name=logHtml]").selectOption("true");
      const template = display.locator("[name=logTemplate]");
      await template.fill("../outside");
      assert.ok(await template.evaluate(e=>!e.validity.valid));
      await template.fill("hunt-%Y%m%d");
      assert.match(await display.locator("#log-name-preview").textContent(),/session-hunt-\d{8}--\d+-0\.html/);
      await page.click("#pref-appearance");
      await display.locator("[name=family]").selectOption("courier");
      assert.match(await page.locator("#pref-sample").evaluate(n=>n.style.fontFamily),/Courier/);
      const searchFont = page.locator("#font-search");
      await page.waitForFunction(()=>document.querySelector("#font-matches").length>150);
      await searchFont.fill("not-a-real-font");
      assert.equal(await page.isVisible("#font-actions"),false);
      await searchFont.fill("jetbrainsmono");
      assert.equal(await page.getAttribute("#font-preview","href"),"https://www.programmingfonts.org/#jetbrainsmono");
      assert.equal(await page.getAttribute("#font-source","href"),"https://fonts.google.com/specimen/JetBrains+Mono");
      assert.equal(await page.getAttribute("#font-source","rel"),"noopener noreferrer");
      // Keep the font site offline and verify the console stays private.
      await page.context().route("https://fonts.google.com/**",route=>route.fulfill({body:"OK",contentType:"text/html"}));
      const popup=page.waitForEvent("popup");
      await page.click("#font-source");
      const fontPage=await popup;
      await fontPage.waitForLoadState();
      assert.equal(await fontPage.evaluate(()=>document.referrer),"");
      assert.equal(await fontPage.evaluate(()=>window.opener),null);
      await fontPage.close();
      await searchFont.fill("Luculent");
      assert.equal(await page.isVisible("#font-source"),false);
      await searchFont.fill("DejaVu Mono");
      await page.click("#font-use");
      const local=display.locator("[name=localFont]");
      assert.equal(await local.inputValue(),"DejaVu Sans Mono");
      assert.match(await page.textContent("#font-check"),/equal widths|unavailable/);
      await local.fill("Mistral Test Nonexistent 878");
      assert.match(await page.textContent("#font-check"),/unavailable/);
      await local.fill('Bad"Name');
      assert.equal(await local.evaluate(n=>n.validity.valid),false);
      await local.fill("DejaVu Sans Mono");
      assert.match(await page.locator("#pref-sample").evaluate(n=>n.style.fontFamily),/DejaVu Sans Mono/);
      await display.locator("[name=spacing]").fill("150");
      await page.click("#pref-input");
      await display.locator("[name=inputSize]").fill("23");
      await display.locator("[name=inputConsoleFont]").check();
      await display.locator("[name=compactInput]").check();
      const setColor = (key,value)=>display.locator("[name="+key+"]").evaluate((n,v)=>{
        n.value=v;
        n.dispatchEvent(new Event("input",{bubbles:true}));
      },value);
      await setColor("inputBackground","#000000");
      await setColor("inputForeground","#000000");
      assert.ok(await page.isVisible("#input-contrast"));
      await page.click("#reset-input-colors");
      assert.ok(await page.isHidden("#input-contrast"));
      await setColor("inputForeground","#abcdef");
      await setColor("inputBackground","#112233");
      await setColor("inputSelected","#ffeedd");
      await setColor("inputSelection","#003366");
      await setColor("inputCaret","#00ff00");
      assert.ok(await page.isHidden("#input-contrast"));
      assert.match(await page.locator("#input-sample").evaluate(n=>getComputedStyle(n).fontFamily), /DejaVu Sans Mono/);
      assert.ok(await display.locator("[name=selectHistory]").isChecked());
      await display.locator("[name=completion]").uncheck();
      await page.click("#pref-media");
      await display.locator("[name=muteGame]").check();
      await page.click("#pref-connection");
      await display.locator("[name=ignoreGa]").check();
      await page.click("#pref-editor");
      const luaSample = display.locator("#lua-sample");
      await setColor("luaKeyword","#191919");
      assert.match(await page.innerText("#lua-contrast"),/Keywords/);
      await page.click("#reset-editor-colors");
      assert.ok(await page.isHidden("#lua-contrast"));
      assert.equal(await page.inputValue("[name=luaKeyword]"),"#ce9aff");
      await page.click("#light-editor-colors");
      assert.ok(await page.isHidden("#lua-contrast"));
      await setColor("luaKeyword","#352673");
      assert.equal(await luaSample.locator(".lua-keyword").first().evaluate(e=>getComputedStyle(e).color),"rgb(53, 38, 115)");
      await display.locator("[name=editorNumbers]").uncheck();
      await display.locator("[name=editorSyntax]").uncheck();
      assert.ok(await luaSample.locator(".lua-gutter").first().isHidden());
      assert.equal(await luaSample.locator(".lua-keyword").first().evaluate(e=>getComputedStyle(e).color),"rgb(32, 40, 49)");
      await display.locator("[name=editorTab]").fill("4");
      assert.ok(!await display.locator("[name=editorAuto]").isChecked());
      assert.ok(await display.locator("[name=editorApi]").isChecked());
      await display.locator("[name=editorAuto]").check();
      await display.locator("[name=editorMin]").fill("4");
      await page.click("#pref-shortcuts");
      await display.locator("[name=f3Search]").check();
      assert.ok((await page.textContent("#pref-keys")).includes("Alt+P"));
      assert.ok((await page.textContent("#pref-keys")).includes("Ctrl+K"));
      const mapKey = page.locator("#bind-show-map");
      assert.equal(await page.locator("#pref-keys select").count(),49);
      await page.selectOption("#bind-automation-scripts","Alt+M");
      assert.equal(await mapKey.evaluate(n=>n.checkValidity()),false);
      await mapKey.selectOption("Alt+P");
      assert.match(await page.textContent("#key-conflicts"),/Alt\+P/);
      assert.equal(await mapKey.evaluate(n=>n.checkValidity()),false);
      // The keys of screen reader mode are free without it, and come back.
      const placeKey = page.locator("#bind-reader-place");
      assert.ok(await placeKey.isHidden());
      await mapKey.selectOption("Alt+W");
      assert.deepEqual(await page.evaluate(()=>["show-map","reader-place"].map(id=>{
        const key=document.getElementById("bind-"+id); return [key.value,key.checkValidity()];
      })),[["Alt+W",true],["",true]]);
      await mapKey.selectOption("Alt+M");
      assert.equal(await placeKey.inputValue(),"Alt+W");
      await page.click("#reset-menu-keys");
      assert.equal(await mapKey.inputValue(),"Alt+M");
      assert.equal(await page.inputValue("#bind-automation-scripts"),"");
      await page.selectOption("#bind-help-open","Shift+F8");
      await page.selectOption("#bind-automation-scripts","Alt+Z");
      await page.fill("#pref-search","Alt+Z");
      await page.locator("#pref-search").press("Enter");
      assert.equal(await page.evaluate(()=>document.activeElement.id),"bind-automation-scripts");
      await page.click("#pref-shortcuts");
      await mapKey.selectOption("Ctrl+Alt+Shift+J");
      await page.selectOption("#bind-compactInput","Alt+2");
      await page.selectOption("#bind-mute","Ctrl+Alt+Shift+J");
      assert.equal(await mapKey.evaluate(n=>n.checkValidity()),false);
      await page.selectOption("#bind-mute","F8");
      assert.equal(await mapKey.locator('option[value="F7"],option[value="F10"],option[value="Alt+F4"]').count(),0);
      await page.selectOption("#bind-display-open","Shift+F9");
      assert.equal(await mapKey.evaluate(n=>n.checkValidity()),true);
      await page.selectOption("#bind-quit","");
      assert.equal(await page.locator("#bind-emergency").count(),0);
      await page.click("#pref-appearance");
      // Blinking follows its own switch and the reduced motion switch.
      socket.write("\x1b[5mSlowBlink\x1b[0m \x1b[6mFastBlink\x1b[0m still\r\n");
      await page.getByText("FastBlink",{exact:true}).waitFor();
      const blinking=()=>page.evaluate(()=>["blink-slow","blink-fast"].map(c=>getComputedStyle(document.querySelector("#log ."+c)).animationName));
      const menuHeight=()=>page.locator("#menubar").evaluate(n=>n.getBoundingClientRect().height);
      assert.deepEqual(await blinking(),["text-blink","text-blink"]);
      const normalMenu=await menuHeight();
      assert.equal(await display.locator("[name=iconSize]").inputValue(),"100");
      await display.locator("[name=iconSize]").fill("201");
      assert.equal(await display.locator("[name=iconSize]").evaluate(n=>n.checkValidity()),false);
      await display.locator("[name=iconSize]").fill("150");
      await page.click("#pref-access");
      await display.locator("[name=blink]").uncheck();
      await page.click("#pref-privacy");
      assert.equal(await display.locator("[name=discordStatus]").inputValue(),"off");
      const discordId=display.locator("[name=discordId]");
      await discordId.fill("not a number");
      assert.equal(await discordId.evaluate(n=>n.checkValidity()),false);
      await discordId.fill(" 123456789012345678 ");
      await display.locator("[name=discordStatus]").selectOption("game");
      await page.click("#pref-access");
      await display.locator("[name=reduceMotion]").check();
      await page.fill("#pref-search","nonsense");
      assert.ok(await page.isVisible("#pref-empty"));
      await page.fill("#pref-search","encoding");
      assert.ok(await page.isVisible("#display-encoding"));
      await page.keyboard.press("Escape");
      await page.click("#pref-connection");
      assert.match(await page.innerText("#current-encoding"),/ISO-8859-1/);
      await page.selectOption("#display-encoding","windows-1252");
      await page.click("#pref-map");
      await display.locator("[name=grid]").check();
      await page.click("#pref-main");
      await display.locator("[name=rejoin]").fill("72");
      await display.locator("[name=timestamps]").check();
      await page.locator("#display-apply").click();
      await display.waitFor({state:"hidden"});
      await page.waitForFunction(()=>getComputedStyle(document.querySelector("#log")).fontSize==="20px");
      assert.ok(!fs.existsSync(path.join(home,"display.json")));
      assert.deepEqual(await blinking(),["none","none"]);
      assert.ok(await menuHeight()>normalMenu*1.3);
      await page.evaluate(()=>document.body.classList.remove("less-motion"));
      assert.deepEqual(await blinking(),["none","none"]);
      await page.evaluate(()=>document.body.classList.add("less-motion"));
      assert.equal(await page.getAttribute("#show-map","aria-keyshortcuts"),"Control+Alt+Shift+J");
      assert.equal(await page.getAttribute("#quit","aria-keyshortcuts"),null);
      assert.equal(await page.getAttribute("#automation-scripts","aria-keyshortcuts"),"Alt+Z");
      await field.press("Shift+F8");
      assert.ok(await page.isVisible("#game-help"));
      await page.keyboard.press("Escape");
      await page.locator("#game-help").waitFor({state:"hidden"});
      assert.ok(await page.isHidden("#side"));
      await field.press("Alt+m");
      await field.press("Control+Alt+j");
      assert.ok(await page.isHidden("#side"));
      await field.press("Control+Alt+Shift+j");
      assert.ok(await page.isVisible("#side"));
      await field.press("Control+Alt+Shift+j");
      assert.ok(await page.isHidden("#console-foot"));
      assert.ok(await page.isHidden("#find-dock"));
      socket.write("BeforeBlank\r\n\r\n\r\nAfterBlank\r\n");
      await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("AfterBlank"));
      const blanks = page.locator("#log > div").filter({hasText:"BeforeBlank"});
      assert.deepEqual(await blanks.evaluate(row=>{
        const a=row.nextElementSibling,b=a.nextElementSibling;
        return [a.offsetHeight>0,b.offsetHeight===0,b.nextElementSibling.textContent.includes("AfterBlank")];
      }),[true,true,true]);
      socket.write("F3match F3match F3match\r\n");
      await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("F3match"));
      await field.press("F3");
      const find = page.locator("#find-input");
      await find.fill("F3match");
      assert.equal(await page.textContent("#find-count"),"3 / 3");
      await find.press("F3");
      assert.equal(await page.textContent("#find-count"),"1 / 3");
      await find.press("Shift+F3");
      assert.equal(await page.textContent("#find-count"),"3 / 3");
      await find.press("Escape");
      assert.ok(await page.isHidden("#find-dock"));
      await field.dispatchEvent("keydown",{key:"2",code:"Numpad2",location:3,altKey:true});
      assert.ok(await page.isHidden("#find-dock"));
      await field.press("Alt+2");
      await page.waitForSelector("body:not(.compact-input)");
      assert.ok(await page.isVisible("#find-dock"));
      await field.press("Alt+2");
      await page.waitForSelector("body.compact-input");
      const muted = await page.getAttribute("#mute","aria-pressed");
      await field.press("F8");
      await until(()=>received.includes("profileF8"));
      assert.equal(await page.getAttribute("#mute","aria-pressed"),muted);
      await field.press("Alt+p");
      await field.press("F9");
      assert.ok(await display.isHidden());
      await field.press("Shift+F9");
      await page.locator("#display-save").click();
      await display.waitFor({state:"hidden",timeout:8000});
      assert.equal(JSON.parse(fs.readFileSync(path.join(home,"display.json"))).map.grid,true);
      await page.click("#tools-menu summary");
      await page.click("#automation-scripts");
      await page.click("#ae-add");
      const code = page.locator("#ae-source");
      const hints = page.locator("#automation-editor .lua-names");
      await code.fill("");
      await code.pressSequentially("tem");
      assert.ok(await hints.isHidden());
      await code.pressSequentially("pRegex");
      assert.match(await hints.innerText(),/tempRegexTrigger/);
      await code.press("ArrowDown");
      await code.press("Enter");
      assert.equal(await code.inputValue(),"tempRegexTrigger");
      await code.press("Control+z");
      assert.equal(await code.inputValue(),"tempRegex");
      // Tab takes a name, too. A new line goes deeper in a block, and one Ctrl+Z takes it back.
      await code.fill("");
      await code.pressSequentially("tempRegexT");
      await code.press("Tab");
      assert.equal(await code.inputValue(),"tempRegexTrigger");
      await code.fill("if hp then");
      await code.press("Enter");
      assert.equal(await code.inputValue(),"if hp then\n  ");
      await code.pressSequentially("end");
      assert.equal(await code.inputValue(),"if hp then\nend");
      await code.fill("if hp then");
      await code.press("Enter");
      await code.press("Control+z");
      assert.equal(await code.inputValue(),"if hp then");
      await code.fill("funct");
      await code.press("Control+Space");
      assert.match(await hints.innerText(),/function/);
      await code.press("Escape");
      assert.ok(await hints.isHidden());
      assert.equal(await code.inputValue(),"funct");
      const draft = [
        'local north, southGate = 1, 2',
        'local function trackRoute(routeName) end',
        'local example = "function trackFake() end"',
        '--[=[ local trackGhost',
        'function trackExample() end ]=]',
        'trackRoute("home")',
        '',
      ].join("\n");
      await code.fill(draft);
      await code.pressSequentially("track");
      assert.match(await hints.innerText(),/trackRoute/);
      assert.match(await hints.innerText(),/1\/1/);
      await code.press("ArrowDown");
      await code.press("Enter");
      assert.equal(await code.inputValue(),draft+"trackRoute");
      for (const [prefix,name] of [
        [draft+"south","southGate"],
        [draft+"route","No matching names"],
        ["local function walk(routeName)\nroute","routeName"],
        ["function Guide:walk(routeTarget)\nroute","routeTarget"],
        ["for routeIndex, routeItem in pairs(data) do\nrouteI","1/2"],
        ["for routeIndex in pairs(data) do end\nroute","No matching names"],
        ["repeat local routeFlag = true until route","routeFlag"],
        ["repeat local routeFlag = true until routeFlag\nroute","No matching names"],
        ["if ok then local routeA else route","No matching names"],
        ["do local routeA do local routeB end route","routeA"],
        ["do local routeA end route","No matching names"],
        ["local t = {\nrouteKey = 5}\nroute","No matching names"],
      ]) {
        await code.fill(prefix);
        await code.press("Control+Space");
        const actual = await hints.innerText();
        assert.ok(actual.includes(name),prefix+" expected "+name+" got "+actual);
        await code.press("Escape");
      }
      await code.fill("route\nlocal routeFuture = true");
      await code.evaluate(el=>el.setSelectionRange(5,5));
      await code.press("Control+Space");
      assert.match(await hints.innerText(),/No matching names/);
      await code.press("Escape");
      await code.fill("track");
      await code.press("Control+Space");
      assert.match(await hints.innerText(),/No matching names/);
      await code.press("Escape");
      const mixed = [
        'local port = "port" -- port',
        '--[=[ port',
        'port ]=] port = [==[port]==]',
        "return 'port', port, airport",
      ].join("\n");
      await code.fill(mixed);
      const searchLua = page.locator("#ae-find-text");
      const tally = page.locator("#ae-find [role=status]").first();
      await searchLua.fill("port");
      assert.equal(await tally.innerText(),"1 of 10");
      await page.getByRole("button",{name:"Whole word",exact:true}).click();
      const codeOnly = page.getByRole("button",{name:"Code only",exact:true});
      await codeOnly.click();
      assert.equal(await tally.innerText(),"1 of 3");
      await code.press("Control+h");
      await page.fill("#ae-replace-text","dock");
      await page.getByRole("button",{name:"Replace all",exact:true}).click();
      assert.equal(await code.inputValue(),mixed.replace("local port","local dock")
        .replace("]=] port","]=] dock").replace(", port,",", dock,"));
      await searchLua.fill('dock = [==[');
      assert.equal(await tally.innerText(),"No matches");
      // A preview can navigate past the first page, including two hits
      // on one line after a character that spans two textarea offsets.
      const paged = 'dock() -- dock\n'.repeat(50)+'print("🌊"); dock(); dock()';
      await code.fill(paged);
      await searchLua.fill("dock");
      await page.getByRole("button",{name:"Preview all…"}).click();
      const preview = page.locator('dialog#ae-preview');
      assert.equal(await preview.locator("li").count(),50);
      await preview.getByText("Next page").click();
      assert.equal(await preview.locator("li").count(),2);
      assert.equal(await preview.locator('[role=status]').innerText(),"51–52 of 52");
      await preview.getByText("Previous page").click();
      await preview.getByText("Next page").click();
      await preview.getByText("Line 51:21").press("Enter");
      await preview.waitFor({state:"detached"});
      assert.equal(await code.inputValue(),paged);
      assert.equal(await tally.innerText(),"52 of 52");
      const last = paged.lastIndexOf("dock");
      assert.deepEqual(await code.evaluate(el=>[el===document.activeElement,el.selectionStart,el.selectionEnd]),
        [true,last,last+4]);
      await page.fill("#ae-replace-text","quay");
      await page.getByRole("button",{name:"Preview all…"}).click();
      await preview.getByText("Next page").click();
      await preview.getByText("Replace all in draft").click();
      assert.equal(await code.inputValue(),paged.replaceAll("dock()", "quay()"));
      await code.fill('print("dock") -- dock');
      await searchLua.fill("dock");
      assert.equal(await tally.innerText(),"No matches");
      await code.fill("dock");
      assert.equal(await tally.innerText(),"1 match");
      await code.evaluate(el=>{
        el.value = "dock" + " ".repeat(250000);
        el.dispatchEvent(new Event("input",{bubbles:true}));
      });
      assert.match(await tally.innerText(),/too large/);
      assert.ok(await page.getByRole("button",{name:"Replace all",exact:true}).isDisabled());
      await codeOnly.click();
      assert.equal(await tally.innerText(),"1 of 1");
      await searchLua.fill("");
      await code.fill('local n = 42 -- palette test');
      const colors = await code.evaluate(source=>{
        const styles = selector=>getComputedStyle(document.querySelector("#automation-editor "+selector));
        const native = getComputedStyle(source).color;
        const bg = styles(".ae-code").backgroundColor;
        document.body.classList.remove("editor-no-syntax");
        const keyword = styles(".lua-keyword").color;
        const number = styles(".lua-number").color;
        const caret = getComputedStyle(source).caretColor;
        document.body.classList.add("editor-no-syntax");
        return [native,bg,keyword,number,caret];
      });
      assert.deepEqual(colors,["rgb(32, 40, 49)","rgb(250, 251, 254)","rgb(53, 38, 115)","rgb(12, 81, 148)","rgb(32, 40, 49)"]);
      await page.click("#ae-close");
      await page.click("#ae-accept");
      await field.fill("café");
      await field.press("Enter");
      await until(()=>received.includes("café\r\n"));
      await failOnePoll();
      assert.equal(await field.inputValue(),"café");
      assert.deepEqual(await field.evaluate(i=>[i.selectionStart,i.selectionEnd]),[0,4]);
      await page.keyboard.type("next");
      assert.equal(await field.inputValue(),"next");
      await field.fill("unfinished draft");
      await field.press("Control+r");
      const search = page.locator("#recall-filter");
      await search.fill("CAFÉ");
      assert.equal(await page.locator("#recall-list").textContent(),"café");
      await search.press("Escape");
      assert.equal(await field.inputValue(),"unfinished draft");
      await page.click("#options-menu summary");
      await page.locator("#history").click();
      await search.press("Enter");
      assert.equal(await field.inputValue(),"café");
      await page.click("#options-menu summary");
      await page.locator("#history").click();
      await search.fill("private filter");
      const eye = page.locator("#reveal-password");
      assert.ok(await eye.isHidden());
      socket.write(Buffer.from([255,251,1]));
      await page.waitForSelector("#line[type=password]");
      assert.ok(await page.locator("#recall").isHidden());
      assert.equal(await search.inputValue(),"");
      assert.equal(await page.locator("#recall-list").textContent(),"");
      assert.ok(await page.locator("#history").isDisabled());
      assert.equal(received.split("café").length,2);
      await field.press("Shift+F9");
      assert.ok(await display.isHidden());
      await field.fill("temporary password");
      await failOnePoll();
      assert.equal(await field.inputValue(),"");
      assert.equal(await field.getAttribute("type"),"password");
      await field.fill("hidden");
      await eye.hover();
      await page.mouse.down();
      assert.equal(await field.getAttribute("type"),"text");
      assert.ok(await page.locator("#history").isDisabled());
      await page.mouse.move(10,10);
      await page.mouse.up();
      assert.equal(await field.getAttribute("type"),"password");
      await eye.focus();
      await page.keyboard.down("Space");
      assert.equal(await field.getAttribute("type"),"text");
      await page.keyboard.up("Space");
      assert.equal(await field.getAttribute("type"),"password");
      await page.keyboard.down("Enter");
      await field.focus();
      await page.keyboard.up("Enter");
      assert.equal(await field.getAttribute("type"),"password");
      assert.equal(await field.inputValue(),"hidden");
      await eye.hover();
      await page.mouse.down();
      await field.press("Enter");
      await until(()=>received.includes("hidden\r\n"));
      assert.equal(await field.getAttribute("type"),"password");
      assert.equal(await field.inputValue(),"");
      await page.mouse.up();
      // Neither a copy nor a cut while it shows, and the eye does not stay on for the next password.
      await field.fill("secret two");
      await eye.focus();
      await page.keyboard.down("Space");
      assert.deepEqual(await field.evaluate(input=>["copy","cut","dragstart"].map(type=>
        input.dispatchEvent(new Event(type,{bubbles:true,cancelable:true})))),[false,false,false]);
      socket.write(Buffer.from([255,252,1]));
      await page.waitForSelector("#line:not([aria-label=Password])");
      assert.equal(await field.getAttribute("type"),"text");
      socket.write(Buffer.from([255,251,1]));
      await page.waitForSelector("#line[aria-label=Password]");
      assert.equal(await field.getAttribute("type"),"password");
      assert.equal(await eye.getAttribute("aria-pressed"),"false");
      await page.keyboard.up("Space");
      // Nor if the computer turns into a tablet.
      const touch = await page.context().newCDPSession(page);
      await touch.send("Emulation.setTouchEmulationEnabled",{enabled:true,maxTouchPoints:5});
      assert.ok(await page.evaluate(()=>matchMedia("(pointer:coarse)").matches));
      socket.write("Still there?\r\n");
      await page.waitForFunction(()=>document.getElementById("log").textContent.includes("Still there?"));
      assert.equal(await field.getAttribute("type"),"password");
      await touch.send("Emulation.setTouchEmulationEnabled",{enabled:false});
      await touch.detach();
    }else{
      assert.equal(await display.locator("[name=ircChannels]").inputValue(),"#party, #crew");
      assert.equal(await font.inputValue(),"20");
      assert.equal(await display.locator("[name=columns]").inputValue(),"72");
      for(const key of ["completion","editorSyntax","editorNumbers","muteApi"])
        assert.equal(await display.locator("[name="+key+"]").isChecked(),false,key);
      for(const key of ["ignoreGa","muteGame","selectHistory","f3Search"])
        assert.ok(await display.locator("[name="+key+"]").isChecked(),key);
      assert.equal(await page.locator("body.editor-no-numbers.editor-no-syntax").count(),1);
      assert.equal(await page.getAttribute("#muteGame","aria-pressed"),"true");
      assert.equal(await page.locator("#log").evaluate(n=>n.style.getPropertyValue("--line-limit")),"72ch");
      assert.equal(await field.evaluate(e=>getComputedStyle(e).fontSize),"23px");
      assert.match(await field.evaluate(e=>getComputedStyle(e).fontFamily),/DejaVu Sans Mono/);
      assert.ok(await display.locator("[name=compactInput]").isChecked());
      assert.deepEqual(await field.evaluate(e=>{
        const s=getComputedStyle(e), selected=getComputedStyle(e,"::selection");
        return [s.color,s.backgroundColor,s.caretColor,selected.color,selected.backgroundColor];
      }),["rgb(171, 205, 239)","rgb(17, 34, 51)","rgb(0, 255, 0)","rgb(255, 238, 221)","rgb(0, 51, 102)"]);
      assert.equal(await page.locator("#log").evaluate(e=>getComputedStyle(e).lineHeight),"30px");
      assert.match(await page.locator("#log").evaluate(e=>getComputedStyle(e).fontFamily),/DejaVu Sans Mono/);
      assert.equal(await display.locator("[name=localFont]").inputValue(),"DejaVu Sans Mono");
      assert.equal(await display.locator("[name=family]").inputValue(),"local");
      assert.ok(await display.locator("[name=reduceMotion]").isChecked());
      assert.ok(!await display.locator("[name=blink]").isChecked());
      assert.equal(await display.locator("[name=iconSize]").inputValue(),"150");
      assert.equal(await display.locator("[name=discordStatus]").inputValue(),"game");
      assert.equal(await display.locator("[name=discordId]").inputValue(),"123456789012345678");
      assert.equal(await display.locator("[name=editorTab]").inputValue(),"4");
      assert.ok(await display.locator("[name=editorAuto]").isChecked());
      assert.equal(await display.locator("[name=editorMin]").inputValue(),"4");
      assert.equal(await page.inputValue("[name=luaKeyword]"),"#352673");
      assert.equal(await page.inputValue("[name=luaBackground]"),"#fafbfe");
      assert.equal(await display.locator("[name=logHtml]").inputValue(),"true");
      assert.equal(await display.locator("[name=logTemplate]").inputValue(),"hunt-%Y%m%d");
      assert.equal(await page.inputValue("#bind-show-map"),"Ctrl+Alt+Shift+J");
      assert.equal(await page.inputValue("#bind-compactInput"),"Alt+2");
      assert.equal(await page.inputValue("#bind-quit"),"");
      assert.equal(await page.inputValue("#bind-automation-scripts"),"Alt+Z");
      assert.equal(await page.inputValue("#bind-help-open"),"Shift+F8");
      assert.equal(await page.inputValue("#bind-display-open"),"Shift+F9");
      assert.equal(await display.locator("[name=bufferLines]").inputValue(),"2500");
      assert.equal(await display.locator("[name=blankLines]").inputValue(),"collapse");
      assert.ok(await display.locator("[name=controlPictures]").isChecked());
      await page.click("#pref-connection");
      assert.equal(await page.inputValue("#display-encoding"),"windows-1252");
      assert.match(await page.innerText("#current-encoding"),/windows-1252/);
      assert.equal(await display.locator("[name=rejoin]").inputValue(),"72");
      assert.ok(await display.locator("[name=timestamps]").isChecked());
      assert.ok(await display.locator("[name=grid]").isChecked());
      await page.click("#pref-input");
      await display.locator("[name=autoClear]").check();
      await page.click("#pref-connection");
      await display.locator("[name=unixEndings]").check();
      await page.locator("#display-apply").click();
      await display.waitFor({state:"hidden"});
      await page.waitForFunction(()=>current.display.interface.autoClear);
      await field.press("ArrowUp");
      assert.deepEqual(await field.evaluate(n=>[n.selectionStart,n.selectionEnd]),[0,4]);
      assert.equal(await field.inputValue(),"café");
    }
    assert.deepEqual(JSON.parse(fs.readFileSync(saved,"utf8")).lines,["café"]);
    if (round===2) {
      await field.fill("move north");
      await field.press("Enter");
      await until(()=>received.includes("move north\n"));
      await page.click("#options-menu summary");
      await page.click("#muteGame");
      await page.waitForFunction(()=>document.querySelector("#muteGame").getAttribute("aria-pressed")==="false");
      assert.equal(JSON.parse(fs.readFileSync(path.join(home,"display.json"))).interface.muteGame,true);
      assert.equal(await field.inputValue(),"");
      await field.fill("draft");
      await field.press("Control+r");
      const savedMode=page.locator("#recall-saved");
      await savedMode.check();
      await page.waitForFunction(()=>document.querySelector("#recall-list").children.length===2);
      await page.locator("#recall-filter").fill("CAF");
      page.once("dialog",dialog=>dialog.dismiss());
      await page.locator("#recall-remove").click();
      assert.equal(JSON.parse(fs.readFileSync(saved,"utf8")).lines.length,2);
      page.once("dialog",dialog=>dialog.accept());
      await page.locator("#recall-remove").click();
      await until(()=>JSON.parse(fs.readFileSync(saved,"utf8")).lines.length===1);
      assert.deepEqual(JSON.parse(fs.readFileSync(saved,"utf8")).lines,["move north"]);
      await page.waitForFunction(()=>!document.querySelector("#recall-list").children.length);
      await savedMode.uncheck();
      assert.equal(await page.locator("#recall-list").textContent(),"café");
      page.once("dialog",dialog=>dialog.accept());
      await page.locator("#recall-clear").click();
      await page.locator("#recall-close").click();
      await field.press("ArrowUp");
      assert.equal(await field.inputValue(),"draft");
      assert.deepEqual(JSON.parse(fs.readFileSync(saved,"utf8")).lines,["move north"]);
      const historyFile=()=>JSON.parse(fs.readFileSync(saved,"utf8"));
      await field.fill("move east");
      await field.press("Enter");
      await until(()=>historyFile().lines.length===2);
      await field.press("Control+r");
      const limit=page.locator("#recall-limit");
      assert.ok(await limit.isHidden());
      await savedMode.check();
      assert.equal(await limit.inputValue(),"100");
      const apply=page.locator("#recall-apply");
      await page.waitForFunction(()=>document.querySelector("#recall-list").children.length===2);
      await limit.fill("101");
      // Replay a delayed list update without changing the saved limit.
      await page.evaluate(()=>{
        const revision=current.historyRevision;
        current.historyRevision++;
        Recall.update(true);
        current.historyRevision=revision;
        Recall.update(true);
      });
      assert.equal(await limit.inputValue(),"101");
      await apply.click();
      assert.ok(await limit.evaluate(input=>!input.validity.valid));
      await limit.fill("1");
      page.once("dialog",dialog=>dialog.dismiss());
      await apply.click();
      assert.deepEqual(historyFile().lines,["move north","move east"]);
      page.once("dialog",dialog=>dialog.accept());
      await apply.click();
      await until(()=>historyFile().limit===1);
      assert.deepEqual(historyFile().lines,["move east"]);
      await page.waitForFunction(()=>document.querySelector("#recall-list").children.length===1);
      await limit.fill("0");
      page.once("dialog",dialog=>dialog.accept());
      await apply.click();
      await until(()=>historyFile().limit===0);
      await page.waitForFunction(()=>!document.querySelector("#recall-list").children.length);
      await page.locator("#recall-close").click();
      await field.fill("move south");
      await field.press("Enter");
      await until(()=>received.includes("move south"));
      assert.deepEqual(historyFile().lines,[]);
      await field.press("Control+r");
      await savedMode.check();
      assert.equal(await limit.inputValue(),"0");
      await limit.fill("10");
      page.once("dialog",dialog=>dialog.accept());
      await apply.click();
      await until(()=>historyFile().limit===10);
      assert.deepEqual(historyFile().lines,[]);
      await page.locator("#recall-close").click();
    }
    const exited=once(child,"exit");
    await quit(diagnostics);
    await exited;
    await page.close();
    child=null;
  }
  console.log("Font links, local font selection, saved command history, legacy encoding, restart and hidden input checks passed");
}finally{
  socket?.destroy();
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
