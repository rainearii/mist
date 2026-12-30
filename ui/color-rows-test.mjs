// Color settings in Preferences: names left, swatches of one size in straight columns, in every language and width.
import {chromium} from "playwright-core";
import assert from "node:assert/strict";
import {spawn} from "node:child_process";
import {once} from "node:events";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import {setTimeout as pause} from "node:timers/promises";

const binary = process.env.MUD_CLIENT ?? path.join(import.meta.dirname,"../target/debug/mist-client");
const home = fs.mkdtempSync(path.join(os.tmpdir(),"mist-colors-"));
const browser = await chromium.launch({executablePath:process.env.CHROMIUM});
const game = net.createServer();
let child, socket;
try {
  game.listen(0,"127.0.0.1");
  await once(game,"listening");
  const peer = once(game,"connection");
  child = spawn(binary,["127.0.0.1",String(game.address().port),"--web","--no-browser","--home",home],{stdio:["ignore","ignore","pipe"]});
  let log = "";
  child.stderr.on("data",chunk=>log+=chunk);
  for (let i=0;i<300 && !/Console: .*#[0-9a-f]{64}/.test(log);i++) await pause(50);
  [socket] = await peer;
  const page = await browser.newPage();
  page.setDefaultTimeout(8000);
  await page.goto(log.match(/Console: (\S+)/)[1]);
  await page.waitForSelector("#line:enabled");
  // Every group with color settings, from its heading to the boxes of its rows.
  const measure = ()=>page.evaluate(()=>[...document.querySelectorAll("#pref-pages fieldset")].flatMap(group=>{
    const inputs = [...group.querySelectorAll("label>input[type=color]")];
    if (!inputs.length || !group.offsetParent) return [];
    const box = r=>({left:r.left,right:r.right,width:r.width,height:r.height,middle:(r.top+r.bottom)/2});
    return [{name:group.querySelector("legend").textContent,rows:inputs.map(input=>{
      const label = input.parentElement, range = document.createRange(), sample = label.querySelector("span");
      range.selectNodeContents([...label.childNodes].find(n=>n.nodeType===Node.TEXT_NODE && n.data.trim()));
      return {name:label.textContent.trim(),label:box(label.getBoundingClientRect()),text:box(range.getBoundingClientRect()),
        swatch:box(input.getBoundingClientRect()),sample:sample && box(sample.getBoundingClientRect())};
    })}];
  }));
  const near = (a,b)=>Math.abs(a-b)<1.1;
  const counts = {appearance:[2,2,16],input:[5],editor:[8]};
  const problems = [];
  for (const look of ["dark","light"]) for (const language of ["en","es","de"]) for (const width of [1100,420]) {
    await page.setViewportSize({width,height:800});
    await page.evaluate(([look,language])=>{
      document.documentElement.dataset.theme = look;
      MenuLanguage.apply(language);
    },[look,language]);
    await page.focus("#line");
    await page.keyboard.press("Alt+p");
    for (const [name,expected] of Object.entries(counts)) {
      await page.click("#pref-"+name);
      const groups = await measure();
      assert.deepEqual(groups.map(g=>g.rows.length),expected);
      for (const {name,rows} of groups) {
        const report = (what,row)=>problems.push(`${look} ${language} ${width} ${name} / ${row.name}: ${what}`);
        const columns = new Map();
        for (const row of rows) {
          const key = Math.round(row.label.left);
          const first = columns.get(key) ?? columns.set(key,row).get(key);
          if (!near(row.swatch.left,first.swatch.left)) report("swatch column",row);
          if (!near(row.text.left,first.text.left)) report("name column",row);
          if (!near(row.swatch.width,rows[0].swatch.width) || !near(row.swatch.height,rows[0].swatch.height)) report("swatch size",row);
          if (!near(row.text.middle,row.swatch.middle)) report("vertical middle",row);
          if (row.text.right>(row.sample ?? row.swatch).left || row.swatch.right>row.label.right+1) report("overlap",row);
          if (!row.sample) continue;
          if (!near(row.sample.left,first.sample.left) || !near(row.sample.width,rows[0].sample.width)) report("sample column",row);
          if (!near(row.sample.middle,row.swatch.middle)) report("sample middle",row);
        }
      }
      if (process.env.SHOTS && (look==="dark" || language==="en")) {
        for (const [i,group] of (await page.locator("#pref-pages fieldset:visible:has(label>input[type=color])").all()).entries())
          await group.screenshot({path:path.join(process.env.SHOTS,`colors-${name}${i || ""}-${language}-${width}-${look}.png`)});
      }
    }
    await page.click("#display-close");
    await page.waitForSelector("#display",{state:"hidden"});
  }
  assert.equal(problems.length,0,`${problems.length} misaligned:\n${problems.slice(0,12).join("\n")}`);
  console.log("Color settings line up in three languages, two widths and both looks");
} finally {
  socket?.destroy(); child?.kill(); game.close();
  await browser.close(); fs.rmSync(home,{recursive:true,force:true});
}
