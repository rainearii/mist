// Run after npm run build. Only the renderer script is loaded, without a game.
import { chromium } from "playwright-core";
import path from "node:path";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
try {
  const page = await browser.newPage();
  await page.addScriptTag({path:path.join(import.meta.dirname, "dist/highlight-paint.js")});
  await page.evaluate(() => {
    const h = HighlightPaint;
    const check = (condition, message) => { if (!condition) throw Error(message); };
    const row = document.createElement("div");
    const ansi = document.createElement("span");
    const link = document.createElement("button");
    let clicks = 0;
    link.addEventListener("click", () => clicks++);
    ansi.style.color = "red";
    ansi.textContent = "🦊 He";
    link.textContent = "llo, <img>";
    row.append(ansi,link);
    document.body.append(row);
    const original = row.innerHTML;
    const group = { id: 1, enabled: true, name: "g", style: { bold:true, caseSensitive:true, fg:"none" } };
    const a = { id: 1, enabled:true, group:1, name:"a", pattern:"hello\nother", style:{ caseSensitive:false } };
    const b = { id: 2, enabled:true, group:null, name:"b", pattern:"lo, <img>", style:{ bg:"#0000ff" } };
    const config = { revision:0, groups:[group], rules:[a,b] };
    h.configure(config);
    h.paint(row);
    check(ansi.lastChild.textContent === "He" && link.firstChild.textContent === "llo", "split match");
    check(link.lastChild.textContent === ", <img>" && !row.querySelector("img"), "literal overlap");
    check(link.firstChild.style.fontWeight === "bold" && link.firstChild.style.color === "", "inherited style");
    check(link.lastChild.style.backgroundColor === "rgb(0, 0, 255)", "later rule");
    const first = link.firstChild;
    h.configure(structuredClone(config));
    h.paint(row);
    check(first === link.firstChild, "unnecessary redraw");
    first.click();
    check(clicks === 1, "lost click handler");
    group.enabled = false;
    h.configure(config);
    h.paint(row);
    check(ansi.childElementCount === 0 && link.lastChild.textContent === b.pattern,"disabled group");
    b.enabled = false;
    h.configure(config);
    h.paint(row);
    check(row.innerHTML === original, "restore original");
    group.enabled = true;
    h.configure(config);
    const preview = document.createElement("div");
    function sample(text, pattern, style, parent = {italic:true}) {
      preview.textContent = text;
      h.preview(preview, {...a,pattern,style}, parent);
      check(preview.textContent === text, "changed source");
      return Array.from(preview.children, s => s.textContent).join("|");
    }
    check(sample("Cat catcat cat_ écat cat!", "cat", {mode:"word"}) === "Cat|cat","word boundaries");
    check(sample("é e","e",{mode:"word"}) === "e","combining mark");
    check(sample("aA","a",{mode:"suffix",caseSensitive:true}) === "","case-sensitive suffix");
    check(sample("aA","a",{mode:"prefix"}) === "a","prefix");
    check(sample("aA","a",{mode:"exact"}) === "","exact");
    check(sample("aA","a\naa",{mode:"exact"}) === "aA","multiline exact");
    check(sample("x+y (a+)+$","(a+)+$",{}) === "(a+)+$","literal regexp syntax");
    check(sample("test", "es", {wholeLine:true}) === "test","whole line");
    check(preview.firstChild.style.fontStyle === "italic", "preview inheritance");
    h.paint(row);
    check(link.firstChild.textContent === "llo","preview changed active rules");
    h.configure(null);
    h.paint(row);
    check(row.innerHTML === original, "clear after reset");
    // MUSHclient styles can change just one colour, or add emphasis alone.
    // Explicit "none" must override the group colour on both halves of a match.
    ansi.style.backgroundColor = "navy";
    link.style.color = "lime";
    link.style.backgroundColor = "black";
    const unpainted = row.innerHTML;
    const parent = {...group,style:{fg:"#111111",bg:"#eeeeee",bold:true,italic:true}};
    for (const [fg,bg] of [["none","none"],["#008080","none"],["none","#008080"]]) {
      const rule = {...a,pattern:"Hello",style:{mode:"simple",fg,bg,underline:true}};
      h.configure({...config,groups:[parent],rules:[rule]});
      for (const render of [()=>h.preview(row,rule,parent.style),()=>h.paint(row)]) {
        render();
        for (const run of [ansi,link]) {
          const css = getComputedStyle(run.firstElementChild);
          check(css.color === (fg==="none" ? getComputedStyle(run).color : "rgb(0, 128, 128)"),"foreground channel");
          check(css.backgroundColor === (bg==="none" ? "rgba(0, 0, 0, 0)" : "rgb(0, 128, 128)"),"background channel");
          check(css.fontWeight === "700" && css.fontStyle === "italic" && css.textDecorationLine === "underline","combined emphasis");
        }
      }
      link.firstElementChild.click();
      h.configure(null);
      h.paint(row);
      check(row.innerHTML === unpainted,"restore styled fragments");
    }
    check(clicks===4,"link remains interactive after channel changes");
    const wildcard={mode:"wildcard"};
    check(sample("Dock A.+", "dock **.+",wildcard)==="Dock A.+","literal punctuation after stars");
    check(sample("Dock A", "dock *",{...wildcard,caseSensitive:true})==="","wildcard case");
    check(sample("dock", "dock*",wildcard)==="dock","empty star");
    check(sample("xdock", "dock*",wildcard)==="","anchor start");
    check(sample("dock!", "*dock",wildcard)==="","anchor end");
    check(sample("a", "a*a",wildcard)==="","no shared characters");
    check(sample("a".repeat(65536), "*a*a*a*a*a*a*a*a*b",wildcard)==="","late miss");
    check(h.simplePattern(".".repeat(498)+"Z")===null,"reject costly dot scans");
    const simple={mode:"simple"};
    check(sample("cat dog cat","cat|dog", {...simple,firstOnly:true})==="cat","first alternative match only");
    check(sample("cat CAT","cat", {}, {firstOnly:true})==="cat","inherited first match only");
    check(sample("cat CAT","cat", {firstOnly:false}, {firstOnly:true})==="cat|CAT","override first match only");
    check(sample("abcd a.cd", "a.cd",simple)==="abcd|a.cd","simple wildcard");
    check(sample("a(cd). acd",String.raw`a\((cd)\)\.`,simple)==="a(cd).","literal punctuation");
    check(sample("cat catdog", String.raw`\bcat\b|dog`,simple)==="cat|dog","alternatives");
    check(sample("A3 b7 d5", "[a-c][0-9]",simple)==="A3|b7","case folded class ranges");
    check(sample("A3 b7 d5", "[a-c][0-9]",{...simple,caseSensitive:true})==="b7","case sensitive ranges");
    check(sample("1!a3?", "[^0-9a]",simple)==="!|?","negated class");
    check(sample("a]b-c^x", "[\\]\\-\\^]",simple)==="]|-|^","literal class punctuation");
    check(sample("x7y_z ", "[\\d_\\s]",simple)==="7|_| ","shorthand union");
    check(sample("7a _!?", "^\\d\\D\\s\\w\\W\\S$",simple)==="7a _!?","positive and negative shorthands");
    check(sample("AB-17 ab-9", "[a-z]{2}-\\d{2}",simple)==="AB-17","fixed class and digit counts");
    check(sample("aaa..", "a{3}\\.{2}",simple)==="aaa..","literal and escaped atom counts");
    check(sample("z".repeat(16), ".{16}",simple)==="z".repeat(16),"exact flexible atom limit");
    check(sample("red fox blue cat black dog", "(red|blue) (?:cat|fox)",simple)==="red fox|blue cat","grouped alternatives");
    check(sample("abcd", "(a|x)(b|x)(c|x)(d|x)",simple)==="abcd","sixteen paths");
    for(const unsafe of ["a(b+)+","(a|b)".repeat(5),"(a|b)".repeat(4)+"|z","a|","(?=a)","\\1","^$","[]","[^]","[abc","[z-a]",
      "[a-\\d]","[\\s-z]","[[:alpha:]]","[\\1]","a{0}","a{17}","a{1,2}","(ab){2}","\\b{2}",
      "a{2}{2}","[a-z]{8}\\d{8}."])
      check(h.simplePattern(unsafe)===null,"unsafe simple pattern "+unsafe);
    const many=Array.from({length:1024},(_,i)=>({...a,id:i+1,group:null,pattern:"item"+i+"!",style:{fg:i===1023?"#123456":"#000000"}}));
    h.configure({revision:1,groups:[],rules:many});
    row.textContent="item1023!";
    h.paint(row);
    check(row.firstChild.style.color==="rgb(18, 52, 86)","rule ID truncated");
    sample("a.".repeat(8192), "a", {});
    check(preview.children.length === 512, "fragment budget");
  });
  console.log("Highlight renderer, inheritance, modes, overlap, links and limits passed");
} finally {
  await browser.close();
}
