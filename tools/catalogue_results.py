"""Compare one complete set of offline VM runs with the pinned startup checks."""
import argparse
import hashlib
import json
from pathlib import Path

from catalogue import EXAMPLES, REPAIR_EXAMPLES, MANIFEST, inventory_digest

MODES = ("inspect", "package", "module")
STARTUP_STATES = {"pass", "failed", "timeout", "incomplete"}
STATES = {"inspect": {"pass", "partial", "failed", "timeout"},
          "package": STARTUP_STATES, "module": STARTUP_STATES}


def collect(items, binary_digest, logs, *, examples=None, repairs=False):
    if repairs:
        if examples is not None:
            raise ValueError("mixed probe types")
        examples = REPAIR_EXAMPLES
    kind = "repairs" if repairs else "startup" if examples is None else "examples"
    selected = {i for i, item in enumerate(items) if examples is None or item["file"] in examples}
    if examples is not None and (not examples or len(selected) != len(examples)):
        raise ValueError("example missing from inventory")
    expected = f"CATALOGUE {inventory_digest(items)} {binary_digest} {kind}"
    results = {}
    for log in logs:
        lines = log.splitlines()
        if [line for line in lines if line.startswith("CATALOGUE ")] != [expected]:
            raise ValueError("wrong binary, inventory or probe type")
        if [line for line in lines if line.startswith("GUEST_EXIT=")] != ["GUEST_EXIT=0"]:
            raise ValueError("guest did not complete successfully")
        if [line for line in lines if line.startswith("Regressions ")] != ["Regressions 0"]:
            raise ValueError("missing or unsuccessful regression summary")
        count = 0
        for line in lines:
            if not line.startswith("RESULT "):
                continue
            _, number, record = line.split(" ", 2)
            index = int(number)
            if index in results or index not in selected:
                raise ValueError(f"duplicate or unexpected result {index}")
            row = json.loads(record)
            if not isinstance(row, dict):
                raise ValueError(f"invalid record {index}")
            if examples is not None and ("inspect" in row or any(row.get(m) != "pass" for m in MODES[1:])):
                raise ValueError(f"failed or malformed example {index}")
            for mode in (MODES if examples is None else MODES[1:]):
                if row.get(mode) not in STATES[mode]:
                    raise ValueError(f"invalid {mode} result {index}")
            results[index] = row
            count += 1
        if not count:
            raise ValueError("empty guest output")
    if len(results) != len(selected):
        raise ValueError(f"incomplete run ({len(results)} of {len(selected)})")
    return [results[index] for index in sorted(selected)]


def compare(items, results):
    improvements = []
    for item, row in zip(items, results, strict=True):
        passing = [mode for mode in MODES if row[mode] == "pass"]
        previous = set(item["required"])
        if not previous.issubset(passing):
            raise ValueError(f"regression in {item['file']}")
        for mode in passing:
            if mode not in previous:
                improvements.append((item["file"], mode))
    return improvements


def coverage(items, rows, examples, repairs):
    """Each source download contributes at most once to a coverage total."""
    standalone = {item["file"] for item, row in zip(items, rows, strict=True)
                  if all(row[mode] == "pass" for mode in MODES)}
    originals = standalone.union(examples)
    return len(standalone), len(originals), len(originals.union(repairs))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("logs", type=Path, nargs="+")
    parser.add_argument("--examples-log", type=Path, action="append",
                        help="validate a complete example run with the same binary (repeat for shards)")
    parser.add_argument("--repairs-log", type=Path, action="append",
                        help="validate corrected copies separately (repeat for shards)")
    parser.add_argument("--promote", action="store_true", help="require all newly passing startup checks")
    args = parser.parse_args()
    data = json.loads(MANIFEST.read_text())
    items = data["items"]
    digest = hashlib.sha256(args.binary.read_bytes()).hexdigest()
    rows = collect(items, digest, (log.read_text() for log in args.logs))
    improvements = compare(items, rows)
    if args.examples_log:
        logs = (log.read_text() for log in args.examples_log)
        collect(items, digest, logs, examples=EXAMPLES)
    if args.repairs_log:
        collect(items, digest, (log.read_text() for log in args.repairs_log), repairs=True)
    standalone, originals, combined = coverage(
        items, rows, EXAMPLES if args.examples_log else (), REPAIR_EXAMPLES if args.repairs_log else ())
    if args.examples_log:
        print("Examples passed in both modes", len(EXAMPLES))
        print("Examples outside standalone passes", originals - standalone)
        print("Original downloads with a passing configuration", originals, "/", len(items))
    if args.repairs_log:
        print("Corrected copies passed in both modes", len(REPAIR_EXAMPLES))
        if args.examples_log:
            print("Including corrected copies", combined, "/", len(items))
    for name, mode in improvements:
        print("New pass", mode, name)
    for mode in MODES:
        print(mode, sum(row[mode] == "pass" for row in rows), "/", len(items))
    print("All three", standalone)
    if args.promote and improvements:
        for item, row in zip(items, rows, strict=True):
            item["required"] = [mode for mode in MODES if row[mode] == "pass"]
        MANIFEST.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n")


if __name__ == "__main__":
    main()
