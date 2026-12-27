// Backups: dated copies of the rules and the package list, listed and restored
// from the page. SHOTS=folder keeps a screenshot.
import { chromium } from "playwright-core";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as pause } from "node:timers/promises";
import { quit } from "./quit.mjs";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-backups-"));
const profile = path.join(home,"profile"), rules = path.join(profile,"mist-automation.json");
fs.writeFileSync(path.join(home,"make.lua"),
  `permSubstringTrigger("Watch","",{"Check rules"},[[send("ran-trigger", false)]])`);
const xml = `<MudletPackage version="1.001"><ScriptPackage><Script isActive="yes" isFolder="no"><name>boot</name>
<script>local x = 1</script></Script></ScriptPackage></MudletPackage>`;
const game = net.createServer();
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
let child, socket, diagnostic = "", received = "";
const errors = [];
async function until(check,message) {
  for (let i=0;i<200;i++) {
    if (await check()) return;
    await pause(50);
  }
  throw Error(message);
}
async function start(...extra) {
  const peer = once(game,"connection");
  const env = {...process.env,HOME:home,MIST_SSH_CONFIG_DIR:path.join(home,"config")};
  for (const k of Object.keys(env)) if (k.startsWith("MUD_MCP_")) delete env[k];
  diagnostic = received = "";
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",profile,
    "--automation",rules,...extra],{env,stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostic+=chunk);
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostic),"No console");
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.on("data",chunk=>received+=chunk.toString("latin1"));
  const page = await browser.newPage({viewport:{width:1100,height:760},colorScheme:"dark"});
  page.setDefaultTimeout(7000);
  page.on("pageerror",error=>errors.push(error));
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.locator("#line:enabled").waitFor();
  return page;
}
async function stop(page) {
  const exited = once(child,"exit");
  await page.close();
  await quit(diagnostic);
  await exited;
  socket.destroy();
}
const watching = () => JSON.parse(fs.readFileSync(rules,"utf8")).triggers.find(item=>item.name==="Watch").enabled;
const pins = () => JSON.parse(fs.readFileSync(path.join(profile,".mist-packages/manifest.json"),"utf8")).entries;
const copies = prefix => {
  const folder = path.join(profile,".mist-backups");
  return fs.existsSync(folder) ? fs.readdirSync(folder).filter(name=>name.startsWith(prefix)) : [];
};
const open = async page => { await page.click("#tools-menu summary"); await page.click("#backups-open"); };
const status = page => page.locator("#backups-status");
const options = page => page.locator("#backups-list option");
const answer = (page,yes) => {
  const asked = page.waitForEvent("dialog").then(async box => {
    const text = box.message();
    await (yes ? box.accept() : box.dismiss());
    return text;
  });
  return Promise.all([asked,page.click("#backups-restore")]).then(([text])=>text);
};
try {
  game.listen(0,"127.0.0.1");
  await once(game,"listening");
  let page = await start("--script",path.join(home,"make.lua"));
  await stop(page);
  assert.equal(watching(),true);

  page = await start();
  await open(page);
  await status(page).filter({hasText:"No backups yet"}).waitFor();
  assert.ok(await page.isDisabled("#backups-restore"));
  await page.keyboard.press("Escape");
  assert.ok(await page.isHidden("#backups"));
  await page.waitForFunction(()=>document.activeElement.id==="line");

  // The first change of the day in the editor keeps the earlier rules.
  await page.click("#tools-menu summary");
  await page.click("#automation-triggers");
  await page.locator("#ae-tree").getByText("Watch").click();
  await page.locator("#automation-editor").getByLabel("Enabled",{exact:true}).uncheck();
  await page.locator("#ae-source").press("Control+s");
  await until(()=>!watching(),"The change was not saved");
  await page.click("#ae-close");
  await page.waitForSelector("#automation-editor",{state:"detached"});
  assert.equal(copies("rules-").length,1);

  // Nothing happens until the player agrees.
  await open(page);
  await until(async ()=>await options(page).count()===1,"The copy is not listed");
  await page.locator("#backups-list").selectOption({index:0});
  let requests = 0;
  page.on("request",request=>{ if (/"restore/.test(request.postData() ?? "")) requests++; });
  assert.match(await answer(page,false),/Scripts in it can run at once\. Your present ones are backed up first/);
  await pause(300);
  assert.equal(requests,0);
  assert.equal(watching(),false);

  // While it works, the window stays and nothing else can be chosen.
  let release;
  const held = new Promise(resolve=>release=resolve);
  await page.route("**/automation",async route=>{ await held; await route.continue(); });
  await answer(page,true);
  assert.equal(await status(page).innerText(),"Restoring…");
  for (const id of ["restore","kind","list","close"]) assert.ok(await page.isDisabled(`#backups-${id}`),id);
  await page.keyboard.press("Escape");
  assert.ok(await page.isVisible("#backups"),"Escape closed a running restore");
  release();
  await status(page).filter({hasText:"Restored the backup from"}).waitFor();
  await page.unroute("**/automation");
  assert.equal(watching(),true);
  socket.write("Check rules\r\n");
  await until(()=>received.includes("ran-trigger"),"The restored trigger does not run");

  // The state before is the newest copy, so the restore can be undone.
  assert.equal(await options(page).count(),2);
  await page.locator("#backups-list").selectOption({index:0});
  if (process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/backups.png`});
  await answer(page,true);
  await until(()=>!watching(),"The restore was not undone");
  await status(page).filter({hasText:"Restored the backup from"}).waitFor();

  // A name that is not in the list is refused, whatever it is.
  for (const name of ["../mist-automation.json","rules-mist-automation-2020-01-01-000000000.json"]) {
    const reply = await page.evaluate(async name=>{
      const reply = await fetch("/automation",{method:"POST",headers:{...auth,"Content-Type":"application/json"},
        body:JSON.stringify({generation:current.profileGeneration,backup:{restore:name}})});
      return [reply.status,await reply.text()];
    },name);
    assert.equal(reply[0],409,JSON.stringify(reply));
  }

  // A late answer to an earlier question does not fill the list again.
  let late;
  const slow = new Promise(resolve=>late=resolve);
  await page.locator("#backups-kind").selectOption("packages");
  await status(page).filter({hasText:"No backups yet"}).waitFor();
  await page.route("**/automation",async route=>{ await slow; await route.continue(); });
  let answers = 0;
  page.on("response",reply=>{ if (reply.url().endsWith("/automation")) answers++; });
  await page.locator("#backups-kind").selectOption("rules");
  await page.locator("#backups-kind").selectOption("packages");
  await status(page).filter({hasText:"No backups yet"}).waitFor();
  await page.locator("#backups-kind").selectOption("rules");
  late();
  await until(()=>answers===2,"The rules were not listed twice");
  await pause(200);
  assert.equal(await options(page).count(),copies("rules-").length,"A late answer was listed too");
  await page.unroute("**/automation");
  await page.click("#backups-close");

  // The package list: disable a package, then go back.
  await page.click("#tools-menu summary");
  await page.click("#package-manager-open");
  // The page ignores a chosen file while it is still loading the list.
  await page.locator("#package-manager[open] #pm-content:not([inert])").waitFor();
  await page.locator("#pm-file").setInputFiles({name:"Helper.xml",mimeType:"text/xml",buffer:Buffer.from(xml)});
  await page.check("#pm-trust");
  let loaded = page.waitForEvent("load");
  await page.click("#pm-install");
  await loaded;
  await page.locator("#pm-results button",{hasText:"Helper"}).click();
  await page.click("#pm-remove");
  loaded = page.waitForEvent("load");
  await page.click("#pm-confirm");
  await loaded;
  await page.locator("#pm-results button",{hasText:"Disabled"}).waitFor();
  await page.click("#pm-close");
  assert.equal(pins()[0].enabled,false);
  await open(page);
  await page.locator("#backups-kind").selectOption("packages");
  await until(async ()=>await options(page).count()>0,"No copy of the package list");
  await page.locator("#backups-list").selectOption({index:0});
  loaded = page.waitForEvent("load");
  assert.match(await answer(page,true),/The profile reloads/);
  await loaded;
  await page.locator("#line:enabled").waitFor();
  assert.equal(pins()[0].enabled,true);
  if (await page.isVisible("#pm-close")) await page.click("#pm-close");

  // A password prompt closes the window and the button.
  await open(page);
  await until(async ()=>await options(page).count()>0,"The rules are not listed");
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#backups",{state:"hidden"});
  assert.ok(await page.isDisabled("#backups-open"));
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#backups-open:enabled",{state:"attached"});

  // Nothing Mist did not make is touched, and the copies are private.
  // A Windows drive has no modes to check.
  const probe = path.join(home,"mode");
  fs.writeFileSync(probe,"",{mode:0o600});
  if ((fs.statSync(probe).mode & 0o777) === 0o600) {
    for (const name of copies("")) {
      assert.equal(fs.statSync(path.join(profile,".mist-backups",name)).mode & 0o777,0o600);
    }
  }
  await stop(page);
  assert.deepEqual(errors,[]);
  console.log("Backups: checks passed");
} finally {
  await browser.close();
  socket?.destroy();
  if (child?.exitCode === null) child.kill("SIGKILL");
  game.close();
  fs.rmSync(home,{recursive:true,force:true});
}
