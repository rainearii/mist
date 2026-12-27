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
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  // Exercise all four display/transcript combinations on both sides of a restart.
  const filters = [
    ["FilterBoth",false,false],
    ["FilterLogOnly",true,false],
    ["FilterScreenOnly",false,true],
    ["FilterNeither",true,true],
  ];
  for (const first of [true,false]) {
    let diagnostics="", received="";
    const peer = once(server,"connection");
    child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home,"--log",first ? "text" : "html"],
      {stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data",chunk=>diagnostics+=chunk.toString());
    await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
    [socket] = await peer;
    socket.on("data",chunk=>received+=chunk.toString("latin1"));
    const page = await browser.newPage({viewport:{width:1000,height:730}});
    const errors = [];
    page.on("pageerror",e=>errors.push(e));
    page.setDefaultTimeout(6000);
    await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
    const field = page.locator("#line:enabled");
    await field.waitFor();
    const label = name=>page.locator("#automation-editor").getByLabel(name,{exact:true});
    const open = async type=>{
      await page.click("#tools-menu summary");
      await page.click("#automation-"+type);
      await page.waitForSelector("#ae-add");
      assert.equal(await page.inputValue("#ae-kind"),type);
    };
    const close = async ()=>{
      await page.click("#ae-close");
      await page.waitForSelector("#automation-editor",{state:"detached"});
    };
    const add = async (name,source)=>{
      await page.click("#ae-add");
      await page.fill("#ae-name",name);
      await page.fill("#ae-source",source);
      assert.ok(await label("Enabled").isChecked());
    };
    const save = async (valid=true)=>{
      // Distinguish missed shortcuts from slow writes. Match only saves,
      // since variable inspections also carry the current revision.
      await page.waitForSelector("#ae-save:enabled");
      const [request] = await Promise.all([
        page.waitForRequest(r=>r.url().endsWith("/automation") && r.method()==="POST" &&
          r.postDataJSON().revision && r.postDataJSON().data),
        page.locator("#ae-source").press("Control+s"),
      ]);
      // The connected editor aborts the fetch after 15 seconds.
      const response = await request.response();
      assert.ok(response,request.failure()?.errorText || "Save returned no response");
      await page.waitForSelector("#ae-close:enabled");
      assert.equal(response.ok(),valid,await page.innerText("#ae-message"));
      assert.equal(await page.isDisabled("#ae-save"),valid);
      return response.request();
    };

    if (first) {
      assert.match(await page.innerText("#latency"),/^<no GA> S:/);
      socket.write(Buffer.from([255]));
      await pause(50);
      socket.write(Buffer.from([249]));
      await page.waitForFunction(()=>document.querySelector("#latency").title.includes("marker: GA"));
      assert.match(await page.innerText("#latency"),/^N:\d+\.\d{3} S:\d+\.\d{3}$/);
      // As in Mudlet, the EOR of a GA and EOR pair ends no second prompt.
      socket.write(Buffer.from([255,239]));
      await pause(250);
      assert.match(await page.getAttribute("#latency","title"),/marker: GA/);
      socket.write(Buffer.from([255,239]));
      await page.waitForFunction(()=>document.querySelector("#latency").title.includes("marker: EOR"));
      await page.click("#foot-time");
      await page.waitForSelector('#foot-time[aria-pressed=true]');
      await page.click("#foot-time");
      await page.waitForSelector('#foot-time[aria-pressed=false]');
      await field.press("Alt+e");
      await page.waitForSelector("#ae-tree");
      assert.equal(await page.inputValue("#ae-kind"),"triggers");
      assert.ok(await page.isHidden("#automation-editor .ae-heading"));
      assert.ok(await page.isVisible("#ae-help-panel"));
      assert.match(await page.innerText("#ae-help-panel"),/Use only Lua you trust/);
      await page.click("#ae-help");
      assert.ok(await page.isHidden("#ae-help-panel"));
      await page.click("#ae-help");
      assert.ok(await page.isVisible("#ae-help-panel"));
      const review = page.locator("#ae-import-review");
      const xml = review.locator("textarea");
      const preview = review.getByRole("button",{name:"Preview"});
      const applyImport = review.getByRole("button",{name:"Add rules"});
      await page.click("#ae-import");
      for (const invalid of ['<!DOCTYPE aliases><aliases/>','<aliases>','<world/>']) {
        await xml.fill(invalid);
        await preview.click();
        assert.ok(await applyImport.isDisabled());
      }
      await xml.fill(`<aliases>
        <alias name="&lt;img&gt;" match="buy *." ignore_case="y" enabled="y"><send>say &quot;hi&quot;</send></alias>
        <alias match="bad" send_to="12"><send>print(1)</send></alias>
        <alias match="say *"><send>say %1</send></alias>
        <alias match="bad" script="go"><send>go</send></alias>
        </aliases>`);
      await preview.click();
      assert.match(await review.innerText(),/1 alias ready · 3 skipped/);
      assert.equal(await review.locator("img").count(),0);
      await xml.press("End");
      await xml.press("Space");
      assert.ok(await applyImport.isDisabled());
      await preview.click();
      await applyImport.click();
      assert.equal(await page.inputValue("#ae-name"),"<img>");
      assert.equal(await label("Regular expression").inputValue(),"(?i)^buy (.*?)\\.$");
      assert.equal(await page.inputValue("#ae-source"),'send("say \\"hi\\"", false)');
      assert.ok(await label("Enabled").isChecked());
      await page.click("#ae-undo");
      await page.click("#ae-import");
      await xml.fill('<triggers><trigger match="^Rain$" regexp="y" sequence="100" enabled="n"><send>look</send></trigger></triggers>');
      await preview.click();
      assert.match(await review.innerText(),/Disabled/);
      await applyImport.click();
      assert.equal(await label("Command").inputValue(),"look");
      assert.ok(!await label("Enabled").isChecked());
      await page.click("#ae-undo");
      // MUSHclient leaves the attribute out of a rule that is off.
      for (const [attribute,on] of [["",false],['enabled="0"',false],['enabled="no"',false],['enabled="True"',true],['enabled="1"',true]])
        for (const [type,rule,send] of [["aliases",'alias match="go"',"look"],["triggers",'trigger match="Rain"',"look"],["timers",'timer second="5"',"look"]]) {
          await page.click("#ae-import");
          await xml.fill(`<${type}><${rule} ${attribute}><send>${send}</send></${rule.split(" ")[0]}></${type}>`);
          await preview.click();
          await applyImport.click();
          assert.equal(await label("Enabled").isChecked(),on,type+" "+attribute);
          await page.click("#ae-undo");
        }
      await page.click('#ae-tabs [data-kind="triggers"]');
      assert.ok(await page.isDisabled("#ae-save"));
      const layout = () => page.locator("#ae-tools button").evaluateAll(buttons =>
        buttons.map(b=>[b.id,b.offsetLeft,b.offsetTop,b.offsetWidth,b.offsetHeight]));
      const expected = await layout();
      for (const kind of ["aliases","scripts","timers","keys","triggers"]) {
        await page.click('#ae-tabs [data-kind="'+kind+'"]');
        assert.deepEqual(await layout(),expected,"Toolbar shifted for "+kind);
      }
      await page.click("#ae-add");
      assert.deepEqual(await layout(),expected,"Toolbar shifted for Activate");
      await page.click("#ae-statistics");
      const report = page.locator("#ae-report");
      assert.deepEqual(await report.locator("tbody tr:last-child td").allTextContents(),["0","1","0","0"]);
      await report.getByRole("button",{name:"Triggers · Ready · 1"}).click();
      await report.locator('[aria-label="Matching rules"] button').click();
      await report.waitFor({state:"detached"});
      assert.ok(await page.isVisible("#ae-tree"));
      await page.click("#ae-activate");
      assert.deepEqual(await layout(),expected,"Toolbar shifted for Deactivate");
      await page.click("#ae-undo");
      await page.click("#ae-undo");
      await close();
      await open("timers");
      await add("Bell",'send("bell",false)');
      await label("Interval in milliseconds").fill("250");
      await save();
      await until(()=>received.includes("bell\r\n"));
      await label("Enabled").uncheck();
      await save();
      await close();
      await open("keys");
      await add("Signal",'send("signal",false)');
      await page.click("#ae-capture");
      await page.keyboard.press("Shift+F2");
      const oldEdit = await save();
      await close();
      await page.waitForFunction(()=>current?.keys?.length);
      await field.press("Shift+F2");
      await until(()=>received.includes("signal\r\n"));

      await open("scripts");
      await add("Destination",'destination="east"');
      const draft = page.locator("#ae-source");
      const lint = page.locator("#ae-lint button");
      await draft.fill("-- 🐚abc\n-- second\n-- third");
      await draft.evaluate(el=>el.setSelectionRange(5,7,"backward"));
      const expectCursor=text=>page.waitForFunction(t=>document.querySelector("#ae-cursor").textContent===t,text);
      await expectCursor("Ln 1, Col 5 · 2 selected");
      const position=page.locator("#ae-position");
      await draft.press("Control+g");
      await position.fill("-1");
      await position.press("Enter");
      assert.match(await page.innerText("#ae-goto"),/Line outside/);
      await position.fill("+2:3");
      await position.press("Enter");
      await expectCursor("Ln 3, Col 3");
      await draft.press("Control+g");
      await position.fill("-1");
      await position.press("Enter");
      await expectCursor("Ln 2, Col 10 · 9 selected");
      assert.equal(await draft.inputValue(),"-- 🐚abc\n-- second\n-- third");
      await draft.fill('-- draft\nlocal qty = )');
      await lint.waitFor();
      assert.match(await lint.innerText(),/Destination.*Line 2.*\)/);
      assert.ok(await draft.evaluate(el=>el===document.activeElement));
      await draft.press("F8");
      assert.equal(await draft.evaluate(el=>el.value.slice(el.selectionStart,el.selectionEnd)),"local qty = )");
      await page.click('#ae-tabs [data-kind="aliases"]');
      await page.click("#ae-statistics");
      await page.click("#ae-check-all");
      await report.getByRole("button",{name:/Destination.*Line 2/}).click();
      assert.equal(await page.inputValue("#ae-kind"),"scripts");
      assert.equal(await draft.evaluate(el=>el.value.slice(el.selectionStart,el.selectionEnd)),"local qty = )");
      const checked = page.waitForResponse(r=>r.url().endsWith("/automation") && r.request().postDataJSON().draft);
      await draft.fill('send("lint-must-never-run",false)');
      assert.equal((await (await checked).json()).data,null);
      assert.ok(!received.includes("lint-must-never-run"));
      assert.ok(await lint.isHidden());
      assert.ok(await page.isEnabled("#ae-save"));
      await draft.fill('destination="east"');
      // Check each rendering mode without changing the open script or its caret.
      const modes = await page.locator("#ae-source").evaluate(source=>{
        const layer = document.querySelector("#automation-editor .ae-lines");
        const row = layer.firstElementChild;
        const results = [];
        source.setSelectionRange(2,5);
        for (const [syntax,numbers] of [[false,false],[true,false],[false,true],[true,true]]) {
          document.body.classList.toggle("editor-no-syntax", !syntax);
          document.body.classList.toggle("editor-no-numbers", !numbers);
          const native = getComputedStyle(source);
          const mirror = getComputedStyle(layer);
          const visible = mirror.display !== "none";
          results.push([
            visible && getComputedStyle(row.querySelector(".lua-string")).visibility === "visible",
            visible && getComputedStyle(row,"::before").content !== "none",
            native.color !== "rgba(0, 0, 0, 0)", native.paddingLeft, mirror.paddingLeft,
            source.selectionStart,source.selectionEnd
          ]);
        }
        return results;
      });
      assert.deepEqual(modes,[
        [false,false,true,"10px","10px",2,5],
        [true,false,false,"10px","10px",2,5],
        [false,true,true,"58px","58px",2,5],
        [true,true,false,"58px","58px",2,5]
      ]);
      await page.locator("#ae-source").evaluate(source=>source.setSelectionRange(0,0));
      await page.locator("#ae-source").press("Shift+F2");
      await page.getByRole("button",{name:"Go to line…"}).click();
      await page.fill("#ae-position","1:4");
      await page.locator("#ae-position").press("Enter");
      assert.equal(await page.locator("#ae-source").evaluate(n=>n.selectionStart),3);
      await page.locator("#ae-source").press("Control+f");
      await page.waitForSelector("#ae-find-text:focus");
      await page.keyboard.type("EAST");
      assert.match(await page.innerText("#ae-find"),/1 of 1/);
      await page.keyboard.press("Escape");
      assert.equal(await page.locator("#ae-source").evaluate(n=>n.value.slice(n.selectionStart,n.selectionEnd)),"east");
      await page.keyboard.press("Control+h");
      const replacement = page.locator("#ae-replace-text");
      await replacement.fill("west");
      await replacement.press("Enter");
      assert.equal(await page.inputValue("#ae-source"),'destination="west"');
      await page.click("#ae-undo");
      assert.equal(await page.inputValue("#ae-source"),'destination="east"');
      await page.locator("#ae-source").press("Control+/");
      assert.equal(await page.inputValue("#ae-source"),'-- destination="east"');
      await page.click("#ae-undo");
      await page.fill("#ae-find-text","E");
      await page.locator("#ae-find").getByText("Replace…",{exact:true}).click();
      await replacement.fill("$&");
      await page.getByRole("button",{name:"Replace all",exact:true}).click();
      assert.equal(await page.inputValue("#ae-source"),'d$&stination="$&ast"');
      await page.click("#ae-undo");
      assert.equal(await page.inputValue("#ae-source"),'destination="east"');
      await page.keyboard.press("Control+Shift+f");
      await page.waitForSelector("#ae-query:focus");
      assert.equal(await page.isHidden("#find-panel"),true);
      await save();
      await page.fill("#ae-source",'error("Bad destination")');
      await save();
      assert.match(await page.innerText("#ae-message"),/Bad destination/);
      await close();
      await page.click("#log-menu summary");
      await page.click("#show-errors");
      await page.getByRole("button",{name:"Open script",exact:true}).click();
      await page.waitForSelector("#ae-source:focus");
      assert.equal(await page.inputValue("#ae-source"),'error("Bad destination")');
      await page.fill("#ae-source",'destination="west"');
      await save();
      await close();

      await page.click("#log-menu summary");
      await page.click("#show-errors");
      // The dialog first renders the cached state. The message survives a
      // successful edit, but the next state refresh removes its source link.
      await page.waitForFunction(()=>{
        const list = document.querySelector("#error-list");
        return list.textContent.includes("Bad destination") && !list.querySelector("button");
      }, undefined, {timeout:5000});
      assert.equal(await page.locator("#error-list button").count(),0);
      // Reopen before the queued close event is delivered.
      assert.match(await page.locator("#lua-errors").evaluate(async dialog=>{
        const closed=new Promise(done=>dialog.addEventListener("close",done,{once:true}));
        dialog.close();
        document.getElementById("show-errors").click();
        await closed;
        return document.getElementById("error-list").textContent;
      }),/Bad destination/);
      await page.keyboard.press("Escape");
      await open("scripts");
      const vars = page.locator("#ae-variables");
      const refresh = vars.getByRole("button",{name:"Refresh live value"});
      const snapshot = vars.getByLabel("Live value");
      const reads = [];
      page.on("request",r=>{
        if (r.url().endsWith("/automation") && r.postDataJSON()?.inspect) reads.push(r);
      });
      const literal = '" ; send("must-not-run") --\n\\<i>Ω</i>';
      await page.click("#ae-show-variables");
      await vars.getByLabel("Variable name").fill("x()--");
      assert.ok(await vars.getByText("Add to draft").isDisabled());
      await vars.getByLabel("Variable name").fill("tripLimit");
      await vars.getByLabel("Initial value").fill(literal);
      assert.equal(await vars.locator("pre i").count(),0);
      await vars.getByText("Add to draft").click();
      assert.equal(await label("Enabled").isChecked(),true);
      assert.ok((await page.inputValue("#ae-source")).endsWith(JSON.stringify(literal)));
      await save();
      assert.ok(!received.includes("must-not-run"));
      await page.click("#ae-show-variables");
      await vars.getByLabel("Variable name").fill("tripLimit");
      assert.ok(await vars.getByText("Add to draft").isDisabled());
      await vars.getByLabel("Variable",{exact:true}).selectOption("1");
      assert.equal(await vars.getByLabel("Initial value").inputValue(),literal);
      assert.equal(reads.length,0);
      await refresh.click();
      await page.waitForSelector("#ae-inspection button:enabled");
      await page.waitForFunction(()=>document.querySelector("#ae-inspection pre").textContent.startsWith("Text · "));
      assert.equal(await snapshot.textContent(),"Text · "+JSON.stringify(literal));
      assert.equal(await snapshot.locator("i").count(),0);
      assert.equal(reads.length,1);
      const [read] = reads;
      assert.equal(read.postDataJSON().inspect,"tripLimit");
      const checkRead = async changes => {
        const response = await page.request.post(read.url(),{
          headers:{authorization:(await read.allHeaders()).authorization},
          data:{...read.postDataJSON(),...changes},
        });
        assert.equal(response.ok(),false);
      };
      await checkRead({inspect:"destination"});
      await checkRead({inspect:"MistVars.tripLimit"});
      await checkRead({revision:"stale"});
      await vars.getByRole("button",{name:"Clear",exact:true}).click();
      assert.equal(await snapshot.textContent(),"");

      // A reply overtaken by a switch away and back must stay hidden.
      let pending;
      await page.route("**/automation",route=>{ pending = route; },{times:1});
      await refresh.click();
      await until(()=>pending);
      const choose = vars.getByLabel("Variable",{exact:true});
      await choose.selectOption("");
      assert.ok(await refresh.isHidden());
      await choose.selectOption("1");
      const resumed = page.waitForResponse(r=>r.request()===pending.request());
      await pending.continue();
      await (await resumed).finished();
      await pause(50);
      assert.equal(await snapshot.textContent(),"");

      await refresh.click();
      await page.waitForFunction(()=>document.querySelector("#ae-inspection pre").textContent.startsWith("Text · "));
      socket.write(Buffer.from([255,251,1]));
      await page.waitForSelector("#line[type=password]");
      assert.equal(await snapshot.textContent(),"");
      await checkRead({});
      socket.write(Buffer.from([255,252,1]));
      await page.waitForFunction(()=>!current.secret);
      assert.equal(await snapshot.textContent(),"");
      assert.equal(reads.length,3);
      await vars.getByLabel("Value type").selectOption("number");
      assert.ok(await vars.getByText("Update draft").isDisabled());
      await vars.getByLabel("Initial value").fill("12");
      await vars.getByText("Update draft").click();
      await page.click("#ae-undo");
      assert.ok((await page.inputValue("#ae-source")).endsWith(JSON.stringify(literal)));
      await page.click("#ae-redo");
      await save();
      await close();
      await open("aliases");
      await add("Travel",'assert(MistVars.tripLimit == 12); MistVars.tripLimit = 13; send("go "..destination,false)');
      const debuggerPanel = page.locator("#ae-pattern-debugger");
      const testPattern = debuggerPanel.getByRole("button",{name:"Test pattern"});
      const sample = debuggerPanel.getByLabel("Sample line");
      const captures = debuggerPanel.locator("tbody tr");
      const previews = [];
      page.on("request",r=>{
        if (r.url().endsWith("/automation") && r.postDataJSON()?.preview) previews.push(r.postDataJSON());
      });
      await label("Regular expression").fill("(?<word>trip)(!)?");
      await debuggerPanel.locator("summary").click();
      await sample.fill("🌊trip! <i>trip</i>");
      assert.equal(previews.length,0);
      await testPattern.click();
      await captures.nth(5).waitFor();
      assert.deepEqual(await captures.nth(1).locator("td").allTextContents(),["1","1 · word","matches[2]","2–6",'"trip"']);
      assert.deepEqual(await captures.nth(5).locator("td").allTextContents(),["2","2","matches[6]","—","Unmatched"]);
      assert.equal(previews.length,1);
      assert.deepEqual(Object.keys(previews[0]).sort(),["generation","preview"]);
      assert.deepEqual(previews[0].preview,{pattern:{regex:"(?<word>trip)(!)?"},alias:true,all:true,sample:"🌊trip! <i>trip</i>"});
      await captures.nth(1).locator("button").click();
      assert.equal(await sample.evaluate(el=>el.value.slice(el.selectionStart,el.selectionEnd)),"trip");
      assert.ok(!received.includes("go west"));
      await label("Regular expression").fill("(");
      assert.equal(await captures.count(),0);
      await testPattern.click();
      await debuggerPanel.locator('[role="status"]:not(:empty)').filter({hasNotText:"Testing…"}).waitFor();
      assert.equal(await captures.count(),0);
      socket.write(Buffer.from([255,251,1]));
      await page.waitForSelector("#line[type=password]");
      assert.equal(await sample.inputValue(),"");
      assert.equal(await debuggerPanel.getByRole("status").textContent(),"");
      socket.write(Buffer.from([255,252,1]));
      await page.waitForFunction(()=>!current.secret);
      await save(false);
      await page.waitForSelector("#ae-message.error");
      assert.equal(await page.inputValue("#ae-name"),"Travel");
      await label("Regular expression").fill("^trip$");
      await save();
      await close();

      await open("triggers");
      await add("Weather",'send("take shelter",false)');
      await label("Match 1").selectOption("exact");
      await label("Pattern 1").fill("Rain arrives");
      await page.getByRole("button",{name:"Add pattern",exact:true}).click();
      const blank = page.locator(".ae-blank");
      assert.deepEqual([await blank.nth(0).isVisible(),await blank.nth(1).isVisible()],[false,true]);
      assert.equal(await blank.nth(1).innerText(),"This pattern is empty, so it matches nothing.");
      await label("Pattern 2").fill("storm");
      assert.ok(await blank.nth(1).isHidden());
      await debuggerPanel.locator("summary").click();
      await sample.fill("🌧 [storm] x42.");
      const generate = debuggerPanel.getByText("Build from sample",{exact:true});
      await generate.click();
      const builder = debuggerPanel.locator("#ae-sample-captures");
      const insert = builder.getByText("Add generated pattern");
      assert.ok(await insert.isDisabled());
      const mark = async (part,key)=>{
        await builder.locator("textarea").evaluate((el,part)=>{
          const start = el.value.indexOf(part);
          el.setSelectionRange(start,start+part.length);
        },part);
        await builder.locator("input").fill(key);
        await builder.getByText("Add capture").click();
      };
      await mark("42","qty");
      await mark("storm","kind");
      assert.equal(await page.locator(".ae-pattern").count(),2);
      await insert.click();
      assert.equal(await label("Pattern 1").inputValue(),"Rain arrives");
      assert.equal(await label("Pattern 2").inputValue(),"storm");
      assert.equal(await label("Pattern 3").inputValue(),String.raw`🌧 \[(?<kind>\S+?)\] x(?<qty>[0-9]+?)\.`);
      await sample.fill("🌧 [snow] x123.");
      await testPattern.click();
      await captures.nth(2).waitFor();
      assert.equal(await captures.nth(2).locator("td").last().textContent(),'"123"');
      await page.getByLabel("Remove pattern 3",{exact:true}).click();
      await generate.click();
      await mark("123","n");
      await debuggerPanel.getByRole("button",{name:"Clear",exact:true}).click();
      assert.equal(await builder.count(),0);
      assert.equal(await page.locator(".ae-pattern").count(),2);
      await sample.fill("storm and storm");
      await testPattern.click();
      await debuggerPanel.getByText("No match.",{exact:true}).waitFor();
      await debuggerPanel.locator("select").first().selectOption("2");
      await testPattern.click();
      await captures.first().waitFor();
      assert.equal(await captures.count(),1);
      await label("Occurrences").selectOption("all");
      assert.equal(await captures.count(),0);
      await testPattern.click();
      await captures.nth(1).waitFor();
      assert.equal(await captures.nth(1).locator("button").textContent(),"10–15");
      // Skip Lua and wrap around, testing just one text pattern per click.
      const nextPattern = debuggerPanel.getByRole("button",{name:"Test next"});
      const selectedPattern = debuggerPanel.getByLabel("Test pattern");
      const addPattern = page.getByRole("button",{name:"Add pattern",exact:true});
      await addPattern.click();
      await label("Match 3").selectOption("lua_condition");
      await label("Lua condition 3").fill('error("do not execute")');
      await debuggerPanel.getByText("Lua conditions never run here.").waitFor();
      await addPattern.click();
      await label("Pattern 4").fill("and");
      const beforeNext = previews.length;
      await nextPattern.click();
      await captures.first().waitFor();
      assert.equal(previews.length,beforeNext+1);
      assert.deepEqual(previews.at(-1).preview.pattern,{substring:"and"});
      assert.equal(await selectedPattern.inputValue(),"4");
      await page.getByLabel("Remove pattern 3",{exact:true}).click();
      assert.equal(await selectedPattern.inputValue(),"3");
      assert.equal(await captures.count(),0);
      await nextPattern.click();
      await debuggerPanel.getByText("No match.",{exact:true}).waitFor();
      assert.equal(await selectedPattern.inputValue(),"1");
      await page.getByLabel("Remove pattern 3",{exact:true}).click();
      await selectedPattern.selectOption("2");
      await sample.fill("storm ".repeat(65));
      await testPattern.click();
      await captures.nth(63).waitFor();
      assert.match(await debuggerPanel.getByRole("status").textContent(),/Showing first 64/);
      assert.ok(!received.includes("take shelter"));
      await debuggerPanel.locator("summary").click();
      await page.click(".ae-advanced summary");
      await label("Multiple patterns").selectOption("sequence");
      await label("Additional lines to match").fill("2");
      await label("Multiple patterns").selectOption("any");
      assert.ok(await label("Additional lines to match").isDisabled());
      await label("Command").fill("weather");
      const fire = label("Fire length (extra lines)");
      await fire.fill("3");
      await label("Deactivate after first match").check();
      assert.equal(await fire.inputValue(),"0");
      assert.ok(await fire.isDisabled());
      await label("Deactivate after first match").uncheck();
      assert.ok(await fire.isEnabled());
      await label("Match all occurrences").check();
      await label("Highlight matches").check();
      await label("Background").fill("#ffccee");
      await label("Play sound").check();
      await label("Sound file in profile media folder").fill("../outside.wav");
      await save(false);
      await label("Sound file in profile media folder").fill("alerts/rain.wav");
      await save();
      await close();

      await open("triggers");
      await add("Delayed red",'send("red after start",false)');
      await label("Match 1").selectOption("lua_condition");
      await label("Lua condition 1").fill("return (");
      await save(false);
      await label("Lua condition 1").fill('if line == "diagnostic" then error("predicate issue") end');
      await save();
      await close();
      socket.write("diagnostic\r\n");
      await page.click("#log-menu summary");
      await page.click("#show-errors");
      await page.getByRole("button",{name:"Open condition",exact:true}).click();
      await page.waitForSelector('textarea[aria-label="Lua condition 1"]:focus');
      assert.equal(await page.inputValue("#ae-name"),"Delayed red");
      await label("Lua condition 1").fill('return line == "Start"');
      await page.getByRole("button",{name:"Add pattern",exact:true}).click();
      await label("Match 2").selectOption("spacer");
      await label("Wait lines 2").fill("1");
      await page.getByRole("button",{name:"Add pattern",exact:true}).click();
      await label("Match 3").selectOption("color");
      await label("ANSI foreground 3").selectOption("1");
      await label("ANSI background 3").selectOption("-1");
      await debuggerPanel.locator("summary").click();
      assert.ok(await testPattern.isDisabled());
      assert.ok(await nextPattern.isHidden());
      assert.match(await debuggerPanel.innerText(),/Lua conditions never run here.*Spacers need multiple lines.*ANSI colors need styled output/);
      await debuggerPanel.locator("summary").click();
      await save(false);
      await page.click(".ae-advanced summary");
      await label("Multiple patterns").selectOption("sequence");
      await label("Additional lines to match").fill("1");
      await save();
      await close();

      await page.click("#foot-stop");
      await page.waitForFunction(()=>current.automationPaused);
      socket.write("Rain arrives\r\n");
      await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Rain arrives"));
      assert.ok(!received.includes("take shelter"));
      await field.press("Control+Alt+s");
      await page.waitForFunction(()=>!current.automationPaused);
      // An older view must not be able to erase the newly saved rules.
      const replay = await page.request.post(oldEdit.url(),{
        headers:{authorization:(await oldEdit.allHeaders()).authorization},data:oldEdit.postDataJSON(),
      });
      assert.equal(replay.ok(),false);
    } else {
      await page.click("#tools-menu summary");
      await page.click("#script-editor");
      await page.waitForSelector("#ae-add");
      await close();
      await open("triggers");
      assert.equal(await label("Command").inputValue(),"weather");
      assert.equal(await label("Multiple patterns").inputValue(),"any");
      assert.equal(await label("Background").inputValue(),"#ffccee");
      assert.equal(await label("Sound file in profile media folder").inputValue(),"alerts/rain.wav");
      await close();
      await open("timers");
      assert.equal(await label("Enabled").isChecked(),false);
      await close();
      await open("scripts");
      assert.equal(await page.inputValue("#ae-source"),'destination="west"');
      await close();
      await page.waitForFunction(()=>current?.keys?.length);
      await field.press("Shift+F2");
    }
    await field.fill("trip");
    await field.press("Enter");
    await until(()=>received.includes("go west\r\n"));
    await open("scripts");
    await page.click("#ae-show-variables");
    const inspectPanel = page.locator("#ae-variables");
    await inspectPanel.getByLabel("Variable",{exact:true}).selectOption("1");
    await inspectPanel.getByRole("button",{name:"Refresh live value"}).click();
    await inspectPanel.getByText("Number · 13",{exact:true}).waitFor();
    assert.equal(await inspectPanel.getByLabel("Initial value").inputValue(),"12");
    await inspectPanel.getByRole("button",{name:"Cancel"}).click();
    await close();
    socket.write("Rain arrives\r\n");
    await until(()=>received.includes("take shelter\r\n"));
    for (const line of ["go west","take shelter","signal"]) {
      assert.equal(received.split(line+"\r\n").length,2,line+" must run exactly once");
    }
    assert.ok(received.includes("weather\r\n"));
    socket.write("storm and storm\r\n");
    await until(()=>received.split("take shelter\r\n").length === 3);
    await page.waitForFunction(()=>[...document.querySelectorAll("#log span")].filter(
      span=>span.textContent === "storm" && getComputedStyle(span).backgroundColor === "rgb(255, 204, 238)"
    ).length === 2);
    assert.ok(!received.includes("trip\r\n"));
    socket.write("Start\r\nplain\r\n\x1b[31mtoo late\x1b[0m\r\n");
    socket.write("Start\r\n\x1b[31mnow\x1b[0m\r\n");
    await until(()=>received.includes("red after start\r\n"));
    assert.equal(received.split("red after start\r\n").length,2);
    if (first) {
      await open("triggers");
      for (const [marker,hide,omit] of filters) {
        await add(marker,'send("observed '+marker.slice(6)+'",false)');
        await label("Match 1").selectOption("exact");
        await label("Pattern 1").fill(marker);
        await page.locator(".ae-advanced summary").click();
        await label("Hide line in console").setChecked(hide);
        await label("Omit line from transcript").setChecked(omit);
      }
      await save();
      await close();
    }
    socket.write(filters.map(([marker])=>marker+"\r\n").join("")+"FilterEnd\r\n");
    await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("FilterEnd"));
    const visible = await page.textContent("#log");
    for (const [marker,hide] of filters) {
      const signal = "observed "+marker.slice(6)+"\r\n";
      await until(()=>received.includes(signal));
      assert.equal(received.split(signal).length,2,marker+" action must run once");
      assert.equal(visible.includes(marker),!hide,marker+" in console");
    }
    assert.deepEqual(errors,[]);
    const exited = once(child,"exit");
    await quit(diagnostics);
    await exited;
    const logs = path.join(home,"logs");
    const files = fs.readdirSync(logs).filter(f=>f.endsWith(first ? ".txt" : ".html"));
    assert.equal(files.length,1);
    const transcript = fs.readFileSync(path.join(logs,files[0]),"utf8");
    assert.ok(transcript.includes("FilterEnd"));
    for (const [marker,,omit] of filters)
      assert.equal(transcript.includes(marker),!omit,marker+" in transcript");
    child.stderr.destroy();
    await page.close();
    child = null;
  }
  console.log("Live automation menus, validation, stale edits, shortcuts, aliases, triggers and restart passed");
} finally {
  socket?.destroy();
  child?.kill();
  child?.stderr.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
