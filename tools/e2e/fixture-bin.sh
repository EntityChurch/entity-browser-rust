#!/bin/sh
# Build the app library's libtest binary ONCE, before an e2e run, and copy it
# aside; print the copy's path. The suite's nested fixtures run this snapshot
# (`E2E_FIXTURE_BIN`, `fixture_cmd` in tests/e2e_worker.rs) instead of a
# `cargo test` that would compile whatever `src/` holds at that moment: an edit
# made while the suite ran broke 11 rows of a baseline (memory:
# testing-and-the-gates, the third bite). Runs inside the build container.
set -eu
out="${CARGO_TARGET_DIR:-target}/e2e-fixture-bin"
exe=$(cargo test --lib --no-run --message-format=json 2>/dev/null | python3 -c '
import json, sys
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "compiler-artifact" and m.get("executable") \
            and m["target"]["name"] == "entity_browser_rust" and "lib" in m["target"]["kind"] \
            and m["profile"]["test"]:
        print(m["executable"])
' | tail -n 1)
if [ -z "$exe" ]; then
    echo "fixture-bin: cargo produced no test binary for the entity_browser_rust library" >&2
    exit 1
fi
mkdir -p "$out"
cp "$exe" "$out/entity-browser-fixtures"
echo "$out/entity-browser-fixtures"
