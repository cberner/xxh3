#!/usr/bin/env python3
"""Checks that the single stepped instruction counts match callgrind's"""

import sys
from pathlib import Path

directory = Path(sys.argv[1])
checked = 0
for path in directory.glob("callgrind-*.tsv"):
    step = {}
    for line in (directory / path.name.replace("callgrind-", "step-")).read_text().splitlines():
        *key, count, _lines = line.split("\t")
        step[tuple(key)] = int(count)
    for line in path.read_text().splitlines():
        *key, count = line.split("\t")
        if step[tuple(key)] != int(count):
            print("MISMATCH", path.name, *key, step[tuple(key)], count)
        checked += 1
print(f"checked {checked} counts")
