// Build mist-client first and point CHROMIUM at a local browser.
import { chromium } from "playwright-core";
import net from "node:net";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname, "../target/debug/mist-client");
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, headless: true });
const home = fs.mkdtempSync(path.join(os.tmpdir(), "mud-highlights-"));
const server = net.createServer();
let child, socket;
try {
  let diagnostics = "";
  server.on("connection", peer => {
    socket = peer;
    peer.resume();
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const script=path.join(home,"mini.lua");
  fs.writeFileSync(script,`
    local chat=Geyser.MiniConsole:new{name="notes",x=20,y=160,width=230,height=70}
    chat:echo("GreenBeacon")
    tempTrigger("Inspection ready",[[addMouseEvent("beacon","beaconInspected","Inspect beacon")]])
  `);
  child = spawn(binary, ["127.0.0.1", String(server.address().port), "--web", "--home", home, "--script", script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  const address = () => diagnostics.match(/Console: (\S+#[0-9a-f]{64})/)?.[1];
  for (let i=0; i<200 && (!socket || !address()); i++) await pause(50);
  assert.ok(socket && address(), "Loopback client did not start");
  const page = await browser.newPage({viewport:{width:1280,height:800}});
  const errors = [];
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(address());
  socket.write("Watch: \x1b[32mGreen\x1b[34mBeacon\x1b[0m nearby\r\n");
  const dialog = page.locator("#highlights");
  const save = async () => {
    await page.click("#hl-save");
    await dialog.waitFor({state:"hidden"});
  };
  const green = page.locator("#log span").filter({hasText:"Green"}).last();
  const blue = page.locator("#log span").filter({hasText:"Beacon"}).last();
  await blue.waitFor();
  // A selection is private until the user explicitly reviews and confirms it.
  await page.evaluate(()=>{ window.open=(...args)=>{ window.searchCall=args; return null; }; });
  const context = () => blue.evaluate(span=>{
    const range=document.createRange();
    range.selectNodeContents(span);
    const selection=getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    span.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
  });
  // A click in the console that opened the menu closes it, as does another program.
  const popup=page.locator("#link-menu");
  for (const button of ["left","right"]) {
    await context();
    assert(await popup.isVisible());
    await page.evaluate(()=>getSelection().removeAllRanges());
    const at=await page.locator("#log").boundingBox();
    await page.mouse.click(at.x+at.width-30,at.y+5,{button});
    assert(!await popup.isVisible(),button);
  }
  await context();
  await page.evaluate(()=>dispatchEvent(new Event("blur")));
  await page.waitForTimeout(100);
  assert(await popup.isVisible(),"the window still has the focus");
  await page.evaluate(()=>{ document.hasFocus=()=>false; dispatchEvent(new Event("blur")); });
  await popup.waitFor({state:"hidden"});
  await page.evaluate(()=>{ delete document.hasFocus; });
  const search=page.getByRole("menuitem",{name:"Search with DuckDuckGo…"});
  await context();
  assert.equal(await page.getByRole("menuitem",{name:/Search with/}).count(),0);
  await page.keyboard.press("Escape");
  await page.click("#options-menu summary");
  await page.click("#display-open");
  await page.click("#pref-privacy");
  await page.selectOption("[name=webSearch]","duckduckgo");
  await page.click("#display-save");
  await page.waitForSelector("#display",{state:"hidden"});
  assert.equal(JSON.parse(fs.readFileSync(path.join(home,"display.json"))).interface.webSearch,"duckduckgo");
  await context();
  await search.click();
  assert.equal(await page.innerText("#search-review p"),"Beacon");
  await page.click("#search-review button:first-child");
  assert.equal(await page.evaluate(()=>window.searchCall),undefined);
  await context();
  await search.click();
  // Reopen before the queued close event is delivered.
  await page.locator("#search-review").evaluate(async dialog=>{
    const closed=new Promise(done=>dialog.addEventListener("close",done,{once:true}));
    dialog.close();
    dialog.showModal();
    await closed;
  });
  assert.equal(await page.innerText("#search-review p"),"Beacon");
  await page.click("#search-review button:last-child");
  assert.deepEqual(await page.evaluate(()=>window.searchCall),["https://duckduckgo.com/?q=Beacon","_blank","noopener,noreferrer"]);
  await page.evaluate(()=>getSelection().removeAllRanges());
  const style = node => node.evaluate(el => {
    const css = getComputedStyle(el);
    return [css.color, css.backgroundColor];
  });
  const original = await Promise.all([style(green), style(blue)]);
  assert.notEqual(original[0][0], original[1][0], "expected two ANSI foregrounds");

  await page.press("#line","Alt+e");
  await page.click("#ae-add");
  await page.fill("#ae-name","Unsaved trigger");
  assert.ok(await page.isVisible("#ae-statistics"));
  const layout=()=>page.locator("#ae-tools button:visible, #ae-close, #ae-tabs, #ae-footer").evaluateAll(nodes=>
    nodes.map(n=>{const {x,y,width,height}=n.getBoundingClientRect();return [x,y,width,height];}));
  const triggerLayout=await layout();
  const triggerTree=await page.locator("#ae-tree").boundingBox();
  await page.click("#ae-highlights");
  await page.waitForSelector("#ae-body #highlights[open]");
  assert.ok(await page.isHidden("#ae-statistics"));
  assert.ok(await page.isVisible("#hl-tool-statistics"));
  assert.deepEqual(await layout(),triggerLayout);
  assert.deepEqual(await page.locator("#hl-list").boundingBox(),triggerTree);
  assert.ok(await page.isHidden("#hl-close"));
  await page.click("#hl-dismiss");
  assert.ok(await page.isHidden("#hl-help"));
  await page.click("#hl-tool-help");
  assert.ok(await page.isVisible("#hl-help"));
  await page.setViewportSize({width:620,height:460});
  await page.locator("#ae-tools").evaluate(el=>el.scrollLeft=el.scrollWidth);
  const closeBox=await page.locator("#ae-close").boundingBox();
  const toolsBox=await page.locator("#ae-tools").boundingBox();
  assert.ok(closeBox.x+closeBox.width<=620 && closeBox.x>=toolsBox.x+toolsBox.width);
  assert.ok(closeBox.y>=toolsBox.y && closeBox.y+closeBox.height<=toolsBox.y+toolsBox.height);
  for (const id of ["hl-query","hl-list","hl-empty"]) {
    const rect=await page.locator("#"+id).boundingBox();
    assert.ok(rect && rect.width>100 && rect.height>0 && rect.y>=0 && rect.y+rect.height<=460,id);
  }
  await page.click("#hl-tool-group");
  await page.setViewportSize({width:1280,height:800});
  await page.fill("#hl-name", "Navigation");
  await page.click("#hl-tool-import");
  await page.locator("#ae-import-review textarea").fill("<aliases/>");
  await page.keyboard.press("Escape");
  await page.waitForSelector("#ae-import-review",{state:"detached"});
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  {
    await page.click("#hl-share");
    const share=page.getByRole("dialog",{name:"Share highlights"});
    const json=share.getByLabel("Highlights JSON");
    await share.getByText("Show draft JSON").click();
    const exported=JSON.parse(await json.inputValue());
    assert.deepEqual(Object.keys(exported).sort(),["format","groups","rules"]);
    assert.equal(exported.groups[0].name,"Navigation");
    const rule={id:1,name:"Arrival",group:1,enabled:true,pattern:"Welcome",style:{bold:true}};
    const append=share.getByText("Add to draft");
    for(const rules of [[rule,rule],[{...rule,group:2}],[{...rule,source:"bad"}],
        [{...rule,style:{strike:"true"}}],[{...rule,pattern:"(a+)+",style:{mode:"simple"}}]]) {
      await json.fill(JSON.stringify({...exported,rules}));
      await append.click();
      assert.ok(await share.getByRole("status").textContent());
    }
    const copy={...exported,groups:[{...exported.groups[0],name:"Travel",style:{mode:"word"}}],rules:[rule]};
    const file=share.getByLabel("Highlights file");
    const pasted=JSON.stringify({...copy,rules:[]});
    await json.fill(pasted);
    const received=page.waitForEvent("download");
    await share.getByText("Download JSON").click();
    const download=await received;
    assert.deepEqual(JSON.parse(fs.readFileSync(await download.path(),"utf8")),exported);
    assert.equal(await json.inputValue(),pasted);
    assert.ok(await append.isEnabled());
    for(const buffer of [Buffer.alloc(524289),Buffer.from([255]),Buffer.from("{"),Buffer.from("{}")]) {
      await file.setInputFiles({name:"bad.json",mimeType:"application/json",buffer});
      await page.waitForFunction(()=>!document.querySelector("#ae-report input").files.length);
      assert.ok(await share.getByRole("status").textContent());
      assert.equal(await json.inputValue(),pasted);
      assert.ok(await append.isEnabled());
    }
    await file.setInputFiles({
      name:"travel.json",mimeType:"application/json",buffer:Buffer.from(JSON.stringify(copy))
    });
    await append.click();
    await share.waitFor({state:"detached"});
    assert.equal(await page.inputValue("#hl-name"),"Travel");
    await page.locator("#hl-list").getByText("Arrival").click();
    assert.equal(await page.inputValue("#hl-group"),"2");
    assert.equal(await page.inputValue("#hl-bold"),"true");
    await page.click("#hl-tool-undo");
    assert.equal(await page.inputValue("#hl-name"),"Navigation");
    assert.equal(await page.locator("#hl-list").getByText("Travel").count(),0);
  }
  // Colour import is one independent Highlights edit. Never import sends or
  // execute an unsupported expression, even when it has a valid colour.
  await page.click("#hl-tool-import");
  const review=page.locator("#ae-import-review");
  const attrs='enabled="y" regexp="y" repeat="y" custom_colour="17" other_text_colour="red"';
  await review.locator("textarea").fill(`<triggers>
    <trigger ${attrs} match="Green.Beacon"><send>look</send></trigger>
    <trigger ${attrs} match="(a+)+"/>
    <trigger ${attrs} name="Vitals" ignore_case="y" match="(?-i)(?:HP|SP) [A-Z]{2}-\\d{3}"/>
    <trigger ${attrs} name="Weather" match="(?i)RAIN"/>
    <trigger ${attrs} match="(?i:snow)"/>
    <trigger ${attrs} match="[z-a]"/>
    <trigger ${attrs} match="\\d{2,4}"/>
  </triggers>`);
  await review.getByText("Preview",{exact:true}).click();
  await review.getByRole("status").filter({hasText:/3 triggers ready .*4 skipped .*1 command omitted/}).waitFor();
  await review.getByText("Add to Highlights").click();
  await review.waitFor({state:"detached"});
  assert.equal(await page.inputValue("#hl-name"),"MUSHclient colours");
  assert.equal(await page.isChecked("#hl-enabled"),true);
  await page.fill("#hl-query","Weather");
  await page.locator("#hl-list").getByText("Weather").click();
  assert.equal(await page.inputValue("#hl-caseSensitive"),"false");
  assert.equal(await page.inputValue("#hl-pattern"),"RAIN");
  await page.fill("#hl-query","Vitals");
  await page.locator("#hl-list").getByText("Vitals").click();
  assert.equal(await page.inputValue("#hl-mode"),"simple");
  await page.fill("#hl-sample","HP AB-012, HP ab-012, SP CD-456");
  assert.deepEqual(await page.locator("#hl-preview > span > span").allTextContents(),["HP AB-012","SP CD-456"]);
  await page.fill("#hl-query","");
  await page.click("#hl-tool-undo");
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  assert.equal(await page.locator("#hl-list").getByText("MUSHclient colours").count(),0);
  await page.click("#hl-tool-import");
  await review.locator("textarea").fill(`<triggers>
    <trigger name="Docking" group="Seas" enabled="Yes" custom_colour="17" other_text_colour="red" match="Dock *" ignore_case="y"/>
    <trigger name="Stones" group="Land" regexp="y" custom_colour="17" other_text_colour="red" match="Stone" enabled="n"/>
    <trigger name="Pebbles" group="Land" custom_colour="17" other_text_colour="red" match="Pebble"/>
    <trigger name="Gravel" group="Land" custom_colour="17" other_text_colour="red" match="Gravel" enabled="0"/>
    <trigger name="Sand" group="Land" custom_colour="17" other_text_colour="red" match="Sand" enabled="TRUE"/>
    <trigger ${attrs} match="Skip&#x85;this"/>
  </triggers>`);
  await review.getByText("Preview",{exact:true}).click();
  await review.getByRole("status").filter({hasText:/5 triggers ready .*1 skipped/}).waitFor();
  await review.getByLabel(/Keep original groups/).check();
  await review.getByText("Add to Highlights").click();
  await review.waitFor({state:"detached"});
  assert.equal(await page.inputValue("#hl-name"),"Seas");
  assert.equal(await page.isChecked("#hl-enabled"),true);
  assert.equal(await page.textContent("#hl-count"),"1 rule · 1 enabled");
  assert.ok(await page.isDisabled("#hl-first"));
  await page.click("#hl-last");
  assert.ok(await page.isDisabled("#hl-last"));
  await page.fill("#hl-query","Docking");
  assert.equal(await page.locator("#hl-list small").textContent(),"#5");
  await page.click("#hl-first");
  assert.equal(await page.locator("#hl-list small").textContent(),"#1");
  page.once("dialog",d=>d.dismiss());
  await page.click("#hl-remove-group");
  assert.equal(await page.inputValue("#hl-name"),"Seas");
  page.once("dialog",d=>d.accept());
  await page.click("#hl-remove-group");
  assert.equal(await page.locator("#hl-list").getByText("Seas").count(),0);
  assert.equal(await page.locator("#hl-list").getByText("Land").count(),1);
  for(let i=0;i<3;i++) await page.click("#hl-tool-undo");
  assert.equal(await page.inputValue("#hl-name"),"Seas");
  for(const [name,mode,enabled] of [["Docking","wildcard",true],["Stones","simple",false],["Pebbles","wildcard",false],
    ["Gravel","wildcard",false],["Sand","wildcard",true]]) {
    await page.fill("#hl-query",name);
    await page.locator("#hl-list").getByText(name).first().click();
    assert.equal(await page.inputValue("#hl-mode"),mode);
    assert.equal(await page.inputValue("#hl-firstOnly"),"true");
    assert.equal(await page.isChecked("#hl-enabled"),enabled);
  }
  await page.fill("#hl-query","");
  await page.click("#hl-tool-undo");
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  // A Mudlet file: the colours of its triggers, never their commands.
  const mudlet=(name,patterns,rest="",attributes="")=>`<Trigger isActive="yes" isFolder="no" isMultiline="no" isPerlSlashGOption="yes" isColorizerTrigger="yes" ${attributes}>
    <name>${name}</name><script/><mCommand/><mFgColor>#000000</mFgColor><mBgColor>#ffff00</mBgColor>
    <regexCodeList>${patterns.map(p=>`<string>${p[1]}</string>`).join("")}</regexCodeList>
    <regexCodePropertyList>${patterns.map(p=>`<integer>${p[0]}</integer>`).join("")}</regexCodePropertyList>${rest}</Trigger>`;
  await page.click("#hl-tool-import");
  await review.locator("textarea").fill(`<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE MudletPackage>
<MudletPackage version="1.001"><TriggerPackage>
    ${mudlet("Literal",[[1,"a \\(c:earth\\) \\[x\\]\\? 5\\.0 &lt;b&gt; &amp;"]])}
    ${mudlet("Several",[[0,"$5 (net)"],[2,"Begin."],[3,"Whole?"],[4,"return true"]])}
    <TriggerGroup isActive="no" isFolder="yes"><name>Harbour</name>
      ${mudlet("Lower",[[1,"(?i)dock"]]).replace("<mCommand/>","<mCommand>leave</mCommand>").replace("#000000","transparent")}
    </TriggerGroup>
    ${mudlet("Outer",[[0,"outer"]],mudlet("Inner",[[0,"inner"]]))}
    ${mudlet("Lines",[[0,"one"],[0,"two"]]).replace('isMultiline="no"','isMultiline="yes"')}
    ${mudlet("Plain",[[0,"plain"]]).replace('isColorizerTrigger="yes"','isColorizerTrigger="no"')}
  </TriggerPackage></MudletPackage>`);
  await review.getByText("Preview",{exact:true}).click();
  await review.getByRole("status").filter({hasText:/Left out 1 trigger without a highlight colour\. 6 triggers ready .*4 skipped .*1 command omitted/}).waitFor();
  await review.getByText("Add to Highlights").click();
  await review.waitFor({state:"detached"});
  assert.equal(await page.inputValue("#hl-name"),"Mudlet highlights");
  assert.equal(await page.isChecked("#hl-enabled"),true);
  for(const [name,index,pattern,enabled,caseSensitive,fg] of [
    ["Literal",0,"a \\(c:earth\\) \\[x\\]\\? 5\\.0 <b> &",true,"true","custom"],
    ["Several",0,"\\$5 \\(net\\)",true,"true","custom"],
    ["Several",1,"^Begin\\.",true,"true","custom"],
    ["Several",2,"^Whole\\?$",true,"true","custom"],
    ["Lower",0,"dock",false,"false","none"],
  ]) {
    await page.fill("#hl-query",name);
    await page.locator("#hl-list").getByText(name).nth(index).click();
    assert.equal(await page.inputValue("#hl-pattern"),pattern);
    assert.equal(await page.isChecked("#hl-enabled"),enabled,name);
    assert.equal(await page.inputValue("#hl-caseSensitive"),caseSensitive,name);
    assert.equal(await page.inputValue("#hl-firstOnly"),"false",name);
    assert.equal(await page.inputValue("#hl-fg-mode"),fg,name);
    assert.equal(await page.inputValue("#hl-bg"),"#ffff00",name);
  }
  await page.fill("#hl-query","");
  await page.click("#hl-tool-undo");
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  // Style-only rules preserve both game colours. A one-channel change
  // must also leave the untouched channel alone, even with both supplied.
  await page.click("#hl-tool-import");
  await review.locator("textarea").fill(`<triggers>
    <trigger name="Beacon" enabled="1" match="Lamp" new_style="1"/>
    <trigger name="Harbour" enabled="y" match="Town" custom_colour="0" new_style="2"/>
    <trigger name="Anchor" match="Iron" ${attrs} other_back_colour="blue" colour_change_type="1" new_style="4"/>
    <trigger name="Voyage" match="Trip" ${attrs} other_back_colour="blue" colour_change_type="2" new_style="7"/>
    <trigger ${attrs} match="Invalid style" new_style="8"/>
    <trigger ${attrs} match="Invalid channel" colour_change_type="3"/>
  </triggers>`);
  await review.getByText("Preview",{exact:true}).click();
  await review.getByRole("status").filter({hasText:/4 triggers ready .*2 skipped/}).waitFor();
  await review.getByText("Add to Highlights").click();
  await review.waitFor({state:"detached"});
  for(const [name,styles,fg,bg] of [
    ["Beacon",["bold"],null,null],
    ["Harbour",["underline"],null,null],
    ["Anchor",["italic"],"#ff0000",null],
    ["Voyage",["bold","underline","italic"],null,"#0000ff"],
  ]) {
    await page.fill("#hl-query",name);
    await page.locator("#hl-list").getByText(name).first().click();
    for(const flag of ["bold","underline","italic"])
      assert.equal((await page.inputValue("#hl-"+flag))==="true",styles.includes(flag),name+" "+flag);
    for(const [key,colour] of [["fg",fg],["bg",bg]]) {
      assert.equal(await page.inputValue("#hl-"+key+"-mode"),colour ? "custom" : "none",name+" "+key);
      if(colour) assert.equal(await page.inputValue("#hl-"+key),colour,name+" "+key);
    }
  }
  await page.fill("#hl-query","");
  await page.click("#hl-tool-undo");
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  await page.selectOption("#hl-wholeLine","true");
  await page.click("#hl-tool-activate");
  await page.click("#hl-tool-add");
  await page.fill("#hl-query","unmatched search");
  const report=page.getByRole("dialog",{name:"Highlight statistics"});
  const totals=()=>report.locator("tbody tr:last-child > *").allTextContents();
  await page.click("#hl-tool-statistics");
  assert.deepEqual(await totals(),["Total","1","0","0","1","1"]);
  await report.getByText(/Missing phrase/).click();
  assert.ok(await page.isVisible("#hl-pattern:focus"));
  await page.fill("#hl-pattern","One\nTwo\nOne");
  await page.click("#hl-tool-statistics");
  await report.getByText(/Open disabled group Navigation/).click();
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  await page.click("#hl-tool-activate");
  await page.click("#hl-tool-statistics");
  assert.deepEqual(await totals(),["Total","1","1","0","0","0"]);
  assert.match(await page.textContent("#hl-scope"),/Ready phrases · 2 · Whole line · 1 · Matched text · 0/);
  await page.keyboard.press("Escape");
  assert.ok(await report.isHidden());
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  await page.locator("#hl-list details button").last().click();
  await page.click("#hl-tool-delete");
  await page.selectOption("#hl-wholeLine","inherit");
  await page.click("#hl-tool-add");
  assert.equal(await page.inputValue("#hl-group"),"1");
  await page.fill("#hl-pattern","Test phrase");
  await page.click("#hl-tool-activate");
  assert.equal(await page.isChecked("#hl-enabled"),false);
  await page.click("#hl-tool-undo");
  assert.equal(await page.isChecked("#hl-enabled"),true);
  await page.keyboard.press("Control+y");
  assert.equal(await page.isChecked("#hl-enabled"),false);
  await page.click("#hl-tool-statistics");
  assert.deepEqual(await totals(),["Total","1","0","1","0","0"]);
  await report.getByText("Back").click();
  await page.click("#hl-tool-duplicate");
  await page.keyboard.press("Control+Shift+f");
  assert.ok(await page.isVisible("#hl-query:focus"));
  await page.keyboard.type("no matching phrase");
  assert.equal(await page.locator("#hl-list button").count(),0);
  await page.fill("#hl-query","phrase");
  assert.equal(await page.locator("#hl-list details button").count(),3);
  await page.keyboard.press("Escape");
  assert.equal(await page.inputValue("#hl-query"),"");
  assert.equal(await page.textContent("#hl-list [aria-current] small"),"#2");
  await page.click("#hl-tool-up");
  assert.equal(await page.textContent("#hl-list [aria-current] small"),"#1");
  await page.click("#hl-tool-down");
  await page.click("#hl-tool-delete");
  await page.click("#hl-tool-delete");
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  await page.selectOption("#hl-bg-mode", "custom");
  await page.fill("#hl-bg", "#ff0000");
  // Give the editor's six-second request deadline time to surface a failure.
  async function expectSaved() {
    await page.waitForFunction(() => {
      const text = document.querySelector("#hl-message").textContent;
      return text === "Highlights saved." || text.startsWith("Could not confirm");
    }, undefined, {timeout: 8000});
    assert.equal(await page.textContent("#hl-message"), "Highlights saved.");
  }
  await page.click("#hl-tool-save");
  await expectSaved();
  await page.selectOption("#hl-bold","false");
  await page.press("#hl-name","Control+s");
  await expectSaved();
  assert.ok(!fs.existsSync(path.join(home,"mist-automation.json")));
  assert.ok(await page.isDisabled("#hl-tool-save"));
  await page.click("#hl-tool-activate");
  await page.click("#hl-tool-activate");
  assert.ok(await page.isDisabled("#hl-tool-save"));
  await page.fill("#hl-name","Discard me");
  page.once("dialog",d=>d.dismiss());
  await page.click("#ae-tabs [data-kind=triggers]");
  assert.ok(await dialog.isVisible());
  page.once("dialog",d=>d.accept());
  await page.click("#ae-tabs [data-kind=triggers]");
  assert.equal(await page.inputValue("#ae-name"),"Unsaved trigger");
  await page.click("#ae-highlights");
  assert.equal(await page.inputValue("#hl-name"),"Navigation");
  await page.keyboard.press("Escape");
  await dialog.waitFor({state:"hidden"});
  await page.click("#ae-close");
  await page.click("#ae-accept");
  await page.waitForSelector("#automation-editor",{state:"detached"});

  // Select across an ANSI boundary with a real mouse drag and right click.
  const a=await green.boundingBox(), b=await blue.boundingBox();
  await page.mouse.move(a.x+1,a.y+a.height/2);
  await page.mouse.down();
  await page.mouse.move(b.x+b.width-1,b.y+b.height/2,{steps:8});
  await page.mouse.up();
  const selected=await page.evaluate(()=>window.getSelection().toString());
  assert.equal(selected,"GreenBeacon");
  await page.mouse.click(a.x+3,a.y+a.height/2,{button:"right"});
  await page.getByText("Add trigger…", {exact:true}).click();
  await page.waitForSelector("#ae-name");
  assert.equal(await page.inputValue("#ae-kind"),"triggers");
  assert.equal(await page.inputValue(".ae-pattern select"),"substring");
  assert.equal(await page.inputValue(".ae-pattern textarea"),selected);
  assert.equal(await page.inputValue("#ae-source"),"");
  assert.equal(await page.locator("#ae-fields").getByLabel("Enabled",{exact:true}).isChecked(),true);
  assert.ok(await page.isEnabled("#ae-save"));
  await page.click("#ae-close");
  await page.click("#ae-accept");
  await page.waitForSelector("#automation-editor",{state:"detached"});
  assert.ok(!fs.existsSync(path.join(home,"mist-automation.json")));
  await page.mouse.move(a.x+1,a.y+a.height/2);
  await page.mouse.down();
  await page.mouse.move(b.x+b.width-1,b.y+b.height/2,{steps:8});
  await page.mouse.up();
  await page.mouse.click(a.x+3,a.y+a.height/2,{button:"right"});
  await page.getByText("Add highlight…", {exact:true}).click();
  await dialog.waitFor();
  assert.equal(await page.inputValue("#hl-pattern"), selected);
  await page.fill("#hl-name", "Beacon alert");
  await page.selectOption("#hl-mode", "contains");
  await page.selectOption("#hl-group", {label:"Navigation"});
  await page.selectOption("#hl-bg-mode", "inherit");
  await save();
  const red = "rgb(255, 0, 0)";
  const mini=page.locator("[data-name=notes] span span").first();
  await mini.waitFor();
  assert.equal((await style(mini))[1],red);
  const bounds=await mini.boundingBox();
  await page.mouse.move(bounds.x+1,bounds.y+bounds.height/2);
  await page.mouse.down();
  await page.mouse.move(bounds.x+bounds.width-1,bounds.y+bounds.height/2,{steps:8});
  await page.mouse.up();
  await page.mouse.click(bounds.x+4,bounds.y+bounds.height/2,{button:"right"});
  await page.getByText("Add highlight…", {exact:true}).click();
  assert.equal(await page.inputValue("#hl-pattern"),"GreenBeacon");
  page.once("dialog", dialog => dialog.accept());
  await page.click("#hl-cancel");
  await dialog.waitFor({state:"hidden"});
  const waitForBackgrounds = async colors => {
    await page.waitForFunction(expected => ["Green","Beacon"].every((word,i) =>
      [...document.querySelectorAll("#log span")].some(el =>
        el.textContent.includes(word) && getComputedStyle(el).backgroundColor === expected[i]
      )), colors);
  };
  await waitForBackgrounds([red,red]);
  assert.notEqual((await style(page.locator("#log span").filter({hasText:"nearby"}).last()))[1], red);

  await page.click("#tools-menu summary");
  await page.click("#highlights-open");
  await page.locator("#hl-list button").filter({hasText:"Navigation"}).first().click();
  assert.equal(await page.inputValue("#hl-name"), "Navigation");
  await page.fill("#hl-bg","#0022ff");
  await page.selectOption("#hl-bold","true");
  await save();
  const navy="rgb(0, 34, 255)";
  await waitForBackgrounds([navy,navy]);
  const painted=page.locator("#log span span").filter({hasText:"Green"}).first();
  assert.equal(await painted.evaluate(el=>getComputedStyle(el).fontWeight),"700");
  await page.click("#tools-menu summary");
  await page.click("#highlights-open");
  await page.locator("#hl-list button").filter({hasText:"Beacon alert"}).click();
  await page.selectOption("#hl-bold","false");
  await save();
  await page.waitForFunction(()=>getComputedStyle(document.querySelector("#log span span")).fontWeight==="400");
  await waitForBackgrounds([navy,navy]);
  const saved=JSON.parse(fs.readFileSync(path.join(home,"highlights.json"),"utf8"));
  assert.equal(saved.rules[0].group,saved.groups[0].id);
  assert.equal(saved.rules[0].style.bold,false);
  assert.equal(saved.rules[0].style.bg,undefined);
  await page.click("#tools-menu summary");
  await page.click("#highlights-open");
  await page.locator("#hl-list button").filter({hasText:"Navigation"}).first().click();
  await page.uncheck("#hl-enabled");
  await save();
  await waitForBackgrounds(original.map(([,background]) => background));
  assert.deepEqual(await Promise.all([style(green), style(blue)]), original);
  // Mark captures out of order in selected output. Save only the disabled rule.
  const sample = "[Bob] gives (42) coins.+";
  socket.write(sample+"\r\n");
  await page.getByText(sample,{exact:true}).last().evaluate(el => {
    const range = document.createRange();
    range.selectNodeContents(el);
    const selection = window.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    el.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
  });
  await page.getByText("Add trigger…",{exact:true}).click();
  const builder = page.locator("#ae-captures");
  const capture = async (word,key) => {
    const start = sample.indexOf(word);
    await builder.locator("textarea").evaluate((el,[a,b]) => {
      el.focus();
      el.setSelectionRange(a,b);
    },[start,start+word.length]);
    await builder.locator("input").fill(key);
    await builder.getByText("Add capture").click();
  };
  await capture("42","qty");
  await capture("42","");
  assert.match(await builder.innerText(),/fixed text between/);
  await capture("Bob","qty");
  assert.match(await builder.innerText(),/different name/);
  await capture("Bob","");
  const regex = String.raw`\[(\S+?)\] gives \((?<qty>[0-9]+?)\) coins\.\+`;
  assert.equal(await page.inputValue(".ae-pattern textarea"),regex);
  assert.deepEqual(await builder.locator("code").allTextContents(),["matches[2] = Bob",'matches[3] · matches["qty"] = 42']);
  await builder.locator("button").last().click();
  await builder.locator("button").last().click();
  assert.equal(await page.inputValue(".ae-pattern select"),"substring");
  assert.equal(await page.inputValue(".ae-pattern textarea"),sample);
  await page.click("#ae-undo");
  await page.click("#ae-undo");
  assert.equal(await builder.locator("code").count(),2);
  await page.fill(".ae-pattern textarea","manual pattern");
  assert.equal(await builder.count(),0);
  await page.click("#ae-undo");
  assert.equal(await page.inputValue(".ae-pattern textarea"),regex);
  assert.equal(await builder.locator("code").count(),2);
  await page.click("#ae-save");
  await builder.waitFor({state:"detached"});
  const rule = JSON.parse(fs.readFileSync(path.join(home,"mist-automation.json"),"utf8")).triggers.at(-1);
  assert.deepEqual(rule.data,[{regex}]);
  assert.equal(rule.enabled,true);
  assert.doesNotMatch(JSON.stringify(rule),/Bob|42/);
  await page.click("#ae-close");
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  assert.ok(await page.isDisabled("#highlights-open"));
  await green.evaluate(el=>{
    const range=document.createRange();
    range.selectNodeContents(el);
    const selection=window.getSelection();
    selection.removeAllRanges();
    selection.addRange(range);
    el.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true}));
  });
  const items=()=>page.locator("#link-menu button").allTextContents();
  const copyOnly=async()=>{
    const names=await items();
    assert.equal(names[0],"Copy",names.join());
    assert.ok(names.every(name=>name.startsWith("Copy")),names.join());
  };
  await copyOnly();
  await page.keyboard.press("Escape");
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line:not([type=password])");
  // A package's own action comes first, before the built-in ones.
  socket.write("Inspection ready\r\n");
  await page.waitForFunction(()=>current.mouseActions?.length===1);
  const right=()=>green.evaluate(el=>{
    getSelection().selectAllChildren(el);
    const {left,top}=el.getBoundingClientRect();
    el.dispatchEvent(new MouseEvent("contextmenu",{bubbles:true,cancelable:true,clientX:left,clientY:top}));
  });
  await right();
  const all=await items();
  assert.equal(all[0],"Inspect beacon");
  assert.ok(all.includes("Add trigger…") && all.includes("Copy"),all.join());
  // Losing the game closes that menu, then text can still be copied.
  socket.destroy();
  await page.waitForFunction(()=>!connected);
  assert.ok(await page.locator("#link-menu").isHidden());
  await page.evaluate(()=>{
    window.copied=[];
    navigator.clipboard.writeText=async text=>{ window.copied.push(text); };
  });
  await right();
  await copyOnly();
  await page.evaluate(()=>setStatus(false,"Still disconnected")); // A retry must not close it.
  await page.getByRole("menuitem",{name:"Copy",exact:true}).click();
  // In a dialog, the menu must not be under it.
  await page.evaluate(()=>{
    const dialog=document.createElement("dialog"), text=document.createElement("p"), button=document.createElement("button");
    dialog.id="copy-dialog"; text.textContent="Error: no route"; button.textContent="Close";
    dialog.append(text,button);
    document.body.append(dialog);
    dialog.showModal();
  });
  const problem=page.locator("#copy-dialog p"), one=page.getByRole("menuitem",{name:"Copy",exact:true});
  const chosen=()=>problem.evaluate(e=>getSelection().selectAllChildren(e));
  await chosen();
  await problem.click({button:"right",position:{x:20,y:8}});
  assert.deepEqual(await items(),["Copy"]);
  await one.press("Escape");
  assert.ok(await problem.isVisible(),"Escape closed the dialog too");
  await problem.click({button:"right",position:{x:20,y:8}});
  await one.click();
  assert.ok(await page.evaluate(()=>document.querySelector("#copy-dialog").contains(document.activeElement)),"focus stays in the dialog");
  assert.deepEqual(await page.evaluate(()=>window.copied),["Green","Error: no route"]);
  // The menu survives the dialog it was in.
  await chosen();
  await problem.click({button:"right",position:{x:20,y:8}});
  await page.evaluate(()=>document.querySelector("#copy-dialog").remove());
  await right();
  await copyOnly();
  await page.keyboard.press("Escape");
  await page.evaluate(()=>getSelection().removeAllRanges());
  await green.click({button:"right"});
  assert.ok(await page.locator("#link-menu").isHidden());
  assert.deepEqual(errors, []);
  console.log("Highlight tab layout, toolbar, search, history, independent saves, ANSI selection and group inheritance passed");
} finally {
  child?.kill();
  socket?.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home, {recursive:true});
}
