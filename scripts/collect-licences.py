#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes a page with the licences of every library inside the app.

package.sh runs this. Usage: collect-licences.py TARGET OUTPUT.html

It copies the licence files that each library was published with, including those
for other people's work inside it, such as icons. A library that was published
without its own licence gets the standard text from packaging/licences/.
"""

import html
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP = "tx-workshop"

LICENCE_FILE = re.compile(
    r"^(un)?licen[cs]e|^copying|^copyright|^notice|^authors|^third-?party", re.IGNORECASE
)
# Source code whose name happens to match, and files that aren't in the app.
SKIPPED_SUFFIXES = {".rs", ".py", ".sh", ".toml", ".json", ".spdx", ".svg", ".png"}
SKIPPED_FOLDERS = {"tests", "test", "benches", "examples", "test_fonts", "fuzz"}

# Other people's work in this repository that is built into the app.
INCLUDED = [
    (
        "the font IBM Plex Sans",
        "https://github.com/IBM/plex",
        "OFL-1.1",
        "crates/report/fonts/LICENSE.txt",
    ),
    (
        "rs-dfu",
        "https://github.com/EdgeTX/rs-dfu",
        "MIT",
        "crates/firmware/LICENSE-rs-dfu",
    ),
]

# Words that show a file holds this licence. The order says which standard text
# to use when a library allows several.
STANDARD_TEXTS = {
    "Apache-2.0": "terms and conditions for use, reproduction, and distribution",
    "MIT": "permission is hereby granted, free of charge",
    "MPL-2.0": "mozilla public license",
}

STYLE = """
body { font-family: system-ui, sans-serif; line-height: 1.5; max-width: 50rem; margin: 2rem auto; padding: 0 1rem; }
pre { background: #f6f7f9; border: 1px solid #d9dee4; padding: 1rem; white-space: pre-wrap; overflow-wrap: anywhere; }
@media (prefers-color-scheme: dark) {
    body { background: #16191d; color: #e4e7eb; }
    a { color: #8ab4f8; }
    pre { background: #20252b; border-color: #3e4c59; }
}
"""


def cargo(*arguments):
    result = subprocess.run(
        ["cargo", *arguments], cwd=ROOT, check=True, stdout=subprocess.PIPE
    )
    return result.stdout.decode("utf-8")


def libraries(target):
    """The packages from other people that are built into the app."""
    tree = cargo(
        "tree", "--locked", "--package", APP, "--target", target,
        "--edges", "normal", "--prefix", "none", "--format", "{p}",
    )  # fmt: skip
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1"))
    ours = set(metadata["workspace_members"])
    found = [p for p in metadata["packages"] if (p["name"], "v" + p["version"]) in used]
    if len(found) != len(used):
        sys.exit(f"Expected {len(used)} packages but found {len(found)}")
    return sorted(
        (p for p in found if p["id"] not in ours), key=lambda p: (p["name"], p["version"])
    )


def licence_files(package):
    folder = Path(package["manifest_path"]).parent
    files = {
        path
        for path in folder.rglob("*")
        if path.is_file()
        and LICENCE_FILE.match(path.name)
        and path.suffix.lower() not in SKIPPED_SUFFIXES
        and not SKIPPED_FOLDERS.intersection(path.relative_to(folder).parts)
    }
    if package["license_file"]:
        files.add(folder / package["license_file"])
    return sorted(files)


def licence_names(package):
    return re.findall(r"[\w.+-]+", package["license"] or "")


def has_own_licence(package, texts):
    """Whether these files hold the library's own licence, not just someone else's."""
    names = licence_names(package)
    if any(name not in STANDARD_TEXTS for name in names):
        # Another licence is allowed too, and any of these files could be it.
        return bool(texts)
    joined = " ".join(" ".join(texts).lower().split())
    return any(STANDARD_TEXTS[name] in joined for name in names) if names else bool(texts)


def standard_text(package):
    expression = package["license"] or ""
    for name in STANDARD_TEXTS:
        if name in licence_names(package):
            return (ROOT / "packaging/licences" / f"{name}.txt").read_text("utf-8")
    sys.exit(
        f"{package['name']} {package['version']} ({expression}) has no licence file. "
        "Add the standard text of its licence to packaging/licences/ and to STANDARD_TEXTS."
    )


def describe(package, has_own):
    name, version = package["name"], package["version"]
    text = (
        f'<a href="https://crates.io/crates/{name}/{version}">{name} {version}</a>'
        f" ({html.escape(package['license'] or 'see below')})"
    )
    if not has_own:
        authors = [re.sub(r"\s*<.*>", "", author) for author in package["authors"]]
        copyright_holders = ", ".join(authors) or f"the {name} authors"
        text += (
            f". Copyright {html.escape(copyright_holders)}. It was published without"
            " its own licence file, so this page has the standard text."
        )
    return text


def main():
    target, output = sys.argv[1:]
    # Many libraries share the same text, so show each text once.
    by_text = {}
    packages = libraries(target)
    without_file = 0
    for package in packages:
        texts = [
            path.read_text("utf-8", errors="replace") for path in licence_files(package)
        ]
        has_own = has_own_licence(package, texts)
        if not has_own:
            without_file += 1
            texts.append(standard_text(package))
        for text in texts:
            entry = by_text.setdefault("\n".join(text.split()), (text, {}))
            entry[1][package["id"]] = describe(package, has_own)

    for name, page, licence, file in INCLUDED:
        text = (ROOT / file).read_text("utf-8")
        entry = by_text.setdefault("\n".join(text.split()), (text, {}))
        entry[1][name] = f'<a href="{page}">{name}</a> ({licence})'

    parts = [
        '<!DOCTYPE html>\n<html lang="en">\n<head>\n<meta charset="utf-8">\n',
        f"<title>Libraries in TX Workshop</title>\n<style>{STYLE}</style>\n</head>\n<body>\n",
        "<h1>Libraries in TX Workshop</h1>\n",
        "<p>TX Workshop includes the libraries below. Follow a library's link to get its"
        " source code. The Rust standard library has its own file,"
        " RUST-LIBRARY-LICENCES.html.</p>\n",
        "<p>TX Workshop itself is licensed under the GNU General Public License, version 3"
        " or later. See the LICENSE file. Its source code is at"
        ' <a href="https://github.com/pfeerick/tx-workshop">github.com/pfeerick/tx-workshop</a>.</p>\n',
    ]
    for text, users in by_text.values():
        parts.append("<hr>\n<ul>\n")
        parts.extend(f"<li>{user}</li>\n" for user in users.values())
        parts.append(f"</ul>\n<pre>{html.escape(text.strip())}</pre>\n")
    parts.append("</body>\n</html>\n")
    Path(output).write_text("".join(parts), "utf-8")
    print(f"{len(packages)} libraries, {without_file} published without their own licence file")


if __name__ == "__main__":
    main()
