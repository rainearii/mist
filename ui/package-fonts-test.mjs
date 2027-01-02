// Fonts inside a package draw its labels and consoles, and never the client's own menus.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { start } from "./notepad-kit.mjs";

const look = fs.mkdtempSync(path.join(os.tmpdir(),"mist-look-"));
const files = path.join(look,"zip"), archive = path.join(look,"Look.zip"), hack = path.join(import.meta.dirname,"../crates/mud-client/fonts/Hack.zip");
fs.mkdirSync(files);
// Under a folder of its own, as Mudlet finds fonts anywhere in a package.
execFileSync("unzip",["-q",hack,"-d",path.join(files,"deep")]);
fs.writeFileSync(path.join(files,"broken.ttf"),"no font");
fs.writeFileSync(path.join(files,"config.lua"),'mpackage = "Look"\n');
fs.writeFileSync(path.join(files,"Look.xml"),'<?xml version="1.0"?><!DOCTYPE MudletPackage><MudletPackage version="1.001"></MudletPackage>');
execFileSync("zip",["-qr",archive,"."],{cwd:files});
const kit = await start(`
  function look(name)
    createLabel("sheet",0,0,200,40,1) setLabelStyleSheet("sheet",'font-family: "'..name..'";')
    createLabel("label",0,50,200,40,1) setFont("label",name)
    createMiniConsole("mini",0,100,300,60) setFont("mini",name)
    setFont(name)
  end
  tempAlias("^install (.+)$",function()
    local ok, why = installPackage(matches[2])
    look("Hack")
    send("installed "..tostring(ok).." "..tostring(why).." "..tostring(getAvailableFonts().Hack).." "..getFont("main"))
  end)
  tempAlias("^remove$",function() uninstallPackage("Look") send("removed") end)
`,undefined,undefined,["--allow-package-install",archive]);
try {
  const page = await kit.visit();
  const command = async text => {
    await page.fill("#line",text);
    await page.press("#line","Enter");
  };
  const fonts = doc => [...doc.fonts].filter(f => f.family.includes("Mist Package")).map(f => [f.family.replaceAll('"',""),f.weight,f.style,f.status].join()).sort();
  await command("install "+archive);
  await kit.until(() => /installed [^\n]*\n/.test(kit.received),"an installed package").catch(async error => { throw Error(error.message+"\n"+kit.received+await page.innerText("#log")); });
  assert.match(kit.received,/installed true \S+ true Hack/);
  const all = ["400,italic","400,normal","700,italic","700,normal"].map(s => "Mist Package Hack,"+s+",loaded");
  const same = async (want,what) => {
    let now;
    await kit.until(async () => JSON.stringify(now = await page.evaluate("("+fonts+")(document)")) === JSON.stringify(want),what).catch(error => { throw Error(error.message+" "+JSON.stringify(now)); });
  };
  await same(all,"the four fonts");
  // Each place that a script can choose a font for.
  const places = await page.evaluate(() => ["log","sheet","label","mini"].map(name => {
    const node = document.getElementById(name) ?? [...document.querySelectorAll("#widgets *")].find(n => n.dataset.name === name || n.title === name);
    return [name,node && getComputedStyle(node).fontFamily];
  }));
  for (const [name,family] of places) assert.match(String(family),/^"?Mist Package Hack/,name+" has "+family);
  const menus = await page.evaluate(() => [...document.querySelectorAll("button,dialog,input")].filter(n => getComputedStyle(n).fontFamily.includes("Mist Package") && !n.closest("#widgets")).map(n => n.id));
  assert.deepEqual(menus,[]);

  await command("remove");
  await kit.until(() => kit.received.includes("removed"),"a removed package");
  await command("install "+archive);
  await kit.until(() => kit.received.match(/installed/g).length === 2,"a second installation");
  await page.waitForTimeout(500);
  await same(all,"four fonts after another installation, not eight");
  assert.deepEqual(kit.errors,[]);
  console.log("fonts in a package OK");
} finally {
  await kit.end();
  fs.rmSync(look,{recursive:true});
}
