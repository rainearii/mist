"""Classify failures for status.py spec --classes from api-behaviour.py output.

Run python3 tools/spec-classes.py cases.tsv > classes.tsv.
Only reviewed file/case pairs may be exceptions. New failures count as real.
Review stale exceptions when the upstream spec or first failing assertion changes.
"""

import argparse
from pathlib import Path


def exceptions(path):
    rules = {}
    for n, line in enumerate(path.read_text().splitlines(), 1):
        file, case, kind, reason = line.split("\t")
        if (file, case) in rules or not reason.strip() or kind not in {
            "deliberate", "headless", "harness"
        }:
            raise ValueError(f"{path}:{n}: invalid or duplicate exception")
        _, _, diagnostic = reason.partition(" | requires: ")
        rules[file, case] = kind, diagnostic
    return rules


def classify(rules, file, case, error):
    # A missing event or API can fail before any security-sensitive operation.
    if any(marker in error for marker in (
        "global 'mxp' (a nil value)", "field 'Spec' (a nil value)",
        "global 'zip' (a nil value)", "global 'unzip' (a nil value)",
    )):
        return "real"
    if (file, case) not in rules:
        return "real"
    kind, diagnostic = rules[file, case]
    if diagnostic and diagnostic not in error:
        return "real"
    if "pumpEvents: only available in test mode" in error:
        return "harness"
    if "MCCP" in case and not error.startswith((
        "nested MCCP stream", "deflate decompression error"
    )):
        return "real"
    return kind


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cases", type=Path)
    args = parser.parse_args()
    rules = exceptions(Path(__file__).with_name("spec-exceptions.tsv"))
    with args.cases.open(errors="replace") as rows:
        for row in rows:
            file, status, case, *details = row.rstrip("\n").split("\t")
            if status == "fail":
                kind = classify(rules, file, case, "\t".join(details))
                print(file, case, kind, sep="\t")


if __name__ == "__main__":
    main()
