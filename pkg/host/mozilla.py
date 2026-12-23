#!/usr/bin/env python3
"""Writes mozilla.pem and mozilla-notice.txt anew: the root certificates Mozilla trusts for web servers, from the list curl
publishes, and what the archive for Windows says of them.

    python3 pkg/host/mozilla.py

It checks the list against the sum beside it, and each certificate against its fingerprint. Mozilla trusts some roots only for
certificates issued up to a date, which Blood's check cannot tell apart, so those are left out, and so are those with a P-521
key, which Blood does not read. Run it before a release, and read what changed.
"""
import base64, hashlib, json, os, re, urllib.request

LIST = "https://curl.se/ca/cacert.pem"
PLACE = "security/nss/lib/ckfw/builtins/certdata.txt"
CHANGES = "https://api.github.com/repos/mozilla-firefox/firefox/commits?sha=release&per_page=1&path=" + PLACE
# 1.3.132.0.35, the name of the curve.
P521 = bytes.fromhex("06052b81040023")


def get(url):
    with urllib.request.urlopen(url, timeout=60) as answer:
        return answer.read()


def octal(text, key):
    found = re.search(key + r" MULTILINE_OCTAL\n(.*?)\nEND", text, re.S)
    return bytes(int(n, 8) for n in re.findall(r"\\(\d{3})", found.group(1))) if found else None


listed = get(LIST)
total = hashlib.sha256(listed).hexdigest()
if get(LIST + ".sha256").split()[0].decode() != total:
    raise SystemExit("the list is not the one its sum is for")
text = listed.decode()
address = "https://raw.githubusercontent.com/mozilla-firefox/firefox/%s/%s" % (json.loads(get(CHANGES))[0]["sha"], PLACE)
facts = get(address)
source = re.search(r"SHA256: ([0-9a-f]{64})", text).group(1)
if hashlib.sha256(facts).hexdigest() != source:
    raise SystemExit("Mozilla's data is newer or older than the list, which is made from " + source)
limited = {}
for thing in re.split(r"\n(?=CKA_CLASS )", facts.decode()):
    until = octal(thing, "CKA_NSS_SERVER_DISTRUST_AFTER")
    if thing.startswith("CKA_CLASS CK_OBJECT_CLASS CKO_CERTIFICATE") and until:
        limited[octal(thing, "CKA_VALUE")] = until.decode()
kept, left = [], []
for name, sum, block in re.findall(r"\n([^\n]+)\n=+\n# Fingerprint \(SHA-256\): (\S+)\n(-----BEGIN CERTIFICATE-----\n.*?-----END CERTIFICATE-----\n)", text, re.S):
    der = base64.b64decode("".join(block.split("\n")[1:-2]))
    if hashlib.sha256(der).hexdigest() != sum.replace(":", "").lower():
        raise SystemExit(name + " is not the certificate its fingerprint is for")
    if der in limited:
        left.append("#   %s, trusted for certificates issued up to %s\n" % (name, limited[der]))
    elif P521 in der:
        left.append("#   %s, which has a P-521 key\n" % name)
    else:
        kept.append("\n# %s\n%s" % (name, block))
if len(kept) + len(left) != text.count("BEGIN CERTIFICATE"):
    raise SystemExit("not every certificate of the list was read")
made = re.search(r"as of: (.*)", text).group(1).strip()
head = [
    "# The %d root certificates Mozilla trusts for web servers. Written by mozilla.py, which says how to renew it.\n" % len(kept),
    "# From %s, sha256 %s,\n" % (LIST, total),
    "# with Mozilla's data as of %s.\n" % made,
    "# This file is subject to the terms of the Mozilla Public License 2.0, https://mozilla.org/MPL/2.0/\n",
    "# Left out, as mozilla.py says:\n",
]
notice = """
------------------------------------------------------------------------------

Mozilla's root certificates

torrential for Windows contains %d root certificates of Mozilla's CA Certificate Program, unchanged except for their form.
They are under the Mozilla Public License 2.0: https://mozilla.org/MPL/2.0/. Their source is certdata.txt of Mozilla's NSS:

    %s
    sha256 %s

They were taken from the copy that curl publishes at %s, with Mozilla's data as of %s.
""" % (len(kept), address, source, LIST, made)


def write(name, words):
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), name), "w", encoding="utf-8", newline="\n") as out:
        out.write(words)


write("mozilla.pem", "".join(head + left + kept))
write("mozilla-notice.txt", notice)
print("%d roots, %d left out" % (len(kept), len(left)))
