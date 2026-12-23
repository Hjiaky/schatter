#!/bin/sh
# Writes the notices of the libraries in the native client's packages:
#   packaging/notices.sh <THIRD-PARTY-NOTICES.txt to write>
#
# Which libraries: every package that is part of the program, found with
# `cargo tree --locked -e normal,build` for each of the targets the
# packages are made for (NOTICES_TARGETS, by default Linux and Windows);
# not the ones only its tests are built with. Where each lies: the
# `manifest_path` of `cargo metadata --locked`. What is written for them:
# the list (name, version, licence, where it is kept), then every licence,
# copyright, notice and patent file found in the directory of each
# (below it, and for a git dependency in the directories above it up to
# the checkout; for a copy kept in ../third_party, up to the copy's own
# directory there), the same text once with the packages that share it; the
# MIT and Apache-2.0 texts, which hundreds of packages share, once each
# with the copyright line of every package. A package that has no such
# file is named as that. Nothing is made up: what is not found is not
# written. The same input gives the same bytes. Never runs `cargo update`.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
out=${1:?usage: packaging/notices.sh <file to write>}
case $out in /*) ;; *) out=$PWD/$out ;; esac
cd "$here"
# Windows' own Python is called `python`; some systems have only that name.
python=python3
command -v python3 >/dev/null 2>&1 || python=python
NOTICES_TARGETS=${NOTICES_TARGETS:-"x86_64-unknown-linux-gnu x86_64-pc-windows-gnu"} \
    exec "$python" -I - "$out" <<'PYTHON'
import hashlib, json, os, re, subprocess, sys, textwrap
from collections import defaultdict

out_path = sys.argv[1]
targets = os.environ["NOTICES_TARGETS"].split()


def run(*args):
    done = subprocess.run(args, stdout=subprocess.PIPE, check=True)
    return done.stdout.decode("utf-8")


# ---- which packages are in the program ------------------------------------
meta = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1"))
# A package copied into ../third_party/<name>/ (Rune's `rune` and
# `rune-image`) is a path dependency to Cargo but not Schatter's own: its
# licence and notices are read as for a git dependency, from its directory
# up to the copy's.
third_party = os.path.join(os.path.dirname(os.getcwd()), "third_party") + os.sep


def path_kind(where):
    inside = os.path.normcase(where).startswith(os.path.normcase(third_party))
    return "copy" if inside else "path"


by_key = defaultdict(list)
for p in meta["packages"]:
    src = p["source"] or ""
    kind = (path_kind(p["manifest_path"]) if not src
            else "git" if src.startswith("git+") else "registry")
    by_key[(p["name"], p["version"], kind)].append(p)

shipped = set()
line_re = re.compile(r"^(\S+) v(\S+)(?: \(proc-macro\))?(?: \(([^)]*)\))?(?: \(\*\))?$")
for target in targets:
    tree = run("cargo", "tree", "--locked", "-e", "normal,build", "--prefix", "none",
               "--format", "{p}", "--target", target)
    for line in tree.splitlines():
        m = line_re.match(line.strip())
        if not m:
            raise SystemExit("cargo tree: cannot read: " + line)
        where = m.group(3) or ""
        # An absolute path is a path dependency (C:\... on Windows).
        kind = (path_kind(where + os.sep) if os.path.isabs(where)
                else "git" if where.startswith("http") else "registry")
        shipped.add((m.group(1), m.group(2), kind))

packages = []
for key in sorted(shipped):
    found = by_key.get(key, [])
    if len(found) != 1:
        raise SystemExit("cargo metadata: %d packages for %s" % (len(found), key))
    p = found[0]
    repo = p.get("repository") or ""
    if not repo and key[2] == "git":
        repo = re.sub(r"[?#].*", "", p["source"][4:])
    packages.append({
        "name": p["name"], "version": p["version"], "kind": key[2],
        "license": p.get("license") or "(none given)", "repository": repo or "-",
        "description": p.get("description") or "",
        "dir": os.path.dirname(p["manifest_path"]), "files": [],
    })
root = next(p for p in packages if p["name"] == "schatter-native")

# ---- which licence files each has ------------------------------------------
NAME = re.compile(r"licen[cs]e|copying|notice|patents|unlicense", re.I)
NOT_TEXT = (".rs", ".c", ".h", ".cc", ".cpp", ".py", ".toml", ".js", ".ts", ".png", ".ttf", ".otf",
            ".woff", ".woff2", ".wasm", ".s", ".sh", ".json", ".svg", ".html", ".css", ".lock",
            ".yml", ".yaml", ".pack", ".deflate")
SKIP_DIRS = {"target", ".git", "tests", "test", "examples", "benches", "fuzz", "testdata", "node_modules"}
EXTRA = {"THIRD_PARTY_NOTICES.md"}


def wanted(name):
    return name in EXTRA or (NAME.search(name) and not name.endswith(NOT_TEXT))


def read(path):
    raw = open(path, "rb").read()
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        text = raw.decode("latin-1")
    lines = [l.rstrip() for l in text.replace("\r\n", "\n").replace("\r", "\n").split("\n")]
    return "\n".join(lines).strip("\n")


for p in packages:
    if p["kind"] == "path":
        continue
    paths = []
    for dirpath, dirs, files in os.walk(p["dir"]):
        dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS)
        paths += [os.path.join(dirpath, f) for f in sorted(files) if wanted(f)]
    if p["kind"] == "git" and not os.path.exists(os.path.join(p["dir"], ".git")):
        # What the checkout keeps above the package: its licence and notices.
        above = os.path.dirname(p["dir"])
        while "/checkouts/" in above:
            paths += [os.path.join(above, f) for f in sorted(os.listdir(above))
                      if wanted(f) and os.path.isfile(os.path.join(above, f))]
            if os.path.exists(os.path.join(above, ".git")):
                break
            above = os.path.dirname(above)
    if p["kind"] == "copy":
        # What the copy keeps above the package, up to third_party/<name>.
        above = os.path.dirname(p["dir"])
        while (above + os.sep).startswith(third_party) and above + os.sep != third_party:
            paths += [os.path.join(above, f) for f in sorted(os.listdir(above))
                      if wanted(f) and os.path.isfile(os.path.join(above, f))]
            above = os.path.dirname(above)
    seen = set()
    for f in paths:
        if f in seen:
            continue
        seen.add(f)
        rel = os.path.relpath(f, p["dir"])
        if rel.startswith(".."):
            rel = ("(copy root)/" if p["kind"] == "copy" else "(checkout root)/") + os.path.basename(f)
        p["files"].append((rel, read(f)))

# ---- classify the texts -----------------------------------------------------
COPY = re.compile(r"^\s*(?:(?:Copyright|COPYRIGHT)\s*(?:\(c\)|\(C\)|\u00a9|\d|[A-Z<\[])|\u00a9)")
TITLE = re.compile(r"^\s*(the\s+)?mit\s+licen[cs]e(\s*\(mit\))?\s*$", re.I)


def squash(text):
    return " ".join(text.split())


def is_mit(text):
    s = squash(text)
    return (len(text) < 2500 and "Permission is hereby granted, free of charge" in s
            and 'THE SOFTWARE IS PROVIDED "AS IS"' in s
            and "subject to the following conditions" in s)


def is_apache(text):
    s = re.sub(r"\W+", " ", text)
    return ("Apache License Version 2 0 January 2004" in s and "END OF TERMS AND CONDITIONS" in s
            and "TERMS AND CONDITIONS FOR USE REPRODUCTION AND DISTRIBUTION" in s
            and "LLVM" not in s)


def mit_body(text):
    return "\n".join(l for l in text.split("\n") if not COPY.match(l) and not TITLE.match(l)).strip("\n")


def copyright_lines(text, apache):
    lines = [squash(l) for l in text.split("\n") if COPY.match(l)]
    if apache:
        lines = [l for l in lines if not re.search(r"yyyy|owner|\{|\[", l, re.I)]
    return lines


mit = defaultdict(list)       # body hash -> [(package, rel)]
mit_text = {}
apache = defaultdict(list)    # text hash -> [(package, rel)]
apache_text = {}
other = defaultdict(list)     # text hash -> [(package, rel)]
other_text = {}
copyrights = defaultdict(set)  # package -> lines
for p in packages:
    for rel, text in p["files"]:
        if is_mit(text):
            h = hashlib.sha256(re.sub(r"\W+", "", mit_body(text).lower()).encode()).hexdigest()
            mit[h].append((p, rel))
            mit_text.setdefault(h, mit_body(text))
            copyrights[(p["name"], p["version"])].update(copyright_lines(text, False))
        elif is_apache(text):
            h = hashlib.sha256(squash(text).encode()).hexdigest()
            apache[h].append((p, rel))
            apache_text.setdefault(h, text)
            copyrights[(p["name"], p["version"])].update(copyright_lines(text, True))
        else:
            h = hashlib.sha256(squash(text).encode()).hexdigest()
            other[h].append((p, rel))
            other_text.setdefault(h, text)

without = [p for p in packages if p["kind"] != "path" and not p["files"]]


def label(p):
    return "%s %s" % (p["name"], p["version"])


def names(entries):
    return sorted({label(p) for p, _ in entries})


def wrap(text, indent="  "):
    return textwrap.fill(text, 78, initial_indent=indent, subsequent_indent=indent,
                         break_long_words=False, break_on_hyphens=False)


def listing(items, indent="  "):
    return wrap("; ".join(items), indent)


bar = "=" * 78
thin = "-" * 78
w = []
w.append("""\
THIRD-PARTY NOTICES
Schatter (native client) %s

Schatter itself is free software under the GNU Affero General Public
License, version 3 or later (the file `copyright` or LICENSE that comes with
it). The program is built with the libraries listed below, each under a
licence of its own; some of those licences ask that their text, a notice or a
patent licence is reproduced with a program that contains the library, and
this file does that. It reproduces what the libraries themselves carry; it
interprets nothing, grants nothing and is not legal advice.

The list is made from the program's own dependency list (native/Cargo.lock),
for Linux (x86_64-unknown-linux-gnu) and Windows (x86_64-pc-windows-gnu):
%d packages, %d of them Schatter's own. Not every one of them is part of every
package: some are only for one system, and some (procedural macros, build
tools) only build the program.

Contents:
  1. Where the codecs and the larger components come from
  2. The packages
  3. Packages under the Mozilla Public License 2.0: where their source is
  4. Licence texts
  5. Copyright lines of the packages under the MIT or Apache-2.0 texts
  6. Packages with no licence text in the package
""" % (root["version"], len(packages), sum(1 for p in packages if p["kind"] == "path")))

# 1. The notable ones.
w.append(bar + "\n1. Where the codecs and the larger components come from\n" + bar + "\n")
notable = ["fabric_av1", "fabric_vp9", "vp8-decoder", "vp8-encoder", "openh264", "openh264-sys2",
           "opus", "opusic-sys", "nnnoiseless", "aec3", "symphonia", "spellbook", "rune",
           "aws-lc-sys"]
notes = {
    "openh264": "OpenH264, Cisco's H.264 codec, is built from its source in openh264-sys2\n  (feature `source`); its text is the one that package carries.",
    "openh264-sys2": "The source of OpenH264 (Cisco) is in this package, under upstream/.",
    "opusic-sys": "libopus (Xiph.Org, Skype, Broadcom and others) is in this package, under opus/.",
    "symphonia": "The Symphonia packages carry no licence file; see section 3.",
}
copied = ("Built from a copy in Schatter's source, third_party/%s, with changes\n"
          "  made there; that directory's README.md names them.")
for p in packages:
    if p["name"] not in notable:
        continue
    kept = [rel for rel, _ in p["files"]]
    w.append("%s %s\n  %s\n  Licence: %s\n  Kept at: %s\n  Texts it carries: %s\n%s" % (
        p["name"], p["version"], p["description"] or "(no description)", p["license"],
        p["repository"], ", ".join(kept) if kept else "none",
        "".join("  " + n + "\n" for n in (
            notes.get(p["name"]),
            copied % os.path.relpath(p["dir"], third_party).split(os.sep)[0]
            if p["kind"] == "copy" else None) if n)))

# 2. The packages.
w.append(bar + "\n2. The packages\n" + bar + "\n")
w.append("Name, version, licence expression as the package states it, where it is kept.\n")
for p in packages:
    w.append("%s %s%s\n  %s\n  %s\n" % (
        p["name"], p["version"], {"path": "  (Schatter's own)",
                                  "copy": "  (a copy in Schatter's source, changed)"}.get(p["kind"], ""),
        p["license"], p["repository"]))

# 3. MPL.
mpl = [p for p in packages if "MPL" in p["license"]]
w.append(bar + "\n3. Packages under the Mozilla Public License 2.0\n" + bar + "\n")
w.append("""\
The packages below are under the Mozilla Public License 2.0, whose text is in
section 4. Schatter uses them as they are published, without changes (the
versions and checksums are in native/Cargo.lock). Their source code is the
package itself, at https://crates.io/crates/<name>/<version> (the .crate file
is at https://static.crates.io/crates/<name>/<name>-<version>.crate), and in
the repository named for each in section 2.
""")
for p in mpl:
    w.append("  %s %s: %s" % (p["name"], p["version"], p["repository"]))
w.append("")

# 4. Texts.
w.append(bar + "\n4. Licence texts\n" + bar + "\n")
w.append(wrap("The same text is given once, with every package that carries it. The MIT "
              "and Apache-2.0 texts, which most packages carry, are given in section 4.1 and "
              "4.2, their copyright lines in section 5.", "") + "\n")


def block(title, applies, text):
    w.append(thin)
    w.append(title)
    w.append(thin)
    if applies:
        w.append("Carried by:")
        w.append(applies)
        w.append("")
    w.append(text)
    w.append("")


order = sorted(mit, key=lambda h: (-len(mit[h]), h))
for i, h in enumerate(order):
    entries = mit[h]
    block("4.1 MIT licence" + ("" if len(order) == 1 else ", wording %d of %d" % (i + 1, len(order))),
          listing(names(entries)),
          "Copyright (c) <year> <holder: the line of each package is in section 5>\n\n" + mit_text[h])
order = sorted(apache, key=lambda h: (-len(apache[h]), h))
if order:
    main = order[0]
    entries = [e for h in order for e in apache[h]]
    block("4.2 Apache License, Version 2.0", listing(names(entries)), apache_text[main])

# Apache texts that differ from the main one only in a copyright line are
# the same text; the others (a short one, a different title) are in "other"
# below only if they are not the standard text.
rest = sorted(other, key=lambda h: (min((p["name"], rel) for p, rel in other[h]), h))
n = 0
for h in rest:
    n += 1
    entries = other[h]
    files = sorted({"%s (%s)" % (label(p), rel) for p, rel in entries})
    first = sorted((p["name"], rel) for p, rel in entries)[0]
    block("4.%d %s of %s%s" % (n + 2, first[1], first[0], " and others" if len(files) > 1 else ""),
          listing(files), other_text[h])

# 5. Copyright lines.
w.append(bar + "\n5. Copyright lines of the packages under the MIT or Apache-2.0 texts\n" + bar + "\n")
w.append("As the packages' own files give them. A package missing here gives none.\n")
for key in sorted(copyrights):
    lines = sorted(copyrights[key])
    if not lines:
        continue
    w.append("%s %s" % key)
    for l in lines:
        w.append(wrap(l, "  "))
w.append("")

# 6. No text.
w.append(bar + "\n6. Packages with no licence text in the package\n" + bar + "\n")
w.append(wrap("The packages below carry no licence, copying, notice or patents file in their "
              "directory (a package of Schatter's own is under the licence at the top of this "
              "file). Nothing is written here in their place; the licence each one states is "
              "given, and where that licence is MIT, Apache-2.0 or MPL-2.0 the text in section 4 "
              "is the standard one, without the copyright line of that package.", "") + "\n")
for p in without:
    w.append("%s %s\n  %s\n  %s" % (p["name"], p["version"], p["license"], p["repository"]))
w.append("")

body = "\n".join(w)
with open(out_path, "w", encoding="utf-8", newline="\n") as f:
    f.write(body.rstrip("\n") + "\n")
print("%s: %d packages, %d with no text, %d texts, %d bytes" % (
    out_path, len(packages), len(without), len(other) + len(mit) + (1 if apache else 0),
    os.path.getsize(out_path)), file=sys.stderr)
PYTHON
