// "Make a package": choose rules and files, read them through, then save.
// The client builds the archive from its own copy of the rules, so this page
// sends only which ones were chosen.
namespace PackageMaker {
  type Rule = {name:string; parent:number|null; enabled:boolean; source:string; data:unknown; options?:object};
  type Section = "triggers" | "aliases" | "timers" | "keys" | "scripts" | "buttons";
  const sections:[Section,string][] = [["triggers","Triggers"],["aliases","Aliases"],["timers","Timers"],
    ["keys","Keys"],["scripts","Scripts"],["buttons","Buttons"]];
  const get = (key:string) => document.getElementById("mk-"+key)!;
  const button = (key:string) => get(key) as HTMLButtonElement;
  const input = (key:string) => get(key) as HTMLInputElement;
  const dialog = document.getElementById("package-maker") as HTMLDialogElement;
  const agree = input("agree"), rulesBox = get("rules");
  const LIMIT = 48*1024*1024;
  const PRIVATE = /pass(word|wd|phrase)?\b|\bpwd\b|secret|token|log-?in|api.?key|credential/i;
  let rules:Record<Section,Rule[]>, boxes:Record<Section,HTMLInputElement[]>;
  let revision = "", generation = 0, request = 0, busy = false, assets:File[] = [];
  let made:{file:string; archive:string}|undefined;

  function say(text:string, error=false) {
    get("message").textContent = text;
    get("message").classList.toggle("error",error);
  }
  function add(parent:Element, tag:string, text:string, kind="") {
    const child = document.createElement(tag);
    child.textContent = text;
    child.className = kind;
    parent.append(child);
    return child;
  }
  // A rule keeps its group, and a group left out takes its rules with it.
  function toggle(section:Section, index:number) {
    const list = rules[section], marks = boxes[section];
    if (marks[index]!.checked) {
      for (let up = list[index]!.parent; up!==null; up = list[up]!.parent) marks[up]!.checked = true;
    }
    // Parents come before their children.
    const under = new Set([index]);
    list.forEach((rule,i)=>{
      if (rule.parent!==null && under.has(rule.parent)) {
        under.add(i);
        marks[i]!.checked = marks[index]!.checked;
      }
    });
    count();
  }
  function chosen(section:Section) {
    return boxes[section].flatMap((box,i)=>box.checked ? [i] : []);
  }
  function count() {
    const total = sections.reduce((sum,[section])=>sum+chosen(section).length,0);
    get("count").textContent = total===1 ? "1 item chosen" : total+" items chosen";
    button("review").disabled = busy || !input("name").value.trim() || total+assets.length===0;
  }
  function tree() {
    rulesBox.replaceChildren();
    boxes = {triggers:[],aliases:[],timers:[],keys:[],scripts:[],buttons:[]};
    for (const [section,title] of sections) {
      const list = rules[section];
      if (!list.length) continue;
      add(rulesBox,"h4",title);
      const branches:HTMLElement[] = [];
      const root = add(rulesBox,"ul","");
      list.forEach((rule,i)=>{
        let parent = root;
        if (rule.parent!==null) {
          const row = branches[rule.parent]!;
          parent = row.querySelector("ul") ?? add(row,"ul","");
        }
        const row = add(parent,"li",""), label = add(row,"label","");
        const box = document.createElement("input");
        box.type = "checkbox";
        box.onchange = () => toggle(section,i);
        label.append(box,rule.name || "(no name)");
        if (!rule.enabled) add(label,"small"," switched off");
        boxes[section].push(box);
        branches.push(row);
      });
    }
    if (!rulesBox.childElementCount) add(rulesBox,"p","This profile has no saved triggers, aliases, timers, keys, scripts or buttons yet.");
  }
  function files() {
    const list = get("file-list");
    list.replaceChildren();
    assets.forEach((file,i)=>{
      const row = add(list,"li",file.name+" "), remove = add(row,"button","Remove") as HTMLButtonElement;
      remove.type = "button";
      remove.setAttribute("aria-label","Remove "+file.name);
      remove.onclick = () => { assets.splice(i,1); files(); };
    });
    count();
  }
  function step(reviewing:boolean) {
    get("choose").hidden = reviewing;
    get("check").hidden = !reviewing;
    button("review").hidden = reviewing;
    button("back").hidden = button("save").hidden = !reviewing;
    button("download").hidden = true;
    agree.closest("label")!.hidden = !reviewing;
    button("replace").hidden = true;
    agree.checked = false;
    button("save").disabled = true;
    made = undefined;
    say("");
  }
  function show() {
    const list = get("contents");
    list.replaceChildren();
    let warnings = 0;
    for (const [section,title] of sections) for (const i of chosen(section)) {
      const rule = rules[section][i]!;
      const text = [rule.source.trim(), typeof rule.data==="string" ? rule.data : JSON.stringify(rule.data,null,1),
        rule.options && Object.keys(rule.options).length ? JSON.stringify(rule.options,null,1) : ""];
      const item = add(list,"details","") as HTMLDetailsElement, head = add(item,"summary",title+": "+(rule.name || "(no name)"));
      if (PRIVATE.test([rule.name,...text].join("\n"))) {
        warnings++;
        item.open = true;
        add(head,"b"," Check this one");
      }
      if (rule.data!==null && text[1]) {
        add(item,"span",section==="triggers" || section==="aliases" ? "Reacts to" : "Settings");
        add(item,"pre",text[1]);
      }
      if (text[2]) {
        add(item,"span","Options");
        add(item,"pre",text[2]);
      }
      if (text[0]) {
        add(item,"span","Script");
        add(item,"pre",text[0]);
      }
    }
    const icon = input("icon").files?.[0];
    for (const file of icon ? [icon,...assets] : assets) {
      add(list,"p",(file===icon ? "Icon: " : "File: ")+file.name+" ("+Math.ceil(file.size/1024)+" KB)");
    }
    get("flagged").textContent = warnings ? warnings===1 ?
      "One item mentions a password, login or similar word. It is open below." :
      warnings+" items mention a password, login or similar word. They are open below." : "";
  }
  function part(file:File) {
    return {name:file.name,size:file.size};
  }
  async function save(replace:boolean) {
    if (busy || !agree.checked) return;
    const id = ++request;
    busy = true;
    get("content").inert = true;
    button("save").disabled = button("replace").disabled = true;
    say("Saving…");
    try {
      const icon = input("icon").files?.[0];
      const text = (key:string) => (get(key) as HTMLInputElement|HTMLTextAreaElement).value;
      const spec = new TextEncoder().encode(JSON.stringify({revision,replace,name:text("name"),title:text("package-title"),
        version:text("version"),author:text("author"),description:text("description"),
        rules:Object.fromEntries(sections.map(([section])=>[section,chosen(section)])),
        icon:icon ? part(icon) : null,files:assets.map(part)}));
      const size = new DataView(new ArrayBuffer(4));
      size.setUint32(0,spec.length,true);
      const response = await fetch("/package-export?"+new URLSearchParams({generation:String(generation)}),{
        method:"POST",headers:{...auth,"Content-Type":"application/octet-stream"},
        body:new Blob([size.buffer,spec,...(icon ? [icon] : []),...assets]),signal:AbortSignal.timeout(330000)});
      if (!response.ok) throw Error(await response.text() || "The package could not be saved.");
      const reply:{exists?:string; path:string; file:string; notes:string[]; archive:string} = await response.json();
      if (id!==request) return;
      if (reply.exists) {
        say(`You already made a package called “${reply.exists}”. Replace it?`,true);
        button("replace").hidden = false;
        return;
      }
      made = reply;
      button("replace").hidden = button("save").hidden = true;
      agree.closest("label")!.hidden = true;
      button("download").hidden = false;
      say(["Saved as "+reply.path,...reply.notes].join("\n"));
    } catch (error) {
      if (id===request) say(error instanceof Error ? error.message : "The package could not be saved.",true);
    } finally {
      if (id===request) {
        busy = false;
        get("content").inert = false;
        button("save").disabled = button("replace").disabled = false;
        (made ? button("download") : button("replace").hidden ? button("save") : button("back")).focus();
      }
    }
  }
  export async function start(profile:number) {
    if (dialog.open) return;
    generation = profile;
    const id = ++request;
    busy = false;
    get("content").inert = false;
    (get("form") as HTMLFormElement).reset();
    assets = [];
    rules = {triggers:[],aliases:[],timers:[],keys:[],scripts:[],buttons:[]};
    tree();
    files();
    step(false);
    dialog.showModal();
    say("Loading your rules…");
    try {
      const response = await fetch("/automation",{method:"POST",headers:{...auth,"Content-Type":"application/json"},
        body:JSON.stringify({generation}),signal:AbortSignal.timeout(30000)});
      if (!response.ok) throw Error(await response.text());
      const view:{revision:string; data:Partial<Record<Section,Rule[]>>} = await response.json();
      if (id!==request) return;
      revision = view.revision;
      for (const [section] of sections) rules[section] = view.data[section] ?? [];
      tree();
      count();
      say("");
    } catch {
      if (id===request) say("Your rules could not be loaded. Close this window and try again.",true);
    }
  }
  export function update(enabled:boolean, transient=false) {
    if (dialog.open && !enabled && !transient) dialog.close();
  }
  input("name").oninput = count;
  button("add").onclick = () => input("files").click();
  input("files").onchange = () => {
    for (const file of input("files").files ?? []) {
      assets = [...assets.filter(other=>other.name!==file.name),file];
    }
    input("files").value = "";
    files();
  };
  button("review").onclick = () => {
    const icon = input("icon").files?.[0];
    if ([...assets,...(icon ? [icon] : [])].reduce((sum,file)=>sum+file.size,0)>LIMIT) {
      return say("Choose at most 48 MiB of files.",true);
    }
    step(true);
    show();
    get("check").scrollTop = 0;
    button("back").focus();
  };
  (get("form") as HTMLFormElement).onsubmit = event => {
    event.preventDefault();
    if (!button("review").disabled && !get("choose").hidden) button("review").click();
  };
  button("back").onclick = () => { step(false); count(); input("name").focus(); };
  agree.onchange = () => { button("save").disabled = busy || !agree.checked; };
  button("save").onclick = () => void save(false);
  button("replace").onclick = () => void save(true);
  button("download").onclick = () => {
    if (!made) return;
    const bytes = Uint8Array.from(atob(made.archive),c=>c.charCodeAt(0));
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([bytes],{type:"application/zip"}));
    link.download = made.file;
    link.click();
    setTimeout(()=>URL.revokeObjectURL(link.href),60000);
  };
  button("close").onclick = () => dialog.close();
  dialog.onclose = () => {
    if (dialog.open) return;
    request++;
    made = undefined;
    assets = [];
  };
}
