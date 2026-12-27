"""Create a separate corrected copy of a supported, byte-identical catalogue archive."""
import argparse
import hashlib
import io
from pathlib import Path
import zipfile


# CK 25.01.27. Correct the constants field used by CK:CompactDB on exit.
def _ck(xml: str) -> str:
    source = "    db:delete(ck.db.schema.Constants, db:not_in(ck.db.schemna.Constants.name, names))"
    if xml.splitlines().count(source) != 1 or xml.count(source) != 1:
        raise ValueError("unexpected CK constants compaction statement")
    return xml.replace(source, source.replace("schemna", "schema"))


_CK = """
local ck = require("CK")
local names = ck:constant_names()
assert(type(names) == "table")
local column = assert(ck.db.schema.Constants.name)
assert(db:not_in(column, names))
"""


# ProgressDisplayinator 1.0.0. Both script copies render before a second elapses.
def _progress(xml: str) -> str:
    for rate, expression in (
        ("xph", "total / (duration / 60 / 60)"),
        ("gps", "total / duration"),
        ("gph", "total / (duration/60/60)"),
    ):
        assignment = f"  local {rate} = "
        source = assignment + expression
        if xml.splitlines().count(source) != 2 or xml.count(source) != 2:
            raise ValueError(f"unexpected ProgressDisplayinator {rate} calculation")
        xml = xml.replace(source, assignment + f"duration &gt; 0 and {expression} or 0")
    return xml


_PROGRESS = r"""
local p = setmetatable({console = {
  clear = function(c) c.text = "" end,
  cecho = function(c, text) c.text = c.text .. text end
}}, {__index = ProgressDisplay})
local clock = os.time
local now = clock()
os.time = function() return now end
local ok, err = pcall(function()
  p:reset()
  p:expCheck()
  p:goldCheck()
  assert(p.console.text:find("Exp/Hour    : <green>0\n", 1, true))
  assert(p.console.text:find("Gold/Second : <green>0.00\n", 1, true))
  assert(p.console.text:find("Gold/Hour   : <green>0.00", 1, true))
  p.goldLog[1] = {where = {}, amount = 120}
  now = now + 60
  p:expCheck()
  p:goldCheck()
  assert(p.console.text:find("Gold/Second : <green>2.00\n", 1, true))
  assert(p.console.text:find("Gold/Hour   : <green>7200.00", 1, true))
end)
os.time = clock
assert(ok, err)
"""


# Opt-in PRS 1.8.0 repair. Run only in a fresh profile with PROBE_MAP, room 1.
_PRS = """
assert(GUI.tabwindow4 and PRSchat.EMCO.mc.Chat and PRSchat.EMCO.mc.Tell)
assert(GUI.tabwindow4.Chatcenter and GUI.tabwindow4.Tellcenter)
local revision = require("PRS.revisionator"):new({name = "prsRevisionator"})
assert(revision:getAppliedPatch() == 1, "PRS chat migration did not finish")
assert(PRSchat.triggers.tell_trigger_id and core.events.ongmcpchar)
local original = asciiMap.currentZoom
onZoomIn()
assert(asciiMap.currentZoom == original + 1)
onZoomOut()
assert(asciiMap.currentZoom == original)
"""


def _prs(xml: str) -> str:
    if hashlib.sha256(xml.encode()).hexdigest() != "4daab06ad550b402c14d14fb0cce654e6b6a530f2064c23620cfccaf7e817234":
        raise ValueError("Expected unmodified PRS 1.8.0 PRS.xml")
    # PRS chat transfers consoles to GUI.tabwindow4 during initialization.
    chat = xml.rindex("<Script ", 0, xml.index("<name>prs-chat</name>"))
    gui = xml.rindex("<Script ", 0, xml.index("<name>prs-gui</name>"))
    end = xml.index("</Script>", gui) + len("</Script>")
    xml = xml[:chat] + xml[gui:end] + xml[chat:gui] + xml[end:]
    # Match the methods defined in bundled emco.lua, including the receiver.
    return (xml.replace("PRSchat.EMCO:setinactiveTabFGColor(", "PRSchat.EMCO:setInactiveTabFGColor(")
               .replace("PRSchat.EMCO:enableTimeStamp(", "PRSchat.EMCO:enableTimestamp(")
               .replace("PRSchat.EMCO.setconsoleColor(", "PRSchat.EMCO:setConsoleColor("))


RECIPES = {
    "CK.mpackage": (
        "c964b88d5ae72a68241675a0c64e5a23589bed65dba68cc05e5c1dc5405105d0",
        _ck, _CK,
    ),
    "ProgressDisplayinator.mpackage": (
        "b4dbb7e7e464a8f3d16741ee1b15391e57aece5e2800d1a3ebf58742f419f656",
        _progress, _PROGRESS,
    ),
    "PRS.mpackage": (
        "19048eb8bd8c7f8b1d14d47ab95173812702d1c0ac25f9e9e0311048903158af",
        _prs, _PRS,
    ),
}
REPAIR_EXAMPLES = {name: recipe[2] for name, recipe in RECIPES.items()}


def repair_bytes(name, data):
    if name not in RECIPES:
        raise ValueError("unsupported archive name")
    digest, repair, _ = RECIPES[name]
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("expected the original pinned " + name)
    target = Path(name).stem + ".xml"
    output = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as source, zipfile.ZipFile(output, "w") as dest:
        if source.namelist().count(target) != 1:
            raise ValueError("missing or ambiguous XML")
        for entry in source.infolist():
            content = source.read(entry)
            if entry.filename == target:
                content = repair(content.decode()).encode()
            dest.writestr(entry, content)
    return output.getvalue()


def write_copy(source, directory):
    data = repair_bytes(source.name, source.read_bytes())
    directory.mkdir(parents=True, exist_ok=True)
    target = directory / source.name
    with target.open("xb") as stream:
        stream.write(data)
    return target


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    try:
        print(write_copy(args.source, args.directory))
    except (ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
