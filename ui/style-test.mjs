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
let child;
try {
  const script = path.join(home, "actions.lua");
  // Stock MenuStyleMode sheets from GeyserLabel.lua and the adjustable grip.
  const stock = [
    ["QLabel::hover{ background-color: rgba(0,150,255,100%); color: white;} QLabel::!hover{color: black; background-color: rgba(240,240,240,100%);} ", "rgb(240, 240, 240)", "rgb(0, 150, 255)"],
    ["QLabel::hover{ background-color: #282828;  color: #808080;} QLabel::!hover{color: #707070; background-color:#181818;}", "rgb(24, 24, 24)", "rgb(40, 40, 40)"],
    ["QLabel::hover{ background-color: rgba(160,160,160,50%); }", null, "rgba(160, 160, 160, 0.5)"],
  ];
  fs.writeFileSync(script,`
    ${stock.map(([sheet],i)=>`
      createLabel("stock${i}",210,${i*55+20},150,45,1)
      setLabelClickCallback("stock${i}",function() end)
      setLabelStyleSheet("stock${i}",[[${sheet}]])
    `).join("\n")}
    createLabel("textOK",210,200,150,45,1)
    createLabel("textBad",210,255,150,45,1)
    echo("textBad","unchanged")
    setLabelStyleSheet("textOK",[[qproperty-text: "<b>plain</b>";]])
    setLabelStyleSheet("textBad",[[qproperty-text: url(/forbidden);]])
    local badge=Geyser.Label:new{name="badge",x=10,y=12,width=130,height=32}
    local plain=Geyser.Label:new{name="plain",x=10,y=50,width=130,height=32}
    local custom=Geyser.Label:new{name="custom",x=10,y=88,width=130,height=32}
    -- A new label holds its grey in its own sheet, which beats the application's.
    badge:setStyleSheet("")
    plain:setStyleSheet("")
    createLabel("fresh",400,20,130,32,1)
    Geyser.Label:new{name="freshGeyser",x=400,y=60,width=130,height=32}
    custom:setStyleSheet("color:#aabbcc; background:#010203")
    local gradient=Geyser.Label:new{name="gradient",x=10,y=130,width=160,height=40}
    gradient:setStyleSheet([[
      background: qlineargradient(x1:0, y1:0.25, x2:0, y2:.75,
        stop:1 #0000ff, stop:0 rgba(255,0,0,128));
      border: 2px solid red; border-left:none; border-bottom-right-radius: 8px;
    ]])
    local unsafe=Geyser.Label:new{name="unsafe",x=10,y=178,width=160,height=40}
    unsafe:setStyleSheet([[
      background:qlineargradient(stop:0 red,stop:1 url(/forbidden));
      background:qradialgradient(radius:0,stop:0 red,stop:1 blue);
      background:qconicalgradient(stop:0 red,stop:1 blue),url(/forbidden);
    ]])
    local target=Geyser.Label:new{name="target",x=10,y=228,width=160,height=40}
    target:setClickCallback(function() send("picked",false) end)
    tempExactMatchTrigger("redraw",function() target:echo("Changed") end)
    local release=Geyser.Label:new{name="release",x=10,y=280,width=160,height=40}
    setLabelReleaseCallback("release",function() send("released",false) end)
    target:setStyleSheet([[
      QLabel:pressed { border-top:4px solid white; }
      QLabel:hover { background:#ffee00; }
      QLabel:focus { border-radius:9px; }
      QLabel:!hover { background:#cc7700; }
      QLabel:hover:pressed { background:rgba(255,0,0,255); }
      QLabel:hover:bogus { background:black; }
      QToolButton, QLabel#other { background:pink; }
      QLabel:hover { position:fixed; background:url(/forbidden); }
    ]])
    assert(tempButtonToolbar("Travel",1,1))
    assert(tempButton("Travel","Look",0))
    registerAnonymousEventHandler("sysAppStyleSheetChange",function(_,tag,name)
      assert(name==getProfileName())
      send("styled-"..tag,false)
    end)
    tempExactMatchTrigger("style",function()
      assert(setAppStyleSheet([[
        /* Fall back to the shared foreground. */
        QWidget { color: #123456; position:fixed; background-image:url(/forbidden); }
        QLabel#target:hover { border:3px solid green; }
        QLabel#badge { color:#001122; border: 2px solid red; }
        QLabel, QToolButton { color: #234567; background: rgba(6,8,10,255); }
        QLabel#badge {background:qradialgradient(cx:.25,cy:.5,radius:.75,stop:0 red,stop:1 blue);}
        QLabel#plain, QLabel#custom {background:qconicalgradient(cx:.5,cy:.5,angle:45,stop:0 red,stop:1 blue);}
        TCommandLine {color: #345678;}
        TConsole { background-color:#456789; }
        QDialog, #sharing, #quit, #game-link { color: red; }
        body, .widget, QLabel:hover {color: green;}
        QPushButton {background: url(/forbidden); display:none;}
      ]], "active"))
    end)
    tempExactMatchTrigger("replace",function()
      assert(setAppStyleSheet("background: #607080;"))
    end)
    tempExactMatchTrigger("reset",function() assert(setAppStyleSheet("")) end)
  `);
  let socket, diagnostics="", received="";
  server.on("connection", peer => {
    socket = peer;
    peer.on("data", bytes => received += bytes.toString());
  });
  server.listen(0,"127.0.0.1");
  await once(server,"listening");
  child = spawn(binary, ["127.0.0.1",String(server.address().port),"--web","--home",home,"--script",script],
    {stdio:["ignore","ignore","pipe"]});
  child.stderr.on("data", bytes => diagnostics += bytes.toString());
  await until(() => socket && /Console: .*#[0-9a-f]{64}/.test(diagnostics));
  const page=await browser.newPage({viewport:{width:1180,height:760}});
  const errors=[], blocked=[];
  page.on("request",r=>{if(r.url().includes("/forbidden")) blocked.push(r.url())});
  page.on("pageerror", error => errors.push(error));
  page.setDefaultTimeout(5000);
  await page.goto(diagnostics.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  const look='#buttons-1 [aria-label="Travel"] button';
  await page.waitForSelector(look);
  const protectedControls=["#sharing", "#game-link", "#quit", "#reconnect", "#share", "#send", "#status"];
  const style=async(selector)=>page.locator(selector).evaluate(n=>{
    const css=getComputedStyle(n);
    return [css.color,css.backgroundColor,css.borderTopWidth,css.position,css.display];
  });
  const badge='.widget[data-name="badge"]', plain='.widget[data-name="plain"]', custom='.widget[data-name="custom"]';
  const image=name=>page.locator('.widget[data-name="'+name+'"]').evaluate(n=>getComputedStyle(n).backgroundImage);
  for (const [i,[,rest,hover]] of stock.entries()) {
    const selector = '.widget[data-name="stock'+i+'"]';
    await page.mouse.move(0,0);
    if (rest) assert.equal((await style(selector))[1],rest);
    await page.locator(selector).hover();
    assert.equal((await style(selector))[1],hover);
  }
  await page.mouse.move(0,0);
  const textOK=page.locator('[data-name="textOK"]');
  assert.equal(await textOK.textContent(),"<b>plain</b>");
  assert.equal(await textOK.locator("b").count(),0);
  assert.equal(await page.locator('[data-name="textBad"]').textContent(),"unchanged");
  for (const [key,value,bad] of [
    ["margin","1px 2px","100000px"], ["padding","2px","expression(2px)"],
    ["min-width","311px","calc(10px)"], ["max-width","400px","100000px"],
    ["min-height","87px","100000px"], ["max-height","99px","50%"],
    ["font-family","Consolas","url(http://example.org)"], ["border-width","3px","100000px"],
    ["border-style","solid","hidden"], ["border-color","red","url(/forbidden)"]
  ]) {
    const actual=await page.evaluate(([key,value,bad])=>{
      const n=document.createElement("div");
      Widgets.apply(n,key+":"+bad);
      const invalid=n.style.getPropertyValue(key);
      Widgets.apply(n,key+":"+value+"; background:url(/forbidden)");
      return [invalid,n.style.getPropertyValue(key),n.style.backgroundImage];
    },[key,value,bad]);
    assert.deepEqual(actual,["",value,""],key);
  }
  // Qt takes unitless lengths as pixels, and one side after the shorthand; icons sit in that space.
  assert.deepEqual(await page.evaluate(()=>[
    "padding:0;padding-left:17px", "padding:0;padding-top:16", "padding:3px 4;padding-right:9px;padding-bottom:0",
    "padding-left:17px;padding:2px", "padding-left:100000px;padding-top:-4px;padding-right:calc(2px);padding-bottom:5em"
  ].map(css=>{
    const n=document.createElement("div");
    Widgets.apply(n,css);
    return ["top","right","bottom","left"].map(side=>n.style.getPropertyValue("padding-"+side));
  })),[
    ["0px","0px","0px","17px"], ["16px","0px","0px","0px"], ["3px","9px","0px","4px"],
    ["2px","2px","2px","2px"], ["","","",""]
  ]);
  const linear=await image("gradient");
  assert.match(linear,/linear-gradient.*rgba\(255, 0, 0, 0.5[0-9]*\) 25%, rgb\(0, 0, 255\) 75%/);
  const edges=await page.locator('.widget[data-name="gradient"]').evaluate(n=>{
    const css=getComputedStyle(n);
    return [css.borderLeftWidth,css.borderRightWidth,css.borderBottomRightRadius];
  });
  assert.deepEqual(edges,["0px","2px","8px"]);
  assert.equal(await image("unsafe"),"none");
  const initial=await Promise.all([badge,plain,custom,look,"#log","#line"].map(style));
  const before=await Promise.all(protectedControls.map(style));
  await page.fill("#line","a draft");
  socket.write("style\n");
  await until(()=>received.includes("styled-active"));
  await page.waitForFunction(()=>document.querySelector("#log").style.backgroundColor==="rgb(69, 103, 137)");
  assert.deepEqual((await style(badge)).slice(0,4),["rgb(0, 17, 34)","rgb(6, 8, 10)","2px","absolute"]);
  for(const name of ["fresh","freshGeyser"])
    assert.deepEqual((await style(`.widget[data-name="${name}"]`)).slice(0,2),["rgb(35, 69, 103)","rgb(32, 32, 32)"],name);
  assert.match(await image("badge"),/radial-gradient.*75% 75% at 25% 50%/);
  assert.match(await image("plain"),/conic-gradient\(from 45deg.*rgb\(0, 0, 255\) 0%, rgb\(255, 0, 0\) 100%/);
  assert.equal(await image("custom"),"none");
  assert.equal(await image("gradient"),linear);
  assert.equal((await style(plain))[0],"rgb(35, 69, 103)");
  assert.equal((await style(custom))[0],"rgb(170, 187, 204)");
  assert.equal((await style(look))[0],"rgb(35, 69, 103)");
  assert.equal((await style("#line"))[0],"rgb(52, 86, 120)");
  assert.equal(await page.inputValue("#line"),"a draft");
  assert.deepEqual(await Promise.all(protectedControls.map(style)),before);
  const target = '.widget[data-name="target"]';
  assert.equal((await style(target))[1], "rgb(204, 119, 0)");
  const radius = () => page.locator(target).evaluate(n=>getComputedStyle(n).borderTopLeftRadius);
  await page.focus(target);
  assert.equal(await radius(), "9px");
  const picked = () => received.split("picked").length-1;
  socket.write("redraw\n");
  await page.locator(target).getByText("Changed").first().waitFor();
  assert.equal(await page.evaluate(()=>document.activeElement.dataset.name),"target");
  await page.keyboard.down("Enter");
  await page.keyboard.down("Enter");
  await page.keyboard.up("Enter");
  await until(()=>picked()===1);
  await page.keyboard.press("Control+Enter");
  await page.keyboard.down("Space");
  assert.equal((await style(target))[2],"4px");
  await page.keyboard.press("Tab");
  await page.keyboard.up("Space");
  await page.focus('[data-name="release"]');
  await page.keyboard.press("Space");
  await until(()=>received.includes("released"));
  assert.equal(picked(),1);
  await page.focus(target);
  await page.keyboard.down("Space");
  assert.equal(picked(),1);
  await page.keyboard.up("Space");
  await until(()=>picked()===2);
  await page.locator(target).evaluate(node=>node.click());
  await until(()=>picked()===3);
  await page.focus("#line");
  assert.equal(await radius(), "0px");
  await page.hover(target);
  assert.deepEqual((await style(target)).slice(0,4), ["rgb(0, 128, 0)", "rgb(255, 238, 0)", "3px", "absolute"]);
  await page.mouse.down();
  assert.equal((await style(target))[1], "rgb(255, 0, 0)");
  await until(()=>picked()===4);
  await page.mouse.up();
  assert.equal((await style(target))[1], "rgb(255, 238, 0)");
  await page.mouse.move(0,0);
  assert.deepEqual((await style(target)).slice(0,3), ["rgb(35, 69, 103)", "rgb(204, 119, 0)", "0px"]);
  assert.deepEqual(blocked,[]);
  socket.write(Buffer.from([255,251,1]));
  await page.waitForSelector("#line[type=password]");
  assert.equal((await style("#line"))[0],initial[5][0]);
  assert.equal(await page.getAttribute(target,"tabindex"),"-1");
  assert.equal(await page.getAttribute(target,"aria-disabled"),"true");
  await page.locator(target).evaluate(node=>node.click());
  socket.write(Buffer.from([255,252,1]));
  await page.waitForSelector("#line[type=text]");
  assert.equal(await page.getAttribute(target,"tabindex"),"0");
  assert.equal(await page.getAttribute(target,"aria-disabled"),null);
  assert.equal(picked(),4);
  socket.write("replace\n");
  await page.waitForFunction(()=>document.querySelector("#log").style.backgroundColor==="rgb(96, 112, 128)");
  await page.hover(target);
  assert.deepEqual((await style(target)).slice(1,3), ["rgb(255, 238, 0)", "0px"]);
  await page.mouse.move(0,0);
  assert.equal(await image("badge"),"none");
  assert.equal(await image("plain"),"none");
  assert.equal((await style(badge))[2],initial[0][2]);
  assert.equal((await style(look))[1],"rgb(96, 112, 128)");
  socket.write("reset\n");
  await page.waitForFunction(()=>!document.querySelector("#log").style.backgroundColor);
  assert.deepEqual(await Promise.all([badge,plain,custom,look,"#log","#line"].map(style)),initial);
  assert.deepEqual(errors,[]);
  console.log("Application style events, scoped Qt selectors, local overrides, safe input and reset passed");
} finally {
  child?.kill();
  server.close();
  await browser.close();
  fs.rmSync(home,{recursive:true});
}
