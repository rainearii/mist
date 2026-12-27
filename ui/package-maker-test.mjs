// "Make a package": choose, review, save, replace and download, then install
// the result in a fresh profile. SHOTS=folder keeps a screenshot.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-maker-"));
const rules = path.join(home,"rules.lua");
fs.writeFileSync(rules,`if exists("Combat","trigger")==0 then
permGroup("Combat","trigger")
permRegexTrigger("Dragon warning","Combat",{"^A dragon (.+)$"},[[send("flee "..matches[2],false)]])
permRegexTrigger("Low health","Combat",{"^You feel weak"},[[send("drink potion",false)]])
permRegexTrigger("Auto sign in","",{"^Name:"},[[send("password hunter2",false)]])
permAlias("Travel","","^walk (.+)$",[[send("go "..matches[2],false)]])
permScript("Health buttons","",[[greeting="hi"]])
enableScript("Health buttons")
end
`);
const game = net.createServer();
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
let child, socket, diagnostic = "", received = "";
const errors = [];
async function until(check,message) {
  for (let i=0;i<200;i++) {
    if (check()) return;
    await pause(50);
  }
  throw Error(message);
}
async function start(profile,...args) {
  const peer = once(game,"connection");
  const env = {...process.env,HOME:home,MIST_SSH_CONFIG_DIR:path.join(home,"config")};
  for (const k of Object.keys(env)) if (k.startsWith("MUD_MCP_")) delete env[k];
  diagnostic = received = "";
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",path.join(home,profile),...args],
    {env,stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data",chunk=>diagnostic+=chunk);
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(diagnostic),"No console");
  [socket] = await peer;
  socket.on("error",()=>{});
  socket.on("data",chunk=>received+=chunk.toString("latin1"));
  const page = await browser.newPage({viewport:{width:1100,height:760}});
  page.setDefaultTimeout(7000);
  page.on("pageerror",error=>errors.push(error));
  await page.goto(diagnostic.match(/Console: (\S+)/)[1]);
  await page.locator("#line:enabled").waitFor();
  await page.press("#line","Alt+o");
  await page.locator("#package-manager[open] #pm-content:not([inert])").waitFor();
  return page;
}
async function stop(page) {
  const exited = once(child,"exit");
  await page.close();
  await quit(diagnostic);
  await exited;
  socket.destroy();
}
try {
  game.listen(0,"127.0.0.1");
  await once(game,"listening");
  let page = await start("first","--script",rules);
  await page.click("#pm-make");
  const tree = page.locator("#mk-rules");
  const box = name => tree.getByRole("checkbox",{name,exact:true});
  await box("Health buttons").waitFor();
  assert.equal(await page.innerText("#mk-message"),"");
  await box("Dragon warning").check();
  assert.ok(await box("Combat").isChecked(),"The group was not taken along");
  assert.ok(!await box("Low health").isChecked());
  await box("Combat").uncheck();
  assert.ok(!await box("Dragon warning").isChecked(),"A rule stayed without its group");
  assert.ok(await page.isDisabled("#mk-review"));
  await box("Combat").check();
  assert.ok(await box("Low health").isChecked());
  await box("Travel").check();
  await box("Auto sign in").check();
  await page.fill("#mk-name","Harbour helper");
  await page.fill("#mk-package-title","Harbour helper");
  await page.fill("#mk-version","1.0");
  await page.fill("#mk-description","Warns about dragons.\nSecond line.");
  await page.setInputFiles("#mk-files",[{name:"alarm.wav",mimeType:"audio/wav",buffer:Buffer.from("RIFF")},
    {name:"known_hosts",mimeType:"text/plain",buffer:Buffer.from("x")}]);
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"maker.png")});

  // The review shows the code and points at the password.
  await page.click("#mk-review");
  const contents = page.locator("#mk-contents");
  assert.equal(await page.innerText("#mk-flagged"),"One item mentions a password, login or similar word. It is open below.");
  assert.ok((await contents.innerText()).includes("password hunter2"));
  assert.match(await contents.innerText(),/File: alarm\.wav/);
  if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"maker-review.png")});
  assert.ok(await page.isDisabled("#mk-save"));
  await page.check("#mk-agree");
  await page.click("#mk-save");
  const error = page.locator("#mk-message.error");
  await error.waitFor();
  assert.match(await error.innerText(),/known_hosts/);
  await page.click("#mk-back");
  await page.getByRole("button",{name:"Remove known_hosts"}).click();
  await box("Auto sign in").uncheck();

  const save = async () => {
    await page.click("#mk-review");
    await page.check("#mk-agree");
    await page.click("#mk-save");
  };
  await save();
  await page.locator("#mk-download").waitFor();
  const file = path.join(home,"first","exported-packages","Harbour helper.mpackage");
  assert.ok((await page.innerText("#mk-message")).includes(file));
  const saved = fs.readFileSync(file);
  const download = page.waitForEvent("download");
  await page.click("#mk-download");
  const got = await download;
  assert.equal(got.suggestedFilename(),"Harbour helper.mpackage");
  assert.deepEqual(fs.readFileSync(await got.path()),saved);

  // A second save asks first.
  await page.click("#mk-back");
  await box("Travel").uncheck();
  await save();
  await page.locator("#mk-replace").waitFor();
  assert.deepEqual(fs.readFileSync(file),saved,"Replaced without asking");
  await page.click("#mk-replace");
  await page.locator("#mk-download").waitFor();
  assert.notDeepEqual(fs.readFileSync(file),saved);
  await page.click("#mk-close");
  await stop(page);

  page = await start("second");
  await page.setInputFiles("#pm-file",file);
  await page.check("#pm-trust");
  const loaded = page.waitForEvent("load");
  await page.click("#pm-install");
  await loaded;
  await page.locator("#package-manager[open] #pm-content:not([inert])").waitFor();
  assert.ok((await page.innerText("#pm-info")).includes("Second line."));
  socket.write("A dragon north\r\n");
  await until(()=>received.includes("flee north\r\n"),"The packaged trigger does not work");
  assert.deepEqual(errors,[]);
  await stop(page);
  console.log("ok package maker");
} finally {
  child?.kill();
  await browser.close();
  game.close();
  fs.rmSync(home,{recursive:true,force:true});
}
