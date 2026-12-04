#!/usr/bin/env bash
# Stand up the WHOLE naming chain locally: N published domains + one registry
# that names them, as static files. No live peer anywhere.
#
#   ./tools/local-federation.sh [OUT_DIR]        (default: dist-federation)
#
# NOT under `dist/`: `make wasm` runs trunk, which WIPES dist/. See the Makefile's
# `federation` target (audit F10) — publishing here and then building the app used
# to delete the federation silently.
#
# What it produces:
#
#   {OUT}/registry/{registry-peer}/…      the signed name→peer-id bindings
#   {OUT}/{slug}/{domain-peer}/…          each domain's own signed publish
#   {OUT}/MAPPING.txt                     name → peer-id → slug, and the pin
#
# A consumer needs exactly ONE string out of all this — the registry's peer-id.
# Everything else it learns. (For Ed25519 canonical form a peer-id EMBEDS its
# public key, so the peer-id IS the pin; there is no key to distribute.)
#
# EDIT THIS TABLE to change what gets seeded. Columns:
#   name                  the name a user types
#   slug                  the directory / site-id it publishes under
#   seed                  32-byte hex identity seed — STABLE, so the domain's
#                         peer-id (and therefore every binding to it) survives a
#                         republish. Generate real ones for a real deployment:
#                         `openssl rand -hex 32`. These are DEV seeds.
#   ingest                optional path to a content-team `render/` emit; empty
#                         publishes the bundled demo site set.
#   apps                  ⭐ optional COMMA-SEPARATED app ids to publish at this
#                         domain, sliced out of $APPS_DIST (B-76). Empty = this
#                         domain publishes no apps, which is a real deployment
#                         shape and the control arm for the demo.
#
# ⚠⚠ **GIVE EACH DOMAIN A DIFFERENT SUBSET, or the demo cannot show that the
# launcher merged anything.** Three domains listing the same app prove only
# that one catalog was read. The split below is the operator's own sentence —
# *"you want the editor apps, you go to the Foundation peer; the weather apps,
# ECDOS; art and game apps, another peer"* — so the grid it produces is the ask.
DOMAINS=(
  "entitychurch.org|foundation|a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1||wordsmith,slides,spreadsheets,code-editor"
  "protocol.entitychurch.org|protocol|a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2||weather,world-weather,radio,world-radio"
  "docs.entitychurch.org|docs|a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3||algo-art,sketch,pixel,tiling"
  "lab.entitychurch.org|lab|a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4||chess,checkers,solitaire,sudoku,odins-maze"
)
# Where the app corpus is sliced FROM. Empty = no domain publishes apps and the
# rig behaves exactly as it did before `B-76` (sites + a registry), which is
# what keeps this script runnable on a box that has no apps checkout.
#
#   APPS_DIST=~/path/to/entity-apps/dist ./tools/local-federation.sh
APPS_DIST="${APPS_DIST:-}"
# The registry's own identity. Deliberately NOT any domain's: a consumer pins a
# name-issuer and a content-publisher independently, and one key doing both jobs
# means trusting a name-issuer to also be the thing it names.
REGISTRY_SEED="b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0"
TTL_DAYS="${TTL_DAYS:-30}"
# Prefix put in front of each slug when publishing a domain's origin into its
# binding. Empty = the single-origin local shape (`/foundation`, `/protocol`, …),
# which is SAME-ORIGIN and therefore needs no CORS. A real deployment sets real
# hostnames — and then every fetch from one domain's app to another's content is
# CROSS-ORIGIN and the target MUST send `Access-Control-Allow-Origin`
# (RUNBOOK-CDN-BROWSER-DEPLOYMENT §2). You do not get to dodge both: same-origin
# instead has the mutable-endpoint cache-staleness problem (runbook §3).
ORIGIN_BASE="${ORIGIN_BASE:-}"

set -euo pipefail
OUT="${1:-dist-federation}"
BIN="${BIN:-cargo run --quiet --bin entity-browser --}"
MAP="$OUT/MAPPING.txt"
# A DEDICATED stamp, not the human-facing MAPPING.txt. Both would work as a
# marker until the day some other tool leaves a MAPPING.txt behind — or until a
# stale one survives a partial clean, which is exactly how the first version of
# this guard was fooled into authorizing a delete it should have refused.
STAMP="$OUT/.local-federation"

# Safety guard before the wholesale clean. This script `rm -rf`s its output dir,
# so it refuses one it did not make: absent, empty, or carrying our stamp.
# Learned the direct way — the make target first shipped reusing the Makefile's
# existing `OUT ?= dist/static-demo`, and cleaned another target's directory.
if [ -e "$OUT" ] && [ ! -f "$STAMP" ] && [ -n "$(ls -A "$OUT" 2>/dev/null)" ] \
   && [ -z "${KEEP_SPA:-}" ]; then
  echo "refusing to clean $OUT — it is not empty and carries no .local-federation" >&2
  echo "stamp, so this script did not produce it. Remove it yourself, or pick" >&2
  echo "another path: make federation FED_OUT=dist-somewhere-else" >&2
  exit 1
fi

# KEEP_SPA=1 — $OUT already holds an SPA and must NOT be wiped.
#
# ⚠ **The order is forced and it is the opposite of the intuitive one.** The SPA
# is built by trunk, trunk WIPES its dist dir, so the app has to be built FIRST
# and this script has to leave it alone — the same hazard `site-dist`'s header
# spells out ("reverse them and you ship a content-less shell") and the same
# answer. `make federation-app` is the target that gets this right; running this
# script by hand still wipes, which is what you want for a sites-only rig.
#
# It is safe to skip the wipe because every publish below cleans **per peer**
# (`run_projection`'s clean is a set of peer roots, not the out dir), so a
# re-run replaces each publisher's tree and touches nothing else.
if [ -n "${KEEP_SPA:-}" ]; then
  echo "=== KEEP_SPA: publishing INTO an existing $OUT (an SPA is already there) ==="
else
  rm -rf "$OUT"
fi
mkdir -p "$OUT"
: > "$STAMP"
: > "$MAP"

# THE PIN, ASKED FOR BEFORE THE REGISTRY EXISTS. A domain's
# `/entity-deployment.json` seeds `name_registry_pin` so a user who types nothing
# still resolves names — but the registry can only be emitted after the domains
# have peer-ids, so the pin has to be known first. `registry --peer-id` answers
# from the seed alone, using the same derivation the emit will use; the
# alternatives were publishing every domain twice or re-deriving the id in bash,
# and a second derivation of an identity is exactly the kind that drifts.
REGISTRY_PEER=$($BIN registry --identity-seed="$REGISTRY_SEED" --peer-id) || {
  echo "could not derive the registry peer-id from REGISTRY_SEED" >&2; exit 1; }
# Where the registry itself is served. Same shape as a domain's origin.
#
# **The `/` default is load-bearing and used to be missing.** With an empty
# ORIGIN_BASE the origins came out as bare slugs (`foundation`, `registry`),
# which a browser resolves RELATIVE TO THE CURRENT PATH — so an app served at
# `/foundation/` fetching origin `registry` asks for `/foundation/registry/…`
# and gets a 404 that reads like a withholding origin. `expand_origin` only
# treats a value as same-origin-relative when it starts with `/`; anything else
# is a concrete origin. The comment on ORIGIN_BASE above always said
# `/foundation`; the code said `foundation`, and nothing in a browser had ever
# consumed the same-origin shape to notice (the e2e sets an absolute base).
REGISTRY_ORIGIN="${ORIGIN_BASE:-/}registry"

# ── Slice a SUBSET dist out of $APPS_DIST ───────────────────────────────────
#
# `--ingest-apps=<dir>` takes a whole `entity-apps` dist, and the demo needs each
# domain to carry a DIFFERENT handful. There is no subset flag and there should
# not be: the publish tool knows nothing app-specific and consumes a finished
# directory (the Makefile's own `APPS_DIST` note), so slicing is the caller's job
# and this is the caller.
#
# Four things travel per app, and leaving any of them out fails LATER and
# further away:
#   {id}.html              the bundle
#   {id}.assets/           optional; 6 of 55 have one
#   source/{root}/{id}/     the manifest the §2 mint REFUSES without
#                          (`MintError::NoSourceDeclarations` — no invented
#                          version), tried over the publisher's own two roots
#   index.json             filtered to exactly these ids
#
# ⚠ `inline.sha256.json` / `lockdown.sha256.json` are deliberately NOT copied —
# a named search of `src/` and `tools/` finds zero readers, so copying them
# would be cargo-culting the publisher's layout.
slice_apps() {
  local src="$1" dst="$2" ids="$3"
  mkdir -p "$dst/source"
  local id root
  # The filtered catalog, built by the same `jq`-less route the rest of this
  # script uses (python3 is already a hard dependency via cors-serve.py).
  APPS_IDS="$ids" python3 -c '
import json, os, sys
src, dst = sys.argv[1], sys.argv[2]
want = [i for i in os.environ["APPS_IDS"].split(",") if i]
entries = json.load(open(os.path.join(src, "index.json")))
by_id = {e["id"]: e for e in entries}
missing = [i for i in want if i not in by_id]
if missing:
    sys.exit("slice_apps: not in %s/index.json: %s" % (src, ", ".join(missing)))
# Catalog order follows the REQUESTED order, not the source order, so a domain
# row reads the way the grid will.
json.dump([by_id[i] for i in want], open(os.path.join(dst, "index.json"), "w"), indent=1)
' "$src" "$dst" || return 1
  for id in ${ids//,/ }; do
    cp "$src/$id.html" "$dst/$id.html"
    [ -d "$src/$id.assets" ] && cp -r "$src/$id.assets" "$dst/"
    # The manifest root is the publisher's layout, so find it rather than
    # assuming: `apps` for most, `games` for the canvas ones.
    for root in apps games; do
      if [ -d "$src/source/$root/$id" ]; then
        mkdir -p "$dst/source/$root"
        cp -r "$src/source/$root/$id" "$dst/source/$root/"
      fi
    done
  done
  # The shared SDK every app's manifest lists — not per-app, and omitting it
  # makes the mint refuse files it can see declared and cannot find.
  [ -d "$src/source/sdk" ] && cp -r "$src/source/sdk" "$dst/source/"
  return 0
}

binds=()
registrations=()
echo "=== domains ==="
for row in "${DOMAINS[@]}"; do
  IFS='|' read -r name slug seed ingest apps <<<"$row"
  args=("$OUT/$slug" "--identity-seed=$seed")
  # ⭐ The apps axis, sliced per domain (`B-76`). Skipped entirely when this rig
  # was run without APPS_DIST, so the sites-and-registry behaviour is unchanged.
  if [ -n "$apps" ] && [ -n "$APPS_DIST" ]; then
    stage="$OUT/.slice/$slug"
    rm -rf "$stage"
    if ! slice_apps "$APPS_DIST" "$stage" "$apps"; then
      echo "could not slice apps for $name ($slug)" >&2; exit 1
    fi
    args+=("--ingest-apps=$stage")
  elif [ -n "$apps" ] && [ -z "$APPS_DIST" ]; then
    # D13: say that a declared column was dropped. Silence here is how an
    # operator reads an apps-less grid as a product defect.
    echo "  (no APPS_DIST — $slug's $(echo "$apps" | tr ',' '\n' | wc -l) app id(s) not published)"
  fi
  # Each domain ships a deployment config carrying the pin. All four carry the
  # SAME one, which is the point: the pin is keyed by registry peer-id, so four
  # sites seeding it converge on one rather than accumulating four.
  args+=("--deployment-config" "--registry-pin=$REGISTRY_PEER@$REGISTRY_ORIGIN")
  # The SITE arm — `publish` takes exactly one of --ingest / --demo-sites /
  # --no-sites and refuses silence, so the rig states which one it means. A
  # domain row with no ingest path publishes the bundled demo set ON PURPOSE:
  # that is what this local rig is for, and it is now said rather than inherited
  # from an absent flag.
  if [ -n "$ingest" ]; then
    args+=("--ingest=$ingest")
  else
    args+=("--demo-sites")
  fi
  # The publish prints its resolved peer-id; that id is what the registry binds
  # and what a consumer pins. Reading it back beats recomputing it here — one
  # source of truth for a derivation we would otherwise duplicate.
  out=$($BIN publish "${args[@]}" 2>&1) || { echo "$out" >&2; exit 1; }
  peer=$(printf '%s\n' "$out" | awk '/^  peer:/ {print $2}')
  if [ -z "$peer" ]; then
    echo "publish for $name ($slug) printed no peer-id:" >&2
    printf '%s\n' "$out" >&2
    exit 1
  fi
  printf '%-28s %-12s %s\n' "$name" "$slug" "$peer" | tee -a "$MAP"
  # NAME=PEER@ORIGIN — the binding carries an EXTENSION-NETWORK §6.5.3
  # `http-poll` transport profile, so a consumer that resolves this name learns
  # WHERE to fetch as well as WHO. Without the `@ORIGIN` half every origin has
  # to be pre-registered out of band and the registry buys you nothing
  # operationally. `ORIGIN_BASE` is empty here (one local origin, path-prefixed);
  # set it to the real scheme+host per domain for a cross-origin deployment.
  binds+=("--bind=$name=$peer@${ORIGIN_BASE:-/}$slug")
  # ⭐ `B-76`: the apex deployment registers every domain as an app publisher,
  # so one SPA lists four publishers' apps in one grid. A registration is a
  # ROUTING fact (where to fetch peer P's bytes) and grants nothing — the bytes
  # are still verified against the hash that named them and attributed to the
  # key that signed them.
  registrations+=("--register-origin=$peer@${ORIGIN_BASE:-/}$slug")
done

echo
echo "=== registry ==="
mkdir -p "$OUT/registry"
# ONE invocation — emitting twice would work (it is idempotent) but a second
# publish is a second chance for the two to disagree.
# `ISSUED_AT_MS` pins the clock so the emission is REPRODUCIBLE. `issued_at`
# rides every binding body, so it decides every binding hash and therefore the
# whole trie shape: unpinned, two runs over identical content produce different
# bytes, and a fixture cut from one of them can neither be regenerated nor
# checked. Unset ⇒ wall clock, which is right for a real deployment and wrong
# for a corpus other repos consume.
issued_at_args=()
[ -n "${ISSUED_AT_MS:-}" ] && issued_at_args=("--issued-at=$ISSUED_AT_MS")
reg_out=$($BIN registry "$OUT/registry" --identity-seed="$REGISTRY_SEED" \
  --ttl-days="$TTL_DAYS" "${issued_at_args[@]}" "${binds[@]}" 2>&1) || { echo "$reg_out" >&2; exit 1; }
printf '%s\n' "$reg_out"
# The emit prints the id it published under; the domains were seeded with the id
# `--peer-id` predicted. They come from the same derivation, so they cannot
# differ — but a silent disagreement here would seed every domain with a pin at
# a registry that does not exist, which resolves nothing and reads exactly like a
# withholding origin. Cheap to check, and the failure it catches is not.
EMITTED_PEER=$(printf '%s\n' "$reg_out" | awk '/registry peer:/ {print $3}')
if [ "$EMITTED_PEER" != "$REGISTRY_PEER" ]; then
  echo "the registry published under $EMITTED_PEER but the domains were seeded" >&2
  echo "with a pin at $REGISTRY_PEER — every name would resolve to nothing" >&2
  exit 1
fi

# ── The APEX — the one URL a person opens ───────────────────────────────────
#
# ⭐ `B-76`. Until this, the rig produced four domains and a registry and
# **nothing that loads them**: each domain's own `/entity-deployment.json` names
# only itself, so a visitor at `/foundation` sees one publisher's apps, which is
# exactly the single-publisher shape the fan-out exists to get past. The apex is
# a fifth publisher at the origin ROOT whose deployment config carries the pin
# AND a registration for every domain — so `http://host:PORT/?chrome=1` is a
# profile that lists four publishers' apps in one grid.
#
# ⚠ **A fifth identity, not one of the four re-publishing at the root.** The
# apex is a *deployer* role (it decides what this browser points at) and a
# domain is a *publisher* role; collapsing them would make the demo's own
# ownership story wrong, and the stakeholder model exists because four design
# threads drew that line four different ways.
#
# ⚠ **`--demo-sites`, not `--no-sites`**: a publish carrying no sites, apps or
# posts is refused as *nothing to publish*, correctly. The apex has a sites axis
# available for free, so it uses it rather than arguing with a good refusal.
APEX_SEED="c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0"
echo
echo "=== apex (the deployment a person loads) ==="
apex_out=$($BIN publish "$OUT" \
  --identity-seed="$APEX_SEED" \
  --demo-sites \
  --deployment-config \
  --surface=chrome \
  --registry-pin="$REGISTRY_PEER@$REGISTRY_ORIGIN" \
  "${registrations[@]}" 2>&1) || { echo "$apex_out" >&2; exit 1; }
# ⚠ ONE alternation, not three `p` commands: `sed -n '/a/p;/b/p'` prints a line
# once per matching command, so a `REGISTERED` line (which also contains
# "deployment config:") printed TWICE and read as a double emit.
printf '%s\n' "$apex_out" | sed -n -E '/(^  peer:|deployment config:)/p'
APEX_PEER=$(printf '%s\n' "$apex_out" | awk '/^  peer:/ {print $2}')
if [ -z "$APEX_PEER" ]; then
  echo "the apex publish printed no peer-id:" >&2; printf '%s\n' "$apex_out" >&2; exit 1
fi
# The whole point of the apex, checked rather than assumed: the document must
# name every domain. A registration silently dropped is a publisher whose apps
# simply never appear, with nothing in the grid saying so.
want_origins=$(( ${#DOMAINS[@]} + 1 ))
got_origins=$(python3 -c '
import json, sys
print(len(json.load(open(sys.argv[1])).get("origins", {})))
' "$OUT/entity-deployment.json")
if [ "$got_origins" != "$want_origins" ]; then
  echo "the apex config carries $got_origins origins, expected $want_origins" >&2
  echo "(${#DOMAINS[@]} domains + the apex itself) — a dropped registration is a" >&2
  echo "publisher whose apps never appear and nothing says why" >&2
  exit 1
fi
echo "  origins in the apex config: $got_origins (${#DOMAINS[@]} domains + itself)"

{
  echo
  echo "apex peer (the DEPLOYER — what a visitor's profile is configured by):"
  echo "  $APEX_PEER   at the origin root"
  echo
  echo "registry peer (THE PIN — the only thing a consumer holds a priori):"
  echo "  $REGISTRY_PEER"
  echo
  echo "each domain's /entity-deployment.json SEEDS that pin at $REGISTRY_ORIGIN,"
  echo "so a user who types nothing still resolves names. \`name pin\` overrides it."
  echo
  echo "resolution: name → registry's signed root → peer-id → THAT peer's signed root → page"
} | tee -a "$MAP"

# Prove what we just emitted rather than assuming it. `--verify` walks each
# signed root's closure and fails (exit 2) if the tree is not walkable — the
# failure mode where every pointer resolves and a pinned consumer still gets
# nothing.
echo
echo "=== verify ==="
fail=0
for row in "${DOMAINS[@]}"; do
  IFS='|' read -r name slug seed ingest apps <<<"$row"
  if $BIN publish "$OUT/$slug" --identity-seed="$seed" --verify >/dev/null 2>&1; then
    echo "  ok   $slug"
  else
    echo "  FAIL $slug"; fail=1
  fi
done
# THE REGISTRY TOO — it was missing here for four sessions (audit F1). It is the
# one tree the entire chain hangs from: a consumer pins this key and nothing
# else, so an unwalkable registry root means every name resolves to nothing while
# all four domains below it verify clean and the whole rig looks green.
#
# `registry --verify`, NOT `publish --verify`: the two verbs resolve different
# durable identities, so `publish` would look under the publisher peer-id for a
# tree the registry emit wrote under the registry one. It matters less here (the
# seed is explicit either way) than as the shape a reader copies. Verify-only —
# it returns before any emit. Measured: 13/13 pointers, signed root verifies,
# 0 missing from the closure.
if $BIN registry "$OUT/registry" --identity-seed="$REGISTRY_SEED" --verify >/dev/null 2>&1; then
  echo "  ok   registry"
else
  echo "  FAIL registry"; fail=1
fi
# ⭐ AND THE APEX, for the same reason the registry is here: it is now a
# publisher with a tree of its own, and the loop above enumerates `DOMAINS`.
# A verify keyed to a list rather than to the thing it is checking goes quiet
# the day something is added beside the list (`AP77`, one domain over).
if $BIN publish "$OUT" --identity-seed="$APEX_SEED" --verify >/dev/null 2>&1; then
  echo "  ok   apex"
else
  echo "  FAIL apex"; fail=1
fi
if [ "$fail" -ne 0 ]; then
  echo "verification failed — this tree is not safe to serve" >&2
  exit 2
fi

echo
echo "mapping written to $MAP"
# The apps estate, counted off the TREE rather than off the DOMAINS table — the
# table says what was asked for and the tree says what arrived, and the whole
# point of this rig is to tell those apart.
apps_total=$(find "$OUT" -path '*/app/application/releases/*/*.bin' 2>/dev/null | wc -l)
cats_total=$(find "$OUT" -path '*/app/application/catalog.bin' 2>/dev/null | wc -l)
echo
echo "apps published: $apps_total release(s) across $cats_total publisher catalog(s)"
if [ "$apps_total" -eq 0 ]; then
  echo "  (none — pass APPS_DIST=<entity-apps>/dist to slice the per-domain subsets)"
fi
echo
if [ -f "$OUT/index.html" ]; then
  echo "⭐ OPEN THIS — the apex, with the shell so the Apps window is reachable:"
  echo "    http://localhost:8099/?chrome=1"
  echo "  Apps window  → apps from $cats_total publishers in one grid"
  echo "  Registry Browser → the $REGISTRY_ORIGIN pin, resolving ${#DOMAINS[@]} names"
else
  echo "⚠ No SPA at $OUT/index.html, so there is nothing for a browser to load —"
  echo "  this is the static half only. \`make federation-app\` builds the app"
  echo "  into the tree FIRST and then publishes into it (trunk wipes its dist,"
  echo "  so that order is forced)."
fi
echo
echo "serve it (SAME-ORIGIN shape — one host, path-prefixed, no CORS needed):"
echo "  (cd $OUT && python3 -m http.server 8099)"
echo "    registry origin: http://localhost:8099/registry"
echo "    domain origins:  http://localhost:8099/{slug}"
echo
echo "serve it (CROSS-ORIGIN shape — what real domains are):"
echo "  ./tools/cors-serve.py $OUT 8099"
echo "    python3 -m http.server sends NO CORS headers, so a cross-origin fetch"
echo "    fails in a browser even though curl is happy. That is the gap"
echo "    RUNBOOK-CDN-BROWSER-DEPLOYMENT exists for."
