"use strict";
// The rule editor: aliases, triggers, timers, keys, buttons, scripts and variables.
// The launcher window and the live console page both use it, through the
// functions returned at the end.
//
// In order: item types, Lua colouring, MUSHclient and Mudlet import, then `open`, which
// holds one editor: draft and search, move and copy, import, the rule tree,
// the Lua editor, trigger parts, shortcuts, variables, load and save.
// State in `open`: `data` is the draft, `revision` the version it was loaded
// from, plus `dirty`, `saving` and the `selected` item.
//
// Work on the versioned definitions only. The host validates and writes them.
// No source, names, paths or diagnostics from the file are interpreted as markup.
// Both pages load this file, so this is here for every dialog that asks before it closes.
// A browser lets a page keep a dialog open for one Escape. The next one in a row closes
// the dialog and drops its changes, so take each Escape before the browser does.
document.addEventListener("keydown",event => {
  const from = event.target;
  if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
  const dialog = from === document.body ? [...document.querySelectorAll("dialog:modal")].at(-1) : from.closest?.("dialog[open]");
  // Escape empties a search field first.
  if (!dialog?.oncancel || (from.type === "search" && from.value)) return;
  event.preventDefault();
  if (!event.repeat && dialog.dispatchEvent(new Event("cancel",{cancelable:true}))) dialog.close();
});
window.AutomationEditor = (() => {
  const types = {
    aliases: ["Aliases", "alias", () => "^my alias$", () => null],
    triggers: ["Triggers", "trigger", () => [{substring:""}], () => []],
    timers: ["Timers", "timer", () => 1000, () => null],
    keys: ["Keys", "key", () => [0x01000031, 0], () => [-1, 0]],
    scripts: ["Scripts", "script", () => null, () => null],
    buttons: ["Buttons", "button", () => buttonData(false), () => buttonData(true)],
  };
  // A group is a button bar at the top level and a menu inside a bar.
  function buttonData(group) {
    return {group,location:0,vertical:false,columns:1,offset:0,rotation:0,toggle:false,down:"",up:"",css:"",icon:""};
  }
  function group(type, item) {
    if (type === "buttons") return item.data.group;
    if (type === "scripts") return !item.source;
    if (type === "triggers") return !item.data.length;
    if (type === "keys") return item.data[0] === -1;
    return item.data === null;
  }

  function node(tag, text) {
    const result = document.createElement(tag);
    if (text !== undefined) result.textContent = text;
    return result;
  }
  const keywords = new Set("and break do else elseif end false for function if in local nil not or repeat return then true until while".split(" "));
  // Keep the native textarea for undo, selection, IME and screen readers.
  // Token spans are inert text. They never participate in saved source.
  // Share the syntax pass so a declaration inside a quoted example or
  // long comment never enters the current textarea's suggestion list.
  const draftSyntax = new WeakMap();
  // Scan only the prefix up to the caret, with strings and comments masked
  // by luaLines. Track lexical blocks even in a half-written draft. These
  // hints don't try to evaluate expressions or resolve runtime globals.
  function luaDeclarations(code) {
    const scopes = [new Set()];
    const loops = [];
    function add(name) {
      if (name && name.length <= 80 && !keywords.has(name)) scopes.at(-1).add(name);
    }
    function pop() {
      if (scopes.length > 1) scopes.pop();
    }
    const declarations = /\b(local|for)\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)/y;
    const header = /function\b\s*([A-Za-z_]\w*(?:\s*[.:]\s*[A-Za-z_]\w*)*)?\s*\(([\w,\s]*)(?:\.\.\.)?\)/y;
    const tokens = /\b[A-Za-z_]\w*|[\n;{}]|[^\s]/g;
    let token, statement = true, tables = 0, untilDepth = 0;
    while ((token = tokens.exec(code))) {
      const word = token[0];
      const first = statement;
      statement = word === "\n" || word === ";";
      if (statement) {
        // A repeat block's locals remain visible in its until condition.
        if (untilDepth && scopes.length === untilDepth) {
          pop();
          untilDepth = 0;
        }
      } else if (word === "local" || word === "for") {
        declarations.lastIndex = token.index;
        const match = declarations.exec(code);
        if (!match || match[2] === "function") continue;
        const list = match[2].match(/[A-Za-z_]\w*/g);
        if (word === "for") loops.push({depth:scopes.length,list});
        else list.forEach(add);
        tokens.lastIndex = declarations.lastIndex;
      } else if (word === "function") {
        header.lastIndex = token.index;
        const match = header.exec(code);
        if (!match) continue;
        const [,name,params] = match;
        if (name && !/[.:]/.test(name)) add(name);
        scopes.push(new Set());
        if (name?.includes(":")) add("self");
        params.match(/[A-Za-z_]\w*/g)?.forEach(add);
        tokens.lastIndex = header.lastIndex;
      } else if (word === "do") {
        const loop = loops.at(-1)?.depth === scopes.length ? loops.pop() : null;
        scopes.push(new Set());
        loop?.list.forEach(add);
      } else if (word === "then" || word === "repeat") scopes.push(new Set());
      else if (word === "else" || word === "elseif") {
        pop();
        if (word === "else") scopes.push(new Set());
      } else if (word === "end") pop();
      else if (word === "until") untilDepth = scopes.length;
      else if (word === "{") tables++;
      else if (word === "}") tables = Math.max(0,tables-1);
      else if (first && !tables && /^[A-Za-z_]/.test(word) && /^\s*=(?!=)/.test(code.slice(tokens.lastIndex))) add(word);
    }
    const names = new Set();
    for (const scope of scopes) scope.forEach(addName=>names.add(addName));
    return names;
  }
  // Colour Lua source and pair its brackets while it is being typed.
  function luaLines(text, source) {
    const codeParts = [], excluded = [], long = [];
    let lineStart = 0;
    const lines = document.createDocumentFragment();
    const token = /--|\[=*\[|["']|[a-zA-Z_]\w*|0[xX][\da-fA-F]+|(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?/g;
    let longEnd = "", longClass = "", quote = "", spans = 0, number = 0;
    for (const line of text.split("\n")) {
      const row = node("div"); row.dataset.line = ++number;
      const code = node("div");
      row.append(code);
      lines.append(row);
      let pos = 0;
      function paint(end, kind) {
        if (end > pos) {
          // Preserve exact ranges for literal search, including whitespace
          // and # characters that also occur in the masked text.
          if (kind === "string" || kind === "comment") excluded.push(lineStart+pos,lineStart+end);
          // Keep offsets identical to the textarea for bracket navigation.
          codeParts.push(kind === "string" ? "#".repeat(end-pos) : kind === "comment" ? " ".repeat(end-pos) : line.slice(pos,end));
          if (kind) {
            const span = node("span", line.slice(pos,end));
            span.className = "lua-" + kind;
            code.append(span);
          } else code.append(line.slice(pos,end));
          spans++;
        }
        pos = end;
      }
      while (pos < line.length) {
        if (spans > 30000) return null;
        if (longEnd) {
          const end = line.indexOf(longEnd,pos);
          paint(end < 0 ? line.length : end + longEnd.length,longClass);
          if (end >= 0) {
            if (longClass === "string") long.push(lineStart+pos);
            longEnd = "";
          }
          continue;
        }
        let start = pos;
        if (!quote) {
          token.lastIndex = pos;
          const hit = token.exec(line);
          if (!hit) { paint(line.length); break; }
          paint(hit.index);
          const word = hit[0];
          start = token.lastIndex;
          if (word === "--" || word[0] === "[") {
            const bracket = word === "--" ? /^\[=*\[/.exec(line.slice(start))?.[0] : word;
            if (!bracket) { paint(line.length,"comment"); break; }
            longClass = word === "--" ? "comment" : "string";
            if (longClass === "string") long.push(lineStart+hit.index);
            longEnd = "]" + "=".repeat(bracket.length-2) + "]";
            paint(start + (word === "--" ? bracket.length : 0),longClass);
            continue;
          }
          if (word === "'" || word === '"') quote = word;
          else {
            const kind = keywords.has(word) ? "keyword" : /^[.\d]/.test(word) ? "number" :
              /^\s*\(/.test(line.slice(start)) ? "call" : "";
            paint(start,kind);
            continue;
          }
        }
        let end = start;
        while (end < line.length) {
          const c = line[end++];
          if (c === "\\") end++;
          else if (c === quote) break;
        }
        if (end <= line.length) quote = "";
        paint(Math.min(end,line.length),"string");
      }
      if (!line) { code.append("\u200b"); quote = ""; }
      codeParts.push("\n");
      lineStart += line.length + 1;
    }
    const code = codeParts.join("");
    // `long` has the start and the end of each long string.
    draftSyntax.set(source,{code,excluded,long});
    return lines;
  }

  // Bound DOM work for very large generated scripts. Editing stays available.
  function paintLua(source, layer) {
    const text = source.value;
    draftSyntax.delete(source);
    const lines = text.length <= 250000 && text.split("\n",10001).length <= 10000 && !/.{10001}/.test(text) && luaLines(text, source);
    layer.replaceChildren();
    if (lines) layer.append(lines);
    return !!lines;
  }
  function decorateSource(source) {
    const shell = node("div"), layer = node("div");
    shell.className = "ae-code";
    layer.className = "ae-lines";
    layer.setAttribute("aria-hidden","true");
    source.before(shell);
    shell.append(layer,source);
    function sync() {
      layer.scrollTop = source.scrollTop;
      layer.style.setProperty("--ae-shift",-source.scrollLeft+"px");
    }
    function size() {
      layer.style.width = source.clientWidth+"px";
      layer.style.height = source.clientHeight+"px";
      sync();
    }
    function render() {
      shell.classList.toggle("ae-painted",paintLua(source,layer));
      size();
    }
    source.addEventListener("input",render);
    source.addEventListener("scroll",sync);
    const observer = new ResizeObserver(size);
    observer.observe(source);
    render();
    return () => observer.disconnect();
  }

  // Writing Lua, in the editor here and in the notepad. Each page part says how with a host:
  //   put(from,to,block,left,right,direction)  one undoable edit, and then the selection
  //   tell(words,error)     a message
  //   layer()               the coloured lines behind the source, if there are any
  //   blocked()             no help now, for example while a password is asked for
  //   bracket               the source has a shortcut for the matching bracket
  const luaHosts = new WeakMap();
  let putting = false;
  function putLua(source,...edit) {
    putting = true;
    try { luaHosts.get(source).put(...edit); }
    finally { putting = false; }
  }
  function scrollToOffset(source,start) {
    // An unfocused textarea does not reliably scroll to a selection.
    // Measure the caret in a plain-text mirror with the same wrapping.
    const css = getComputedStyle(source);
    const mirror = node("div"), marker = node("span", source.value[start] || " ");
    Object.assign(mirror.style, {
      position:"fixed", visibility:"hidden", pointerEvents:"none", left:"0", top:"0",
      width:source.clientWidth+"px", boxSizing:"border-box", padding:css.padding,
      whiteSpace:css.whiteSpace, overflowWrap:css.overflowWrap, wordBreak:css.wordBreak,
      font:css.font, lineHeight:css.lineHeight, tabSize:css.tabSize, letterSpacing:css.letterSpacing
    });
    mirror.append(source.value.slice(0,start), marker, source.value.slice(start+1));
    (source.closest("dialog") ?? document.body).append(mirror);
    source.scrollTop = marker.offsetTop - source.clientHeight / 2;
    source.scrollLeft = marker.offsetLeft - source.clientWidth / 2;
    mirror.remove();
  }
  // Where a place in the source is on the screen, from the coloured lines.
  function luaSpot(source,offset) {
    const before = source.value.slice(0,offset);
    const row = luaHosts.get(source).layer()?.children[before.split("\n").length-1];
    if (!row?.getClientRects().length) return null;
    const texts = document.createTreeWalker(row,NodeFilter.SHOW_TEXT);
    let column = offset-before.lastIndexOf("\n")-1;
    while (texts.nextNode()) {
      const text = texts.currentNode;
      if (column <= text.length) {
        const range = document.createRange();
        range.setStart(text,column);
        return range.getBoundingClientRect();
      }
      column -= text.length;
    }
    return null;
  }
  // Scrolls only if the place is out of sight.
  function revealOffset(source,offset) {
    const at = luaSpot(source,offset);
    if (!at) return scrollToOffset(source,offset);
    const box = source.getBoundingClientRect(), bottom = box.top+source.clientHeight, right = box.left+source.clientWidth;
    if (at.top < box.top+4) source.scrollTop -= box.top+4-at.top;
    else if (at.bottom > bottom-4) source.scrollTop += at.bottom-bottom+4;
    if (at.left < box.left+4) source.scrollLeft -= box.left+40-at.left;
    else if (at.left > right-12) source.scrollLeft += at.left-right+40;
  }
  function jumpBracket(source) {
    const message = luaHosts.get(source).tell;
    const syntax = draftSyntax.get(source);
    if (!syntax) return message("Bracket matching unavailable in large drafts.");
    const {code} = syntax;
    const open = "([{", close = ")]}";
    let at = source.selectionStart;
    if (!(open+close).includes(code[at])) at--;
    const forward = open.includes(code[at]);
    if (!forward && !close.includes(code[at])) return message("Place the caret beside a Lua bracket.");
    const [push,pop] = forward ? [open,close] : [close,open];
    const stack = [];
    for (let i=at; i>=0 && i<code.length; i+=forward ? 1 : -1) {
      const next = push.indexOf(code[i]);
      if (next>=0) stack.push(next);
      else if (pop.includes(code[i])) {
        if (stack.pop()!==pop.indexOf(code[i])) break;
        if (!stack.length) {
          source.setSelectionRange(i,i+1);
          scrollToOffset(source,i);
          return message("Matching bracket on line "+code.slice(0,i).split("\n").length);
        }
      }
    }
    message("No matching bracket.");
  }
  // Only touch the lines reached by the selection. A trailing newline
  // belongs to the preceding line.
  function editLines(source,command) {
    const host = luaHosts.get(source);
    const {value,selectionStart:a,selectionEnd:b,selectionDirection:direction} = source;
    const start = a ? value.lastIndexOf("\n",a-1)+1 : 0;
    const newline = value.indexOf("\n",b>a ? b-1 : b);
    const end = newline<0 ? value.length : newline;
    const text = value.slice(start,end);
    source.focus({preventScroll:true});
    if (command==="bracket") return jumpBracket(source);
    function replace(from,to,block,left,right) {
      if (value.length+block.length-(to-from)>8*1024*1024) return host.tell("Result too large",true);
      if (block===value.slice(from,to)) return source.setSelectionRange(left,right,direction);
      putLua(source,from,to,block,left,right,direction);
    }
    if (command==="deleteLines") {
      const from = end===value.length && start ? start-1 : start;
      return replace(from,Math.min(end+1,value.length),"",from,from);
    }
    if (command==="above" || command==="below") {
      const above = command==="above";
      const at = above ? start : end;
      const indent = /^[ \t]*/.exec(above ? text : text.slice(text.lastIndexOf("\n")+1))[0];
      const caret = at+indent.length+(above ? 0 : 1);
      return replace(at,at,above ? indent+"\n" : "\n"+indent,caret,caret);
    }
    if (command==="copyUp" || command==="copyDown") {
      const shift = command==="copyUp" ? 0 : text.length+1;
      return replace(start,end,text+"\n"+text,a+shift,b+shift);
    }
    if (command==="moveUp") {
      if (!start) return;
      const previous = start>1 ? value.lastIndexOf("\n",start-2)+1 : 0;
      const shift = start-previous;
      return replace(previous,end,text+"\n"+value.slice(previous,start-1),a-shift,b-shift);
    }
    if (command==="moveDown") {
      if (end===value.length) return;
      const next = value.indexOf("\n",end+1);
      const after = next<0 ? value.length : next;
      const shift = after-end;
      return replace(start,after,value.slice(end+1,after)+"\n"+text,a+shift,Math.min(value.length,b+shift));
    }
    const lines = text.split("\n");
    const uncomment = command==="comment" && lines.every(line=>!line.trim() || /^[ \t]*--/.test(line));
    let offset=start, left=a, right=b;
    for (let i=0;i<lines.length;i++) {
      const line=lines[i];
      let remove=0, insert="", at=0;
      if (command==="indent") insert="  ";
      else if (command==="outdent") remove=/^(?:\t| {1,2})/.exec(line)?.[0].length ?? 0;
      else if (line.trim() || lines.length===1) {
        at=line.search(/[^ \t]|$/);
        if (uncomment && line.trim()) remove=line.startsWith("-- ",at) ? 3 : 2;
        else insert="-- ";
      }
      const shift = pos => pos < offset+at ? 0 : insert.length-Math.min(remove,pos-offset-at);
      left+=shift(a);
      right+=shift(b);
      lines[i]=line.slice(0,at)+insert+line.slice(at+remove);
      offset+=line.length+1;
    }
    replace(start,end,lines.join("\n"),left,right);
  }
  // The blocks and brackets that are open at the end of the code: where the line of each begins to count.
  function luaOpen(code) {
    const open = [], heads = [];
    for (const {0:word,index} of code.matchAll(/[A-Za-z_]\w*|[()[\]{}]/g)) {
      if (word==="if" || word==="while" || word==="for") heads.push(index);
      else if (word==="function" || word==="repeat" || "([{".includes(word)) open.push(index);
      else if (word==="then" || word==="do") open.push(heads.pop() ?? index);
      else if (word==="elseif") heads.push(open.pop() ?? index);
      else if (word==="else") open.push(open.pop() ?? index);
      else if (word==="end" || word==="until" || ")]}".includes(word)) open.pop();
    }
    return open;
  }
  const lineAt = (text,offset) => offset ? text.lastIndexOf("\n",offset-1)+1 : 0;
  const indentAt = (text,offset) => /^[ \t]*/.exec(text.slice(lineAt(text,offset)))[0];
  // The text and number of spaces to begin a new line with. Null inside a long string, where spaces count.
  function luaIndent(source,at) {
    const text = source.value, syntax = draftSyntax.get(source), start = lineAt(text,at);
    const indent = indentAt(text,at).slice(0,at-start);
    if (!syntax) return indent;
    const {long} = syntax;
    for (let i=0; i<long.length; i+=2) if (long[i] < at && at < (long[i+1] ?? Infinity)) return null;
    const closes = /^[ \t]*(?:[)\]}]|(?:end|else|elseif|until)\b)/.test(syntax.code.slice(at).split("\n",1)[0]);
    if (closes || !luaOpen(syntax.code.slice(start,at)).length) return indent;
    const outer = indentAt(text,luaOpen(syntax.code.slice(0,at)).at(-1) ?? at);
    return outer+(outer.includes("\t") || !outer && /^\t/m.test(text) ? "\t" : "  ");
  }
  function luaKeys(source,host) {
    luaHosts.set(source,host);
    const off = () => source.readOnly || source.disabled || host.blocked();
    source.addEventListener("keydown",event=>{
      if (event.defaultPrevented || event.isComposing || off()) return;
      let action;
      if (event.altKey && !event.ctrlKey && !event.metaKey &&
          (event.key==="ArrowUp" || event.key==="ArrowDown")) {
        action = (event.shiftKey ? "copy" : "move")+event.key.slice(5);
      } else if ((event.ctrlKey || event.metaKey) && !event.altKey) {
        if (event.key==="Enter") action = event.shiftKey ? "above" : "below";
        else if (!event.shiftKey) action = {"]":"indent","[":"outdent","/":"comment"}[event.key];
        else if (event.key.toLowerCase()==="k") action = "deleteLines";
        else if (event.code==="Backslash" && host.bracket) action = "bracket";
      }
      if (!action) return;
      event.preventDefault();
      editLines(source,action);
    });
    // A new line begins where its block does.
    source.addEventListener("beforeinput",event=>{
      if (event.inputType!=="insertLineBreak" || event.isComposing || !event.cancelable || off()) return;
      const {selectionStart:a,selectionEnd:b} = source, indent = luaIndent(source,a);
      if (!indent) return;
      event.preventDefault();
      const caret = a+1+indent.length;
      putLua(source,a,b,"\n"+indent,caret,caret);
      revealOffset(source,caret);
    });
    // `end` and the like move back to the line that they close, and forward again if they become a longer name.
    let moved;
    source.addEventListener("input",event=>{
      const last = moved;
      moved = null;
      if (putting) return;
      const at = source.selectionStart, text = source.value, syntax = draftSyntax.get(source);
      if (event.inputType!=="insertText" || event.isComposing || !syntax || off() || at!==source.selectionEnd) return;
      const start = lineAt(text,at);
      if (!/^[ \t]*(?:\n|$)/.test(text.slice(at))) return;
      const [,indent,word] = /^([ \t]*)([a-z]+\w*|[)\]}])$/.exec(syntax.code.slice(start,at)) ?? [];
      if (!word) return;
      if (last && last.start===start && indent===last.now && word.length===last.length+1) {
        if ("elseif".startsWith(word)) moved = {...last,length:word.length};
        else {
          putLua(source,start,start+indent.length,last.was,at+last.was.length-indent.length);
          return;
        }
      }
      if (!/^(?:end|else|elseif|until|[)\]}])$/.test(word)) return;
      const opener = luaOpen(syntax.code.slice(0,start)).at(-1);
      if (opener===undefined || "([{".includes(syntax.code[opener])!==")]}".includes(word)) return;
      const outer = indentAt(text,opener);
      if (outer.length >= indent.length || !indent.startsWith(outer)) return;
      const shift = indent.length-outer.length;
      putLua(source,start,start+indent.length,outer,at-shift);
      moved = {start,was:indent,now:outer,length:word.length};
    });
  }

  // The functions of Lua, and those that scripts get here. A test compares the list with a new session.
  const luaBase = ("assert collectgarbage dofile error gcinfo getfenv getmetatable ipairs load loadfile loadstring module newproxy "+
    "next pairs pcall print rawequal rawget rawset require select setfenv setmetatable tonumber tostring type "+
    "unpack xpcall").split(" ");
  const luaApi = ("PadHexNum RGB2Hex addAreaName addCmdLineBlacklist addCmdLineSuggestion addCommand addCommandLineMenuEvent "+
    "addCustomLine addFileWatch addMapEvent addMapMarker addMapMenu addMapPath addMouseEvent addRoom addSpecialExit "+
    "addSupportedTelnetOption addWordToDictionary adjustStopWatch alert ancestors announce ansi2decho ansi2string "+
    "appendBuffer appendCmdLine appendLog appendScript auditAreas bg calcFontSize cecho cecho2ansi cecho2decho "+
    "cecho2hecho cecho2html cecho2string cechoLink cechoPopup centerview cfeedTriggers checho cinsertLink "+
    "cinsertPopup cinsertText clearAreaUserData clearAreaUserDataItem clearCmdLine clearCmdLineBlacklist "+
    "clearCmdLineSuggestions clearEnvShader clearLabelAccessibleValue clearMapSelection clearMapUserData "+
    "clearMapUserDataItem clearProfileInformation clearRoomBorderColor clearRoomBorderThickness clearRoomUserData "+
    "clearRoomUserDataItem clearSpecialExits clearTextEdit clearUserWindow clearVisitedLinks clearWindow "+
    "closeAllLevels closeAllMapViews closeMapView closeMapWidget closeMudlet closeNeighbourChildren "+
    "closeNestChildren closeProfile closeUserWindow closestColor compare condenseMapLoad connectExitStub "+
    "connectFromGameLink connectToServer copy copy2decho copy2html createBuffer createButton createCommandLine "+
    "createConsole createGauge createLabel createMapImageLabel createMapLabel createMapView createMapper "+
    "createMiniConsole createRoomID createScrollBox createStopWatch createTextEdit creplace creplaceLine customHTTP "+
    "cut debugc decho decho2ansi decho2cecho decho2hecho decho2html decho2string dechoLink dechoPopup "+
    "deleteAllNamedEventHandlers deleteAllNamedTimers deleteAllNamedTriggers deleteArea deleteCommandLine "+
    "deleteFull deleteHTTP deleteLabel deleteLine deleteMap deleteMapLabel deleteMiniConsole deleteMultiline "+
    "deleteNamedEventHandler deleteNamedTimer deleteNamedTrigger deleteRoom deleteScrollBox deleteStopWatch "+
    "deleteTextEdit denyCurrentSend deselect dfeedTriggers dinsertLink dinsertPopup dinsertText disableAlias "+
    "disableClickthrough disableCommand disableCommandLine disableGaugeClickthrough disableHorizontalScrollBar "+
    "disableKey disableMapInfo disableModuleSync disableScript disableScrollBar disableScrolling disableTimeStamps "+
    "disableTimer disableTrigger disconnect display doNestEnter doNestLeave doNestScroll doNestShow downloadFile "+
    "dreplace dreplaceLine echo echoLink echoPopup echoUserWindow enableAlias enableClickthrough enableCommand "+
    "enableCommandLine enableGaugeClickthrough enableHorizontalScrollBar enableKey enableMapInfo enableModuleSync "+
    "enableScript enableScrollBar enableScrolling enableTimeStamps enableTimer enableTrigger escapeHtml exists "+
    "expandAlias exportAreaImage f feedTelnet feedTriggers fg findItems gagLine getAllAreaUserData "+
    "getAllMapUserData getAllRoomEntrances getAllRoomUserData getAreaChildren getAreaConnections getAreaExits "+
    "getAreaExploration getAreaGraph getAreaLook getAreaParent getAreaRooms getAreaRooms1 getAreaTable "+
    "getAreaTableSwap getAreaUserData getAvailableFonts getBackgroundColor getBgColor getBorderBottom "+
    "getBorderColor getBorderLeft getBorderRight getBorderSizes getBorderTop getButtonState getCharacterName "+
    "getClipboardText getCmdLine getCmdLinePlaceholder getCmdLineStyleSheet getCollisionLocationsInArea "+
    "getColorWildcard getColumnCount getColumnNumber getCommandSeparator getConfig getConnectionInfo "+
    "getConnectionTransport getConsoleBufferSize getCurrentLine getCustomEnvColorTable getCustomLines "+
    "getCustomLines1 getDictionaryWordList getDiscordDetail getDiscordLargeIcon getDiscordLargeIconText "+
    "getDiscordParty getDiscordSmallIcon getDiscordSmallIconText getDiscordState getDiscordTimeStamps getDoors "+
    "getEnvLook getEpoch getExitStubs getExitStubs1 getExitStubsNames getExitWeights getFgColor getFont getFontSize "+
    "getGridMode getHTMLformat getHTTP getHiddenMapMenuItems getHiddenRooms getImageSize getIrcChannels "+
    "getIrcConnectedHost getIrcNick getIrcServer getKeyCode getLabelAccessibleName getLabelAccessibleRole "+
    "getLabelAccessibleValue getLabelFormat getLabelLiveRegion getLabelSizeHint getLabelStyleSheet getLabelText "+
    "getLabelToolTip getLastLineNumber getLineCount getLineNumber getLineSilencing getLines "+
    "getMainCommandLineGeometry getMainConsoleWidth getMainWindowInfo getMainWindowSize getMapBackgroundColor "+
    "getMapEnvColor getMapEnvironmentKit getMapEnvironmentKits getMapEvents getMapInfo getMapLabel getMapLabels "+
    "getMapMenuPriority getMapMenus getMapMousePosition getMapRoomExitsColor getMapSelection getMapUserData "+
    "getMapViewIds getMapViewInfo getMapWidgetGeometry getMapWindowTitle getMapZoom getMediaListener getModuleInfo "+
    "getModulePath getModulePriority getModuleSync getModules getMouseEvents getMousePosition getMudletHomeDir "+
    "getMudletInfo getMudletVersion getNamedEventHandlers getNamedTimers getNamedTriggers getNetworkLatency "+
    "getNewIDManager getOS getPackageInfo getPackages getPath getPausedMusic getPausedSounds getPausedVideos "+
    "getPlayerRoom getPlayingMusic getPlayingSounds getPlayingVideos getProcessID getProcessMemoryUsage "+
    "getProfileInformation getProfileName getProfileStats getProfileTabNumber getProfiles getRGB getRoomArea "+
    "getRoomAreaName getRoomBorderColor getRoomBorderThickness getRoomChar getRoomCharColor getRoomCoordinates "+
    "getRoomEnv getRoomExits getRoomHashByID getRoomHidden getRoomIDbyHash getRoomLook getRoomName "+
    "getRoomNameOffset getRoomUserData getRoomUserDataKeys getRoomWeight getRooms getRoomsByPosition "+
    "getRoomsByPosition1 getRowCount getSaveCommandHistory getScript getScroll getScrollBarVisible getSelection "+
    "getServerEncoding getServerEncodingsList getSpecialExits getSpecialExitsSwap getStopWatchBrokenDownTime "+
    "getStopWatchTime getStopWatches getSubsystemMemoryStats getTextEditText getTextFormat getTime getTimestamp "+
    "getUserWindowSize getUserWindowStyleSheet getUserWindowTitle getWindowGeometry getWindowWrap "+
    "getWindowsCodepage gotoRoom hasExitLock hasFocus hasSpecialExitLock hecho hecho2ansi hecho2cecho hecho2decho "+
    "hecho2html hecho2string hechoLink hechoPopup hfeedTriggers hideGauge hideMapMenuItem hideToolBar hideWindow "+
    "highlightRoom hinsertLink hinsertPopup hinsertText holdingModifiers hreplace hreplaceLine insertHTML "+
    "insertLink insertPopup insertText installModule installPackage invokeFileDialog isActive isAncestorsActive "+
    "isAnsiBgColor isAnsiFgColor isPrompt json_to_value killAlias killAnonymousEventHandler killKey killMapInfo "+
    "killTimer killTrigger killtimeframe listAdd listPrint listRemove loadJsonMap loadMap loadMusicFile loadProfile "+
    "loadRawFile loadReplay loadSoundFile loadTranslations loadVars loadVideoFile loadWindowLayout lockExit "+
    "lockRoom lockSpecialExit lowerWindow mistChatAdd mistInsertText mistOpenText mistTextSaved mistVisionColors "+
    "moveCursor moveCursorDown moveCursorEnd moveCursorUp moveGauge moveMapMarker moveMapWidget moveWindow "+
    "mudletOlderThan openIRC openMapWidget openUrl openUserWindow openWebPage paste pasteWindow pauseMovie "+
    "pauseMusic pauseSounds pauseSpeedwalk pauseVideos permAlias permBeginOfLineStringTrigger permExactMatchTrigger "+
    "permGroup permKey permPromptTrigger permRegexTrigger permScript permSubstringTrigger permTimer phpTable "+
    "playMusicFile playSoundFile playVideoFile postHTTP prefix printCmdLine printDebug printError printTable "+
    "purgeMediaCache putHTTP raiseEvent raiseGlobalEvent raiseWindow receiveMSP reconnect "+
    "registerAnonymousEventHandler registerMapInfo registerNamedEventHandler registerNamedRegexTrigger "+
    "registerNamedTimer registerNamedTrigger reloadModule remainingNamedTimer remainingTime remember "+
    "removeCmdLineBlacklist removeCmdLineSuggestion removeCommand removeCommandLineMenuEvent removeCustomLine "+
    "removeFileWatch removeMapEvent removeMapMarker removeMapMenu removeMapPath removeMouseEvent removeSpecialExit "+
    "removeWordFromDictionary replace replaceAll replaceLine replaceWildcard resetAreaGraphLayout resetAreaLook "+
    "resetBackgroundImage resetCmdLineAction resetCmdLinePlaceholder resetDiscordData resetEnvLook resetFormat "+
    "resetGaugeToolTip resetLabelCursor resetLabelToolTip resetLinkStyle resetMainCommandLineGeometry "+
    "resetMapWindowTitle resetProfile resetProfileIcon resetRoomArea resetRoomLook resetStopWatch resetSvgRotation "+
    "resetSvgShear resetSvgTint resetSvgTransform resetUserWindowTitle resizeGauge resizeMapWidget resizeWindow "+
    "restartIrc resumeNamedEventHandler resumeNamedTimer resumeNamedTrigger resumeSpeedwalk roomExists roomLocked "+
    "saveJsonMap saveMap saveProfile saveVars saveWindowLayout scaleMovie scrollDown scrollTo scrollUp "+
    "scrollingActive searchAreaUserData searchRoom searchRoomUserData selectAll selectCaptureGroup "+
    "selectCmdLineText selectCurrentLine selectSection selectString send sendATCP sendAll sendCmdLine sendGMCP "+
    "sendIrc sendMSDP sendSocket sendTelnetChannel102 setActiveProfile setAdaptiveLayout setAppStyleSheet "+
    "setAreaGraphPosition setAreaLook setAreaName setAreaParent setAreaUserData setBackgroundColor "+
    "setBackgroundImage setBgColor setBold setBorderBottom setBorderColor setBorderLeft setBorderRight "+
    "setBorderSizes setBorderTop setButtonState setButtonStyleSheet setClipboardText setCmdLineAction "+
    "setCmdLinePlaceholder setCmdLineStyleSheet setCommandBackgroundColor setCommandChecked "+
    "setCommandForegroundColor setCommandIcon setCommandPinned setCommandPulse setCommandTooltip setConfig "+
    "setConsoleBufferSize setCustomEnvColor setDefaultAreaVisible setDiscordApplicationID setDiscordDetail "+
    "setDiscordElapsedStartTime setDiscordGame setDiscordGameUrl setDiscordLargeIcon setDiscordLargeIconText "+
    "setDiscordParty setDiscordRemainingEndTime setDiscordSmallIcon setDiscordSmallIconText setDiscordState setDoor "+
    "setEnvLook setEnvModel setEnvShader setExit setExitStub setExitWeight setExitWeightFilter setFgColor setFont "+
    "setFontSize setGauge setGaugeStyleSheet setGaugeText setGaugeToolTip setGaugeWindow setGridMode setHexBgColor "+
    "setHexFgColor setIrcChannels setIrcNick setIrcServer setItalics setLabelAccessibleName setLabelAccessibleRole "+
    "setLabelAccessibleValue setLabelClickCallback setLabelCursor setLabelCustomCursor setLabelDoubleClickCallback "+
    "setLabelLiveRegion setLabelMoveCallback setLabelOnEnter setLabelOnLeave setLabelReleaseCallback "+
    "setLabelStyleSheet setLabelToolTip setLabelWheelCallback setLink setLinkStyle setMainCommandLineGeometry "+
    "setMainWindowSize setMapBackgroundColor setMapEnvironmentKit setMapMenuPriority setMapPerspective "+
    "setMapRoomExitsColor setMapUserData setMapWindowTitle setMapZoom setMediaListener setMergeTables "+
    "setMiniConsoleFontSize setModuleInfo setModulePriority setMovie setMovieFrame setMovieSpeed setOverline "+
    "setPackageInfo setPopup setProfileIcon setProfileInformation setProfileStyleSheet setReverse setRoomArea "+
    "setRoomBorderColor setRoomBorderThickness setRoomChar setRoomCharColor setRoomCoordinates setRoomEnv "+
    "setRoomHidden setRoomIDbyHash setRoomLook setRoomModel setRoomName setRoomNameOffset setRoomNameVisible "+
    "setRoomUserData setRoomWeight setSaveCommandHistory setScript setServerEncoding setStopWatchName "+
    "setStopWatchPersistence setStrikeOut setSvgRotation setSvgShear setSvgTint setTextEditFont setTextEditFontSize "+
    "setTextEditPlaceholder setTextEditReadOnly setTextEditStyleSheet setTextEditTabMovesFocus setTextEditText "+
    "setTextFormat setTriggerStayOpen setUnderline setUserWindowStyleSheet setUserWindowTitle setWindow "+
    "setWindowWrap setWindowWrapHangingIndent setWindowWrapIndent shiftMapPerspective shms showAnsiColors "+
    "showCaptureGroups showColors showGauge showMapMenuItem showMultimatches showNotification showToolBar "+
    "showWindow silenceLine silenceText spairs spawn speedwalk speedwalktimer spellCheckWord spellSuggestWord "+
    "startLogging startMovie startStopWatch stopAllNamedEventHandlers stopAllNamedTimers stopAllNamedTriggers "+
    "stopMusic stopNamedEventHandler stopNamedTimer stopNamedTrigger stopSounds stopSpeedwalk stopStopWatch "+
    "stopVideos suffix tempAlias tempAnsiColorTrigger tempBeginOfLineTrigger tempButton tempButtonToolbar "+
    "tempColorTrigger tempComplexRegexTrigger tempExactMatchTrigger tempKey tempLineTrigger tempPromptTrigger "+
    "tempRegexTrigger tempTimer tempTrigger timeStampsEnabled timeframe translateTable ttsClearQueue "+
    "ttsGetCurrentLine ttsGetCurrentVoice ttsGetPitch ttsGetQueue ttsGetRate ttsGetState ttsGetVoices ttsGetVolume "+
    "ttsPause ttsQueue ttsResume ttsSetPitch ttsSetRate ttsSetVoiceByIndex ttsSetVoiceByName ttsSetVolume ttsSkip "+
    "ttsSpeak unHighlightRoom uninstallModule uninstallPackage unpack_w_nil unsetCustomEnvColor unsetRoomCharColor "+
    "unzip unzipAsync updateMap updateMusic updateSounds usingMudletsDiscordID wait waitForEvent windowType "+
    "windowVisible wrapLine xEcho xReplace xor").split(" ");
  const luaTables = "Geyser command coroutine db debug gmcp io line matches math msdp multimatches os package string table".split(" ");
  // Names while writing. Never enumerate a profile, use other scripts as a
  // dictionary or send a request containing the current draft.
  function completeLua(source,host) {
    const box = node("div"), list = node("div"), status = node("span");
    box.className = "lua-names";
    box.popover = "manual";
    status.setAttribute("role","status");
    list.setAttribute("aria-hidden","true");
    box.append(list,status);
    source.parentElement.append(box);
    let names = [], index = 0, start = 0, end = 0, selected = false;
    const shown = () => box.matches(":popover-open");
    function hide() {
      if (shown()) box.hidePopover();
      names = [];
    }
    const off = () => host.blocked() || source.disabled || source.readOnly;
    function accept() {
      if (off() || !names.length || source.selectionEnd!==end || source.selectionStart!==end) return hide();
      const name = names[index], caret = start+name.length;
      hide();
      putLua(source,start,end,name,caret,caret);
      hide();
      revealOffset(source,caret);
    }
    // Under the name, or above it if there is no room.
    function place() {
      const at = luaSpot(source,start), edge = source.getBoundingClientRect();
      if (at && (at.bottom < edge.top || at.top > edge.bottom)) return hide();
      const from = at ?? {left:edge.left+8,top:edge.top,bottom:edge.top}, {width,height} = box.getBoundingClientRect();
      const below = from.bottom+3;
      box.style.left = Math.max(4,Math.min(from.left-9,innerWidth-width-4))+"px";
      box.style.top = (below+height <= innerHeight-4 ? below : Math.max(4,from.top-height-3))+"px";
    }
    function paint() {
      list.childNodes.forEach((row,i)=>row.classList.toggle("now",i===index));
      const row = list.children[index];
      if (row) {
        if (row.offsetTop < list.scrollTop) list.scrollTop = row.offsetTop;
        else if (row.offsetTop+row.offsetHeight > list.scrollTop+list.clientHeight) list.scrollTop = row.offsetTop+row.offsetHeight-list.clientHeight;
      }
      // A screen reader hears the marked name from the line below the list.
      status.replaceChildren(node("i",names[index] ?? ""),names.length
        ? " "+(index+1)+"/"+names.length+" · "+(selected ? "Enter or Tab" : "Tab")+" to insert · Esc to close"
        : "No matching names · Esc to close");
    }
    function step(delta) {
      selected = true;
      index = (index + delta + names.length) % names.length;
      paint();
    }
    function suggest(manual) {
      hide();
      end = source.selectionEnd;
      if (off() || source.selectionStart!==end ||
          document.activeElement!==source || /\w/.test(source.value.charAt(end))) return;
      const before = source.value.slice(Math.max(0,end-80),end);
      const prefix = /(?:^|[^\w.:])([a-zA-Z_]\w*)$/.exec(before)?.[1];
      if (!prefix || (!manual && prefix.length < Number(document.body.dataset.luaAuto))) return;
      start = end-prefix.length;
      // No names by themselves in strings, in comments and in a source too long to colour.
      const syntax = draftSyntax.get(source);
      if (!manual && syntax?.code.slice(start,end)!==prefix) return;
      const lower = prefix.toLowerCase(), fits = x => x!==prefix && x.toLowerCase().startsWith(lower);
      // The names of this source come first.
      const found = new Set([...syntax ? luaDeclarations(syntax.code.slice(0,start)) : []].filter(fits).sort());
      const known = [...keywords,...luaBase,...luaTables,...document.body.dataset.luaApi==="false" ? [] : luaApi];
      known.filter(fits).sort((a,b)=>a.localeCompare(b)).forEach(x=>found.add(x));
      names = [...found];
      if (!names.length && !manual) return;
      index = 0;
      selected = manual;
      list.replaceChildren(...names.map((name,i)=>{
        const row = node("div",name);
        row.onclick = event => { event.preventDefault(); index = i; accept(); };
        return row;
      }));
      list.hidden = !names.length;
      box.showPopover();
      paint();
      place();
    }
    // A press in the list leaves the keyboard in the source.
    box.onmousedown = e => e.preventDefault();
    source.addEventListener("input",e=>{
      hide();
      if (!putting && Number(document.body.dataset.luaAuto) && e.inputType==="insertText" && !e.isComposing) suggest(false);
    });
    source.addEventListener("scroll",()=>{ if (shown()) place(); });
    for (const type of ["blur","pointerdown","compositionstart"]) source.addEventListener(type,hide);
    source.addEventListener("keydown",e=>{
      if (e.isComposing || e.defaultPrevented || e.altKey || e.shiftKey || off()) return hide();
      if ((e.ctrlKey || e.metaKey) && e.code==="Space") suggest(true);
      else if (!shown() || e.ctrlKey || e.metaKey) return hide();
      else if (names.length && (e.key==="ArrowUp" || e.key==="ArrowDown")) {
        step(!selected && e.key==="ArrowDown" ? 0 : e.key==="ArrowDown" ? 1 : -1);
      } else if (names.length && (e.key==="Tab" || selected && e.key==="Enter")) accept();
      else {
        hide();
        if (e.key!=="Escape") return;
      }
      e.preventDefault();
    });
  }

  // Small helpers for buttons and labelled fields.
  function button(text, action) {
    const result = node("button", text);
    result.type = "button";
    result.onclick = action;
    return result;
  }
  function field(parent, caption, element) {
    const label = node("label", caption);
    element.setAttribute("aria-label", caption);
    label.append(element);
    parent.append(label);
    return element;
  }

  // MUSHclient 3.41 §26. Custom colour 17 stores an HTML colour.
  // Resolve only fixed names, independent of currentColor and system themes.
  const mushColours = {
    aliceblue:"#f0f8ff", antiquewhite:"#faebd7", aqua:"#00ffff", aquamarine:"#7fffd4", azure:"#f0ffff",
    beige:"#f5f5dc", bisque:"#ffe4c4", black:"#000000", blanchedalmond:"#ffebcd", blue:"#0000ff",
    blueviolet:"#8a2be2", brown:"#a52a2a", burlywood:"#deb887", cadetblue:"#5f9ea0", chartreuse:"#7fff00",
    chocolate:"#d2691e", coral:"#ff7f50", cornflowerblue:"#6495ed", cornsilk:"#fff8dc", crimson:"#dc143c",
    cyan:"#00ffff", darkblue:"#00008b", darkcyan:"#008b8b", darkgoldenrod:"#b8860b", darkgray:"#a9a9a9",
    darkgreen:"#006400", darkgrey:"#a9a9a9", darkkhaki:"#bdb76b", darkmagenta:"#8b008b", darkolivegreen:"#556b2f",
    darkorange:"#ff8c00", darkorchid:"#9932cc", darkred:"#8b0000", darksalmon:"#e9967a", darkseagreen:"#8fbc8f",
    darkslateblue:"#483d8b", darkslategray:"#2f4f4f", darkslategrey:"#2f4f4f", darkturquoise:"#00ced1", darkviolet:"#9400d3",
    deeppink:"#ff1493", deepskyblue:"#00bfff", dimgray:"#696969", dimgrey:"#696969", dodgerblue:"#1e90ff",
    firebrick:"#b22222", floralwhite:"#fffaf0", forestgreen:"#228b22", fuchsia:"#ff00ff", gainsboro:"#dcdcdc",
    ghostwhite:"#f8f8ff", gold:"#ffd700", goldenrod:"#daa520", gray:"#808080", green:"#008000",
    greenyellow:"#adff2f", grey:"#808080", honeydew:"#f0fff0", hotpink:"#ff69b4", indianred:"#cd5c5c",
    indigo:"#4b0082", ivory:"#fffff0", khaki:"#f0e68c", lavender:"#e6e6fa", lavenderblush:"#fff0f5",
    lawngreen:"#7cfc00", lemonchiffon:"#fffacd", lightblue:"#add8e6", lightcoral:"#f08080", lightcyan:"#e0ffff",
    lightgoldenrodyellow:"#fafad2", lightgray:"#d3d3d3", lightgreen:"#90ee90", lightgrey:"#d3d3d3", lightpink:"#ffb6c1",
    lightsalmon:"#ffa07a", lightseagreen:"#20b2aa", lightskyblue:"#87cefa", lightslategray:"#778899", lightslategrey:"#778899",
    lightsteelblue:"#b0c4de", lightyellow:"#ffffe0", lime:"#00ff00", limegreen:"#32cd32", linen:"#faf0e6",
    magenta:"#ff00ff", maroon:"#800000", mediumaquamarine:"#66cdaa", mediumblue:"#0000cd", mediumorchid:"#ba55d3",
    mediumpurple:"#9370db", mediumseagreen:"#3cb371", mediumslateblue:"#7b68ee", mediumspringgreen:"#00fa9a", mediumturquoise:"#48d1cc",
    mediumvioletred:"#c71585", midnightblue:"#191970", mintcream:"#f5fffa", mistyrose:"#ffe4e1", moccasin:"#ffe4b5",
    navajowhite:"#ffdead", navy:"#000080", oldlace:"#fdf5e6", olive:"#808000", olivedrab:"#6b8e23",
    orange:"#ffa500", orangered:"#ff4500", orchid:"#da70d6", palegoldenrod:"#eee8aa", palegreen:"#98fb98",
    paleturquoise:"#afeeee", palevioletred:"#db7093", papayawhip:"#ffefd5", peachpuff:"#ffdab9", peru:"#cd853f",
    pink:"#ffc0cb", plum:"#dda0dd", powderblue:"#b0e0e6", purple:"#800080", red:"#ff0000",
    rosybrown:"#bc8f8f", royalblue:"#4169e1", saddlebrown:"#8b4513", salmon:"#fa8072", sandybrown:"#f4a460",
    seagreen:"#2e8b57", seashell:"#fff5ee", sienna:"#a0522d", silver:"#c0c0c0", skyblue:"#87ceeb",
    slateblue:"#6a5acd", slategray:"#708090", slategrey:"#708090", snow:"#fffafa", springgreen:"#00ff7f",
    steelblue:"#4682b4", tan:"#d2b48c", teal:"#008080", thistle:"#d8bfd8", tomato:"#ff6347",
    turquoise:"#40e0d0", violet:"#ee82ee", wheat:"#f5deb3", white:"#ffffff", whitesmoke:"#f5f5f5",
    yellow:"#ffff00", yellowgreen:"#9acd32",
  };
  function mushRGB(raw) {
    const value = (raw ?? "").trim().toLowerCase();
    const hex = Object.hasOwn(mushColours,value) ? mushColours[value] : value;
    if (!/^#[a-f0-9]{6}$/.test(hex)) return null;
    return [1,3,5].map(i=>parseInt(hex.slice(i,i+2),16));
  }

  // Palette slots belong to this world. Keep only direct, unambiguous
  // declarations and never substitute the console's ANSI or custom colours.
  function mushPalette(root) {
    const palette = new Map();
    if (root.nodeName==="muclient") {
      for (const item of root.querySelectorAll(":scope > colours > custom > colour")) {
        if (item.namespaceURI || item.parentElement.namespaceURI || item.parentElement.parentElement.namespaceURI) continue;
        const slot = item.getAttribute("seq");
        if (/^([1-9]|1[0-6])$/.test(slot))
          palette.set(slot,palette.has(slot) ? null : item);
      }
    }
    return palette;
  }

  function mushColour(rule,palette,change="0") {
    const slot = rule.getAttribute("custom_colour");
    const explicit = slot==="17";
    const item = explicit ? rule : palette.get(slot);
    if (!item) return {problem:"Missing or ambiguous custom colour. Import the complete world with its palette."};
    if (!explicit && (rule.hasAttribute("other_text_colour") || rule.hasAttribute("other_back_colour")))
      return {problem:"Conflicting palette and explicit colours."};
    const text = change==="2" ? null : mushRGB(item.getAttribute(explicit ? "other_text_colour" : "text"));
    const back = change==="1" ? null : mushRGB(explicit ? item.getAttribute("other_back_colour") ?? "black" : item.getAttribute("back"));
    if (!text && change!=="2") return {problem:"Unknown text colour."};
    if (!back && change!=="1") return {problem:"Unknown background colour."};
    return {pair:[text,back]};
  }

  const mushHex = rgb => rgb ? "#"+rgb.map(n=>n.toString(16).padStart(2,"0")).join("") : "none";

  function mushHighlightStyle(rule,palette) {
    const change=rule.getAttribute("colour_change_type") ?? "0";
    const bits=rule.getAttribute("new_style") ?? "0";
    if (!/^[012]$/.test(change)) return {problem:"Unknown colour change type."};
    if (!/^[0-7]$/.test(bits)) return {problem:"Unsupported text style."};
    const slot=rule.getAttribute("custom_colour") ?? "0";
    const colour=slot==="0" ? null : mushColour(rule,palette,change);
    if (colour?.problem) return colour;
    if (!colour && bits==="0") return {problem:"No highlight colours or style."};
    const [fg,bg]=colour ? colour.pair.map(mushHex) : ["none","none"];
    const style={fg,bg};
    if (bits & 1) style.bold=true;
    if (bits & 2) style.underline=true;
    if (bits & 4) style.italic=true;
    return {style};
  }

  // The same login verbs as the main command line, including PIN.
  function privateCommand(command) {
    return /(?:^|[;\r\n])\s*[@/]*(?:connect|con|login|auth|authenticate|password|passwd|passphrase|token|pin|otp|totp|newpassword|changepassword)\s+\S/i.test(command);
  }

  function mushCommand(command) {
    return !!command.trim() && command.length<=4096 && !/[\x00-\x1f\x7f-\x9f%@;]/.test(command) &&
      !privateCommand(command);
  }

  // Split only with explicit consent. Never import a partial command list.
  function mushSends(text, split) {
    if (text.length>4096) return null;
    const parts = split ? text.replace(/[;\n]$/, "").split(/[;\n]/) : [text];
    if (parts.length>16 || !parts.every(mushCommand)) return null;
    return {
      command:parts.join("\n"),
      source:parts.map(part=>"send("+JSON.stringify(part)+", false)").join("\n"),
    };
  }

  // Match the Qt codes used by shortcut() and the editor's Record shortcut.
  // Only explicit key names are portable. Never turn an insert/replace macro
  // into an immediately sent game command.
  function readMushKeys(section,split) {
    const entries = [];
    const keypad = section.nodeName === "keypad";
    for (const rule of section.children) {
      const key = rule.getAttribute("name") ?? "";
      const name = (keypad ? "Keypad " : "Macro ")+key;
      const skip = problem => entries.push({name,problem});
      if (rule.namespaceURI || rule.nodeName !== (keypad ? "key" : "macro") ||
          rule.getAttributeNames().some(k=>k !== "name" && (keypad || k !== "type"))) {
        skip("Unsupported key options.");
        continue;
      }
      const mode = keypad ? "send_now" : rule.getAttribute("type");
      if (!["send_now","replace","insert"].includes(mode)) {
        skip("Unsupported macro action.");
        continue;
      }
      const send = rule.firstElementChild;
      if (!send && !rule.textContent.trim()) {
        entries.push({name,unbound:true,problem:"Unbound key."});
        continue;
      }
      if (rule.children.length !== 1 || send.namespaceURI || send.nodeName !== "send" ||
          send.hasAttributes() || send.children.length) {
        skip("Expected one plain command.");
        continue;
      }
      const sends = mushSends(send.textContent,split && mode==="send_now");
      if (!sends) {
        skip(split && mode==="send_now" ? "Expected up to 16 literal, non-login game commands." : "Use one literal, non-login game command.");
        continue;
      }
      const pad = /^(Ctrl\+)?([0-9.+*/-])$/.exec(key);
      const fn = /^F([1-9]|1[0-2])(\+Shift)?$/.exec(key);
      const data = !(keypad ? pad : fn) ? null : keypad
        ? [pad[2].charCodeAt(0), 0x20000000 | (pad[1] ? 0x04000000 : 0)]
        : [0x0100002f + Number(fn[1]), fn[2] ? 0x02000000 : 0];
      const {command,source} = sends;
      if (mode === "insert") {
        entries.push({name,command,data,action:"Insert at cursor",source:"return mistInsertText("+JSON.stringify(command)+")"});
      } else if (mode === "replace") {
        entries.push({name,command,data,action:"Replace command line",source:"printCmdLine("+JSON.stringify(command)+")"});
      } else {
        entries.push({name,command,data,source});
      }
    }
    return entries;
  }

  const mushLimit = 2 * 1024 * 1024;
  // Only use the declared encoding, never the host locale. Restrict labels
  // to a known set so replacement and stateful escape decoders cannot run.
  function mushEncoding(header) {
    const name = header.match(/^<\?xml\s+version\s*=\s*(["'])1\.0\1\s+encoding\s*=\s*(["'])([a-z0-9_-]+)\2(?:\s+standalone\s*=\s*(["'])(?:yes|no)\4)?\s*\?>/i)?.[3].toLowerCase();
    if (!name) return;
    if (name==="iso-8859-1") return "Windows-1252";
    const page = /^(?:windows-|cp)(125[0-8]|874)$/.exec(name);
    if (page) return "Windows-"+page[1];
    return new Map([
      ["shift_jis","Shift_JIS"],["shift-jis","Shift_JIS"],["windows-31j","Shift_JIS"],
      ["gbk","GBK"],["gb18030","GB18030"],["big5","Big5"],["euc-kr","EUC-KR"],
      ["koi8-r","KOI8-R"],["koi8-u","KOI8-U"]
    ]).get(name);
  }

  function decodeMush(bytes) {
    const prefix = new Uint8Array(bytes,0,Math.min(bytes.byteLength,2));
    const bom = prefix[0]*256 + prefix[1];
    if (bom===0xfffe || bom===0xfeff) {
      const encoding = bom===0xfffe ? "UTF-16LE" : "UTF-16BE";
      return {xml:new TextDecoder(encoding,{fatal:true}).decode(bytes),encoding};
    }
    // MUSHclient can emit a Latin-1 header even on UTF-8 worlds.
    try { return {xml:new TextDecoder("utf-8",{fatal:true}).decode(bytes)}; }
    catch {
      const encoding = mushEncoding(new TextDecoder().decode(bytes.slice(0,512)));
      if (!encoding) throw Error("Invalid UTF-8. Convert a copy to UTF-8 or use a supported XML encoding declaration.");
      try { return {xml:new TextDecoder(encoding,{fatal:true}).decode(bytes),encoding}; }
      catch { throw Error("Unable to decode "+encoding+". Convert a copy to UTF-8."); }
    }
  }

  // Rebuild calls from validated literals only. Split at physical line
  // boundaries, never at punctuation within a string. A bad line rejects
  // the whole block before any command or preview is returned.
  function mushCalls(text,captures,split) {
    if (text.length>4096) return;
    const lines=text.trim().split("\n");
    if (lines.length===1) return mushCall(lines[0],captures);
    if (!split || lines.length>16) return;
    // Captures in a later call could fail after an earlier send. Only
    // single calls can opt into capture conversion.
    const actions=lines.map(line=>mushCall(line.trim(),false));
    if (actions.some(action=>!action)) return;
    return {
      command:actions.map(a=>(a.output?"Local output: ":"Send: ")+a.command).join("\n"),
      source:actions.map(a=>a.source).join("\n"),
      translated:actions.length+" literal calls",
    };
  }

  function mushCall(text,captures) {
    if (text.length>4096 || /[\\\x00-\x1f\x7f-\x9f]/.test(text)) return;
    const call = /^(?:world\.)?(Send|Note) *(?:\( *"([^"]*)" *\)| "([^"]*)")$/.exec(text.trim());
    if (!call) return;
    const literal = call[2] ?? call[3];
    const action = call[1]==="Note" ? mushOutput(literal,captures) :
      mushSends(literal,false) ?? (captures ? mushCapture(literal,false) : null);
    if (action) return {...action,translated:call[1]};
  }

  // MUSHclient saves this only for a rule that is on.
  const mushOn = rule => /^(?:y|yes|-?1|t|true)$/i.test(rule.getAttribute("enabled") ?? "");

  function mushTimers(block,split) {
    const allowed = new Set(["name","group","enabled","hour","minute","second","send_to",
      "offset_hour","offset_minute","offset_second","at_time","one_shot","active_closed"]);
    const entries = Array.from(block.children,(timer,i)=>{
      const name = timer.getAttribute("name")?.trim() || "Imported timer "+(i+1);
      const skip = problem => ({name,problem});
      const attr = key => timer.getAttribute(key) ?? "0";
      if (timer.nodeName!=="timer" || timer.namespaceURI || /[\x00-\x1f\x7f]/.test(name))
        return skip("Invalid timer element or name.");
      if (timer.getAttributeNames().some(key=>!allowed.has(key) && !(key==="variable" && attr("send_to")==="9")) ||
          !["0","2","9","12"].includes(attr("send_to")) ||
          ["at_time","one_shot"].some(key=>!["y","1","n","0"].includes(attr(key).toLowerCase())) ||
          !["n","0"].includes(attr("active_closed").toLowerCase()))
        return skip("Expected a timer without disconnected actions or scripts.");
      const millis = prefix => {
        const hour = attr(prefix+"hour"), minute = attr(prefix+"minute"), second = attr(prefix+"second");
        if (!/^\d{1,2}$/.test(hour) || !/^\d{1,2}$/.test(minute) || !/^\d{1,2}(?:\.\d{1,3})?$/.test(second) ||
            +hour>=24 || +minute>=60 || +second>=60) return null;
        return (+hour*60 + +minute)*60000 + Math.round(+second*1000);
      };
      const interval = millis(""), offset = millis("offset_");
      const fixed = ["y","1"].includes(attr("at_time").toLowerCase());
      if (interval===null) return skip(fixed ? "Invalid local time." : "Invalid timer interval.");
      if (fixed) {
        if (offset!==0) return skip("Clock timers cannot use interval offsets.");
      } else {
        if (!interval) return skip("Zero interval.");
        if (offset===null || offset>=interval) return skip("Expected a nonnegative offset shorter than the interval.");
      }
      const send = timer.firstElementChild;
      if (timer.children.length!==1 || send.nodeName!=="send" || send.namespaceURI ||
          send.hasAttributes() || send.children.length) return skip("Expected one plain send element.");
      const text = send.textContent.replace(/\n$/,"");
      const output = attr("send_to")==="2";
      const action = attr("send_to")==="9" ? mushAssignment(timer,send.textContent,false) :
        attr("send_to")==="12" ? mushCalls(text,false,split) :
        output ? mushOutput(text,false) : mushSends(text,split);
      if (!action && attr("send_to")==="9") return skip("Expected a safe variable name and literal value.");
      if (!action && attr("send_to")==="12") return skip("Expected simple Send or Note calls. Enable Split commands for one literal call per line.");
      if (!action) return skip(output ? "Expected a literal, non-login output note." : "Expected literal, non-login game commands.");
      const once = ["y","1"].includes(attr("one_shot").toLowerCase());
      if (fixed) {
        const clock = new Date(interval).toISOString().slice(11,23);
        const expression = (once ? "Once at " : "Daily at ")+clock+" local time";
        return {name,data:{at:interval,onceAt:once},expression,...action};
      }
      const first = interval-offset;
      const data = once ? {once:first} : offset ? {interval,offset} : interval;
      const expression = once ? "Once after "+first+" ms" :
        (offset ? "First after "+first+" ms, then every " : "Every ")+interval+" ms";
      return {name,data,expression,...action};
    });
    return {type:"timers",entries};
  }

  const variablePrefix = "-- M*st variable\nMistVars = MistVars or {}\nMistVars[";
  const encodeVariable = (key,value) => variablePrefix + JSON.stringify(key) + "] = " + JSON.stringify(value);
  function parseVariable(item) {
    if (!item.source.startsWith(variablePrefix)) return;
    const match = /^"([A-Za-z_][A-Za-z_0-9]{0,63})"\] = (.*)$/.exec(item.source.slice(variablePrefix.length));
    if (!match) return;
    const key = match[1];
    try {
      const value = JSON.parse(match[2]);
      if (["boolean","number","string"].includes(typeof value) && item.source === encodeVariable(key,value))
        return {key,value};
    } catch { /* Custom Lua stays in Scripts. */ }
  }

  function sensitiveVariable(key,value) {
    return /pass(word|phrase|wd)?|token|secret|auth|cookie|credential|key|pin|otp|session/i.test(key) ||
      privateCommand(value) || /-----BEGIN .*PRIVATE KEY-----/i.test(value);
  }

  // Send To Variable writes only to MistVars. Keep values out of preview
  // and never interpret a separator or a captured string as a command.
  function mushAssignment(rule,text,captures) {
    const key = rule.getAttribute("variable") ?? "";
    if (!/^[A-Za-z_][A-Za-z_0-9]{0,63}$/.test(key) || sensitiveVariable(key,text) ||
        text.length>4096 || /[\x00-\x1f\x7f-\x9f@]/.test(text)) return;
    let source = encodeVariable(key,text);
    if (text.includes("%")) {
      if (!captures || !/^%[1-9]$/.test(text)) return;
      // Simple wildcard patterns produce exactly one capture per star.
      if (rule.getAttribute("regexp")!=="y" &&
          Number(text[1]) > rule.getAttribute("match").split("*").length-1) return;
      source = 'local value = matches['+(Number(text[1])+1)+']\n'+
        'if type(value) ~= "string" or #value > 256 or value:find("[%c]") then return end\n'+
        variablePrefix+JSON.stringify(key)+'] = value';
    }
    return {source,excluded:true,command:"Set MistVars."+key+" from "+
      (text.includes("%") ? text : "hidden literal (saved as plain text)")};
  }

  function mushVariables(block,seen) {
    const entries = Array.from(block.children,(item,index)=>{
      const key = item.getAttribute("name") || "";
      const name = "Variable · "+key;
      if (item.namespaceURI || item.nodeName!=="variable" || item.attributes.length!==1 ||
          item.children.length || !/^[A-Za-z_][A-Za-z_0-9]{0,63}$/.test(key))
        return {name:"Variable "+(index+1),problem:"Expected a plain variable with an identifier."};
      const value = item.textContent;
      if (sensitiveVariable(key,value))
        return {name,problem:"Potentially sensitive variable."};
      if (value.length>4096 || /[\x00-\x08\x0b-\x1f\x7f-\x9f]/.test(value))
        return {name,problem:"Use up to 4096 characters without control codes."};
      if (seen.has(key.toLowerCase())) return {name,problem:"Duplicate variable name."};
      seen.add(key.toLowerCase());
      return {name,source:encodeVariable(key,value),excluded:true,
        expression:"Hidden value · saved as plain text. Verify the original contains no secrets before selecting."};
    });
    return {type:"scripts",label:"Variables",entries};
  }

  // Read a whole MUSHclient document.
  function parseMushXml(xml) {
    if (xml.length > mushLimit || new TextEncoder().encode(xml).length > mushLimit)
      throw Error("Choose a file or paste XML up to 2 MiB.");
    // Strip only the inert declaration written by MUSHclient. Never load a DTD.
    xml = xml.replace(/<!DOCTYPE\s+muclient\s*>/,"");
    if (/<!DOCTYPE|<!ENTITY|<\?xml-stylesheet/i.test(xml))
      throw Error("Document types and external resources are unsupported.");
    const root = new DOMParser().parseFromString(xml,"application/xml").documentElement;
    if (!root || root.namespaceURI || root.querySelector("parsererror") ||
        !["muclient","triggers","aliases","timers","macros","keypad","variables"].includes(root.nodeName))
      throw Error("Expected MUSHclient world XML or a copied rule block.");
    return root;
  }

  const mudletLimit = 8 * 1024 * 1024;
  const mudletValue = (element,tag) => [...element.children].find(child => child.nodeName === tag)?.textContent ?? "";
  function parseMudlet(xml) {
    if (xml.length > mudletLimit) throw Error("Choose a file or paste XML up to 8 MiB.");
    xml = xml.replace(/^\ufeff/,"").replace(/<!DOCTYPE\s+MudletPackage\s*>/,"");
    if (/<!DOCTYPE|<!ENTITY|<\?xml-stylesheet/i.test(xml))
      throw Error("Document types and external resources are unsupported.");
    const root = new DOMParser().parseFromString(xml,"application/xml").documentElement;
    if (!root || root.nodeName !== "MudletPackage" || root.querySelector("parsererror"))
      throw Error("Expected the XML of a Mudlet package or profile.");
    return root;
  }

  // Read the triggers of a Mudlet package or profile XML that only colour the
  // text they match. Commands and scripts are left out.
  function readMudletColours(xml) {
    const root = parseMudlet(xml);
    const escape = text => text.replace(/[\\^$.|?*+()[\]{}]/g,"\\$&");
    const entries = [];
    let plain = 0;
    function colour(element,tag,fallback) {
      const text = mudletValue(element,tag).trim().toLowerCase();
      if (text === "transparent") return "none";
      return !text ? fallback : /^#[0-9a-f]{6}$/.test(text) ? text : undefined;
    }
    function read(container,folder,enabled,chained,depth) {
      if (depth > 64) throw Error("The groups are nested too deeply.");
      for (const element of container.children) {
        const group = element.nodeName === "TriggerGroup";
        if (!group && element.nodeName !== "Trigger") continue;
        const list = tag => [...element.children].filter(child => child.nodeName === tag).flatMap(child => [...child.children]);
        const patterns = list("regexCodeList"), kinds = list("regexCodePropertyList");
        const name = mudletValue(element,"name").trim();
        const active = enabled && element.getAttribute("isActive") !== "no";
        if (element.getAttribute("isColorizerTrigger") === "yes" && patterns.length) {
          const fg = colour(element,"mFgColor","#ff0000"), bg = colour(element,"mBgColor","#ffff00");
          const omitted = !!(mudletValue(element,"mCommand") || mudletValue(element,"script").trim());
          patterns.forEach((pattern,i) => {
            if (entries.length >= 2000) throw Error("Import up to 2,000 rules at a time.");
            const text = pattern.textContent, kind = kinds[i]?.textContent.trim() ?? "0";
            if (!text) return;
            const entry = {name:name || "Imported trigger "+(entries.length+1)};
            entries.push(entry);
            if (folder) entry.folder = folder;
            // PCRE options at the start apply to the whole pattern.
            const flag = kind === "1" ? /^\(\?-?i\)/.exec(text) : null;
            const expression = {0:escape(text),1:flag ? text.slice(flag[0].length) : text,
              2:"^"+escape(text),3:"^"+escape(text)+"$"}[kind];
            if (chained) entry.problem = "Depends on the trigger around it.";
            else if (element.getAttribute("isMultiline") === "yes") entry.problem = "Needs several lines or patterns at once.";
            else if (expression === undefined) entry.problem = "Only text and regex patterns are supported.";
            else if (fg === undefined || bg === undefined) entry.problem = "Unknown colour.";
            else Object.assign(entry,{style:{fg,bg},expression,mode:"simple",caseSensitive:flag?.[0] !== "(?i)",
              firstOnly:element.getAttribute("isPerlSlashGOption") !== "yes",disabled:!active,omitted});
          });
        } else if (!group || patterns.length) plain++;
        read(element,group && !patterns.length ? name || folder : folder,active,chained || !group || patterns.length > 0,depth+1);
      }
    }
    for (const section of root.children) if (section.nodeName === "TriggerPackage") read(section,"",true,false,1);
    if (!entries.length) throw Error("The file has no triggers that colour text.");
    return [{type:"triggers",entries,
      notice:plain ? "Left out "+plain+(plain === 1 ? " trigger" : " triggers")+" without a highlight colour." : ""}];
  }

  // Read the buttons of a Mudlet package or profile XML. Like the package
  // reader in mud-package, but switched off entries are kept.
  function parseMudletButtons(xml) {
    const root = parseMudlet(xml);
    const value = mudletValue;
    const coded = Number(root.getAttribute("version")) > 1;
    const entries = [], omitted = [];
    function add(entry) {
      if (entries.length >= 512) throw Error("The file has more than 512 buttons.");
      entries.push(entry);
      return entries.length-1;
    }
    function read(container,parent,depth) {
      if (depth > 64) throw Error("The menus are nested too deeply.");
      for (const element of container.children) {
        const folder = element.nodeName === "ActionGroup";
        if (!folder && element.nodeName !== "Action") continue;
        const number = (tag,max) => Math.min(max,Number(/^\d{1,9}$/.exec(value(element,tag)) ?? 0));
        const item = {name:value(element,"name") || (folder ? "Menu" : "Button"), parent,
          enabled:element.getAttribute("isActive") !== "no", source:value(element,"script"), data:buttonData(folder)};
        // Version 1.001 writes control characters as pictures.
        if (coded) item.source = item.source.replace(/\ufffc([\u2400-\u2408\u240b\u240c\u240e-\u241f\u2421])/g,
          (_all,picture) => String.fromCharCode(picture === "\u2421" ? 127 : picture.charCodeAt(0)-0x2400));
        const d = item.data;
        d.css = value(element,"css");
        d.location = {2:1,3:2,4:3}[value(element,"location")] ?? 0;
        d.vertical = value(element,"orientation") === "1";
        d.columns = Math.max(1,number("buttonColumn",99));
        d.offset = number("buttonFillerOffset",d.columns-1);
        d.rotation = number("buttonRotation",2);
        d.toggle = !folder && element.getAttribute("isPushButton") === "yes";
        for (const [key,tag] of [["down","commandButtonDown"],["up","commandButtonUp"]]) {
          const command = value(element,tag);
          if (/[\r\n\0]/.test(command)) omitted.push(item.name);
          else d[key] = command;
        }
        if (!folder && parent === null) {
          item.parent = add({name:"Imported buttons",parent:null,enabled:true,source:"",data:buttonData(true)});
        }
        const index = add(item);
        if (folder) read(element,index,depth+1);
      }
    }
    for (const section of root.children) if (section.nodeName === "ActionPackage") read(section,null,1);
    if (!entries.length) throw Error("The file has no buttons. Install it with the package manager to use its other rules.");
    return {entries,omitted};
  }

  function readMush(xml,split,captures,scripts,colours) {
    const root = parseMushXml(xml);
    const seen = new Set(scripts.map(item=>parseVariable(item)?.key.toLowerCase()));
    const blocks = root.nodeName==="muclient" ? [...root.children] : [root];
    const palette = mushPalette(root);
    const batches = [];
    let total = 0;
    for (const block of blocks) {
      if (block.namespaceURI || !["triggers","aliases","timers","macros","keypad","variables"].includes(block.nodeName)) continue;
      total += block.children.length;
      if (total > 2000) throw Error("Import up to 2,000 rules at a time.");
      if (!block.children.length) continue;
      if (["aliases","triggers"].includes(block.nodeName)) batches.push(mushRules(block,split,captures,palette,colours && block.nodeName==="triggers"));
      else if (block.nodeName==="variables") batches.push(mushVariables(block,seen));
      else if (block.nodeName==="timers") batches.push(mushTimers(block,split));
      else batches.push({type:"keys",label:block.nodeName==="macros" ? "Macros" : "Keypad",entries:readMushKeys(block,split)});
      const batch = batches.at(-1);
      if (batch.type!=="keys") batch.entries.forEach((entry,i)=>{
        const element = block.children[i];
        if (batch.type==="aliases" || batch.type==="triggers") {
          const sequence = element.getAttribute("sequence");
          if (sequence!==null) batch.hasSequence = true;
          if (sequence!==null && (!/^[0-9]+$/.test(sequence) || Number(sequence)>10000))
            entry.problem = "Expected a sequence number from 0 to 10000.";
          else entry.sequence = Number(sequence ?? 100);
        }
        if (["aliases","triggers","timers"].includes(batch.type) && !mushOn(element)) entry.disabled = true;
        const label = element.getAttribute("group")?.trim();
        if (label && !/[\x00-\x1f\x7f]/.test(label)) entry.folder = label;
      });
    }
    const skipped = blocks.filter(b=>["plugin","plugins","script","scripts"].includes(b.localName)).length;
    const notice = skipped ? "Skipped "+skipped+" script or plugin "+(skipped===1 ? "block" : "blocks")+". Rules may depend on them." : "";
    if (!batches.length) throw Error(notice || "No trigger, alias, timer, macro, keypad or variable entries found.");
    for (const batch of batches) batch.notice = notice;
    return batches;
  }

  // Recognize the standard numbered speedwalk alias structurally. Neither
  // the original script nor its capture text becomes executable Lua.
  function mushRepeat(rule,allowed) {
    if (rule.getAttribute("match") !== "^#(\\d+) (.*)$" || rule.getAttribute("regexp") !== "y" ||
        rule.getAttributeNames().some(key=>!allowed.has(key) && key!=="expand_variables")) return null;
    const send = rule.firstElementChild;
    if (rule.children.length!==1 || send.namespaceURI || send.nodeName!=="send" ||
        send.hasAttributes() || send.children.length || send.textContent.length>256 ||
        !/^\s*Execute\s*\(\s*EvaluateSpeedwalk\s*\(\s*"%1 \(%2\)"\s*\)\s*\)\s*$/i.test(send.textContent)) return null;
    return {
      name:"Repeat game command",
      expression:"^#([0-9]+) (.*)$",
      command:"Repeat one literal game command 1–99 times, e.g. #3 north. No nested aliases or reverse paths.",
      source:`local count, text = matches[2], matches[3]
local n = tonumber(count)
local verb = (text:match("^%s*[@/]*([^%s]+)") or ""):lower()
local private = {connect=true, con=true, login=true, auth=true, authenticate=true,
  password=true, passwd=true, passphrase=true, token=true, pin=true, otp=true, totp=true,
  newpassword=true, changepassword=true}
if #count > 2 or not n or n < 1 or n > 99 or #text > 4096 or
    verb == "" or private[verb] or text:find("[%c;/()]") then
  echo("Use #1 to #99 with one plain game command.\\n")
  return
end
for i = 1, n do send(text, false) end`,
    };
  }

  // MUSHclient send_to=2 is a plain console note. Never interpret
  // separators as commands, even if command splitting is enabled.
  function mushOutput(text,captures) {
    if (!text.trim() || text.length>4096 || /[\x00-\x09\x0b-\x1f\x7f-\x9f@]/.test(text) ||
        privateCommand(text)) return;
    if (text.includes("%")) return captures ? mushCapture(text,false,true) : undefined;
    return {command:text,output:true,source:"echo("+JSON.stringify(text+"\n")+")"};
  }

  // Validate all captures before the first send. Neither the command
  // verb nor Lua source can come from captured game text.
  function mushCapture(text,split,output=false) {
    if (text.length>4096) return;
    const parts = split ? text.replace(/[;\n]$/, "").split(/[;\n]/) : [text];
    if (parts.length>16) return;
    const slots = new Set(), lines = [];
    for (const part of parts) {
      const pieces = part.split(/%([1-9])(?![0-9])/);
      if (output) {
        if (pieces.some((v,i)=>!(i%2) && v.includes("%"))) return;
      } else {
        if (pieces.length>1 && !/^[a-zA-Z][a-zA-Z0-9_-]* /.test(part)) return;
        if (!mushCommand(pieces.map((v,i)=>i%2 ? "x" : v).join(""))) return;
      }
      // Bound expanded commands and the number of Lua concatenation operands.
      if (part.length + (pieces.length-1)/2 * 254 > 4096) return;
      const expression = pieces.map((piece,i)=>{
        if (!(i%2)) return JSON.stringify(piece);
        slots.add(piece);
        return "arg"+piece;
      }).join(" .. ");
      lines.push(output ? 'echo('+expression+' .. "\\n")' : "send("+expression+", false)");
    }
    if (!slots.size) return;
    const checks = Array.from(slots,n=>
      `local arg${n} = matches[${Number(n)+1}]
if type(arg${n}) ~= "string" or #arg${n} > 256 or not arg${n}:match("^[a-zA-Z0-9][a-zA-Z0-9 _%-]*$") then return end`);
    return {command:parts.join("\n"),captured:true,output,source:[...checks,...lines].join("\n")};
  }

  function colourOnly({options,command,warning}) {
    return !!options?.colorizer && !command && !warning && !options.hide_output && !options.omit_log;
  }

  function mushRules(root,split,captures,palette,colours) {
    const type = root.nodeName;
    const allowed = new Set(["name","match","regexp","ignore_case","enabled","sequence","group","send_to"]);
    if (type==="triggers") for(const key of ["custom_colour","other_text_colour","other_back_colour","keep_evaluating","repeat","omit_from_output","omit_from_log"]) allowed.add(key);
    if (colours) for (const key of ["new_style","colour_change_type"]) allowed.add(key);
    const entries = Array.from(root.children,(rule,i)=>{
      const name = rule.getAttribute("name")?.trim() || "Imported "+types[type][1]+" "+(i+1);
      const skip = problem => ({name,problem});
      if (rule.nodeName !== types[type][1] || rule.namespaceURI) return skip("Unexpected element.");
      const destination = rule.getAttribute("send_to") ?? "0";
      if (type==="aliases" && destination==="12") {
        const repeat = mushRepeat(rule,allowed);
        if (repeat) return repeat;
      }
      if (!["0","2","9","12"].includes(destination)) return skip("Script or other non-game destination.");
      const extra = rule.getAttributeNames().filter(key=>!allowed.has(key) && !(key==="variable" && destination==="9"));
      if (extra.length) return skip("Unsupported options: "+extra.join(", "));
      const send = rule.firstElementChild;
      if (send && (rule.children.length !== 1 || send.nodeName !== "send" ||
          send.namespaceURI || send.hasAttributes() || send.children.length))
        return skip("Only a single plain send element is supported.");
      const match = rule.getAttribute("match");
      if (!match || match.length>4096 || /[\x00-\x1f\x7f]/.test(match+name))
        return skip("Expected a single-line pattern up to 4096 characters.");
      const regex = rule.getAttribute("regexp") ?? "n";
      const fold = rule.getAttribute("ignore_case") ?? "n";
      if (![regex,fold].every(flag=>flag==="y" || flag==="n")) return skip("Expected y or n flags.");
      if (regex==="n" && (match.split("*").length>10 || /[?\\]/.test(match))) return skip("Only simple * wildcards are supported.");
      const hide = rule.getAttribute("omit_from_output") ?? "n";
      const omit = rule.getAttribute("omit_from_log") ?? "n";
      if (![hide,omit].every(flag=>flag==="y" || flag==="n")) return skip("Expected y or n for output and log flags.");
      const suppress = hide==="y" || omit==="y";
      if (colours && suppress) return skip("Use Triggers to preserve console or transcript suppression.");
      // Highlights are display-only. Never translate sends into Lua or
      // retain the command text in a highlight review.
      if (colours) {
        const {style,problem}=mushHighlightStyle(rule,palette);
        if (problem) return skip(problem);
        // A leading PCRE case option applies to the entire pattern. Scoped
        // flags are left for validation so they cannot change unrelated text.
        const flag=regex==="y" ? /^\(\?-?i\)/.exec(match) : null;
        const expression=flag ? match.slice(flag[0].length) : match;
        return {name,style,expression,mode:regex==="n"?"wildcard":"simple",
          caseSensitive:flag ? flag[0]==="(?-i)" : fold!=="y",firstOnly:rule.getAttribute("repeat")!=="y",
          disabled:!mushOn(rule),
          omitted:!!send?.textContent};
      }
      const colour = (rule.getAttribute("custom_colour") ?? "0")!=="0" ? mushColour(rule,palette) : null;
      if (colour?.problem) return skip(colour.problem);
      if (!colour && (rule.hasAttribute("other_text_colour") || rule.hasAttribute("other_back_colour"))) return skip("Missing colour mode.");
      let command = (send?.textContent ?? "").replace(/\n$/, "");
      let warning;
      const sends = destination==="9" ? send && mushAssignment(rule,send.textContent,captures) :
        destination==="12" ? mushCalls(command,captures,split) :
        destination==="2" ? mushOutput(command,captures) :
        mushSends(command,split) ?? (captures ? mushCapture(command,split) : null);
      if (!sends && destination==="9") return skip("Expected a safe variable name and literal value. Enable Convert %1–%9 for a single capture.");
      if (!sends && destination==="12") return skip("Expected simple Send or Note calls. Enable Split commands for one literal call per line.");
      if (sends) command = sends.command;
      else {
        if (suppress && command) return skip("Cannot combine suppression with an unsupported command.");
        if (!colour && !suppress) {
          if (destination==="2") return skip("Expected a non-login note. Enable Convert %1–%9 for numbered arguments.");
          if (!split && /[;\n]/.test(command)) return skip("Review the separators before enabling Split commands.");
          if (!captures && /%[1-9](?![0-9])/.test(command)) return skip("Review the command before enabling Convert %1–%9 arguments.");
          return skip("Use a fixed non-login verb, no variables and only supported arguments.");
        }
        if (command) warning = "Command skipped. Importing colour only.";
        command = "";
      }
      const pattern = regex==="y" ? match : "^"+match.split("*").map(part=>part.replace(/[.*+?^${}()|[\]\\]/g,"\\$&")).join("(.*?)")+"$";
      const scripted = destination==="9" || sends?.output || sends?.captured || command.includes("\n");
      const source = scripted || type==="aliases" ? sends?.source : "";
      const options = {command:scripted ? "" : command,match_all:rule.getAttribute("repeat")==="y"};
      if (hide==="y") options.hide_output = true;
      if (omit==="y") options.omit_log = true;
      if (colour) options.colorizer = colour.pair;
      return {name,command,source,warning,options,excluded:sends?.excluded,translated:sends?.translated,output:sends?.output,expression:(fold==="y" ? "(?i)" : "")+pattern};
    });
    return {type,entries};
  }

  // The dialog. invoke() reaches the host; live is only given in a running game.
  async function open(path, invoke, live) {
    if (document.getElementById("automation-editor")) return;
    const dialog = node("dialog");
    dialog.id = "automation-editor";
    dialog.setAttribute("aria-labelledby","ae-title");
    dialog.innerHTML = `
      <div class="ae-heading">
        <h2 id="ae-title">Automation</h2>
        <div id="ae-path"></div>
        <p>Use trusted Lua only. The editor does not run code. Enabled rules can run when you load this file.</p>
      </div>
      <div id="ae-wrap" hidden>
        <div id="ae-tabs" role="group" aria-label="Automation categories" hidden></div>
        <div class="ae-row" id="ae-tools">
          <input type="search" autocomplete="off" id="ae-query" placeholder="Search all rules (Ctrl+Shift+F)" aria-label="Search all rules">
          <button id="ae-undo" disabled>Undo</button><button id="ae-redo" disabled>Redo</button>
          <button id="ae-duplicate" title="Copy this entry without children, disabled">Duplicate</button>
          <button id="ae-up">Move up</button><button id="ae-down">Move down</button>
          <button id="ae-import">Import XML</button><button id="ae-statistics">Statistics</button>
        </div>
        <div id="ae-results" hidden></div>
      <div id="ae-body">
        <section id="ae-library">
          <label>Rule type<select id="ae-kind"></select></label>
          <select size="12" id="ae-list" aria-label="Saved rules"></select>
          <div class="ae-row"><button id="ae-add">New rule</button><button id="ae-group">New group</button></div>
        </section>
        <section id="ae-fields" aria-label="Selected rule"></section>
      </div>
      </div>
      <div id="ae-footer">
        <p id="ae-message" role="status">Opening definitions…</p>
        <div id="ae-lint" role="status" aria-live="polite"></div>
        <div class="ae-row" id="ae-actions">
          <button id="ae-close">Close</button><button id="ae-save" disabled>Save changes</button>
        </div>
        <div class="ae-row" id="ae-confirm" hidden>
          <button id="ae-cancel">Keep editing</button><button id="ae-accept"></button>
        </div>
      </div>`;
    const get = id => dialog.querySelector("#ae-" + id);
    const body = get("wrap"), fields = get("fields"), list = get("list"), kind = get("kind");
    const tabs = get("tabs");
    const tree = node("div"), help = node("div");
    const collapsed = new WeakSet(), choices = new Map();
    // Inline paths keep icons available on machines without emoji fonts.
    const icons = {
      buttons:"M3 5h18v14H3zM8 12h8M12 8v8",
      variables:"M9 3H6v6l-3 3 3 3v6h3M15 3h3v6l3 3-3 3v6h-3M10 9l4 6m0-6-4 6",
      highlights:"M4 15 16 3l5 5-12 12H4zM7 12l5 5M2 22h11",
      triggers:"M14 2 4 14h7l-1 8 10-13h-7z",
      aliases:"M2 7h18l-4-4m4 4-4 4M22 17H4l4-4m-4 4 4 4",
      scripts:"M5 2h10l4 4v16H5zM9 9h6M9 13h6M9 17h4",
      timers:"M9 2h6M12 2v3m0 0a8 8 0 1 1-.01 0M12 8v5l3 2",
      keys:"M2 5h20v14H2zM6 9h.1M10 9h.1M14 9h.1M18 9h.1M6 12h.1M10 12h.1M14 12h.1M18 12h.1M8 15h8",
      activate:"M12 2v10M7 6a9 9 0 1 0 10 0",
      save:"M3 3h14l4 4v14H3zM7 3v6h8V3M8 21v-7h8v7",
      undo:"M8 4 2 10l6 6M2 10h12q7 0 7 9",
      redo:"M16 4l6 6-6 6m6-6H10q-7 0-7 9",
      add:"M18 11V6l-4-4H4v20h8M15 17h8m-4-4v8",
      group:"M21 11V6H10L8 4H2v16h10M15 17h8m-4-4v8",
      delete:"M5 5l14 14M19 5 5 19",
      duplicate:"M9 8h12v14H9zM5 17H3V2h12v2",
      up:"M12 21V3m-7 7 7-7 7 7", down:"M12 3v18m-7-7 7 7 7-7",
      import:"M12 3v12m-5-5 5 5 5-5M4 15v6h16v-6",
      statistics:"M3 3v18h18M7 17v-6m5 6V4m5 13V8",
      help:"M12 2a10 10 0 1 1-.01 0M9 9a3 3 0 1 1 4 3q-1 .4-1 2M12 17v.1",
    };
    function iconButton(control, icon, label) {
      const ns = "http://www.w3.org/2000/svg";
      const symbol = document.createElementNS(ns,"svg");
      symbol.setAttribute("viewBox","0 0 24 24");
      const shape = document.createElementNS(ns,"path");
      shape.setAttribute("d", icons[icon]);
      symbol.append(shape);
      symbol.setAttribute("aria-hidden","true");
      control.replaceChildren(symbol, label);
    }
    if (live) {
      dialog.classList.add("ae-live");
      dialog.querySelector(".ae-heading").hidden = true;
      dialog.setAttribute("aria-labelledby","ae-title ae-path");
      const bar = node("div");
      bar.id = "ae-bar";
      get("tools").before(bar);
      bar.append(get("tools"));
      tabs.hidden = false;
      get("body").prepend(tabs);
      for (const type of ["triggers","aliases","scripts","timers","keys","buttons"]) {
        const tab = button("", () => {
          if (showingHighlights() && !live.highlights.cancel()) return;
          if (kind.value === type) return;
          kind.value = type;
          kind.dispatchEvent(new Event("change"));
        });
        iconButton(tab,type,types[type][0]);
        tab.dataset.kind = type;
        tab.id = "ae-show-" + type;
        tabs.append(tab);
      }
      const variableTab = button("",variables);
      variableTab.id = "ae-show-variables";
      variableTab.setAttribute("aria-haspopup","dialog");
      iconButton(variableTab,"variables","Variables");
      tabs.append(variableTab);
      if (live.highlights) {
        const tab = button("", () => {
          if (showingHighlights()) return;
          const leave = () => {
            dialog.classList.remove("ae-highlighting");
            for (const other of tabs.children) other.setAttribute("aria-pressed",String(other.dataset.kind === kind.value));
            tabs.querySelector('[aria-pressed=true]').focus();
          };
          if (!live.highlights.open(get("body"),leave,iconButton)) {
            message("Highlights unavailable. Check the connection and reopen the editor.",true);
            return;
          }
          clearLint();
          dialog.classList.add("ae-highlighting");
          for (const other of tabs.children) other.setAttribute("aria-pressed",String(other === tab));
          tab.focus();
        });
        tab.id = "ae-highlights";
        iconButton(tab,"highlights","Highlights");
        tabs.append(tab);
      }
      tree.id = "ae-tree";
      tree.setAttribute("role","group");
      tree.setAttribute("aria-label","Saved rules");
      get("library").append(tree,get("query"),get("results"));
      list.hidden = true;
      help.id = "ae-help-panel";
      const pane = node("div");
      pane.id = "ae-pane";
      get("body").append(pane);
      pane.append(help,fields);
      const tools = get("tools");
      for (const [id,label] of Object.entries({activate:"Activate",save:"Save and apply",
        undo:"Undo",redo:"Redo",add:"New rule",group:"New group",delete:"Delete",
        duplicate:"Duplicate",up:"Move up",down:"Move down",import:"Import XML",help:"Help",statistics:"Statistics"})) {
        const control = get(id) || node("button");
        control.id = "ae-" + id;
        iconButton(control,id,label);
        tools.append(control);
      }
      get("save").title = "Save all changes and apply enabled rules (Ctrl+S)";
      get("help").setAttribute("aria-expanded","true");
      get("help").setAttribute("aria-controls",help.id);
      get("help").onclick = () => {
        help.hidden = !help.hidden;
        get("help").setAttribute("aria-expanded",String(!help.hidden));
        if (!help.hidden) pane.scrollTop = 0;
      };
    }
    const showingHighlights = () => dialog.classList.contains("ae-highlighting");
    // The draft: data holds every rule, revision the version it was read from.
    let data, revision, dirty = false, saving = false, selected = -1;
    const items = () => data[kind.value];
    const message = (text, error = false) => {
      get("message").textContent = text;
      get("message").classList.toggle("error",error);
    };
    // Keep one serialized list per edit. Coalesce typing within a field and
    // bound retained snapshots independently of the size of individual rules.
    const undo = [], redo = [];
    let previous = {}, baseline = {}, typing;
    const encode = type => JSON.stringify(data[type], (_k,v) => Number.isNaN(v) ? "" : v);
    let draftItem, captures = [], draftHistory;
    function remember(stack, entry) {
      if (entry.type === "triggers") entry.draft = draftHistory;
      stack.push(entry);
      let total = 0;
      for (let i=stack.length-1; i>=0; i--) {
        total += stack[i].text.length;
        if (stack.length-i > 60 || total > 8*1024*1024) {
          stack.splice(0,i+1);
          break;
        }
      }
    }
    function status() {
      dirty = Object.keys(types).some(type => previous[type] !== baseline[type]);
      get("save").disabled = !dirty;
      get("undo").disabled = !undo.length;
      get("redo").disabled = !redo.length;
      message(dirty ? "Unsaved changes" : "");
    }
    function change(input) {
      const type = kind.value;
      const text = encode(type);
      if (text === previous[type]) return;
      if (!input || input !== typing) remember(undo,{type,index:selected,text:previous[type]});
      stopTest?.();
      if (type === "triggers") {
        draftHistory = draftItem && {index:items().indexOf(draftItem),captures};
      }
      typing = input;
      previous[type] = text;
      redo.length = 0;
      status();
      search();
    }
    function revert(from,to) {
      if (!from.length || !get("confirm").hidden || saving) return;
      typing = null;
      const {type,index,text,draft} = from.pop();
      remember(to,{type,index:kind.value===type ? selected : 0,text:previous[type]});
      previous[type] = text;
      data[type] = JSON.parse(text);
      if (type === "triggers") {
        draftHistory = draft;
        draftItem = draft && data[type][draft.index];
        captures = draft?.captures ?? [];
      }
      kind.value = type;
      redraw(Math.max(items().length ? 0 : -1,Math.min(items().length-1,index)));
      search();
      status();
      focusRule();
    }
    get("undo").onclick = () => revert(undo,redo);
    get("redo").onclick = () => revert(redo,undo);
    const escapeLiteral = value => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const query = get("query"), results = get("results");
    function localTimeLabel(ms) {
      // Preserve incomplete input across tab switches and undo.
      if (!Number.isInteger(ms)) return String(ms);
      return new Date(ms).toISOString().slice(11,23);
    }
    function parseLocalTime(text) {
      const parts = /^([01]\d|2[0-3]):([0-5]\d)(?::([0-5]\d)(?:\.(\d{1,3}))?)?$/.exec(text);
      if (!parts) return text;
      const [,h,m,s="0",fraction=""] = parts;
      return ((+h*60 + +m)*60 + +s)*1000 + Number(fraction.padEnd(3,"0"));
    }
    // Search all rules, and the shortcuts of the dialog.
    function search() {
      const term = query.value.trim();
      results.replaceChildren();
      results.hidden = !term;
      if (!term) return;
      // Match the editor's literal Unicode search and keep original source offsets.
      const literal = new RegExp(escapeLiteral(term),"iu");
      let count = 0;
      for (const [type,[title]] of Object.entries(types)) {
        for (const [index,item] of data[type].entries()) {
          const values = type === "triggers" ? item.data.map(p =>
            p === "prompt" ? p : String(Object.values(p)[0])) :
            type === "buttons" ? [item.data.down,item.data.up,item.data.css] :
            type === "timers" && item.data?.at != null ? [localTimeLabel(item.data.at)] :
            type === "timers" && item.data?.interval != null ? [String(item.data.interval),String(item.data.offset)] :
            [String(item.data?.once ?? item.data ?? "")];
          const at = item.source.search(literal);
          if (at < 0 && ![item.name,item.options?.command ?? "",...values].some(v => literal.test(v))) continue;
          if (++count > 100) {
            results.append(node("p","First 100 matches shown. Refine your search."));
            return;
          }
          let number = 1;
          for (let i=0; i<at; i++) if (item.source[i]==="\n") number++;
          const line = at < 0 ? "" : " · Lua line " + number;
          const match = button(title+" · #"+(index+1)+" "+(item.name || "(unnamed)")+line,() => {
            kind.value = type;
            query.value = "";
            search();
            redraw(index);
            const find = get("find-text");
            if (at >= 0 && find) {
              find.value = term;
              find.dispatchEvent(new Event("input"));
            } else focusRule();
          });
          results.append(match);
        }
      }
      if (!count) results.append(node("p","No matching rules."));
    }
    query.oninput = search;
    query.onkeydown = e => {
      if (e.isComposing) return;
      if (e.key === "Enter") results.querySelector("button")?.click();
      else if (e.key === "Escape" && query.value) {query.value = ""; search();}
      else return;
      e.preventDefault();
    };
    dialog.addEventListener("keydown",e => {
      if (e.defaultPrevented || e.isComposing || body.inert || body.hidden) return;
      if (showingHighlights() && e.key === "Escape") {
        e.preventDefault();
        live.highlights.cancel();
        return;
      }
      if (e.key === "F8" && !showingHighlights() && get("lint").querySelector("button")) {
        e.preventDefault();
        get("lint").querySelector("button").click();
        return;
      }
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const key = e.key.toLowerCase();
      if (showingHighlights()) {
        if (key === "s") live.highlights.save();
        else if (key === "f") dialog.querySelector("#hl-query").select();
        else if (key === "z" || key === "y") dialog.querySelector(e.shiftKey || key==="y" ? "#hl-tool-redo" : "#hl-tool-undo").click();
        else return;
        e.preventDefault();
        return;
      }
      if (key === "f") {
        const source = get("source"), find = get("find-text");
        if (!e.shiftKey && find && fields.contains(e.target)) {
          const selected = source.value.slice(source.selectionStart,source.selectionEnd);
          if (selected && !selected.includes("\n") && selected.length <= 256) {
            find.value = selected;
            find.dispatchEvent(new Event("input"));
          }
          find.focus();
          find.select();
        } else {query.focus(); query.select();}
      }
      else if (key === "s") get("save").click();
      else if (key === "z" || key === "y") get(e.shiftKey || key==="y" ? "redo" : "undo").click();
      else return;
      e.preventDefault();
    });
    // Move and copy rules. A child must stay below its group.
    function canMove(step) {
      const target = selected + step;
      if (selected<0 || target < 0 || target >= items().length) return false;
      const later = Math.max(selected,target);
      return items()[later].parent !== later-1;
    }
    function move(step) {
      if (!canMove(step)) return;
      const target = selected + step;
      const rules = items();
      [rules[selected],rules[target]] = [rules[target],rules[selected]];
      for (const item of rules) {
        if (item.parent === selected) item.parent = target;
        else if (item.parent === target) item.parent = selected;
      }
      change();
      redraw(target);
      focusRule();
    }
    get("up").onclick = () => move(-1);
    get("down").onclick = () => move(1);
    get("duplicate").onclick = () => {
      const item = items()[selected];
      if (!item) return;
      const copy = structuredClone(item);
      copy.name = item.name + " copy";
      copy.enabled = false;
      items().push(copy);
      change();
      redraw(items().length-1);
      get("name").select();
    };
    // Ask before losing changes, and close.
    function confirmAction(label, explain, action) {
      message(explain, true);
      get("accept").textContent = label;
      get("accept").onclick = () => {
        cancel();
        action();
      };
      get("actions").hidden = true;
      get("confirm").hidden = false;
      body.inert = true;
      get("cancel").focus();
    }
    function cancel() {
      body.inert = false;
      get("confirm").hidden = true;
      get("actions").hidden = false;
      message(dirty ? "Unsaved changes" : "");
      get("close").focus();
    }
    function close() {
      if (saving || (showingHighlights() && !live.highlights.cancel())) return;
      if (!get("confirm").hidden) return cancel();
      if (dirty) confirmAction("Discard changes","Close without saving your changes?",() => dialog.close());
      else dialog.close();
    }
    get("close").onclick = close;
    get("cancel").onclick = cancel;
    dialog.oncancel = event => { event.preventDefault(); if (showingHighlights()) live.highlights.cancel(); else close(); };
    let stopPainting;
    let stopTest;
    dialog.onclose = () => { clearLint(); stopPainting?.(); stopTest?.(); dialog.remove(); live?.onClose(); };
    get("path").textContent = path;
    document.body.append(dialog);
    dialog.showModal();

    function caption(item, index) {
      return "#" + (index + 1) + " " + (group(kind.value,item) ? "[Group] " : "") +
        (item.name || "(unnamed)") + (item.enabled ? "" : " · off");
    }
    function focusRule() {
      if (!live) return list.focus();
      tree.querySelector('[aria-current="true"]')?.focus();
    }
    function importButtons() {
      const report = node("dialog");
      report.id = "ae-import-review";
      report.setAttribute("aria-label","Import Mudlet buttons");
      report.append(node("h2","Import Mudlet buttons"),
        node("p","Choose the XML of a Mudlet package or profile you trust, or paste it. Only its button bars, menus and buttons are added. Bars that are off in the file stay off. Read the commands and Lua before saving."));
      const file = field(report,"Package or profile XML",node("input"));
      file.type = "file";
      file.accept = ".xml";
      const input = field(report,"Copied XML",node("textarea"));
      input.rows = 6;
      input.spellcheck = false;
      input.autocomplete = "off";
      const status = node("p");
      status.setAttribute("role","status");
      const apply = button("Add bars",async () => {
        try {
          const chosen = file.files[0];
          if (chosen?.size > mudletLimit) throw Error("Choose a file up to 8 MiB.");
          const {entries,omitted} = parseMudletButtons(chosen ? decodeMush(await chosen.arrayBuffer()).xml : input.value);
          if (!report.open || live?.isSecret()) return;
          const first = items().length;
          if (first+entries.length > 512) throw Error("A profile can have up to 512 buttons, bars and menus.");
          for (const item of entries) if (item.parent !== null) item.parent += first;
          items().push(...entries);
          report.close();
          change();
          redraw(first);
          focusRule();
          message(entries.length+(entries.length === 1 ? " entry" : " entries")+" added. "+(omitted.length ?
            "Commands of several lines were left out. Send them from Lua: "+[...new Set(omitted)].slice(0,8).join(", ") :
            "Save to use them."),omitted.length > 0);
        } catch (error) {
          status.textContent = error.message;
        }
      });
      report.append(status,button("Cancel",()=>report.close()),apply);
      report.onkeydown = e=>e.stopPropagation();
      report.oncancel = e=>e.stopPropagation();
      report.onclose = ()=>report.remove();
      dialog.append(report);
      report.showModal();
      file.focus();
    }
    // Choose a MUSHclient file and review what to take from it.
    get("import").onclick = () => {
      if (saving || live?.isSecret()) return;
      if (kind.value === "buttons" && !showingHighlights()) return importButtons();
      const colours = showingHighlights();
      const report = node("dialog");
      report.id = "ae-import-review";
      report.setAttribute("aria-label","Import MUSHclient XML");
      report.append(node("h2","Import MUSHclient XML"),
        node("p","Choose a trusted .MCL world or paste copied XML. Import connections separately in the launcher. Variables require individual selection. Only simple Send, Note and recognized repeat actions are rebuilt. Plugin code is skipped. Review rules for private data before adding them."),
        node("p","Import one section at a time. File order is the default. Rules that are off in the file stay off. Nothing runs until you save."));
      if (colours) report.replaceChildren(node("h2","Import highlights"),
        node("p","Choose a MUSHclient world or the XML of a Mudlet package or profile. Only colours, text styles and matching settings are imported. Commands are discarded. Use Triggers instead to retain supported actions. Highlights that are off in the file stay off."));
      const file = field(report,"World or XML file",node("input"));
      file.type = "file";
      file.accept = ".mcl,.xml";
      const input = field(report,"Copied XML",node("textarea"));
      input.rows = 4;
      input.spellcheck = false;
      input.autocomplete = "off";
      const split = field(report,"Split commands at semicolons and line breaks (resets preview)",node("input"));
      split.type = "checkbox";
      const captures = field(report,"Convert %1–%9 arguments (resets preview)",node("input"));
      captures.type = "checkbox";
      if (colours) split.parentElement.hidden = captures.parentElement.hidden = true;
      else report.append(node("p","Captures can send game text back to the server. Only enable rules you trust. Each argument must start with a letter or digit and contain only ASCII letters, digits, spaces, underscores or hyphens (256 characters maximum)."));
      const summary = node("p");
      summary.setAttribute("role","status");
      const section = field(report,"Section",node("select"));
      const sequence = field(report,"Use MUSHclient sequence order (lowest first, default 100)",node("input"));
      sequence.type = "checkbox";
      const previewRows = new Map();
      function orderedEntries(batch) {
        if (!batch.hasSequence || !sequence.checked) return batch.entries;
        // Stable sort preserves file order for ties. Leave the original
        // array intact for switching back without losing user selections.
        return batch.entries.slice().sort((a,b)=>(a.sequence ?? 10001)-(b.sequence ?? 10001));
      }
      sequence.onchange = () => {
        const batch = batches[section.selectedIndex];
        if (!batch) return;
        rows.replaceChildren(...orderedEntries(batch).map(entry=>previewRows.get(entry)));
        rows.scrollTop = 0;
      };
      const grouped = field(report,"Put colour-only triggers together in one group",node("input"));
      grouped.type = "checkbox";
      const preserve = field(report,"Keep original groups",node("input"));
      preserve.type = "checkbox";
      preserve.onchange = () => { if (preserve.checked) grouped.checked = false; };
      grouped.onchange = () => { if (grouped.checked) preserve.checked = false; };
      const exceptions = field(report,"Only skipped rules and warnings",node("input"));
      exceptions.type = "checkbox";
      const rows = node("ol");
      const selection = node("div");
      const filter = field(selection,"Filter rules",node("input"));
      filter.type = "search";
      filter.autocomplete = "off";
      filter.maxLength = 120;
      const selectVisible = button("Select visible",()=>setVisible(true));
      const clearVisible = button("Clear visible",()=>setVisible(false));
      selection.append(selectVisible,clearVisible);
      const selectable = new Map();
      function setVisible(checked) {
        for (const [entry,box] of selectable) {
          if (box.parentElement.hidden) continue;
          box.checked = checked;
          entry.excluded = !checked;
        }
        updateSelection();
      }
      function updateSelection() {
        let selected = 0, hidden = 0, visible = 0, canGroup = false;
        for (const [entry,box] of selectable) {
          const shown = !box.parentElement.hidden;
          if (shown) visible++;
          if (entry.excluded) continue;
          selected++;
          if (!shown) hidden++;
          if (colourOnly(entry)) canGroup = true;
        }
        grouped.disabled = !canGroup;
        clearVisible.disabled = !visible;
        selectVisible.disabled = !visible || batches[section.selectedIndex]?.type==="scripts";
        apply.disabled = !selected;
        summary.textContent = summary.dataset.totals+" · "+selected+" selected"+(hidden ? " ("+hidden+" hidden)" : "");
      }
      exceptions.onchange = filter.oninput = () => {
        const term = filter.value.trim().toLowerCase();
        for (const row of rows.children)
          row.hidden = (exceptions.checked && !row.dataset.issue) || (!!term && !row.textContent.toLowerCase().includes(term));
        updateSelection();
      };
      let batches = [], serial = 0, mudlet = false;
      function clear() {
        serial++;
        batches = [];
        selection.hidden = true;
        selectable.clear();
        apply.disabled = true;
        section.replaceChildren();
        previewRows.clear();
        sequence.parentElement.hidden = section.parentElement.hidden = preserve.parentElement.hidden = grouped.parentElement.hidden = exceptions.parentElement.hidden = true;
        preserve.checked = grouped.checked = false;
        rows.replaceChildren();
        summary.textContent = "";
      }
      function showSection(focusEntry) {
        const batch = batches[section.selectedIndex];
        previewRows.clear();
        sequence.parentElement.hidden = !batch.hasSequence;
        sequence.checked = false;
        const remapping = batch.entries.includes(focusEntry);
        selection.hidden = false;
        selectable.clear();
        if (!remapping) filter.value = "";
        const scrollTop = remapping ? rows.scrollTop : 0;
        rows.replaceChildren();
        preserve.checked = grouped.checked = false;
        if (!remapping) exceptions.checked = false;
        const assigned = new Set(data.keys.map(rule=>rule.data?.join(",")));
        const taken = new Set(assigned);
        let refocus;
        preserve.parentElement.hidden = !batch.entries.some(e=>e.folder && !e.problem);
        grouped.parentElement.hidden = colours || !batch.entries.some(colourOnly);
        let count = 0, warnings = 0;
        for (const entry of batch.entries) {
          const {name,expression,command,options,warning} = entry;
          const binding = batch.type==="keys" && !entry.problem;
          entry.conflict = "";
          if (binding) {
            if (!entry.data) entry.conflict = "Choose a shortcut.";
            else if (taken.has(entry.data.join(","))) entry.conflict = "Shortcut already assigned in this draft or section.";
            else taken.add(entry.data.join(","));
          }
          const problem = entry.problem || entry.conflict;
          const row = node("li");
          const title = node("strong",name);
          if (options?.colorizer || entry.highlight) {
            const {bold,italic,underline,fg,bg}=entry.highlight ?? {};
            const [text,back]=options?.colorizer?.map(mushHex) ?? [fg,bg];
            const swatch = node("span"," Aa ");
            if (text!=="none") swatch.style.color = text;
            if (back!=="none") swatch.style.backgroundColor = back;
            swatch.style.fontWeight = bold ? "bold" : "normal";
            if (italic) swatch.style.fontStyle="italic";
            if (underline) swatch.style.textDecoration="underline";
            title.append(" ",swatch," "+(text==="none"?"Original text":text)+" on "+(back==="none"?"original background":back));
            if (bold) title.append(" · Bold");
            if (underline) title.append(" · Underline");
            if (italic) title.append(" · Italic");
          }
          if (!problem) {
            const box = node("input");
            box.type = "checkbox";
            box.checked = !entry.excluded;
            box.setAttribute("aria-label","Import "+name);
            box.onchange = () => { entry.excluded = !box.checked; updateSelection(); };
            selectable.set(entry,box);
            row.append(box);
          }
          if (entry.highlight) {
            title.append(entry.highlight.mode==="wildcard" ? " · Wildcard line" : entry.highlight.firstOnly ? " · First match" : " · All matches");
            title.append(entry.highlight.caseSensitive ? " · Match case" : " · Ignore case");
          }
          if (entry.disabled) title.append(" · Disabled");
          row.append(title);
          previewRows.set(entry,row);
          if (batch.hasSequence && entry.sequence!==undefined)
            row.append(node("span"," · Sequence "+entry.sequence));
          if (entry.folder) row.append(node("span"," · Group "+entry.folder));
          if (binding) {
            const capture = recordShortcut((chord,label)=>{
              if (assigned.has(chord.join(",")) || batch.entries.some(other=>
                  other!==entry && other.data?.join(",")===chord.join(","))) {
                summary.textContent = "Shortcut already assigned. Record a different shortcut.";
                return;
              }
              entry.data = chord;
              entry.label = label;
              showSection(entry);
            });
            capture.setAttribute("aria-label","Record shortcut for "+name);
            if (entry===focusEntry) refocus = capture;
            row.append(node("div",(entry.action || "Send")+" → "+command),capture);
            if (entry.label) row.append(node("span",entry.label));
          }
          if (entry.unbound) row.append(node("div","Unbound key"));
          else if (problem) row.append(node("div",(entry.problem ? "Skipped — " : "Not selected — ")+problem));
          else if (!binding) row.append(node("div",[expression,entry.translated && "Rebuilt "+entry.translated,entry.output ? "Local output" : "",command,warning].filter(Boolean).join(" → ")));
          if (!problem && options?.hide_output) row.append(node("div","Hide line in console"));
          if (!problem && options?.omit_log) row.append(node("div","Omit line from transcript"));
          if ((problem && !entry.unbound) || warning) row.dataset.issue = "true";
          if (!problem) count++;
          if (warning) warnings++;
          rows.append(row);
        }
        const unbound = batch.entries.filter(entry=>entry.unbound).length;
        // Nothing is wrong with these. MUSHclient puts 17 named macros in every world.
        const waiting = batch.entries.filter(entry=>entry.conflict).length;
        const skipped = batch.entries.length-count-unbound-waiting;
        summary.dataset.totals = (batch.notice ? batch.notice+" " : "")+(batch.encoding ? batch.encoding+" · " : "")+count+" "+(batch.type==="scripts" ? (count===1 ? "variable" : "variables") : count===1 ? types[batch.type][1] : batch.type)+" ready · "+skipped+" skipped"+
          (waiting ? " · "+waiting+(waiting===1 ? " needs" : " need")+" a shortcut" : "")+
          (unbound ? " · "+unbound+" unbound" : "")+
          (warnings ? " · "+warnings+(warnings===1 ? " command omitted" : " commands omitted") : "");
        exceptions.parentElement.hidden = !warnings && !skipped && !waiting;
        if (exceptions.parentElement.hidden || (refocus && !focusEntry.conflict)) exceptions.checked = false;
        exceptions.onchange();
        rows.scrollTop = scrollTop;
        if (refocus?.parentElement.hidden) filter.focus();
        else refocus?.focus();
      }
      section.onchange = () => showSection();
      const preview = button("Preview",async()=>{
        clear();
        const token = serial;
        try {
          const chosen = file.files[0];
          if (chosen?.size > (colours ? mudletLimit : mushLimit)) throw Error("Choose a file up to "+(colours ? 8 : 2)+" MiB.");
          const {xml,encoding} = chosen ? decodeMush(await chosen.arrayBuffer()) : {xml:input.value};
          if (!report.open || token!==serial || live?.isSecret()) return;
          mudlet = colours && /<MudletPackage[\s>]/.test(xml);
          batches = mudlet ? readMudletColours(xml) : readMush(xml,split.checked,captures.checked,data.scripts,colours);
          if (colours) {
            batches = batches.filter(batch=>batch.type==="triggers");
            if (!batches.length) throw Error("No MUSHclient triggers found. Import other rules from their own tabs.");
            for (const batch of batches) for (const entry of batch.entries) {
              if (entry.problem) continue;
              const {expression:pattern,name,style,mode,caseSensitive,firstOnly} = entry;
              if (/[\x7f-\x9f]/.test(pattern+name+(entry.folder || ""))) {
                entry.problem="Unsupported control character.";
                continue;
              }
              if (mode==="simple" ? !live.highlights.simplePattern(pattern) : Array.from(pattern).length>512) {
                entry.problem="Use Triggers for longer patterns or complex regex.";
                continue;
              }
              if (entry.omitted) entry.warning="Command omitted. Only the highlight will be imported.";
              entry.highlight={name:/^Imported trigger [0-9]+$/.test(name) ? pattern : name,pattern,...style,caseSensitive,mode,firstOnly,enabled:!entry.disabled};
            }
          }
          if (encoding) batches.forEach(batch=>batch.encoding = encoding);
          for(const batch of batches) section.add(new Option((batch.label || types[batch.type][0])+" ("+batch.entries.length+")"));
          section.parentElement.hidden = batches.length<2;
          showSection();
        } catch (error) {
          if (token===serial && report.open) summary.textContent = error.message;
        }
      });
      const apply = button(colours ? "Add to Highlights" : "Add rules",()=>{
        const batch = batches[section.selectedIndex];
        if (!batch || apply.disabled || live?.isSecret()) return;
        if (colours) {
          const rules=orderedEntries(batch).filter(e=>e.highlight && !e.excluded).map(e=>({...e.highlight,folder:preserve.checked?e.folder:undefined}));
          const error=live.highlights.importColours(rules,mudlet ? "Mudlet highlights" : "MUSHclient colours");
          if (error) summary.textContent=error;
          else report.close();
          return;
        }
        kind.value = batch.type;
        const start = items().length;
        let count = 0;
        const includeGroup = grouped.checked && !grouped.disabled;
        if (includeGroup) {
          const folder = {name:"MUSHclient colours",parent:null,enabled:true,source:"",data:[]};
          items().push(folder);
          collapsed.add(folder);
        }
        const folders = new Map();
        for (const {name,expression,command,problem,conflict,excluded,disabled,options,warning,data,source,folder} of orderedEntries(batch)) {
          if (problem || conflict || excluded) continue;
          const member = includeGroup && colourOnly({options,command,warning});
          let parent = member ? start : null;
          if (preserve.checked && folder) {
            if (!folders.has(folder)) {
              folders.set(folder,items().length);
              items().push({name:folder,parent:null,enabled:true,source:"",data:types[batch.type][3]()});
            }
            parent = folders.get(folder);
          }
          const base = {name,parent,enabled:!disabled};
          if (batch.type==="scripts") items().push({...base,data:null,source});
          else if (batch.type==="keys" || batch.type==="timers") items().push({...base,data,source});
          else if (batch.type==="aliases") items().push({...base,data:expression,source});
          else items().push({...base,data:[{regex:expression}],source,options});
          count++;
        }
        change();
        report.close();
        redraw(start);
        focusRule();
        message("Added "+count+" rules. Save to use them. Undo removes this batch.");
      });
      input.oninput = () => { file.value = ""; clear(); };
      split.onchange = captures.onchange = () => { if (file.files.length || input.value) preview.click(); };
      file.onchange = () => { input.value = ""; clear(); if (file.files.length) preview.click(); };
      clear();
      report.append(preview,selection,summary,rows,apply,button("Cancel",()=>report.close()));
      report.onkeydown = e => {
        e.stopPropagation();
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase()==="s") e.preventDefault();
      };
      report.onclose = () => { clear(); report.remove(); };
      dialog.append(report);
      report.showModal();
      input.focus();
    };
    // Parents precede children, so one pass finds the first disabled parent.
    get("statistics").onclick = () => {
      const report = node("dialog");
      report.id = "ae-report";
      report.setAttribute("aria-labelledby","ae-report-title");
      report.innerHTML = `
        <header><h2 id="ae-report-title">Automation statistics</h2><button type="button" autofocus>Back</button></header>
        <p>Current draft, including unsaved edits. Counts describe rule settings, not how often rules ran.</p>
        <div><table><thead><tr><th>Category</th><th>Groups</th><th>Ready</th><th>Off</th><th>Blocked</th></tr></thead>
        <tbody></tbody></table></div>
        <p>Ready rules and their parents are enabled. Blocked rules are enabled under a disabled parent. Groups are counted separately.</p>
        <button id="ae-check-all" type="button">Check all Lua</button>
        <p role="status">Check syntax without saving or running code. Includes disabled rules and trigger conditions.</p>
        <section aria-label="Lua diagnostics"></section>
        <h3>Inspect rules</h3>
        <div id="ae-report-filters">
          <select aria-label="Rule status"><option value="inactive">Off or blocked</option>
            <option value="0">Groups</option><option value="1">Ready</option>
            <option value="2">Off</option><option value="3">Blocked</option></select>
          <select aria-label="Rule category"><option value="">All categories</option></select>
          <input type="search" aria-label="Search by name" placeholder="Search by name">
        </div>
        <span aria-live="polite"></span>
        <section aria-label="Matching rules"></section>
        <button type="button" id="ae-report-more">Show more</button>`;
      report.querySelector("button").onclick = () => report.close();
      report.onkeydown = event => event.stopPropagation();
      report.oncancel = event => event.stopPropagation();
      report.onclose = () => report.remove();
      const rows = report.querySelector("tbody");
      const [state,category] = report.querySelectorAll("select");
      const search = report.querySelector("input");
      const matches = report.querySelector('[aria-label="Matching rules"]');
      const more = report.querySelector("#ae-report-more");
      const entries = [];
      const check = report.querySelector("#ae-check-all");
      check.onclick = async () => {
        check.disabled = true;
        const status = report.querySelector('[role="status"]');
        const results = report.querySelector('[aria-label="Lua diagnostics"]');
        results.replaceChildren();
        let checked = 0, skipped = 0, invalid = 0;
        // Serial checks keep only one compiler request in flight. The modal
        // prevents edits while scanning. Never infer a rule from its name.
        for (const [type,index,fieldName,draft] of luaDrafts()) {
          if (!dialog.open || !report.open) return;
          if (new TextEncoder().encode(draft).length > 256*1024) {
            skipped++;
            continue;
          }
          status.textContent = "Checking Lua field "+(checked+1)+"…";
          let issue;
          try {
            issue = await invoke("check_automation_lua",{draft});
          } catch {
            if (report.open) {
              status.textContent = "Check interrupted after "+checked+" fields. Save still validates Lua.";
              check.disabled = false;
            }
            return;
          }
          if (!dialog.open || !report.open) return;
          checked++;
          if (!issue?.line || ++invalid > 100) continue;
          const line = Math.min(issue.line,draft.split("\n").length);
          const label = types[type][0]+" #"+(index+1)+" "+(data[type][index].name || "(unnamed)")+
            " · "+fieldName+" · Line "+line+" · "+issue.reason;
          const row = node("div");
          row.append(button(label,() => {
            jump(type,index);
            const source = fields.querySelector('textarea[aria-label="'+fieldName+'"]');
            if (source) selectLuaLine(source,line);
          }));
          results.append(row);
        }
        status.textContent = "Checked "+checked+" Lua fields. Syntax errors found "+invalid+"."+
          (invalid>100 ? " First 100 shown." : "")+
          (skipped ? " Skipped "+skipped+" fields larger than 256 KiB. Save checks those too." : "");
        check.disabled = false;
      };
      const totals = [0,0,0,0];
      let filtered = [];
      function showMore() {
        const start = matches.childElementCount;
        for (const {type,index,status,parent} of filtered.slice(start,start+50)) {
          const item = node("div");
          const link = i => button("#"+(i+1)+" "+(data[type][i].name || "(unnamed)"),()=>jump(type,i));
          item.append(types[type][0],link(index));
          if (status === 3) item.append("blocked by",link(parent));
          else if (status === 0) item.append(data[type][index].enabled ? "Group" : "Group · off");
          else item.append(status === 1 ? "Ready" : "Off");
          matches.append(item);
        }
        more.hidden = matches.childElementCount >= filtered.length;
        report.querySelector('[aria-live]').textContent = matches.childElementCount+" of "+filtered.length+" shown";
        if (start) matches.children[start]?.querySelector("button").focus();
      }
      function inspect() {
        const query = search.value.trim().toLowerCase();
        filtered = entries.filter(({type,index,status}) =>
          (!category.value || category.value === type) &&
          (state.value === "inactive" ? status >= 2 : status === Number(state.value)) &&
          (!query || (data[type][index].name || "(unnamed)").toLowerCase().includes(query)));
        matches.replaceChildren();
        showMore();
      }
      more.onclick = showMore;
      search.oninput = state.onchange = category.onchange = inspect;
      function row(title, counts, type = "") {
        const tr = node("tr");
        tr.append(node("th",title));
        counts.forEach((count,status) => {
          const cell = node("td");
          if (count) {
            const drill = button(String(count),() => {
              category.value = type;
              state.value = String(status);
              search.value = "";
              inspect();
              search.focus();
            });
            drill.setAttribute("aria-label", title+" · "+state.options[status+1].text+" · "+count);
            cell.append(drill);
          } else cell.textContent = "0";
          tr.append(cell);
        });
        rows.append(tr);
      }
      function jump(type, index) {
        report.close();
        kind.value = type;
        redraw(index);
        focusRule();
      }
      for (const [type,[title]] of Object.entries(types)) {
        const counts = [0,0,0,0], blocker = [];
        const rules = data[type];
        rules.forEach((rule,index) => {
          const parent = blocker[rule.parent];
          blocker[index] = parent ?? (rule.enabled ? undefined : index);
          const status = group(type,rule) ? 0 : !rule.enabled ? 2 : parent == null ? 1 : 3;
          counts[status]++;
          entries.push({type,index,status,parent});
        });
        counts.forEach((count,i)=>totals[i]+=count);
        category.add(new Option(title,type));
        row(title,counts,type);
      }
      row("Total",totals);
      inspect();
      dialog.append(report);
      report.showModal();
    };
    // The list of rules: a tree in a running game, a plain list in the launcher.
    function updateRow(control, item) {
      const label = item.name || "(unnamed)";
      const symbol = group(kind.value,item) ? "▰" : item.enabled ? "●" : "○";
      const marker = node("span",symbol);
      marker.setAttribute("aria-hidden","true");
      control.replaceChildren(marker,label);
      control.title = label + (item.enabled ? " (enabled)" : " (disabled)");
      control.classList.toggle("ae-off",!item.enabled);
      control.setAttribute("aria-label",control.title);
    }
    function buildTree() {
      const rules = items();
      const branches = new Set(rules.map(rule => rule.parent));
      const containers = [], rows = [];
      const root = node("h3",types[kind.value][0]);
      tree.replaceChildren(root);
      for (let ancestor = rules[selected]?.parent; ancestor != null; ancestor = rules[ancestor].parent) {
        collapsed.delete(rules[ancestor]);
      }
      rules.forEach((item,i) => {
        const row = button("",e => {
          e.preventDefault();
          rows[selected]?.removeAttribute("aria-current");
          selected = i;
          choices.set(kind.value,item);
          row.setAttribute("aria-current","true");
          edit();
        });
        rows.push(row);
        updateRow(row,item);
        if (i === selected) row.setAttribute("aria-current","true");
        const parent = containers[item.parent] || tree;
        if (!branches.has(i)) return parent.append(row);
        const branch = node("details"), title = node("summary");
        title.append(row);
        branch.append(title);
        branch.open = !collapsed.has(item);
        branch.ontoggle = () => {
          if (branch.open) collapsed.delete(item);
          else collapsed.add(item);
        };
        containers[i] = branch;
        parent.append(branch);
      });
      rows[selected]?.scrollIntoView({block:"nearest"});
    }
    function redraw(index) {
      selected = index;
      for (const tab of tabs.children) {
        tab.setAttribute("aria-pressed", String(tab.dataset.kind === kind.value));
      }
      if (live) {
        choices.set(kind.value,items()[index]);
        iconButton(get("add"),"add","New " + types[kind.value][1]);
        buildTree();
        return edit();
      }
      const depths = [];
      list.replaceChildren();
      items().forEach((item,i) => {
        depths[i] = item.parent == null ? 0 : depths[item.parent] + 1;
        const text = "  ".repeat(depths[i]) + caption(item,i);
        const option = new Option(text,String(i));
        option.title = text;
        list.add(option);
      });
      list.selectedIndex = index;
      edit();
    }
    function control(parent, caption, value, set, tag = "input") {
      const input = field(parent,caption,node(tag));
      input.value = value;
      input.spellcheck = false;
      input.oninput = () => {
        set(input.value);
        change(input);
      };
      input.onblur = () => {typing = null;};
      return input;
    }
    // Edit Lua: syntax checks, brackets, completion, find and replace.
    function* luaDrafts() {
      for (const type of Object.keys(types)) {
        for (const [index,item] of data[type].entries()) {
          if (type === "triggers") {
            for (const [i,pattern] of item.data.entries()) {
              if (pattern.lua_condition?.trim()) yield [type,index,"Lua condition "+(i+1),pattern.lua_condition];
            }
          }
          if (item.source?.trim()) yield [type,index,"Lua source",item.source];
        }
      }
    }
    function selectLuaLine(source,line) {
      const draft = source.value;
      let start = 0;
      for (let i=1;i<line;i++) start = draft.indexOf("\n",start)+1;
      const end = draft.indexOf("\n",start);
      source.focus();
      source.setSelectionRange(start,end<0 ? draft.length : end);
      scrollToOffset(source,start);
    }
    let lintVersion = 0, lintTimer, lastField;
    const lint = get("lint");
    function clearLint() {
      ++lintVersion;
      clearTimeout(lintTimer);
      lastField?.removeAttribute("aria-invalid");
      lastField = null;
      lint.replaceChildren();
    }
    function watchLua(source, item) {
      luaKeys(source,{
        bracket:source.id==="ae-source",
        blocked:()=>!!live?.isSecret(),
        tell:message,
        layer:()=>source.parentElement.querySelector(".ae-lines"),
        put(from,to,block,left,right = left,direction = "none") {
          typing = null;
          source.setRangeText(block,from,to);
          source.setSelectionRange(left,right,direction);
          source.dispatchEvent(new Event("input",{bubbles:true}));
          typing = null;
        },
      });
      source.addEventListener("input", () => {
        clearLint();
        const version = lintVersion;
        const current = () => version === lintVersion && dialog.open && fields.contains(source) && !showingHighlights();
        if (!source.value.trim()) return;
        lintTimer = setTimeout(async () => {
          if (!current()) return;
          const draft = source.value;
          if (new TextEncoder().encode(draft).length > 256*1024) {
            lint.textContent = "Large draft. Syntax checked on save.";
            return;
          }
          try {
            const issue = await invoke("check_automation_lua",{draft});
            if (!current() || source.value !== draft || !issue?.line) return;
            const line = Math.min(issue.line,draft.split("\n").length);
            const jump = button("",() => {
              if (!current() || source.value !== draft) return;
              selectLuaLine(source,line);
            });
            jump.textContent = (item.name || "Unnamed rule")+" · "+source.getAttribute("aria-label")+" · Line "+line+" · "+issue.reason+" (F8)";
            jump.setAttribute("aria-keyshortcuts","F8");
            lastField = source;
            source.setAttribute("aria-invalid","true");
            lint.replaceChildren(jump);
          } catch {
            if (current()) lint.textContent = "Live syntax check unavailable. Save still checks Lua.";
          }
        },400);
      });
    }
    function sourceSearch(source) {
      const bar = node("div"), find = node("input"), count = node("span");
      bar.className = "ae-row";
      bar.id = "ae-find";
      find.id = "ae-find-text";
      find.type = "search";
      find.placeholder = "Find in Lua (Ctrl+F)";
      find.setAttribute("aria-label", "Find in Lua");
      find.autocomplete = "off";
      find.spellcheck = false;
      count.setAttribute("role", "status");
      const prev = button("Previous", () => step(-1));
      const next = button("Next", () => step(1));
      const replaceRow = node("div"), replacement = node("input");
      replaceRow.className = "ae-row";
      replaceRow.id = "ae-replace";
      replaceRow.hidden = true;
      replacement.id = "ae-replace-text";
      replacement.placeholder = "Replace with";
      replacement.setAttribute("aria-label", "Replace with");
      replacement.autocomplete = "off";
      replacement.spellcheck = false;
      const replaceOne = button("Replace", () => replace(false));
      const replaceAll = button("Replace all", () => replace(true));
      const preview = button("Preview all…", previewChanges);
      replaceRow.append(replacement, replaceOne, preview, replaceAll);
      const toggle = button("Replace…", () => showReplace(replaceRow.hidden));
      toggle.title = "Find and replace (Ctrl+H)";
      toggle.setAttribute("aria-controls", replaceRow.id);
      toggle.setAttribute("aria-expanded", "false");
      function showReplace(open) {
        replaceRow.hidden = !open;
        toggle.setAttribute("aria-expanded", String(open));
        const target = open && find.value ? replacement : find;
        target.focus();
        target.select();
      }
      const goRow = node("div"), position = node("input"), feedback = node("span");
      goRow.className = "ae-row";
      goRow.id = "ae-goto";
      goRow.hidden = true;
      position.id = "ae-position";
      position.placeholder = "Line or line:column";
      position.setAttribute("aria-label","Line or line and column");
      position.autocomplete = "off";
      position.spellcheck = false;
      position.maxLength = 24;
      feedback.setAttribute("role","status");
      const go = button("Go to line…", () => showGo(goRow.hidden));
      go.title = "Go to line (Ctrl+G)";
      go.setAttribute("aria-keyshortcuts","Control+G");
      go.setAttribute("aria-controls",goRow.id);
      go.setAttribute("aria-expanded","false");
      // Display the moving end of a backwards selection. Match Go to
      // line's Unicode columns, including tabs and supplementary characters.
      const cursor=node("span");
      cursor.id="ae-cursor";
      const label=source.closest("label");
      const heading=node("span");
      heading.className="ae-source-heading";
      heading.append(label.firstChild,cursor);
      label.prepend(heading);
      function caretLine(text) {
        const caret=source.selectionDirection==="backward" ? source.selectionStart : source.selectionEnd;
        let start=0, line=1;
        for(let end=text.indexOf("\n");end>=0 && end<caret;end=text.indexOf("\n",start)) {
          line++;
          start=end+1;
        }
        return {line,start,caret};
      }
      function length(text,from,to) {
        let n=0;
        for(let i=from;i<to;i+=text.codePointAt(i)>0xffff?2:1) n++;
        return n;
      }
      let scheduled=false;
      function updateCursor() {
        scheduled=false;
        if (!source.isConnected) return;
        const text=source.value;
        const {line,start,caret}=caretLine(text);
        const selected=length(text,source.selectionStart,source.selectionEnd);
        cursor.textContent="Ln "+line+", Col "+(length(text,start,caret)+1)+(selected?" · "+selected+" selected":"");
      }
      function queueCursor() {
        if (scheduled) return;
        scheduled=true;
        requestAnimationFrame(updateCursor);
      }
      for(const type of ["input","selectionchange","select","keyup","click","focus"])
        source.addEventListener(type,queueCursor);
      queueCursor();
      function showGo(open) {
        goRow.hidden = !open;
        go.setAttribute("aria-expanded",String(open));
        if (!open) return source.focus();
        const text = source.value;
        const {line,start}=caretLine(text);
        let total=line;
        for(let i=text.indexOf("\n",start);i>=0;i=text.indexOf("\n",i+1)) total++;
        position.value = String(line);
        feedback.textContent = total+" "+(total===1 ? "line" : "lines")+" · +3 or -3 for relative jumps";
        position.focus();
        position.select();
      }
      function navigate() {
        const match = /^([+-]?\d+)(?::(\d+))?$/.exec(position.value.trim());
        function invalid(message) {
          feedback.textContent = message;
          position.focus();
          position.select();
        }
        if (!match || !Number(match[1]) || Number(match[2])===0) return invalid("Enter a line such as 7 or 7:3.");
        const text = source.value;
        let start = 0;
        const target=Number(match[1])+(/^[+-]/.test(match[1]) ? caretLine(text).line : 0);
        if(target<1) return invalid("Line outside this rule.");
        for (let i = 1; i < target; i++) {
          start = text.indexOf("\n",start)+1;
          if (!start) return invalid("Line outside this rule.");
        }
        const newline = text.indexOf("\n",start);
        let end = newline < 0 ? text.length : newline;
        if (match[2]) {
          // Textarea offsets count UTF-16 units. A supplementary character
          // still takes one editor column.
          for (let i = 1; i < Number(match[2]); i++) {
            if (start === end) return invalid("Column outside this line.");
            start += text.codePointAt(start)>0xffff ? 2 : 1;
          }
          end = start;
        }
        showGo(false);
        source.setSelectionRange(start,end);
        scrollToOffset(source,start);
      }
      position.onkeydown = e => {
        if (e.isComposing || !["Enter","Escape"].includes(e.key)) return;
        e.preventDefault();
        if (e.key==="Enter") navigate();
        else showGo(false);
      };
      goRow.append(position,button("Go",navigate),feedback);
      const commands=node("select");
      commands.setAttribute("aria-label","Edit Lua lines");
      commands.add(new Option("Edit lines…",""));
      commands.add(new Option("Indent (Ctrl+])","indent"));
      commands.add(new Option("Outdent (Ctrl+[)","outdent"));
      commands.add(new Option("Toggle comment (Ctrl+/)","comment"));
      commands.add(new Option("Move up (Alt+↑)","moveUp"));
      commands.add(new Option("Move down (Alt+↓)","moveDown"));
      commands.add(new Option("Copy above (Alt+Shift+↑)","copyUp"));
      commands.add(new Option("Copy below (Alt+Shift+↓)","copyDown"));
      commands.add(new Option("New line above (Ctrl+Shift+Enter)","above"));
      commands.add(new Option("New line below (Ctrl+Enter)","below"));
      commands.add(new Option("Delete lines (Ctrl+Shift+K)","deleteLines"));
      commands.add(new Option("Matching bracket (Ctrl+Shift+\\)","bracket"));
      commands.onchange = () => {
        if (commands.value) editLines(source,commands.value);
        commands.selectedIndex=0;
      };
      function filter(label) {
        const option = button(label,()=>{
          option.setAttribute("aria-pressed",String(option.getAttribute("aria-pressed")!=="true"));
          scan(true);
        });
        option.setAttribute("aria-pressed","false");
        return option;
      }
      const exact=filter("Match case"), whole=filter("Whole word");
      const codeOnly = filter("Code only");
      codeOnly.title = "Skip comments and quoted strings in Lua";
      bar.append(find, count, prev, next, exact, whole, codeOnly, toggle, go, commands, replaceRow, goRow);
      source.closest("label").before(bar);
      let matches = [], index = 0;
      function previewChanges() {
        if (!matches.length) return;
        const value = source.value, insert = replacement.value, needle = find.value;
        const report = node("dialog");
        report.id = "ae-preview";
        report.setAttribute("aria-labelledby","ae-preview-title");
        const heading = node("h2","Preview replacements");
        heading.id = "ae-preview-title";
        const back = button("Back",()=>report.close());
        back.autofocus = true;
        const apply = button("Replace all in draft",()=>{
          report.close();
          if (source.isConnected && value === source.value && needle === find.value && insert === replacement.value)
            replace(true);
        });
        const large = value.length + (insert.length-needle.length)*matches.length > 8*1024*1024;
        apply.disabled = large;
        const note = node("p", (large ? "Result too large." : "Replace all affects every page in one undo step.") +
          " Choose a line to select the match without editing.");
        const list = node("ol");
        list.tabIndex = 0;
        const clip = text => text.length > 160 ? text.slice(0,157)+"…" : text;
        const size = 50;
        const range = node("span");
        range.setAttribute("role","status");
        const earlier = button("Previous page",()=>showPage(page-1));
        const later = button("Next page",()=>showPage(page+1));
        earlier.hidden = later.hidden = matches.length <= size;
        // Cache one cursor per visited page. Count code points like Go to
        // line, but use textarea offsets when selecting the exact match.
        const starts = [{offset:0,line:1,column:1}];
        let page;
        function showPage(number) {
          page = number;
          const first = number*size, limit = Math.min(first+size,matches.length);
          let {offset,line,column} = starts[number];
          list.replaceChildren();
          for (let i=first; i<limit; i++) {
            const pos = matches[i];
            while (offset < pos) {
              if (value[offset]==="\n") { line++; column=1; }
              else column++;
              offset += value.codePointAt(offset)>0xffff ? 2 : 1;
            }
            const row = node("li");
            const end = pos + needle.length;
            const left = value.slice(Math.max(0,pos-36),pos).split("\n").pop();
            const right = value.slice(end,end+36).split("\n")[0];
            const jump = button("Line "+line+":"+column,()=>{
              report.close();
              if (!source.isConnected || value!==source.value || needle!==find.value || matches[i]!==pos) return;
              index = i;
              highlight();
            });
            row.append(jump,node("code",left),node("del",clip(value.slice(pos,end)))," → ",
              node("ins",insert ? clip(insert) : "(delete)"),node("code",right));
            list.append(row);
          }
          starts[number+1] = {offset,line,column};
          list.scrollTop = 0;
          earlier.disabled = !first;
          later.disabled = limit===matches.length;
          range.textContent = first+1+"–"+limit+" of "+matches.length;
          if (report.open) list.focus();
        }
        showPage(0);
        report.append(heading,note,earlier,later,range,list,back,apply);
        report.onkeydown = e => e.stopPropagation();
        report.oncancel = e => e.stopPropagation();
        report.onclose = () => report.remove();
        dialog.append(report);
        report.showModal();
      }
      function replace(all) {
        if (!matches.length) return;
        const value = source.value, insert = replacement.value, length = find.value.length;
        const start = matches[index];
        // Bound expansion from short, repeated matches before building a string.
        if (value.length + (insert.length-length)*(all ? matches.length : 1) > 8*1024*1024) {
          count.textContent = "Result too large";
          return;
        }
        if (all) {
          const parts = [];
          let offset = 0;
          for (const pos of matches) {
            parts.push(value.slice(offset,pos),insert);
            offset = pos + length;
          }
          parts.push(value.slice(offset));
          source.value = parts.join("");
        } else {
          source.setRangeText(insert,start,start+length,"end");
        }
        // One undo entry per operation, independent of nearby typing.
        typing = null;
        source.dispatchEvent(new Event("input",{bubbles:true}));
        typing = null;
        if (!all && matches.length) {
          index = matches.findIndex(pos => pos >= start+insert.length);
          if (index < 0) index = 0;
          highlight();
        }
        replacement.focus({preventScroll:true});
      }
      function highlight() {
        count.textContent = !find.value ? "" : matches.length ? (index+1)+" of "+matches.length : "No matches";
        next.disabled = prev.disabled = replaceOne.disabled = preview.disabled = replaceAll.disabled = !matches.length;
        if (!matches.length) return;
        const start = matches[index];
        source.setSelectionRange(start, start + find.value.length);
        scrollToOffset(source,start);
        if (document.activeElement !== find) source.focus({preventScroll:true});
      }
      function step(delta) {
        if (!matches.length) return;
        index = (index + delta + matches.length) % matches.length;
        highlight();
      }
      function scan(select) {
        matches = [];
        if (find.value) {
          const literal = escapeLiteral(find.value);
          const word = String.raw`[\p{L}\p{M}\p{N}_]`;
          const expression = whole.getAttribute("aria-pressed")==="true"
            ? "(?<!"+word+")"+literal+"(?!"+word+")" : literal;
          const pattern = new RegExp(expression,exact.getAttribute("aria-pressed")==="true" ? "gu" : "giu");
          const text = source.value;
          const excluded = codeOnly.getAttribute("aria-pressed")==="true"
            ? draftSyntax.get(source)?.excluded : [];
          if (!excluded) {
            count.textContent = "Draft too large for Code only";
            next.disabled = prev.disabled = replaceOne.disabled = preview.disabled = replaceAll.disabled = true;
            return;
          }
          // Search each code region separately so even a match spanning a
          // quote or a comment delimiter cannot change non-code text.
          let start = 0;
          for (let i=0; i<=excluded.length; i+=2) {
            const end = excluded[i] ?? text.length;
            if (start < end) {
              const region = text.slice(start,end);
              for (const match of region.matchAll(pattern)) matches.push(start + match.index);
            }
            start = excluded[i+1];
          }
        }
        index = 0;
        if (select) highlight();
        else {
          count.textContent = find.value ? matches.length + (matches.length===1 ? " match" : " matches") : "";
          next.disabled = prev.disabled = replaceOne.disabled = preview.disabled = replaceAll.disabled = !matches.length;
        }
      }
      find.oninput = () => scan(true);
      source.addEventListener("input", () => scan(false));
      const keydown = e => {
        if (!e.isComposing && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "g") {
          e.preventDefault();
          showGo(true);
          return;
        }
        if (!e.isComposing && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "h") {
          e.preventDefault();
          const selected = source.value.slice(source.selectionStart,source.selectionEnd);
          if (e.target === source && selected && !selected.includes("\n") && selected.length <= 256) {
            find.value = selected;
            scan(true);
          }
          showReplace(true);
          return;
        }
        if (e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
        if (e.key === "F3" || (e.target === find && e.key === "Enter")) step(e.shiftKey ? -1 : 1);
        else if (e.target === replacement && e.key === "Enter") replace(false);
        else if ((e.target === find || e.target === replacement) && e.key === "Escape") source.focus();
        else return;
        e.preventDefault();
      };
      replacement.onkeydown = find.onkeydown = keydown;
      source.addEventListener("keydown",keydown);
      scan(false);
    }
    function numeric(parent, caption, value, max, set) {
      const input = control(parent,caption,value, text => set(text === "" || Number(text) < 0 ? NaN : Number(text)));
      input.type = "number";
      input.min = "0";
      input.max = String(max);
      input.required = true;
      return input;
    }
    // The parts of a trigger: options, patterns and trying them out.
    function triggerOptions(item) {
      const opts = item.options ?? {};
      const set = (key,value) => {
        item.options = opts;
        opts[key] = value;
      };
      control(fields,"Command",opts.command ?? "",v => set("command",v)).placeholder = "Optional command to send before running Lua";
      const panel = node("details");
      panel.className = "ae-advanced";
      panel.open = !!item.options;
      panel.append(node("summary","Advanced options"));
      fields.append(panel);
      const row = () => {
        const line = node("div");
        line.className = "ae-row";
        panel.append(line);
        return line;
      };
      function toggle(line,title,checked,apply) {
        const input = field(line,title,node("input"));
        input.type = "checkbox";
        input.checked = checked;
        input.onchange = () => { apply(input.checked); change(); };
      }
      const modeRow = row();
      const mode = field(modeRow,"Multiple patterns",node("select"));
      mode.add(new Option(item.parent == null ? "Default · All on one line" : "Default · Any pattern",""));
      mode.add(new Option("Any pattern (OR)","any"));
      mode.add(new Option("All in order (multiline)","sequence"));
      mode.value = opts.sequence == null ? "" : opts.sequence ? "sequence" : "any";
      numeric(modeRow,"Additional lines to match",opts.delta ?? 0,1024,v => set("delta",v));
      const delta = modeRow.querySelector("input");
      const sync = () => { delta.disabled = mode.value !== "sequence"; };
      sync();
      mode.onchange = () => {
        set("sequence",mode.value ? mode.value === "sequence" : null);
        if (mode.value !== "sequence") { set("delta",0); delta.value = "0"; }
        sync();
        change();
      };
      const fire = numeric(modeRow,"Fire length (extra lines)",opts.stay_open ?? 0,10000,v => set("stay_open",v));
      fire.disabled = !!opts.once;
      panel.append(node("p","A multiline window of 0 requires all patterns on one line. Fire length keeps the trigger open after a match."));
      const flags = row();
      toggle(flags,"Only pass matches to children",!!opts.filter,v => set("filter",v));
      toggle(flags,"Match all occurrences",!!opts.match_all,v => set("match_all",v));
      toggle(flags,"Deactivate after first match",!!opts.once,v => {
        set("once",v);
        fire.disabled = v;
        if (v) { fire.value = "0"; set("stay_open",0); }
      });
      const output = row();
      toggle(output,"Hide line in console",!!opts.hide_output,v => set("hide_output",v));
      toggle(output,"Omit line from transcript",!!opts.omit_log,v => set("omit_log",v));
      panel.append(node("p","These choices affect the matching line after other rules run. Replay recordings are unchanged."));
      const colors = row();
      const rgb = opts.colorizer ?? [[0,0,0],[255,255,80]];
      toggle(colors,"Highlight matches",!!opts.colorizer,on => {
        set("colorizer",on ? rgb : null);
        for (const input of colors.querySelectorAll("input[type=color]")) input.disabled = !on;
      });
      ["Foreground","Background"].forEach((label,i) => {
        const input = field(colors,label,node("input"));
        input.type = "color";
        input.disabled = !opts.colorizer;
        input.value = "#" + (rgb[i] ?? [0,0,0]).map(n => n.toString(16).padStart(2,"0")).join("");
        input.oninput = () => {
          rgb[i] = input.value.slice(1).match(/../g).map(n => parseInt(n,16));
          change(input);
        };
      });
      const audio = row();
      toggle(audio,"Play sound",opts.sound != null,on => {
        set("sound",on ? sound.value : null);
        sound.disabled = !on;
        if (on) sound.focus();
      });
      const sound = control(audio,"Sound file in profile media folder",opts.sound ?? "",v => set("sound",v));
      sound.placeholder = "alerts/rain.wav";
      sound.disabled = opts.sound == null;
    }
    // Store sample offsets only in editor history, never in the rule sent on save.
    function captureBuilder(sample,parts,onUpdate,id) {
      const panel = node("details");
      panel.id = id;
      panel.className = "ae-advanced";
      panel.open = true;
      panel.append(node("summary","Capture changing text"),
        node("p","Select a word or phrase below. Digits match numbers, words match non-space text and phrases match across spaces."));
      const line = field(panel,"Original selection",node("textarea"));
      line.rows = 2;
      line.readOnly = true;
      line.value = sample;
      const row = node("div");
      row.className = "ae-row";
      const name = field(row,"Capture name (optional)",node("input"));
      name.autocomplete = "off";
      const feedback = node("p");
      feedback.setAttribute("role","status");
      const list = node("div");
      panel.append(row,feedback,list);


      function apply() {
        const escape = text => text.replace(/[.*+?^${}()|[\]\\]/g,"\\$&");
        let offset = 0, regex = "";
        list.replaceChildren();
        parts.forEach(({start,end,key},i) => {
          const value = sample.slice(start,end);
          const body = /^\d+$/.test(value) ? "[0-9]+" : /\s/.test(value) ? ".+" : "\\S+";
          const lazy = end < sample.length ? "?" : "";
          regex += escape(sample.slice(offset,start)) + "(" + (key ? "?<"+key+">" : "") + body + lazy + ")";
          offset = end;
          const entry = node("div");
          entry.className = "ae-row";
          const label = "matches["+(i+2)+"]" + (key ? ' · matches["'+key+'"]' : "");
          const remove = button("Remove",() => update(parts.filter((_,j) => j !== i)));
          remove.setAttribute("aria-label","Remove "+label);
          entry.append(node("code",label+" = "+value),remove);
          list.append(entry);
        });
        return parts.length ? {regex:regex+escape(sample.slice(offset))} : {substring:sample};
      }
      function update(newParts) {
        parts = newParts;
        onUpdate(parts,apply());
        feedback.textContent = parts.length ? "Regex updated. matches[1] holds the full match." : "Restored literal text.";
        name.value = "";
        line.focus();
      }
      row.append(button("Add capture",() => {
        const start = line.selectionStart, end = line.selectionEnd, key = name.value.trim();
        if (!sample.slice(start,end).trim() || /[\uD800-\uDBFF]/.test(sample[start-1]) || /[\uDC00-\uDFFF]/.test(sample[end])) {
          feedback.textContent = "Select a word or phrase in the original selection.";
        } else if (parts.some(part => start <= part.end && end >= part.start)) {
          feedback.textContent = "Leave fixed text between captures.";
        } else if (key && !/^[A-Za-z_][A-Za-z0-9_]{0,31}$/.test(key)) {
          feedback.textContent = "Use up to 32 letters, digits or underscores. Start with a letter or underscore.";
        } else if (key && parts.some(part => part.key === key)) {
          feedback.textContent = "Choose a different name for each capture.";
        } else {
          update([...parts,{start,end,key}].sort((a,b) => a.start-b.start));
        }
      }));
      apply();
      return panel;
    }
    // The client leaves out text patterns with nothing in them, as Mudlet does.
    function blank(pattern) {
      return ["substring","begin","exact","regex"].some(key => typeof pattern[key] === "string" && !pattern[key].replaceAll("\n",""));
    }

    function literalPreview(item,box) {
      const preview = node("details");
      preview.id = "ae-preview";
      preview.append(node("summary","Try literal patterns"));
      const sample = field(preview,"Sample line",node("input"));
      sample.autocomplete = "off";
      const result = node("p");
      result.setAttribute("role","status");
      preview.append(result);
      fields.append(preview);
      function check() {
        const output = item.data.map((pattern,i) => {
          const prefix = (i+1) + ". ";
          if (pattern === "prompt") return prefix + "Prompt requires server input";
          if ("color" in pattern) return prefix + "Color needs styled game output";
          if ("lua_condition" in pattern) return prefix + "Lua is not run in preview";
          if ("spacer" in pattern) return prefix + "Spacer requires multiline input";
          if ("regex" in pattern) return prefix + "Regex checked on save only";
          if (blank(pattern)) return prefix + "Empty, matches nothing";
          const match = "exact" in pattern ? pattern.exact === sample.value :
            "begin" in pattern ? sample.value.startsWith(pattern.begin) : sample.value.includes(pattern.substring);
          return prefix + (match ? "Match" : "No match");
        });
        result.textContent = output.join(" · ");
      }
      sample.oninput = check;
      box.oninput = check;
      preview.ontoggle = check;

      return check;
    }

    // Use the client's matcher on one text pattern. Never submit an entire
    // draft, run Lua, or treat a command or condition as a pattern.
    function patternDebugger(item,input,alias = false,appendPattern) {
      const panel = node("details");
      panel.id = "ae-pattern-debugger";
      panel.append(node("summary",alias ? "Test alias pattern" : "Test trigger patterns"));
      panel.append(node("p",alias ?
        "Test all matches without sending the command or running Lua." :
        "Test one text pattern at a time. Commands, Lua and other trigger conditions are skipped."));
      const row = node("div");
      row.className = "ae-row";
      panel.append(row);
      const which = field(row,"Test pattern",node("select"));
      const mode = field(row,"Occurrences",node("select"));
      mode.add(new Option("First match","first"));
      mode.add(new Option("All matches","all"));
      mode.value = alias || item.options?.match_all ? "all" : "first";
      mode.parentElement.hidden = alias;
      const sample = field(row,"Sample line",node("input"));
      sample.autocomplete = "off";
      sample.spellcheck = false;
      sample.maxLength = 4096;
      const status = node("p");
      status.setAttribute("role","status");
      const results = node("div");
      results.className = "ae-match-results";
      const test = button("Test pattern",run);
      let available = [];
      let previousPatterns = [];
      const next = button("Test next",() => {
        if (test.disabled || available.length < 2 || live.isSecret()) return;
        which.value = available[(available.indexOf(which.value)+1)%available.length];
        run();
      });
      const clear = button("Clear",() => reset(true));
      row.append(test,next,clear);
      let builder;
      if (appendPattern) {
        const build = button("Build from sample",() => {
          reset();
          if (live.isSecret()) return;
          if (!sample.value.trim()) {
            status.textContent = "Enter a sample line first.";
            sample.focus();
            return;
          }
          let draft;
          const output = node("code");
          const insert = button("Add generated pattern",() => {
            if (draft && !live.isSecret() && builder?.isConnected) {
              const index = appendPattern(draft);
              which.value = String(index+1);
              status.textContent = "Added pattern "+which.value+". Choose Test pattern to check the captures.";
              test.focus();
            }
          });
          insert.disabled = true;
          builder = captureBuilder(sample.value,[],(_,pattern) => {
            draft = pattern.regex ? pattern : undefined;
            output.textContent = pattern.regex ?? "";
            insert.disabled = !draft || new TextEncoder().encode(pattern.regex).length>4096;
            if (draft && insert.disabled) output.textContent = "Pattern too long. Shorten the sample.";
          },"ae-sample-captures");
          builder.append(output,insert,button("Cancel generation",() => {
            reset();
            build.focus();
          }));
          row.after(builder);
          builder.querySelector("textarea").focus();
        });
        row.append(build);
      }
      const skipped = node("p");
      panel.append(skipped);
      panel.append(status,results);
      fields.append(panel);
      let serial = 0;
      function reset(erase = false) {
        serial++;
        builder?.remove();
        builder = undefined;
        if (erase) sample.value = "";
        status.textContent = "";
        results.replaceChildren();
        test.disabled = next.disabled = !alias && !which.value;
      }
      function configure() {
        const selected = previousPatterns[Number(which.value)-1];
        which.replaceChildren();
        const reasons = new Set();
        if (!alias) {
          const unsupported = {
            prompt:"Prompts need server input.",
            color:"ANSI colors need styled output.",
            lua_condition:"Lua conditions never run here.",
            spacer:"Spacers need multiple lines."
          };
          item.data.forEach((p,i) => {
            const key = typeof p === "string" ? p : Object.keys(p)[0];
            const option = new Option((i+1)+" · "+key,String(i+1));
            option.disabled = !["substring","begin","exact","regex"].includes(key);
            if (option.disabled) reasons.add(unsupported[key] ?? "Only text patterns can be tested.");
            which.add(option);
          });
          available = [...which.options].filter(o=>!o.disabled).map(o=>o.value);
          // Keep testing the same pattern when a preceding row is removed.
          const previous = String(item.data.indexOf(selected)+1);
          which.value = available.includes(previous) ? previous : available[0] ?? "";
          previousPatterns = item.data.slice();
        }
        skipped.hidden = reasons.size === 0;
        skipped.textContent = [...reasons].join(" ");
        next.hidden = available.length < 2;
        which.parentElement.hidden = alias || which.options.length < 2;
        reset();
        if (test.disabled) status.textContent = "Choose a text pattern to test a sample line.";
      }
      function renderMatches({matches,truncated}) {
        if (!matches.length) {
          status.textContent = "No match.";
          return;
        }
        status.textContent = (truncated ? "Showing first " : "")+matches.length+
          (matches.length===1 ? " match. " : " matches. ")+
          "Select a range to see it in the sample. Offsets start at zero in UTF-16 units and exclude the end.";
        const table = node("table");
        const header = table.createTHead().insertRow();
        for (const title of ["Match","Group","Lua","Range","Text"]) header.append(node("th",title));
        const body = table.createTBody();
        let index = 0;
        matches.forEach((groups,i) => groups.forEach((capture,g) => {
          const tr = body.insertRow();
          tr.insertCell().textContent = i+1;
          tr.insertCell().textContent = (g || "Full")+(capture?.name ? " · "+capture.name : "");
          tr.insertCell().textContent = "matches["+(++index)+"]";
          const range = tr.insertCell();
          if (capture && capture.start >= 0) {
            range.append(button(capture.start+"–"+capture.end,() => {
              sample.focus();
              sample.setSelectionRange(capture.start,capture.end);
            }));
          } else range.textContent = "—";
          tr.insertCell().textContent = capture ? JSON.stringify(capture.text) : "Unmatched";
        }));
        results.append(table);
      }
      async function run() {
        reset();
        if (test.disabled || live.isSecret()) return;
        const pattern = alias ? {regex:item.data} : item.data[Number(which.value)-1];
        const preview = {pattern,alias,sample:sample.value,all:mode.value==="all"};
        if ([preview.sample,Object.values(pattern)[0]].some(s=>new TextEncoder().encode(s).length>4096)) {
          status.textContent = "Each input must fit in 4096 UTF-8 bytes.";
          return;
        }
        const ticket = serial;
        test.disabled = next.disabled = true;
        status.textContent = "Testing…";
        try {
          const response = await invoke("preview_automation_pattern",{preview});
          if (ticket === serial && panel.isConnected && panel.open && !live.isSecret()) renderMatches(response);
        } catch (e) {
          if (ticket === serial && panel.isConnected && panel.open && !live.isSecret())
            status.textContent = e.message || "Could not test this pattern.";
        } finally {
          if (ticket === serial) test.disabled = next.disabled = false;
        }
      }
      panel.addEventListener("clear-inspection",()=>reset(true));
      panel.ontoggle = () => { if (!panel.open) reset(true); };
      sample.oninput = mode.onchange = which.onchange = () => reset();
      input.addEventListener("input",() => reset());
      configure();
      return configure;
    }

    // Play a recording past the whole draft trigger, with the client's own
    // matcher. The trigger's actions are not sent to the client.
    function recordingTest(item) {
      const panel = node("details");
      panel.id = "ae-recording-test";
      panel.append(node("summary","Test on a recording"),
        node("p","See which lines of a recording this trigger matches, with all its patterns. Nothing is sent to the game and no Lua runs."));
      const row = node("div");
      row.className = "ae-row";
      panel.append(row);
      const which = field(row,"Recording",node("select"));
      const test = button("Test on recording",run);
      const cancel = button("Cancel test",() => {
        reset("Test cancelled.");
        test.focus();
      });
      row.append(test,cancel);
      const status = node("p");
      status.setAttribute("role","status");
      const results = node("div");
      results.className = "ae-match-results";
      panel.append(status,results);
      fields.append(panel);
      let job;
      const usable = () => panel.isConnected && panel.open && !live.isSecret();
      function reset(text = "") {
        job?.abort();
        job = undefined;
        status.textContent = text;
        results.replaceChildren();
        cancel.hidden = true;
        test.disabled = !which.value;
      }
      async function load() {
        which.replaceChildren();
        reset();
        try {
          const found = await invoke("list_automation_recordings",{recording:"list"});
          if (!usable()) return;
          which.replaceChildren(...found.map(({name,bytes}) => {
            const size = bytes < 1048576 ? Math.ceil(bytes/1024)+" KB" : (bytes/1048576).toFixed(1)+" MB";
            return new Option(new Date(Number(name.split("-")[1])*1000).toLocaleString()+" · "+size,name);
          }));
          reset(found.length ? "" : "You have no recordings yet. To make one, close the editor and choose Record replay in the Log menu.");
        } catch (e) {
          if (usable()) reset(e.message || "Could not list your recordings.");
        }
      }
      function show({count,shown,notes}) {
        status.textContent = [
          !count ? "No match." : count > shown.length ? count+" matches. Showing the first "+shown.length+"." :
            count+(count === 1 ? " match." : " matches."),
          ...notes
        ].join(" ");
        if (!count) return;
        const table = node("table");
        const header = table.createTHead().insertRow();
        for (const title of ["Time","Line","Captures"]) header.append(node("th",title));
        const body = table.createTBody();
        for (const {at,line,rows,more} of shown) {
          const tr = body.insertRow();
          const seconds = Math.floor(at/1000);
          tr.insertCell().textContent = [seconds/3600,seconds/60%60,seconds%60]
            .map(n => String(Math.floor(n)).padStart(2,"0")).join(":");
          tr.insertCell().textContent = line;
          const captures = tr.insertCell();
          rows.forEach((groups,r) => groups.forEach(({name,text},g) => captures.append(node("div",
            (rows.length > 1 ? "multimatches["+(r+1)+"]" : "matches")+"["+(g+1)+"]"+(name ? " · "+name : "")+
            " = "+(text == null ? "Unmatched" : JSON.stringify(text))))));
          if (more) captures.append(node("div","More captures are not shown."));
        }
        results.append(table);
      }
      async function run() {
        reset();
        if (test.disabled || live.isSecret()) return;
        const mine = job = new AbortController();
        const options = item.options && {
          match_all:!!item.options.match_all, sequence:item.options.sequence ?? null, delta:item.options.delta ?? 0
        };
        test.disabled = true;
        cancel.hidden = false;
        cancel.focus();
        status.textContent = "Testing…";
        let found, problem;
        try {
          found = await invoke("test_automation_recording",{signal:mine.signal,
            recording:{test:{name:which.value,trigger:{patterns:item.data,options,nested:item.parent != null}}}});
        } catch (e) {
          problem = e.message || "Could not test this recording.";
        }
        if (mine !== job || !usable()) return;
        const focused = document.activeElement === cancel;
        reset(problem);
        if (focused) test.focus();
        if (found) show(found);
      }
      panel.addEventListener("clear-inspection",() => reset());
      panel.ontoggle = () => { if (panel.open) load(); else reset(); };
      which.onchange = () => reset();
      reset();
      stopTest = () => reset();
    }

    function patterns(item) {
      const box = node("div");
      fields.append(box);
      const builder = item === draftItem ? captureBuilder(live.triggerText,captures,(parts,pattern) => {
        captures = parts;
        item.data[0] = pattern;
        change();
        render();
      },"ae-captures") : null;
      if (builder) box.after(builder);
      function manualEdit(i) {
        if (i === 0 && builder) {
          builder.remove();
          draftItem = undefined;
        }
      }
      const check = live ? patternDebugger(item,box,false,pattern => {
        // Reuse a blank starter row without replacing another condition.
        if (item.data.length === 1 && item.data[0].substring === "") {
          manualEdit(0);
          item.data[0] = pattern;
        } else item.data.push(pattern);
        change();
        render();
        return item.data.length-1;
      }) : literalPreview(item,box);
      if (live) recordingTest(item);

      function render() {
        clearLint();
        box.replaceChildren();
        item.data.forEach((pattern,i) => {
          const row = node("div");
          row.className = "ae-row ae-pattern";
          const mode = field(row,"Match " + (i+1),node("select"));
          for (const [value,label] of Object.entries({substring:"Contains",begin:"Starts with",exact:"Exact",regex:"Regex",prompt:"Prompt",color:"ANSI color",lua_condition:"Lua condition",spacer:"Line spacer"})) {
            mode.add(new Option(label,value));
          }
          const key = pattern === "prompt" ? "prompt" : Object.keys(pattern)[0];
          mode.value = key;
          mode.onchange = () => {
            manualEdit(i);
            const previous = typeof pattern[key] === "string" && key !== "lua_condition" ? pattern[key] : "";
            const initial = {color:[1,-1],lua_condition:"return false",spacer:1};
            item.data[i] = mode.value === "prompt" ? "prompt" : {[mode.value]: initial[mode.value] ?? previous};
            change();
            render();
          };
          if (key === "color") {
            for (const [channel,title] of ["ANSI foreground","ANSI background"].entries()) {
              const select = field(row,title+" "+(i+1),node("select"));
              select.add(new Option("Any","-1"));
              select.add(new Option("Profile default","-2"));
              const names = ["Black","Red","Green","Yellow","Blue","Magenta","Cyan","White"];
              for (let n=0;n<256;n++) {
                const label = n < 16 ? (n >= 8 ? "Bright " : "") + names[n%8] : "Indexed";
                select.add(new Option(n+" · "+label,String(n)));
              }
              select.value = String(pattern.color[channel]);
              select.onchange = () => { pattern.color[channel] = Number(select.value); change(); };
            }
          } else if (key === "lua_condition") {
            const code = control(row,"Lua condition "+(i+1),pattern[key],v=>pattern[key]=v,"textarea");
            watchLua(code,item);
            code.rows = 2;
            code.placeholder = "Return a truthy value to match the current line";
          } else if (key === "spacer") {
            numeric(row,"Wait lines "+(i+1),pattern.spacer,1024,v=>pattern.spacer=v);
            row.append(node("span","Use multiline and include this wait in Additional lines to match."));
          } else if (key !== "prompt") {
            const note = node("span","This pattern is empty, so it matches nothing.");
            note.className = "ae-blank";
            note.hidden = !blank(pattern);
            control(row,"Pattern " + (i+1),pattern[key],v => {
              manualEdit(i);
              pattern[key] = v;
              note.hidden = !blank(pattern);
            },"textarea").rows = 1;
            row.append(note);
          }
          const remove = button("Remove",() => {
            manualEdit(i);
            item.data.splice(i,1);
            change();
            render();
          });
          remove.disabled = item.data.length === 1;
          remove.setAttribute("aria-label","Remove pattern " + (i+1));
          row.append(remove);
          box.append(row);
        });
        check();
      }
      render();
      fields.append(button("Add pattern",() => {
        item.data.push({substring:""});
        change();
        render();
      }));
      triggerOptions(item);
    }

    // Keyboard shortcuts, kept as Qt key codes.
    const flags = {Shift:0x02000000, Control:0x04000000, Alt:0x08000000, Meta:0x10000000, Keypad:0x20000000};
    function recordShortcut(assign) {
      const capture = button("Record shortcut",() => {
        capture.focus();
        capture.textContent = "Press a shortcut (Esc cancels)";
        capture.onkeydown = e => {
          e.preventDefault();
          e.stopPropagation();
          if (e.isComposing || e.repeat) return;
          if (e.key === "Escape") return reset();
          if (["Control","Shift","Alt","Meta"].includes(e.key)) return;
          // Mirror the Qt::Key mapping in ui/app.ts shortcut().
          const keypad = e.location === KeyboardEvent.DOM_KEY_LOCATION_NUMPAD;
          const codes = {Tab:e.shiftKey ? 2 : 1,Backspace:3,Enter:keypad ? 5 : 4,Insert:6,
            Delete:7,Pause:8,PrintScreen:9,Clear:11,Home:16,End:17,ArrowLeft:18,ArrowUp:19,
            ArrowRight:20,ArrowDown:21,PageUp:22,PageDown:23,CapsLock:36,NumLock:37,
            ScrollLock:38,ContextMenu:85};
          const special = /^F([1-9]|[12]\d|3[0-5])$/.test(e.key) ? 47+Number(e.key.slice(1)) : codes[e.key];
          const upper = e.key.toUpperCase();
          if (special === undefined && [...upper].length !== 1) {
            capture.textContent = "Unsupported key. Try another or Esc.";
            return;
          }
          const code = special === undefined ? upper.codePointAt(0) : 0x01000000+special;
          const modifiers = (e.shiftKey ? flags.Shift : 0) | (e.ctrlKey ? flags.Control : 0) |
            (e.altKey ? flags.Alt : 0) | (e.metaKey ? flags.Meta : 0) | (keypad ? flags.Keypad : 0);
          reset();
          const label = Object.keys(flags).filter(f=>modifiers & flags[f]).concat(e.key).join("+");
          assign([code,modifiers],label);
        };
      });
      function reset() {
        capture.textContent = "Record shortcut";
        capture.onkeydown = null;
      }
      capture.onblur = reset;
      return capture;
    }

    function keyFields(item) {
      numeric(fields,"Qt key code",item.data[0],0x01ffffff,v => item.data[0] = v);
      const row = node("div");
      row.className = "ae-row";
      const capture = recordShortcut(binding=>{
        item.data = binding;
        change();
        edit();
        get("capture").focus();
      });
      capture.id = "ae-capture";
      fields.append(capture);
      for (const [label,mask] of Object.entries(flags)) {
        const toggle = field(row,label,node("input"));
        toggle.type = "checkbox";
        toggle.checked = !!(item.data[1] & mask);
        toggle.onchange = () => {
          item.data[1] = toggle.checked ? item.data[1] | mask : item.data[1] & ~mask;
          change();
        };
      }
      fields.append(row,node("p","Use 65–90 for A–Z or 16777264–16777275 for F1–F12."));
    }
    // The layout, commands and look of a button bar, menu or button.
    function buttonFields(item) {
      const d = item.data, bar = d.group && item.parent === null;
      const line = () => {
        const row = node("div");
        row.className = "ae-row";
        fields.append(row);
        return row;
      };
      function pick(row,label,key,options) {
        const select = field(row,label,node("select"));
        options.forEach(([text,value]) => select.add(new Option(text,String(value))));
        select.value = String(d[key]);
        select.onchange = () => {
          d[key] = options[select.selectedIndex][1];
          change();
          // Other labels depend on the orientation.
          edit();
          fields.querySelector('[aria-label="'+label+'"]').focus();
        };
      }
      if (bar) {
        const place = line(), layout = line();
        pick(place,"Position","location",[["Top",0],["Left",1],["Right",2],["Floating",3]]);
        pick(place,"Orientation","vertical",[["Horizontal",false],["Vertical",true]]);
        numeric(layout,d.vertical ? "Columns" : "Rows",Number.isInteger(d.columns) ? Math.max(1,d.columns) : "",99,v => d.columns = v).min = "1";
        numeric(layout,"Empty places before the first button",d.offset,98,v => d.offset = v);
      } else {
        if (!d.group) {
          const toggle = field(fields,"Push-down button (stays on until the next click)",node("input"));
          toggle.type = "checkbox";
          toggle.checked = d.toggle;
          toggle.onchange = () => {
            d.toggle = toggle.checked;
            change();
            edit();
            fields.querySelector('[aria-label="'+toggle.ariaLabel+'"]').focus();
          };
          const commands = line();
          control(commands,d.toggle ? "Command when pressed down" : "Command",d.down,v => d.down = v).autocomplete = "off";
          if (d.toggle) control(commands,"Command when released",d.up,v => d.up = v).autocomplete = "off";
        }
        const look = line();
        pick(look,"Text direction","rotation",[["Normal",0],["Reads downwards",1],["Reads upwards",2]]);
        const icon = control(look,"Icon (up to three text symbols)",d.icon,v => d.icon = v);
        icon.placeholder = "Optional, such as ⚔";
        icon.maxLength = 12;
      }
      const css = control(fields,"Style sheet",d.css,v => d.css = v,"textarea");
      css.rows = 2;
      css.placeholder = "background-color: #245578; color: white";
      if (bar) fields.append(node("p",item.source ? "A button bar never runs its Lua, as in Mudlet. It is kept for export." :
        "Select this bar and choose New button or New group to fill it. A group inside a bar is a menu."));
    }
    // The fields of the selected rule.
    function edit() {
      clearLint();
      get("duplicate").disabled = selected<0;
      get("up").disabled = !canMove(-1);
      get("down").disabled = !canMove(1);
      stopPainting?.();
      stopTest?.();
      stopTest = undefined;
      fields.replaceChildren();
      fields.scrollTop = 0;
      const item = items()[selected];
      if (live) {
        const hints = {
          triggers: "Triggers respond to game output. Choose a match type and enter the text to watch for.",
          aliases: "Aliases intercept typed commands. Use ^trip$ to match only the command trip.",
          timers: "Choose a repeating interval or a local clock time. Check Run once to stop after the first firing.",
          scripts: "Enabled scripts run when your profile starts or when you enable or change them.",
          keys: "Key bindings run Lua when you press a shortcut. Use Record shortcut to assign one.",
          buttons: "Buttons send a command or run Lua when you click them. They sit in button bars and menus beside the game text.",
        };
        const hide = button("×",() => get("help").click());
        hide.setAttribute("aria-label","Hide help");
        help.replaceChildren(hide,node("b",hints[kind.value]),
          node("p","Select a group before adding a rule to place it inside. Saving applies enabled rules immediately. Use only Lua you trust."));
        for (const id of ["activate","delete"]) {
          get(id).disabled = !item;
          get(id).onclick = null;
        }
        iconButton(get("activate"),"activate",item?.enabled ? "Deactivate" : "Activate");
      }
      if (!item) {
        fields.append(node("p","Create a new " + types[kind.value][1] + " or a group to get started."));
        return;
      }
      function refresh() {
        if (live) {
          updateRow(tree.querySelector('[aria-current="true"]'),item);
          iconButton(get("activate"),"activate",item.enabled ? "Deactivate" : "Activate");
          return;
        }
        const option = list.options[selected];
        option.text = option.text.match(/^\s*/)[0] + caption(item,selected);
        option.title = option.text;
      }
      const row = node("div");
      row.className = "ae-row";
      fields.append(row);
      control(row,"Name",item.name,v => { item.name = v; refresh(); }).id = "ae-name";
      const enabled = field(row,"Enabled",node("input"));
      enabled.type = "checkbox";
      enabled.checked = item.enabled;
      if (live) get("activate").onclick = () => enabled.click();
      enabled.onchange = () => { item.enabled = enabled.checked; refresh(); change(); };
      const parent = field(fields,"Parent",node("select"));
      // A button needs a bar or menu around it.
      const loose = kind.value !== "buttons";
      if (loose || item.data.group) parent.add(new Option("Top level",""));
      for (let i=0;i<selected;i++) if (loose || items()[i].data.group) parent.add(new Option(caption(items()[i],i),String(i)));
      parent.value = item.parent ?? "";
      parent.onchange = () => {
        item.parent = parent.value === "" ? null : Number(parent.value);
        change();
        redraw(selected);
      };
      const folder = group(kind.value,item);
      if (kind.value === "buttons") buttonFields(item);
      if (!folder) {
        if (kind.value === "aliases") {
          const expression = control(fields,"Regular expression",item.data,v => item.data = v,"textarea");
          expression.rows = 1;
          if (live) patternDebugger(item,expression,true);
        }
        if (kind.value === "triggers") patterns(item);
        if (kind.value === "timers") {
          const child = item.parent != null && items()[item.parent].data !== null;
          const clock = item.data?.at != null;
          const schedule = field(fields,"Schedule",node("select"));
          schedule.add(new Option("Interval","interval"));
          schedule.add(new Option("Local clock time","clock"));
          schedule.value = clock ? "clock" : "interval";
          const once = field(fields,"Run once",node("input"));
          once.type = "checkbox";
          once.checked = clock ? item.data.onceAt : item.data?.once != null;
          let interval = clock ? 1000 : item.data?.once ?? item.data?.interval ?? item.data;
          let offset = item.data?.offset ?? 0;
          const local = control(fields,"Local time",clock ? localTimeLabel(item.data.at) : "00:00:00.000",updateTimer);
          local.maxLength = 32;
          local.placeholder = "HH:MM:SS.sss";
          const hint = node("p");
          function describe() {
            const fixed = schedule.value === "clock";
            local.parentElement.hidden = !fixed;
            period.parentElement.hidden = early.parentElement.hidden = fixed;
            once.disabled = !fixed && offset !== 0;
            if (fixed) {
              hint.textContent = child ? "Local clock timers must be at Top level or in a group." :
                typeof item.data.at !== "number" ? "Use 24-hour time, for example 09:30 or 21:15:30.250." :
                (once.checked ? "Once at the next " : "Daily at ")+localTimeLabel(item.data.at)+" local time.";
              return;
            }
            early.disabled = once.checked || (child && offset === 0);
            early.max = String(Number.isInteger(interval) && interval > 0 ? interval-1 : 0);
            hint.textContent = child ? "Children of firing timers cannot start early. Use a group or choose Top level." :
              offset === 0 ? "An offset makes a repeating timer fire earlier the first time only." :
              Number.isInteger(interval) && Number.isInteger(offset) && offset > 0 && offset < interval
                ? "First fire after "+(interval-offset)+" ms, then every "+interval+" ms. Set the offset to zero to use Run once."
                : "Enter a whole offset from zero to less than the interval.";
          }
          function updateTimer() {
            item.data = schedule.value === "clock" ? {at:parseLocalTime(local.value),onceAt:once.checked} :
              once.checked ? {once:interval} : offset === 0 ? interval : {interval,offset};
            describe();
          }
          const period = numeric(fields,"Interval in milliseconds",interval,86399999,ms=>{ interval = ms; updateTimer(); });
          const early = numeric(fields,"First-fire offset in milliseconds",offset,86399998,ms=>{ offset = ms; updateTimer(); });
          schedule.onchange = once.onchange = () => { updateTimer(); change(); };
          hint.setAttribute("role","status");
          fields.append(hint);
          describe();
          fields.append(node("p","Run once disables the timer when it fires. Enable it again to restart it. Move any child rules first. One-shot intervals must be at least 1 ms."));
        }
        if (kind.value === "keys") keyFields(item);
      }
      const menu = kind.value === "buttons" && folder && item.parent !== null;
      if (!folder || item.source || menu || kind.value === "scripts") {
        const source = control(fields,"Lua source",item.source,v => { item.source = v; refresh(); },"textarea");
        source.rows = 7;
        source.id = "ae-source";
        // Refresh lexical ranges before the others scan each input.
        stopPainting = decorateSource(source);
        watchLua(source,item);
        sourceSearch(source);
        if (live) completeLua(source,luaHosts.get(source));
        if (kind.value === "scripts") fields.append(node("p","An empty script is a group. Enabled scripts run on startup."));
        if (menu) fields.append(node("p","Runs each time the menu opens."));
        else if (kind.value === "buttons" && !folder) fields.append(node("p","Runs on each click, after the command. getButtonState() returns 2 while a push-down button is down and 1 otherwise."));
      }
      const remove = button("Delete",() => {
        const index = selected;
        // Buttons cannot stand outside a bar, so a bar takes its contents with it.
        const gone = new Set([index]);
        if (kind.value === "buttons" && item.parent === null) {
          items().forEach((other,i) => { if (gone.has(other.parent)) gone.add(i); });
        }
        confirmAction("Delete rule","Delete " + caption(item,index) + "? " + (gone.size > 1 ?
          "Everything inside it is deleted too ("+(gone.size-1)+")." : "Children move to its parent."),() => {
          const places = [];
          items().forEach((_other,i) => places.push(gone.has(i) ? item.parent : i - [...gone].filter(g => g < i).length));
          data[kind.value] = items().filter((_other,i) => !gone.has(i));
          for (const other of items()) {
            if (other.parent !== null && other.parent !== undefined) other.parent = places[other.parent];
          }
          change();
          redraw(Math.min(index,items().length-1));
        });
      });
      if (live) get("delete").onclick = remove.onclick;
      else {
        remove.id = "ae-delete";
        fields.append(remove);
      }
    }

    function selectInitializer(i) {
      query.value = "";
      selected = Math.max(0,data.scripts.indexOf(choices.get("scripts")));
      kind.value = "scripts";
      change();
      search();
      redraw(i);
      focusRule();
    }

    // Variables are normal script drafts. Only reopen our exact literal
    // format. Never evaluate Lua or enumerate the user's runtime globals.
    function variables() {
      if (saving || (showingHighlights() && !live.highlights.cancel())) return;
      const report = node("dialog");
      report.id = "ae-variables";
      report.setAttribute("aria-labelledby","ae-variables-title");
      const title = node("h2","Variables");
      title.id = "ae-variables-title";
      const back = button("Cancel",()=>report.close());
      const header = node("header");
      header.append(title,back);
      report.append(header,node("p","Set initial values for aliases, triggers and other Lua scripts. Values are saved as plain text. Never enter passwords or tokens."));
      const choose = field(report,"Variable",node("select"));
      choose.add(new Option("New variable",""));
      const parsed = data.scripts.map(parseVariable);
      const savedKeys = new Set(JSON.parse(baseline.scripts).map(item=>parseVariable(item)?.key).filter(Boolean));
      parsed.forEach((entry,i) => {
        if (entry) choose.add(new Option("#"+(i+1)+" · "+entry.key+(!data.scripts[i].enabled?" (off)":""),String(i)));
      });
      // Runtime values stay out of the draft, undo stack and generated code.
      // Invalidate pending reads even if the same key is reselected later.
      const inspection = node("section");
      inspection.id = "ae-inspection";
      const result = node("pre");
      result.setAttribute("aria-label","Live value");
      let request = 0;
      function resetInspection() {
        request++;
        result.textContent = "";
        refresh.disabled = false;
        clear.hidden = true;
      }
      const clear = button("Clear", resetInspection);
      const refresh = button("Refresh live value", async () => {
        resetInspection();
        const key = parsed[Number(choose.value)]?.key;
        if (!choose.value || !savedKeys.has(key) || live.isSecret()) return;
        const ticket = request;
        refresh.disabled = true;
        clear.hidden = false;
        result.textContent = "Reading…";
        let text;
        try {
          const snapshot = await invoke("inspect_automation_variable",{name:key,revision});
          switch (snapshot.kind) {
            case "nil": text = "No value set (nil)"; break;
            case "string": text = "Text · "+JSON.stringify(snapshot.value); break;
            case "boolean": text = "Boolean · "+snapshot.value; break;
            case "number": text = "Number · "+snapshot.value; break;
            default: text = "Only text, numbers and booleans can be displayed.";
          }
          if (snapshot.truncated) text += " … (truncated)";
        } catch {
          text = "Live value unavailable. Reopen the editor if the profile changed.";
        }
        if (ticket !== request || !dialog.open || !report.open) return;
        if (live.isSecret()) return resetInspection();
        refresh.disabled = false;
        result.textContent = text;
      });
      report.addEventListener("clear-inspection",resetInspection);
      inspection.append(refresh,clear,result);
      report.append(inspection);
      const name = field(report,"Variable name",node("input"));
      name.maxLength = 64;
      name.autocomplete = "off";
      name.placeholder = "destination";
      const type = field(report,"Value type",node("select"));
      for (const [id,label] of [["string","Text"],["number","Number"],["boolean","Boolean"]])
        type.add(new Option(label,id));
      const value = field(report,"Initial value",node("textarea"));
      value.rows = 3;
      value.maxLength = 4096;
      value.spellcheck = false;
      const flag = field(report,"Boolean value",node("select"));
      for (const s of ["true","false"]) flag.add(new Option(s,s));
      const preview = node("pre");
      preview.setAttribute("aria-label","Generated Lua");
      const status = node("p");
      status.setAttribute("role","status");
      const apply = button("Add to draft",()=>{
        const source = validate();
        if (!source) return;
        const i = choose.value === "" ? data.scripts.length : Number(choose.value);
        if (i === data.scripts.length)
          data.scripts.push({name:"Variable · "+name.value,enabled:true,parent:null,source,data:null});
        else data.scripts[i].source = source;
        report.close();
        selectInitializer(i);
      });
      function validate() {
        preview.textContent = "";
        apply.disabled = true;
        const key = name.value;
        const problem = text => { status.textContent = text; };
        if (!/^[A-Za-z_][A-Za-z_0-9]{0,63}$/.test(key))
          return problem("Start with a letter or underscore. Use letters A–Z, digits and underscores.");
        if (parsed.some((entry,i)=>entry?.key===key && String(i)!==choose.value))
          return problem("That variable already has an initializer. Choose it above.");
        let literal = value.value;
        if (type.value === "number") {
          if (!/^[+-]?(?:\d+\.?\d*|\.\d+)(?:[Ee][+-]?\d+)?$/.test(literal) ||
              !Number.isFinite(Number(literal)) || Math.abs(Number(literal)) > Number.MAX_SAFE_INTEGER)
            return problem("Enter a decimal number between −9007199254740991 and 9007199254740991.");
          literal = Number(literal);
        } else if (type.value === "boolean") literal = flag.value==="true";
        // JSON and Lua 5.1 string escapes agree on this subset.
        else if (literal.length > 4096 || /[\x00-\x08\x0b-\x0d\x0e-\x1f\ud800-\udfff]/u.test(literal))
          return problem("Use up to 4096 characters without control codes.");
        const source = encodeVariable(key,literal);
        preview.textContent = source;
        status.textContent = choose.value === "" ?
          "Save to set the value." :
          "Saving an active script resets this value. Move it above any scripts that use it at startup.";
        apply.disabled = false;
        return source;
      }
      type.onchange = () => {
        flag.parentElement.hidden = type.value!=="boolean";
        value.parentElement.hidden = type.value==="boolean";
        validate();
      };
      choose.onchange = () => {
        const entry = choose.value === "" ? null : parsed[Number(choose.value)];
        resetInspection();
        inspection.hidden = !entry || !savedKeys.has(entry.key);
        name.value = entry?.key ?? "";
        name.readOnly = !!entry;
        type.value = entry ? typeof entry.value : "string";
        value.value = entry ? String(entry.value) : "";
        flag.value = String(entry?.value !== false);
        apply.textContent = entry ? "Update draft" : "Add to draft";
        type.onchange();
      };
      name.oninput = value.oninput = flag.onchange = validate;
      report.append(preview,status,apply);
      report.onkeydown = e=>e.stopPropagation();
      report.oncancel = e=>e.stopPropagation();
      report.onclose = () => { resetInspection(); report.remove(); };
      dialog.append(report);
      choose.onchange();
      report.showModal();
      name.focus();
    }

    // Add a rule, load a file and save the draft.
    function create(folder, literal) {
      const type = kind.value;
      const item = items()[selected];
      let parent = literal === undefined && item && group(type,item) ? selected : null;
      if (type === "buttons" && !folder && parent === null) {
        // Beside the selected button, or in a new bar.
        parent = item?.parent ?? null;
        if (parent === null) {
          parent = items().length;
          items().push({name:"New button bar",parent:null,enabled:true,source:"",data:buttonData(true)});
        }
      }
      items().push({
        name:literal !== undefined ? "Selection trigger" :
          folder ? type !== "buttons" ? "New group" : parent === null ? "New button bar" : "New menu" : "New " + types[type][1],
        parent, enabled:true, source:!folder && type === "scripts" ? "-- New script" : "",
        data:literal !== undefined ? [{substring:literal}] : types[type][folder ? 3 : 2](),
      });
      if (literal !== undefined) draftItem = items().at(-1);
      change();
      redraw(items().length-1);
      get("name").select();
    }
    function load(snapshot, type, index) {
      draftItem = draftHistory = undefined;
      captures = [];
      data = snapshot.data;
      revision = snapshot.revision;
      if (data.version !== 1) throw Error("Unsupported automation format.");
      for (const watch of data.stopwatches || []) {
        if ([watch.elapsed_ms,watch.saved_at_ms].some(n => n != null && !Number.isSafeInteger(n))) {
          throw Error("Stopwatch time exceeds editor precision.");
        }
      }
      kind.replaceChildren();
      for (const [key,[name]] of Object.entries(types)) {
        data[key] ??= [];
        kind.add(new Option(name,key));
      }
      kind.value = type ?? Object.keys(types).find(t => data[t].length) ?? "aliases";
      body.hidden = false;
      redraw(items().length ? Math.max(0,Math.min(index ?? 0,items().length-1)) : -1);
      previous = Object.fromEntries(Object.keys(types).map(k=>[k,encode(k)]));
      baseline = {...previous};
      typing = null;
      undo.length = redo.length = 0;
      status();
      search();
    }
    get("save").onclick = async () => {
      if (saving || !dirty) return;
      for (const key of Object.keys(types)) {
        const bad = data[key].findIndex(item => {
          if (key === "triggers" && item.data.some(p => p !== "prompt" && "spacer" in p &&
              (!Number.isInteger(p.spacer) || p.spacer < 0 || p.spacer > 1024))) return true;
          if (key === "triggers" && item.options) {
            const {delta=0,stay_open=0} = item.options;
            return !Number.isInteger(delta) || delta < 0 || delta > 1024 ||
              !Number.isInteger(stay_open) || stay_open < 0 || stay_open > 10000;
          }
          if (key === "timers" && item.data !== null) {
            if (item.data?.at != null) {
              const {at,onceAt} = item.data;
              return !Number.isInteger(at) || at < 0 || at >= 86400000 || typeof onceAt !== "boolean";
            }
            if (item.data?.interval != null) {
              const {interval,offset} = item.data;
              return !Number.isInteger(interval) || interval >= 86400000 ||
                !Number.isInteger(offset) || offset <= 0 || offset >= interval;
            }
            const ms = item.data?.once ?? item.data;
            return !Number.isInteger(ms) || ms < (typeof item.data === "object" ? 1 : 0) || ms >= 86400000;
          }
          if (key === "buttons") {
            const {columns,offset} = item.data;
            return !Number.isInteger(columns) || columns < 0 || columns > 99 ||
              !Number.isInteger(offset) || offset < 0 || offset >= Math.max(1,columns);
          }
          return key === "keys" && (!Number.isInteger(item.data[0]) || item.data[0] < -1 || item.data[0] > 0x01ffffff);
        });
        if (bad >= 0) {
          kind.value = key;
          redraw(bad);
          message(key==="timers" && items()[bad].data?.at != null ?
            "Enter a valid local time from 00:00 to 23:59:59.999." :
            key==="buttons" ? "Use 1 to 99 rows or columns, and fewer empty places than that, for " + caption(items()[bad],bad) + "." :
            "Enter a whole number in range for " + caption(items()[bad],bad) + ".",true);
          return;
        }
      }
      const staggeredChild = data.timers.findIndex(t=>(t.data?.interval != null || t.data?.at != null) &&
        t.parent != null && data.timers[t.parent].data !== null);
      if (staggeredChild >= 0) {
        kind.value = "timers";
        redraw(staggeredChild);
        message(data.timers[staggeredChild].data.at != null ?
          "Move the local clock timer to a group or Top level." :
          "Clear the first-fire offset or move the timer to a group or Top level.",true);
        return;
      }
      const triggerChild = data.triggers.findIndex(t=>data.triggers[t.parent]?.options?.once);
      if (triggerChild >= 0) {
        kind.value = "triggers";
        redraw(triggerChild);
        message("A one-shot trigger cannot have children. Choose another parent.",true);
        return;
      }
      const child = data.timers.findIndex(t=>{
        const parent = data.timers[t.parent]?.data;
        return parent?.once != null || parent?.onceAt;
      });
      if (child >= 0) {
        kind.value = "timers";
        redraw(child);
        message("A one-shot timer cannot have children. Choose another parent.",true);
        return;
      }
      clearLint();
      saving = true;
      body.inert = true;
      get("close").disabled = get("save").disabled = true;
      message("Saving…");
      try {
        const saved = await invoke("save_automation",{path,revision,data});
        load(saved,kind.value,selected);
        if (saved.warning) message(saved.warning,true);
        else message(live ? "Saved and applied to this profile." : "Saved. Changes apply the next time this file loads.");
      } catch (e) {
        message(String(e),true);
        get("save").disabled = false;
      } finally {
        saving = false;
        body.inert = false;
        get("close").disabled = false;
      }
    };
    try {
      const snapshot=await invoke("read_automation",{path});
      const target=live?.errorId===undefined ? null : snapshot.targets?.find(([id])=>id===live.errorId);
      if (live?.errorId!==undefined && !target) throw Error("This callback changed or the error expired. Reopen Show errors.");
      load(snapshot,target?.[1] ?? live?.category,target?.[2]);
      if (!dialog.open) return;
      // Keep Close in the footer until the toolbar loads, including on read errors.
      if (live) get("bar").append(get("close"));
      kind.onchange = () => redraw(items().length ? Math.max(0,items().indexOf(choices.get(kind.value))) : -1);
      list.onchange = () => { selected = list.selectedIndex; edit(); };
      get("add").onclick = () => create(false);
      get("group").onclick = () => create(true);
      if (target) {
        if (target[3] != null) {
          const label = "Lua condition "+(target[3]+1);
          message("Opened "+label+" in the trigger that reported the runtime error.");
          fields.querySelector('textarea[aria-label="'+label+'"]')?.focus();
          return;
        }
        message("Opened the callback that reported the runtime error. Check any functions it calls too.");
        fields.querySelector('textarea[aria-label="Lua source"]')?.focus();
        return;
      }
      if (kind.value === "triggers" && live?.triggerText) {
        create(false,live.triggerText);
        message("Unsaved trigger from selection. Review the pattern and add an action. It runs once you save it.");
        return;
      }
      message("New rules run once you save them.");
      (live && tabs.offsetWidth ? tabs.querySelector('[aria-pressed="true"]') : kind).focus();
    } catch (e) {
      message(String(e),true);
    }
  }
  function clearInspection() {
    document.getElementById("ae-pattern-debugger")?.dispatchEvent(new Event("clear-inspection"));
    document.getElementById("ae-recording-test")?.dispatchEvent(new Event("clear-inspection"));
    document.getElementById("ae-import-review")?.close();
    document.getElementById("ae-variables")?.dispatchEvent(new Event("clear-inspection"));
  }
  return {open,paintLua,luaKeys,completeLua,clearInspection,parseMushXml,decodeMush,mushLimit};
})();
