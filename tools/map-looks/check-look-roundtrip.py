"""Offline Mist -> Mudlet 5.1.2 -> Mist compatibility check. See README.md for the two binary arguments."""
import ctypes as ct
import errno
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
from xml.sax.saxutils import escape

mist = Path(sys.argv[1]).resolve(strict=True)
mudlet = Path(sys.argv[2]).resolve(strict=True)
root = Path(tempfile.mkdtemp(prefix="look-interop-", dir="/var/tmp"))
print(root, flush=True)

# Deny IPv4 and IPv6 even to background tasks. Keep local Qt sockets.
def offline():
    lib = ct.CDLL("libseccomp.so.2")
    class Arg(ct.Structure):
        _fields_ = [("index",ct.c_uint),("op",ct.c_uint),("a",ct.c_uint64),("b",ct.c_uint64)]
    lib.seccomp_init.restype = ct.c_void_p
    ctx = ct.c_void_p(lib.seccomp_init(0x7fff0000))
    syscall = lib.seccomp_syscall_resolve_name(b"socket")
    if not ctx or syscall < 0:
        raise RuntimeError("cannot initialize socket filter")
    for family in (socket.AF_INET, socket.AF_INET6):
        rule = Arg(0,4,int(family),0)
        if lib.seccomp_rule_add_array(ctx,0x50000 | errno.EPERM,syscall,1,ct.byref(rule)):
            raise RuntimeError("cannot restrict sockets")
    if lib.seccomp_load(ctx):
        raise RuntimeError("cannot load socket filter")
    lib.seccomp_release(ctx)

def env(home):
    data = {"HOME":str(home), "PATH":"/usr/bin:/bin", "LANG":"C.UTF-8", "CI":"1",
            "QT_QPA_PLATFORM":"offscreen", "QT_OPENGL":"software", "LIBGL_ALWAYS_SOFTWARE":"1",
            "DBUS_SESSION_BUS_ADDRESS":"unix:path="+str(home/"no-bus")}
    for key, folder in [("XDG_CONFIG_HOME",".config"),("XDG_DATA_HOME",".local/share"),
                        ("XDG_CACHE_HOME",".cache"),("XDG_RUNTIME_DIR","run"),("TMPDIR","tmp")]:
        path=home/folder
        path.mkdir(mode=0o700,parents=True,exist_ok=True)
        data[key]=str(path)
    if "QT_QPA_PLATFORM_PLUGIN_PATH" in os.environ:
        data["QT_QPA_PLATFORM_PLUGIN_PATH"]=str(Path(os.environ["QT_QPA_PLATFORM_PLUGIN_PATH"]).resolve(strict=True))
    return data

def run(stage,cmd,home):
    log=root/(stage+".log")
    with log.open("wb") as out:
        p=subprocess.Popen(cmd,cwd=home,env=env(home),stdin=subprocess.DEVNULL,
                           stdout=out,stderr=subprocess.STDOUT,start_new_session=True)
        try:
            code=p.wait(timeout=45)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid,signal.SIGKILL)
            p.wait()
            raise
    marker=root/(stage+".result")
    result=marker.read_text() if marker.exists() else "missing result"
    if code or result!="ok":
        raise RuntimeError(f"{stage} exited {code}, {result}. See {log}")
    print(stage,"passed",flush=True)

def wrap(stage,body):
    finish="closeMudlet()" if stage=="mudlet" else "os.exit(ok and 0 or 1)"
    return f"""
local path = "{root}/"
local ok, err = pcall(function()
openMapWidget()
{body}
end)
local f=assert(io.open(path.."{stage}.result","w"))
f:write(ok and "ok" or tostring(err))
f:close()
{finish}
"""

def run_mist(stage,body):
    home=root/stage
    home.mkdir()
    script=home/"test.lua"
    script.write_text(wrap(stage,body))
    run(stage,[mist,"127.0.0.1","1","--home",home,"--profile","MistLookFixture","--script",script],home)

offline()
run_mist("create", """
local area=assert(addAreaName("Fixture"))
assert(addRoom(10,area))
assert(setRoomEnv(10,42))
assert(setRoomUserData(10,"ordinary","preserved"))
assert(setRoomLook(10,{shape="cone",color={13,23,33},glow=0.25}))
assert(setEnvLook(42,{opacity=0.5,height=-1,scale={1,2,3}}))
assert(setAreaLook(area,{background={9,8,7},light=1.25,fog=0.125}))
assert(saveMap(path.."mist.dat",20))
assert(saveJsonMap(path.."mist.json"))
""")

home=root/"mudlet"
current=home/".config/mudlet/profiles/MistLookFixture/current"
current.mkdir(parents=True)
probe=wrap("mudlet", """
local function inspect()
    assert(getRoomEnv(10)==42)
    local area=assert(getRoomArea(10))
    local room=assert(getRoomUserData(10,"mist.look"))
    local env=assert(getMapUserData("mist.envLook.42"))
    local a=assert(getAreaUserData(area,"mist.look"))
    assert(room:find("cone",1,true) and env:find("opacity",1,true) and a:find("background",1,true))
    assert(getRoomUserData(10,"ordinary")=="preserved")
end
assert(loadMap(path.."mist.dat"))
inspect()
assert(saveMap(path.."mudlet.dat",20))
assert(setRoomUserData(10,"ordinary","must be replaced"))
assert(loadJsonMap(path.."mist.json"))
inspect()
assert(saveJsonMap(path.."mudlet.json"))
""")
script="tempTimer(0.2,function()\n"+probe+"\nend)"
xml = '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE MudletPackage>\n<MudletPackage version="1.001"><ScriptPackage><Script isActive="yes" isFolder="no"><name>MistRoundTrip</name><packageName/><script>'+escape(script)+'</script><eventHandlerList/></Script></ScriptPackage></MudletPackage>'
(current/"fixture.xml").write_text(xml)
run("mudlet",[mudlet,"--offline","--profile=MistLookFixture"],home)
run_mist("readback","""
local function inspect()
    assert(getRoomEnv(10)==42 and getRoomUserData(10,"ordinary")=="preserved")
    local r=getRoomLook(10)
    local e=getEnvLook(42)
    local a=getAreaLook(assert(getRoomArea(10)))
    assert(r.shape=="cone" and r.glow==0.25 and table.concat(r.color,",")=="13,23,33")
    assert(e.opacity==0.5 and e.height==-1 and table.concat(e.scale,",")=="1,2,3")
    assert(a.light==1.25 and a.fog==0.125 and table.concat(a.background,",")=="9,8,7")
end
assert(loadMap(path.."mudlet.dat"))
inspect()
assert(setRoomUserData(10,"ordinary","must be replaced"))
assert(loadJsonMap(path.."mudlet.json"))
inspect()
""")
