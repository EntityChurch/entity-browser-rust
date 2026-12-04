#!/usr/bin/env python3
"""make preview — stand a DEPLOYMENT SCENARIO up on localhost, check it, keep it up.

    preview.py build  <scenario.toml> <out-dir> <spa-dir>   publish every origin
    preview.py serve  <out-dir>                             serve + check + stay up
    preview.py check  <out-dir>                             check a running preview

A scenario (tools/preview/scenarios/*.toml) declares ONE deployment: its origins, a
publisher identity per origin, what each publishes, the registry and who serves it.
It is realized **only through the public surface** — the `entity-browser` CLI
(`publish`, `registry`, `builds`) and the files it emits — exactly as any deployer
would. A scenario that needs something the CLI cannot do is a finding about the
CLI, never a rig workaround (B-132).

Each origin is served on ITS OWN PORT, so every cross-origin fetch a real
deployment makes is cross-origin here too (`tools/cors-serve.py`, never
`http.server`, which sends no CORS headers).

Verdict, printed as ONE line, never read from `$?` (make exits 2 on any recipe
failure, which collides with INCONCLUSIVE = 2 — GOTCHAS, Testing):
    >>> preview <name>: PASS | FAIL (n) | INCONCLUSIVE (why)
INCONCLUSIVE is the control arm failing: the rig could not stand the deployment up
(a port held, a server that never answered), so it measured nothing.

Scenario keys (every key is checked; an unknown one is an error, not a default):
    about, shape                     prose; `shape` names the deployment shape
    [registry] seed, served_by, ttl_days
    [[origin]] id, seed, names, spa, sites, apps (ids, or "catalog"), deployment, surface,
               register, set_home, builds_keep, startup ("open=…&layout=…"),
               layouts ({ name = "open=…" }) — `{peer:<origin-id>}` names an origin's peer
    [live]     at, check, engines   two real browsers + a signaling node, run by the
               WebRTC rig (tools/e2e/webrtc-rung1) against origin `at`. `check` names
               one of LIVE_CHECKS, or is a list of them run in order against the same
               deployment, each on a fresh rig (CHECK=<name> runs only that one). A live scenario's origins are addressed by the
               host's short hostname (PREVIEW_HOST_LIVE), which the host resolves to
               itself and the rig's browsers reach through `--add-host`, so every
               viewer reads the same origin strings.
"""
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import threading
import time
import tomllib
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
BIN = os.environ.get("PREVIEW_BIN", os.path.join(REPO, "target", "debug", "entity-browser"))
APPS_SRC = os.environ.get("PREVIEW_APPS", "/apps")
# `apps = "catalog"` = every app in APPS_SRC's index.json but these — the same list
# the desktop bundle drops (Makefile APPS_EXCLUDE: the VM disk images, ~1.4 GB).
APPS_EXCLUDE = os.environ.get("PREVIEW_APPS_EXCLUDE", "").split()
PORT_BASE = int(os.environ.get("PREVIEW_PORT_BASE", "8600"))
HOST = os.environ.get("PREVIEW_HOST", "")
STAMP = ".entity-preview"

TOP_KEYS = {"about", "shape", "registry", "origin", "live"}
LIVE_KEYS = {"at", "check", "engines"}
# check → (spike in tools/e2e/webrtc-rung1, extra env) — the same spikes the
# e2e-webrtc-* gates run, so a preview check and a gate cannot drift apart.
LIVE_CHECKS = {
    "meet-then-chat": ("spike_meet_then_chat.py", {}),
    "chat": ("spike_chat_over_webrtc.py", {}),
    "file": ("spike_file_over_webrtc.py", {}),
    "shared-folder": ("spike_shared_folder_over_webrtc.py", {}),
    "doc-app": ("spike_doc_app_round_trip.py", {}),
    "feed": ("spike_feed_over_webrtc.py", {}),
}
REGISTRY_KEYS = {"seed", "served_by", "ttl_days"}
ORIGIN_KEYS = {"id", "seed", "names", "spa", "sites", "apps", "deployment", "surface",
               "register", "register_apps", "set_home", "builds_keep", "startup", "layouts"}


def live_checks(live):
    """`[live] check` as a list: one name, or several run in order."""
    c = live.get("check", "meet-then-chat")
    return [c] if isinstance(c, str) else list(c)


def die(msg):
    print(f"preview: {msg}", file=sys.stderr)
    sys.exit(1)


def run(args, **kw):
    p = subprocess.run(args, capture_output=True, text=True, **kw)
    if p.returncode != 0:
        die(f"`{' '.join(args)}` exited {p.returncode}:\n{p.stdout}{p.stderr}")
    return p.stdout


def load(path):
    with open(path, "rb") as f:
        sc = tomllib.load(f)
    bad = set(sc) - TOP_KEYS
    if bad:
        die(f"{path}: unknown key(s) {sorted(bad)}")
    reg = sc.get("registry")
    if reg is not None and set(reg) - REGISTRY_KEYS:
        die(f"{path}: unknown [registry] key(s) {sorted(set(reg) - REGISTRY_KEYS)}")
    origins = sc.get("origin", [])
    if not origins:
        die(f"{path}: a scenario needs at least one [[origin]]")
    ids = [o.get("id") for o in origins]
    if len(set(ids)) != len(ids) or None in ids:
        die(f"{path}: every [[origin]] needs a unique id, got {ids}")
    for o in origins:
        if set(o) - ORIGIN_KEYS:
            die(f"{path}: origin {o['id']}: unknown key(s) {sorted(set(o) - ORIGIN_KEYS)}")
        if "seed" not in o:
            die(f"{path}: origin {o['id']}: `seed` is required (a stable dev identity)")
        sites = o.get("sites", "demo")
        if sites not in ("demo", "none"):
            die(f"{path}: origin {o['id']}: sites = {sites!r}; v1 knows \"demo\" and \"none\"")
        if o.get("names") and reg is None:
            die(f"{path}: origin {o['id']} has names but the scenario has no [registry]")
        for r in o.get("register", []):
            if r != "*" and r not in ids:
                die(f"{path}: origin {o['id']}: register names unknown origin {r!r}")
        # `register_apps` (B-257 chunk 4): listed for its apps only. No `*`, and
        # never also in `register` — the emitter refuses that, so refuse it here.
        for r in o.get("register_apps", []):
            if r not in ids:
                die(f"{path}: origin {o['id']}: register_apps names unknown origin {r!r}")
            if r in o.get("register", []) or "*" in o.get("register", []):
                die(f"{path}: origin {o['id']}: {r!r} is in register and register_apps")
    live = sc.get("live")
    if live is not None:
        if set(live) - LIVE_KEYS:
            die(f"{path}: unknown [live] key(s) {sorted(set(live) - LIVE_KEYS)}")
        at = next((o for o in origins if o["id"] == live.get("at")), None)
        if at is None or not at.get("spa"):
            die(f"{path}: [live] at = {live.get('at')!r} must name an origin with spa = true")
        checks = live_checks(live)
        if not checks or set(checks) - set(LIVE_CHECKS) or len(set(checks)) != len(checks):
            die(f"{path}: [live] check is one of {sorted(LIVE_CHECKS)}, or a list of them "
                f"without repeats; got {live.get('check')!r}")
        eng = live.get("engines", ["firefox", "firefox"])
        if len(eng) != 2 or set(eng) - {"firefox", "chrome"}:
            die(f"{path}: [live] engines is two of firefox/chrome, got {eng}")
    if reg is not None and reg.get("served_by") not in (None, *ids):
        die(f"{path}: [registry] served_by = {reg['served_by']!r} is not an origin id")
    sc["name"] = os.path.splitext(os.path.basename(path))[0]
    return sc


def unbuilt(ids):
    """⛔ **Catalogued but NOT IN THE DIST** — `index.json` lists the app and
    there is no `<id>.html` beside it.

    `entity-apps`' `build.py` builds the bundles in one loop and writes the
    catalogue in a SECOND loop over every manifest, so an app it skipped is
    advertised anyway: a VM app whose v86 engine `tools/vm/fetch-engine.sh`
    must fetch raises `Unbuilt`, prints *"NOT BUILT … skipping"*, and still
    gets a catalogue row (`closure: null`, and its `x-assets` unpruned, because
    the pruning lives on the path it skipped). Four of them in a fresh dist:
    `alpine`, `kolibri`, `nix`, `tinycore`.

    ⛔ **Take the FACT, not the marker** (`AP82`): `closure: null` is build.py's
    own signal and would serve, but the question here is *can this dist hand a
    browser the app*, and the answer is the bundle's presence.

    Measured 2026-11-21 (`AUDIT-2026-11-21-a`): `slice_apps`' unconditional
    `shutil.copy` crashed on `/apps/kolibri.html` with a Python traceback, and
    before that `publish` refused `kolibri`'s declared asset bundle. Both are
    the same fact arriving later than it should.
    """
    return [i for i in ids if not os.path.isfile(os.path.join(APPS_SRC, f"{i}.html"))]


def resolve_apps(apps):
    """An origin's `apps`: a list of ids, or "catalog" for the whole catalog
    minus APPS_EXCLUDE — what a deployer publishing everything they have does.

    ⭐ **The catalog is what the dist CARRIES**, so an unbuilt app is dropped
    here and named — never silently, and never left for `publish` to refuse
    (`AP83`). An app asked for BY NAME is a different question and
    [`slice_apps`] refuses it. This is derived from the dist, so it does not
    need `APPS_EXCLUDE` to have heard of the app (`AP77`: that list is seven
    hand-written ids, five of which are in no dist, and it missed `kolibri`)."""
    if apps != "catalog":
        return list(apps)
    if not os.path.isfile(os.path.join(APPS_SRC, "index.json")):
        die(f'apps = "catalog" but {APPS_SRC}/index.json is missing (APPS_SRC=)')
    ids = [e["id"] for e in json.load(open(os.path.join(APPS_SRC, "index.json")))
           if e["id"] not in APPS_EXCLUDE]
    if skipped := unbuilt(ids):
        print(f"preview: not in this dist, dropped from the catalog: {', '.join(skipped)}"
              f"\n         ({APPS_SRC}/index.json lists them with no <id>.html — build them in"
              f" entity-apps, or ignore this)")
    return [i for i in ids if i not in skipped]


def slice_apps(dst, ids):
    """The per-origin apps subset — same four things local-federation.sh copies:
    the bundle, its assets, its source manifest, and a filtered index.json."""
    if not os.path.isfile(os.path.join(APPS_SRC, "index.json")):
        die(f"apps requested but {APPS_SRC}/index.json is missing (APPS_SRC=)")
    entries = json.load(open(os.path.join(APPS_SRC, "index.json")))
    by_id = {e["id"]: e for e in entries}
    missing = [i for i in ids if i not in by_id]
    if missing:
        die(f"not in {APPS_SRC}/index.json: {', '.join(missing)}")
    # Catalogued but not built. `resolve_apps` has already dropped these for a
    # "catalog" origin; anything still here was asked for BY NAME in the
    # scenario, and a named app this dist cannot serve is the scenario being
    # wrong about the dist — not something to paper over. See `unbuilt`.
    if skipped := unbuilt(ids):
        die(f"this scenario names app(s) that {APPS_SRC} catalogues but does not carry:"
            f" {', '.join(skipped)} (no <id>.html). Build them in entity-apps"
            f" (its build.py names the command) or drop them from the scenario.")
    os.makedirs(os.path.join(dst, "source"), exist_ok=True)
    json.dump([by_id[i] for i in ids], open(os.path.join(dst, "index.json"), "w"), indent=1)
    for i in ids:
        shutil.copy(os.path.join(APPS_SRC, f"{i}.html"), dst)
        if os.path.isdir(os.path.join(APPS_SRC, f"{i}.assets")):
            shutil.copytree(os.path.join(APPS_SRC, f"{i}.assets"), os.path.join(dst, f"{i}.assets"))
        for root in ("apps", "games"):
            src = os.path.join(APPS_SRC, "source", root, i)
            if os.path.isdir(src):
                shutil.copytree(src, os.path.join(dst, "source", root, i))
    sdk = os.path.join(APPS_SRC, "source", "sdk")
    if os.path.isdir(sdk):
        shutil.copytree(sdk, os.path.join(dst, "source", "sdk"))


def build(scenario_path, out, spa):
    sc = load(scenario_path)
    if os.path.exists(out) and os.listdir(out) and not os.path.exists(os.path.join(out, STAMP)):
        die(f"refusing to clean {out}: not empty and carries no {STAMP} stamp")
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    open(os.path.join(out, STAMP), "w").close()
    origins = sc["origin"]
    host = HOST or (os.environ.get("PREVIEW_HOST_LIVE", "") if sc.get("live") else "") or "localhost"
    port = {o["id"]: PORT_BASE + n for n, o in enumerate(origins)}
    url = {i: f"http://{host}:{p}" for i, p in port.items()}
    reg = sc.get("registry")
    pin = None
    if reg:
        reg_peer = run([BIN, "registry", f"--identity-seed={reg['seed']}", "--peer-id"]).strip()
        reg_at = reg.get("served_by")
        if reg_at is None:
            port["registry"] = PORT_BASE + len(origins)
            url["registry"] = f"http://{host}:{port['registry']}"
            reg_at = "registry"
        pin = f"{reg_peer}@{url[reg_at]}"

    # Every origin's peer id first, from its seed alone — `--register-origin` and the
    # registry bindings need them before anything is published.
    peer = {}
    for o in origins:
        peer[o["id"]] = run([BIN, "registry", f"--identity-seed={o['seed']}", "--peer-id"]).strip()

    plan = {"name": sc["name"], "shape": sc.get("shape", ""), "about": sc.get("about", ""),
            "origins": [], "registry": None, "build_id": None, "host": host, "live": None}
    if sc.get("live"):
        lv = sc["live"]
        eng = lv.get("engines", ["firefox", "firefox"])
        plan["live"] = {"at": lv["at"], "url": None, "runs": [
            {"check": c, "spike": LIVE_CHECKS[c][0],
             "env": {**LIVE_CHECKS[c][1], "ENGINE_A": eng[0], "ENGINE_B": eng[1]}}
            for c in live_checks(lv)]}
    if os.path.isfile(os.path.join(spa, "index.html")):
        html = open(os.path.join(spa, "index.html")).read()
        mark = 'name="entity-build-id" content="'
        if mark in html:
            plan["build_id"] = html.split(mark, 1)[1].split('"', 1)[0]

    for o in origins:
        oid, root = o["id"], os.path.join(out, o["id"])
        os.makedirs(root)
        if o.get("spa", False):
            shutil.copytree(spa, root, dirs_exist_ok=True)
        args = [BIN, "publish", root, f"--identity-seed={o['seed']}"]
        args.append("--demo-sites" if o.get("sites", "demo") == "demo" else "--no-sites")
        o["apps"] = resolve_apps(o.get("apps", []))
        if o["apps"]:
            stage = os.path.join(out, ".apps", oid)
            slice_apps(stage, o["apps"])
            args.append(f"--ingest-apps={stage}")
        deployment = o.get("deployment", o.get("spa", False))
        if deployment:
            args.append("--deployment-config")
            if o.get("surface"):
                args.append(f"--surface={o['surface']}")
            if pin:
                args.append(f"--registry-pin={pin}")
            regs = o.get("register", [])
            others = [x["id"] for x in origins if x["id"] != oid] if "*" in regs else regs
            for r in others:
                args.append(f"--register-origin={peer[r]}@{url[r]}")
            for r in o.get("register_apps", []):
                args.append(f"--register-apps-origin={peer[r]}@{url[r]}")
            if o.get("set_home"):
                args.append("--set-home")
            # The link vocabulary's document carriers (B-134 inc. 2), spelled as
            # a link's query; `{peer:<origin-id>}` is that origin's peer id.
            def peers_in(v):
                return re.sub(r"\{peer:([a-z0-9_-]+)\}", lambda m: peer[m.group(1)], v)
            if o.get("startup"):
                args.append(f"--startup={peers_in(o['startup'])}")
            for name, steps in o.get("layouts", {}).items():
                args.append(f"--layout={name}={peers_in(steps)}")
        out_text = run(args)
        got = next((ln.split()[1] for ln in out_text.splitlines() if ln.startswith("  peer:")), None)
        if got != peer[oid]:
            die(f"origin {oid}: publish printed peer {got}, the seed derives {peer[oid]}")
        run([BIN, "publish", root, f"--identity-seed={o['seed']}", "--verify"])
        if o.get("builds_keep"):
            run([BIN, "builds", root, f"--keep={o['builds_keep']}"])
        plan["origins"].append({"id": oid, "port": port[oid], "url": url[oid], "peer": peer[oid],
                                "names": o.get("names", []), "spa": bool(o.get("spa")),
                                "deployment": bool(deployment), "apps": o.get("apps", []),
                                "builds": bool(o.get("builds_keep")),
                                "registered": (len(o.get("register", [])) and
                                (len(origins) - 1 if "*" in o.get("register", []) else
                                 len(o.get("register", [])))) + len(o.get("register_apps", [])),
                                "apps_only": len(o.get("register_apps", [])),
                                "pin": pin if deployment else None})
        print(f"  origin {oid:<12} {url[oid]:<24} peer {peer[oid][:16]}…")

    if plan["live"]:
        plan["live"]["url"] = url[plan["live"]["at"]]
    if reg:
        reg_dir = os.path.join(out, reg.get("served_by") or "registry")
        os.makedirs(reg_dir, exist_ok=True)
        binds = [f"--bind={n}={peer[o['id']]}@{url[o['id']]}" for o in origins for n in o.get("names", [])]
        run([BIN, "registry", reg_dir, f"--identity-seed={reg['seed']}",
             f"--ttl-days={reg.get('ttl_days', 30)}", *binds])
        run([BIN, "registry", reg_dir, f"--identity-seed={reg['seed']}", "--verify"])
        if reg.get("served_by") is None:
            plan["origins"].append({"id": "registry", "port": port["registry"], "url": url["registry"],
                                    "peer": reg_peer, "names": [], "spa": False, "deployment": False,
                                    "apps": [], "builds": False, "registered": 0, "pin": None})
        plan["registry"] = {"peer": reg_peer, "url": url[reg.get("served_by") or "registry"],
                            "dir": os.path.basename(reg_dir),
                            "names": [n for o in origins for n in o.get("names", [])]}
        print(f"  registry  {plan['registry']['url']:<24} peer {reg_peer[:16]}…  "
              f"{len(plan['registry']['names'])} name(s)")
    json.dump(plan, open(os.path.join(out, "preview.json"), "w"), indent=1)


def get(url):
    req = urllib.request.Request(url, headers={"Origin": "http://preview.invalid"})
    with urllib.request.urlopen(req, timeout=5) as r:
        return r.status, dict(r.headers), r.read()


def check(out):
    plan = json.load(open(os.path.join(out, "preview.json")))
    fails, inconclusive = [], []

    def expect(cond, what):
        print(f"    {'ok  ' if cond else 'FAIL'} {what}")
        if not cond:
            fails.append(what)

    for o in plan["origins"]:
        print(f"  {o['id']}  {o['url']}")
        try:
            # The control arm: the server answers at all. A rig that cannot reach its
            # own origin measured nothing, which is INCONCLUSIVE, not FAIL.
            urllib.request.urlopen(o["url"] + "/", timeout=5).close()
        except Exception as e:  # noqa: BLE001 — any failure to reach is the same fact
            if not getattr(e, "code", None):
                print(f"    ???  origin did not answer ({e})")
                inconclusive.append(f"{o['id']} did not answer")
                continue
        root = os.path.join(out, o["id"])
        if o["spa"]:
            st, _, body = get(o["url"] + "/")
            served = body.decode(errors="replace")
            expect(st == 200 and "entity-build-id" in served, "serves the app (/ is the shell)")
            if plan["build_id"]:
                expect(f'content="{plan["build_id"]}"' in served,
                       f"serves THIS build ({plan['build_id']}), not another one on the port")
        if o["deployment"]:
            try:
                st, hdr, body = get(o["url"] + "/entity-deployment.json")
                doc = json.loads(body)
            except Exception as e:  # noqa: BLE001
                expect(False, f"/entity-deployment.json readable ({e})")
                doc, hdr = {}, {}
            expect(bool(doc), "/entity-deployment.json served and parses")
            expect("Access-Control-Allow-Origin" in hdr, "/entity-deployment.json carries ACAO")
            if o["pin"]:
                p = doc.get("name_registry_pin") or {}
                expect(f"{p.get('peer_id')}@{p.get('origin')}" == o["pin"],
                       "seeds the registry pin this scenario declares")
            if o["registered"]:
                expect(len(doc.get("origins", {})) >= o["registered"],
                       f"registers the {o['registered']} other origin(s) declared")
            if o.get("apps_only"):
                expect(len(doc.get("apps_only", [])) == o["apps_only"],
                       f"lists {o['apps_only']} origin(s) for their apps only")
        if o["builds"]:
            try:
                st, _, body = get(o["url"] + "/builds.json")
                expect(st == 200 and json.loads(body).get("builds"), "/builds.json lists a rollback slot")
            except Exception as e:  # noqa: BLE001
                expect(False, f"/builds.json ({e})")
        if o["apps"]:
            cat = [os.path.relpath(os.path.join(d, f), root) for d, _, fs in os.walk(root)
                   for f in fs if f == "catalog.bin" and "app/application" in d]
            expect(len(cat) == 1, f"publishes one app catalog ({len(o['apps'])} app(s) declared)")
            if cat:
                try:
                    st, hdr, _ = get(o["url"] + "/" + cat[0])
                    expect(st == 200 and "Access-Control-Allow-Origin" in hdr,
                           "the app catalog is fetchable cross-origin")
                except Exception as e:  # noqa: BLE001
                    expect(False, f"the app catalog over HTTP ({e})")
    reg = plan.get("registry")
    if reg:
        print(f"    — {len(reg['names'])} name(s) bound: {', '.join(reg['names'])}")
        rdir = os.path.join(out, reg["dir"], reg["peer"])
        files = [os.path.relpath(os.path.join(d, f), os.path.join(out, reg["dir"]))
                 for d, _, fs in os.walk(rdir) for f in fs]
        expect(bool(files), "registry tree published")
        if files:
            try:
                st, hdr, _ = get(reg["url"] + "/" + files[0])
                expect(st == 200 and "Access-Control-Allow-Origin" in hdr,
                       "registry is fetchable cross-origin")
            except Exception as e:  # noqa: BLE001
                expect(False, f"registry over HTTP ({e})")

    name = plan["name"]
    if inconclusive:
        print(f">>  static {name}: INCONCLUSIVE ({'; '.join(inconclusive)})")
        return 2
    if fails:
        print(f">>  static {name}: FAIL ({len(fails)})")
        return 1
    print(f">>  static {name}: PASS")
    return 0


def port_free(p):
    with socket.socket() as s:
        return s.connect_ex(("127.0.0.1", p)) != 0


def serve(out):
    plan = json.load(open(os.path.join(out, "preview.json")))
    if os.path.exists(os.path.join(out, "static.rc")):
        os.remove(os.path.join(out, "static.rc"))
    held = [o["port"] for o in plan["origins"] if not port_free(o["port"])]
    if held:
        print(f">>  static {plan['name']}: INCONCLUSIVE (port(s) {held} already held — "
              f"`make preview-stop`, or PREVIEW_PORT_BASE=)")
        with open(os.path.join(out, "static.rc"), "w") as f:
            f.write("2\n")
        return 2
    procs = [subprocess.Popen([sys.executable, os.path.join(REPO, "tools", "cors-serve.py"),
                               os.path.join(out, o["id"]), str(o["port"])],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
             for o in plan["origins"]]
    deadline = time.time() + 10
    while time.time() < deadline and not all(not port_free(o["port"]) for o in plan["origins"]):
        time.sleep(0.2)
    print(f"\n=== preview {plan['name']} — {plan['shape']} ===")
    if plan["about"]:
        print(f"  {plan['about'].strip()}")
    print(f"  build {plan['build_id'] or '?'}")
    rc = check(out)
    print("\n  open:")
    for o in plan["origins"]:
        if o["spa"]:
            print(f"    {o['url']}/        ({o['id']})")
    # One machine-readable line for tools/preview/run.sh, which owns what happens next
    # (the live leg, stopping on EXIT=1). The servers stay up until the container stops.
    print(f"PREVIEW-STATIC-RC={rc}")
    sys.stdout.flush()
    # The same fact as a FILE on the shared mount — run.sh waits on this, never on
    # the container's log stream (journald returned nothing for a whole run, and a
    # reader of a stream that never arrives waits forever).
    with open(os.path.join(out, "static.rc"), "w") as f:
        f.write(f"{rc}\n")
    threading.Event().wait()


if __name__ == "__main__":
    if len(sys.argv) < 3:
        die(__doc__)
    verb = sys.argv[1]
    if verb == "build" and len(sys.argv) == 5:
        build(sys.argv[2], sys.argv[3], sys.argv[4])
    elif verb == "serve":
        sys.exit(serve(sys.argv[2]))
    elif verb == "check":
        sys.exit(check(sys.argv[2]))
    else:
        die(__doc__)
