#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""One table over the measurements of several boots.

    for boot in 1 2 3; do tools/boot.sh kvm 256 measure > build/$boot.log; done
    tools/join.py build/1.log build/2.log build/3.log

First what all times rest on: the steps of the counter, and how many ns it says for 50 ms of another clock.
For each row the middle of its medians over all boots, the range of its medians, 99 % values and so on, then the ranges of the lines that the
kernel makes from rows. The passes of a row count as runs of the same row. AGAIN is how often a row was measured
again because its time was not the same in two ways, FAILED how often something was wrong with it.
Exit status 1 if a boot did not end with failed=0, if a row is not in all boots, or if a row leaves the virtual
machine in one boot and not in another one. The table is printed all the same, and the reasons below it.
"""
import re
import statistics
import sys

# Lines made from rows, with the title of their table.
MADE = {
    "SAME": "The same in two ways",
    "PART": "One part of an entry",
    "SUM": "All parts",
    "TABLES": "Other page tables",
    "MANY": "Requests in the page",
    "CHECK": "Ways to check",
}
# Numbers that belong to the name of a row.
IN_NAMES = {"at_once", "bytes", "destination_ahead_by", "pages", "programs", "requests"}
COLUMNS = ("median", "p99", "p1", "mean", "largest", "empty")


def fields(text):
    return dict(re.findall(r"(\w+)=(\S+)", text))


def without_pass(name):
    return " ".join(re.sub(r"\bpass=\d+", "", name).split())


def span(texts):
    """Of numbers as they are in the logs. A number that is a count there stays one."""
    ends = min(texts, key=float), max(texts, key=float)
    low, high = (text if "." not in text or abs(float(text)) < 100 else f"{float(text):.0f}" for text in ends)
    return low if low == high else f"{low} to {high}"


def read(log, clock, rows, made, again, failed):
    """Adds what is in the log. Returns what is wrong with it."""
    with open(log, errors="replace") as file:
        lines = file.read().splitlines()
    wrong, names, end = [], set(), None
    for line in lines:
        kind, _, rest = line.partition(" ")
        if kind == "ROW":
            row = re.fullmatch(r"(.*? at_once=\d+) (tries=.*?) \| .*", rest)
            if row is None or row[1] in names:
                wrong.append(f"{log}: twice, or cannot be read: {line}")
                continue
            names.add(row[1])
            boots = rows.setdefault(without_pass(row[1]), {})
            boots.setdefault(log, []).append(fields(row[2]))
        elif kind == "AGAIN":
            name = without_pass(re.sub(r" without_empty=.*", "", rest))
            again[name] = again.get(name, 0) + 1
        elif kind == "FAILED":
            # Without the number of times that the work was done at once, so for all rows of that name.
            name = without_pass(rest.partition(": ")[0])
            failed[name] = failed.get(name, 0) + 1
            wrong.append(f"{log}: {line}")
        elif kind in MADE:
            name = []
            values = {}
            for word in rest.split():
                key, _, value = word.partition("=")
                if key not in IN_NAMES and re.fullmatch(r"-?\d+(\.\d+)?|never", value):
                    values[key] = value
                else:
                    name.append(word)
            entry = made.setdefault(kind, {}).setdefault(without_pass(" ".join(name)), {})
            for key, value in values.items():
                if key != "pass":
                    entry.setdefault(key, []).append(value)
        elif kind in ("MEASURE", "CLOCK"):
            for key in ("resolution", "ns_in_50_ms"):
                if key in fields(rest):
                    clock.setdefault(key, []).append(fields(rest)[key])
        elif kind == "MEASURE_END":
            end = fields(rest)
    if end is None:
        wrong.append(f"{log}: did not get to its end")
    elif end["failed"] != "0" or int(end["rows"]) != len(names):
        wrong.append(f"{log}: {len(names)} rows printed, rows={end['rows']} failed={end['failed']}")
    return wrong


def print_table(titles, lines):
    print(f"| {' | '.join(titles)} |\n|{'---|' * len(titles)}")
    for line in lines:
        print(f"| {' | '.join(line)} |")
    print()


def main(logs):
    if not logs:
        sys.exit(__doc__)
    clock, rows, made, again, failed, wrong = {}, {}, {}, {}, {}, []
    for log in logs:
        wrong += read(log, clock, rows, made, again, failed)
    print(f"{len(logs)} boots, times in ns\n")
    print_table(["Clock", "Boots", "Range"], [[key, str(len(found)), span(found)] for key, found in clock.items()])
    table = []
    for name, boots in rows.items():
        runs = [run for boot in boots.values() for run in boot]
        exits = {run["exit"] for run in runs}
        outside = [run["outside"] for run in runs if run["outside"] != "-"]
        table.append(
            [name, str(len(runs)), f"{statistics.median(float(run['median']) for run in runs):.2f}"]
            + [span([run[column] for run in runs]) for column in COLUMNS]
            + ["/".join(sorted(exits)), span(outside) if outside else "-"]
            + [str(again.get(name, 0)), str(failed.get(re.sub(r" at_once=\d+$", "", name), 0))]
        )
        wrong += [f"{log}: no row {name}" for log in logs if log not in boots]
        # Work of about 1 us is on both sides of the border to "unclear".
        if {"yes", "no"} <= exits:
            wrong.append(f"leaves the virtual machine only sometimes: {name}")
    print_table(["Row", "Runs", "middle", *COLUMNS, "Exit", "Outside", "AGAIN", "FAILED"], table)
    for kind, entries in made.items():
        keys = list(dict.fromkeys(key for entry in entries.values() for key in entry))
        table = []
        for name, entry in entries.items():
            cells = []
            for key in keys:
                numbers = [value for value in entry.get(key, []) if value != "never"]
                never = ["never"] if "never" in entry.get(key, []) else []
                cells.append(" or ".join(([span(numbers)] if numbers else []) + never) or "-")
            table.append([name, *cells])
        print_table([MADE[kind], *keys], table)
    print("\n".join(wrong) or "nothing failed, the same rows in every boot")
    return bool(wrong)


sys.exit(main(sys.argv[1:]))
