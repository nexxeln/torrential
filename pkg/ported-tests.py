#!/usr/bin/env python3
"""Checks that every test of 0.8.1 has one in Blood, or a reason it has none.

    pkg/ported-tests.py            says what is missing, and fails when something is
    pkg/ported-tests.py --list     prints each test of 0.8.1 with its counterpart

A test goes with the one of the same words. `ported-tests.txt` has the others, one a line:

    <file>::<name> = <file>::<name in Blood>
    <file>::<name> - <why it has none>

A reason that begins with NOT PORTED is work left, which the summary counts apart.
The last line counts the tests that an ordinary `blood test` passes over: README.md says how to run them.
It compares names only. Whether two tests hold the program to the same thing is for a person to read.
"""
import collections, pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAP = ROOT / "pkg/ported-tests.txt"
# Where the tests of each crate went, the likeliest place first.
HOMES = {
    "core": ["core"], "daemon": ["daemon", "host", "torrents", "checks"], "engine": ["torrents"], "search": ["search", "fetch"],
    "torrential": ["cli", "core", "daemon"], "tui": ["tui"], "web": ["web"],
}
SMALL = set("a an the and or of to in is it its s that by as on for with".split())


def words(name):
    name = re.sub(r"['’]", "", name.lower())
    return " ".join(w for w in re.findall(r"[a-z0-9]+", name) if w not in SMALL)


def found(pattern, folder, glob, name=1):
    for path in sorted((ROOT / folder).glob(glob)):
        if "node_modules" in path.parts or not path.is_file():
            continue
        for match in re.finditer(pattern, path.read_text(), re.M):
            yield str(path.relative_to(ROOT)), match[name]


def originals():
    rust = r"#\[(?:tokio::)?test\b[^\]]*\]\s*(?:(?:#\[[^\]]*\]|//[^\n]*)\s*)*(?:pub )?(?:async )?fn (\w+)"
    yield from found(rust, "crates", "**/*.rs")
    yield from found(r"""\b(?:test|it)(?:\.each\([\s\S]*?\))?\(\s*(["'`])((?:(?!\1).|\\.)*)\1""", "web/src", "**/*.test.ts*", 2)


def mapped():
    out = {}
    for number, line in enumerate(MAP.read_text().splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        # Names from the web app have spaces, so the first of the two marks after the test's file splits the line.
        match = re.match(r"(\S+?::.+?) (=|-) (.+)$", line)
        if not match or match[1] in out:
            sys.exit(f"{MAP.name}:{number}: not a line of the map, or there twice: {line}")
        out[match[1]] = (match[2], match[3])
    return out


def main():
    blood = [(p, n.replace('\\"', '"')) for p, n in found(r'^\s*test "((?:[^"\\]|\\.)*)"', "pkg", "**/*.blood")]
    # What `pkg/checks` runs on Windows and macOS, where `blood test` does not.
    blood += found(r'told\("(\w+)"', "pkg/checks", "*.blood")
    there = {f"{p}::{n}" for p, n in blood}
    same = collections.defaultdict(list)
    for path, name in blood:
        same[words(name)].append(f"{path}::{name}")
    given, wrong, count, listed = mapped(), [], collections.Counter(), []
    tests = [f"{p}::{n}" for p, n in originals()]
    for test in tests:
        path, name = test.split("::", 1)
        crate = path.split("/")[1] if path.startswith("crates/") else "web"
        if test in given:
            how, what = given.pop(test)
            if how == "=" and what not in there:
                wrong.append(f"{test}: there is no test {what}")
            count["not ported" if what.startswith("NOT PORTED") else "ported" if how == "=" else "not needed"] += 1
            listed.append(f"{test} {how} {what}")
            continue
        homes = [f"pkg/{home}/" for home in HOMES[crate]]
        hits = sorted((t for t in same[words(name)] if t.startswith(tuple(homes))), key=lambda t: homes.index(next(h for h in homes if t.startswith(h))))
        if hits:
            count["ported"] += 1
            listed.append(f"{test} = {hits[0]}")
        else:
            wrong.append(f"{test}: no counterpart")
    wrong += [f"{MAP.name}: 0.8.1 has no test {test}" for test in given]
    if "--list" in sys.argv:
        print("\n".join(listed))
    print("\n".join(wrong), end="\n" if wrong else "")
    print(f"{len(tests)} tests in 0.8.1: {count['ported']} ported, {count['not needed']} not needed, {count['not ported']} not ported, {len(wrong)} wrong; {len(blood)} tests in Blood")
    program = len(list(found(r"^        if !(?P<name>asked_for)\(\) ", "pkg/cli/tests", "*.blood")))
    home = len(list(found(r'^@skip\("(?P<name>needs a home network of its own)', "pkg", "**/*_tests.blood")))
    print(f"An ordinary run passes over {program} that need TORRENTIAL_PROGRAM and {home} that need a home network")
    sys.exit(1 if wrong else 0)


main()
