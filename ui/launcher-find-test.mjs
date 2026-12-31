// Exercise the "Find games" tab: listed games, favorites, search, and what choosing one fills in.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { chromium } from "playwright-core";

const folder=new URL("../games/procedural-realms/",import.meta.url);
const real={id:"procedural-realms",badge:true,...JSON.parse(readFileSync(new URL("game.json",folder)))};
const badge=[...readFileSync(new URL("badge.png",folder))];
const plain={id:"plain-game",badge:false,name:"A <b>Plain</b> Game",host:"plain.example",port:4000,tls:false,
  website:"http://plain.example",about:"Dig for <i>gold</i>.",language:"Deutsch"};
const broken={...plain,id:"broken",badge:true,name:"Broken Badge",host:"broken.example"};

// Answers of mu-index.com, with the fields that M*st reads.
const seen=new Date().toISOString();
const entry=(n,name,playersNow,more={})=>({id:`01a01883-385d-79ba-bbee-00000000000${n}`,slug:`game-${n}`,name,playersNow,codebase:null,lastReachableAt:seen,...more});
const big=entry(1,"Big <b>Index</b> Game",242,{codebase:"BigMud 2"}),small=entry(2,"Small Index Game",null);
const both=entry(9,"Both",3),silent=entry(3,"Silent",9),german=entry(4,"Deutsches Spiel",5),lists={
  English:[small,big,entry(5,"Gone",80,{lastReachableAt:"2026-01-01T00:00:00Z"}),entry(6,"Procedural realms!",7,{playersNowState:"declared"})],
  "~unknown":[silent,entry(7,"天龙八部",928)],German:[german],"English, German":[both]};
const place=(host,port,more={})=>({host,port,kind:"telnet",tlsMeasured:false,state:"active",...more});
const records={
  [big.id]:{...big,playersNowState:"declared",tagline:null,description:null,fields:{genre:{value:"Fantasy <i>x</i>"},language:{value:"English"},ssl:{value:"4443"}},
    endpoints:[place("big.example",443,{kind:"websocket",tlsMeasured:true}),place("Big.Example",4000)]},
  [small.id]:{...small,playersNowState:"unknown",fields:{},endpoints:[place("small.example",5000),place("small.example",5001,{tlsMeasured:true})]},
  [silent.id]:{...silent,playersNowState:"measured",fields:{},endpoints:[]},
};
const languages=[["English",4],["German",1],["English, German",2],["Enslish",1],["~unknown",2]].map(([value,count])=>({value,count,unknown:value==="~unknown"}));

const browser=await chromium.launch({executablePath:process.env.CHROMIUM});
try {
  for(const width of [880,420]) for(const colorScheme of ["dark","light"]) {
    const page=await browser.newPage({viewport:{width,height:width===880?710:540},colorScheme});
    const errors=[];
    page.on("pageerror",error=>errors.push(String(error)));
    page.on("console",message=>{if(/Content Security/.test(message.text()))errors.push(message.text());});
    page.setDefaultTimeout(5000);
    await page.addInitScript(({games,badge})=>{
      const profiles=[{name:"Mine",host:"mine.example",port:23,transport:"tcp"}];
      window.calls=[];
      window.__TAURI_INTERNALS__={invoke:async(name,args)=>{
        if(name==="listed_games") return games;
        if(name==="listed_badge") return new Uint8Array(args.id==="broken"?[1,2,3]:badge).buffer;
        if(name==="profiles") return structuredClone(profiles);
        if(name==="encodings") return [];
        if(name==="sessions") return {};
        if(name==="saved_login") return {supported:false,name:null};
        if(name==="profile_opened") return false;
        if(["update_profile","connect","open_listing_site","open_muindex"].includes(name)) window.calls.push([name,args]);
        if(name==="update_profile") {profiles.push(args.new);return structuredClone(profiles);}
        return null;
      }};
    },{games:[real,plain,broken],badge});
    let down=false;
    const asked=[];
    await page.route("https://mu-index.com/**",async route=>{
      const {pathname,searchParams}=new URL(route.request().url());
      asked.push(pathname+(searchParams.get("language")??""));
      const headers={"access-control-allow-origin":"*"};
      if(down) return route.fulfill({status:503,headers});
      const id=pathname.split("/")[3];
      if(id) return route.fulfill({headers,json:records[id]});
      if(searchParams.has("q")) return route.fulfill({headers,json:{total:0,facets:[],games:[]}});
      const all=searchParams.has("language")?lists[searchParams.get("language")]:Object.values(lists).flat(),start=Number(searchParams.get("offset"));
      // Two a page, so that a longer list takes more than one question.
      route.fulfill({headers,json:{total:all.length,facets:[{key:"language",values:languages}],games:all.slice(start,start+2)}});
    });
    const url=new URL("../desktop/launcher/index.html",import.meta.url).href;
    const narrow=width===420;
    const games=async()=>{if(narrow&&!await page.isVisible("#game-tabs"))await page.click("#profiles-toggle");};
    const open=async()=>{
      await page.goto(url);
      await page.waitForFunction(()=>!document.querySelector("#find-games").hidden);
      await page.waitForSelector("#list button",{state:"attached"});
      await games();
    };
    const form=()=>page.evaluate(()=>["name","host","port","transport"].map(id=>document.getElementById(id).value));
    const names=()=>page.locator("#found > div:not(:has(.index-flag)) b").allTextContents();
    const more=()=>page.locator("#found > div:has(.index-flag) b").allTextContents();
    const heads=async()=>(await page.locator("#found h3").allTextContents()).filter(text=>text!=="More games");
    const loaded=()=>page.waitForFunction(()=>document.querySelector("#index-status").textContent==="");
    const pick=async id=>{await games();await page.click(`.game[data-id="${id}"]`);};
    await open();
    // MUIndex hears nothing until the player opens the tab. The player's own games come first.
    assert.deepEqual(asked,[]);
    assert.ok(await page.isVisible("#list"));
    assert.ok(await page.isHidden("#panel-find"));
    await page.focus("#my-games");
    await page.keyboard.press("ArrowRight");
    assert.equal(await page.evaluate(()=>document.activeElement.id),"find-games");
    assert.ok(await page.isVisible("#panel-find"));
    assert.ok(await page.isHidden("#list"));
    assert.ok(await page.isHidden("#add"));
    await loaded();
    // Text from a listing is only ever text. A badge that does not load leaves the name.
    assert.deepEqual(await names(),[plain.name,"Broken Badge",real.name]);
    assert.equal(await page.locator("#found img").count(),1);
    assert.equal(await page.locator("#found b b, #found i:not(.flag > i)").count(),0);
    // Every row has M*st's flag, at the right edge and clear of the game's own badge.
    assert.equal(await page.locator("#found .flag:not(.index-flag)").count(),3);
    // The flag has the colours of the icon, and the line below the list says what it means.
    assert.deepEqual(await page.locator("#panel-find .flag:not(.index-flag)").evaluateAll(all=>all.map(f=>[f.textContent,getComputedStyle(f).color,getComputedStyle(f.querySelector("i")).color,getComputedStyle(f.querySelector("span")).color,getComputedStyle(f,"::before").backgroundColor].join(" "))),
      Array(4).fill("M*st rgb(147, 222, 238) rgb(254, 188, 29) rgb(216, 106, 52) rgb(11, 20, 24)"));
    assert.equal((await page.locator("#panel-find p",{has:page.locator(".flag:not(.index-flag)")}).innerText()).replace(/\s+/g," ").trim(),"M*st games curated by M*st. List your game ↗");
    const [art,flag,row,star]=await Promise.all(["#found img",`#found > div:has(img) .flag`,"#found > div:has(img)","#found > div:has(img) .star"]
      .map(selector=>page.locator(selector).boundingBox()));
    assert.deepEqual([art.width,art.height],[240,60]);
    // Without a badge, or with a broken one, the game gets a plain one of the same size. The name stays text.
    const plains=page.locator("#found > div:not(:has(.index-flag)) .plain-badge");
    assert.deepEqual(await plains.allTextContents(),[plain.name,"Broken Badge"]);
    assert.deepEqual(await plains.evaluateAll(all=>all.map(b=>[b.dataset.mark,b.getAttribute("aria-hidden"),b.scrollHeight<=b.clientHeight])),[["A","true",true],["B","true",true]]);
    const box=await plains.first().boundingBox();
    assert.deepEqual([box.width,box.height],[240,60]);
    const colours=()=>plains.evaluateAll(all=>all.map(b=>getComputedStyle(b).backgroundColor));
    const before=await colours();
    assert.ok(before.every(c=>c!=="rgba(0, 0, 0, 0)"),"a plain badge has no colour");
    await page.fill("#find-search","broken");
    assert.deepEqual(await colours(),before.slice(1),"the colour depends on the place in the list");
    await page.fill("#find-search","");
    assert.ok(flag.x>=art.x+art.width,"the flag covers the badge");
    assert.ok(flag.y-row.y<4&&row.x+row.width-flag.x-flag.width<14,"the flag is not in the corner");
    assert.ok(star.y>=flag.y+flag.height,"the star is under the flag");

    // Choosing a game fills in the form and starts or saves nothing.
    await pick(real.id);
    assert.deepEqual(await form(),[real.name,real.host,String(real.port),"tls"]);
    assert.equal(await page.textContent("#title"),real.name);
    assert.equal(await page.textContent("#game-about"),real.about);
    assert.ok(await page.isVisible("#listing-badge"));
    // The box holds what the owner sent in, and the player count with its source. Nothing else is ours.
    assert.equal((await page.innerText(".info-body")).replace(/\s+/g," ").trim(),`${real.name} ${real.about} ${real.website} ↗ 7 players, by the game’s own count · MUIndex ↗`);
    assert.equal(await page.locator(`.game[data-id="${real.id}"] small`).textContent(),"English · 7 players");
    assert.equal(await page.locator(`.game[data-id="${plain.id}"] small`).textContent(),"Deutsch");
    assert.equal(await page.getAttribute(`.game[data-id="${real.id}"]`,"aria-current"),"true");
    assert.deepEqual(await page.evaluate(()=>window.calls),[]);
    if(!narrow) assert.equal(await page.evaluate(()=>document.activeElement.dataset.id),real.id);
    await page.click("#listing-site");
    assert.deepEqual(await page.evaluate(()=>window.calls.splice(0)),[["open_listing_site",{id:real.id}]]);
    await page.click("#listing-index");
    assert.deepEqual(await page.evaluate(()=>window.calls.splice(0)),[["open_muindex",{page:"g/game-6"}]]);
    // Another address is another game.
    await page.fill("#host","other.example");
    assert.ok(await page.isHidden("#listing"));
    assert.ok(await page.isVisible("#game-tip"));
    assert.notEqual(await page.textContent("#title"),real.name);
    await pick(plain.id);
    assert.deepEqual(await form(),["A b Plain b Game",plain.host,"4000","tcp"]);
    assert.match(await page.textContent("#hint"),/unencrypted/);
    assert.ok(await page.isHidden("#listing-badge"));
    assert.ok(await page.isHidden("#listing-players"));
    assert.equal(await page.textContent("#game-about"),plain.about);
    // Saved once, it is that saved game from then on.
    await page.click("#save");
    await page.waitForFunction(()=>window.calls.length===1);
    await page.waitForFunction(()=>/saved/.test(document.querySelector("#status").textContent));
    await pick(real.id);
    await pick(plain.id);
    assert.deepEqual(await form(),["A b Plain b Game",plain.host,"4000","tcp"]);
    assert.match(await page.textContent("#status"),/^You saved this game as/);
    assert.equal(await page.evaluate(()=>current.name),"A b Plain b Game");
    // One of the player's own games takes the listing away, also at the same address.
    await games();
    await page.click("#my-games");
    await page.locator("#list button",{hasText:"A b Plain b Game"}).first().click();
    assert.equal(await page.getAttribute(`.game[data-id="${plain.id}"]`,"aria-current"),"false");
    assert.ok(await page.isHidden("#listing"));
    await games();
    await page.click("#find-games");

    // However wide the window, the games stay in one column with the flag beside the badge.
    if(!narrow) {
      const gap=async()=>{const [a,f]=await Promise.all(["#found img","#found > div:has(img) .flag"].map(s=>page.locator(s).boundingBox()));return f.x-a.x-a.width;};
      assert.ok(await gap()<24,"the flag is far from the badge");
      await page.setViewportSize({width:2200,height:710});
      assert.ok(await gap()<24,"the flag is far from the badge in a wide window");
      const lefts=await page.locator("#found > div").evaluateAll(all=>all.map(r=>r.getBoundingClientRect().x));
      assert.equal(new Set(lefts).size,1,"the games are not in one column");
      if(process.env.SHOTS) await page.screenshot({path:`${process.env.SHOTS}/find-2200-${colorScheme}.png`});
      // Less room makes the badge smaller and never squashed.
      await page.setViewportSize({width:745,height:710});
      const small=await page.locator("#found img").boundingBox();
      assert.ok(small.width<240&&Math.abs(small.width/small.height-4)<.05,`squashed badge ${small.width}x${small.height}`);
      const less=await page.locator("#found .plain-badge").first().boundingBox();
      assert.ok(Math.abs(less.width-small.width)<1&&Math.abs(less.height-small.height)<1,`plain badge ${less.width}x${less.height}`);
      await page.setViewportSize({width,height:710});
    }
    // Search looks at the description and the language too.
    await games();
    for(const [text,wanted] of [["realms",[real.name]],["GOLD deutsch",[plain.name,"Broken Badge"]],["  ",[plain.name,"Broken Badge",real.name]],["nothing",[]]]) {
      await page.fill("#find-search",text);
      assert.deepEqual(await names(),wanted,text);
      assert.equal(await page.isVisible("#found-none"),!wanted.length&&!(await more()).length);
    }
    await page.fill("#find-search","");
    // Favorites come first, keep the flag and stay after a restart.
    const starOf=id=>page.locator(`.star[data-id="${id}"]`);
    assert.deepEqual(await heads(),["Listed with M*st"]);
    await starOf(real.id).click();
    assert.equal(await starOf(real.id).getAttribute("aria-pressed"),"true");
    assert.equal(await page.evaluate(()=>document.activeElement.dataset.id),real.id);
    await open();
    await page.click("#find-games");
    assert.deepEqual(await heads(),["Favorites","Listed with M*st"]);
    assert.equal((await names())[0],real.name);
    assert.equal(await page.locator("#found .flag:not(.index-flag)").count(),3);
    await starOf(real.id).click();
    assert.deepEqual(await heads(),["Listed with M*st"]);

    // MUIndex: English first, with the games that state no language unless their name shows one, by players.
    // Games gone for a week are left out, and one that M*st lists itself is there once.
    await loaded();
    assert.deepEqual(await more(),[big.name,silent.name,both.name,small.name]);
    assert.deepEqual(await page.locator("#find-language option").allTextContents(),["English","All languages","German"]);
    assert.equal(await page.locator(`.game[data-id="${big.id}"] small`).textContent(),"English · 242 players");
    assert.equal(await page.locator(`.game[data-id="${small.id}"] small`).textContent(),"English");
    assert.equal(await page.locator("#found b b").count(),0);
    // Its credit: a flag on every game, and the name with a link below the list.
    assert.equal(await page.locator("#found .index-flag").count(),4);
    // Written and colored like the name on their site, with a grey edge. Read as a word.
    assert.deepEqual([...new Set(await page.locator("#panel-find .index-flag").evaluateAll(all=>all.map(f=>[f.textContent,f.getAttribute("role"),f.getAttribute("aria-label"),getComputedStyle(f).color,getComputedStyle(f.querySelector("i")).color,getComputedStyle(f).backgroundColor,getComputedStyle(f,"::before").backgroundColor].join(" "))))],
      ["mu*index img MUIndex rgb(232, 234, 236) rgb(53, 210, 154) rgb(107, 116, 124) rgb(15, 17, 19)"]);
    assert.equal(await page.locator(`.game[data-id="${both.id}"] small`).textContent(),"English, German · 3 players");
    assert.ok(await page.locator("#found .index-flag").first().evaluate(f=>f.getBoundingClientRect().right<=f.closest("#found > div").getBoundingClientRect().right),"the MUIndex flag is cut off");
    assert.equal((await page.locator("#panel-find p",{has:page.locator(".index-flag")}).innerText()).replace(/\s+/g," ").trim(),"mu*index games provided by MUIndex ↗");
    await page.click("#index-home");
    await pick(big.id);
    await page.waitForFunction(()=>document.querySelector("#host").value==="big.example");
    assert.deepEqual(await form(),["Big b Index b Game","big.example","4000","tcp"]);
    assert.equal(await page.textContent("#game-about"),"Fantasy <i>x</i> · English · BigMud 2 · 242 players, by the game’s own count");
    assert.ok(await page.isHidden("#listing"));
    assert.ok(await page.isVisible("#game-tip"));
    assert.match((await page.innerText("#index-game")).replace(/\s+/g," "),/From this game’s page on MUIndex ↗, shortened, under CC BY 4\.0 ↗\. M\*st has not checked this game\./);
    await page.click("#index-page");
    await page.click("#index-licence");
    assert.deepEqual(await page.evaluate(()=>window.calls.splice(0)),["","g/game-1","licence"].map(page=>["open_muindex",{page}]));
    // The port that only the game speaks of is offered and not chosen.
    await page.click("#index-tls");
    assert.deepEqual(await form(),["Big b Index b Game","big.example","4443","tls"]);
    assert.ok(await page.isHidden("#index-tls"));
    if(process.env.SHOTS) { await games(); await page.screenshot({path:`${process.env.SHOTS}/index-${width}-${colorScheme}.png`}); }
    // A port that MUIndex measured with TLS is taken.
    await pick(small.id);
    await page.waitForFunction(()=>document.querySelector("#port").value==="5001");
    assert.deepEqual(await form(),[small.name,"small.example","5001","tls"]);
    assert.ok(await page.isHidden("#index-tls"));
    await pick(silent.id);
    await page.waitForFunction(()=>/no address for Silent/.test(document.querySelector("#status").textContent));
    assert.equal((await form())[1],"small.example");
    await pick(real.id);
    assert.ok(await page.isHidden("#index-game"));
    // Another language, a favorite that is not in it, and MUIndex out of reach.
    await games();
    await starOf(big.id).click();
    await page.selectOption("#find-language","German");
    await page.waitForFunction(()=>/Deutsches/.test(document.querySelector("#found").textContent));
    // The games that state German, then the ones that state none.
    assert.deepEqual(await more(),[big.name,german.name,both.name,silent.name]);
    assert.equal(await page.locator(`.game[data-id="${real.id}"] small`).textContent(),"English · 7 players");
    await page.selectOption("#find-language",{label:"All languages"});
    await page.waitForFunction(()=>/天龙八部/.test(document.querySelector("#found").textContent));
    assert.deepEqual(await more(),[big.name,"天龙八部",silent.name,german.name,both.name,small.name]);
    // The choice is there again after a restart, also "All languages".
    await open();
    await page.click("#find-games");
    await loaded();
    assert.equal(await page.inputValue("#find-language"),"");
    assert.equal((await more()).length,6);
    await page.selectOption("#find-language","German");
    await open();
    await page.click("#find-games");
    await loaded();
    assert.equal(await page.inputValue("#find-language"),"German");
    assert.deepEqual(await more(),[big.name,german.name,both.name,silent.name]);
    assert.deepEqual(await page.locator("#find-language option").allTextContents(),["English","All languages","German"]);
    await page.selectOption("#find-language","English");
    await loaded();
    // Nothing was asked twice, neither by a new window nor for a language seen before: each list, with its
    // other pages, and one search by name for each of the three games listed with M*st.
    const questions=asked.filter(text=>!text.startsWith("/api/games/"));
    assert.deepEqual([...new Set(questions)].sort().map(text=>[text,questions.filter(other=>other===text).length]),
      [["/api/games",4+3],["/api/gamesEnglish",2],["/api/gamesEnglish, German",1],["/api/gamesGerman",1],["/api/games~unknown",1]]);
    // An hour later the lists are asked for again. MUIndex is out of reach then.
    await page.evaluate(()=>{
      const all=JSON.parse(localStorage.getItem("mist.muindex-answers"));
      for(const answer of Object.values(all)) answer.at-=3600*1000;
      localStorage.setItem("mist.muindex-answers",JSON.stringify(all));
    });
    down=true;
    await open();
    await page.click("#find-games");
    await page.waitForSelector("#index-retry",{state:"visible"});
    assert.match(await page.textContent("#index-status"),/could not be loaded/);
    assert.deepEqual(await more(),[big.name]);
    assert.deepEqual(await names(),[plain.name,"Broken Badge",real.name]);
    // No count without MUIndex, until it answers. The open box gets it then too.
    await pick(real.id);
    assert.ok(await page.isHidden("#listing-players"));
    await pick(big.id);
    await page.waitForFunction(()=>/could not be reached/.test(document.querySelector("#status").textContent));
    down=false;
    await pick(real.id);
    await games();
    await page.click("#index-retry");
    await page.waitForSelector("#index-retry",{state:"hidden"});
    await loaded();
    assert.match(await page.textContent("#listing-players"),/^7 players/);
    assert.equal(await page.locator("#listing").evaluate(e=>e.hidden),false);
    assert.deepEqual(await more(),[big.name,silent.name,both.name,small.name]);
    await starOf(big.id).click();
    await page.click("#list-yours");
    assert.deepEqual(await page.evaluate(()=>window.calls),[["open_listing_site",{id:null}]]);
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
    assert.deepEqual(errors,[]);
    if(process.env.SHOTS) { await pick(real.id); await games(); await page.screenshot({path:`${process.env.SHOTS}/find-${width}-${colorScheme}.png`}); }
    await page.close();
  }
  // Without a choice it starts with the language of the system, if there are games in it.
  for(const [locale,wanted,shown] of [["de-AT","German",[german.name,both.name,silent.name]],["cs-CZ","English",[big.name,silent.name,both.name,small.name]],
    ["zh-CN","Chinese",["龙","天龙八部",silent.name]],["en-GB","English",[big.name,silent.name,both.name,small.name]]]) {
    const page=await browser.newPage({locale});
    page.setDefaultTimeout(5000);
    await page.addInitScript(game=>{window.__TAURI_INTERNALS__={invoke:async name=>
      name==="listed_games"?[game]:name==="profiles"||name==="encodings"?[]:name==="sessions"?{}:name==="saved_login"?{supported:false,name:null}:null};},real);
    const all={...lists,Chinese:[entry(8,"龙",1)]};
    let answer;
    const held=new Promise(resolve=>answer=resolve);
    await page.route("https://mu-index.com/**",async route=>{
      const {searchParams}=new URL(route.request().url());
      if(searchParams.has("q")) await held;
      const games=searchParams.has("q")?Object.values(lists).flat().filter(game=>game.name.toLowerCase().includes(searchParams.get("q").toLowerCase())):all[searchParams.get("language")]??[];
      route.fulfill({headers:{"access-control-allow-origin":"*"},json:{total:games.length,facets:[{key:"language",values:languages}],games:games.slice(Number(searchParams.get("offset")))}});
    });
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    await page.waitForFunction(()=>!document.querySelector("#find-games").hidden);
    await page.click("#find-games");
    await page.waitForFunction(()=>document.querySelector("#index-status").textContent==="");
    assert.equal(await page.inputValue("#find-language"),wanted,locale);
    assert.deepEqual(await page.locator("#found > div:has(.index-flag) b").allTextContents(),shown,locale);
    assert.ok(!(await page.locator("#find-language option").allTextContents()).includes("Czech"));
    // A listed game has its count whatever the language. It may come late, and leaves the keyboard where it is.
    await page.focus('.star[data-id="procedural-realms"]');
    answer();
    await page.waitForFunction(()=>document.querySelector('.game[data-id="procedural-realms"] small').textContent==="English · 7 players");
    assert.equal(await page.evaluate(()=>document.activeElement.className+document.activeElement.dataset.id),"starprocedural-realms");
    assert.equal(await page.evaluate(()=>localStorage.getItem("mist.find-language")),null,"a guess is not a choice");
    await page.close();
  }
  // Answers that are late, odd, huge or refused, and a second window of M*st.
  const start=async({context,answer,logins={},profiles=[]})=>{
    const page=await (context??browser).newPage();
    page.setDefaultTimeout(8000);
    page.errors=[];
    page.on("pageerror",error=>page.errors.push(String(error)));
    await page.addInitScript(({game,logins,profiles})=>{window.__TAURI_INTERNALS__={invoke:async(name,args)=>
      name==="listed_games"?[game]:name==="profiles"?profiles:name==="encodings"?[]:name==="sessions"?{}:
      name==="saved_login"?{supported:true,place:"store",name:logins[args.server.host+args.server.port+args.server.transport]??null}:null};},{game:real,logins,profiles});
    await page.route("https://mu-index.com/**",async route=>{
      const {pathname,searchParams}=new URL(route.request().url());
      const reply=await answer(pathname.split("/")[3],searchParams)??{};
      if(reply.cut) return route.abort();
      const games=reply.games??[];
      await route.fulfill({status:reply.status??200,headers:{"access-control-allow-origin":"*"},...(reply.body?{body:reply.body}:{json:reply.record??{total:reply.total??games.length,facets:reply.facets??[],games}})}).catch(()=>{});
    });
    await page.goto(new URL("../desktop/launcher/index.html",import.meta.url).href);
    await page.waitForFunction(()=>!document.querySelector("#find-games").hidden);
    await page.waitForFunction(count=>document.querySelectorAll("#list button").length===count,profiles.length);
    await page.click("#find-games");
    return page;
  };
  const statusIs=(page,text)=>page.waitForFunction(text=>document.querySelector("#index-status").textContent===text,text);
  const shown=page=>page.locator("#found > div:has(.index-flag) b").allTextContents();
  const value=(page,id)=>page.inputValue("#"+id);
  const english=(params,...games)=>params.get("language")==="English"?{games}:{};
  const mine={name:"Mine",host:"mine.example",port:23,transport:"tcp",sign_in:"saved"};
  {
    // The address comes after the player opened another game, or typed: the form stays as it is.
    let release;
    const page=await start({profiles:[{...mine,sign_in:"typed"}],answer:async(id,params)=>{
      if(!id) return english(params,big);
      await new Promise(resolve=>release=resolve);
      return {record:records[big.id]};
    }});
    await statusIs(page,"");
    const look=async()=>{release=null;await page.click(`.game[data-id="${big.id}"]`);while(!release) await page.waitForTimeout(10);
      assert.match(await page.textContent("#status"),/^Looking up/);};
    const arrive=async()=>{const answered=page.waitForResponse(/mu-index/);release();await (await answered).finished();await page.waitForTimeout(100);};
    await look();
    await page.click("#my-games");
    await page.click("#list button");
    await arrive();
    assert.equal(await value(page,"host"),"mine.example");
    await page.selectOption("#sign-in","saved");
    await page.click("#find-games");
    await look();
    await page.fill("#login-name","myself");
    await arrive();
    assert.deepEqual([await value(page,"host"),await value(page,"login-name")],["mine.example","myself"]);
    assert.equal(await page.textContent("#status"),"","it still says that it looks the game up");
    await look();
    await page.fill("#find-search","");
    await page.locator("#find-search").pressSequentially("lar");
    await arrive();
    await page.keyboard.type("g");
    assert.deepEqual([await value(page,"host"),await value(page,"find-search")],["mine.example","larg"],"the search went into the form");
    assert.equal(await page.textContent("#status"),"");
    await page.fill("#find-search","");
    // Chosen twice, it still looks the game up after the first answer.
    await look();
    const first=release;
    await look();
    const answered=page.waitForResponse(/mu-index/);
    first();
    await (await answered).finished();
    await page.waitForTimeout(100);
    assert.match(await page.textContent("#status"),/^Looking up/);
    await arrive();
    assert.equal(await value(page,"host"),"big.example");
    assert.deepEqual(page.errors,[]);
    await page.close();
  }
  for(const [said,offered] of [[{ssl:"4443"},true],[{ssl:"1"},false],[{tls:"1",ssl:"4443"},true],[{tls:"23",ssl:"4443"},true]]) {
    // The other port has no saved login, and a 1 only means "yes".
    const page=await start({profiles:[mine],logins:{"mine.example23tcp":"me"},answer:(id,params)=>
      id?{record:{...big,slug:undefined,fields:Object.fromEntries(Object.entries(said).map(([name,value])=>[name,{value}])),endpoints:[place("mine.example",23)]}}:english(params,big)});
    await statusIs(page,"");
    await page.click(`.game[data-id="${big.id}"]`);
    await page.waitForSelector('.game[aria-current="true"]');
    await page.waitForFunction(()=>document.querySelector("#login-status").textContent==="Saved for me.");
    // Whatever their answer says, it is not a game that M*st lists itself.
    assert.deepEqual([await page.isVisible("#index-game"),await page.isVisible("#listing")],[true,false]);
    assert.equal(await page.isVisible("#index-tls"),offered,JSON.stringify(said));
    if(offered) {
      assert.equal(await page.textContent("#index-tls"),"Use TLS port 4443");
      await page.click("#index-tls");
      await page.waitForFunction(()=>document.querySelector("#login-status").textContent==="");
      assert.equal(await page.evaluate(()=>document.querySelector("#login-password").required),true);
    }
    await page.close();
  }
  {
    // Two windows at once: neither takes the other's favorites away, and a star does what it shows.
    const context=await browser.newContext(),answer=(id,params)=>english(params,big,small);
    const one=await start({context,answer}),two=await start({context,answer});
    await Promise.all([statusIs(one,""),statusIs(two,"")]);
    const star=(page,id)=>page.click(`.star[data-id="${id}"]`),stored=()=>one.evaluate(()=>
      [JSON.parse(localStorage.getItem("mist.favorites")),JSON.parse(localStorage.getItem("mist.favorites.muindex")).map(game=>game.id)]);
    await star(one,big.id);
    await star(two,small.id);
    assert.deepEqual(await stored(),[[big.id,small.id],[big.id,small.id]]);
    await star(one,small.id);
    assert.deepEqual(await stored(),[[big.id,small.id],[big.id,small.id]]);
    await star(one,big.id);
    assert.deepEqual(await stored(),[[small.id],[small.id]]);
    await star(two,small.id);
    assert.deepEqual(await stored(),[[],[]]);
    await context.close();
  }
  {
    // With a full storage the favorites last until M*st closes.
    const page=await start({answer:(id,params)=>english(params,big,small)});
    await statusIs(page,"");
    await page.evaluate(()=>{Storage.prototype.setItem=()=>{throw new DOMException("full","QuotaExceededError");};});
    for(const {id} of [big,small]) await page.click(`.star[data-id="${id}"]`);
    assert.equal(await page.locator('.star[aria-pressed="true"]').count(),2);
    await page.close();
  }
  {
    // An answer with more games than were asked for, and a name and address without a letter.
    const page=await start({answer:(id,params)=>id?{record:{...big,endpoints:[place("2001:db8::7",23)]}}:
      english(params,{...big,name:"???"},...Array.from({length:600},(_,i)=>({...small,id:"more-"+i})))});
    await statusIs(page,"");
    assert.equal((await shown(page)).length,500);
    await page.click(`.game[data-id="${big.id}"]`);
    await page.waitForFunction(()=>document.querySelector("#host").value==="2001:db8::7");
    assert.equal(await value(page,"name"),"2001 db8 7");
    await page.close();
  }
  {
    // Names that no folder can have are changed in the form only.
    const page=await start({answer:(id,params)=>id?{record:{...records[big.id],id}}:english(params,{...big,name:"Star Wars: Dawn?"})});
    await statusIs(page,"");
    assert.deepEqual(await shown(page),["Star Wars: Dawn?"]);
    await page.click(`.game[data-id="${big.id}"]`);
    await page.waitForFunction(()=>document.querySelector("#host").value==="big.example");
    assert.equal(await value(page,"name"),"Star Wars Dawn");
    const cleaned=await page.evaluate(names=>names.map(folderName),["M*U*S*H","a/b\\c","--x","Etc...","con","LPT1.x","conin$","Conan","...",":","龙".repeat(60),"a".repeat(99)+". b"]);
    assert.deepEqual(cleaned,["M U S H","a b c","x","Etc","Game con","Game LPT1.x","Game conin$","Conan","","","龙".repeat(33),"a".repeat(99)]);
    await page.close();
  }
  {
    // One odd entry is left out, and the others stay.
    const odd=[null,7,{...small,name:7},{...small,name:" "},{...small,name:"x".repeat(201)},{...small,id:7},{...small,id:'"]'},{...small,slug:null},{...small,slug:"../x"}];
    const page=await start({answer:(id,params)=>({facets:[null,{key:"language",values:[null,{value:7,count:9},{value:"German",count:3}]}],...english(params,...odd,{...big,playersNow:"9"},both)})});
    await statusIs(page,"");
    assert.deepEqual(await shown(page),["Both",big.name]);
    assert.equal(await page.locator(`.game[data-id="${big.id}"] small`).textContent(),"English");
    assert.ok((await page.locator("#find-language option").allTextContents()).includes("German"));
    await page.fill("#find-search","both");
    assert.deepEqual(await shown(page),["Both"]);
    assert.deepEqual(page.errors,[]);
    await page.close();
  }
  {
    // Too long an answer is not read to its end. What came before it stays.
    const long=JSON.stringify({total:1,facets:[],games:[{...silent,name:"Long"}]});
    const page=await start({answer:(id,params)=>params.get("language")==="~unknown"?{body:long+" ".repeat(5e6)}:english(params,big)});
    await statusIs(page,"Some games from MUIndex could not be loaded.");
    assert.ok(await page.isVisible("#index-retry"));
    assert.deepEqual(await shown(page),[big.name]);
    await page.close();
  }
  {
    // A connection that fails for a moment is tried once more, and no more than that.
    let cut=1,heard=0;
    const page=await start({answer:(id,params)=>{ heard++; return cut-->0?{cut:true}:english(params,big); }});
    await statusIs(page,"");
    assert.deepEqual(await shown(page),[big.name]);
    cut=9; heard=0;
    await page.selectOption("#find-language","");
    await statusIs(page,"The games from MUIndex could not be loaded.");
    assert.equal(heard,2);
    await page.close();
  }
  {
    // Asked too fast, it waits and asks once more. Another language stops the questions for the last one.
    const heard=[];
    let refuse=1,hold=null;
    const page=await start({answer:async(id,params)=>{
      const wanted=params.get("language")??"q";
      heard.push(wanted);
      if(wanted==="~unknown"&&refuse-->0) return {status:429};
      if(wanted==="German") await hold;
      return {facets:[{key:"language",values:languages}],...english(params,big)};
    }});
    await statusIs(page,"");
    assert.deepEqual(await shown(page),[big.name]);
    assert.equal(heard.filter(wanted=>wanted==="~unknown").length,2);
    await page.waitForFunction(()=>[...document.querySelector("#find-language").options].some(option=>option.value==="German"));
    let release;
    hold=new Promise(resolve=>release=resolve);
    const stopped=page.waitForEvent("requestfailed",{predicate:request=>/language=German/.test(request.url())});
    await Promise.all([page.waitForRequest(/language=German/),page.selectOption("#find-language","German")]);
    refuse=2;
    await page.evaluate(()=>localStorage.removeItem("mist.muindex-answers"));
    await page.selectOption("#find-language","English");
    await stopped;
    release();
    await statusIs(page,"Some games from MUIndex could not be loaded.");
    assert.deepEqual(await shown(page),[big.name]);
    await page.close();
  }
} finally { await browser.close(); }
