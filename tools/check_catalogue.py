"""Run the pinned compatibility suite in isolated offline guests."""
import argparse
import hashlib
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
import tempfile

TOOLS = Path(__file__).resolve().parent
SHARDS = 3


def suite_digest():
    # A new assertion can change a probe without changing its package name.
    # Client and inventory digests alone cannot detect stale results then.
    digest = hashlib.sha256()
    for name in ("catalogue-vm.sh", "catalogue.py", "catalogue_repairs.py", "catalogue.json"):
        digest.update(hashlib.sha256((TOOLS / name).read_bytes()).digest())
    return digest.hexdigest()


def check(binary, archives, kernel, logs, resume, jobs=1):
    if not 1 <= jobs <= SHARDS:
        raise ValueError(f"Choose between 1 and {SHARDS} simultaneous guests")
    suite = suite_digest()
    marker = logs / "suite.sha256"
    if resume:
        if not logs.is_dir():
            raise ValueError("expected an existing private log directory")
        if not marker.is_file() or marker.read_text().strip() != suite:
            raise ValueError("Missing or changed catalogue tests. Start a new log directory.")
    else:
        logs.mkdir(mode=0o700)
        marker.write_text(suite + "\n")
    # Never inherit an individual probe selection into another stage.
    env = os.environ.copy()
    env.pop("CATALOGUE_EXAMPLES", None)
    env.pop("CATALOGUE_REPAIRS", None)
    command = ["bash", TOOLS / "catalogue-vm.sh", binary, archives, kernel]
    startup = [logs / f"result-{i}" for i in range(SHARDS)]
    stages = [(log, [str(i), str(SHARDS)], {}) for i, log in enumerate(startup)]
    stages.extend([
        (logs / "examples", [], {"CATALOGUE_EXAMPLES": "1"}),
        (logs / "repairs", [], {"CATALOGUE_REPAIRS": "1"}),
    ])

    def run_stage(stage):
        log, shard, flags = stage
        if resume and log.is_file():
            print("Reusing", log, flush=True)
            return
        print("Running", log.name, flush=True)
        with tempfile.NamedTemporaryFile(dir=logs, prefix=log.name + ".", delete=False) as stream:
            try:
                subprocess.run(command + shard, env=env | flags, stdout=stream,
                               stderr=subprocess.STDOUT, check=True)
            except (subprocess.CalledProcessError, KeyboardInterrupt, OSError):
                print("Unfinished stage, see", stream.name, file=sys.stderr)
                raise
        # Publish completed logs without overwriting an existing report.
        os.link(stream.name, log)
        Path(stream.name).unlink()
        print("Passed", log.name, flush=True)

    if jobs == 1:
        for stage in stages:
            run_stage(stage)
    else:
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            list(pool.map(run_stage, stages))
    if suite_digest() != suite:
        raise ValueError("Catalogue tests changed during the run. Start a new log directory.")
    subprocess.run([sys.executable, TOOLS / "catalogue_results.py", "--binary", binary,
                    "--examples-log", logs / "examples", "--repairs-log", logs / "repairs",
                    *startup], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "archives", "kernel", "logs"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--resume", action="store_true",
                        help="reuse finished logs in a trusted directory and verify the full set")
    parser.add_argument("--jobs", type=int, choices=range(1, SHARDS + 1), default=1,
                        help="maximum concurrent offline VMs (default 1)")
    args = parser.parse_args()
    try:
        check(args.binary, args.archives, args.kernel, args.logs, args.resume, args.jobs)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.exit(1, str(exc) + "\n")


if __name__ == "__main__":
    main()
