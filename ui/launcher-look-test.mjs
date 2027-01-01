import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  const page = await browser.newPage({viewport:{width:880,height:710}});
  page.setDefaultTimeout(8000);
  const problems = [];
  page.on("console", message => { if (message.type() === "error") problems.push(message.text()); });
  page.on("pageerror", error => problems.push(String(error)));
  await page.addInitScript(() => {
    const game = name => ({name,host:"game.example",port:4000,transport:"tls",user:"",subsystem:"",reconnect:false,
      map:"",room:null,packages:"",assets:"",automation:""});
    window.saved = ["Alpha","Beta","Gamma"].map(game);
    window.icons = {}; window.colours = {Beta:"red"}; window.backgrounds = {}; window.calls = [];
    window.__TAURI_INTERNALS__ = {invoke: async (name,args) => {
      if (name === "profiles") return window.saved;
      if (name === "update_profile") {
        window.colours[args.new.name] = window.colours[args.old.name];
        delete window.colours[args.old.name];
        return window.saved = [...window.saved.filter(p => p.name !== args.old.name), args.new];
      }
      if (name === "sessions") return {};
      if (name === "saved_login") return {supported:false,name:null};
      if (name === "profile_icon") return new Uint8Array(window.icons[args.name] ?? []).buffer;
      if (name === "profile_background") return window.backgrounds[args.name] ?? false;
      if (name === "profile_colour") {
        const colour = window.colours[args.name] ?? null;
        if (window.late === args.name) await new Promise(resolve => { window.answer = resolve; });
        return colour;
      }
      if (name.startsWith("set_profile_")) {
        window.calls.push([name,args.name,args.colour]);
        if (window.refuse) throw "Disk full.";
        if (args.colour === "purple") await new Promise(resolve => setTimeout(resolve,300));
        if (name === "set_profile_icon") window.icons[args.name] = args.image;
        else if (name === "set_profile_background") window.backgrounds[args.name] = args.background;
        else window.colours[args.name] = args.colour;
        return null;
      }
      if (name === "encodings") return [];
      return null;
    }};
  });
  await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
  const tile = name => page.locator("#list button",{hasText:name});
  const has = (name,key,value) => page.waitForFunction(([name,key,value]) =>
    [...document.querySelectorAll("#list button")].find(b=>b.textContent===name)?.dataset[key] === value, [name,key,value]);
  // What was saved before is there from the start.
  await has("Beta","colour","red");
  await has("Alpha","colour","");
  // A screen reader hears the name without the letter on the tile.
  await page.getByRole("button",{name:"Alpha",exact:true}).waitFor();
  const plain = await tile("Alpha").evaluate(b=>getComputedStyle(b).backgroundColor);
  await page.keyboard.press("Control+2");
  assert.equal(await page.locator("[name=tile-colour]:checked").inputValue(),"");

  await page.check("[name=tile-colour][value=blue]");
  await has("Alpha","colour","blue");
  assert.notEqual(await tile("Alpha").evaluate(b=>getComputedStyle(b).backgroundColor),plain);
  // It belongs to the shown game only, and does not wait for Save.
  await tile("Beta").click();
  await page.keyboard.press("Control+2");
  assert.equal(await page.locator("[name=tile-colour]:checked").inputValue(),"red");
  await tile("Alpha").click();
  await page.keyboard.press("Control+2");
  assert.equal(await page.locator("[name=tile-colour]:checked").inputValue(),"blue");
  // Arrow keys choose faster than a save takes. The last one counts.
  await page.focus("[name=tile-colour][value=blue]");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await has("Alpha","colour","grey");
  assert.deepEqual(await page.evaluate(()=>window.calls.slice(-2).map(call=>call[2])),["purple","grey"]);

  // A large picture is made smaller.
  const picture = (width,height,type="image/png") => page.evaluate(async ([width,height,type]) => {
    const canvas = new OffscreenCanvas(width,height), context = canvas.getContext("2d");
    context.fillStyle = "#1c9fb0"; context.fillRect(0,0,width,height);
    return [...new Uint8Array(await (await canvas.convertToBlob({type})).arrayBuffer())];
  },[width,height,type]);
  const choose = async (...size) => page.setInputFiles("#picture-file",
    {name:"picture",mimeType:size[2] ?? "image/png",buffer:Buffer.from(await picture(...size))});
  const stored = () => page.evaluate(() => {
    const bytes = new DataView(new Uint8Array(window.icons.Alpha).buffer);
    return [bytes.getUint32(0),bytes.getUint32(16),bytes.getUint32(20)];
  });
  await choose(1000,500,"image/jpeg");
  await has("Alpha","picture","icon");
  assert.deepEqual(await stored(),[0x89504e47,512,256]);
  assert.ok(await page.isVisible("#look-picture"));
  // An icon stands beside the name. A background fills the tile behind it, whatever the colour.
  const shown = () => tile("Alpha").evaluate(b=>{
    const style = getComputedStyle(b,"::before");
    return [style.backgroundImage.includes("blob:"),style.content,parseFloat(style.width)];
  });
  assert.deepEqual(await shown(),[true,'""',32]);
  await page.check("[name=picture-layout][value=background]");
  await has("Alpha","picture","background");
  for (const theme of ["dark","light"]) {
    assert.deepEqual(await tile("Alpha").evaluate((b,theme)=>{
      document.documentElement.dataset.theme = theme;
      const style = getComputedStyle(b,"::before");
      return [style.backgroundImage.includes("blob:"),style.content,Math.abs(parseFloat(style.width)-b.clientWidth) < 1,
        Math.abs(parseFloat(style.height)-b.clientHeight) < 1,getComputedStyle(b).color];
    },theme),[true,'""',true,true,"rgb(255, 255, 255)"],theme);
  }
  const width = (await tile("Alpha").boundingBox()).width;
  await choose(960,240);
  await page.waitForFunction(()=>new DataView(new Uint8Array(window.icons.Alpha).buffer).getUint32(20) === 128);
  assert.deepEqual(await stored(),[0x89504e47,512,128]);
  // A wide one takes no more room than any other.
  assert.equal((await tile("Alpha").boundingBox()).width,width);
  for (const [w,h] of [[420,540],[750,550],[880,710]]) {
    await page.setViewportSize({width:w,height:h});
    if (w === 420) await page.click("#profiles-toggle");
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth <= innerWidth &&
      ["#list","#files"].every(id=>document.querySelector(id).scrollWidth <= document.querySelector(id).clientWidth)),w+" wide");
    if (w === 420) await page.click("#profiles-toggle");
  }
  await page.click("#remove-picture");
  await has("Alpha","picture","");
  assert.ok(await page.isHidden("#picture-layout"));
  assert.ok(await page.isHidden("#look-picture") && await page.isHidden("#remove-picture"));

  // A file that is no picture, and a save that fails, change nothing and say so.
  const calls = await page.evaluate(()=>window.calls.length);
  await page.setInputFiles("#picture-file",{name:"notes.png",mimeType:"image/png",buffer:Buffer.from("notes")});
  await page.waitForFunction(()=>document.querySelector("#status").textContent.includes("cannot read this picture"));
  assert.equal(await page.evaluate(()=>window.calls.length),calls);
  await page.evaluate(()=>{window.refuse=true});
  await page.click("[name=tile-colour][value=green]");
  await page.waitForFunction(()=>document.querySelector("#status").textContent === "Disk full.");
  await page.waitForFunction(()=>document.querySelector("[name=tile-colour]:checked").value === "grey");
  await page.evaluate(()=>{window.refuse=false});

  // A slow answer from before a choice does not undo it.
  await page.evaluate(()=>{window.late="Alpha"});
  await tile("Gamma").click();
  await tile("Alpha").click();
  await page.waitForFunction(()=>window.answer);
  await page.evaluate(()=>{window.first=window.answer;window.late=null});
  await page.keyboard.press("Control+2");
  await page.check("[name=tile-colour][value=teal]");
  await has("Alpha","colour","teal");
  await page.evaluate(async ()=>{window.first();await new Promise(resolve=>setTimeout(resolve,200))});
  await has("Alpha","colour","teal");

  // A renamed game shows them under its new name.
  await page.keyboard.press("Control+1");
  await page.fill("#name","Delta");
  await page.click("#save");
  await has("Delta","colour","teal");

  // A game that is not saved yet has no place for them.
  await page.click("#add");
  await page.keyboard.press("Control+2");
  assert.ok(await page.isDisabled("#choose-picture") && await page.isDisabled("[name=tile-colour][value=red]"));
  assert.match(await page.textContent("#look-note"),/^Save this game first/);
  assert.deepEqual(problems,[]);

  // A saved game that M*st lists shows the badge of the game, until the player gives it a picture.
  await page.addInitScript(badge => {
    window.saved = [["Listed","listed.example",4000],["Second","LISTED.example",23],["Own","listed.example",4000],["Other","other.example",4000]]
      .map(([name,host,port]) => ({...window.saved[0],name,host,port}));
    window.icons.Own = badge;
    const before = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async (name,args) =>
      name === "listed_games" ? [{id:"listed",name:"Listed",host:"listed.example",port:4000,tls:true,badge:true,website:"",about:"",language:"English"}] :
      name === "listed_badge" ? new Uint8Array(badge).buffer : before(name,args);
  },await picture(240,60));
  await page.reload();
  await has("Listed","picture","badge");
  await has("Second","picture","badge");
  await has("Own","picture","icon");
  await has("Other","picture","");
  for (const theme of ["dark","light"]) {
    const [blob,ratio,above] = await tile("Listed").evaluate((b,theme) => {
      document.documentElement.dataset.theme = theme;
      const style = getComputedStyle(b,"::before"), name = document.createRange();
      name.selectNodeContents(b);
      return [style.backgroundImage.includes("blob:"),parseFloat(style.width)/parseFloat(style.height),
        name.getBoundingClientRect().top - b.getBoundingClientRect().top >= parseFloat(style.height)];
    },theme);
    assert.ok(blob && Math.abs(ratio-4) < .05 && above,[theme,blob,ratio,above].join(" "));
  }
  await page.getByRole("button",{name:"Listed",exact:true}).click();
  await page.keyboard.press("Control+2");
  await page.setInputFiles("#picture-file",{name:"picture",mimeType:"image/png",buffer:Buffer.from(await picture(64,64))});
  await has("Listed","picture","icon");
  await page.click("#remove-picture");
  await has("Listed","picture","badge");
  assert.deepEqual(problems,[]);
  console.log("launcher look: ok");
} finally { await browser.close(); }
