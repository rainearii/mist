// A tiny game that lets the player edit its files with GMCP Client.Edit, as docs/game-editing.md
// describes. For trying it out, and as an example: node tools/edit-game.mjs [port]
// The files are only in memory. Anybody who can connect may edit them, so it listens on this computer alone.
import net from "node:net";
import { createHash, randomUUID } from "node:crypto";
import { pathToFileURL } from "node:url";

const IAC = 255, SB = 250, SE = 240, WILL = 251, GMCP = 201;
/** The longest text in one message to the client, and the longest message this game takes. */
const PART = 30_000, MESSAGE = 8000;

export const files = () => new Map(Object.entries({
  "/hall/greeting.txt": {text:"Welcome to the hall.\nMind the step."},
  "/hall/door.lua": {text:"local open = false\nfunction knock()\n  open = true\nend\n"},
  "/hall/rules.txt": {text:"Be kind.",readonly:true},
  "/hall/rooms/attic.c": {text:"inherit \"/std/room\";\n\nvoid create() {\n  set_short(\"The attic\"); // dusty\n  set_exit(\"down\", \"/hall/rooms/cellar.c\");\n}\n"},
  "/hall/rooms/cellar.c": {text:"inherit \"/std/room\";\n"},
  "/hall/secret/plan.txt": {text:"Nobody may read this.",hidden:true},
  "/hall/book.txt": {text:Array.from({length:4000},(_,i) => `Page ${i+1}: “Once upon a time…”`).join("\n")},
}));
const HOME = "/hall";
/** A path from the player, without "..", "~" and doubled slashes. It always begins at the top. */
export function resolve(path) {
  const parts = [];
  for (const part of path.replace(/^~(?=\/|$)/,HOME).split("/")) {
    if (part === "..") parts.pop();
    else if (part && part !== ".") parts.push(part);
  }
  return "/"+parts.join("/");
}
const version = text => createHash("sha256").update(text).digest("hex").slice(0,16);

/** What is wrong with a text, or undefined. A real game would load the file here. */
function check(name,text) {
  const line = text.split("\n").findIndex(line => name.endsWith(".lua") && line.includes("eror"));
  return line < 0 ? undefined : {message:`Line ${line+1}: unknown word "eror"`,line:line+1,column:text.split("\n")[line].indexOf("eror")+1};
}

export function play(socket,all = files(),log = () => {}) {
  /** What this connection has open: the id it was given, and the file behind it. It ends with the connection. */
  const open = new Map();
  let input = [], ready = false;
  const say = text => socket.write(text.replaceAll("\n","\r\n")+"\r\n");
  const send = (message,body) => socket.write(Buffer.concat([Buffer.from([IAC,SB,GMCP]),
    Buffer.from(`Client.Edit.${message} ${JSON.stringify(body)}`),Buffer.from([IAC,SE])]));

  function edit(name,{line,create} = {}) {
    const file = all.get(name);
    if (!file && !create) return say("There is no such file. Try: list");
    if (!ready) return say("Your client cannot edit files.");
    const id = [...open].find(([,one]) => one.name === name)?.[0] ?? randomUUID(), text = file?.text ?? "";
    const actions = name.endsWith(".lua") ? [{name:"load",label:"Load",confirm:"Load it into the game for everybody?"}] : [];
    open.set(id,{name,actions:actions.map(action => action.name)});
    // Cut between characters: half an emoji is not valid JSON.
    const pieces = text.match(new RegExp(`.{1,${PART}}`,"gsu")) ?? [""], parts = pieces.length;
    for (let part = 1; part <= parts; part++) send("Open",{
      id,...(part === 1 ? {title:name,version:version(text),readonly:!!file?.readonly,max:200_000,message:MESSAGE,
        ...(file ? {} : {new:true}),...(line ? {line} : {}),
        ...(actions.length ? {actions} : {})} : {}),
      ...(parts > 1 ? {part,parts} : {}),text:pieces[part-1]});
  }
  /** The client asks for a folder or a file by its path. */
  function get(body) {
    const path = resolve(String(body.path ?? "")), file = all.get(path), inside = path === "/" ? "/" : path+"/";
    const below = [...all].filter(([name,file]) => name.startsWith(inside) && !file.hidden).map(([name]) => name.slice(inside.length));
    // A real game checks here whether this player may read exactly this folder or file. The answer
    // for a hidden one is that for one that is not there, so that nobody can look for names.
    if (below.length || path === "/") return send("Folder",{path,entries:[...new Set(below.map(name => name.replace(/\/.*/,"/")))]});
    if (file && !file.hidden) return edit(path,{line:body.line});
    // Here every player may make files in the hall, but no new folders.
    const allowed = !file && /^\/hall\/(?:rooms\/)?[\w.-]{1,40}$/.test(path);
    if (body.create === true && allowed) return edit(path,{create:true});
    send("Error",{path,message:`${path} does not exist.`,missing:allowed});
  }
  /** Something the game can do with a file, as it is on the game. */
  function act(one,body) {
    const file = all.get(one.name);
    // Only what was offered for this file. A real game checks here again whether this player may do it.
    if (!one.actions.includes(body.action) || !file) return send("Done",{id:body.id,message:"That is not possible."});
    say(`${one.name} is loaded.`);
    send("Done",{id:body.id,message:"Loaded"});
  }
  function save(one,body) {
    const part = body.part ?? 1, parts = body.parts ?? 1;
    if (part === 1) one.save = {text:"",next:1,version:body.version,overwrite:body.overwrite === true};
    if (one.save?.next !== part) return;
    one.save.text += body.text;
    one.save.next++;
    if (one.save.text.length > 200_000) return void (one.save = undefined, send("Error",{id:body.id,message:"Too long"}));
    if (part < parts) return;
    const {text,version:began,overwrite} = one.save, file = all.get(one.name) ?? {text:""};
    one.save = undefined;
    // A real game checks here again whether this player may write the file.
    if (file.readonly) return send("Error",{id:body.id,message:"You may not change this file."});
    if (!overwrite && began !== version(file.text)) return send("Error",{id:body.id,conflict:true});
    const problem = check(one.name,text);
    if (problem) return send("Error",{id:body.id,...problem});
    file.text = text;
    all.set(one.name,file);
    send("Saved",{id:body.id,version:version(text)});
    say(`${one.name} is saved.`);
  }
  function gmcp(data) {
    const [name] = data.split(" ",1), message = name.toLowerCase();
    let body;
    try { body = JSON.parse(data.slice(name.length)); } catch { return; }
    if (!body || typeof body !== "object") return;
    log(name,body);
    if (message === "core.supports.set") {
      ready = body.some(one => /^client\.edit( |$)/i.test(one));
      // Only for players who may look at files. Without this message there is no list of folders.
      if (ready) send("Offer",{folder:HOME});
    }
    if (message === "client.edit.get") return get(body);
    // For an open text only its id counts.
    const one = open.get(body.id);
    if (!one) return message === "client.edit.save" && send("Error",{id:body.id,message:"This text is no longer open."});
    if (message === "client.edit.save") save(one,body);
    if (message === "client.edit.do") act(one,body);
    if (message === "client.edit.close") open.delete(body.id);
  }
  function command(line) {
    const [verb,name] = line.trim().split(/\s+/);
    if (verb === "list") say([...all].filter(([,file]) => !file.hidden).map(([name,file]) => name+(file.readonly ? " (read only)" : "")).join("\n"));
    // An exact link, as from "ls --hyperlink" in a terminal: for names that the client would not know for files.
    else if (verb === "links") say([...all].filter(([,file]) => !file.hidden).map(([name]) => `\x1b]8;;file://${encodeURI(name)}\x1b\\${name.split("/").pop().split(".")[0]}\x1b]8;;\x1b\\`).join("  "));
    else if (verb === "edit" && name) edit(resolve(name));
    else if (verb === "change" && all.has(name)) {
      all.get(name).text += "\nAnother player was here.";
      say("Somebody else changes "+name+".");
    } else if (verb) say("Commands: list, links, edit FILE, change FILE (as if somebody else did)");
  }

  socket.on("error",() => {});
  socket.on("data",chunk => {
    for (const byte of chunk) input.push(byte);
    for (let at; input.length;) {
      if (input[0] !== IAC) {
        // A command goes up to the end of its line, or up to the next telnet sequence.
        const end = input.indexOf(10), telnet = input.indexOf(IAC);
        if (end < 0 || telnet >= 0 && telnet < end) { if (telnet < 0) return; input.splice(0,telnet); continue; }
        command(Buffer.from(input.splice(0,end+1)).toString());
      } else if (input[1] === SB) {
        for (at = 3; at < input.length && !(input[at] === IAC && input[at+1] === SE); at++);
        if (at >= input.length) { if (input.length > 2*MESSAGE) socket.destroy(); return; }
        const whole = input.splice(0,at+2);
        if (whole[2] === GMCP) gmcp(Buffer.from(whole.slice(3,-2)).toString());
      } else {
        if (input.length < 3) return;
        input.splice(0,input[1] >= WILL ? 3 : 2);
      }
    }
  });
  socket.write(Buffer.from([IAC,WILL,GMCP]));
  say("Welcome! Commands: list, links, edit FILE, change FILE (as if somebody else did)");
  return {send,open,edit,say};
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const port = Number(process.argv[2] ?? 4000), all = files();
  net.createServer(socket => play(socket,all)).listen(port,"127.0.0.1",() => console.log(`Connect to localhost, port ${port}`));
}
