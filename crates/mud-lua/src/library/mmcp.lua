-- MudMaster Chat Protocol. Keep peer traffic entirely separate
-- from game input, command history and trigger evaluation.
local active, clock, encode, decode, listen, validIP = ...
local listener, listenPort, quiet
local api, peers, name = {}, {}, "MudletUser"
local socket
local function argument(method,index,value)
  if type(value)~="string" and type(value)~="number" then
    error("mmcp."..method..": bad argument #"..index.." (string or number expected, got "..type(value)..")",3)
  end
  return tostring(value)
end
local function valid(s)
  return type(s)=="string" and #s>0 and #s<=64 and not s:find("[~,%c]") and not s:find("\194[\128-\159]") and s:match("%S")
end
local function lookup(id)
  local target=tostring(id)
  local index=tonumber(target)
  for _,p in ipairs(peers) do
    if p.name and (p.id==index or (not index and p.name:lower()==target:lower())) then return p end
  end
end
local function notify()
  local n=0
  for _,p in ipairs(peers) do
    if p.name then n=n+1; p.id=n end
  end
  active(listener~=nil or #peers>0)
end
local function drop(p,reason)
  for i,v in ipairs(peers) do
    if v==p then
      p.sock:close()
      table.remove(peers,i)
      p.closed=true
      notify()
      if p.name then raiseEvent("sysMMCPPeerUpdateEvent",p.name) end
      if reason then echo("<CHAT> "..reason.."\n") end
      return true
    end
  end
end
local function queue(p,code,raw)
  if #p.out+#raw+2>65536 then return nil,"peer output queue full" end
  p.out=p.out..string.char(code)..raw.."\255"
  return true
end
local function send(code,text,filter,noMatch)
  local raw=encode(text)
  if not raw or #raw>16384 or raw:find("%z") then return nil,"invalid or oversized Latin-1 message" end
  local dest,connected={},false
  for _,p in ipairs(peers) do
    if p.name and not p.pending then connected=true end
    if p.name and not p.pending and (not filter or filter(p)) then
      if #p.out+#raw+2>65536 then return nil,"peer output queue full" end
      dest[#dest+1]=p
    end
  end
  if not connected then return nil,"no connected clients" end
  if #dest==0 then return nil,noMatch or "no matching connected clients" end
  for _,p in ipairs(dest) do queue(p,code,raw) end
  return true
end
function api.chatName(value)
  if value==nil then return name end
  value=argument("chatName",1,value)
  if value=="" then value="MudletUser" end
  if value:find("~",1,true) then return nil,"chat name cannot contain a tilde" end
  if not valid(value) or not encode(value) then return nil,"invalid chat name" end
  if #peers>0 then
    for _,p in ipairs(peers) do if not p.name or p.pending then return nil,"call in progress" end end
    local ok,err=send(1,value)
    if not ok then return nil,err end
  end
  name=value
  return true
end
function api.call(host,port)
  host=argument("call",1,host)
  port=port==nil and 4050 or tonumber(port)
  if not port then error("mmcp.call: bad argument #2 (port number expected)",2) end
  if port%1~=0 or port<1 or port>65535 then return nil,"invalid port number "..port end
  if #host>255 or not host:match("^[%w%.:%-]+$") then return nil,"invalid host" end
  if #peers>=16 then return nil,"too many peers" end
  for _,p in ipairs(peers) do
    if p.host==host and p.port==port then return nil,"already calling that endpoint" end
  end
  socket=socket or require("socket")
  local sock=socket.tcp()
  sock:settimeout(0)
  local ok,err=sock:connect(host,port)
  if not ok and err~="timeout" then sock:close(); return nil,err end
  -- Never advertise the user's LAN address.
  peers[#peers+1]={host=host,port=port,sock=sock,version="",buf="",connecting=true,
    out="CHAT:"..encode(name).."\n0.0.0.0"..string.format("%-5d",listenPort or 4050),deadline=clock()+15}
  notify()
  return true
end
function api.getClientList()
  local list={}
  for _,p in ipairs(peers) do
    if p.name then list[p.id]={id=p.id,name=p.name,host=p.host,port=p.port,version=p.version,pending=p.pending or false} end
  end
  if #list>0 then return list end
  return nil
end
function api.displayClientList()
  raiseEvent("sysMMCPChatMessage","System","ChatClient list (P: Private, I: Ignored, S: Being Snooped)")
  for _,p in ipairs(api.getClientList() or {}) do echo("<CHAT> "..p.id.." "..p.name.." "..(p.pending and "(pending)" or p.version).."\n") end
  return true
end
local function targeted(method,fn)
  return function(id,value)
    id=argument(method,1,id)
    if method=="chatTo" or method=="setGroup" then value=argument(method,2,value) end
    if method=="getClientFlags" and not api.getClientList() then return nil,"no connected clients" end
    local p=lookup(id)
    if not p then return nil,"no client by that name or id" end
    return fn(p,value)
  end
end
-- Never change peer privacy or enable relaying or observation.
for _,method in ipairs({"setPrivate","serve","snoop","allowSnoop"}) do
  api[method]=targeted(method,function() return nil,"peer sharing is disabled" end)
end
api.disconnect=targeted("disconnect",function(p) return drop(p) end)
api.ignore=targeted("ignore",function(p) p.ignored=not p.ignored; return true end)
api.getClientFlags=targeted("getClientFlags",function(p) return p.ignored and "  PI    " or "  P     " end)
api.ping=targeted("ping",function(p)
  if p.pending then return nil,"accept the call first" end
  return queue(p,26,tostring(clock()))
end)
api.setGroup=targeted("setGroup",function(p,group)
  if not valid(group) or not encode(group) or #encode(group)>15 then return nil,"invalid group" end
  p.group=group
  return true
end)
api.chatTo=targeted("chatTo",function(target,msg)
  return send(5,name.." chats to you, '"..msg.."'\n",function(p) return p==target end)
end)
function api.chatAll(msg)
  msg=argument("chatAll",1,msg)
  return send(4,name.." chats to everybody, '"..msg.."'\n")
end
function api.emoteAll(msg)
  msg=argument("emoteAll",1,msg)
  return send(4,name.." "..msg.."\n")
end
function api.chatGroup(group,msg)
  group=argument("chatGroup",1,group)
  msg=argument("chatGroup",2,msg)
  local raw=encode(group)
  if not valid(group) or not raw or #raw>15 then return nil,"invalid group" end
  return send(6,group..string.rep(" ",15-#raw)..name.." chats to the group, '"..msg.."'\n",
    function(p) return p.group==group end,"nobody in group '"..group.."' now")
end
function api.sendSideChannel(channel,msg)
  channel=argument("sendSideChannel",1,channel)
  msg=argument("sendSideChannel",2,msg)
  if not channel:match("^[%w_]+$") then return nil,"invalid channel" end
  return send(40,channel..","..msg,function(p)
    local v=p.version:lower()
    return v:find("mudlet",1,true) or v:find("m*st",1,true)
  end)
end
function api.startServer(port)
  if listener then return nil,"already listening" end
  if port~=nil then
    port=tonumber(port)
    if not port or port%1~=0 or port<1 or port>65535 then return nil,"invalid port" end
  end
  local handle,result=listen(port)
  if not handle then return nil,result end
  listener,listenPort=handle,result
  notify()
  return true
end
function api.stopServer()
  if not listener then return nil,"not listening" end
  listener:close()
  listener,listenPort=nil,nil
  notify()
  return true
end
function api.doNotDisturb()
  quiet=not quiet
  return true
end
local function refuse(p)
  -- Don't send the local chat name to callers who have not been accepted.
  p.sock:send("NO:\n")
  return drop(p)
end
api.deny=targeted("deny",function(p)
  if not p.pending then return nil,"no pending call" end
  return refuse(p)
end)
api.accept=targeted("accept",function(p)
  if not p.pending then return nil,"no pending call" end
  if clock()>p.deadline then refuse(p); return nil,"call expired" end
  p.pending=false
  p.out="YES:"..encode(name).."\n"
  queue(p,19,"M*st")
  return true
end)
local function incoming(p)
  if quiet or p.eof or #p.buf>128 or p.buf:find("[%z\255]") then return refuse(p) end
  local pos=p.buf:find("\n",1,true)
  if not pos then return end
  local raw=p.buf:sub(1,pos-1):match("^CHAT:(.+)$")
  if not raw then return refuse(p) end
  -- The address and fixed-width port have no delimiter. Wait for both
  -- fields, and use only the actual socket address for peer identity.
  local suffix=p.buf:sub(pos+1)
  if #suffix<7 then return end
  local addr,field=suffix:sub(1,-6),suffix:sub(-5)
  if not validIP(addr) or not field:match("^ *%d+ *$") then return end
  local port=tonumber(field)
  local who=decode(raw)
  if not port or port<1 or port>65535 or not valid(who) or tonumber(who) or lookup(who) then
    return refuse(p)
  end
  p.name,p.port,p.pending,p.buf,p.deadline=who,port,true,"",clock()+30
  notify()
  echo("<CHAT> Incoming call from "..who.." ("..p.host.."). Use mmcp.accept("..p.id..") or mmcp.deny("..p.id..").\n")
  raiseEvent("sysMMCPPeerUpdateEvent",who)
end
local function receive(p,code,raw)
  if code==26 then return queue(p,27,raw) end
  local text=decode(raw)
  if code==19 then p.version=decode(raw:sub(1,256)):gsub("%c","")
  elseif code==1 then
    if not valid(text) or tonumber(text) or (lookup(text) and lookup(text)~=p) then return false end
    p.name=text
    raiseEvent("sysMMCPPeerUpdateEvent",text)
  elseif not p.ignored then
    if code==40 then
      local channel,msg=text:match("^([%w_]+),(.*)$")
      if channel then raiseEvent("sysMMCPSideChannelMessage",p.name,channel,msg) end
    elseif code==4 or code==5 or code==6 or code==7 then
      if code==6 then text=decode(raw:sub(16)) end
      local clean=text:gsub("\27%[[0-9;]*m",""):gsub("[%z\1-\9\11-\31\127]","")
        :gsub("\194[\128-\159]"," "):gsub("\n+","\n"):gsub("^\n",""):gsub("\n$","")
      -- Name the sender on every line, so a peer cannot forge other output.
      local from="<CHAT> "..p.name.." | "
      echo(from..clean:gsub("\n",function() return "\n"..from end).."\n")
      raiseEvent("sysMMCPChatMessage",p.name,text)
    end
  end
  return true
end
local function tick(p)
  if p.pending and clock()>p.deadline then return refuse(p) end
  if not p.name and clock()>p.deadline then return drop(p,"Call timed out.") end
  if p.connecting then
    local _,w,err=socket.select(nil,{p.sock},0)
    if err=="timeout" then return end
    if err or not w[1] then return drop(p,"Connection failed.") end
    p.connecting=false
  end
  if #p.out>0 then
    local n,err,last=p.sock:send(p.out)
    if not n and err~="timeout" then return drop(p,"Connection lost.") end
    p.out=p.out:sub((n or last)+1)
  end
  if #p.buf<32768 and not p.eof then
    local data,err,partial=p.sock:receive(8192)
    p.buf=p.buf..(data or partial)
    p.eof=err and err~="timeout"
  end
  if p.pending then
    if p.eof or #p.buf>0 then return refuse(p) end
    return
  end
  if p.incoming and not p.name then return incoming(p) end
  if not p.name then
    local pos=p.buf:find("\n",1,true)
    if not pos and #p.buf<=128 and not p.eof then return end
    local who=pos and pos<=128 and p.buf:sub(1,pos-1):match("^YES:([^\255]+)\r?$")
    if who then who=decode(who:gsub("\r$","")) end
    if not valid(who) or tonumber(who) or lookup(who) then return drop(p,"Call refused or invalid peer name.") end
    p.buf=p.buf:sub(pos+1)
    p.name=who
    notify()
    queue(p,19,"M*st")
    raiseEvent("sysMMCPPeerUpdateEvent",who)
  end
  for _=1,16 do
    if p.closed then return end
    local pos=p.buf:find("\255",1,true)
    if not pos then
      if p.eof or #p.buf>16385 then drop(p) end
      return
    end
    if pos<2 or pos>16386 then return drop(p,"Invalid chat frame.") end
    local code,raw=p.buf:byte(),p.buf:sub(2,pos-1)
    p.buf=p.buf:sub(pos+1)
    if not receive(p,code,raw) then return drop(p,"Invalid peer update.") end
  end
end
mmcp=api
local busy=false
return function()
  if busy then return end
  busy=true
  if listener and #peers<16 then
    local ok,sock,host=pcall(listener.accept,listener)
    if ok and sock then
      peers[#peers+1]={sock=sock,host=host,version="",buf="",out="",incoming=true,deadline=clock()+15}
    elseif not ok or host then
      api.stopServer()
      echo("<CHAT> Listener stopped after an error.\n")
    end
  end
  local snapshot={}
  for i,p in ipairs(peers) do snapshot[i]=p end
  for _,p in ipairs(snapshot) do
    if not p.closed and not pcall(tick,p) then pcall(drop,p,"Peer processing failed.") end
  end
  busy=false
end
