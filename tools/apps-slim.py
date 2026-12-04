#!/usr/bin/env python3
"""Copy an entity-apps dist without the apps named, for baking into the desktop.

    apps-slim.py <src-dist> <out-dir> <app-id>...

Why it exists: the full entity-apps dist is 1.6 GB, 1.4 GB of it the VM apps'
disk images, and `make tauri-bundle` compiles `dist/` into the binary — the
6 GB build container's rustc is SIGKILLed (measured 2026-11-11). Dropping an
app here means its `<id>.html`, its `<id>.assets/` and its `index.json` row;
everything else (source/, the hash manifests) is copied as is.
"""
import json
import shutil
import sys
from pathlib import Path


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__.strip().splitlines()[2].strip(), file=sys.stderr)
        return 2
    src, out, drop = Path(sys.argv[1]), Path(sys.argv[2]), set(sys.argv[3:])
    index = src / "index.json"
    if not index.is_file():
        print(f"apps-slim: {index} is missing — is {src} an entity-apps dist?", file=sys.stderr)
        return 1
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    dropped_files = {f"{a}.html" for a in drop} | {f"{a}.assets" for a in drop}
    for p in src.iterdir():
        if p.name in dropped_files:
            continue
        (shutil.copytree if p.is_dir() else shutil.copy2)(p, out / p.name)
    apps = json.loads(index.read_text())
    unknown = drop - {a["id"] for a in apps}
    if unknown:
        # A typo'd id silently keeps a 400 MB app in the bundle; say so.
        print(f"apps-slim: not in index.json, nothing dropped for: {' '.join(sorted(unknown))}", file=sys.stderr)
    kept = [a for a in apps if a["id"] not in drop]
    (out / "index.json").write_text(json.dumps(kept, ensure_ascii=False))
    print(f"apps-slim: {len(kept)} of {len(apps)} apps → {out}  (dropped: {' '.join(sorted(drop & {a['id'] for a in apps})) or 'none'})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
