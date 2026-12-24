"""peer-folders-lint — one peer-folder layout, the SDK's (`-09-h` step 2, A7).

`peers/{name}/{keypair, config.toml, store.db}` under the data root is `entity_sdk::peer_folders`
(core-rust `bindings/sdk/src/peer_folders.rs`, ours). Until step 2 three hosts carried a copy each
(the desktop peer, the page's native arm, the Godot binding) and they had drifted: different config
written, and one deleted any folder whose keypair matched where another deleted only its own.

So in every directory of code we own (`tools/members.py` `owned()`, plus this repo's `src/` and
`src-tauri/src/`, plus the Godot binding), outside a `#[cfg(test)] mod tests` (a test seeds a
folder by hand, on purpose):
  * no `fn sanitize_name` and no `fn synthesize_name` (the name rule);
  * no `"managed_by"` literal (the ownership key: `peer_folders::MANAGED_BY`);
  * no `.join("peers")` (the layout: `PeerFolders::peers_dir`);
  * no `"config.toml"` literal (a folder's config is read and written by `PeerFolders`, which keeps
    every key it does not own: all three of step 2's bugs were a hand-written `config.toml`);
  * no `managed_by =` inside a string (a hand-formatted marker: the old desktop writer's spelling,
    which the `"managed_by"` rule alone does not see).

The SDK crate itself is scanned too, except `peer_folders.rs`: a second layout inside the SDK is
still a second layout (12-10 (e) review).

And the SDK module must define `sanitize_name`: a gate whose subject moved away prints clean.
"""
import os
import re
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
SDK_MODULE = os.path.join("..", "entity-core-rust", "bindings", "sdk", "src", "peer_folders.rs")
GODOT = os.path.join("..", "entity-core-rust", "bindings", "godot")
RULES = [
    (re.compile(r"\bfn\s+sanitize_name\b"), "defines `sanitize_name` (the SDK's `peer_folders::sanitize_name`)"),
    (re.compile(r"\bfn\s+synthesize_name\b"), "defines `synthesize_name` (the SDK's `PeerFolders::synthesize_name`)"),
    (re.compile(r'"managed_by"'), 'spells `"managed_by"` (the SDK\'s `peer_folders::MANAGED_BY`)'),
    (re.compile(r'\.join\(\s*"peers"\s*\)'), 'joins `"peers"` (the SDK\'s `PeerFolders::peers_dir`)'),
    (re.compile(r'"config\.toml"'), 'spells `"config.toml"` (a peer folder\'s config is `PeerFolders`\')'),
    (re.compile(r'managed_by\s*='), 'hand-formats `managed_by =` (the SDK writes the marker)'),
]
SDK_SRC = os.path.join("..", "entity-core-rust", "bindings", "sdk", "src")


def population():
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from members import owned  # noqa: E402  (derived, AP77)
    dirs = ["src", os.path.join("src-tauri", "src"), os.path.join(GODOT, "src"), SDK_SRC]
    dirs += [os.path.join(d, "src") for d in owned()]
    return dirs


def code_of(line):
    """The line with a trailing `//` comment cut, outside a string."""
    in_str = False
    i = 0
    while i < len(line):
        c = line[i]
        if c == '"' and (i == 0 or line[i - 1] != "\\"):
            in_str = not in_str
        elif not in_str and line.startswith("//", i):
            return line[:i]
        i += 1
    return line


def main():
    sdk = os.path.join(ROOT, SDK_MODULE)
    if not os.path.isfile(sdk) or not re.search(r"pub fn sanitize_name\b", open(sdk, encoding="utf-8").read()):
        print(f"peer-folders-lint: {SDK_MODULE} does not define `sanitize_name` — the layout moved; re-point it",
              file=sys.stderr)
        return 1
    bad = []
    seen = 0
    dirs = population()
    for d in dirs:
        top = os.path.join(ROOT, d)
        if not os.path.isdir(top):
            print(f"peer-folders-lint: {d} is not there — re-point the population", file=sys.stderr)
            return 1
        for base, _, files in os.walk(top):
            for f in files:
                if not f.endswith(".rs"):
                    continue
                path = os.path.join(base, f)
                rel = os.path.relpath(path, ROOT)
                if os.path.normpath(rel) == os.path.normpath(SDK_MODULE):
                    continue  # the one layout
                seen += 1
                lines = open(path, encoding="utf-8").read().split("\n")
                for n, line in enumerate(lines, 1):
                    if line.strip() == "#[cfg(test)]" and n < len(lines) and lines[n].startswith("mod tests"):
                        break
                    code = code_of(line)
                    for rule, why in RULES:
                        if rule.search(code):
                            bad.append(f"  {rel}:{n}: {why}")
    if not seen:
        print("peer-folders-lint: read no source — the population moved, re-point it", file=sys.stderr)
        return 1
    if bad:
        print("peer-folders-lint: a second peer-folder layout (-09-h step 2, A7):")
        print("\n".join(bad))
        return 1
    print(f"peer-folders-lint: {len(dirs)} director(ies), {seen} file(s), one layout (entity_sdk::peer_folders)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
