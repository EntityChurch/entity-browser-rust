#!/usr/bin/env python3
"""The store census (A-17a-1): every entity type a real profile holds, by count and bytes.

Reads the IndexedDB `entities` object store of a profile **from disk**, never through
the app, so the answer does not depend on what the build under test chooses to load.
Each value is core-rust's record (`core/store/src/idb.rs`, `entity_value_js`):

    [u16 BE type_len][entity_type utf-8][data]

stored as one `Uint8Array`. The browser wraps it in its own serialization; this tool
finds the array inside it by its length prefix and accepts it only if the type parses
and the length agrees exactly. **A value it cannot frame is counted as undecoded and
reported**, never dropped, so the totals say how much they cover.

Supported layouts:
  * Firefox  — `storage/default/<origin>/idb/*.sqlite`, `object_data.data` snappy-raw,
               values over the inline threshold in `<db>.files/<id>` (snappy-framed).
  * WebKit   — `databases/indexeddb/v1/<origin>/<db>/IndexedDB.sqlite3`, `Records.value`.

Every database is COPIED to a temporary directory first (with its -wal), so a running
browser is neither locked nor written.

    tools/store-census/census.py PATH...      # an origin dir, an idb dir, or a .sqlite
    tools/store-census/census.py --json PATH...

The threshold (64 KiB) and the payload set are the design's (`DESIGN-2026-11-17-a` C1).
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import sqlite3
import struct
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

LARGE = 64 * 1024
PAYLOAD_TYPES = {"system/content/chunk"}
TYPE_RE = re.compile(rb"^[A-Za-z][A-Za-z0-9_./:@+-]{0,199}$")

# ---------------------------------------------------------------- snappy (pure python)


def _varint(buf: bytes, i: int) -> tuple[int, int]:
    shift = val = 0
    while True:
        b = buf[i]
        i += 1
        val |= (b & 0x7F) << shift
        if b < 0x80:
            return val, i
        shift += 7


def snappy_raw(buf: bytes) -> bytes:
    n, i = _varint(buf, 0)
    out = bytearray()
    while i < len(buf):
        tag = buf[i]
        i += 1
        kind = tag & 3
        if kind == 0:
            ln = tag >> 2
            if ln >= 60:
                nb = ln - 59
                ln = int.from_bytes(buf[i:i + nb], "little")
                i += nb
            ln += 1
            out += buf[i:i + ln]
            i += ln
            continue
        if kind == 1:
            ln = ((tag >> 2) & 7) + 4
            off = ((tag >> 5) << 8) | buf[i]
            i += 1
        elif kind == 2:
            ln = (tag >> 2) + 1
            off = int.from_bytes(buf[i:i + 2], "little")
            i += 2
        else:
            ln = (tag >> 2) + 1
            off = int.from_bytes(buf[i:i + 4], "little")
            i += 4
        if off == 0 or off > len(out):
            raise ValueError("snappy: bad offset")
        start = len(out) - off
        for k in range(ln):
            out.append(out[start + k])
    if len(out) != n:
        raise ValueError("snappy: length mismatch")
    return bytes(out)


def snappy_framed(buf: bytes) -> bytes:
    out = bytearray()
    i = 0
    while i + 4 <= len(buf):
        kind = buf[i]
        ln = int.from_bytes(buf[i + 1:i + 4], "little")
        body = buf[i + 4:i + 4 + ln]
        i += 4 + ln
        if kind == 0x00:
            out += snappy_raw(body[4:])
        elif kind == 0x01:
            out += body[4:]
        elif kind == 0xFF or 0x80 <= kind <= 0xFE:
            continue
        else:
            raise ValueError(f"snappy framed: chunk {kind:#x}")
    return bytes(out)


# ---------------------------------------------------------------- framing


def find_value(blob: bytes) -> tuple[str, int] | None:
    """(entity_type, data_len) of the one core-rust record inside a serialized value.

    Tries a little-endian u32 and u64 length prefix at every offset; accepts the first
    whose array is exactly `2 + type_len + data_len` long with a parseable type.
    """
    n = len(blob)
    for q in range(0, max(0, n - 6)):
        for width in (4, 8):
            if q + width + 2 > n:
                continue
            total = int.from_bytes(blob[q:q + width], "little")
            start = q + width
            if total < 2 or start + total > n:
                continue
            tl = struct.unpack(">H", blob[start:start + 2])[0]
            if tl == 0 or 2 + tl > total:
                continue
            t = blob[start + 2:start + 2 + tl]
            if TYPE_RE.match(t):
                return t.decode(), total - 2 - tl
    return None


# ---------------------------------------------------------------- readers


def copy_db(src: Path, tmp: Path) -> Path:
    dst = tmp / src.name
    for suffix in ("", "-wal", "-shm"):
        p = Path(str(src) + suffix)
        if p.exists():
            shutil.copy2(p, str(dst) + suffix)
    return dst


def firefox_values(db: Path, tmp: Path):
    con = sqlite3.connect(copy_db(db, tmp))
    stores = dict(con.execute("select id, name from object_store"))
    ent = [k for k, v in stores.items() if v == "entities"]
    if not ent:
        return
    files_dir = db.with_suffix(".files")
    for data, file_ids in con.execute(
        "select data, file_ids from object_data where object_store_id = ?", (ent[0],)
    ):
        try:
            if file_ids:
                # A value over the inline threshold: `data` is empty and the clone
                # lives in the first referenced file, snappy-framed.
                fid = str(file_ids).split()[0].lstrip(".-")
                raw = (files_dir / fid).read_bytes()
                blob = snappy_framed(raw) if raw[:1] == b"\xff" else raw
            else:
                blob = snappy_raw(bytes(data))
        except Exception as e:  # noqa: BLE001 — counted, never dropped
            yield None, f"decode: {e}"
            continue
        yield blob, None


def webkit_values(db: Path, tmp: Path):
    con = sqlite3.connect(copy_db(db, tmp))
    ids = [r[0] for r in con.execute("select id from ObjectStoreInfo where name = 'entities'")]
    if not ids:
        return
    for (value,) in con.execute("select value from Records where objectStoreID = ?", (ids[0],)):
        yield bytes(value), None


def databases(path: Path):
    path = path.expanduser()
    if path.is_file():
        yield path
        return
    for p in sorted(path.rglob("*")):
        if p.suffix == ".sqlite" and p.parent.name == "idb":
            yield p
        elif p.name == "IndexedDB.sqlite3":
            yield p


def census(db: Path) -> dict:
    by_type: dict[str, dict] = defaultdict(lambda: {"count": 0, "bytes": 0, "max": 0, "large": 0})
    undecoded: list[str] = []
    with tempfile.TemporaryDirectory() as td:
        reader = webkit_values if db.name == "IndexedDB.sqlite3" else firefox_values
        for blob, err in reader(db, Path(td)):
            if err:
                undecoded.append(err)
                continue
            got = find_value(blob)
            if got is None:
                undecoded.append(f"unframed ({len(blob)} bytes)")
                continue
            t, n = got
            row = by_type[t]
            row["count"] += 1
            row["bytes"] += n
            row["max"] = max(row["max"], n)
            row["large"] += n > LARGE
    structural = {t: r for t, r in by_type.items() if t not in PAYLOAD_TYPES}
    return {
        "db": str(db),
        "types": dict(by_type),
        "entities": sum(r["count"] for r in by_type.values()),
        "structural_bytes": sum(r["bytes"] for r in structural.values()),
        "payload_bytes": sum(r["bytes"] for t, r in by_type.items() if t in PAYLOAD_TYPES),
        "large_structural": {t: r for t, r in structural.items() if r["large"]},
        "undecoded": len(undecoded),
        "undecoded_reasons": sorted(set(undecoded))[:5],
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("paths", nargs="+", type=Path)
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()
    results = [census(db) for p in a.paths for db in databases(p)]
    if a.json:
        json.dump(results, sys.stdout, indent=1)
        print()
        return 0
    for r in results:
        print(f"== {r['db']}")
        print(f"   entities {r['entities']}  structural {r['structural_bytes']:,} B  "
              f"payload {r['payload_bytes']:,} B  undecoded {r['undecoded']}")
        for t, row in sorted(r["types"].items(), key=lambda kv: -kv[1]["max"]):
            if row["max"] > LARGE or t in r["large_structural"]:
                flag = "PAYLOAD" if t in PAYLOAD_TYPES else "STRUCTURAL > 64 KiB"
                print(f"   {flag:20} {t:50} n={row['count']:<6} over={row['large']:<5} max={row['max']:,}")
        for why in r["undecoded_reasons"]:
            print(f"   undecoded: {why}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
