"""Check the audit runner against a fixture whose outcomes are known."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
BINARY = os.environ.get("MUD_CLIENT", ROOT / "target/debug/mist-client")


class SpecRunner(unittest.TestCase):
    def test_virtual_and_headless_window_modes(self):
        with tempfile.TemporaryDirectory() as directory:
            tests = Path(directory) / "src/mudlet-lua/tests"
            tests.mkdir(parents=True)
            (tests / "Window_spec.lua").write_text("""
                it("has a virtual window", function()
                    local x, y = getMousePosition()
                    assert.are.equal(0, x)
                    assert.are.equal(0, y)
                    assert.is_true(showNotification("in memory"))
                    assert.are.equal(1, getProfileTabNumber())
                end)
                it("has no window", function()
                    local x, reason = getMousePosition()
                    assert.is_nil(x)
                    assert.are.equal("the profile has no main window", reason)
                    assert.is_nil(showNotification("in memory"))
                    local tab, reason = getProfileTabNumber()
                    assert.is_nil(tab)
                    assert.are.equal("could not retrieve the tab number", reason)
                end)
            """)
            command = [sys.executable, ROOT / "tools/api-behaviour.py", directory, BINARY]
            for flags, expected in [([], ["pass", "fail"]), (["--headless"], ["fail", "pass"])]:
                with self.subTest(flags=flags):
                    rows = subprocess.check_output(command + flags, text=True, timeout=30).splitlines()
                    self.assertEqual([row.split("\t")[1] for row in rows], expected)

    def test_virtual_dock_split(self):
        with tempfile.TemporaryDirectory() as directory:
            tests = Path(directory) / "src/mudlet-lua/tests"
            tests.mkdir(parents=True)
            (tests / "Window_spec.lua").write_text("""
                it("virtual_dock_split", function()
                    assert.is_true(setMainWindowSize(800, 600))
                    local function size(name, w, h)
                        assert.are.same({w, h}, {getUserWindowSize(name)})
                    end
                    openUserWindow("a", false, true, "left")
                    openUserWindow("b", false, true, "left")
                    size("a", 264, 254)
                    size("b", 264, 254)
                    local seen = {}
                    registerAnonymousEventHandler("sysUserWindowResizeEvent", function(_, w, h, name)
                        if name == "a" then table.insert(seen, {w, h}) end
                    end)
                    hideWindow("b")
                    size("a", 264, 570)
                    showWindow("b")
                    size("a", 264, 254)
                    size("b", 264, 254)
                    closeUserWindow("b")
                    size("a", 264, 570)
                    assert.are.same({{264, 570}, {264, 254}, {264, 570}}, seen)
                    openUserWindow("b", false, true, "top")
                    openUserWindow("a", false, true, "top")
                    size("a", 400, 118)
                    size("b", 400, 118)
                    closeUserWindow("a")
                    size("b", 800, 150)
                    closeUserWindow("b")
                end)
                it("virtual_dock_default", function()
                    assert.is_true(setMainWindowSize(800, 600))
                    openUserWindow("one")
                    assert.are.same({264, 570}, {getUserWindowSize("one")})
                    openUserWindow("two")
                    assert.are.same({264, 254}, {getUserWindowSize("one")})
                    assert.are.same({264, 254}, {getUserWindowSize("two")})
                    assert.is_true(setMainWindowSize(801, 602))
                    assert.are.same({264, 255}, {getUserWindowSize("one")})
                    moveWindow("two", 25, 50)
                    assert.are.same({264, 572}, {getUserWindowSize("one")})
                    openUserWindow("two", false, true, "right")
                    deleteMiniConsole("two")
                    assert.are.same({264, 572}, {getUserWindowSize("one")})
                    closeUserWindow("one")
                end)
            """)
            command = [sys.executable, ROOT / "tools/api-behaviour.py", directory, BINARY]
            rows = subprocess.check_output(command, text=True, timeout=30).splitlines()
            self.assertEqual([row.split("\t")[1] for row in rows], ["pass", "pass"], rows)

    def test_virtual_dock_restore(self):
        with tempfile.TemporaryDirectory() as directory:
            tests = Path(directory) / "src/mudlet-lua/tests"
            tests.mkdir(parents=True)
            (tests / "Window_spec.lua").write_text("""
                it("virtual_dock_restore", function()
                    assert.is_true(setMainWindowSize(800, 600))
                    local function dock(left, bottom)
                        openUserWindow(left, false, true, "left")
                        openUserWindow(bottom, false, true, "bottom")
                    end
                    dock("a", "b")
                    assert.is_true(saveWindowLayout())
                    dock("b", "a")
                    local seen, grid, resized = {}, false
                    registerAnonymousEventHandler("sysConsoleSizeChanged", function(_, name)
                        if name == "a" or name == "b" then grid = true end
                    end)
                    registerAnonymousEventHandler("sysUserWindowResizeEvent", function(_, w, h, name)
                        seen[name] = {w, h}
                        if not resized then
                            resized = name == "a" and "b" or "a"
                            seen.aSize = {getUserWindowSize("a")}
                            seen.bSize = {getUserWindowSize("b")}
                            resizeWindow(resized, 345, 234)
                        end
                    end)
                    assert.is_true(loadWindowLayout())
                    assert.is_true(grid)
                    assert.are.same({264, 390}, seen.aSize)
                    assert.are.same({800, 150}, seen.bSize)
                    assert.are.same({345, 234}, seen[resized])
                end)
            """)
            command = [sys.executable, ROOT / "tools/api-behaviour.py", directory, BINARY]
            rows = subprocess.check_output(command, text=True, timeout=30).splitlines()
            self.assertEqual([row.split("\t")[1] for row in rows], ["pass"], rows)

    def test_process_permission_only_for_reviewed_fixtures(self):
        with tempfile.TemporaryDirectory() as directory:
            tests = Path(directory) / "src/mudlet-lua/tests"
            tests.mkdir(parents=True)
            for name in ("Media_spec.lua", "Other_spec.lua"):
                (tests / name).write_text("""
                    it("process permission", function()
                        assert.is_true((pcall(os.execute, "true")))
                    end)
                """)
            command = [sys.executable, ROOT / "tools/api-behaviour.py", directory, BINARY]
            for flags, expected in [([], ["fail", "fail"]), (["--allow-spawn-fixtures"], ["pass", "fail"])]:
                rows = subprocess.check_output(command + flags, text=True).splitlines()
                self.assertEqual([row.split("\t")[1] for row in rows], expected)

    def test_mode_and_exact_error_messages(self):
        with tempfile.TemporaryDirectory() as directory:
            tests = Path(directory) / "src/mudlet-lua/tests"
            tests.mkdir(parents=True)
            (tests / "Errors_spec.lua").write_text("""
                it("requires test mode", function()
                    if not os.getenv("MUDLET_TEST_MODE") then pending("disabled") end
                    assert.is_true(pumpEvents(0))
                end)
                it("matches after a source location", function()
                    assert.has_error(function() error("exact") end, "exact")
                end)
                it("rejects a suffix", function()
                    assert.has_error(function() error("almost exact") end, "exact")
                end)
                it("rejects a different message", function()
                    assert.has_error(function() error("exactly") end, "exact")
                end)
                it("compares literal parentheses", function()
                    assert.error_matches(function() error("bad (value)", 0) end, "(value)", 1, true)
                end)
                it("does not use a pattern in literal mode", function()
                    assert.error_matches(function() error("bad value", 0) end, "(value)", 1, true)
                end)
                it("respects the starting position", function()
                    assert.error_matches(function() error("bad value", 0) end, "bad", 2, true)
                end)
                it("keeps patterns enabled by default", function()
                    assert.error_matches(function() error("bad value", 0) end, "^bad %a+$")
                end)
                it("rejects success", function()
                    assert.has_error(function() return "exact" end, "exact")
                end)
            """, encoding="utf8")
            for flags, expected in (([], "skip"), (["--test-mode"], "pass")):
                result = subprocess.run(
                    [sys.executable, ROOT / "tools/api-behaviour.py", directory, BINARY, *flags],
                    check=True, capture_output=True, text=True, timeout=30,
                )
                self.assertEqual([row.split("\t")[1] for row in result.stdout.splitlines()],
                                 [expected, "pass", "fail", "fail", "pass", "fail", "fail", "pass", "fail"])

    def test_spy_counts_only_application_calls(self):
        with tempfile.TemporaryDirectory() as directory:
            tests = Path(directory) / "src/mudlet-lua/tests"
            tests.mkdir(parents=True)
            (tests / "Spy_spec.lua").write_text("""
                local original = pcall
                describe("pcall spy", function()
                    local calls
                    local function callback() return 42 end
                    before_each(function() calls = spy.on(_G, "pcall") end)
                    after_each(function() calls:revert() end)
                    it("ignores runner calls", function()
                        assert.has_error(function() error("expected") end, "expected")
                        assert.spy(calls).was.called(0)
                    end)
                    it("records one real call", function()
                        local ok, result = pcall(callback, "test")
                        assert.is_true(ok)
                        assert.equals(42, result)
                        assert.spy(calls).was.called(1)
                        assert.spy(calls).was.called_with(callback, "test")
                    end)
                    it("rejects missing calls", function()
                        assert.spy(calls).was.called(1)
                    end)
                    it("rejects extra calls", function()
                        pcall(callback)
                        pcall(callback)
                        assert.spy(calls).was.called(1)
                    end)
                    it("rejects different arguments", function()
                        pcall(callback, "actual")
                        assert.spy(calls).was.called_with(callback, "different")
                    end)
                end)
                it("restores pcall after failure", function() assert.equals(original, pcall) end)
            """, encoding="utf8")
            result = subprocess.run(
                [sys.executable, ROOT / "tools/api-behaviour.py", directory, BINARY],
                check=True, capture_output=True, text=True, timeout=30,
            )
            rows = [line.split("\t") for line in result.stdout.splitlines()]
            self.assertEqual([row[1] for row in rows], ["pass", "pass", "fail", "fail", "fail", "pass"])
            for row, reason in zip(rows[2:5], ["calls: 0", "calls: 2", "missing call"]):
                self.assertIn(reason, row[3])

    def test_registration_errors_and_skip_identity(self):
        with tempfile.TemporaryDirectory() as directory:
            tests = Path(directory) / "src/mudlet-lua/tests"
            tests.mkdir(parents=True)
            (tests / "Accounting_spec.lua").write_text("""
                describe("partial", function()
                    it("registered before error", function() end)
                    error(nil, 0)
                end)
                it("ordinary error table", function() error({pending = "data"}) end)
                it("error with a metatable", function()
                    error(setmetatable({}, {__index = function() return "data" end}))
                end)
                it("skips", function() pending("missing fixture") end)
                it("cleanup overrides skip", function()
                    finally(function() error("cleanup failed") end)
                    pending("missing fixture")
                end)
                it("continues", function() end)
                error(false, 0)
            """, encoding="utf8")
            result = subprocess.run(
                [sys.executable, ROOT / "tools/api-behaviour.py", directory, BINARY],
                check=True, capture_output=True, text=True, timeout=30,
            )
            rows = [line.split("\t") for line in result.stdout.splitlines()]
            self.assertEqual([row[1] for row in rows],
                             ["fail", "fail", "pass", "fail", "fail", "skip", "fail", "pass"])
            for row in rows[:2]:
                self.assertTrue(row[2].endswith("(registration)"))
                self.assertEqual(row[3], "error without message")
            self.assertEqual(rows[5][3], "missing fixture")
            self.assertIn("cleanup failed", rows[6][3])

    def test_outcomes_and_cleanup(self):
        with tempfile.TemporaryDirectory() as directory:
            tests = Path(directory) / "src/mudlet-lua/tests"
            tests.mkdir(parents=True)
            (tests / "Proof_spec.lua").write_text("""
                describe("proof", function()
                    local value = 0
                    before_each(function() value = value + 1 end)
                    after_each(function() value = value - 1 end)
                    it("fails", function()
                        finally(function() value = 1 end)
                        value = 99
                        assert.are.same({a=1}, {a=2})
                    end)
                    it("passes", function()
                        assert.equals(1, value)
                        local target = {}
                        local recorder = stub(target, "run").returns(42)
                        assert.equals(42, target.run("ok"))
                        assert.spy(recorder).was.called_with(match.has_match("^ok$"))
                        recorder:revert()
                        assert.is_nil(target.run)
                    end)
                    it("skips", function() pending("missing fixture") end)
                end)
            """, encoding="utf8")
            result = subprocess.run(
                [sys.executable, ROOT / "tools/api-behaviour.py", directory, BINARY],
                check=True, capture_output=True, text=True, timeout=30,
            )
            rows = [line.split("\t") for line in result.stdout.splitlines()]
            self.assertEqual([row[1] for row in rows], ["fail", "pass", "skip"])
            self.assertEqual(rows[2][3], "missing fixture")


if __name__ == "__main__":
    unittest.main()
