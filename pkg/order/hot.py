#!/usr/bin/env python3
"""Writes `fast` again: python3 pkg/order/hot.py PROGRAM REPORT...

PROGRAM is a Linux release build made with BLOOD_KEEP_SYMS=1. Each REPORT is what `perf report --stdio --no-children -g none
-F overhead,symbol` says of one kind of work it did, and all kinds count the same. It takes the functions with the most time,
without those of the made-up test engine and small helpers of the library with many copies."""
import collections, importlib.machinery, importlib.util, pathlib, re, subprocess, sys

HERE = pathlib.Path(__file__).parent
COUNT = 450
loader = importlib.machinery.SourceFileLoader("cc", str(HERE / "cc"))
cc = importlib.util.module_from_spec(importlib.util.spec_from_loader("cc", loader))
sys.dont_write_bytecode = True
loader.exec_module(cc)

symbols = subprocess.run(["nm", "--defined-only", "--format=just-symbols", sys.argv[1]], capture_output=True, text=True, check=True).stdout.split()
copies = collections.Counter(cc.plain(name) for name in set(symbols))
time = collections.Counter()
for report in sys.argv[2:]:
    for share, name in re.findall(r"^\s*([\d.]+)%\s+\[\.\]\s+(blood\$\S+)", pathlib.Path(report).read_text(), re.M):
        if "_daemon.fake." not in name and copies[cc.plain(name)] <= cc.MANY: time[cc.plain(name)] += float(share)
fast = [k for k, _ in time.most_common(COUNT)]
(HERE / "fast").write_text("\n".join(fast) + "\n")
print(f"{len(fast)} names, {sum(copies[k] for k in fast)} functions, {100 * sum(time[k] for k in fast) / sum(time.values()):.1f}% of the time")
