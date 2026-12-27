"""Regression probes for pinned community packages. Run only in a disposable offline VM."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import resource
import signal
import subprocess
import tempfile

from catalogue_repairs import REPAIR_EXAMPLES, write_copy

MANIFEST = Path(__file__).with_name("catalogue.json")
PROBE = """
local loaded, line = false, false
registerAnonymousEventHandler("sysLoadEvent", function(_, fresh)
    loaded = fresh and #GET_ITEMS() > 0
end)
tempExactMatchTrigger("Harbour catalogue probe", function() line = true end)
registerAnonymousEventHandler("sysExitEvent", function()
    -- Exit handlers may print status without a trailing newline.
    if loaded and line then
        print("")
        print("CATALOGUE_PROBE_OK")
    end
end)
"""


# Load optional libraries only for the separate example probes. The
# standalone startup matrix always tests one archive in a fresh home.
COMPANIONS = {
    "materia-magica-gui.mpackage": "vyzor.mpackage",
    "Achaean System.mpackage": "mudlet-mapper.xml",
    "akayan-gui-creator.mpackage": "vyzor.mpackage",
    "akayan-ui.mpackage": "vyzor.mpackage",
    "car-animation.mpackage": "vyzor.mpackage",
    "cleftofdimensions.mpackage": "generic_mapper.mpackage",
}

# The compass demo uses specific numeric destinations for its link hints.
MAP_EXAMPLES = {
    "asciiexitcompass.mpackage": """
        local start = getLineCount(cmpas.windoName)
        cmpas:drawCompass(getPlayerRoom())
        assert(windowType(cmpas.windoName) == "miniconsole")
        local lines = getLines(cmpas.windoName, start, getLineCount(cmpas.windoName))
        assert(table.concat(lines):find("COMPASS", 1, true))
    """,
}

PROBE_MAP = """<map><areas><area id="1" name="Harbour"/></areas><rooms>
<room id="1" area="1" title="Quay"><exit direction="north" target="3"/></room>
<room id="2" area="1" title="Pier"/>
<room id="3" area="1" title="Market"/>
<room id="5" area="1" title="Wharf"/>
<room id="6" area="1" title="Slipway"/>
</rooms></map>"""

# Minimal table.save payloads. A nested {2} references the second table.
# These profile files are writable by the probe because exit handlers save them.
SAVED_PROFILES = {
    "text-map-tile-map.mpackage": (
        "mapper.options.lua", 'return {{locked_areas={2}, options={3}}, {}, {slowwalk=true}}'
    ),
    "darmirs-speech-type-package.mpackage": (
        "spType.save", 'return {{speech="stutter", stIntensity=4, commCommand={2}, stutterlist={3}}, {"say"}, {"ch"}}'
    ),
    "earthshaker-aetolian-curing-system.mpackage": (
        "earthshaker.settings", 'return {{target_highlight={2}}, {enabled=true, color="green"}}'
    ),
    "mp3-player-playlist-manager.mpackage": (
        "mp3.songPlaylist.lua", 'return {{"harbour.mp3", "quay.mp3"}}'
    ),
}

# Exercise cancellation with a real client socket but no remote connection.
CANCEL_MAP = """
    local item = {soc = require("socket").tcp()}
    local tasks = MapDownloader._MapList
    local count = #tasks
    table.insert(tasks, item)
    MapDownloader.cancelMap(item, "offline test")
    assert(item.state == "invalid" and #tasks == count)
"""

# Seed an existing database in a separate process before testing migration.
DATABASE_PROFILES = {
    "cofudlet.mpackage": """
        local saved = db:create("cofudlet", {
            conf = {key = "", value = "", _index = {"key"}, _unique = {"key"}}
        })
        assert(db:add(saved.conf, {key = "version", value = "2"}))
        print("PROFILE_READY")
    """
}

EXAMPLES = {
    "Achaean Time Tracker.mpackage": """
        local day, order, duration = getMoonCycleProgress("Full Moon")
        assert(day == 17 and order == 5 and duration == 1)
        assert(moonIcon("Full Moon") == "🌕" and moonPhaseOrder("Waning Crescent") == 8)
    """,
    "Emojis.mpackage": r"""
        assert(emojiList["+1"] == "👍" and emojiList["100"] == "💯")
        local output, original = {}, echo
        echo = function(text) output[#output+1] = text end
        emojiSearch("^8ball$")
        echo = original
        assert(#output == 1 and output[1] == "8ball - 🎱\n")
    """,
    "Haven Colour Copy.mpackage": """
        assert(rgbToHex(23, 42, 187) == "`#172abb")
        assert(rgbToHex(255, 255, 255) == "`#ffffff")
    """,
    "LusterniaChatTabs.mpackage": """
        LusterniaChatTabs.gaggedMobs = {harbour = true}
        LusterniaChatTabs.saveGaggedMobs()
        LusterniaChatTabs.gaggedMobs = {}
        LusterniaChatTabs.loadGaggedMobs()
        assert(LusterniaChatTabs.gaggedMobs.harbour == true)
    """,
    "Myhaven browser.mpackage": """
        local text, count = strip_colormarkup("<red>Port<reset> and <blue>sea<reset>")
        assert(text == "Port and sea" and count == 4)
    """,
    "cssman.mpackage": r"""
        local sheet = CSSMan.new("color: coral;\nfont-size: 12pt;")
        assert(sheet:get("color") == "coral" and sheet:get("font-size") == "12pt")
        sheet:set("color", "navy")
        local copy = CSSMan.new(sheet:getCSS())
        assert(copy:gettable().color == "navy" and copy:get("font-size") == "12pt")
    """,
    "cron-daemon.mpackage": """
        local before = #cron.joblist
        local job = {id="mist-probe",minute="*",hour="*",day="*",weekday="*",month="*",command="look"}
        cron.add(job)
        assert(#cron.joblist == before + 1 and cron.joblist[before+1].id == job.id)
        cron.delete(job.id)
        assert(#cron.joblist == before)
    """,
    "materia-magica-gui.mpackage": "assert(Vyzor and MMGui.Drawn and MMGui.Map and MMGui.Frames.top_container)",
    **MAP_EXAMPLES,
    "text-map-tile-map.mpackage": """
        assert(mmp.settings.slowwalk == true)
        mmp.settings:setOption("slowwalk", false, true)
        mmp_save_options()
        assert(mmp_load_locks().options.slowwalk == false)
    """,
    "cofudlet.mpackage": "assert(cofudlet.version() == 3)",
    "darmirs-speech-type-package.mpackage": """
        -- This package loads into darmir but saves the nested spType table.
        assert(darmir.stIntensity == 4 and darmir.commCommand[1] == "say")
        darmir.spType.stIntensity = 2
        darmirSpTypeOnExit()
        darmirSpTypeOnStart()
        assert(darmir.stIntensity == 2)
    """,
    "earthshaker-aetolian-curing-system.mpackage": """
        assert(ksys.settings.target_highlight.color == "green")
        ksys.settings.target_highlight.color = "blue"
        saveSettings()
        local copy = {}
        table.load(getMudletHomeDir() .. "/earthshaker.settings", copy)
        assert(copy.target_highlight.color == "blue")
    """,
    "mp3-player-playlist-manager.mpackage": """
        assert(mp3.songPlaylist[1] == "harbour.mp3" and mp3.songPlaylist[2] == "quay.mp3")
        table.remove(mp3.songPlaylist, 1)
        mp3.save()
        mp3.songPlaylist = {}
        mp3.load()
        assert(#mp3.songPlaylist == 1 and mp3.songPlaylist[1] == "quay.mp3")
    """,
    "Achaean System.mpackage": 'assert(type(mmp.formatSearchResults) == "function")',
    "AchaeaChatTabs.mpackage": """
        assert(type(require("AchaeaChatTabs.emco")) == "table")
        AchaeaChatTabs.echo("Harbour")
        assert(type(AchaeaChatTabs.config) == "table")
    """,
    "ArkadiaInstaller.mpackage": """
        local start = lfs.currentdir()
        assert(lfs.isdir(getMudletHomeDir()))
        assert(not lfs.isdir(getMudletHomeDir() .. "/missing-test-directory"))
        assert(lfs.currentdir() == start)
    """,
    "Caffeine.mpackage": """
        Caffeine.startTimer()
        assert(remainingNamedTimer("Caffeine", "Caffeine:timer") >= 0)
        Caffeine.stopTimer()
        assert(not table.contains(getNamedTimers("Caffeine"), "Caffeine:timer"))
    """,
    "Chatter.mpackage": """
        local color = {23, 42, 187}
        assert(Chatter.dtag(color) == "<23,42,187>")
        assert(Chatter.css(color):lower():find("172abb", 1, true))
    """,
    "MudletBusted.mpackage": """
        assert(bustedState.isBustedAvailable() and bustedState.initRun)
        assert(busted.monotime() >= 0 and busted.gettime() > 0)
        assert(type(busted.subscribe) == "function")
    """,
    "MumeSpellTimers.mpackage": """
        MumeSpellTimers:initiateAffects()
        local spell = MumeSpellTimers.affects.sanctuary
        assert(spell.duration == 270 and ("You start glowing."):match(spell.initString_1))
    """,
    "achaea-iron-realms-map-downloader.mpackage": CANCEL_MAP,
    "arkadia.mpackage": """
        assert(ready and scripts_loaded and mudlet.supports.coroutines)
        assert(type(scripts.utils.download_all_data) == "function")
    """,
    "ire-map-display.mpackage": CANCEL_MAP,
    "oo-wrapper-for-mudlet-trigger-objects.mpackage": """
        local wrapper = dofile(getMudletHomeDir() .. "/oo-wrapper-for-mudlet-trigger-objects/package.xml")
        local trigger = wrapper.Trigger:new{triggerType="SUBSTRING", substring="test", code=function() end}
        local id = assert(trigger.triggerID)
        trigger:disable()
        assert(not trigger:isEnabled())
        trigger:enable()
        assert(trigger:isEnabled())
        trigger = nil
        collectgarbage("collect")
        collectgarbage("collect")
        assert(not killTrigger(id))
    """,
    "akayan-gui-creator.mpackage": "assert(Vyzor and Transparent and SemiTransparent)",
    "akayan-ui.mpackage": 'assert(Vyzor and type(fishing) == "table")',
    "car-animation.mpackage": 'assert(Vyzor and type(Car.XPos) == "number")',
    "cleftofdimensions.mpackage": 'assert(map and cleft and type(cleft.vars) == "table")',
    "convert-arbitrary-string-to-color-consistently.mpackage": """
        local a, b = string.tocolor("Harbour"), string.tocolor("Harbour")
        assert(#a == 3 and #b == 3)
        for i=1,3 do assert(a[i] == b[i] and a[i] >= 0 and a[i] <= 255) end
    """,
    "dice.mpackage": """
        assert(dice.min(2, 6, 3) == 5 and dice.max(2, 6, 3) == 15)
        local roll = dice.roll(2, 6, 3)
        assert(roll >= 5 and roll <= 15)
    """,
    "i18n-support-for-mudlet-scripts.mpackage": """
        i18n.load({en = {port = "Welcome, %{name}"}, fr = {port = "Bienvenue, %{name}"}})
        i18n.setLocale("fr")
        assert(i18n("port", {name = "Ana"}) == "Bienvenue, Ana")
        i18n.setLocale("en")
        assert(i18n("port", {name = "Ana"}) == "Welcome, Ana")
    """,
    "moving-label-demo.mpackage": """
        local x, y = getMousePosition()
        assert(type(x) == "number" and type(y) == "number")
        assert(windowType("clickGeneratedLabel") == "label")
    """,
    "table-save-load-helper.mpackage": """
        local path = getMudletHomeDir() .. "/saved-test.lua"
        harbourCargo = {hold = {casks = 14}}
        demonnic.tsave:save("harbourCargo", path)
        harbourCargo = nil
        demonnic.tsave:load("harbourCargo", path)
        assert(harbourCargo.hold.casks == 14)
    """,
}


def limits():
    for key, limit in [(resource.RLIMIT_AS, 768 << 20), (resource.RLIMIT_FSIZE, 2 << 20),
                       (resource.RLIMIT_NPROC, 32), (resource.RLIMIT_CORE, 0)]:
        resource.setrlimit(key, (limit, limit))


def launch(command, home, uid, *, timeout=20):
    env = dict(HOME=str(home), TMPDIR=str(home), LANG="C.UTF-8", PATH="/bin:/usr/bin",
               MUD_CLIENT_LUA_COMPAT="5.1")
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        with subprocess.Popen(command, cwd=home, stdin=subprocess.DEVNULL, stdout=out,
                              stderr=err, env=env, user=uid, group=uid, extra_groups=[],
                              preexec_fn=limits, start_new_session=True) as proc:
            try:
                code = proc.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                code = 124
            finally:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
        out.seek(0)
        err.seek(0)
        return code, out.read(), err.read()


def exercise(binary, archive, mode, uid, example=None):
    with tempfile.TemporaryDirectory() as name:
        home = Path(name)
        os.chown(home, uid, uid)
        if mode == "inspect":
            flag = "--inspect-module" if archive.suffix.lower() == ".xml" else "--inspect-package"
            return launch([binary, flag, archive], home, uid)
        script = home / "probe.lua"
        probe = PROBE.replace("GET_ITEMS", "getPackages" if mode == "package" else "getModules")
        before = []
        if example and archive.name in SAVED_PROFILES:
            filename, contents = SAVED_PROFILES[archive.name]
            saved = home / filename
            saved.write_text(contents)
            os.chown(saved, uid, uid)
        if example and (archive.name in MAP_EXAMPLES or archive.name == "PRS.mpackage"):
            startup_map = home / "harbour.xml"
            startup_map.write_text(PROBE_MAP)
            before.extend(["--map", startup_map, "--room", "1"])
        if example and archive.name in COMPANIONS:
            library = archive.parent / COMPANIONS[archive.name]
            flag = "--preload-module" if library.suffix.lower() == ".xml" else "--package"
            before.extend([flag, library])
            # A nonempty list could be just the companion. Check the target too.
            target = json.dumps(archive.stem)
            getter = "getPackages" if mode == "package" else "getModules"
            example = f"assert(table.contains({getter}(), {target}))\n" + example
        if example:
            probe = probe.replace("line = true", example + "\nline = true")
        delay = 0
        if example and archive.name == "arkadia.mpackage":
            # Cover the package's 700 ms deferred initialization even on fast hosts.
            probe = "local ready = false; tempTimer(0.8, function() ready = true end)\n" + probe
            delay = 1200
        script.write_text(probe)
        replay = home / "test.dat"
        data = b"Harbour catalogue probe\r\n"
        replay.write_bytes(delay.to_bytes(4, "big") + len(data).to_bytes(4, "big") + data)
        if example and archive.name in DATABASE_PROFILES:
            setup = home / "seed.lua"
            setup.write_text(DATABASE_PROFILES[archive.name])
            status, out, err = launch([binary, "--replay", replay, "--home", home, "--script", setup], home, uid)
            if status or b"PROFILE_READY" not in out.splitlines() or b"Lua:" in err:
                return status or 1, out, err or b"database preparation failed"
        return launch([binary, "--replay", replay, "--home", home, *before, "--" + mode, archive,
                       "--script", script], home, uid, timeout=60 if example else 20)


def test_item(binary, archive, index, example=None):
    result = {}
    modes = ("package", "module") if example else ("inspect", "package", "module")
    for offset, mode in enumerate(modes):
        code, stdout, stderr = exercise(binary, archive, mode, 10000 + index * 3 + offset, example)
        if code or b"Lua:" in stderr or b"stack traceback" in stderr:
            status = "timeout" if code == 124 else "failed"
            result[mode + "_error"] = stderr.decode(errors="replace").strip()[:360] or str(code)
        elif mode == "inspect":
            status = "partial" if b"Skipped:" in stdout else "pass"
        elif b"CATALOGUE_PROBE_OK" not in stdout.splitlines():
            status = "incomplete"
        else:
            status = "pass"
        result[mode] = status
    return result


def inventory_digest(items):
    # Preserve result indexing across baseline promotions.
    identities = [(entry["file"], entry["sha256"]) for entry in items]
    return hashlib.sha256(json.dumps(identities).encode()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["run"])
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--archives", type=Path, required=True)
    parser.add_argument("--shard", type=int, default=0)
    parser.add_argument("--shards", type=int, default=1)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--examples", action="store_true")
    group.add_argument("--repairs", action="store_true")
    args = parser.parse_args()
    if not 0 <= args.shard < args.shards:
        parser.error("invalid shard number")
    if not Path("/etc/mud-catalogue-disposable-guest").exists() or os.getuid() != 0:
        parser.error("Requires a disposable offline guest. See docs/catalogue.md")
    baseline = json.loads(MANIFEST.read_text())
    print("CATALOGUE", inventory_digest(baseline["items"]),
          hashlib.sha256(args.binary.read_bytes()).hexdigest(),
          "repairs" if args.repairs else "examples" if args.examples else "startup", flush=True)
    if args.examples:
        pinned = {entry["file"]: entry["sha256"] for entry in baseline["items"]}
        for name in set(COMPANIONS.values()):
            if hashlib.sha256((args.archives / name).read_bytes()).hexdigest() != pinned[name]:
                raise ValueError("unexpected companion digest for " + name)
    probes = REPAIR_EXAMPLES if args.repairs else EXAMPLES if args.examples else None
    failed = 0
    tested = 0
    for index, item in enumerate(baseline["items"]):
        if index % args.shards != args.shard:
            continue
        example = probes.get(item["file"]) if probes else None
        if probes and not example:
            continue
        path = args.archives.resolve() / item["file"]
        if hashlib.sha256(path.read_bytes()).hexdigest() != item["sha256"]:
            raise ValueError("unexpected package digest for " + item["file"])
        if args.repairs:
            path = write_copy(path, Path("/tests/corrected"))
            path.chmod(0o644)
        tested += 1
        result = test_item(args.binary.resolve(), path, index, example)
        print("RESULT", index, json.dumps(result), flush=True)
        required = ("package", "module") if example else item["required"]
        regressions = [mode for mode in required if result[mode] != "pass"]
        if regressions:
            print("REGRESSION", json.dumps(item["file"]), *regressions, flush=True)
            failed += 1
    if not tested:
        parser.error("no cases selected")
    print("Regressions", failed)
    return int(bool(failed))


if __name__ == "__main__":
    raise SystemExit(main())
