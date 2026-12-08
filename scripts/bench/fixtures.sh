#!/bin/bash
#
# Build a deterministic, disposable benchmark home.
#
#   scripts/bench/fixtures.sh <destination> <files> [--purge]
#
# <destination> must be a new directory below build/; the script refuses anything else so a
# mistyped path can never place or remove files in a real home. <files> is the bulk file count
# (1000, 10000 or 100000 are the intended profiles).
#
# The tree contains a fake HOME for Smart Clean, Project Purge, Developer Storage, Duplicate
# Finder, Large Files and Storage Treemap, plus the awkward shapes a real disk has: hard links,
# sparse files, a deep chain, Unicode names, a directory the user cannot read and duplicate
# content. Every file is created by this script and can be deleted with the directory.
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "usage: $0 <destination-below-build> <file-count> [--purge]" >&2
    exit 2
fi

destination=$1
files=$2
purge=${3:-}

case "$destination" in
    /*) ;;
    *) echo "error: destination must be an absolute path below build/" >&2; exit 2 ;;
esac

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
case "$destination" in
    "$repo_root"/build/*) ;;
    *) echo "error: destination must be below $repo_root/build/" >&2; exit 2 ;;
esac

case "$files" in
    ''|*[!0-9]*) echo "error: file count must be a positive integer" >&2; exit 2 ;;
esac
if [ "$files" -lt 1 ]; then
    echo "error: file count must be a positive integer" >&2
    exit 2
fi

# 100,000 tiny files still occupy roughly one 4 KiB block each on APFS, plus the duplicate and
# sparse fixtures. Require room before writing anything.
free_kb=$(df -Pk "$repo_root" | awk 'NR == 2 {print $4}')
required_kb=$((files * 8 + 512 * 1024))
if [ "$free_kb" -lt "$required_kb" ]; then
    echo "error: need at least $((required_kb / 1024)) MiB free, found $((free_kb / 1024)) MiB" >&2
    exit 2
fi

if [ "$purge" = "--purge" ]; then
    # The fixture contains an unreadable directory; restore traversal before removing it.
    chmod -R u+rwX "$destination" 2>/dev/null || true
    rm -rf -- "$destination"
fi
if [ -e "$destination" ]; then
    echo "error: $destination already exists (pass --purge to replace it)" >&2
    exit 2
fi
mkdir -p "$destination"

# The fixture generator is Python because creating 100,000 files from a shell loop is dominated by
# process startup and would not be deterministic in time. It uses only the standard library.
/usr/bin/python3 - "$destination" "$files" <<'PY'
import hashlib
import os
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
files = int(sys.argv[2])
home = root / "home"
home.mkdir(parents=True)

def write(path: pathlib.Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)

# Smart Clean: a cache and a log directory above the scanner's minimum size, owned by this user.
for name in ("com.example.bench.cache", "com.example.bench.logs"):
    folder = home / "Library" / "Caches" / name
    folder.mkdir(parents=True, exist_ok=True)
    for index in range(20):
        write(folder / f"entry-{index:02}.cache", b"cache" * 32_768)
write(home / "Library" / "Logs" / "bench.log", b"log" * 262_144)
write(home / "Library" / "DiagnosticReports" / "bench.ips", b"diagnostic" * 32_768)

# Downloads/Desktop installers: scanner only offers old installers, so backdate them.
for folder in (home / "Downloads", home / "Desktop"):
    installer = folder / "old-installer.dmg"
    write(installer, b"installer" * 65_536)
    os.utime(installer, (1_600_000_000, 1_600_000_000))

# Project Purge: a node project and a Cargo project with generated directories and markers.
node = home / "Projects" / "web-app"
write(node / "package.json", b'{"name":"web-app"}\n')
write(node / "node_modules" / "dep" / "index.js", b"module.exports = 1;\n" * 4096)
write(node / "node_modules" / "dep" / "nested" / "data.bin", b"n" * 131_072)
cargo = home / "Projects" / "rust-app"
write(cargo / "Cargo.toml", b'[package]\nname = "rust-app"\nversion = "0.1.0"\n')
write(cargo / "target" / "debug" / "artifact.bin", b"t" * 262_144)
write(cargo / "target" / "debug" / "deps" / "dep.bin", b"d" * 131_072)

# Developer Storage: recognizable Xcode, Cargo and Node caches below the fake HOME.
write(home / "Library/Developer/Xcode/DerivedData/Bench/Build/Objects/a.o", b"o" * 131_072)
write(home / ".cargo/registry/cache/example.crate", b"c" * 262_144)
write(home / ".npm/_cacache/content-v2/sha512/ab/cd/blob", b"n" * 262_144)

# Large & old files: a file over the minimum size and older than the cutoff.
large = home / "Documents" / "large-old.bin"
write(large, b"L" * (2 * 1024 * 1024))
os.utime(large, (1_600_000_000, 1_600_000_000))

# Duplicate content: identical bytes in three locations, plus sparse and hard-linked files.
payload = hashlib.sha256(b"macmaid-bench").digest() * 4096
for copy in range(3):
    write(home / "Documents" / "duplicates" / f"copy-{copy}.bin", payload)

sparse = home / "Documents" / "sparse"
sparse.mkdir(parents=True, exist_ok=True)
for index in range(4):
    path = sparse / f"sparse-{index}.img"
    with path.open("wb") as handle:
        handle.truncate(64 * 1024 * 1024)

hardlink_source = home / "Documents" / "hardlink-source.bin"
write(hardlink_source, b"h" * 131_072)
os.link(hardlink_source, home / "Documents" / "hardlink-copy.bin")

# A deep chain exercises the depth limit and path handling without many files.
deep = home / "Documents" / "deep"
for level in range(30):
    deep = deep / f"level-{level:02}"
deep.mkdir(parents=True, exist_ok=True)
write(deep / "bottom.txt", b"bottom\n")

# Unicode names in normal and decomposed Unicode normalization forms.
write(home / "Documents" / "Belgeler" / "Ölçüm-测试-🙂.txt", b"unicode\n")
write(home / "Documents" / "Belgeler" / "o\u0308lc\u0327u\u0308m.txt", b"decomposed\n")

# An unreadable directory is a normal macOS condition; the scan must report it, not fail.
locked = home / "Documents" / "locked"
locked.mkdir(parents=True, exist_ok=True)
write(locked / "secret.txt", b"unreadable\n")
os.chmod(locked, 0o000)

# Bulk tree: <files> files spread over folders of 500 and a nested level so the walk is not a
# single flat directory. Content length varies with the index so duplicate detection has real
# work without every file sharing one size.
per_folder = 500
bulk = home / "Documents" / "bulk"
for index in range(files):
    folder = bulk / f"group-{index // per_folder:04}" / f"sub-{index % 7}"
    write(folder / f"file-{index:06}.txt", f"file-{index}\n".encode())

# Treemap workload: a directory with a known fan-out for the immediate listing and one child that
# holds most of the nested files, so progressive measurement has something to rank.
treemap = home / "Documents" / "treemap"
for index in range(min(files, 20_000)):
    write(treemap / f"item-{index:05}.bin", b"x" * 4096)
treemap_deep = treemap / "nested"
for folder in range(20):
    target = treemap_deep / f"folder-{folder:02}"
    for index in range(50):
        write(target / f"nested-{index:02}.bin", b"y" * 4096)

print(f"fixture: {root}")
print(f"home: {home}")
print(f"bulk files: {files}")
PY

# Keep the unreadable fixture as the invoking user; the benchmark process can still see that it
# cannot read it. chmod 000 on a directory is enough to make open/read fail as a normal user.
echo "fixture ready: $destination"
