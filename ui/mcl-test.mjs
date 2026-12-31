// Build the Rust binary first. Set CHROMIUM to a local executable.
import { chromium } from "playwright-core";
import net from "node:net";
import { gunzipSync } from "node:zlib";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import assert from "node:assert/strict";
import { setTimeout as pause } from "node:timers/promises";
import { quit } from "./quit.mjs";

async function until(predicate) {
  for (let i = 0; i < 500; i++) {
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
  for (const first of [true,false]) {
    let diagnostics="", received="";
    const peer = once(server,"connection");
    child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],
      {stdio:["ignore","ignore","pipe"]});
    child.stderr.on("data",chunk=>diagnostics+=chunk.toString());
    await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostics));
    [socket] = await peer;
    socket.on("data",chunk=>received+=chunk.toString("latin1"));
    const page = await browser.newPage({viewport:{width:1000,height:730}});
    const errors = [];
    page.on("pageerror",e=>errors.push(e));
    page.setDefaultTimeout(15000);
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
    if (first) {
      await open("triggers");
      // Synthetic world above the previous paste limits. No real player data.
      const block = '<trigger enabled="y" group="Legacy" regexp="y" repeat="y" ignore_case="y" custom_colour="17" other_text_colour="Tomato" keep_evaluating="y" match="Beacon"/>';
      const world = '<?xml version="1.0"?><!DOCTYPE muclient><muclient><world password="not-imported"/><triggers>'+
        block+Array.from({length:519},(_,i)=>block.replace("Beacon","unused"+i)).join("")+
        '<trigger enabled="y" regexp="y" match="Beacon"><send>not-active</send></trigger>'+
        '<trigger enabled="y" regexp="y" match="Beacon" custom_colour="17" other_text_colour="#abcdef"><send>reject;this</send></trigger>'+
        '</triggers><aliases><alias enabled="y" send_to="12" match="*"><send>not-imported</send></alias></aliases>'+
        '<macros><macro name="F8" type="send_now"><send>survey</send></macro><macro name="F9" type="replace"><send>prepare survey</send></macro>'+
        '<macro name="named" type="send_now"><send>find path</send></macro><macro name="F2" type="insert"><send>shiny</send></macro></macros>'+
        '<keypad><key name="7"><send>northwest</send></key><key name="Ctrl+7"/></keypad><!--'+"x".repeat(70000)+'--></muclient>';
      for (const index of [0,2,3]) {
        await page.click("#ae-import");
        const r = page.locator("#ae-import-review");
        await r.locator("input[type=file]").setInputFiles({name:"Fixture.MCL",mimeType:"text/xml",buffer:Buffer.from(world)});
        await r.locator("select").selectOption({index});
        if (!index) {
          await r.locator("select").selectOption({index:1});
          assert.ok(await r.getByText("Add rules").isDisabled());
          await r.locator("select").selectOption({index:0});
          assert.match(await r.innerText(),/522 triggers ready · 0 skipped · 1 command omitted/);
          await r.getByRole("button",{name:"Clear visible"}).click();
          assert.ok(await r.getByText("Add rules").isDisabled());
          await r.getByLabel("Filter rules").fill("unused");
          await r.getByRole("button",{name:"Select visible"}).click();
          assert.match(await r.innerText(),/519 selected/);
          await r.getByLabel("Filter rules").fill("");
          await r.getByRole("button",{name:"Select visible"}).click();
          await r.getByLabel(/Only skipped/).check();
          assert.equal(await r.locator("li:visible").count(),1);
          assert.match(await r.innerText(),/522 selected \(521 hidden\)/);
          await r.locator("li:visible input").uncheck();
          await r.getByLabel(/Keep original groups/).check();
          await r.getByLabel(/Put colour-only/).check();
          assert.ok(!await r.getByLabel(/Keep original groups/).isChecked());
        }
        if (index===2) {
          assert.match(await r.innerText(),/Replace command line/);
          assert.match(await r.innerText(),/3 keys ready · 0 skipped · 1 needs a shortcut/);
          assert.match(await r.innerText(),/Not selected — Choose a shortcut\./);
          await r.getByLabel(/Only skipped/).check();
          assert.equal(await r.locator("li:visible").count(),1);
          await r.getByLabel(/Only skipped/).uncheck();
          const record=r.getByRole("button",{name:"Record shortcut for Macro named"});
          await record.click();
          await record.press("Escape");
          assert.ok(await r.isVisible());
          await record.click();
          await record.press("F8");
          assert.match(await r.innerText(),/Shortcut already assigned/);
          await record.click();
          await record.press("Shift+F6");
          assert.match(await r.innerText(),/4 keys ready · 0 skipped/);
          assert.match(await r.innerText(),/Shift\+F6/);
        }
        if (index===3) {
          assert.match(await r.innerText(),/1 key ready · 0 skipped · 1 unbound/);
          assert.ok(await r.getByLabel(/Only skipped/).isHidden());
          await r.locator("select").selectOption({index:2});
          assert.ok(await r.getByText("Add rules").isDisabled());
          assert.match(await r.innerText(),/Shortcut already assigned/);
          await r.locator("select").selectOption({index:3});
        }
        await r.getByText("Add rules").click();
        await r.waitFor({state:"detached"});
      }
      // Lists require an explicit choice. Never keep a prefix of an unsafe list.
      await page.click("#ae-import");
      const review = page.locator("#ae-import-review");
      await review.locator("textarea").fill('<macros>'+
        '<macro name="F3" type="send_now"><send>look;survey\nscore;</send></macro>'+
        '<macro name="F4" type="send_now"><send>reject-first;login not-imported;reject-last</send></macro>'+
        '<macro name="F5" type="send_now"><send>reject;;this</send></macro>'+
        '<macro name="F6" type="replace"><send>reject;this</send></macro>'+
        '<macro name="F7" type="send_now"><send>'+"look;".repeat(17)+'</send></macro></macros>');
      await review.getByRole("button",{name:"Preview"}).click();
      assert.ok(await review.getByText("Add rules").isDisabled());
      await review.getByLabel(/Split commands/).check();
      assert.match(await review.innerText(),/1 key ready · 4 skipped/);
      await review.getByText("Add rules").click();
      await review.waitFor({state:"detached"});
      for (const [type,section] of [["trigger","triggers"],["alias","aliases"]]) {
        await page.click("#ae-import");
        await review.getByLabel(/Split commands/).check();
        await review.locator("textarea").fill(`<${section}>`+
          `<${type} enabled="y" match="survey"><send>look;score</send></${type}>`+
          `</${section}>`);
        await review.getByRole("button",{name:"Preview"}).click();
        await review.getByText("Add rules").click();
        await review.waitFor({state:"detached"});
      }
      // The original export declares Latin-1 but has only ASCII bytes.
      // Exercise the legacy path with actual CP1252 punctuation and accents.
      await page.click("#ae-import");
      // A supported declaration or UTF-16 BOM is required for non-UTF-8.
      const encoded = buffer => review.locator("input[type=file]").setInputFiles({
        name:"Encoded.mcl",mimeType:"text/xml",buffer
      });
      const worldBytes = (header,name) => Buffer.from('<?xml version="1.0" encoding="'+header+'"?><aliases><alias enabled="y" match="'+name+'"><send>look</send></alias></aliases>',"latin1");
      await encoded(worldBytes("CP1251","\xef\xf0\xe8\xe2\xe5\xf2"));
      await review.getByText(/Windows-1251 · 1 alias ready/).waitFor();
      assert.match(await review.innerText(),/привет/);
      await encoded(worldBytes("Shift_JIS","\x82\xa0"));
      await review.getByText(/Shift_JIS · 1 alias ready/).waitFor();
      assert.match(await review.innerText(),/あ/);
      await encoded(worldBytes("Big5","\xff"));
      await review.getByText(/Unable to decode Big5/).waitFor();
      assert.ok(await review.getByText("Add rules").isDisabled());
      await encoded(worldBytes("x-user-defined","\xff"));
      await review.getByText(/Invalid UTF-8/).waitFor();
      const utf16 = Buffer.from('\ufeff<aliases><alias enabled="y" match="探索"><send>look</send></alias></aliases>',"utf16le");
      for (const format of ["UTF-16LE","UTF-16BE"]) {
        await encoded(format==="UTF-16LE" ? utf16 : Buffer.from(utf16).swap16());
        await review.getByText(new RegExp(format+" · 1 alias ready")).waitFor();
        assert.match(await review.innerText(),/探索/);
      }
      await encoded(Buffer.from('<?xml version="1.0" encoding="iso-8859-1"?><aliases><alias enabled="y" match="café"><send>look</send></alias></aliases>'));
      await review.getByText(/1 alias ready/).waitFor();
      await review.getByText(/café/).waitFor();
      assert.doesNotMatch(await review.innerText(),/Windows-1252/);
      const timerFile = (encoding,bytes) => review.locator("input[type=file]").setInputFiles({
        name:"Timer.mcl",mimeType:"text/xml",buffer:Buffer.from(
          '<?xml version="1.0" encoding="'+encoding+'"?><timers>'+
          '<timer enabled="y" name="Café '+bytes+'" second="0.350"><send>timer-ping</send></timer>'+
          '<timer enabled="y" name="Reminder" second="0.1" one_shot="y"><send>timer-once</send></timer>'+
          '<timer enabled="y" name="Staggered" hour="2" minute="1" second="0.250" offset_hour="1" offset_minute="1" offset_second="0.125"><send>stagger</send></timer>'+
          '<timer enabled="y" name="Earlier" second="1.001" offset_second="1" one_shot="Y"><send>early</send></timer>'+
          '<timer name="Midnight" at_time="y" enabled="y"><send>midnight</send></timer>'+
          '<timer enabled="y" name="End of day" at_time="1" hour="23" minute="59" second="59.999" one_shot="y" send_to="2"><send>day ends</send></timer>'+
          ['at_time="y" offset_second="1"','at_time="yes"','at_time="Y" hour="24"','one_shot="bad"','offset_second="2"','active_closed="y"',
           'offset_minute="60"','offset_hour="-1"','offset_second="0.0015"','offset_second="3"',
           'script="run"','send_to="12"','hour="24"','minute="60"'].map(attr=>
            '<timer enabled="y" '+attr+' second="2"><send>not-imported</send></timer>').join("")+
          '<timer enabled="y" second="0"><send>not-imported</send></timer>'+
          '<timer enabled="y" second="2"><send>login not-imported</send></timer></timers>',"latin1")
      });
      await timerFile("UTF-8","bad");
      await review.getByText(/Invalid UTF-8/).waitFor();
      assert.ok(await review.getByText("Add rules").isDisabled());
      await timerFile("iso-8859-1","\x96");
      await review.getByText(/Windows-1252 · 6 timers ready · 16 skipped/).waitFor();
      assert.match(await review.innerText(),/Café –/);
      assert.match(await review.innerText(),/Once after 100 ms/);
      assert.match(await review.innerText(),/First after 3600125 ms, then every 7260250 ms/);
      assert.match(await review.innerText(),/Once after 1 ms/);
      assert.match(await review.innerText(),/Daily at 00:00:00\.000 local time/);
      assert.match(await review.innerText(),/Once at 23:59:59\.999 local time/);
      await review.getByText("Add rules").click();
      await review.waitFor({state:"detached"});
      // Only the exact repeat template gets a local replacement.
      await page.click("#ae-import");
      const repeat = '<alias enabled="y" match="^#(\\d+) (.*)$" expand_variables="y" regexp="y" send_to="12">'+
        '<send>Execute (EvaluateSpeedwalk ("%1 (%2)"))</send></alias>';
      await review.locator("textarea").fill("<aliases>"+repeat+
        repeat.replace("</send>",' print("not-imported")</send>')+
        repeat.replace("%2","%1")+repeat.replace('send_to=', 'script="other" send_to=')+
        repeat.replace(".*","other")+"</aliases>");
      await review.getByRole("button",{name:"Preview"}).click();
      assert.match(await review.innerText(),/1 alias ready · 4 skipped/);
      assert.match(await review.innerText(),/Repeat game command/);
      await review.getByText("Add rules").click();
      await review.waitFor({state:"detached"});
      for (const type of ["alias","trigger","timer"]) {
        await page.click("#ae-import");
        const entries = ["Old","Other","Old","Excluded"].map((group,i)=>
          `<${type} enabled="y" group="${group}" name="Extra${i}" ${type==="timer"?'second="20"':'match="extra'+i+'"'}><send>score</send></${type}>`);
        const section = type==="alias" ? "aliases" : type+"s";
        await review.locator("textarea").fill(`<${section}>${entries.join("")}</${section}>`);
        await review.getByRole("button",{name:"Preview"}).click();
        await review.getByLabel(/Keep original groups/).check();
        await review.getByLabel("Import Extra3").uncheck();
        await review.getByLabel("Filter rules").fill("Group Old");
        assert.equal(await review.locator("li:visible").count(),2);
        await review.getByText("Add rules").click();
        await review.waitFor({state:"detached"});
      }
      // A stable sequence sort is opt-in and keeps group and checkbox identities.
      for (const [section,tag] of [["aliases","alias"],["triggers","trigger"]]) {
        await page.click("#ae-import");
        const entries=["10000",null,"0","100","12","10001","-1","2.5",""].map((n,i)=>
          `<${tag} enabled="y" name="Seq${i}" group="Batch" match="order ${i}"`+
          (n===null ? "" : ` sequence="${n}"`)+`><send>look</send></${tag}>`);
        await review.locator("textarea").fill(`<${section}>${entries.join("")}</${section}>`);
        await review.getByRole("button",{name:"Preview"}).click();
        assert.match(await review.innerText(),/5 (aliases|triggers) ready · 4 skipped/);
        const sort=review.getByLabel(/Use MUSHclient sequence/);
        const names=()=>review.locator("li:visible strong").allTextContents();
        assert.ok(!await sort.isChecked());
        await review.getByLabel(/Keep original groups/).check();
        await review.getByLabel("Import Seq4").uncheck();
        await review.getByLabel("Filter rules").fill("Sequence 100");
        await sort.check();
        assert.deepEqual(await names(),["Seq1","Seq3","Seq0"]);
        await review.getByLabel("Filter rules").fill("");
        await sort.uncheck();
        assert.deepEqual((await names()).slice(0,5),["Seq0","Seq1","Seq2","Seq3","Seq4"]);
        await sort.check();
        assert.deepEqual((await names()).slice(0,5),["Seq2","Seq4","Seq1","Seq3","Seq0"]);
        assert.ok(!await review.getByLabel("Import Seq4").isChecked());
        await review.getByText("Add rules").click();
        await review.waitFor({state:"detached"});
      }
      // Variable destinations never emit game commands. Captures require
      // opt-in and literals stay hidden, including in rejected rows.
      for (const [section,tag,attrs] of [
        ["triggers","trigger",'enabled="y" match="Record *"'],
        ["aliases","alias",'enabled="y" match="record *"'],
        ["timers","timer",'enabled="y" second="1"'],
      ]) {
        await page.click("#ae-import");
        const rows=[["target",tag==="timer" ? 'local-only;look' : "%1"],
          ["password","secret-test"],["bad-key","invalid-test"],["target","login hidden-test"],
          ["target","@other"],["target",tag==="timer" ? "%1" : "%0"],
          ["target","hidden-test\n"],["target","%1\n"],["target","%2"]];
        await review.locator("textarea").fill("<"+section+">"+rows.map(([key,value],i)=>
          "<"+tag+' name="Store '+tag+i+'" '+attrs+' send_to="9" variable="'+key+'"><send>'+value+"</send></"+tag+">"
        ).join("")+"</"+section+">");
        await review.getByRole("button",{name:"Preview"}).click();
        if(tag!=="timer") {
          assert.match(await review.innerText(),/9 skipped/);
          await review.getByLabel(/Convert %1/).check();
        }
        await review.getByText(/Set MistVars.target/).waitFor();
        assert.match(await review.innerText(),/8 skipped/);
        assert.doesNotMatch(await review.innerText(),/secret-test|hidden-test|invalid-test|local-only/);
        const choice=review.getByLabel("Import Store "+tag+"0");
        assert.ok(!await choice.isChecked());
        await choice.check();
        await review.getByText("Add rules").click();
        await review.waitFor({state:"detached"});
      }
      // Local notes never become game commands, including with splitting on.
      for (const [section,tag,attrs,text] of [
        ["triggers","trigger",'enabled="y" match="Dock *" custom_colour="17" other_text_colour="red"',"Arrival: %1;look"],
        ["aliases","alias",'enabled="y" match="note *"',"Local: %1;score"],
        ["timers","timer",'enabled="y" second="0.1" one_shot="y"','Clock "ready";look'],
      ]) {
        await page.click("#ae-import");
        await review.getByLabel(/Split commands/).check();
        await review.locator("textarea").fill(`<${section}>`+
          `<${tag} name="Note ${tag}" ${attrs} send_to="2"><send>${text}</send></${tag}>`+
          `<${tag} ${attrs} send_to="2"><send>look;pin private-test</send></${tag}>`+
          `<${tag} ${attrs} send_to="2"><send>wrong %0</send></${tag}>`+
          `<${tag} ${attrs} send_to="1"><send>bad destination</send></${tag}>`+
          `<${tag} ${attrs} script="unsafe" send_to="2"><send>bad script</send></${tag}>`+
          `</${section}>`);
        await review.getByRole("button",{name:"Preview"}).click();
        if (tag!=="timer") {
          assert.ok(!await review.getByText(/Local output/).count());
          await review.getByLabel(/Convert %1/).check();
        }
        const good=review.locator("li").filter({hasText:"Note "+tag});
        await good.getByText(/Local output/).waitFor();
        assert.equal(await review.getByText(/Local output/).count(),1);
        assert.ok(!(await review.innerText()).includes("private-test"));
        await review.getByRole("button",{name:"Clear visible"}).click();
        await good.getByRole("checkbox").check();
        await review.getByText("Add rules").click();
        await review.waitFor({state:"detached"});
      }
      // Split script destinations only at line boundaries. Never import
      // a partial block or leak the rejected command into the preview.
      for (const [section,tag,attrs] of [
        ["timers","timer",'enabled="y" second="0.25"'],
        ["triggers","trigger",'enabled="y" match="refresh"'],
        ["aliases","alias",'enabled="y" match="refresh"'],
      ]) {
        await page.click("#ae-import");
        const scripts=[
          'world.Send("survey")\n  Note "Local only;look"\nSend("score")',
          'Send("reject-first")\nSend("login private-test")',
          'Send("reject-first")\nSend("look %1")',
          'Send("reject-first")\n\nNote("ignored")',
          'Send("reject-first")\nRun("ignored")',
          'Send("reject-first");Note("ignored")',
          Array(17).fill('Send("reject-first")').join("\n"),
        ];
        await review.locator("textarea").fill(`<${section}>`+scripts.map((script,i)=>
          `<${tag} name="Block${i}" ${attrs} send_to="12"><send>${script}</send></${tag}>`
        ).join("")+`</${section}>`);
        await review.getByRole("button",{name:"Preview"}).click();
        assert.match(await review.innerText(),/7 skipped/);
        await review.getByLabel(/Convert %1/).check();
        await review.getByLabel(/Split commands/).check();
        await review.getByText(/Rebuilt 3 literal calls/).waitFor();
        assert.match(await review.innerText(),/6 skipped/);
        assert.match(await review.innerText(),/Send: survey\s+Local output: Local only;look\s+Send: score/);
        assert.doesNotMatch(await review.innerText(),/private-test|reject-first/);
        if(tag==="alias") await review.getByText("Add rules").click();
        else await review.getByText("Cancel",{exact:true}).click();
        await review.waitFor({state:"detached"});
      }
      // Reference both ends of a real exported palette, declared after
      // the triggers. Duplicate slots and unrelated ANSI entries cannot win.
      const exported=gunzipSync(fs.readFileSync(new URL("./fixtures/QATest.mcl.gz",import.meta.url))).toString("latin1");
      const colours=exported.match(/<colours[^>]*>[\s\S]*?<\/colours>/)[0]
        .replace("</custom>",'<colour seq="2" text="red" back="blue"/></custom>');
      await page.click("#ae-import");
      await review.locator("textarea").fill('<muclient><triggers>'+
        '<trigger enabled="y" match="First" custom_colour="1"/>'+
        '<trigger enabled="y" match="Last" custom_colour="16"/>'+
        '<trigger enabled="y" match="Sea" custom_colour="17" other_text_colour="white" other_back_colour="teal"/>'+
        '<trigger enabled="y" match="Duplicate" custom_colour="2"/>'+
        '<trigger enabled="y" match="Invalid" custom_colour="17" other_text_colour="red" other_back_colour="currentColor"/>'+
        '<trigger enabled="y" match="Mixed" custom_colour="1" other_text_colour="red"/>'+
        '</triggers>'+colours+'</muclient>');
      await review.getByRole("button",{name:"Preview"}).click();
      assert.match(await review.innerText(),/3 triggers ready · 3 skipped/);
      assert.match(await review.innerText(),/#ff8080 on #000000/);
      assert.match(await review.innerText(),/#ffffff on #008080/);
      await review.getByText("Add rules").click();
      await review.waitFor({state:"detached"});
      // Suppression is a trigger action, even alongside a colour change.
      await page.click("#ae-highlights");
      await page.click("#hl-tool-import");
      await review.locator("textarea").fill(`<triggers>
        <trigger enabled="y" match="Both" omit_from_output="y" custom_colour="17" other_text_colour="red"/>
        <trigger enabled="y" match="Note" omit_from_log="y" custom_colour="17" other_text_colour="red"/>
      </triggers>`);
      await review.getByRole("button",{name:"Preview"}).click();
      assert.equal(await review.getByText(/Use Triggers to preserve/).count(),2);
      assert.ok(await review.getByText("Add to Highlights").isDisabled());
      await review.getByText("Cancel",{exact:true}).click();
      await review.waitFor({state:"detached"});
      await page.click("#ae-tabs [data-kind=triggers]");
      await page.click("#ae-import");
      await review.locator("textarea").fill(`<triggers>
        <trigger enabled="y" match="Quiet" custom_colour="0" omit_from_output="y" omit_from_log="n"/>
        <trigger enabled="y" match="Local" omit_from_output="n" omit_from_log="y"><send>survey</send></trigger>
        <trigger enabled="y" match="Both" omit_from_output="y" omit_from_log="y" custom_colour="17" other_text_colour="red"/>
        <trigger enabled="y" match="Invalid" omit_from_output="yes"/>
        <trigger enabled="y" match="Invalid" omit_from_log="1"/>
        <trigger enabled="y" match="Bad action" omit_from_log="y" custom_colour="17" other_text_colour="red"><send>login private-test</send></trigger>
      </triggers>`);
      await review.getByRole("button",{name:"Preview"}).click();
      assert.match(await review.innerText(),/3 triggers ready · 3 skipped/);
      assert.equal(await review.getByText("Hide line in console",{exact:true}).count(),2);
      assert.equal(await review.getByText("Omit line from transcript",{exact:true}).count(),2);
      assert.ok(!await review.getByLabel(/Put colour-only/).isVisible());
      assert.doesNotMatch(await review.innerText(),/private-test/);
      await review.getByText("Add rules").click();
      await review.waitFor({state:"detached"});
      const [response] = await Promise.all([page.waitForResponse(r=>r.url().endsWith("/automation") && r.request().method()==="POST"),page.click("#ae-save")]);
      assert.ok(response.ok());
      await page.waitForSelector("#ae-close:enabled");
      await close();
      const saved=fs.readFileSync(path.join(home,"mist-automation.json"),"utf8");
      assert.ok(!saved.includes("not-imported") && !saved.includes("reject;this"));
      const data=JSON.parse(saved);
      const callBlock=data.aliases.pop();
      assert.equal(callBlock.enabled,true);
      assert.equal(callBlock.source,'send("survey", false)\necho("Local only;look\\n")\nsend("score", false)');
      const muted=data.triggers.splice(-3);
      assert.ok(muted.every(t=>t.enabled && !t.source));
      assert.deepEqual(muted.map(t=>[!!t.options.hide_output,!!t.options.omit_log,t.options.command]),[
        [true,false,""],[false,true,"survey"],[true,true,""],
      ]);
      assert.deepEqual(muted[2].options.colorizer,[[255,0,0],[0,0,0]]);
      const paletteRules=data.triggers.splice(-3);
      assert.ok(paletteRules.every(t=>t.enabled));
      assert.deepEqual(paletteRules.map(t=>t.options.colorizer),[
        [[255,128,128],[0,0,0]], [[0,0,255],[0,0,0]], [[255,255,255],[0,128,128]],
      ]);
      // A one-shot timer turns itself off after it ran.
      const on=rule=>rule.enabled || !!rule.data?.once;
      for (const kind of ["triggers","aliases","timers"]) {
        const note=data[kind].pop();
        assert.ok(on(note) && note.source.includes("echo(") && !note.source.includes("send("));
        if (kind==="triggers") assert.equal(note.options.command,"");
        const write=data[kind].pop();
        assert.ok(on(write) && !write.source.includes("send("));
        assert.ok(write.source.endsWith('MistVars["target"] = '+(kind==="timers" ? '"local-only;look"' : 'value')));
        if(kind==="triggers") assert.equal(write.options.command,"");
      }
      for (const kind of ["aliases","triggers"]) {
        const rules=data[kind].splice(-5);
        assert.deepEqual(rules.map(x=>x.name),["Batch","Seq2","Seq1","Seq3","Seq0"]);
        assert.ok(rules.every(x=>x.enabled));
        assert.ok(rules.slice(1).every(x=>x.parent===data[kind].length));
      }
      for (const [kind,start] of [["aliases",2],["triggers",523],["timers",6]]) {
        const extra=data[kind].splice(start);
        assert.deepEqual(extra.map(x=>x.name),["Old","Extra0","Other","Extra1","Extra2"]);
        assert.deepEqual(extra.map(x=>x.parent),[null,start,null,start+2,start]);
        assert.ok(extra.every(on));
      }
      assert.equal(data.triggers.length,523);
      for (const item of [data.triggers.at(-1),data.aliases[0]]) {
        assert.equal(item.enabled,true);
        assert.equal(item.source,'send("look", false)\nsend("score", false)');
      }
      assert.equal(data.timers.length,6);
      assert.deepEqual(data.timers[4].data,{at:0,onceAt:false});
      assert.deepEqual(data.timers[5].data,{at:86399999,onceAt:true});
      assert.deepEqual(data.timers[2].data,{interval:7260250,offset:3660125});
      assert.deepEqual(data.timers[3].data,{once:1});
      assert.ok(data.timers.every(on));
      assert.deepEqual(data.timers[1].data,{once:100});
      assert.equal(data.timers[0].data,350);
      assert.equal(data.timers[0].name,"Café –");
      assert.equal(data.keys.length,6);
      assert.equal(data.aliases.length,2);
      assert.ok(data.aliases[1].enabled && !saved.includes("EvaluateSpeedwalk"));
      assert.ok(!saved.includes("reject-first"));
      assert.deepEqual(data.keys[2].data,[0x01000035,0x02000000]);
      assert.equal(data.triggers.filter(t=>t.parent===0 && t.enabled && !t.source && !t.options.command).length,520);
      assert.ok(data.triggers.every(t=>t.enabled));
      assert.ok(data.keys.every(k=>k.enabled));
    } else {
      await open("triggers");
      await page.click("#ae-activate");
      await page.click("#ae-save");
      await page.waitForSelector("#ae-save:disabled");
      await page.waitForSelector("#ae-close:enabled");
      await close();
      socket.write("BEACON and beacon\r\n");
      await page.waitForFunction(()=>[...document.querySelectorAll("#log span")].filter(
        span=>span.textContent.toLowerCase()==="beacon" && getComputedStyle(span).color==="rgb(255, 99, 71)").length===2);
      assert.ok(!received.includes("not-active"));
      for (const [kind,tag] of [["triggers","trigger"],["aliases","alias"],["timers","timer"]]) {
        await open(kind);
        await page.locator("#ae-tree button").filter({hasText:"Store "+tag+"0"}).click();
        await page.click("#ae-activate");
        await page.locator("#ae-tree button").filter({hasText:"Note "+tag}).click();
        await page.click("#ae-activate");
        await page.click("#ae-save");
        await page.waitForSelector("#ae-close:enabled");
        await close();
      }
      const beforeNotes=received;
      await field.fill("record danger;look");
      await field.press("Enter");
      socket.write("Record hello;look\r\n");
      socket.write("Dock North Pier\r\n");
      await field.fill("note harbour");
      await field.press("Enter");
      for (const text of ["Arrival: North Pier;look","Local: harbour;score",'Clock "ready";look']) {
        await page.waitForFunction(t=>document.querySelector("#log").textContent.includes(t),text);
      }
      assert.equal(received,beforeNotes);
      await open("keys");
      for (const name of ["Macro F9","Macro named","Macro F3","Macro F2"]) {
        await page.locator("#ae-tree button").filter({hasText:name}).click();
        await page.click("#ae-activate");
      }
      await page.click("#ae-save");
      await page.waitForSelector("#ae-save:disabled");
      await page.waitForSelector("#ae-close:enabled");
      await close();
      await page.waitForFunction(()=>current.keys.length===4);
      await field.fill("get 🌟old sword");
      await field.evaluate(input=>input.setSelectionRange(6,9));
      await field.press("F2");
      await page.waitForFunction(()=>document.getElementById("line").value==="get 🌟shiny sword");
      assert.equal(await field.evaluate(input=>input.selectionStart),11);
      await field.press("F2");
      await page.waitForFunction(()=>document.getElementById("line").value==="get 🌟shinyshiny sword");
      assert.ok(!received.includes("shiny"));
      await field.fill("old draft");
      await field.press("F9");
      await page.waitForFunction(()=>document.getElementById("line").value==="prepare survey");
      await field.press("Shift+F6");
      await until(()=>received.includes("find path\r\n"));
      await field.press("F3");
      await until(()=>received.includes("look\r\nsurvey\r\nscore\r\n"));
      assert.ok(!received.includes("prepare survey"));
      await open("aliases");
      await page.locator("#ae-tree button").filter({hasText:"Block0"}).click();
      await page.click("#ae-activate");
      await page.locator("#ae-tree button").filter({hasText:"Repeat game command"}).click();
      await page.click("#ae-activate");
      await page.click("#ae-save");
      await page.waitForSelector("#ae-close:enabled");
      await close();
      const offset = received.length;
      await field.fill("refresh");
      await field.press("Enter");
      await page.waitForFunction(()=>document.querySelector("#log").textContent.includes("Local only;look"));
      for (const text of ["#0 invalid","#100 invalid","#2 first/reverse","#2 login invalid","#2 @login invalid","#2 pin invalid","#3 look north","done"]) {
        await field.fill(text);
        await field.press("Enter");
      }
      await until(()=>received.includes("done\r\n"));
      assert.equal(received.slice(offset),"survey\r\nscore\r\n"+"look north\r\n".repeat(3)+"done\r\n");
      assert.ok(!received.includes("timer-ping"));
      assert.ok(!received.includes("timer-once"));
      await open("timers");
      await page.locator("#ae-tree button").filter({hasText:"Reminder"}).click();
      assert.ok(await page.getByLabel("Run once",{exact:true}).isChecked());
      await page.click("#ae-activate");
      await page.locator("#ae-tree button").filter({hasText:"Café –"}).click();
      await page.click("#ae-activate");
      await page.click("#ae-save");
      await page.waitForSelector("#ae-close:enabled");
      // Keep the editor open while the one-shot disarms in the live profile.
      await page.click('#ae-tabs [data-kind="aliases"]');
      await page.click("#ae-add");
      await page.fill("#ae-name","After reminder");
      await until(()=>received.split("timer-ping\r\n").length>=3);
      assert.equal(received.split("timer-once\r\n").length,2);
      await page.click("#ae-save");
      await page.waitForSelector("#ae-save:disabled");
      await page.waitForSelector("#ae-close:enabled");
      await close();
      await pause(250);
      assert.equal(received.split("timer-once\r\n").length,2);
      const savedAfter=JSON.parse(fs.readFileSync(path.join(home,"mist-automation.json"),"utf8"));
      assert.equal(savedAfter.aliases.at(-1).name,"After reminder");
      const timers=savedAfter.timers;
      assert.deepEqual(timers[4].data,{at:0,onceAt:false});
      assert.deepEqual(timers[5].data,{at:86399999,onceAt:true});
      assert.deepEqual(timers[2].data,{interval:7260250,offset:3660125});
      assert.equal(timers[1].enabled,false);
      assert.deepEqual(timers[1].data,{once:100});
    }
    assert.deepEqual(errors,[]);
    const exited = once(child,"exit");
    await quit(diagnostics);
    await exited;
    child.stderr.destroy();
    await page.close();
    child = null;
    if (first) {
      // The rest turns rules on one at a time, starting from a group that is off.
      const file=path.join(home,"mist-automation.json"), data=JSON.parse(fs.readFileSync(file,"utf8"));
      for (const kind of ["triggers","aliases","timers","keys","scripts"])
        for (const rule of data[kind] ?? []) if (kind!=="triggers" || rule.parent!==0) rule.enabled=false;
      fs.writeFileSync(file,JSON.stringify(data));
    }
  }
  console.log("MCL import, grouped activation, repeated colours, commands and restart passed");
} finally {
  socket?.destroy();
  child?.kill();
  child?.stderr.destroy();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
