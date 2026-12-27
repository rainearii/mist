"""Run trusted upstream Lua specs offline under Mist on Linux."""
import argparse
import ctypes
import errno
from pathlib import Path
import resource
import subprocess
import tempfile

from spec_fixtures import fixtures


def offline():
    resource.setrlimit(resource.RLIMIT_AS, (2 << 30, 2 << 30))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    lib = ctypes.CDLL("libseccomp.so.2")
    lib.seccomp_init.restype = ctypes.c_void_p
    ctx = ctypes.c_void_p(lib.seccomp_init(0x7fff0000))  # SCMP_ACT_ALLOW
    for name in [b"connect", b"bind", b"sendto", b"sendmsg", b"sendmmsg"]:
        nr = lib.seccomp_syscall_resolve_name(name)
        if nr >= 0 and lib.seccomp_rule_add(ctx, 0x50000 | errno.EPERM, nr, 0):
            raise RuntimeError("cannot block networking")
    if lib.seccomp_load(ctx):
        raise RuntimeError("cannot load offline filter")


PROCESS_FIXTURES = {"Mapper_spec.lua", "Media_spec.lua", "Miscallaneous_spec.lua",
                    "Networking_spec.lua", "Package_spec.lua"}


def run(binary, spec, test_mode=False, allow_spawn_fixtures=False, null_audio=False, loopback_fixtures=False, headless=False):
    with (tempfile.TemporaryDirectory() as directory,
          fixtures(spec.parents[3], spec.name, Path(directory), loopback_fixtures) as local):
        home = Path(directory)
        profile = home / "profiles" / "Mudlet self-test"
        profile.mkdir(parents=True)
        command = [binary, "127.0.0.1", "1", "--home", profile, "--profile",
                   "Mudlet self-test", "--script", Path(__file__).resolve().with_name("spec.lua")]
        if spec.name in ("UI_spec.lua", "Miscallaneous_spec.lua"):
            # Only the nested capture fixture. Its sibling scripts would
            # start a second test runner in the same Lua state.
            import xml.etree.ElementTree as ET
            source = spec.parents[3] / "src/packages/run-tests/run-tests.xml"
            package = ET.parse(source).getroot()
            triggers = package.find("TriggerPackage")
            if triggers is None:
                raise ValueError("missing run-tests trigger fixture")
            module = ET.Element("MudletPackage", version=package.get("version", "1.001"))
            module.append(triggers)
            if spec.name == "Miscallaneous_spec.lua":
                # The lookup needs only the name of the inactive test driver.
                # Preserve its name without loading or starting the driver.
                script_name = package.findtext("ScriptPackage/Script/name")
                if script_name != "test scripts":
                    raise ValueError("missing run-tests script metadata")
                scripts = ET.SubElement(module, "ScriptPackage")
                item = ET.SubElement(scripts, "Script", isActive="yes", isFolder="no")
                ET.SubElement(item, "name").text = script_name
                ET.SubElement(item, "script")
            path = home / "nested-capture.xml"
            ET.ElementTree(module).write(path, encoding="utf-8")
            command.extend(["--module", path])
        if allow_spawn_fixtures and spec.name in PROCESS_FIXTURES:
            command.append("--allow-spawn")
        env = dict(HOME=directory, TMPDIR=directory, SPEC=str(spec), PATH="/usr/bin:/bin")
        env.update(local)
        env["MIST_SPEC_WINDOW"] = "headless" if headless else "virtual"
        if spec.name == "BeforeMapWidget_spec.lua":
            # This suite requires startup without a built-in room view.
            env["MIST_DEFER_MAPPER"] = "1"
        if test_mode:
            env["MUDLET_TEST_MODE"] = "1"
            if null_audio:
                env["MIST_TEST_NULL_AUDIO"] = "1"
        try:
            proc = subprocess.run(command, cwd=home, env=env, preexec_fn=offline,
                                  capture_output=True, timeout=600)
            if proc.returncode:
                error = f"exit {proc.returncode} " + proc.stderr.decode(errors="replace")[-400:]
            else:
                error = None
        except subprocess.TimeoutExpired:
            error = "timeout"
        cases = home / "cases.tsv"
        if cases.exists():
            for line in cases.read_text(errors="replace").split("\n"):
                if line:
                    yield line.split("\t", 2)
        if error or not cases.exists():
            yield ["fail", "runner", " ".join(str(error or "no results").split())]
        elif not cases.stat().st_size:
            reason = "MUDLET_FUZZ disabled" if "MUDLET_FUZZ" in spec.read_text() else "no cases registered"
            yield ["skip", "file", reason]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mudlet", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("pattern", nargs="?", default="*_spec.lua")
    window = parser.add_mutually_exclusive_group()
    window.add_argument("--virtual-window", dest="headless", action="store_false",
                        help="use the in-memory spec window (default)")
    window.add_argument("--headless", action="store_true",
                        help="run separately without the in-memory spec window")
    parser.set_defaults(headless=False)
    parser.add_argument("--test-mode", action="store_true",
                        help="enable Mudlet event helpers and the additional suites guarded by them")
    parser.add_argument("--allow-spawn-fixtures", action="store_true",
                        help="permit process calls for five reviewed upstream fixtures in a trusted checkout")
    parser.add_argument("--loopback-fixtures", action="store_true",
                        help="start trusted upstream HTTP, Telnet and MMCP peers, preserving the offline child filter")
    parser.add_argument("--null-audio", action="store_true",
                        help="consume local PCM in test mode without a sound device")
    args = parser.parse_args()
    if args.null_audio and not args.test_mode:
        parser.error("--null-audio requires --test-mode")
    tests = args.mudlet.resolve() / "src/mudlet-lua/tests"
    specs = sorted(tests.glob(args.pattern))
    if not specs:
        parser.error(f"no matching specs in {tests}")
    for spec in specs:
        for case in run(args.binary.resolve(), spec, args.test_mode, args.allow_spawn_fixtures, args.null_audio,
                        args.loopback_fixtures, args.headless):
            print(spec.name, *case, sep="\t", flush=True)


if __name__ == "__main__":
    main()
