#!/usr/bin/env bash
# The host half of `make preview`: follow the preview container until its origins are
# checked, run the scenario's LIVE leg if it has one, print ONE verdict, and either
# leave everything up for a walk or (--exit) stop it all.
#
#   tools/preview/run.sh <scenario> [--exit]
#
# The live leg is the WebRTC rig the e2e-webrtc-* gates use (tools/e2e/webrtc-rung1),
# on its own slot (PREVIEW_RTC_SLOT, default 7) so it cannot take another seat's slot-0
# run down, pointed at the preview's origin (RIG_APP_EXTERNAL) with the host's short
# hostname aliased into both browsers (RTC_ADD_HOST). Two real browsers, a real
# signaling node, real RTCDataChannels — against the deployment the scenario declares.
#
# Verdict line, read it rather than `$?` (make exits 2 on ANY failure):
#   >>> preview <name>: PASS | FAIL (static …, live …) | INCONCLUSIVE (…)
set -uo pipefail
name="$1"; exit_after="${2:-}"
ctr="${PREVIEW_CTR:-ebr-preview}"
slot="${PREVIEW_RTC_SLOT:-7}"
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
out="$repo/${PREVIEW_OUT:-.preview/$ctr}"
plan="$out/$name/preview.json"
rig="$repo/tools/e2e/webrtc-rung1/rung1_repro.sh"
log="$out/$name.log"
# What the container itself wrote, on the shared mount. NOT `podman logs`: the
# container runs under `--rm`, so one that dies before its checks is gone with
# its log stream, and journald has handed back nothing for a whole run before
# (2026-11-12). See the Makefile's `preview` block.
clog="$out/$name.container.log"
mkdir -p "$out"

# 1. Wait for the static checks: `static.rc`, a file preview.py writes on the shared
#    mount. NOT the container's log stream — journald handed back nothing for a whole
#    run (2026-11-12), and a loop reading it waited forever. Bounded: PREVIEW_TIMEOUT.
rcfile="$out/$name/static.rc"
rm -f "$rcfile"
timeout="${PREVIEW_TIMEOUT:-900}"; waited=0
while [ ! -s "$rcfile" ]; do
  if ! podman container exists "$ctr"; then
    # Say WHY. The container is already removed, so this is the only copy.
    cp -f "$clog" "$log" 2>/dev/null && tail -n 25 "$log"
    echo ">>> preview $name: FAIL (the preview container stopped before its checks — $log)"
    exit 1
  fi
  if [ "$waited" -ge "$timeout" ]; then
    cp -f "$clog" "$log" 2>/dev/null
    echo ">>> preview $name: INCONCLUSIVE (no static verdict after ${timeout}s — $log)"
    podman rm -f "$ctr" >/dev/null 2>&1
    exit 2
  fi
  sleep 2; waited=$((waited + 2))
done
static_rc="$(cat "$rcfile")"
cp -f "$clog" "$log" 2>/dev/null
sed -n '/^  origin /,/^PREVIEW-STATIC-RC/p' "$log" | grep -v '^PREVIEW-STATIC-RC'

# 2. The live leg, if the scenario declares one: each check in order, each on a
#    fresh rig (teardown first, as every e2e-webrtc-* gate does), against the same
#    deployment. CHECK=<name> runs only that one. The last rig is left up for a walk.
live_rc=""; live_note=""; live_table=""
read_plan() { python3 -c "import json,sys; p=json.load(open('$plan')); l=p.get('live') or {}; print($1)"; }
if [ -n "$(read_plan "l.get('url','')")" ]; then
  url="$(read_plan "l['url']")"; host="$(read_plan "p['host']")"
  n="$(read_plan "len(l['runs'])")"
  only="${CHECK:-}"
  if [ -n "$only" ] && [ -z "$(read_plan "' '.join(r['check'] for r in l['runs'] if r['check']=='$only')")" ]; then
    echo ">>> preview $name: INCONCLUSIVE (CHECK=$only is not one of: $(read_plan "' '.join(r['check'] for r in l['runs'])"))"
    exit 2
  fi
  pass=0; fail=0; inc=0
  for i in $(seq 0 $((n - 1))); do
    check="$(read_plan "l['runs'][$i]['check']")"
    [ -n "$only" ] && [ "$check" != "$only" ] && continue
    spike="$(read_plan "l['runs'][$i]['spike']")"
    echo ""
    echo "=== live: $check — two browsers + a signaling node against $url (rig slot $slot) ==="
    RTC_SLOT="$slot" bash "$rig" teardown >/dev/null 2>&1
    ( eval "$(read_plan "' '.join(f'export {k}={v}' for k, v in l['runs'][$i]['env'].items())")"
      RTC_SLOT="$slot" RIG_APP_EXTERNAL="$url" RTC_ADD_HOST="$host" SPIKE="$spike" SPIKE_ARGS="" \
        bash "$rig" 2>&1 ) | tee -a "$log"
    rc="${PIPESTATUS[0]}"
    case "$rc" in 0) r=PASS; pass=$((pass + 1)) ;; 2) r=INCONCLUSIVE; inc=$((inc + 1)) ;; *) r=FAIL; fail=$((fail + 1)) ;; esac
    live_table="$live_table    live $(printf '%-15s' "$check") $r (rc=$rc)\n"
  done
  if [ "$inc" -gt 0 ] && [ "$fail" -eq 0 ]; then live_rc=2; elif [ "$fail" -gt 0 ]; then live_rc=1; else live_rc=0; fi
  total=$((pass + fail + inc))
  case "$live_rc" in 0) live_note="live PASS $pass/$total" ;; 2) live_note="live INCONCLUSIVE $pass/$total" ;; *) live_note="live FAIL $pass/$total" ;; esac
fi

# 3. One verdict.
case "$static_rc" in 0) static_note="static PASS" ;; 2) static_note="static INCONCLUSIVE" ;; *) static_note="static FAIL" ;; esac
notes="$static_note${live_note:+, $live_note}"
if [ "$static_rc" = 2 ] || [ "$live_rc" = 2 ]; then verdict="INCONCLUSIVE ($notes)"; rc=2
elif [ "$static_rc" != 0 ] || { [ -n "$live_rc" ] && [ "$live_rc" != 0 ]; }; then verdict="FAIL ($notes)"; rc=1
else verdict="PASS ($notes)"; rc=0
fi
echo ""
[ -n "$live_table" ] && printf "%b" "$live_table"
echo ">>> preview $name: $verdict"
echo "    log: $log"

if [ "$exit_after" = "--exit" ]; then
  podman rm -f "$ctr" >/dev/null 2>&1
  [ -n "$live_rc" ] && RTC_SLOT="$slot" bash "$rig" teardown >/dev/null 2>&1
  echo "    (EXIT=1: stopped)"
else
  echo "    stop: make preview-stop"
  if [ -n "$live_rc" ]; then
    node="$(grep -oE 'peer_id: +[1-9A-HJ-NP-Za-km-z]+' "/tmp/sig_repro-$slot.out" 2>/dev/null | tail -1 | awk '{print $2}')"
    ws="ws://$host:$((4071 + slot * 10))"
    echo "    signaling node (still up): $ws  peer ${node:-?}"
  fi
  # The walk: the same deployment, by hand. Origins come from preview.json, so this
  # prints what THIS scenario serves, not a fixed list.
  echo ""
  echo "=== use it yourself ==="
  python3 -c "
import json; p=json.load(open('$plan'))
for o in p['origins']:
    what = 'the app' if o['spa'] else ('the name registry' if o['id']=='registry' else 'content: ' + (', '.join(o['apps']) or 'sites'))
    print(f\"    {o['url']+'/':<30} {o['id']:<10} {what}\")
if p.get('registry'): print('    names in the registry: ' + ', '.join(p['registry']['names']))
"
  echo "    Use TWO separate browser profiles (or a normal + a private window, or another"
  echo "    device on this network) so each is its own peer. Open the app URL in both."
  if [ -n "$live_rc" ]; then
    echo "    In each one's Shell window:"
    echo "        connector add ${node:-<node-peer>} $ws preview"
    echo "        connector use ${node:-<node-peer>}"
    echo "    reload both, then in each Shell:   meet tag <any-word-you-both-type>"
    echo "    Each Shell then shows the other's peer id — open Chat, paste it, talk."
    echo "    Files, Apps, the Registry Browser and folder sharing work the same way between them."
  else
    echo "    This scenario has no live peers. For browser-to-browser (chat, sharing, sync):"
    echo "        make preview-stop && make preview SCENARIO=federated-live"
  fi
fi
exit "$rc"
