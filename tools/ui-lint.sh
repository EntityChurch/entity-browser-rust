#!/usr/bin/env bash
# ui-lint — the ratchet gate for the UI component standard (S8).
#
# "A standard without a gate is a suggestion" — the 2026-07-14 UI audit's
# core finding (AUDIT-UI-STANDARDIZATION-2026-07-14 §5.2): the S1–S8 standard
# existed, nothing failed a diff that violated it, so every window drifted.
# This script makes drift cost something. It counts, per file under src/shell/dom/
# and src/shell/views/:
#
#   atoms  — raw create_element("button"|"input"|"select"|"textarea");
#            build these via dom/components.rs (button/text_input/select).
#   styles — inline style STRING literals: `"style", "…"` / `"style", &format!`;
#            use the theme.rs tokens (BTN_*, INPUT, SP_*) instead.
#   hex    — hex colors not wrapped as `var(--token, #literal)`;
#            reference colors through theme tokens (REFERENCE-THEMING).
#
# The checked-in baseline (tools/ui-lint-baseline.txt) is the ratchet: the
# current counts must EQUAL it. Counts went UP → you hand-rolled an atom; use
# the components:: primitives. Counts went DOWN → good, you migrated; ratchet
# the baseline in the SAME commit:  ./tools/ui-lint.sh --update-baseline
#
# Allowlisted (the files that DEFINE the primitives/styles, so raw material
# is their job): dom/components.rs, dom/theme.rs, dom/style.rs, dom/util.rs,
# dom/content_site.rs (the site overlay's stylesheet lives there). Documented
# intentionally-raw uses elsewhere (QR black/white, knowledge-base syntax
# colors — REFERENCE-THEMING §8) are carried honestly in the baseline instead
# of exempting their whole files.
set -euo pipefail
cd "$(dirname "$0")/.."

BASELINE=tools/ui-lint-baseline.txt
# Files exempt from the raw-UI counts. The `src/shell/dom/*` entries are the atom /
# token / util definitions themselves — the place raw elements and literal
# colours are SUPPOSED to live. (`demo_content.rs` was exempt here by name — its
# colours are bundled demo CONTENT, data our `--site-*` tokens cannot reach — until
# P4 moved it to `src/domain/content_site/`, outside this scan, 2026-11-22.) Anything that
# renders through our own DOM does not belong in an exempt file.
ALLOW='^src/shell/dom/(components|theme|style|util|content_site)\.rs$'

# Occurrences of $1 (basic regex) in $2 — grep exits 1 on zero matches, which
# `set -e -o pipefail` would turn into a hard abort, so swallow that case.
count() {
    { grep -o "$1" <<<"$2" || true; } | wc -l
}

report() {
    find src/shell/dom src/shell/views -name '*.rs' | LC_ALL=C sort | while read -r f; do
        [[ "$f" =~ $ALLOW ]] && continue
        # Flatten so multi-line calls (rustfmt splits args) still match.
        flat=$(tr '\n' ' ' <"$f")
        atoms=$(count 'create_element("\(button\|input\|select\|textarea\)"' "$flat")
        styles=$(count '"style",[[:space:]]*[&"]' "$flat")
        hex_all=$(count '#[0-9a-fA-F]\{3,8\}' "$flat")
        hex_ok=$(count 'var(--[a-zA-Z0-9_-]*,[[:space:]]*#[0-9a-fA-F]\{3,8\}' "$flat")
        hex=$((hex_all - hex_ok))
        if ((atoms + styles + hex > 0)); then
            printf '%s atoms=%d styles=%d hex=%d\n' "$f" "$atoms" "$styles" "$hex"
        fi
    done
}

if [[ "${1:-}" == "--update-baseline" ]]; then
    report >"$BASELINE"
    echo "ui-lint: baseline updated ($BASELINE)"
    exit 0
fi

if [[ ! -f "$BASELINE" ]]; then
    echo "ui-lint: FAIL — no baseline; generate it: ./tools/ui-lint.sh --update-baseline" >&2
    exit 1
fi

# ⭐ The file listing is drawn in ONE place (`components::file_list` /
# `file_row` / `file_crumbs`). Its classes anywhere else are a second listing
# being hand-built — four surfaces once drew files four ways (operator,
# 2026-11-30). A hard rule, not a count: there is no baseline to ratchet.
listing=$(grep -rnE '"fm-(list|name|name-text|detail|actions|crumbs|crumb-here|crumb-sep)"' src/shell/dom src/shell/views --include='*.rs' \
    | grep -vE '^src/shell/dom/(components|style)\.rs:' || true)
if [[ -n "$listing" ]]; then
    echo "$listing" >&2
    echo "ui-lint: FAIL — a file listing built outside components::file_list (above). List files through it." >&2
    exit 1
fi

# ⭐ S9 (`B-239`): a table is `components::table` or `components::file_list`,
# the two that answer a narrow window. A hand-built `<table>` was how three
# windows missed the fix that every other table got (operator, 2026-12-01:
# fix it once, in the component). A hard rule.
tables=$(grep -rnE 'create_element(_with_class)?\("table"|<table' src/shell/dom src/shell/views --include='*.rs' \
    | grep -vE '^src/shell/dom/(components|content_site)\.rs:' | grep -v 'eb-table' || true)
if [[ -n "$tables" ]]; then
    echo "$tables" >&2
    echo "ui-lint: FAIL — a table built outside components::table / file_list (above). S9: the component answers narrow; a hand-built table does not." >&2
    exit 1
fi

# ⭐ Focus and scrolling go through `util` (`focus_in_place`, `reveal`,
# `refocus_when_attached`, `focus_once_per_window`). A plain `focus()` and
# `autofocus` scroll every ancestor to the element, and `scroll_into_view()` jumps:
# a rebuild putting focus back pulled the whole column 2850px to a search box the
# person had scrolled away from (B-237, operator 2026-12-01). A hard rule.
jumps=$(grep -rnE '\.focus\(\)|scroll_into_view\(\)|"autofocus"' src/shell/dom src/shell/views --include='*.rs' \
    | grep -vE '^src/shell/dom/util\.rs:' | grep -vE '\b(desk|d|here|self\.current\(\)|current\(\))\.focus\(\)' || true)
if [[ -n "$jumps" ]]; then
    echo "$jumps" >&2
    echo "ui-lint: FAIL — a scrolling focus()/scroll_into_view()/autofocus (above). Use util::focus_in_place or util::reveal." >&2
    exit 1
fi

current=$(report)
if ! diff_out=$(diff -u "$BASELINE" <(printf '%s\n' "$current")); then
    echo "$diff_out" >&2
    cat >&2 <<'EOF'
ui-lint: FAIL — raw-UI counts diverged from the baseline (above: -baseline / +current).
  Counts UP:   don't hand-roll atoms/styles — use dom/components.rs (button,
               text_input, select, field) and dom/theme.rs tokens.
  Counts DOWN: you migrated a surface — ratchet the baseline in this commit:
               ./tools/ui-lint.sh --update-baseline
EOF
    exit 1
fi

total=$(awk '{a+=substr($2,7); s+=substr($3,8); h+=substr($4,5)} END {printf "atoms=%d styles=%d hex=%d", a, s, h}' "$BASELINE")
echo "ui-lint: OK — matches baseline ($total across $(wc -l <"$BASELINE") files)"
