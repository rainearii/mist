// The Discord status and the note about it, in a real page against a loopback
// game and a stand-in for the Discord program. SHOTS=folder keeps screenshots.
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
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-discord-"));
const choice = path.join(home,"discord-status");
const profile = path.join(home,"profile");
const game = net.createServer(), discord = net.createServer();
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const errors = [], shown = [];
let clients = [], heard = "";

async function until(check,message) {
  for (let i=0;i<200;i++) {
    if (await check()) return;
    await pause(50);
  }
  throw Error(message);
}
function frame(op,value) {
  const body = Buffer.from(JSON.stringify(value)), head = Buffer.alloc(8);
  head.writeUInt32LE(op);
  head.writeUInt32LE(body.length,4);
  return Buffer.concat([head,body]);
}
discord.on("connection",socket=>{
  let data = Buffer.alloc(0), app;
  socket.on("error",()=>{});
  socket.on("data",chunk=>{
    data = Buffer.concat([data,chunk]);
    while (data.length>=8 && data.length>=8+data.readUInt32LE(4)) {
      const end = 8+data.readUInt32LE(4), message = JSON.parse(data.subarray(8,end));
      if (data.readUInt32LE()===0) {
        app = message.client_id;
        socket.write(frame(1,{evt:"READY"}));
      } else shown.push({app,...message.args.activity,empty:message.args.activity===null});
      data = data.subarray(end);
    }
  });
});
async function open(name) {
  const peer = once(game,"connection");
  const env = {...process.env,HOME:home,XDG_RUNTIME_DIR:home,MIST_DISCORD_FILE:choice,MIST_SSH_CONFIG_DIR:path.join(home,"config")};
  for (const k of Object.keys(env)) if (k.startsWith("MUD_MCP_")) delete env[k];
  const client = {diagnostic:""};
  client.child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",path.join(profile,name)],
    {env,stdio:["ignore","ignore","pipe"]});
  client.child.stderr.on("data",chunk=>client.diagnostic+=chunk);
  clients.push(client);
  await until(()=>/Console: .*#[0-9a-f]{64}/.test(client.diagnostic),"No console");
  [client.socket] = await peer;
  client.socket.on("error",()=>{});
  client.socket.on("data",chunk=>heard+=chunk.toString("latin1"));
  client.socket.write(Buffer.from([255,251,201]));
  client.page = await browser.newPage({viewport:{width:1100,height:760}});
  client.page.setDefaultTimeout(7000);
  client.page.on("pageerror",error=>errors.push(error));
  await client.page.goto(client.diagnostic.match(/Console: (\S+)/)[1]);
  await client.page.locator("#line:enabled").waitFor();
  client.note = client.page.locator("#discord-note:popover-open");
  return client;
}
async function close(client) {
  clients = clients.filter(c=>c!==client);
  const exited = once(client.child,"exit");
  await client.page.close();
  await quit(client.diagnostic);
  await exited;
  client.socket.destroy();
}
// The note comes with the next thing that happens in a game.
async function noted(client) {
  await until(async()=>{ client.socket.write("tick\r\n"); return await client.note.count()===1; },"No note");
}
const send = (client,name,value) => client.socket.write(Buffer.concat([
  Buffer.from([255,250,201]),Buffer.from(`${name} ${JSON.stringify(value)}`),Buffer.from([255,240])]));
async function preference(client,value) {
  const {page} = client;
  await page.keyboard.press("Escape");
  await page.evaluate(()=>document.getElementById("display-open").click());
  await page.click("#pref-privacy");
  const select = page.locator("#display-form [name=discordStatus]");
  const before = await select.inputValue();
  if (value) {
    await select.selectOption(value);
    if (process.env.SHOTS) await page.screenshot({path:path.join(process.env.SHOTS,"discord-preferences.png")});
    await page.click("#display-save");
  }
  return before;
}

try {
  fs.chmodSync(home,0o700);
  game.listen(0,"127.0.0.1");
  discord.listen(path.join(home,"discord-ipc-0"));
  await Promise.all([once(game,"listening"),once(discord,"listening")]);
  const began = Date.now()/1000;
  const one = await open("one");
  await until(()=>heard.includes("External.Discord.Get"),"The game was not told");
  assert.match(heard,/Core\.Supports\.Add \["External\.Discord 1"\]/);
  send(one,"External.Discord.Info",{applicationid:"4242",inviteurl:"https://discord.gg/quay"});
  send(one,"External.Discord.Status",{game:"Quay",state:"On the pier",partysize:2,partymax:4});
  await one.page.locator("#line").fill("half a command");
  await noted(one);
  const first = shown[0];
  assert.equal(first.app,"1588926037675483228");
  assert.equal(first.assets.large_image,"mist-discord-icon");
  assert.ok(Math.abs(first.timestamps.start-began)<60);
  await until(()=>shown.at(-1).state==="On the pier","The game's status did not show");
  assert.equal(shown.at(-1).app,"4242");
  assert.deepEqual(shown.at(-1).party.size,[2,4]);
  assert.equal(await one.page.evaluate(()=>document.activeElement.id),"line");
  assert.match(await one.note.innerText(),/^Discord now shows that you are using M\*st\n/);
  if (process.env.SHOTS) await one.page.screenshot({path:path.join(process.env.SHOTS,"discord-note.png")});
  assert.ok(!fs.existsSync(choice));

  // A second game shows the note too, until one of them is answered.
  const two = await open("two");
  send(two,"External.Discord.Info",{applicationid:"4343"});
  await noted(two);
  await one.note.locator("[data-keep=true]").click();
  await one.note.waitFor({state:"detached"});
  await until(()=>fs.existsSync(choice),"The answer was not saved");
  assert.equal(fs.readFileSync(choice,"utf8"),"game\n");
  await until(async()=>{ two.socket.write("tick\r\n"); return await two.note.count()===0; },"The other game still asks");
  assert.equal(await one.page.locator("#line").inputValue(),"half a command");

  // Turning it off in one game clears it in the other as well.
  const before = shown.length;
  assert.equal(await preference(two,"off"),"game");
  await until(()=>shown.slice(before).filter(s=>s.empty).length===2,"Discord was not cleared for both games");
  assert.equal(fs.readFileSync(choice,"utf8"),"off\n");
  await until(()=>heard.includes(`Core.Supports.Remove ["External.Discord"]`),"The game was not told that it ended");
  await close(one);
  await close(two);

  // The note's other button, in a game opened later.
  fs.rmSync(choice);
  const three = await open("three");
  send(three,"External.Discord.Info",{applicationid:"4444"});
  await noted(three);
  await three.note.locator("[data-keep=false]").click();
  await until(()=>shown.at(-1).empty,"Turning it off did not clear Discord");
  assert.equal(fs.readFileSync(choice,"utf8"),"off\n");
  assert.equal(await preference(three),"off");
  await close(three);

  const quiet = shown.length, four = await open("four");
  send(four,"External.Discord.Info",{applicationid:"4545"});
  await pause(1500);
  assert.equal(shown.length,quiet);
  assert.equal(await four.note.count(),0);
  await close(four);
  assert.deepEqual(errors,[]);
  console.log("PASS: the Discord status, its note, and one choice for all games");
} finally {
  for (const client of clients) client.child.kill("SIGKILL");
  await browser.close();
  game.close();
  discord.close();
  fs.rmSync(home,{recursive:true,force:true});
}
