// Real client, local Telnet server, synthetic Mudlet XML. Set MIST_CHECK_CATALOGUE=1 for an optional pinned download.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { quit } from "./quit.mjs";
import { readability } from "./readability.mjs";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-pm-"));
// Opt in to a Tideglass-sized local archive without distributing any artwork.
// "1" is 640 MB, "full" 1.8 GB, near the limit.
const large = ["1","compact","full"].includes(process.env.MIST_LARGE_PACKAGE);
const archive = path.join(home,"Harbour.mpackage");
if (large) execFileSync("python3",["-c",String.raw`
import sys,zipfile
with zipfile.ZipFile(sys.argv[1],"w") as z:
    z.writestr("Harbour Test.xml", """<MudletPackage><ScriptPackage><Script isActive="yes"><name>Ping</name><script>
local path=getMudletHomeDir().."/Harbour Test/art/5283.png"
local f=assert(io.open(path,"rb"))
assert(f:read(4)=="5283")
f:close()
tempExactMatchTrigger("Check package",function() send("package-working",false) end)
</script></Script></ScriptPackage></MudletPackage>""")
    for i in range(5284):
        z.writestr("art/%d.png"%i, str(i).encode().ljust(int(sys.argv[2]),b"x"))
    for i in range(109):
        z.writestr("scripts/%d.lua"%i,b"-- sample")
`,archive,{compact:"9700",full:"345000"}[process.env.MIST_LARGE_PACKAGE] ?? "121300"]);
// Mudlet's list as another game saved it today, so that this test asks nobody.
const today = Math.floor(Date.now()/1000);
fs.writeFileSync(path.join(home,"explore-packages.json"),JSON.stringify({next:today+80000,etag:"",packages:[
  {file:"AchaeaBeckon.mpackage",version:"0.2.3",author:"Someone",title:"Beckon helper"},
  ...Array.from({length:101},(_,i)=>({file:`Filler ${i}.mpackage`,version:"1",author:"",title:""})),
  {file:"Brand New.zip",version:"3",author:"<b>Anna</b>",title:"Shiny <i>things</i>"}]}));
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const server = net.createServer();
let socket, child, connections = 0;
server.on("connection",()=>connections++);
async function until(check,message) {
  for (let i=0;i<(large?3600:200);i++) {
    if (check()) return;
    await pause(50);
  }
  throw Error(message);
}
try {
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  for (const first of [true,false]) {
    const peer = once(server,"connection");
    const env = {...process.env};
    for (const k of Object.keys(env)) if (k.startsWith("MUD_MCP_")) delete env[k];
    child = spawn(binary,["127.0.0.1",String(server.address().port),"--web","--no-browser","--home",home],
      {env,stdio:["ignore","ignore","pipe"]});
    let diagnostic="", received="";
    child.stderr.on("data",chunk=>diagnostic+=chunk);
    await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostic),"No console");
    [socket] = await peer;
    socket.on("data",chunk=>received+=chunk.toString("latin1"));
    const page = await browser.newPage({viewport:{width:960,height:720}});
    page.setDefaultTimeout(large?180000:7000);
    const errors = [];
    page.on("pageerror",error=>errors.push(error));
    const lists = [];
    page.on("request",r=>{ const url = new URL(r.url()); if (url.pathname==="/package-catalogue") lists.push(url.search); });
    await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
    const line = page.locator("#line:enabled");
    const panel = page.locator("#package-manager[open]");
    const open = page.locator("#package-manager-open");
    const count = () => received.split("package-working\r\n").length-1;
    const probed = [];
    const probe = async (message,expected)=>{
      probed.push(message);
      socket.write("Check package\r\n"+message+"\r\n");
      await page.waitForFunction(text=>document.getElementById("log").textContent.includes(text),message);
      if (expected) await until(()=>count()>=expected,"Installed package did not respond");
      assert.equal(count(),expected);
    };
    const apply = async selector=>{
      const loaded = page.waitForEvent("load");
      await page.click(selector);
      await loaded;
      await panel.waitFor();
      await page.waitForSelector("#pm-search:focus");
      assert.equal(connections,1,"Package change opened a new game connection");
      for (const text of probed)
        assert.ok((await page.textContent("#log")).includes(text),text+" was cleared from the console");
    };
    const readable = async where=>{
      for (const mode of ["light","dark"]) {
        await page.emulateMedia({colorScheme:mode});
        await page.waitForFunction(v=>document.documentElement.dataset.theme===v,mode);
        const ratios = await panel.evaluate(readability,true);
        assert.ok(ratios.length>5);
        assert.deepEqual(ratios.filter(([,ratio])=>ratio<4.5),[],`${where} is hard to read in the ${mode} theme`);
        if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,`${where}-${mode}.png`)});
      }
    };
    await line.waitFor();
    if (first) {
      await line.press("Alt+o");
      await panel.waitFor();
      // Only opening Explore may ask Mudlet's list. Opening the manager reads the one that was saved.
      assert.deepEqual(lists,[""]);
      await page.click("#pm-explore");
      await page.waitForFunction(()=>document.querySelectorAll("#pm-results button").length>100);
      await until(()=>lists.length===2,"Explore did not ask for the list");
      assert.deepEqual(lists,["","?check=true"]);
      // A package that is not in M*st's own list says so before it is downloaded. Its words are only text.
      await page.fill("#pm-search","shiny");
      assert.equal(await page.locator("#pm-results button").innerText(),"Brand New\nNot tested with M*st · Shiny <i>things</i>");
      assert.equal(await page.textContent("#pm-author"),"<b>Anna</b>");
      assert.match(await page.textContent("#pm-info"),/Not tested with M\*st\..*no checksum/);
      assert.equal(await page.locator("#pm-info code").count(),0);
      await readable("untested");
      await page.fill("#pm-search","AchaeaBeckon");
      assert.equal(await page.locator("#pm-results button").count(),1);
      assert.match(await page.textContent("#pm-info"),/verify its checksum/);
      if (process.env.MIST_CHECK_CATALOGUE === "1") {
        const review = page.waitForResponse(r=>r.url().endsWith("/packages"),{timeout:100000});
        await page.click("#pm-preview");
        const response = await review;
        assert.ok(response.ok(),await response.text());
        assert.equal((await response.json()).candidate.sha256,
          "549a9d401cab7b2651f127bf6cad0d14189d5dde83c09de400df2171283b85fb");
        await page.waitForSelector("#pm-trust");
        assert.ok(await page.isDisabled("#pm-install"));
        await page.click("#pm-cancel");
      }
      await page.click("#pm-updates");
      assert.equal(await page.locator("#pm-results button").count(),0);
      await page.click("#pm-installed");
      const file = page.locator("#pm-file");
      await file.setInputFiles({name:"broken.xml",mimeType:"text/xml",buffer:Buffer.from("<invalid/>")});
      await page.waitForSelector("#pm-message.error");
      assert.ok(await page.isHidden("#pm-trust"));
      await readable("error");
      // Chromium discards inspector response bodies for very large requests.
      if (large) await page.evaluate(()=>{
        const original=window.fetch;
        window.fetch=async (...args)=>{
          const res=await original(...args);
          if (res.url.includes("/package-review?")) window.reviewBody=await res.clone().text();
          return res;
        };
      });
      {
        const unused={name:"Discard.xml",mimeType:"text/xml",buffer:Buffer.from(
          '<MudletPackage><ScriptPackage><Script isActive="yes"><name>Unused</name><script>ready=true</script></Script></ScriptPackage></MudletPackage>')};
        const upload = page.waitForResponse(r=>r.url().includes("/package-review?"));
        await file.setInputFiles(unused);
        const response=await upload;
        const data=await response.json();
        const url=new URL(response.url());
        const headers={authorization:(await response.request().allHeaders()).authorization};
        const dropped=page.waitForResponse(r=>r.url().endsWith("/packages") && r.request().postDataJSON().action==="discard");
        await page.click("#pm-cancel");
        assert.ok((await dropped).ok());
        const stale=await page.request.post(url.origin+"/packages",{headers,data:{
          action:"install",generation:Number(url.searchParams.get("generation")),revision:data.revision,sha256:data.candidate.sha256}});
        assert.equal(stale.status(),409);
        assert.ok(await page.isHidden("#pm-install"));
        await file.setInputFiles(unused);
        await page.check("#pm-trust");
        // Report the oversized selection without allocating a large browser buffer.
        const choose=mebibytes=>file.evaluate((input,mebibytes)=>{
          const dt=new DataTransfer();
          dt.items.add(new File(["x"],"TooBig.mpackage"));
          input.files=dt.files;
          Object.defineProperty(input.files[0],"size",{value:mebibytes*1024*1024});
          input.dispatchEvent(new Event("change"));
        },mebibytes);
        // The browser version says that it holds less.
        await page.evaluate(()=>document.documentElement.dataset.packageMebibytes="768");
        await choose(769);
        assert.match(await page.innerText("#pm-message"),/at most 768 MiB/);
        await page.evaluate(()=>delete document.documentElement.dataset.packageMebibytes);
        await choose(2049);
        assert.match(await page.innerText("#pm-message"),/2048 MiB/);
        assert.ok(await page.isHidden("#pm-install"));
        assert.ok(!await page.isChecked("#pm-trust"));
      }
      const review = page.waitForResponse(r=>r.url().includes("/package-review?"));
      if (large) await file.setInputFiles(archive);
      else await file.setInputFiles({name:"Harbour Test.xml",mimeType:"text/xml",buffer:Buffer.from(
        '<MudletPackage><ScriptPackage><Script isActive="yes"><name>Ping</name><script>'+
        'tempExactMatchTrigger("Check package",function() send("package-working",false) end)'+
        '</script></Script></ScriptPackage></MudletPackage>')});
      const response = await review;
      if (large) await page.waitForFunction(()=>typeof window.reviewBody==="string");
      const body=large?await page.evaluate(()=>window.reviewBody):await response.text();
      assert.ok(response.ok(),body);
      await page.waitForSelector("#pm-trust");
      assert.ok(await page.isDisabled("#pm-install"));
      assert.ok(await page.isVisible("#pm-review #pm-install"));
      assert.ok(await page.isHidden("#pm-preview"));
      await readable("review");
      await probe("Under review",0);
      const url = new URL(response.url());
      const generation = Number(url.searchParams.get("generation"));
      const {revision,candidate} = JSON.parse(body);
      if (large) assert.equal(candidate.files,5394);
      const headers = {authorization:(await response.request().allHeaders()).authorization};
      const stale = await page.request.post(url.origin+"/packages",{headers,
        data:{action:"install",generation,revision:revision+"!",sha256:candidate.sha256}});
      assert.equal(stale.status(),409);
      await page.check("#pm-trust");
      assert.ok(await page.isEnabled("#pm-install"));
      const installBox = await page.locator("#pm-install").boundingBox();
      const cancelBox = await page.locator("#pm-cancel").boundingBox();
      assert.equal(installBox.y,cancelBox.y);
      assert.ok(Math.abs(cancelBox.x-installBox.x-installBox.width)<=10);
      await apply("#pm-install");
      await page.waitForSelector("#pm-results button");
      assert.equal(await page.innerText("#pm-name"),"Harbour Test");
      await probe("After install",1);
      // Reopen before the queued close event is delivered. It must not drop
      // the new list request.
      await panel.evaluate(async dialog=>{
        const closed=new Promise(done=>dialog.addEventListener("close",done,{once:true}));
        dialog.close();
        document.getElementById("package-manager-open").click();
        await closed;
      });
      await page.click("#pm-results button");
      await page.click("#pm-remove");
      assert.ok(await page.isHidden("#pm-install"));
      await page.click("#pm-cancel");
      assert.ok(await page.isEnabled("#pm-remove"));
      await page.click("#pm-remove");
      await apply("#pm-confirm");
      await page.waitForSelector("#pm-results button");
      // A disabled package stays in the list, says so and does not run.
      assert.equal(await page.locator("#pm-results button").count(),1);
      assert.equal(await page.innerText("#pm-results button"),"Harbour Test\nDisabled");
      assert.match(await page.innerText("#pm-info"),/This package is disabled/);
      assert.ok(await page.isDisabled("#pm-remove"));
      await probe("After disabling",1);
      await readable("disabled");
      if (!large) {
        const named = name=>file.setInputFiles({name:name+".xml",mimeType:"text/xml",buffer:Buffer.from(
          '<MudletPackage><ScriptPackage><Script isActive="yes"><name>Other</name><script>x=1</script></Script></ScriptPackage></MudletPackage>')});
        // The same name in other case would replace the disabled package.
        await named("harbour TEST");
        await page.waitForSelector("#pm-trust");
        assert.match(await page.innerText("#pm-warning"),/^Replace the disabled copy of Harbour Test with harbour TEST\?/);
        assert.deepEqual(await page.locator("#pm-warning bdi").allTextContents(),["Harbour Test","harbour TEST"]);
        await readable("replace");
        await page.click("#pm-cancel");
        await named("Harbour\u202etseT");
        await page.waitForSelector("#pm-message.error");
        assert.ok((await page.innerText("#pm-message")).includes("Harbour[U+202E]tseT"));
        assert.ok(await page.isHidden("#pm-trust"));
        await page.click("#pm-results button");
      }
      // Enabling it asks for the same review and trust as installing.
      assert.equal(await page.innerText("#pm-preview"),"Enable");
      await page.click("#pm-preview");
      await page.waitForSelector("#pm-trust");
      assert.match(await page.innerText("#pm-warning"),/^Enable Harbour Test\?/);
      assert.ok(await page.isDisabled("#pm-install"));
      await page.check("#pm-trust");
      await apply("#pm-install");
      await probe("Restored",2);
      const active = await page.evaluate(()=>current.profileGeneration);
      const pending = page.waitForResponse(r=>r.url().includes("/package-review?"));
      await file.setInputFiles({name:"BeforeLogin.xml",mimeType:"text/xml",buffer:Buffer.from(
        '<MudletPackage><ScriptPackage><Script isActive="yes"><name>Unused</name><script>ready=true</script></Script></ScriptPackage></MudletPackage>')});
      await page.waitForSelector("#pm-trust");
      const candidateBeforeLogin=await (await pending).json();
      socket.write(Buffer.from([255,251,1]));
      await page.waitForSelector("#line[type=password]");
      assert.ok(await panel.isHidden());
      assert.ok(await open.isDisabled());
      const blocked = await page.request.post(url.origin+"/packages",{headers,data:{action:"list",generation:active}});
      assert.equal(blocked.status(),409);
      socket.write(Buffer.from([255,252,1]));
      await page.waitForSelector("#line[type=text]");
      const expired=await page.request.post(url.origin+"/packages",{headers,data:{
        action:"install",generation:active,revision:candidateBeforeLogin.revision,sha256:candidateBeforeLogin.candidate.sha256}});
      assert.equal(expired.status(),409);
    } else {
      await page.click("#tools-menu summary");
      await open.click();
      await page.waitForSelector("#pm-results button");
      assert.equal(await page.innerText("#pm-name"),"Harbour Test");
      await page.click("#pm-close");
      await probe("After restart",1);
    }
    assert.deepEqual(errors,[]);
    const exited = once(child,"exit");
    await quit(diagnostic);
    await exited;
    await page.close();
    child = null;
  }
  console.log("Package catalogue, review, trust, same-session install/disable/enable, hidden input and restart passed");
} finally {
  socket?.destroy();
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
