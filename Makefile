# Entity Browser — build targets
#
# Active deployments:
#   make wasm         — browser build (DOM), debug
#   make tauri-run    — desktop build (DOM in WebView + native backend peer)
#
# Release paths (see docs/RELEASE-READINESS.md):
#   make dist          — SHIPPABLE installers for this host → artifacts/
#                        (linux: .deb + .rpm + .AppImage · macOS: .dmg ·
#                        windows: .msi + .exe). ADR-0023 Mode 1.
#   make dist-web      — the browser SPA as a release tarball → artifacts/
#   make dist-native   — the same, on the host toolchain (= NATIVE=1). The ONLY
#                        path on macOS/Windows (Tauri's bundler needs the host).
#   make wasm-release  — size-optimized browser SPA → dist/ (unpackaged)
#   make site …        — emit sites/apps content alongside the SPA (CDN deploy)
#   make tauri-bundle  — content-baked desktop app (sites+apps embedded, offline)
#   make appimage      — portable RELEASE .AppImage (also emitted by `dist`)
#   NOTE: `make tauri` / `tauri-run` still produce a DEBUG test binary, not an
#         installer. `dist` is the release path — it builds --release AND
#         packages. Cutting a release is `git tag vN` on green master
#         (ADR-0015); the platform matrix lives in the tag workflow, NOT here.

#
# === make + podman build convention ===========================================
# A bare machine needs ONLY `make` and `podman` (no rust/cargo/trunk on host).
# The real deliverable is the browser build: `make wasm` (debug) /
# `make wasm-release`. Both run Trunk INSIDE the toolchain container defined by
# the Dockerfile. The PARENT meta dir is bind-mounted at $(CONTAINER_SRC_ROOT) so
# the sibling `../entity-core-rust` workspace path-deps resolve, with workdir set
# to this repo. A persistent cargo registry cache volume makes rebuilds fast.
#
#   make image        — build the toolchain image (rust 1.94.1 + wasm32 + trunk)
#   make build        — alias for `make wasm` (the conventional bare-box entry)
#   make wasm         — debug browser build -> dist/   (in container)
#   make wasm-release — size-optimized release build -> dist/  (in container)
#   make test / lint  — native unit + peer-integration tests / clippy (in container)
#   make site*     — pure-cargo publish targets (in container)
#
# Host-only targets (NOT part of the bare-box gate, and depend on host services
# or an attached display): the `tools/cors-serve.py` serve steps (serve /
# build-serve / site-serve), `e2e-worker` (external Selenium on :4444), and
# `tauri-run` (needs a desktop session). `make native` is a deprecation stub.
IMAGE       := entity-browser-rust-build
PARENT      := $(shell dirname $(CURDIR))
# Where PARENT is mounted inside every container (meta `-09-c` MF-09c-2): ONE variable, so a
# repeat build can run at another in-container path and show whether a path leaks into its output.
CONTAINER_SRC_ROOT ?= /src/entity-systems
# ...and so the root must not reach the output (`B-347`): our sibling path deps compile with absolute paths, which
# land in panic locations and debug info, so two roots made two builds. Every wasm compile remaps the root to one
# fixed name. ⛔ Through cargo's per-target variable, NOT `RUSTFLAGS`: cargo MERGES this one with
# `.cargo/config.toml`'s `[target.wasm32-unknown-unknown] rustflags` (measured), and `RUSTFLAGS` would REPLACE
# them — the 2 MB stack would silently go. Native builds are not remapped (not measured across roots).
CONTAINER_SRC_REMAP := /entity-systems
WASM_REMAP_RUN_ENV = -e CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS=--remap-path-prefix=$(CONTAINER_SRC_ROOT)=$(CONTAINER_SRC_REMAP)
CARGO_CACHE := $(HOME)/.cache/cargo-entity-browser
# Trunk downloads its own version-matched wasm-bindgen-cli into its tool cache
# (`/root/.cache/trunk` in the image). Without persisting it, every `podman run
# --rm` starts cold and re-downloads + re-installs wasm-bindgen — the dominant
# "why is it doing this AGAIN" cost. Persist it like the cargo registry so the
# download happens once. (wasm-opt is baked into the image, not downloaded.)
TRUNK_CACHE := $(HOME)/.cache/cargo-entity-browser-trunk

# Durable publisher identity dir (gitignored). The publish flow loads-or-generates
# `{ENTITY_DATA_DIR}/publish/keypair` so every publish lands under ONE stable
# peer-id (the peer-id is the site address — it must not drift per run). The
# containerized `site` target runs `podman run --rm`, so `~/.entity` inside the
# container is ephemeral and the key would regenerate every run — we point
# ENTITY_DATA_DIR at this repo-local dir (which rides the existing parent mount) so
# the identity persists. `site-serve` (host) uses the same dir, so both modes
# publish under the same identity. Override per-machine with PUBLISH_DATA_DIR=…
PUBLISH_DATA_DIR ?= .entity-publish

# Output isolation — so two builds can run AT THE SAME TIME against the same
# source without clobbering each other. `DIST` = trunk's WASM output dir;
# `TARGET_DIR` = cargo's build dir. Both default to the canonical locations,
# so every existing target behaves exactly as before. The `publish-*` family
# overrides them (target-specific vars below) to `dist-publish`/`target-publish`,
# which is what lets `make tauri-run` and `make site-serve` run concurrently.
# The cargo registry + trunk tool caches stay SHARED (cargo/trunk lock them
# safely, and they're read-mostly once warm), so deps are not REDOWNLOADED.
# ⚠ They ARE recompiled: the registry holds sources, not artifacts, so a separate
# TARGET_DIR is a whole second dependency graph (target-publish measured 4.7 G,
# 2026-11-12, B-132) and a cold build after every sibling-kernel change. Isolation
# buys concurrency, and that is its price.
DIST       ?= dist
TARGET_DIR ?= target

# ============================================================================
# Podman resource caps — entity-systems standard (docs/RELEASE-READINESS.md §4).
# Per-container ceilings so a build/run can't take the host
# down. Tune the COMMITTED defaults for THIS project; override per-machine
# WITHOUT editing this file via env vars or an untracked caps.local.mk.
#
#   Precedence (highest first):  env var  >  caps.local.mk  >  defaults below
#   CAP_SWAP == CAP_MEM  =>  zero swap: container is OOM-killed cleanly at the
#   cap instead of thrashing the host into a freeze.
# ============================================================================
-include caps.local.mk          # untracked per-machine overrides (gitignored)

# COMMITTED default sized from this repo's measured peak + headroom. The
# heaviest target is `make test` (595 native unit + 17 peer-integration + the
# other integration suites, compiling + linking the full sibling workspace):
# measured cold worst-case peak ~3.5 GiB at full --cpus=12 (see
# docs/RELEASE-READINESS.md §4). wasm-release peaks lower (~1.9 GiB). 6g leaves room for
# more-core machines + ongoing test growth while staying a hard protective
# ceiling. A smaller machine lowers this via caps.local.mk (§4a).
# ⚠ Raise it WITH CAP_CPUS: cargo's link jobs follow the CPU quota at ~0.5 GiB
# each, so CAP_CPUS=24 in 6g SIGKILLs `ld` or hangs (B-329; 24 runs clean in 16g).
CAP_MEM           ?= 6g         # hard memory ceiling per container
CAP_SWAP          ?= $(CAP_MEM) # keep == CAP_MEM (no swap); raise only deliberately
CAP_PIDS          ?= 4096       # max procs/threads (RUN only) — stops fork bombs
CAP_CPUS          ?= 6          # CPU cores at runtime (RUN only; fractional ok)
CAP_CGROUP_PARENT ?=            # optional host slice to nest under, e.g. dev-heavy.slice

_cap_cgp := $(if $(strip $(CAP_CGROUP_PARENT)),--cgroup-parent=$(CAP_CGROUP_PARENT),)

# podman BUILD accepts --memory/--memory-swap/--cgroup-parent (NOT --cpus/--pids-limit)
PODMAN_BUILD_CAPS := --memory=$(CAP_MEM) --memory-swap=$(CAP_SWAP) $(_cap_cgp)
# podman RUN accepts the full set
PODMAN_RUN_CAPS   := --memory=$(CAP_MEM) --memory-swap=$(CAP_SWAP) \
                     --pids-limit=$(CAP_PIDS) --cpus=$(CAP_CPUS) $(_cap_cgp)

# ---------------------------------------------------------------------------
# SELinux: we neither RELABEL the shared tree nor DEPEND on its label.
#
# Our bind mount is the SHARED PARENT (`$(PARENT)`, the directory this repo sits in), because
# sibling path-deps resolve through it. At least one sibling repo's container
# mounts the SAME parent with a private-relabel option, which stamps its own MCS
# categories (`s0:cNNN,cMMM`) across the whole tree mid-run. A container whose
# categories do not match then gets EPERM on every file — measured as a mass e2e
# failure whose every message blamed `:8092`, because the server could not READ
# `dist/` and reported that as a port conflict.
#
# This was previously mitigated with `:z` on our own mounts, which "fixed" it by
# relabelling the shared tree back to `s0` on every single `make` invocation —
# i.e. by joining a relabel war whose loser is whichever seat ran least recently,
# and paying a recursive relabel of the whole parent per container start.
#
# `--security-opt label=disable` runs our container unconfined w.r.t. SELinux, so
# it reads the tree at ANY label, and dropping `:z` means we stop stamping the
# other seat's tree. Cooperative in both directions, and entirely inside our repo.
#
# Falsified both ways, 2026-09-03, by stealing the label with
# `chcon -R -l s0:c111,c222 ./tools` and reading a file back in the image:
#   without the flag → `ls: cannot access 'tools/ui-lint.sh': Permission denied`
#   with    the flag → readable
# The security delta is ~nil: these are ROOTLESS containers already running with
# the invoking user's uid and an explicit bind mount of the tree they build.
#
# `RUN_GUI` has carried this flag since the Wayland work for an unrelated reason
# (the compositor socket); it keeps it, and loses its `:z` for the reason above.
PODMAN_LABEL_OPT := --security-opt label=disable

.PHONY: image build help fmt fmt-check check clean test-tauri test-tauri-one lint-tauri test-core-pin clippy-core-pin domain-build

# ============================================================================
# ADR-0019 native opt-in — `NATIVE=1` binds a release recipe to the HOST
# toolchain instead of the container. It is a RUNNER, not a different verb:
# `make dist-native` is exactly `make dist NATIVE=1`, same recipe.
#
# Only the `dist*` family honors it; everything else stays container-only,
# because on Linux the container IS the reproducible answer. The reason the
# switch has to exist at all is macOS and Windows: Tauri's bundler shells out
# to the host's own packaging tools (`hdiutil`/`codesign` for .dmg, WiX/NSIS
# for .msi), so a .dmg can only be built ON macOS and a .msi ON Windows. No
# Linux container can produce them — on those two platforms the native runner
# is the ONLY path, not a convenience.
NATIVE ?=
ifeq ($(NATIVE),1)
DIST_IMAGE_DEP :=
DIST_RUN = CARGO_TARGET_DIR=$(CARGO_TARGET) sh -c '$(1)'
else
DIST_IMAGE_DEP := image
DIST_RUN = $(call RUN,$(1))
endif

# ============================================================================
# CORE_RUST_REF — PIN THE KERNEL HALF OF THE PAIR, BY CONSTRUCTION.
#
# A build of this crate is a PAIR: our commit plus whatever `entity-core-rust`
# happens to be on disk, linked by thirty-three path deps with no cross-repo
# lockfile between them. `tools/build-pair.sh` made that pair observable and
# refusable. This makes it CHOOSABLE.
#
# `tools/core-pin.sh --ensure` exports the named commit with `git archive` into
# `~/.cache/entity-browser-core-pin/<sha>/` (outside the tree — see core-pin.sh), and the mount below overlays it onto the
# sibling path INSIDE the container — so Cargo resolves the paths it always did
# and finds the pinned bytes there. Nothing in `Cargo.toml` changes, nothing is
# symlinked, and the sibling's git is never written to.
#
# ⭐ **THE DEFAULT IS THE COMMITTED PIN, `tools/core-rust.pin` (the operator, 2026-12-14 (c)).** It used to
# be the live sibling, on the reasoning *"always-live means always-latest; a pin you must remember to move
# goes stale."* What live actually cost, measured in one session: lint red twice on a core-rust commit that
# changed nothing of ours, a whole prior session pinned by hand because their checkout was mid-edit, the
# operator asked to `git fetch` for us, and 30 GB of `target-pin-<sha>` per hand pin. So the pair is now
# a commit of OURS, moved on purpose: `make core-bump` (session start, and after every landing in their
# tree), which shows what moved and rewrites the file; every pinned build says how far the pin trails
# their `dev`, so it is never stale silently. `CORE_RUST_REF=<ref>` still pins one invocation to another
# commit (its own target dir, as before); `CORE_RUST_REF=live` builds whatever is on disk next door, in
# `target-live/`.
#
# **NATIVE=1 CANNOT HONOUR A PIN AND MUST SAY SO.** The native runner does not
# go through a container, so there is no mount to overlay and the build would
# read the live checkout while the operator believed it was pinned. A guard that
# silently does not apply is worse than no guard — it reads as covered. Refuse.
#
# `$(shell)` captures stdout only, so `core-pin.sh`'s diagnostics reach the
# terminal; an empty result means it refused, and that MUST be fatal here rather
# than falling through to an unpinned build with a pin on the command line.
CORE_RUST_PIN_FILE := tools/core-rust.pin
CORE_PIN_DEFAULT :=
ifeq ($(origin CORE_RUST_REF),undefined)
ifeq ($(NATIVE),1)
$(warning NATIVE=1 builds the LIVE entity-core-rust checkout, not $(CORE_RUST_PIN_FILE) — there is no container mount to pin on the host)
else ifeq ($(filter core-bump,$(MAKECMDGOALS)),)
CORE_RUST_REF := $(strip $(shell cat $(CORE_RUST_PIN_FILE) 2>/dev/null))
CORE_PIN_DEFAULT := 1
endif
endif
ifeq ($(CORE_RUST_REF),live)
override CORE_RUST_REF :=
endif
CORE_RUST_REF ?=
# CORE_RUST_PATCH — OUR patch to THEIR `bindings/`, compiled without writing to
# their tree. `tools/core-pin.sh`'s header carries the whole rationale; the two
# load-bearing facts here are that it REQUIRES a ref (a patch needs a base) and
# that it changes the pin's identity, so `CORE_PIN_SHA` below is a `(commit,
# patch)` pair and not a commit. Exported so the `$(shell)` call sees it even
# when it is set in a file rather than on the command line.
CORE_RUST_PATCH ?=
export CORE_RUST_PATCH
CORE_PIN_MOUNT :=
CORE_PIN_ENV :=
CORE_PIN_SUFFIX :=
ifeq ($(CORE_RUST_REF),)
ifneq ($(CORE_RUST_PATCH),)
$(error CORE_RUST_PATCH=$(CORE_RUST_PATCH) needs CORE_RUST_REF — a patch has to have a base commit, and "whatever is checked out next door" is not one)
endif
endif
ifneq ($(CORE_RUST_REF),)
ifeq ($(NATIVE),1)
$(error CORE_RUST_REF=$(CORE_RUST_REF) cannot be honoured with NATIVE=1 — the native runner builds on the host, where there is no container mount to pin. Drop NATIVE=1 to pin, or drop CORE_RUST_REF to build against the checkout on disk)
endif
# ONE call, not two. The pin directory is NAMED by the resolved commit, so the
# sha is `$(notdir)` of the path — asking `--resolve` separately would be a
# second expression of the same resolution (C15) and, on a bad ref, would print
# the refusal twice.
CORE_PIN_DIR := $(shell CORE_RUST_REF=$(CORE_RUST_REF) CORE_PIN_DEFAULT=$(CORE_PIN_DEFAULT) ./tools/core-pin.sh --ensure)
ifeq ($(CORE_PIN_DIR),)
$(error core-pin refused CORE_RUST_REF=$(CORE_RUST_REF) — see the message above)
endif
CORE_PIN_SHA := $(notdir $(CORE_PIN_DIR))
# A PINNED BUILD GETS ITS OWN CARGO TARGET DIR, AND THIS IS A CORRECTNESS FIX,
# NOT TIDINESS — it was measured, not reasoned about.
#
# `git archive` stamps every extracted file with the COMMIT's date, so pinning to
# an older commit produces sources OLDER than build artifacts already sitting in
# `target/` from a live build. Cargo fingerprints path deps by mtime: it would
# compare an old source against a newer artifact, conclude "fresh", and relink
# the artifact it built from the LIVE tree — silently serving exactly the bytes
# the pin exists to exclude. Measured on this box: the pinned export of `e6213f1`
# carries mtime 14:04 (its commit time) while the live working copy of the same
# file reads 13:59.
#
# The mirrored hazard rules out the obvious cheap fix: `touch`ing the export to
# "now" makes pin→live wrong instead of live→pin, because the live tree's own
# mtimes are whenever the other seat last wrote them. Only separate target dirs
# make the two builds independent of each other's clocks.
# The tag is `<sha7>` or `<sha7>+p<patch7>`, derived from the directory name in
# ONE shell call (the name IS the identity — see the C15 note above). The patch
# half must survive into the suffix: a patched build sharing `target-pin-<sha7>`
# with the unpatched commit is the same mtime-vs-artifact hazard this block
# exists for, one level up.
CORE_PIN_TAG := $(shell printf '%s' '$(CORE_PIN_SHA)' | awk -F+ '{printf "%s", substr($$1,1,7); if (NF>1) printf "+%s", substr($$2,1,8)}')
# ⭐ EXCEPT the committed pin, unpatched: it builds in the plain `target/`, ONE dir however often it moves.
# The hazard above is closed differently there — `core-pin.sh` stamps the export's files NOW whenever the
# committed pin changes (`claim_default`), so every source is newer than every artifact in that dir and
# cargo rebuilds. The live sibling, the only other writer that dir ever had, now builds in `target-live/`.
ifeq ($(CORE_PIN_DEFAULT),1)
ifeq ($(CORE_RUST_PATCH),)
CORE_PIN_SUFFIX :=
else
CORE_PIN_SUFFIX := -pin-$(CORE_PIN_TAG)
endif
else
CORE_PIN_SUFFIX := -pin-$(CORE_PIN_TAG)
endif
# `:ro` is a real guarantee, not decoration: the pinned kernel is an artifact of
# a commit and nothing in a build has any business writing into it. Our own
# CARGO_TARGET_DIR is elsewhere, so cargo never wants to.
CORE_PIN_MOUNT := -v $(CORE_PIN_DIR):$(CONTAINER_SRC_ROOT)/entity-core-rust:ro
# Carried INTO the container because `build-stamp.sh` runs in there and reads the
# pair through `build-pair.sh`, which would otherwise `rev-parse` an export that
# has no `.git` and stamp `unknown` — weaker provenance from the stronger build.
CORE_PIN_ENV := -e ENTITY_CORE_PIN=$(CORE_PIN_SHA)
export ENTITY_CORE_PIN := $(CORE_PIN_SHA)
else ifneq ($(NATIVE),1)
# The live sibling (`CORE_RUST_REF=live`): its own build dir, so it and the committed pin never share
# artifacts across each other's clocks.
CORE_PIN_SUFFIX := -live
endif

# Cargo's build dir for the CURRENT invocation, pin-scoped when a pin is active.
# RECURSIVE (`=`, not `:=`) on purpose: `TARGET_DIR` is overridden per-target
# (`site-serve`) and per-recursive-make (`site-dist`), and the suffix has to be
# applied at USE time so every one of those variants gets its own pinned dir
# rather than the parse-time value being baked in.
CARGO_TARGET = $(TARGET_DIR)$(CORE_PIN_SUFFIX)

# The desktop binary THIS invocation builds. `cd src-tauri && cargo build` runs
# under the same relative CARGO_TARGET_DIR, so a pinned build lands in
# `src-tauri/target-pin-<sha7>/`, not `src-tauri/target/`. Every launcher and the
# e2e's Tauri phases read it from here. Before 2026-11-19 (f) each spelled
# `./src-tauri/target/debug/…`, so under CORE_RUST_REF they all ran whatever
# UNPINNED build was last made (measured: an 11-16 binary beside a fresh pin).
TAURI_BIN = ./src-tauri/$(CARGO_TARGET)/debug/entity-browser-tauri

.PHONY: core-pin core-bump core-pin-clean core-pin-clean-builds prune-incremental prune-superseded reclaim
core-pin:
	@./tools/core-pin.sh

# Move tools/core-rust.pin to core-rust's `dev` (or BUMP_TO=<ref>): fetch into our mirror, show what moved,
# rewrite the file. Session start and after every landing in their tree; then the gates, then commit it.
core-bump:
	@BUMP_TO=$(BUMP_TO) ./tools/core-pin.sh --bump

core-pin-clean:
	@./tools/core-pin.sh --prune

# The EXPENSIVE half of core-pin-clean. Every pin gets its own cargo target root
# ($(CARGO_TARGET) above), and nothing ever collected the retired ones: 13 of
# them held 86 GB here on 2026-11-03 while `core-pin-clean` reported pins at
# ~13 MB apiece. DRY RUN by default; pass YES=1 to remove. Set CORE_RUST_REF to
# the pin your current measurements are quoted at or it keeps nothing.
core-pin-clean-builds:
	@./tools/core-pin.sh --prune-builds $(if $(YES),--yes,)

# Cargo's incremental caches, across this tree AND every git worktree beside it.
# PURE CACHE — cargo recreates them, `deps/` is untouched, and the only cost is
# that the next build of our own crates is non-incremental. 171 GB across four
# trees on 2026-11-03, 1,800 of 2,203 dirs cold for 14+ days. Growth is by
# feature-permutation × target × kernel pin, and nothing bounds it.
prune-incremental:
	@n=0; kb=0; \
	for d in $$(find "$(CURDIR)" $$(git worktree list --porcelain | awk '/^worktree /{print $$2}' | grep -v "^$(CURDIR)$$") \
	           -maxdepth 4 -type d -name incremental 2>/dev/null); do \
	  s=$$(du -sk "$$d" | cut -f1); kb=$$((kb+s)); n=$$((n+1)); \
	  if [ -n "$(YES)" ]; then rm -rf "$$d"; fi; \
	done; \
	if [ -n "$(YES)" ]; then echo "prune-incremental: removed $$n dir(s), $$((kb/1024)) MB."; \
	else echo "prune-incremental: $$n dir(s), $$((kb/1024)) MB — DRY RUN. Re-run with YES=1."; fi

# Superseded artifact GENERATIONS in every `deps/` of this tree. A crate's hash
# changes with its dependency graph and the old copy stays beside the new one,
# never read again: 187 of 213 GB of `target/debug/deps` on 2026-12-09 (c), and
# the disk filled mid-gate. Keeps each stem's newest generation, which is what
# the next build reuses. DRY RUN without YES=1. `tools/prune-superseded.py`.
prune-superseded:
	@python3 tools/prune-superseded.py $(if $(YES),--yes,) "$(CURDIR)"

# All three at once, which is the shape a person actually wants. Still a dry run
# without YES=1, and it still keeps the pin CORE_RUST_REF names.
reclaim: prune-incremental prune-superseded core-pin-clean-builds

# === preview — ONE way to stand a whole deployment up, check it, and walk it (B-132) ===
#
#   make preview SCENARIO=federated          build the app, publish, serve, check, STAY UP
#   make preview SCENARIO=federated-live     + two real browsers and a signaling node (WebRTC)
#   make preview SCENARIO=one-domain EXIT=1  the same, then exit — a gate
#   make preview SCENARIO=full-flow          every live check, in order, on one deployment
#                CHECK=file                 … only that one of the scenario's checks
#   make preview-stop                        stop it
#   make preview-list                        the scenarios this tree carries
#
# A scenario (tools/preview/scenarios/*.toml) is ONE deployment shape — origins, a
# publisher per origin, sites, apps per origin, the registry and who serves it —
# realized only through the `entity-browser` CLI, as any deployer would. Each origin
# gets its own port from PREVIEW_PORT_BASE (8600), so cross-origin is real. One line
# carries the verdict: `>>> preview <name>: PASS | FAIL (n) | INCONCLUSIVE (why)` —
# read that line, not make's exit status (make exits 2 on any failure).
#
# ⛔ The preview container writes its whole output to
# `.preview/<ctr>/<scenario>.container.log` ON THE BIND MOUNT, not just to its log
# stream. `RUN` hardcodes `--rm`, so a container that dies before writing
# `static.rc` — a `publish` refusal, say — is REMOVED with its logs, and
# `podman logs` then has nothing to hand back: run.sh could only print "the
# preview container stopped before its checks" and the reason was gone. Measured
# 2026-11-21 on `federated-live` (a stale APPS_SRC dist; AUDIT-2026-11-21-a). It
# is also the second time this log stream has come back empty — journald handed
# back nothing for a whole run on 2026-11-12, which is what `--log-driver
# k8s-file` is for. A file on the mount depends on neither.
#
# The app is the RELEASE build (`wasm-release`, a 2 s no-op through the wasm-opt
# cache); PREVIEW_WASM=debug serves the debug build instead. Built into
# .preview/<container>/spa, so dist/ is untouched. APPS_SRC is mounted read-only only when it exists.
# The bundle must be NAMEABLE — made of the two commits on disk, neither dirty — or
# the preview refuses, as the e2e gates do (dist-pair-check --strict); a preview of
# bytes no commit reproduces is a walk nobody can repeat. DIST_PAIR_OK=1 waives it.
SCENARIO          ?=
PREVIEW_DIR       := .preview
PREVIEW_PORT_BASE ?= 8600
PREVIEW_WASM      ?= release
PREVIEW_CTR       := ebr-preview
# Everything one preview builds and serves lives under its CONTAINER's name, which
# _preview-scenario already requires to be unique among running previews. It was
# .preview/<scenario>, so a second preview of the same scenario on other ports
# rewrote the files the first one was serving, deployment document included
# (2026-11-12, B-132).
PREVIEW_OUT        = $(PREVIEW_DIR)/$(PREVIEW_CTR)
# A [live] scenario addresses its origins by this host's short hostname: the host
# resolves it to itself, and the rig's browsers reach it through --add-host (B-132).
PREVIEW_HOST_LIVE ?= $(shell hostname -s)
PREVIEW_HOST      ?=
PREVIEW_RTC_SLOT  ?= 7
CHECK             ?=
PREVIEW_SCENARIOS := $(basename $(notdir $(wildcard tools/preview/scenarios/*.toml)))
_preview_apps_mount = $(if $(wildcard $(APPS_SRC)/index.json),-v $(abspath $(APPS_SRC)):/apps:ro,)
.PHONY: preview preview-stop preview-list _preview-scenario
preview-list:
	@for s in $(PREVIEW_SCENARIOS); do printf '  %-16s %s\n' "$$s" "$$(sed -n 's/^about = "\(.*\)"/\1/p' tools/preview/scenarios/$$s.toml)"; done
_preview-scenario:
	@$(if $(filter $(SCENARIO),$(PREVIEW_SCENARIOS)),,echo "preview: SCENARIO= one of: $(PREVIEW_SCENARIOS)  (make preview-list)" >&2; exit 2)
	@! podman container exists $(PREVIEW_CTR) || { echo "preview: a preview is already running — make preview-stop" >&2; exit 2; }
preview: _preview-scenario
	@$(MAKE) --no-print-directory $(if $(filter debug,$(PREVIEW_WASM)),wasm,wasm-release) DIST=$(PREVIEW_OUT)/spa
	@./tools/dist-pair-check.sh $(PREVIEW_OUT)/spa --strict
	@$(call RUN,exec >$(PREVIEW_OUT)/$(SCENARIO).container.log 2>&1; cargo build --quiet --bin entity-browser && python3 tools/preview/preview.py build tools/preview/scenarios/$(SCENARIO).toml $(PREVIEW_OUT)/$(SCENARIO) $(PREVIEW_OUT)/spa && python3 tools/preview/preview.py serve $(PREVIEW_OUT)/$(SCENARIO),-d --log-driver k8s-file --name $(PREVIEW_CTR) --network host $(_preview_apps_mount) -e PREVIEW_PORT_BASE=$(PREVIEW_PORT_BASE) -e "PREVIEW_APPS_EXCLUDE=$(APPS_EXCLUDE)" -e PREVIEW_HOST_LIVE=$(PREVIEW_HOST_LIVE) $(if $(PREVIEW_HOST),-e PREVIEW_HOST=$(PREVIEW_HOST),)) >/dev/null
	@PREVIEW_CTR=$(PREVIEW_CTR) PREVIEW_OUT=$(PREVIEW_OUT) PREVIEW_RTC_SLOT=$(PREVIEW_RTC_SLOT) CHECK=$(CHECK) ./tools/preview/run.sh $(SCENARIO) $(if $(EXIT),--exit,)
preview-stop:
	@podman rm -f $(PREVIEW_CTR) >/dev/null 2>&1 && echo "preview: stopped" || echo "preview: none running"
	@RTC_SLOT=$(PREVIEW_RTC_SLOT) bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 && echo "preview: live rig (slot $(PREVIEW_RTC_SLOT)) torn down" || true

# Run leftovers: our stale serve containers, host http servers, and dist-* dirs from
# hand runs. DRY RUN by default — it prints every item, one per line, and changes
# nothing; YES=1 removes exactly those items. MIN_AGE_H (default 24) keeps anything
# younger off the list. tools/tidy.sh says what each kind is bounded by.
tidy:
	@./tools/tidy.sh $(if $(YES),--yes,)

.DEFAULT_GOAL := help

# ADR-0019 Tier-1 verbs: help build test lint fmt check clean. `build` (alias of
# `wasm`), `test`, `lint` already exist below; help/fmt/check/clean are added
# here. Every recipe runs inside the toolchain image (host needs only make+podman).
help:
	@echo "entity-browser-rust — make + podman (host needs only make + podman)"
	@echo
	@echo "  build      WASM debug build → dist/ (alias of wasm; conventional entry)"
	@echo "  test       main-crate unit + peer-integration suite, in-container"
	@echo "  test-tauri src-tauri backend unit tests (workspace-excluded from test)"
	@echo "    test-tauri-one  BIN=<tests/*.rs> T=<name> — the narrow loop, --nocapture"
	@echo "    lint-tauri      clippy -D warnings for src-tauri — `lint` cannot see it"
	@echo "  lint       cargo clippy, in-container (read-only)"
	@echo "  fmt        cargo fmt, in-container (writes) · fmt-check verifies only"
	@echo "  check      lint + test + test-tauri + lint-tauri (the green gate)"
	@echo "  clean      remove build outputs + run artifacts + the toolchain image"
	@echo "  tidy       list stale serve containers, host servers, dist-* dirs; YES=1 removes them"
	@echo "  preview    SCENARIO=<name> [EXIT=1] — a whole deployment, served + checked (preview-list)"
	@echo "  memory-probe [MEMORY_PROBE_QUERY='?worker=1'] — what the tab holds: boot/add/delete/reload (B-153)"
	@echo "  memory-probe-apps — every app opened and closed, about:memory (needs: preview SCENARIO=memory)"
	@echo "  save-full-probe — a real full disk: told, recovered, nothing lost (B-153)"
	@echo
	@echo "  wasm / wasm-release / serve / build-serve / e2e-worker"
	@echo "    e2e-worker  WEBDRIVER=<your grid> (required); T=<test> UNTIL=<phase> SKIP_BUILD=1 narrow; E2E_DISPLAY=1 runs the Tauri leg"
	@echo "    e2e-terminal  a real Chrome page types into a shell on a rig B; LINK_MS=<ms each way> a slow link (B-426)"
	@echo "    e2e-phases  list what T= and UNTIL= accept"
	@echo "    e2e-webrtc  two-browser §6.5 WebRTC S5 gate (host podman; BUILD=1 rebuilds dist/)"
	@echo "    e2e-webrtc-nat  NEGATIVE control: isolated networks, media must NOT cross (the ICE gap)"
	@echo "    hand-run    the two-machine hand run, scripted: shared folder + boot log, unfocused window, frozen peer, deep tree; screenshots (RTC_SLOT=)"
	@echo "  desktop (containerized display passthrough — Wayland/X11):"
	@echo "    tauri-run            run the app; HOST_HOME=1 uses your real \$$HOME,"
	@echo "                         SHARE_DIR=<dir> shares a host folder over local/files"
	@echo "    tauri-apps-run       the desktop with the entity-apps baked in (FRESH=1: clean"
	@echo "                         profile; APPS_SRC=<dist>, APPS_EXCLUDE= the VM apps)"
	@echo "                         REPOS=\"<dir> …\": B versions each as a repository at start"
	@echo "    host-run             run the container-built binary NATIVE (mutable hosts only)"
	@echo "                         REPOS=\"<dir> …\": B versions each as a repository at start"
	@echo "    appimage             portable self-contained AppImage (single bundle)"
	@echo "    node                 B with no window: the native peer as one binary, app embedded (B-398)"
	@echo "    domain-build DOMAIN_DATA=<dir> CODE_ORIGIN=<https://…> CODE_PEER=<id> REPO=<id> [VERSION=<hex>] [SCRATCH=<dir>]"
	@echo "                         a domain's peer builds the code host's PUBLISHED version, headless, and exits (B-407)"
	@echo "  dist (ADR-0023 Mode 1 — the shippable artifacts):"
	@echo "    dist        installers for THIS host → artifacts/  (linux: deb+rpm+AppImage)"
	@echo "    dist-web    the browser SPA tarball → artifacts/    (host-independent)"
	@echo "    dist-native same recipes on the host toolchain (= NATIVE=1; the only"
	@echo "                path on macOS/Windows). Cutting a release = tag it; CI fans"
	@echo "                out the platform matrix. See docs/RELEASE-READINESS.md."
	@echo "  content: site · site-bare · site-serve · tauri-bundle"
	@echo "  the build PAIR (this crate links entity-core-rust by path dep):"
	@echo "    build-pair           which two commits is this build made of — and is"
	@echo "                         the dist on disk actually made of them?"
	@echo "    tools/core-rust.pin  the kernel commit EVERY verb builds by default —"
	@echo "                         exported with git archive and mounted over the"
	@echo "                         sibling path, so the other seat's work cannot reach it."
	@echo "    core-bump [BUMP_TO=] move the pin to core-rust dev: shows what moved,"
	@echo "                         rewrites the file; then gate and commit it."
	@echo "    CORE_RUST_REF=<ref>  build another commit, this invocation only;"
	@echo "                         CORE_RUST_REF=live builds the checkout on disk."
	@echo "    CORE_RUST_PATCH=<f>  apply OUR patch to THEIR bindings/ on top of that"
	@echo "                         export (tools/core-patches/README.md). Needs a REF."
	@echo "    test-core-pin        run a pinned crate's own tests  (CRATE=, T=)"
	@echo "    clippy-core-pin      type-check a wasm-only pinned crate's tests (CRATE=)"
	@echo "    core-pin[-clean]     what is materialized / drop the SOURCE exports"
	@echo "                         (~13 MB per commit — the cheap half)"
	@echo "    reclaim [YES=1]      the EXPENSIVE half: cargo incremental caches across"
	@echo "                         every worktree + retired per-pin target dirs (~23 GB"
	@echo "                         each). DRY RUN without YES=1; keeps CORE_RUST_REF's"
	@echo "                         pin, and superseded deps/ generations (187 GB in"
	@echo "                         target/debug on 12-09). = prune-incremental +"
	@echo "                         prune-superseded + core-pin-clean-builds"
	@echo "  cross-implementation (find divergences HERE, not in a packet round trip):"
	@echo "    crossimpl-site       G-PIN-4: our joint fixture through entity-workbench-go's"
	@echo "                         own site types + entity-core-go's trie; per-key report"
	@echo "    crossimpl-go         our reader vs entity-core-go's LIVE publisher, two hosts"
	@echo "  — see the Makefile header for the full target catalogue."

# === the build environment is an artifact, so it is built reproducibly ========
#
# `--source-date-epoch` + `--rewrite-timestamp` are podman's two knobs for
# clamping file and metadata timestamps, which are otherwise the largest single
# source of image non-determinism. Present since podman 5.x; ours is 5.6.2.
#
# **The epoch is the last commit that touched the Dockerfile, NOT HEAD.** That
# distinction is the whole point: the build environment must be a function of
# its own inputs, so an unrelated commit to `src/` must not move the image
# digest. Using HEAD would make every commit a new environment and
# `build_env_digest` would name a moving target again, which is the thing the
# pins in the Dockerfile exist to stop.
#
# Falls back to 0 outside a checkout (a tarball export, a fresh clone mid-fetch)
# rather than to `now` — an unknown date must not silently become a unique one.
#
# **This makes the image deterministic in its timestamps, which is NOT the same
# as reproducible.** The four `apt-get` blocks still float (see the Dockerfile
# header). `make image-verify` is the instrument that settles it; do not claim
# reproducibility from the presence of these flags. The field's own
# documentation is explicit that they improve it and do not guarantee it.
IMAGE_EPOCH := $(shell git log -1 --format=%ct -- Dockerfile 2>/dev/null || echo 0)
PODMAN_REPRO := --source-date-epoch=$(IMAGE_EPOCH) --rewrite-timestamp

# Build the toolchain image (rust 1.94.1 + wasm32 + trunk + binaryen + webkit2gtk).
# ⭐ First, every build removes what no build will use again (`tools/auto-reclaim.py`, meta BND-5 / BR-20a-1,
# `B-379`): superseded generations, pin dirs idle a day, cold incremental dirs, idle worktree builds, stale
# scratch. A cache in use is never capped. Every container verb comes through here, so none forgets. ~0.4 s.
image:
	@python3 tools/auto-reclaim.py --act --current "$(CARGO_TARGET)" "$(CURDIR)" || echo "auto-reclaim: failed; building anyway"
	podman build $(PODMAN_BUILD_CAPS) $(PODMAN_REPRO) -t $(IMAGE) .
	@echo "==> build-env: $$(podman image inspect --format '{{.Id}}' $(IMAGE))  (epoch $(IMAGE_EPOCH))"

# Is the build environment reproducible? Build it twice from scratch and compare
# the image IDs. THE CACHE IS THE ENEMY HERE — a second build that reuses layers
# proves only that podman can read its own cache, so both arms pass --no-cache.
#
# Prints the id of each arm and the verdict. A DIFFERENCE IS A RESULT, not a
# failure of the target: it names the thing to go and pin next. This is the
# apko discipline (build twice, hash both, diff) and it is the only honest
# instrument for the claim — the flags above are an input to it, never evidence.
#
# Expensive: two cold toolchain builds. Run it deliberately.
image-verify:
	@echo "==> arm A (no cache)"
	podman build $(PODMAN_BUILD_CAPS) $(PODMAN_REPRO) --no-cache -t $(IMAGE)-repro-a . >/dev/null
	@echo "==> arm B (no cache)"
	podman build $(PODMAN_BUILD_CAPS) $(PODMAN_REPRO) --no-cache -t $(IMAGE)-repro-b . >/dev/null
	@a=$$(podman image inspect --format '{{.Id}}' $(IMAGE)-repro-a); \
	 b=$$(podman image inspect --format '{{.Id}}' $(IMAGE)-repro-b); \
	 echo "  A: $$a"; echo "  B: $$b"; \
	 if [ "$$a" = "$$b" ]; then \
	   echo "  REPRODUCIBLE — two cold builds of this Dockerfile agree."; \
	 else \
	   echo "  NOT REPRODUCIBLE — two cold builds differ."; \
	   echo "  Next: diff the layer digests to name the drifting input."; \
	   podman image inspect --format '{{range .RootFS.Layers}}{{println .}}{{end}}' $(IMAGE)-repro-a > /tmp/ebr-layers-a.txt; \
	   podman image inspect --format '{{range .RootFS.Layers}}{{println .}}{{end}}' $(IMAGE)-repro-b > /tmp/ebr-layers-b.txt; \
	   diff -u /tmp/ebr-layers-a.txt /tmp/ebr-layers-b.txt || true; \
	 fi

# Run a command inside the toolchain image with the parent meta dir mounted at
# $(CONTAINER_SRC_ROOT) (sibling path-deps resolve) and workdir = this repo. The
# cargo registry/cache is a persistent volume so deps aren't re-downloaded every
# build. Resource caps (PODMAN_RUN_CAPS) bound every container.
# THE THIRD LEG OF THE PROVENANCE. `build-pair` names our commit and the sibling
# kernel's; neither says which TOOLCHAIN compiled the bytes, and a build is a
# function of all three. This is the value `build_env_digest` means in
# `PROPOSAL-EXTENSION-PACKAGE` §2, read from the image that is about to run.
#
# RECURSIVE (`=`), not `:=`, and that is load-bearing: `:=` resolves at parse
# time, so a `make image wasm` in one invocation would stamp the id of the image
# that existed BEFORE the rebuild — a confident wrong answer, which is worse
# than none. Same reasoning `CARGO_TARGET` is recursive for.
#
# `unknown` when there is no image to ask about (a NATIVE=1 build has no
# container at all). Unstamped and "we could not tell" are different facts and
# the stamp keeps them apart — the rule `entity-core-ref` already follows.
BUILD_ENV_ID = $(shell podman image inspect --format '{{.Id}}' $(IMAGE) 2>/dev/null || echo unknown)
BUILD_ENV_RUN_ENV = -e ENTITY_BUILD_ENV=$(BUILD_ENV_ID)

define RUN
	mkdir -p $(CARGO_CACHE) $(TRUNK_CACHE)
	podman run --rm $(PODMAN_RUN_CAPS) $(PODMAN_LABEL_OPT) $(2) \
		-v $(PARENT):$(CONTAINER_SRC_ROOT) \
		$(CORE_PIN_MOUNT) \
		$(BUILD_ENV_RUN_ENV) \
		$(WASM_REMAP_RUN_ENV) \
		-v $(CARGO_CACHE):/usr/local/cargo/registry \
		-v $(TRUNK_CACHE):/root/.cache \
		-e CARGO_TARGET_DIR=$(CARGO_TARGET) \
		-e TRUNK_SKIP_VERSION_CHECK=true \
		$(CORE_PIN_ENV) \
		$(EXTRA_RUN_ENV) \
		-w $(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR)) \
		$(IMAGE) \
		sh -c '$(1)'
endef

# Refuse a publish output directory that lies outside the container's bind mount.
# $(1) = target name (for the message) · $(2) = the path · $(3) = the var's name.
#
# **The failure this exists for is a SUCCESS MESSAGE.** Every publish verb runs
# inside the image, whose only bind mount is $(PARENT). An output path outside it
# resolves to the *container's own* ephemeral filesystem, so the emit prints
# "registry published → …", the chained `--verify` runs in a SECOND container that
# sees an empty directory and reports "this tree is POINTER-TRUSTED … (Not a
# defect)", make exits **0**, and nothing whatsoever is on the host. Measured
# 2026-08-20: `make registry REGISTRY_OUT=/tmp/seqtest2` → exit 0, no such
# directory. `REGISTRY_OUT=/srv/www/registry` — publishing straight into a webroot,
# the obvious thing to try — fails exactly this way, and tells the one person who
# could fix it that it worked.
#
# The rule was already written down (see FED_OUT's comment, and `site-serve`'s
# SERVE_DIR block) and enforced nowhere. `readlink -m` resolves without requiring
# the path to exist, so a sibling repo under $(PARENT) — genuinely inside the
# mount — is still allowed; only a path outside it is refused.
define CHECK_IN_TREE
	@abs=$$(readlink -m '$(2)'); parent=$$(readlink -m '$(PARENT)'); \
	case "$$abs/" in "$$parent"/*) : ;; *) \
	  echo "make $(1): $(3)='$(2)' is outside $$parent."; \
	  echo "  This publish runs in a container that bind-mounts ONLY that directory."; \
	  echo "  An outside path is written to container-ephemeral storage and is gone the"; \
	  echo "  moment the run ends — after printing a success message and exiting 0."; \
	  echo "  Use a repo-relative dir (e.g. $(3)=dist-mysite) and copy it where you want it."; \
	  exit 1 ;; esac
endef

# Serve a static directory ($(1)) from inside the image, on $(PORT). Keeps the
# "podman + make only" contract — no host python3. $(1) is resolved relative to
# the workdir (this repo) OR may be an absolute in-container path (e.g. a mount
# supplied via the $(2) extra-flags param — see site-serve's SERVE_DIR).
# `--network host`: the container binds the host port directly (rootless `-p`
# port-forwarding resets connections under pasta/slirp; host-net is reliable and
# is what a local dev server wants). Foreground; Ctrl-C stops it.
#
# **THROUGH `tools/cors-serve.py`, NEVER `python3 -m http.server` — and the
# reason is a bug this shipped for months.** `http.server` sends no
# `Cache-Control` at all, only `Last-Modified`. A response with no
# `Cache-Control` is not "uncached": browsers apply *heuristic freshness* and
# will serve it from cache without revalidating, so `make wasm` + reload showed
# the OLD build and the only reliable way to see a change was a private window.
# That is the same "opt-IN to immutable" rule `cors-serve.py` already
# implements for a CDN — `no-store` for the mutable shell, `immutable` only for
# bytes whose name is their hash — and every local serve target was bypassing
# the one file that knows it. It also sends the CORS headers, so a local serve
# now behaves like a real deployment in both respects rather than only in the
# one we happened to test. `cors-serve.py` takes (directory, port) positionally
# and binds 0.0.0.0.
#
# `TLS=1` serves HTTPS with a locally-trusted cert instead. This is not a
# nicety: service workers require a SECURE CONTEXT, whose only plain-HTTP
# exceptions are `localhost` / `127.0.0.1`. Every phone and second machine
# reaches a dev build by LAN IP, where — over HTTP — no service worker
# registers at all, nothing is cached, and there is no offline behaviour to
# observe. So the entire SW tier has only ever been testable on the build
# machine. `TLS=1` closes that. See `tools/dev-cert.sh` for why the cert has to
# be TRUSTED and a plain self-signed one is not enough (Chrome refuses to
# register a worker on a cert-error origin even after you click through).
#   make serve TLS=1                       # localhost + this box's LAN IPs
#   make serve TLS=1 CERT_SAN='dev.local'  # plus extra names/IPs
TLS      ?=
CERT_DIR ?= .dev-certs
CERT_SAN ?=
# The URL the serve targets print. TLS=1 changes the scheme, and printing the
# wrong one is not cosmetic: `https://` on a plain-HTTP serve just fails, and
# `http://` on a TLS serve sends you to an origin where the whole reason for
# TLS -- a secure context, so service workers register -- silently does not apply.
SCHEME   := $(if $(TLS),https,http)

define RUN_SERVE
	$(if $(TLS),$(call RUN_SERVE_NET,sh -c 'tools/dev-cert.sh $(CERT_SAN)'),)
	podman run --rm $(PODMAN_RUN_CAPS) $(PODMAN_LABEL_OPT) --network host $(2) \
		-v $(PARENT):$(CONTAINER_SRC_ROOT) \
		$(CORE_PIN_MOUNT) \
		-w $(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR)) \
		$(IMAGE) \
		python3 tools/cors-serve.py $(1) $(PORT) \
		$(if $(TLS),--tls $(CERT_DIR)/dev.crt $(CERT_DIR)/dev.key,)
endef

# Host-networked one-shot in the image. `dev-cert.sh` needs host networking to
# see the real interfaces it must put in the cert's SANs — under the default
# rootless network it would mint a cert for an address no test device can reach.
define RUN_SERVE_NET
	podman run --rm $(PODMAN_RUN_CAPS) $(PODMAN_LABEL_OPT) --network host \
		-v $(PARENT):$(CONTAINER_SRC_ROOT) \
		$(CORE_PIN_MOUNT) \
		-w $(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR)) \
		$(IMAGE) \
		$(1)
endef

# Repo-local, gitignored HOME for the containerized desktop app so its durable
# config (`~/.local/share/<app-id>`) persists across runs. `rm -rf` it for a
# fresh cold-boot profile (the returning-app durable-config-wins gotcha).
# Because HOME is a host bind-mount, the backend's file-share root
# (`$HOME/.entity/tori-share`, src-tauri/src/lib.rs `ensure_share_root`) is
# ALREADY host-visible+persistent at `$(TAURI_HOME)/.entity/tori-share` — files
# pulled/pushed over `local/files` land on the host, not in a container layer.
TAURI_HOME ?= .tauri-home

# Optional: expose an ARBITRARY host directory as the file-transfer share root.
# `make tauri-run SHARE_DIR=~/Downloads` bind-mounts that host dir onto the
# backend's `local/files/shared` root, so the desktop app transfers files
# straight to/from a real host folder (a USB mount, a project dir, …). Empty =
# the default repo-local `$(TAURI_HOME)/.entity/tori-share`. (label=disable +
# keep-id give the container access; no SELinux relabel of your dir.)
SHARE_DIR ?=

# Optional: run against your REAL home directory instead of the isolated
# `$(TAURI_HOME)` profile. `make tauri-run HOST_HOME=1` mounts your actual
# `$(HOME)` as the app's home (uid already matches via keep-id), so it uses your
# real config and the file-transfer share is your real `~/.entity/tori-share` —
# filesystem-identical to a bare-native run. This is the answer on an IMMUTABLE
# distro (Silverblue/Kinoite), where you can't install the webkit lib to run the
# binary natively: the container just supplies that one lib (exactly like a
# Flatpak does) while HOST_HOME=1 gives it your real filesystem — same binary,
# same kernel, same home. Broader FS access than the isolated default, so it is
# opt-in. (Takes precedence over SHARE_DIR — the share is already your real home.)
HOST_HOME ?=

# The backend peer's RUNTIME POSTURE knobs — the ones `src-tauri` reads from the
# environment at `start_backend_peer`. They are forwarded only when SET, so an
# unset knob stays absent in the container rather than arriving as an empty
# string (`ENTITY_BROWSER_ENFORCE=` is not `unwrap_or(false)`'s input, it is a
# value that parses to false — the same reading, but by a different route, and
# the log line differs).
#
# ⛔ **Earned 2026-11-10, measuring `B-107`.** Every one of these is documented
# in `src-tauri/src/lib.rs` as the escape hatch for a posture decision, and
# until this line existed NOT ONE of them was reachable through `make
# tauri-run` — the only containerized way to run the desktop. `ENTITY_BROWSER_ENFORCE`
# is named in 20 documents, including the comment that defers the enforcement
# cutover *"until B1 + the authorize UX land"*, and the posture it names had
# never been run through the supported invocation. A knob whose only consumer is
# a container and whose only launcher does not forward it is a knob that does
# not exist. ⇒ when you add an `env::var` to `src-tauri`, add it here too.
TAURI_RUN_ENV = $(foreach v,\
  ENTITY_BROWSER_OPEN_GRANTS ENTITY_BROWSER_ENFORCE \
  ENTITY_BROWSER_LOOPBACK_ONLY ENTITY_BROWSER_PORT_MAPPING \
  ENTITY_BROWSER_SIGNALING_NODE ENTITY_BROWSER_AUTOSTART_LISTENER ENTITY_DATA_DIR \
  ENTITY_BROWSER_APP_PORT ENTITY_BROWSER_PEER_PORT,\
  $(if $($(v)),-e $(v)=$($(v)),))

# REPOS="<dir> <dir>…" — host directories B versions as repositories at start (`B-374`, backend
# `repos_at_start`): each is mounted read-only at /repos-src/<its name>, staged as its git sees it
# (tracked + untracked-not-ignored; a non-git directory without .git/target/node_modules) and kept in
# step with B's repository of that name under `src/`: created the first time, a new version when
# its files changed, nothing on a restart with nothing changed. The Repositories window reads them
# from the native peer.
#   make tauri-apps-run APPS_SRC=../entity-apps/dist REPOS="../entity-apps ../entity-core-rust"
# ⭐ The word `core-pin` is core-rust at tools/core-rust.pin (its archive, `CORE_PIN_DIR`), versioned
# under the name `entity-core-rust`: what this repository builds against (`B-381`). `../entity-core-rust`
# is the checkout next door as it stands, which another seat may be editing. Either way B builds
# whatever version it holds, and the run records it (`built_from`):
#   make host-run REPOS=". core-pin"
REPOS ?=
$(foreach d,$(REPOS),$(if $(filter core-pin,$(d)),$(if $(CORE_PIN_DIR),,$(error REPOS: core-pin needs the pinned core-rust (drop CORE_RUST_REF=live / NATIVE=1))),$(if $(wildcard $(d)/.),,$(error REPOS: $(d) is not a directory))))
_repo_path = $(if $(filter core-pin,$(1)),$(CORE_PIN_DIR),$(abspath $(wildcard $(1))))
_repo_name = $(if $(filter core-pin,$(1)),entity-core-rust,$(notdir $(abspath $(wildcard $(1)))))
_repos_run = $(if $(strip $(REPOS)),-e ENTITY_BROWSER_REPOS=/repos-src $(foreach d,$(REPOS),-v $(call _repo_path,$(d)):/repos-src/$(call _repo_name,$(d)):ro),)
# `make host-run REPOS=…`: the same sources for a B on the host. B reads ENTITY_BROWSER_REPOS as a
# directory of sources, so it is a directory of links, one per source under its own name, made
# again on every run (a source dropped from REPOS is no longer versioned). Under ~/.cache, never /tmp.
HOST_REPOS_DIR := $(HOME)/.cache/entity-browser-host-repos
_repos_host_links = rm -rf "$(HOST_REPOS_DIR)" && mkdir -p "$(HOST_REPOS_DIR)" $(foreach d,$(REPOS),&& ln -s "$(call _repo_path,$(d))" "$(HOST_REPOS_DIR)/$(call _repo_name,$(d))")
_repos_host_env = $(if $(strip $(REPOS)),ENTITY_BROWSER_REPOS="$(HOST_REPOS_DIR)" ,)

# Launch a WebKitGTK/GTK binary ($(1)) from INSIDE the image onto the host's
# display — so `make tauri-run` needs only make + podman, NOT a host webkit or
# a host toolchain (webkit2gtk lives in the image; the build already links it).
#
# Display passthrough is Wayland-primary (the proven path on a Wayland session)
# and falls back to X11/XWayland. Load-bearing flags:
# - `--security-opt label=disable` — Fedora SELinux otherwise blocks the
#   container from opening the host compositor socket (it shows up `-?????`).
# - `--userns=keep-id` — map the invoking user 1:1 so the socket's uid matches.
# - `WEBKIT_DISABLE_DMABUF_RENDERER=1` (+ compositing off) — WebKitGTK's GPU
#   dmabuf path is unreliable inside a container; force the software compositor.
# - `--device /dev/dri` when present (harmless extra; software GL needs no GPU).
# Foreground; close the window or Ctrl-C to stop. Needs a display — headless
# hosts can't present a window (there is nothing to containerize about that).
define RUN_GUI
	@mkdir -p $(TAURI_HOME) $(SHARE_DIR)
	@set -e; disp=""; dri=""; \
	if [ -n "$$WAYLAND_DISPLAY" ] && [ -S "$$XDG_RUNTIME_DIR/$$WAYLAND_DISPLAY" ]; then \
	  disp="-e XDG_RUNTIME_DIR=/tmp/xdg -e WAYLAND_DISPLAY=$$WAYLAND_DISPLAY -e GDK_BACKEND=wayland -v $$XDG_RUNTIME_DIR/$$WAYLAND_DISPLAY:/tmp/xdg/$$WAYLAND_DISPLAY"; \
	  echo "==> launching on Wayland ($$WAYLAND_DISPLAY) inside $(IMAGE)"; \
	elif [ -n "$$DISPLAY" ]; then \
	  xhost +local: >/dev/null 2>&1 || true; \
	  disp="-e DISPLAY=$$DISPLAY -e GDK_BACKEND=x11 -v /tmp/.X11-unix:/tmp/.X11-unix"; \
	  [ -n "$$XAUTHORITY" ] && disp="$$disp -e XAUTHORITY=/tmp/.Xauth -v $$XAUTHORITY:/tmp/.Xauth:ro"; \
	  echo "==> launching on X11 ($$DISPLAY) inside $(IMAGE)"; \
	else \
	  echo "no WAYLAND_DISPLAY or DISPLAY set — no display to present a window on"; exit 1; \
	fi; \
	[ -d /dev/dri ] && dri="--device /dev/dri"; \
	podman run --rm $(PODMAN_RUN_CAPS) --userns=keep-id --security-opt label=disable \
	  $$disp $$dri --net=host \
	  -e WEBKIT_DISABLE_DMABUF_RENDERER=1 -e WEBKIT_DISABLE_COMPOSITING_MODE=1 \
	  $(TAURI_RUN_ENV) $(_repos_run) \
	  $(if $(HOST_HOME),\
	    -e HOME=$(HOME) -e XDG_CACHE_HOME=$(HOME)/.cache -v $(HOME):$(HOME),\
	    -e HOME=/tmp/tauri-home -e XDG_CACHE_HOME=/tmp/tauri-home/.cache -v $(CURDIR)/$(TAURI_HOME):/tmp/tauri-home $(if $(SHARE_DIR),-v $(abspath $(SHARE_DIR)):/tmp/tauri-home/.entity/tori-share,)) \
	  -v $(PARENT):$(CONTAINER_SRC_ROOT) \
	  $(CORE_PIN_MOUNT) \
	  -w $(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR)) \
	  $(IMAGE) \
	  $(1)
endef

# There is no native UI build. The native binary is a deprecation stub
# that prints a redirect to the active targets. (The legacy eframe
# renderer was removed.)
native:
	@echo "make native is deprecated — there is no native UI build."
	@echo ""
	@echo "  make wasm         — browser build (DOM)"
	@echo "  make tauri-run    — desktop build (DOM in WebView + native backend peer)"
	@echo ""
	@exit 1

# Run tests (native unit + peer-integration), in-container. The
# Selenium-dependent e2e suite is gated behind the `e2e` cargo feature
# (off by default), so this target is fully bare-box: no Selenium needed.
# Run `make e2e-worker` for the browser E2E path.
#
# ⭐ **`-p entity-browser-backend` is NAMED, not inherited** (`DESIGN-2026-11-26-i`).
# B lives in `backend/`, a workspace member — but this root has a root package
# and no `default-members`, so a bare `cargo test` may well target the root
# package alone. "It's a member so it's covered" is precisely the belief that
# left `src-tauri` with no warning gate for ~6k lines until 11-26 (h). The
# package is spelled out so the coverage is a fact rather than a cargo default
# that can change under us.
# The workspace's library members, DERIVED from Cargo.toml (`tools/members.py`, AP77): a new member
# is tested and clippy-gated the day it is added, with no list to remember.
MEMBER_PKGS := $(shell python3 tools/members.py --packages)

# ⛔ `tools/tree-still.sh`: a green from a tree that moved mid-run is about no single tree (12-18 (a): the third
# session to edit the tree under its own gate). The run is marked before cargo starts and checked after it passes.
TREE_STILL_STAMP := target/tree-still/test
test: image
	@tools/tree-still.sh mark $(TREE_STILL_STAMP)
	$(call RUN,cargo test $(foreach p,$(MEMBER_PKGS),&& cargo test -p $(p)))
	@tools/tree-still.sh check $(TREE_STILL_STAMP)

# One test binary / one test name, in-container — the narrow loop for iterating
# on a single gate without paying for all 14 binaries. Mirrors `make e2e-worker`'s
# `T=` convention. `BIN=` selects a tests/*.rs target, `T=` filters by name;
# both optional. Output is NOT piped, so `$?` is cargo's (see the buildout doc's
# measurement note — a pipeline swallows every stage's status but the last).
#   make test-one BIN=published_root_walk
#   make test-one BIN=published_root_walk T=unwalkable
#   make test-one PKG=entity-browser-backend BIN=b_keeps_a_folder   # a member's
#   make test-one ... RELEASE=1                                     # --release (a measurement)
#   make test-one ... LINK_MS=115                                    # a slow link, ms each way (terminal_echo_latency)
test-one: image
	$(call RUN,cargo test $(if $(RELEASE),--release,) $(if $(PKG),-p $(PKG),) $(if $(BIN),--test $(BIN),) -- --nocapture --test-threads=1 $(T),$(if $(LINK_MS),-e LINK_MS=$(LINK_MS),))

# B-146 §2 — the dataset census DERIVED from entity-apps' own dist/index.json:
# every x-assets value of every declaring app must have a §2.3 dataset spelling
# (the mint refuses one that does not). Their tree is outside the build mount,
# so it is mounted read-only here. Exit 2 = INCONCLUSIVE when the index is not
# there: could not look is not nothing to see.
#   make apps-census                      # APPS_SRC defaults to their dist/
#   make apps-census APPS_SRC=/path/to/dist
apps-census: image
	@test -f $(APPS_SRC)/index.json || { echo ">>> apps-census INCONCLUSIVE: no $(APPS_SRC)/index.json (set APPS_SRC=…/entity-apps/dist)"; exit 2; }
	$(call RUN,cargo test every_x_assets_value_in_their_index -- --ignored --nocapture,-v $(abspath $(APPS_SRC)):/apps-src:ro -e ENTITY_APPS_INDEX=/apps-src/index.json)

# The desktop backend (src-tauri) is workspace-EXCLUDED (Cargo.toml `exclude`),
# so `make test` does NOT run its unit tests — including the authorize-gate
# manager-grant seeding (manager_grant.rs) and persistence.rs. Run them here,
# in-container (compiles src-tauri, which links webkit2gtk from the image).
test-tauri: image
	$(call RUN,cd src-tauri && cargo test)

# `test-one` for the backend crate — and it exists because the gate above
# CAPTURES output. A src-tauri test whose job is to report a measurement (the
# backend peer's handler roster, in `tests/backend_composition.rs`) prints
# nothing a reader of `make test-tauri` can see, and there was no narrow loop
# here at all. Same `BIN=` / `T=` convention as `test-one`.
#   make test-tauri-one BIN=backend_composition
test-tauri-one: image
	$(call RUN,cd src-tauri && cargo test $(if $(BIN),--test $(BIN),) -- --nocapture --test-threads=1 $(T))

# ⭐ CLIPPY FOR THE DESKTOP BACKEND — and the reason it is a target of its own
# is that `make lint` NEVER SAW THIS CRATE. `lint`'s clippy runs over the
# workspace, and `src-tauri` is `exclude`d from it (same line that keeps it out
# of `make test`), so 6k lines of the native host — the peer's construction, the
# listener, the manager grant, the port mapping — were type-checked only by
# whatever `make test-tauri` happened to compile, with warnings nobody read.
# Found while moving B onto the SDK (`B-124` / E1b): the crate turned out to be
# **two** `useless use of vec!` away from clean at `-D warnings`, so the floor
# was free to take. Both were cleared in the same commit that added this.
#
# ⚠ Not folded into `make lint`: this crate's graph is tauri + webkit2gtk and a
# cold build is minutes, where `lint` is the per-change gate. It is the sibling
# of `test-tauri`, and AGENTS.md lists both.
# ⚠ Not in `LINT_CHECKS`, so `lint-canaries` does not cover it — clippy is its
# own canary (a planted warning IS the red).
lint-tauri: image
	$(call RUN,cd src-tauri && cargo clippy --all-targets -- -D warnings)

# RUN ONE PINNED-KERNEL CRATE'S OWN TESTS — the half `make wasm` cannot answer
# about a `CORE_RUST_PATCH`.
#
# `make wasm` is the gate entity-core-rust names for a patch to their
# `bindings/`, and it is the right one for the wire: it cross-compiles all three
# worker crates for wasm32. It is also blind to two things. It compiles no
# `#[cfg(test)]` code at all, so a test added by the patch is never executed —
# and `bindings/sdk` is a NATIVE crate, so nothing in a wasm lane runs its suite
# on any target. A patch whose own tests have never run is an argument.
#
#   make test-core-pin CRATE=entity-peer CORE_RUST_REF=<sha> CORE_RUST_PATCH=<file>
#
# ⛔ **This cannot test `entity-sdk`, and `CRATE=entity-sdk` was this comment's
# own example until 2026-11-28 (i).** `cargo -p` refuses a non-member that needs
# dev-dependencies: *"package `entity-sdk` cannot be tested because it requires
# dev-dependencies and is not a member of the workspace"* — so the one crate we
# patch most is the one example that never ran. For `bindings/sdk`, run THEIR
# suite at the pin instead: copy the pin cache somewhere writable, mount it over
# `entity-core-rust`, point `CARGO_TARGET_DIR` at our `target-coretest/`, and
# `cargo test -p entity-sdk --test <row>` with `-w` at their root. Never write to
# their checkout. The road and its reason: `memory/method-how-we-measure`.
#
# ⚠ **This is OUR feature selection, not theirs.** `-p` tests their crate as
# this consumer resolves it, which is a real arm and not the only one; their own
# `make test` next door is still the authority on their crate. Say which you
# ran. ⛔ And it needs the pin: without `CORE_RUST_REF` it tests whatever is
# checked out next door, which is the measurement the pin exists to replace.
CRATE ?= entity-sdk
test-core-pin: image
ifeq ($(CORE_RUST_REF),)
	$(error test-core-pin needs CORE_RUST_REF — otherwise it tests the live sibling checkout, which is not a measurement anyone can reproduce)
endif
	$(call RUN,cargo test -p $(CRATE) $(if $(T),-- $(T),))

# THE THIRD BLIND SPOT, and the one that bites a patch to the WIRE crate:
# `bindings/wasm-worker-protocol`'s own tests are `#[cfg(all(test,
# target_arch = "wasm32"))]` `wasm_bindgen_test`s. `make wasm` is a `cargo
# build`, so it compiles none of them; `make test-core-pin` is native, where
# the whole crate is `#![cfg(target_arch = "wasm32")]` and therefore empty. A
# test module added to that crate by a `CORE_RUST_PATCH` is, without this,
# never even PARSED on this host — and that crate's owner has no wasm test
# runner either, so nobody runs them anywhere.
#
#   make clippy-core-pin CRATE=entity-wasm-worker-protocol CORE_RUST_REF=<sha> CORE_RUST_PATCH=<file>
#
# ⚠ **Type-checking is not passing**, and that distinction is the crate's own
# (its test module says so in as many words). This proves the test code
# compiles against the shape the patch creates. Whether the assertions hold
# needs a runner, which neither tree has.
#
# ⛔⛔ **IT RUNS IN THE KERNEL'S OWN WORKSPACE, AND THREE SIMPLER SPELLINGS ALL
# FAIL — each on a dependency nobody meant to build.** From OUR workspace,
# `-p $(CRATE) --all-targets` dies in `mio` and `--tests` dies compiling
# SQLite's C for wasm32, because `--tests` activates OUR dev-dependencies and
# those union `sqlite`/`websocket` onto `entity-peer` for whatever target is
# being built. (The dev-dep's own comment says *"dev-deps never affect the
# `make wasm` lib build"* — true of `cargo build`, and not of `--tests`.) And
# `--features` cannot rescue it: a path dep is not a workspace member, so cargo
# answers *"cannot specify features for packages outside of workspace"*.
# Resolving in their tree also checks the patch the way its OWNER will.
#
# ⛔ **Which needs a WRITABLE copy, because `entity-core-rust` does not commit a
# `Cargo.lock`** (`git ls-files Cargo.lock` → 0, measured). Cargo must write one
# to resolve their workspace at all, and the pin is mounted `:ro` by design — so
# the recipe copies the pin to a gitignored scratch and works there. The pin
# stays the source of truth; the copy is derived and disposable.
#
# ⚠ Scoped to ONE crate on purpose. `--all-targets` over the whole worker set
# fails in `entity-peer`'s own test targets, which do not build for wasm32 at
# all — pre-existing in their tree, nothing to do with a patch.
CORE_PIN_RW = $(CARGO_TARGET)-corerw
clippy-core-pin: image
ifeq ($(CORE_RUST_REF),)
	$(error clippy-core-pin needs CORE_RUST_REF — see test-core-pin)
endif
	@rm -rf $(CORE_PIN_RW) && mkdir -p $(CORE_PIN_RW) && cp -a $(CORE_PIN_DIR)/. $(CORE_PIN_RW)/
	@echo "==> type-checking $(CRATE) --all-targets for wasm32, in a writable copy of $(CORE_PIN_TAG)"
	$(call RUN,cd $(CORE_PIN_RW) && CARGO_TARGET_DIR=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/$(CORE_PIN_RW)/target cargo clippy --target wasm32-unknown-unknown -p $(CRATE) --all-targets)

# Stand up the whole naming chain locally — N published domains plus one
# registry that names them, as static files, no live peer. Prints the
# name → peer-id mapping and the ONE pin a consumer needs. Edit the DOMAINS
# table at the top of the script to change what gets seeded.
#
# `FED_OUT`, NOT `OUT`: this file already defines `OUT ?= dist/static-demo` for
# the site-bare targets, and reusing it made `make federation` silently write —
# and `rm -rf` — a different target's directory. Per-target output vars get
# per-target names. The path must be INSIDE the repo, since the build runs in a
# container whose only bind mount is the repo.
# **NOT under `dist/`** — audit F10, found by doing it: `make wasm` runs trunk,
# trunk WIPES its dist dir, and the old default `dist/federation` sat inside it.
# So publishing a federation and then building the app silently deleted the
# federation; the next serve 404s and reads as a broken publish. Same hazard the
# `site-serve` block calls out for `SERVE_DIR`, and the same answer: a sibling
# directory. It must stay INSIDE the repo — the container's only bind mount is
# the repo — so a `/tmp` path is not available here the way it is for SERVE_DIR.
# The repo-local staging dirs every containerized publish copies an external
# source into (the publish container bind-mounts only this repo). Declared HERE
# rather than beside `stage_publish_sources` because `federation`'s target-
# specific `EXTRA_RUN_ENV :=` references one, and Make expands an immediate
# assignment where it reads it — a definition below its first use is silently
# the empty string.
APPS_STAGE   := .apps-stage
INGEST_STAGE := .ingest-stage
FEED_STAGE   := .feed-stage

FED_OUT ?= dist-federation
# ⚠ **`TTL_DAYS` is forwarded, and its absence was the third recurrence of one
# lesson.** `tools/local-federation.sh` has read `TTL_DAYS` (default 30) since it
# shipped and passes it to `registry --ttl-days=`, but this line forwarded only
# `ISSUED_AT_MS` — so inside the container the variable was always unset and
# **the knob was reachable by nobody**, exactly as `--gather` shipped with no
# `make` variable (tracker, eighth pass) and the compute corpus before that.
# *A flag with no plumbing is a capability nobody has.*
#
# Found 2026-10-02 by reading `entity-workbench-go`'s
# `ROUTING-2026-09-20-a-…`, whose option 2 is *"a longer TTL on the emission (or
# a documented one), so the cadence is known rather than discovered"* — an ask we
# could not have satisfied through `make` as it stood, while the flag that
# satisfies it had existed all along.
federation: EXTRA_RUN_ENV := $(if $(ISSUED_AT_MS),-e ISSUED_AT_MS=$(ISSUED_AT_MS),) $(if $(TTL_DAYS),-e TTL_DAYS=$(TTL_DAYS),) $(if $(APPS_DIST),-e APPS_DIST=$(APPS_STAGE),) $(if $(KEEP_SPA),-e KEEP_SPA=$(KEEP_SPA),)
federation: image
	$(call CHECK_IN_TREE,federation,$(FED_OUT),FED_OUT)
	$(stage_publish_sources)
	$(call RUN,./tools/local-federation.sh $(FED_OUT))
	$(unstage_publish_sources)

# ---------------------------------------------------------------------------
# federation-app — THE MULTI-PUBLISHER APP ESTATE, in a browser (B-76).
#
# `make federation` emits static bytes and no app, so a person cannot look at
# it. This builds the SPA into the federation tree and then publishes four
# domains, a registry and an APEX whose deployment config registers all four as
# app publishers — so one URL is a profile that lists four publishers' apps in
# one grid, which is the operator's own sentence:
#
#   "you want the editor apps, you go to the Foundation peer; the weather apps,
#    ECDOS; art and game apps, another peer ... I do a registry walk and then I
#    install the app."
#
# Three of those four verbs are what this target delivers: the registry walk,
# the listing from several peers, and running one. **INSTALL IS NOT** — §2.5
# adoption is unbuilt, and so is the person-adds-a-publisher path (B-3/B-64,
# held behind a permission design on purpose). Do not demo this as "install".
#
#   make federation-app APPS_DIST=<entity-apps>/dist
#   make serve DIST=dist-federation PORT=8099     # then open /?chrome=1
#
# ⚠⚠ **THE ORDER IS FORCED AND IT IS THE OPPOSITE OF THE INTUITIVE ONE.** trunk
# WIPES its dist dir, so the app is built FIRST and the publish goes INTO the
# result (KEEP_SPA=1 makes the script skip its own wipe). Build the app second
# and you delete the whole federation — audit F10's exact hazard, which is why
# FED_OUT is not under dist/ either. Two sub-makes rather than prerequisites,
# like `site-dist`: prerequisites are order-independent under `make -j` and an
# order is the one thing this target exists to guarantee.
#
# ⚠ `?chrome=1` is not optional in the URL and it is not a workaround: the shell
# is where the Apps window lives, and a published deployment that boots a single
# window has no path to it. The apex is published `--surface=chrome` so this
# should be redundant — it is in the advice because a profile that ALREADY
# visited this origin has a persisted config that wins on a warm boot.
.PHONY: federation-app
federation-app:
	@[ -n "$(APPS_DIST)" ] || { echo "make federation-app: APPS_DIST=<entity-apps>/dist is required"; \
	  echo "  (without it there are no apps to slice and this is just \`make federation\`)"; exit 1; }
	$(MAKE) wasm DIST=$(FED_OUT)
	$(MAKE) federation KEEP_SPA=1 APPS_DIST=$(APPS_DIST)

# ---------------------------------------------------------------------------
# federation-vectors — the COMMITTED cross-impl test-vector corpus.
#
# `dist-federation/` is gitignored, so no commit in any repo contained the
# federation bytes — and workbench-go's fixture is a copy of them, so their
# conformance claim was pinned to "the tree beside which they were cut" rather
# than to the bytes themselves. That is the second time this corpus has paid
# for that (the compute corpus drifted 330 → 343 undetected). Arch offered a
# tag, a committed fixture, or a release artifact; this is the committed
# fixture, which is the only one of the three that pins the bytes *and* stays
# regenerable.
#
# `ISSUED_AT_MS` is fixed here on purpose: `issued_at` rides every binding body,
# so it decides every binding hash and the whole trie shape. Without the pin,
# regenerating produces a different corpus for identical content and the
# fixture cannot be diffed against a fresh emit.
FED_VECTORS := tests/fixtures/registry-federation
# --- The pin, and the expiry it implies --------------------------------------
# `1790899200000` is **2026-10-02T00:00:00Z**, and with `FED_VECTORS_TTL_DAYS`
# below every binding in this corpus is valid until **2027-10-02**. Both numbers
# are written into the corpus README, because `entity-workbench-go`'s `B-15`
# earned that sentence: *a fixture with a TTL is a test that passes today and
# fails on a date nobody wrote down, and the cheap fix is to write the EXPIRY
# where a person scanning the tree will see it, not just the cut date.*
#
# It was `1756000000000` = **2025-08-24**, pinned when the corpus was committed.
# At the 30-day operational default every binding in it expired **2025-09-23** —
# over a year before anybody looked — and the README said only when it was cut, so
# a lapsed corpus read as current. That is the half of `B-15` the committed corpus
# did NOT close: **a committed corpus pins BYTES, not FRESHNESS.**
#
# ⚠ **Two TTLs on purpose, and they answer different questions.** 30 days stays
# the operational default (`tools/local-federation.sh`, `make registry`) because a
# short life is the right posture for a live name binding. **365 is for a corpus
# whose job is provenance** — it is diffed, not dialled, and a consumer cutting
# fixtures from it should not be re-cutting monthly. Freshness for this corpus
# rides the **release cut**, not a timer: re-emit when a release is cut, which is
# an event somebody is already present for.
FED_VECTORS_ISSUED_AT := 1790899200000
FED_VECTORS_TTL_DAYS  := 365
# The corpus README is HAND-WRITTEN and lives inside the corpus directory, which
# the regeneration below wipes — so the documented "regenerate with the same
# command" workflow deleted the one file that explains the corpus, including its
# own Regenerating section. (AGENTS.md says "read that README before
# regenerating"; regenerating removed it.) Carried across rather than moved out
# of the directory, because a fixture that does not carry its own explanation is
# how a consumer ends up cutting from bytes nobody can account for — which is
# the exact failure this corpus was committed to fix.
FED_VECTORS_DOC := /tmp/entity-browser-fed-vectors-README.md
.PHONY: federation-vectors
federation-vectors:
	@test -f $(FED_VECTORS)/README.md && cp $(FED_VECTORS)/README.md $(FED_VECTORS_DOC) || true
	rm -rf $(FED_VECTORS)
	$(MAKE) federation FED_OUT=$(FED_VECTORS) ISSUED_AT_MS=$(FED_VECTORS_ISSUED_AT) \
	  TTL_DAYS=$(FED_VECTORS_TTL_DAYS)
	@test -f $(FED_VECTORS_DOC) && mv $(FED_VECTORS_DOC) $(FED_VECTORS)/README.md || true
	@echo ""
	@echo "  wrote $(FED_VECTORS) — commit it; consumers cut fixtures from these bytes."
	@echo "  Regenerate with the SAME command; a diff means the emitter changed —"
	@echo "  EXCEPT each domain's published-root + its signature (and the two content"
	@echo "  blobs they hash to), which carry a wall clock upstream. Expect 5 modified"
	@echo "  roots and 5 signature/blob renames per run; anything else is the emitter."

# --- APP-EXCHANGE-1's committed publisher corpus ----------------------------
# A 2-app published tree in `PROPOSAL-APP-CONVENTION-APPLICATION` §2/§3's shape:
# one per-publisher catalog, two releases, R13's detached signature per release,
# and the payloads as content. `entity-workbench-go` asked for exactly this, in
# this order, and said why (their `ROUTING-2026-11-06-b-entity-browser-rust-…`
# §1): their own federation fixture was a copy of somebody's GITIGNORED build
# artifact, no commit anywhere held those bytes, and it rotted silently for six
# weeks and took four of their tests red with it. A committed corpus is diffable
# against a path in git and runs with no network.
#
# ⚠ **This is the REGRESSION GATE, not the breadth run.** Two apps cannot find
# paging, ordering or memory behaviour; the 55-app tree is a separate one-shot
# (`make site-dist APPS_DIST=<entity-apps>/dist`). A green here is NOT a claim
# about that, and `src/domain/apps/exchange_fixture.rs` says so in its own prose.
#
# The seed is pinned so the publisher's peer-id — which is the address every
# release and signature path is built from — does not drift. Any
# `entity_system_seed`-form hex works; this one is arbitrary and is the fixture's
# identity forever.
AX_VECTORS       := tests/fixtures/app-exchange
AX_VECTORS_SEED  := 00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff
# ⭐⭐ THE INSTANT THE CORPUS CLAIMS, PINNED — so regeneration is byte-stable and
# `SHA256SUMS` means what the corpus README says it means. 2025-11-05T00:00:00Z.
#
# Until `entity-core-rust` `K-3` landed (`65a3910`, `publish_root_with_prefix_at`)
# the Rust publish path read `now_ms()` inside itself and there was NO seam, so
# the published root, its signature and two content shards moved on every run —
# and a counterpart diffing the corpus against git could not tell *the emitter
# changed* from *the clock ticked*. That is the entire job of `SHA256SUMS`, and
# it could not do it.
#
# ⛔ **A PAST instant, and it must stay past.** `EXTENSION-TREE` §3.3a reads
# `published_at` as a signed *"no earlier than T"*, so a past instant keeps the
# claim true and a future one makes it false — and nothing checks it, so the lie
# would be ours. Do not move this to "now" to make the corpus look fresh; it is
# the fixture's identity, like `AX_VECTORS_SEED`, and moving it rewrites 4 files
# for no reason.
AX_VECTORS_AT    := 1762300800000
# The hand-written corpus README, carried across the regeneration that wipes the
# output directory — `federation-vectors` earned this the hard way: the
# documented "regenerate with the same command" workflow deleted the one file
# explaining the corpus, including its own Regenerating section.
AX_VECTORS_DOC   := /tmp/entity-browser-ax-vectors-README.md
# ⛔⛔ THE CLEANLINESS CHECK RUNS BEFORE THE WIPE, AND THE WIPE'S OWN DIRT IS
# WAIVED. Earned 2026-11-06, on the second-ever run of this target: the recipe
# wiped `published/` and THEN called `make site`, whose `check_build_pair`
# refuses on a dirty tree — and the wipe had just deleted 21 tracked files, so
# the target refused on dirt it created itself. It had therefore only ever worked
# ONCE: on the first cut, when `published/` was not yet tracked and deleting it
# left the tree clean. Every regeneration after that was impossible, which is
# exactly the workflow the corpus README promises a counterpart
# ("Regenerate with the SAME command").
#
# ⇒ `build-pair.sh --check` is called here, on the INTACT tree, where the
# question *"can anybody reproduce these bytes"* is still answerable — and the
# inner `make site` gets `ALLOW_DIRTY=1`, because by then the only uncommitted
# change in the tree is the `rm -rf` two lines up. A guard that fires on the
# state its own recipe produced is not a guard, and waiving it wholesale would
# have thrown away the real check with it.
.PHONY: app-exchange-vectors
app-exchange-vectors:
	@./tools/build-pair.sh --check
	@test -f $(AX_VECTORS)/README.md && cp $(AX_VECTORS)/README.md $(AX_VECTORS_DOC) || true
	rm -rf $(AX_VECTORS)/published
	$(MAKE) site OUT=$(AX_VECTORS)/published NO_SITES=1 ALLOW_DIRTY=1 \
	  APPS_DIST=$(AX_VECTORS)/source IDENTITY_SEED=$(AX_VECTORS_SEED) \
	  PUBLISHED_AT=$(AX_VECTORS_AT)
	@test -f $(AX_VECTORS_DOC) && mv $(AX_VECTORS_DOC) $(AX_VECTORS)/README.md || true
	@cd $(AX_VECTORS)/published && find . -type f | LC_ALL=C sort \
	  | xargs sha256sum > ../SHA256SUMS
	@echo ""
	@echo "  wrote $(AX_VECTORS)/published + SHA256SUMS — commit both."
	@echo "  Regenerate with the SAME command; ⭐ ANY diff now means the emitter"
	@echo "  changed. entity-core-rust K-3 landed (publish_root_with_prefix_at),"
	@echo "  AX_VECTORS_AT pins the instant, and the published root + signature"
	@echo "  are byte-stable along with everything else — so SHA256SUMS finally"
	@echo "  answers the question it was committed to answer."

# Lint, in-container: clippy + the UI ratchet gate (raw atoms / inline style
# literals / untokenized hex must match tools/ui-lint-baseline.txt — see
# tools/ui-lint.sh; migrations ratchet the baseline down in the same commit) +
# the i18n ratchet gate (raw UI-text literals in anchored positions must match
# tools/i18n-lint-baseline.txt — see tools/i18n-lint.sh; string migrations
# ratchet it down in the same commit) + the two i18n correctness gates:
# i18n_locale_check (catalogs vs the EN base) and i18n_callsite_check (every
# literal t("key") resolves, and passes the slots its template interpolates —
# a missing key renders the RAW KEY to the user, and keys are strings, so
# nothing else catches a rename that misses a call site).
#
# + i18n_untranslated_check, which is the CONTENT half and was added because the
# other two are all STRUCTURE: they reported "30 locales x 701 keys ... all
# clean" while 52 keys sat as verbatim English in all 13 non-Latin-script
# locales. It gates the one mechanical signal available (a translated value
# carries a character of its own script) and deliberately says nothing about the
# 17 Latin-script locales, where a cognate cannot be told from a skipped string.
#
# + `cargo clippy --features e2e --tests`, which is the only thing in ANY gate
# that compiles `tests/e2e_worker.rs`. That file is `#![cfg(feature = "e2e")]`,
# so `make test` compiles it to nothing (AGENTS.md says so) — and plain `cargo
# clippy` does not build test targets or enable the feature, so `make lint` had
# the same hole and nobody had said so. A ~25k-line suite that no gate
# type-checks surfaces its compile errors 11 minutes into a Selenium run, on the
# box that happens to have a grid. It needs NO grid to compile.
#
# Every clippy run is `-D warnings` (plan P3's floor, 2026-11-22): the warnings were
# brought to zero first, so one is a red, not a line nobody reads. `cargo clippy
# --tests` is its own run because the non-test and test builds warn differently.
# A native-only artifact (an arm that exists only on wasm) gets a
# `cfg_attr(not(target_arch = "wasm32"), allow(…))` with its reason, never a rewrite.
# ⭐ A NEW WINDOW IN THE SAFE SHAPE (PLAN-2026-11-20-a §5c): the view, its model (a `StateRecord`
# behind `WindowState`, every write a `Peers::rewrite`), its renderer, and every registration and
# census row. `make new-window NAME=snake_name [TITLE="Title Case"]`. Translating the title is yours.
.PHONY: new-window new-window-check
new-window:
	@python3 tools/new-window.py NAME=$(NAME) $(if $(TITLE),"TITLE=$(TITLE)",)

# The scaffold's proof: a probe window, scaffolded into a throwaway COPY of HEAD beside this tree,
# held to `make test`, `make lint` (its title given English stand-ins there, and only there) and
# `make wasm`. A copy with its own `git init`, not a `git worktree`: in the build container a
# worktree's `.git` names a host path that is not mounted, and every git-reading lint fails there
# (measured: tree-hygiene exit 128, ref-lint "could not look"). Removed whatever the result.
NW_CHECK_DIR := $(PARENT)/$(notdir $(CURDIR))-new-window-check
new-window-check:
	@rm -rf "$(NW_CHECK_DIR)" && mkdir -p "$(NW_CHECK_DIR)"
	@git archive HEAD | tar -x -C "$(NW_CHECK_DIR)"
	@cd "$(NW_CHECK_DIR)" && git init -q -b dev && git add -A && git -c user.name=new-window-check -c user.email=check@localhost commit -q -m "HEAD of $(notdir $(CURDIR))"
	@rc=0; ( cd "$(NW_CHECK_DIR)" && python3 tools/new-window.py NAME=scaffold_probe \
	   && python3 tools/new-window.py --stand-in-translations NAME=scaffold_probe \
	   && git add -A && git -c user.name=new-window-check -c user.email=check@localhost commit -q -m "scaffold_probe" \
	   && $(MAKE) --no-print-directory test && $(MAKE) --no-print-directory lint && $(MAKE) --no-print-directory wasm ) || rc=$$?; \
	 rm -rf "$(NW_CHECK_DIR)"; \
	 if [ $$rc -eq 0 ]; then echo ">>> new-window-check: PASS — a scaffolded window passes test, lint and wasm"; \
	 else echo ">>> new-window-check: FAIL (rc=$$rc)"; fi; exit $$rc

lint: image
#
# The linter tail is independent scripts, so it runs in parallel (tools/run-parallel.sh,
# B-132): output stays in this order, and every red is named, not just the first.
LINT_CHECKS := ./tools/ui-lint.sh ./tools/net-lint.sh ./tools/foreign-cache-lint.sh ./tools/cache-policy-lint.sh \
  "python3 tools/publish-doc-check.py" "python3 tools/share-prefix-check.py" "python3 tools/listing-arm-check.py" "python3 tools/open-grants-lint.py" "python3 tools/write-over-read-lint.py" "python3 tools/rewrite-ledger.py" \
  ./tools/ecf-lint.sh "python3 tools/fidelity-lint.py" ./tools/vocab-lint.sh ./tools/webrtc-slot-check.sh \
  ./tools/i18n-lint.sh "python3 tools/i18n_locale_check.py" "python3 tools/i18n_callsite_check.py" \
  "python3 tools/i18n_untranslated_check.py" "python3 tools/i18n_drift_check.py" \
  ./tools/agents-size-lint.sh ./tools/tree-hygiene.sh ./tools/structure-lint.sh "python3 tools/part-map.py --check" \
  "python3 tools/enforcement-lint.py" "python3 tools/src-path-lint.py" "python3 tools/doc-attr-lint.py" \
  "python3 tools/memory-index-check.py" "python3 tools/ref-lint.py" "python3 tools/rustlex.py" "python3 tools/new-window.py --check" \
  "python3 tools/lint-canaries.py" "python3 tools/package-export-lint.py" "python3 tools/substrate-claim-lint.py" \
  "python3 tools/derive-substrate-ops.py --check" "python3 tools/backlog-status.py --check" \
  "python3 tools/build-knob-lint.py --check" "python3 tools/state-ledger-lint.py" "python3 tools/focus-read-lint.py" "python3 tools/window-logic-lint.py" "python3 tools/convention-ns-lint.py" "python3 tools/peer-folders-lint.py" "python3 tools/peers-port-ratchet.py" "python3 tools/auto-reclaim.py --self-test" "python3 tools/domain-shrink-ratchet.py" "python3 tools/handoff-ruled-order-lint.py" "python3 tools/theme-token-lint.py"
lint: image
	@./tools/make-recipe-lint.sh
	$(call RUN,./tools/lockfile-check.sh && cargo clippy -- -D warnings && cargo clippy --tests -- -D warnings && cargo clippy --features e2e --tests -- -D warnings && $(foreach p,$(MEMBER_PKGS),cargo clippy -p $(p) --all-targets -- -D warnings &&) ./tools/run-parallel.sh $(LINT_CHECKS))

# Tier-1 fmt = autoformat (writes), in-container.
fmt: image
	$(call RUN,cargo fmt)

# Format verification (read-only) — the gate variant of `fmt`. Fails if any
# file isn't formatted, without writing. Not in `check` by default (kept fast
# + non-surprising); run in CI / before a release.
fmt-check: image
	$(call RUN,cargo fmt --check)

# Tier-1 check = the green gate: lint + BOTH test suites (main crate + the
# workspace-excluded src-tauri backend).
# `lint-tauri` is here and not only beside `test-tauri`: `test-tauri` already
# compiles the crate, so the clippy pass over the same graph is nearly free
# once it has run — and the gate that excluded 6k lines of the native host
# from every warning check should not also exclude them from "the green gate".
check: lint test test-tauri lint-tauri

# Tier-1 clean = remove the host-visible build OUTPUTS + run artifacts and the
# toolchain image. Leaves the expensive COMPILE CACHES intact (target/,
# target-publish/, src-tauri/target/ objects, and the cargo registry named
# volume $(CARGO_CACHE)) — `rm -rf` those by hand for a full cold reset.
# Cleaned: SPA bundles (dist*), the desktop app's isolated profile+cache
# (.tauri-home, .cache), and the AppImage/bundle output.
clean:
	rm -rf dist/ dist-publish/ .tauri-home/ .cache/ src-tauri/target/release/bundle/ $(ARTIFACTS)/
	-podman rmi $(IMAGE)

# Every `CORE_RUST_REF=` campaign leaves its own cargo dir (`target-pin-<sha>`,
# and `src-tauri/target-pin-<sha>` for the shell), 2–42 GB each, and nothing
# removed them. 2026-11-30 (e): thirty of them filled the disk mid-build (19 MB
# free) and a pinned run died on ENOSPC. They are caches: a pin rebuilds on demand.
#   make pin-clean                 # every pinned build dir
#   make pin-clean KEEP=7b1fc80    # all but the dirs for that pin
pin-clean:
	@for d in target-pin-* src-tauri/target-pin-*; do \
	  [ -d "$$d" ] || continue; \
	  case "$$d" in *target-pin-$(KEEP)*) [ -n "$(KEEP)" ] && { echo "keep  $$d"; continue; } ;; esac; \
	  echo "rm    $$d"; rm -rf "$$d"; \
	done; df -h . | tail -1

# DEMO bakes the `demo-apps` fixtures (War, Calculator, and the L5 demos **Ping**
# + **Life**) into the debug build so a plain `make serve` / `make tauri-run` can
# render + launch them without a live origin — the fast way to actually *use* the
# L5 app-host (open the Apps window → "Life (L5)"). **ON by default** for now (dev
# convenience); `make wasm DEMO=0` turns it off. Only the DEBUG `wasm` target is
# affected — `wasm-release` / `build-serve` stay clean, so the SHIPPING artifact
# never bakes fixtures (real deployments serve apps off a registered origin). When
# we bundle/ship for real we revisit this default. (Same feature the e2e uses; see
# views/games ensure_demo_set.)
DEMO ?= 1
WASM_FEATURES ?=
ifeq ($(DEMO),1)
WASM_FEATURES += --features demo-apps
endif

# WASM debug build → dist/. Single bundle for both Direct (default)
# and Worker (`?worker=1`) modes — capability detection at boot picks
# Worker automatically when available and falls back to Direct on
# failure (Stage 1B). `DEMO=1` bakes the demo apps (incl. the L5 demos).
wasm:
	@DIST='$(DIST)' TARGET_DIR='$(TARGET_DIR)' EXTRA_RUN_ENV='$(EXTRA_RUN_ENV)' ./tools/build-lock.sh $(MAKE) --no-print-directory _wasm

_wasm: image
	$(call RUN,trunk build $(WASM_FEATURES) --dist $(DIST) && ./tools/check-dist.sh $(DIST) && ./tools/build-stamp.sh $(DIST))

# Alias — `make build` is the conventional bare-box entry point across the repo group.
build: wasm

# WASM release build → dist/. Factored into a variable because `dist` and
# `dist-web` run the SAME frontend build through the NATIVE-aware runner —
# one definition, so a release artifact can never be built from a different
# frontend command than `make wasm-release` produces.
# WASM_OPT=0: skip trunk's `wasm-opt -Oz` (desktop builds; ~337 s of 419, B-130).
# Otherwise wasm-opt runs through a content-addressed cache (tools/wasm-opt-cache):
# trunk re-optimizes on every release build, 208 s of a 211 s no-op (B-132). A hit is
# the output for those exact bytes; WASM_OPT_CACHE=0 bypasses it.
# WASM_PROFILE=<cargo profile> overrides `release` (tauri-apps uses `desktop`, Cargo.toml).
WASM_RELEASE_CMD := PATH=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/tools/$(if $(filter 0,$(WASM_OPT)),wasm-opt-off,wasm-opt-cache):$$PATH $(if $(filter 0,$(WASM_OPT_CACHE)),WASM_OPT_CACHE=0 ,)trunk build --release $(if $(WASM_PROFILE),--cargo-profile $(WASM_PROFILE),) --dist $(DIST) && ./tools/check-dist.sh $(DIST) && ./tools/build-stamp.sh $(DIST)
wasm-release:
	@DIST='$(DIST)' TARGET_DIR='$(TARGET_DIR)' EXTRA_RUN_ENV='$(EXTRA_RUN_ENV)' ./tools/build-lock.sh $(MAKE) --no-print-directory _wasm-release

_wasm-release: image
	$(call RUN,$(WASM_RELEASE_CMD))

# Execute the upstream wasm-worker-protocol crate's `#[wasm_bindgen_test]`
# suites (v11_wire_shape, …). That crate is `#![cfg(target_arch = "wasm32")]`,
# so `make test` cannot see these — they need a wasm runner. Charter bars Node
# from the build toolchain, but an EPHEMERAL container may pull one purely to
# run a test: this fetches node 22 (18 is too old for wasm-bindgen's GC glue —
# see the script) + the version-matched runner, writes only to /tmp. Needs
# network. Not part of the `make lint`/`make test` gate; run it when the wire
# shape changes. Verified 2026-08-03: v11_wire_shape 8/8 green.
wasm-test-protocol: image
	$(call RUN,sh tools/e2e/run-protocol-wasm-tests.sh)

# Deploy-staleness guard: verify dist/ is internally consistent (index.html
# references only bundles that exist + are non-empty). Catches the class
# `make e2e-worker` can't — see the SW-cache-and-durability review.
check-dist:
	@./tools/check-dist.sh

# Phase 0c — frame-time measurement build. Same as `wasm` but with the
# `measurement` cargo feature, which enables per-frame L0-call counters
# logged to the browser console (src/base/frame_counters.rs). Use with
# `make serve` and a representative working session to gather counts
# before Phase 1 freezes the cache API.
wasm-measurement: image
	$(call RUN,trunk build --features measurement --dist $(DIST))

# Display passthrough for the e2e's Tauri phases (14 / 15.6): the desktop
# binary needs a window server or GTK dies at init, so hand the container
# the host's display socket when one exists — same plumbing as RUN_GUI,
# minus --userns=keep-id (the cargo caches in the image are root-owned, and
# rootless podman already maps container-root to the invoking user, so the
# socket is accessible without it — verified on this Wayland host). With no
# display this expands empty and the Tauri phases self-skip LOUDLY
# (display-gated in tests/e2e_worker.rs) instead of failing the suite red;
# the port is never an issue either way (the test launches the desktop with
# both ENTITY_BROWSER_*_PORT=0 — any free port — and reads ws_addr from the
# READY line).
# ⛔ OPT-IN since 2026-11-25: E2E_DISPLAY=1. Until then a display in the caller's
# environment was enough to run the Tauri WebView leg, which is a standing red on
# this host (bisected 2026-09-03, `memory/testing-and-the-gates`). The memory entry
# naming the headless spelling was missed by two sessions running in a row, each
# reporting a false red. So headless is the default and the leg is asked for by name.
E2E_DISPLAY ?=
E2E_DISPLAY_ARGS = $(if $(filter 1,$(strip $(E2E_DISPLAY))),$(shell \
  if [ -n "$$WAYLAND_DISPLAY" ] && [ -S "$$XDG_RUNTIME_DIR/$$WAYLAND_DISPLAY" ]; then \
    echo "--security-opt label=disable -e XDG_RUNTIME_DIR=/tmp/xdg -e WAYLAND_DISPLAY=$$WAYLAND_DISPLAY -e GDK_BACKEND=wayland -v $$XDG_RUNTIME_DIR/$$WAYLAND_DISPLAY:/tmp/xdg/$$WAYLAND_DISPLAY $(if $(wildcard /dev/dri),--device /dev/dri,) -e WEBKIT_DISABLE_DMABUF_RENDERER=1 -e WEBKIT_DISABLE_COMPOSITING_MODE=1"; \
  elif [ -n "$$DISPLAY" ]; then \
    echo "--security-opt label=disable -e DISPLAY=$$DISPLAY -e GDK_BACKEND=x11 -v /tmp/.X11-unix:/tmp/.X11-unix $(if $(wildcard /dev/dri),--device /dev/dri,) -e WEBKIT_DISABLE_DMABUF_RENDERER=1 -e WEBKIT_DISABLE_COMPOSITING_MODE=1"; \
  fi),)

# E2E browser test (exercises Worker mode via `?worker=1`). Requires
# the Selenium-firefox container running on :4444 — see
# tools/e2e/README.md. The test prints the full captured browser
# console under --nocapture, so this is the primary diagnostic path
# without manual browser refresh.
#
# Narrowing the run (full suite is ~4.5 min; see tools/e2e/README.md §Filtering):
#   make e2e-worker T=frontend_idb        # only tests whose name contains this
#   make e2e-worker UNTIL=20              # monolith stops after Phase 20
#   make e2e-worker SKIP_BUILD=1          # reuse dist/ — skip the trunk rebuild
#   make e2e-worker T=on_the_worker_arm E2E_EXTRA=--ignored   # run the #[ignore]d gates
#   make e2e-worker E2E_FEATURES=demo-apps,probes,audit-worker-reads   # break-glass lamp on
# `make e2e-phases` lists the phase labels UNTIL accepts.
E2E_UNTIL_ENV = $(if $(strip $(UNTIL)),-e E2E_UNTIL=$(strip $(UNTIL)),)

# Extra arguments after cargo test's `--`. The knob exists because two
# `#[ignore]`d gates' doc comments already INSTRUCTED a reader to pass
# `E2E_EXTRA='--ignored'` and make silently ignores an unknown variable — so
# that invocation ran the *default* filter, reported `0 passed; 2 ignored`, and
# read as a green run of the very gates it was meant to execute. AP37: a
# documented invocation is a coupling no compiler maintains.
E2E_EXTRA ?=

# Cargo features for the e2e `dist/` build. `demo-apps` and `probes` are
# load-bearing (the launcher phase; the `?revision_probe` / `?share_probe` /
# `?commit_probe` phases, which a default build no longer carries — `B-163`);
# override to ADD to them, never to replace them — e.g.
# `E2E_FEATURES=demo-apps,probes,audit-worker-reads` turns on the unsubscribed-read
# lamp (`peers_worker::warn_if_unsubscribed`) for a diagnostic run.
#
# Deliberately NOT `WASM_FEATURES`: that name is taken, by `make wasm`, and it
# holds the whole `--features X` FLAG rather than a feature list. Reusing it
# produced `trunk build --features --features demo-apps` and a clap error — a
# cheap collision, and the reason this comment names the distinction instead of
# leaving the next reader to rediscover it.
E2E_FEATURES ?= demo-apps,probes

# Hard wall-clock cap on an e2e run (see the `timeout` note in e2e-worker).
# Measured 2026-09-15: the serial suite (78 tests, --test-threads=1) runs ~15 min
# on this box — it was ~285 s when this cap was set, and at 15m it killed the LAST
# test of every healthy run, which reads as a hang and is not one. 35m keeps it a
# hang detector. The wall time is the serial design (one session, one :8092),
# not CPU or memory; sharding is the fix for that. Override: E2E_TIMEOUT=25m.
E2E_TIMEOUT ?= 35m
# Preflight: the suite's own connect error is good, but it only surfaces on the
# far side of the trunk build — a minute burnt on the commonest mistake. Probe
# :4444 first (in-container python3, so the host still needs only make+podman).
#
# WEBDRIVER ?= a PRIVATE grid. This box routinely carries other seats' Selenium
# containers on the default :4444, and `setup()` reaps EVERY session on whatever
# grid it is pointed at — so a shared grid both corrupts this run and takes the
# other seat's work down. Point this at your own and nothing is shared:
#   podman run -d --rm --name e2e-firefox-mine --network=host \
#     docker.io/selenium/standalone-firefox:149.0.2-geckodriver-0.36.0-20260404 \
#     --port 4455
#   make e2e-worker WEBDRIVER=http://localhost:4455
# The preflight probes the SAME url it hands the suite — probing :4444 while the
# suite dialled somewhere else is a green preflight for a grid nobody uses.
WEBDRIVER ?= http://localhost:4444
E2E_WD_ENV = -e E2E_WEBDRIVER_URL=$(strip $(WEBDRIVER))

# E2E_HTTP_PORT / E2E_BLACKHOLE_PORT — the two fixed, well-known ports every seat
# on this box shares, and the ONLY way to move them off a collision.
#
# THEY WERE NEVER FORWARDED INTO THE CONTAINER. `make e2e-worker E2E_HTTP_PORT=8490`
# set a make variable and nothing else: the suite runs via $(call RUN,…), the test
# binary inside reads `std::env::var("E2E_HTTP_PORT")`, found nothing, and took its
# 8092 default. So the documented isolation spelling — printed by
# `refuse_if_port_is_already_served` itself, and recorded in GOTCHAS under the
# commit that added it — silently did not isolate anything.
#
# Measured 2026-09-17, on a LIVE run: another seat's `make e2e-worker
# WEBDRIVER=http://localhost:4455 E2E_HTTP_PORT=8490 SKIP_BUILD=1` had a child
# `python3 -m http.server 8092 --directory dist`. They had done everything right.
#
# That makes 487b100e's refusal a dead end rather than a guard: you are refused,
# told how to move the port, and the way out does not work. AP37 — a documented
# invocation is a coupling no compiler maintains; run it before you write it down.
E2E_PORT_ENV = $(if $(strip $(E2E_HTTP_PORT)),-e E2E_HTTP_PORT=$(strip $(E2E_HTTP_PORT)),) \
               $(if $(strip $(E2E_BLACKHOLE_PORT)),-e E2E_BLACKHOLE_PORT=$(strip $(E2E_BLACKHOLE_PORT)),)
#
# It also REPORTS an occupied slot rather than refusing on one: `setup()` reaps
# stale sessions, so a slot left behind by a failing test is recoverable and
# refusing would block the runs the reaper exists to rescue. What it must not do
# is stay silent — an occupied slot otherwise surfaces four minutes later as the
# stall watchdog naming whichever phase happened to be running.
E2E_PREFLIGHT = python3 tools/e2e/wait-grid.py $(strip $(WEBDRIVER)) --preflight

# ---------------------------------------------------------------------------
# `make e2e-grid` — stand up a FRESH, correctly-configured Selenium node.
#
# It exists because the hand-rolled `podman run …/standalone-firefox` this file
# used to print is WRONG in one invisible way: it inherits podman's default
# **64 MB… in practice 512 MB — /dev/shm**, and Firefox renders through shared
# memory. Under that ceiling a content process dies mid-test, which surfaces as
# an assertion failing in whatever phase happened to be running — i.e. as
# failures that MOVE between unrelated subsystems and each pass when run alone.
# That is the signature this box has been reporting as "flaky tests" for weeks.
# Selenium's own image documentation calls `--shm-size=2g` the requirement, not
# a tuning knob.
#
# The second reason is age: a node left up for days accumulates profile and
# memory state. `e2e-grid` always REPLACES, so a run starts from a cold browser.
#
# GRID_PORT moves ALL THREE ports — HTTP plus the two ZeroMQ event-bus ports.
# Moving only the HTTP one collides on the bus and the container dies with
# `ZMQException: Address already in use`, which reads as "the image is broken".
SELENIUM_IMAGE ?= docker.io/selenium/standalone-firefox:149.0.2-geckodriver-0.36.0-20260404@sha256:12b6b31f82b56b3d38574a6b33fd533f5020f26a13c1887e5320246eca776c54
GRID_PORT      ?= 4444
GRID_NAME      ?= e2e-firefox$(if $(filter-out 4444,$(GRID_PORT)),-$(GRID_PORT),)
GRID_SHM       ?= 2g
.PHONY: e2e-grid e2e-grid-down
e2e-grid: image
	# ⛔ REFUSE IF SOMEBODY ELSE HOLDS THE PORT — added 2026-10-26, after this
	# target printed `READY after 1s` for a node it had never started.
	#
	# ⚠⚠ **This check runs BEFORE the `podman rm -f` below, and the order is the
	# point.** The first cut of it ran after, so a refused invocation had
	# already destroyed the caller's grid — and since `e2e-grid` is the thing
	# you reach for when a grid looks wrong, that turned a wrong guess into a
	# killed in-flight suite. Measured by doing it, to a 16-minute run.
	# ⇒ **A refusal must change nothing.**
	#
	# `--network=host` means the container does not get the port; it ASKS for it,
	# loses to whoever has it, and exits. `--rm` then deletes the corpse. The
	# wait below polls a URL, so a foreign Selenium on the same port answers it
	# and the target reports success — a green line for a grid that is not yours,
	# which is the whole "a check reporting clean while switched off" shape.
	#
	# It cost a full 16-minute `e2e-worker` run driven by another seat's
	# `perf-firefox` (unknown `/dev/shm`, so the three failures it reported are
	# unattributable), and `setup()` reaps EVERY session on the grid it is
	# pointed at — so the collision takes the other seat's work down too. See
	# `WEBDRIVER ?=` above, which warned about the sharing but not about this
	# target hiding it.
	@# A non-default GRID_PORT also takes GRID_PORT-2 / -1 for the event bus (below), so all
	@# three are checked: `GRID_PORT=4483` beside a grid on :4481 lost its bus port, the node
	@# exited at once, and the only report was *never became ready* (2026-11-15).
	@for p in $(GRID_PORT) $(if $(filter-out 4444,$(GRID_PORT)),$$(( $(GRID_PORT) - 2 )) $$(( $(GRID_PORT) - 1 )),); do \
	  if ss -ltn 2>/dev/null | grep -qE "(^|[^0-9:]):$$p[^0-9]"; then \
	  echo ">>> REFUSING: something already listens on :$$p (GRID_PORT=$(GRID_PORT) needs it) and it is not ours."; \
	  echo "    podman ps --format '{{.Names}} {{.Ports}}' | grep $(GRID_PORT)"; \
	  echo "    Use your own:  make e2e-grid GRID_PORT=4466"; \
	  echo "    then point the suite at it:  make e2e-worker WEBDRIVER=http://localhost:4466"; \
	  echo "    ⚠ Do NOT remove a container you did not start — other seats run here."; \
	  echo "    ⚠ If the listener is YOUR OWN $(GRID_NAME) serving a run in flight,"; \
	  echo "      this refusal just saved it: \`make e2e-grid-down GRID_PORT=$(GRID_PORT)\` first,"; \
	  echo "      deliberately, once you are sure nothing is using it."; \
	  exit 1; \
	fi; done
	@podman rm -f $(GRID_NAME) >/dev/null 2>&1 || true
	@podman run -d --rm --name $(GRID_NAME) --network=host --shm-size=$(GRID_SHM) \
	  -e SE_NODE_MAX_SESSIONS=1 -e SE_NODE_SESSION_TIMEOUT=300 \
	  $(if $(filter-out 4444,$(GRID_PORT)),\
	    -e SE_OPTS="--port $(GRID_PORT)" \
	    -e SE_EVENT_BUS_PUBLISH_PORT=$$(( $(GRID_PORT) - 2 )) \
	    -e SE_EVENT_BUS_SUBSCRIBE_PORT=$$(( $(GRID_PORT) - 1 )),) \
	  $(SELENIUM_IMAGE) >/dev/null
	@printf '>>> %s on :%s (shm %s, fresh)' "$(GRID_NAME)" "$(GRID_PORT)" "$(GRID_SHM)"
	# The wait runs IN THE IMAGE, so the host still needs only make + podman.
	@$(call RUN,python3 tools/e2e/wait-grid.py http://localhost:$(GRID_PORT),--network host) \
	  || { podman logs --tail 20 $(GRID_NAME) 2>/dev/null || true; exit 1; }
	# ⚠ And the URL answering is not evidence the CONTAINER is ours: assert it
	# by name, after the wait, so a node that died and left a foreign one
	# responding cannot pass.
	@podman ps --filter name='^$(GRID_NAME)$$' --format '{{.Names}}' | grep -qx '$(GRID_NAME)' \
	  || { echo ">>> FAILED: :$(GRID_PORT) answers but $(GRID_NAME) is not running — that grid is somebody else's."; exit 1; }

e2e-grid-down:
	@podman rm -f $(GRID_NAME) >/dev/null 2>&1 && echo ">>> removed $(GRID_NAME)" || echo ">>> $(GRID_NAME) was not running"

e2e-worker: image
	@# ⛔ NAME THE GRID (2026-11-25). The `WEBDRIVER ?=` default is :4444, which
	@# other seats on this box hold, and `setup()` reaps every session on the grid
	@# it is pointed at. Memory said so; a session still ran on it. A default that
	@# is the wrong answer here is refused, not warned about. Naming :4444
	@# explicitly is allowed: it is then a choice, not an inheritance.
ifeq ($(origin WEBDRIVER),file)
	@echo ">>> REFUSING: no WEBDRIVER named. :4444 is shared on this box, and the suite reaps every"
	@echo "    session on the grid it uses. Stand up your own and name it:"
	@echo "      make e2e-grid GRID_PORT=4466 && make e2e-worker WEBDRIVER=http://localhost:4466"
	@echo "    (or WEBDRIVER=http://localhost:4444 if you are sure that grid is yours)"
	@exit 2
endif
ifeq ($(filter 1,$(strip $(E2E_DISPLAY))),)
	@echo ">>> headless: the Tauri WebView phases SKIP. E2E_DISPLAY=1 runs them (standing red on this host)."
else
	@echo ">>> E2E_DISPLAY=1: the Tauri WebView phases run$(if $(strip $(E2E_DISPLAY_ARGS)),, — but NO display was found, so they skip anyway)."
endif
	@$(call RUN,$(E2E_PREFLIGHT),--network host)
	# The e2e dist is built WITH `--features demo-apps`: the launcher→player
	# e2e (Phase 2h.2) needs a deterministic baked app (war/calculator) to
	# render + launch without a live origin. demo-apps is OFF in every
	# release/serve/tauri build — no fake apps are shipped (see Cargo.toml
	# [features]) — so this is the ONE build that bakes them.
	#
	# SKIP_BUILD=1 reuses whatever is in dist/. It is a DEV shortcut only: if
	# dist/ was last built by `make wasm` it has NO demo-apps, and Phase 2h.2
	# fails for that reason and not a real one. Never use it for a gate run.
ifeq ($(strip $(SKIP_BUILD)),)
	# `build-stamp.sh` is part of the build, not a nicety of `make wasm`: the C5
	# gate (`the_app_reports_the_build_it_is_running`) asserts the app's logged
	# build id against the stamp in `dist/index.html`. Omitting it here made that
	# gate pass only on a `dist/` inherited from a previous `make wasm` and fail
	# on a clean run of its OWN target — green by inheritance, which is the
	# shape of a gate that is not really a gate.
	$(call RUN,trunk build --features $(strip $(E2E_FEATURES)) --dist $(DIST) && ./tools/check-dist.sh $(DIST) && ./tools/build-stamp.sh $(DIST))
else
	@echo ">>> SKIP_BUILD=1 — reusing the existing $(DIST)/ (NOT a gate-grade run)"
	@./tools/check-dist.sh $(DIST)
	# `check-dist.sh` asks whether the artifact set is INTERNALLY consistent. It
	# cannot ask whether the artifact corresponds to the CHECKOUTS, and that is
	# the question `SKIP_BUILD=1` makes urgent: the kernel is a path dependency
	# with no cross-repo lockfile, owned by a seat that shares this box, so a
	# reused `dist/` can have been compiled against a kernel that has since
	# moved. In 2026-10-01 it was, and the result was a clean, repeatable, false
	# 3/3-vs-3/3 regression. --strict: a reused bundle that does not match the
	# tree is refused here rather than silently measured.
	@./tools/dist-pair-check.sh $(DIST) --strict
endif
	# --features e2e: the e2e_worker suite is `#![cfg(feature = "e2e")]`, so it
	# compiles to nothing (and `make test` stays bare-box green) UNLESS the
	# feature is on. This target turns it on; it needs Selenium on :4444.
	# --test-threads=1: the e2e tests share one Selenium session + http port,
	# so they must run serially (the main boot test + the multi-tab guard test).
	# In-container (podman+make only); --network host so the test reaches the
	# Selenium container on :4444 and Selenium reaches the test's :8092 server.
	# $(T) is cargo's own substring filter over test names; UNTIL rides in as
	# E2E_UNTIL and cuts the monolith short (see tests/e2e_worker.rs PHASE_ORDER).
	#
	# `timeout` is the OUTERMOST of three guards, and the only one that survives
	# a wedge in the layers below it (cargo itself, the container, a hung
	# socket). Inside it: the suite's stall watchdog (E2E_STALL_SECS, names the
	# stuck phase — the diagnosis you actually want) and the WebDriver
	# script/pageLoad timeouts. A healthy full run is ~15 min (2026-09-15), so E2E_TIMEOUT
	# never fires on one; it exists so a hang FAILS instead of sitting silent
	# forever in CI or an agent loop. --signal=KILL because a wedged podman
	# child may not honour TERM.
	# ⛔ The nested fixtures run a SNAPSHOT of the bin's test binary, built here
	# before the suite starts (`tools/e2e/fixture-bin.sh`), so an edit to `src/`
	# during a run cannot reach them (the trap that broke 11 baseline rows).
	$(call RUN,E2E_FIXTURE_BIN=$$(./tools/e2e/fixture-bin.sh) && export E2E_FIXTURE_BIN && echo "fixtures: $$E2E_FIXTURE_BIN" && timeout --signal=KILL $(E2E_TIMEOUT) cargo test --features e2e --test e2e_worker $(strip $(T)) -- --nocapture --test-threads=1 $(strip $(E2E_EXTRA)),--network host $(E2E_DISPLAY_ARGS) $(E2E_UNTIL_ENV) $(E2E_WD_ENV) $(E2E_PORT_ENV) -e E2E_TAURI_BIN=$(TAURI_BIN) $(if $(strip $(UPGRADE_FROM_DIST)),-e E2E_UPGRADE_FROM_DIST=$(strip $(UPGRADE_FROM_DIST)),))

# === e2e-upgrade — a profile the REAL 0.10.0 wrote, booted on this build (B-174) ===
# The old build is `release/0.10.0` over core-rust `bfe4b99`, built in a sibling
# worktree (its path deps resolve against the sibling `entity-core-rust`, and the
# pin mounts the right kernel over it):
#
#   git worktree add --detach "$$(cd .. && pwd)/entity-browser-rust-v010" origin/release/0.10.0
#   make -C ../entity-browser-rust-v010 wasm CORE_RUST_REF=bfe4b99
#   make e2e-upgrade WEBDRIVER=http://localhost:<yours> CORE_RUST_REF=<ref>
#
# ⚠ Use an ABSOLUTE path for the worktree: `git -C <repo> worktree add <rel>`
# resolves `<rel>` against `<repo>`, and lands it inside this tree.
UPGRADE_FROM_DIST ?= ../entity-browser-rust-v010/dist
.PHONY: e2e-upgrade
e2e-upgrade:
	@test -f $(UPGRADE_FROM_DIST)/index.html || { \
	  echo "FATAL: no 0.10.0 build at $(UPGRADE_FROM_DIST). Build it (see the comment above"; \
	  echo "       this target in the Makefile), or set UPGRADE_FROM_DIST."; exit 1; }
	@$(MAKE) --no-print-directory e2e-worker T=a_profile_written_by_0_10_0 E2E_EXTRA=--ignored UPGRADE_FROM_DIST=$(UPGRADE_FROM_DIST)

# The MULTI-HOST federation origin — the publisher on its own host, so a
# consumer's fetches are real network hops rather than loopback ones. Prints the
# two strings a consumer needs (`E2E_FED_ORIGIN`, `E2E_FED_REGISTRY`); the e2e's
# `federation_target()` reads them and refuses a loopback origin.
#
# `federation-multihost` stands the rig up and prints the consumer's environment
# (logs go to stderr, so stdout is pure `KEY=value`); `DOWN=1` tears it down.
# `e2e-federation` is the GATE: rig up → the browser walk against it → rig down,
# with the teardown running whatever the result, so a red run does not leave
# three containers and a network behind.
federation-multihost:
	@bash tools/e2e/federation-multihost.sh $(if $(DOWN),down,up)

# The multi-host gate. Deliberately NOT part of `e2e-worker`: it needs its own
# network and its own browser, and folding it in would make the everyday suite
# depend on both. Run it before claiming the naming chain works off loopback.
e2e-federation: image
	@bash tools/e2e/federation-multihost.sh up > $(FEDENV)
	@cat $(FEDENV)
	# The rig's stdout becomes `-e` flags, so a line that is not KEY=value becomes
	# a bogus env var on the test container. That is not hypothetical: `podman
	# exec -d` printed its exec ID here and shipped `-e <64-hex>` for one run.
	# Cheap check, and it fails the gate instead of quietly mis-configuring it.
	@grep -qvE '^[A-Z0-9_]+=' $(FEDENV) && { echo "FATAL: non-KEY=value line in $(FEDENV):"; cat $(FEDENV); exit 1; } || true
	@set -e; trap 'bash tools/e2e/federation-multihost.sh down >/dev/null 2>&1' EXIT; \
	 $(MAKE) --no-print-directory e2e-federation-run \
	   EXTRA_RUN_ENV="$$(sed 's/^/-e /' $(FEDENV) | tr '\n' ' ')"

FEDENV = target/federation-multihost.env

# The inner half — never call directly; `e2e-federation` supplies the env.
# `--network host` so cargo reaches the browser's published control port; the
# browser's own fetches do not come back this way, they stay on the bridge.
e2e-federation-run:
	$(call RUN,timeout --signal=KILL $(E2E_TIMEOUT) cargo test --features e2e \
	  --test e2e_worker a_name_resolves_cross_origin -- --nocapture --test-threads=1,--network host)

# THE CROSS-IMPL MULTI-HOST LEG — C-7 / `COHORT-OPEN-ITEMS` §1b.
#
# `e2e-federation` closed the TOPOLOGY half: three containers, three distinct
# addresses, a real hop. What it cannot close is the CDN-corridor meta-rule it
# cites, because both ends of that chain are our code — one implementation
# consuming its own emitter across two hosts. This target supplies the other
# implementation: `entity-core-go`'s publisher, stood up through THEIR OWN
# published interface (`scripts/federation-publish.sh`), consumed by our reader.
#
# Two things are deliberate. The test container joins **go's** bridge
# (`--network`), because under rootless podman the host has no route into one —
# so the socket in `crossimpl_go_live.rs` is the consumer's vantage, not an
# orchestrator's. And the contract is renamed `FED_* → GO_FED_*` on the way in,
# so it cannot collide with our own federation rig's variables in a shell that
# has both.
#
# Prerequisite it does NOT hide: go's script builds their binary with the host's
# `go` toolchain. That is one more host tool than this repo's `make + podman`
# floor, and it belongs to their leg, not ours.
GO_REPO   ?= $(PARENT)/entity-core-go
GO_FED_NET ?= entity-go-fed
GOFEDENV   = target/crossimpl-go.env

crossimpl-go: image
	@test -x $(GO_REPO)/scripts/federation-publish.sh || { \
	  echo "FATAL: no $(GO_REPO)/scripts/federation-publish.sh — this leg consumes"; \
	  echo "       entity-core-go's own publisher; it does not reimplement one."; exit 1; }
	@mkdir -p target
	@bash $(GO_REPO)/scripts/federation-publish.sh up > $(GOFEDENV)
	@cat $(GOFEDENV)
	# Same guard as the federation rig, for the same reason: this stdout becomes
	# `-e` flags, and one non-KEY=value line becomes a bogus env var.
	@grep -qvE '^[A-Z0-9_]+=' $(GOFEDENV) && { echo "FATAL: non-KEY=value line in $(GOFEDENV):"; cat $(GOFEDENV); exit 1; } || true
	@set -e; trap 'bash $(GO_REPO)/scripts/federation-publish.sh down >/dev/null 2>&1' EXIT; \
	 bash $(GO_REPO)/scripts/federation-publish.sh probe; \
	 $(MAKE) --no-print-directory crossimpl-go-run \
	   EXTRA_RUN_ENV="$$(sed -e 's/^FED_/GO_FED_/' $(GOFEDENV) | sed -e 's/^/-e /' | tr '\n' ' ')"

# The inner half — never call directly; `crossimpl-go` supplies the env and the
# teardown. Without `GO_FED_ORIGIN` the gates skip loudly rather than passing.
crossimpl-go-run:
	$(call RUN,cargo test crossimpl_go_live -- --include-ignored --nocapture --test-threads=1,--network $(GO_FED_NET))

# === app-listing-check — WHAT A FRESH VISITOR'S APPS LIST HOLDS, counted (B-282) ===
# Per domain: the deployment document's origins, each publisher's catalog asked
# through its signed root (B-280), and the list `read_launcher` builds — listed
# vs declared per publisher, and any `{set}/{id}` listed twice. Fails on a
# mismatch, a duplicate, or a publisher that could not be asked. Live: curl from
# inside the image, a fresh profile, this host's view.
#   make app-listing-check DOMAINS="entitychurch.org ecdeos.org"
.PHONY: app-listing-check
app-listing-check: image
	@test -n "$(DOMAINS)" || { echo '!! DOMAINS= is required, e.g. make app-listing-check DOMAINS="entitychurch.org"'; exit 2; }
	$(call RUN,cargo test --lib app_listing_live -- --include-ignored --nocapture --test-threads=1,-e APP_LISTING_DOMAINS="$(DOMAINS)")

# === crossimpl-files — FILES-READ-THROUGH-THE-FOLDER between two hosts =======
# `A-23b-3`. An entity-workbench-go files host (`tools/crossimpl/files-host`,
# their shell's own substrate) grants our reader ONE of its two folders, with
# A5-1's grant and no `-open-access`; our reader dials it over ws and asks for
# the other folder's file through every road. No road may return its bytes, and
# the shared folder's must arrive. One direction: their reader against our host
# is not built. The pair is printed first. `XI_FILES_PORT` moves the port.
.PHONY: crossimpl-files
XI_FILES_PORT ?= 9321
crossimpl-files: image
	@set -e; trap 'XI_FILES_PORT=$(XI_FILES_PORT) bash tools/crossimpl/files-host/rig.sh down' EXIT; \
	 XI_FILES_PORT=$(XI_FILES_PORT) bash tools/crossimpl/files-host/rig.sh up; \
	 $(MAKE) --no-print-directory crossimpl-files-run
crossimpl-files-run:
	$(call RUN,cargo test crossimpl_files -- --include-ignored --nocapture --test-threads=1,--network host -e XI_FILES_STATE=target/crossimpl-files -e XI_FILES_WS=ws://127.0.0.1:$(XI_FILES_PORT)/ws)

# === crossimpl-wb-feed-live — the FIRST live cross-impl connection ===========
# ============================================================================
# A real browser dials a real `entity-workbench-go` peer over WebSocket and
# reads its feed out of its LIVE tree. Every other cross-impl gate here is
# *bytes somebody published* — a directory, or a signed root at an origin. This
# one opens a connection to the other implementation's peer, which nothing in
# this ecosystem had done.
#
# Three containers: THEIR `entity-shell` (a ws listener + N `post`s), our
# `cors-serve.py` over `dist/`, one Selenium Firefox. The author is built from
# their tree and never reimplemented — same boundary and same hard failure as
# `crossimpl-go`.
#
# ⚠ **PIN THE COUNTERPART'S KERNEL.** `entity-workbench-go` links
# `entity-core-go` by path with no cross-repo lockfile, exactly as we link
# `entity-core-rust` — so "the author is workbench-go at X" is HALF a posture.
# Measured 2026-10-02: two runs 44 minutes apart, both named refs unchanged,
# one green and one refused at `hello`, because core-go's protocol handler was
# edited (then committed as `0d70141`) in between. `XI_CORE_GO_REF=<ref>`
# archives both trees at a ref into `target/` and builds there; unpinned runs
# say so in their own output and are for iterating only.
#
#   make crossimpl-wb-feed-live                         # the checkouts as they are
#   make crossimpl-wb-feed-live XI_CORE_GO_REF=HEAD      # reproducible
#   make crossimpl-wb-feed-live XI_FALSIFY=no-listener   # the neuters — must FAIL
#   make crossimpl-wb-feed-live XI_FALSIFY=wrong-peer
#   make crossimpl-wb-feed-live XI_SLOT=1                # a parallel seat
#
# Host prerequisite it does NOT hide: `go`, because the author is THEIR
# implementation built from THEIR tree with THEIR `replace` directives. Same
# honest exception `crossimpl-go` already makes, and it belongs to their leg.
.PHONY: crossimpl-wb-feed-live
crossimpl-wb-feed-live: image
	@command -v podman >/dev/null 2>&1 || { echo ">>> crossimpl-wb-feed-live SKIPPED: no podman"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	@echo ">>> crossimpl-wb-feed-live: a browser dials an entity-workbench-go peer and reads its feed LIVE"
	@rc=0; CONTAINER_SRC_ROOT=$(CONTAINER_SRC_ROOT) bash tools/e2e/crossimpl-live/rig.sh || rc=$$?; \
	 bash tools/e2e/crossimpl-live/rig.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then \
	   echo ">>> crossimpl-wb-feed-live: PASS — their entries crossed a live connection, and the LIVE leg served them"; \
	 else \
	   echo ">>> crossimpl-wb-feed-live: FAIL (rc=$$rc) — read the \`connect\` line FIRST: a refusal"; \
	   echo "    before the feed rows is NOT a feed finding, and the pair printed at the top of the"; \
	   echo "    run is what makes it attributable."; \
	   echo "    ⛔ It does NOT follow that it is a finding about the two KERNELS. This banner used"; \
	   echo "       to say so and was believed over the evidence (2026-10-15): a handshake error"; \
	   echo "       naming §4.0 and an exact length was filed as a channel-migration/KEM gap, and"; \
	   echo "       the real cause was an APP — entity-workbench-go's shell never calling"; \
	   echo "       peer.WithSession(true), so its listener answered on the pre-session path."; \
	   echo "    ⛔ A LENGTH IN THE MESSAGE MAY NOT BE A LENGTH. Two framings that agree on their"; \
	   echo "       first byte diverge only at a length check, so the error wears the vocabulary of"; \
	   echo "       the layer it reached, not the layer that failed. 'M2 is 1/3 bytes' was the HIGH"; \
	   echo "       BYTE of the counterpart's 4-byte frame length — it varied with their hello's"; \
	   echo "       size, which we misread as the counterpart moving."; \
	   echo "    ⇒ Trace a byte before you name a cause (Audit Doctrine A1). Candidate causes are at"; \
	   echo "       least: our kernel, their kernel, their APP's peer construction, or the rig."; \
	   echo "       docs/agents/memory/cross-impl-and-vocabulary.md carries the worked instance."; \
	 fi; exit $$rc

# === crossimpl-wb-folder — one folder between our backend peer and theirs ===
# FILES increment 1's shape with R native: their shipped entity-shell (W) listens
# on ws:// loopback, our backend peer R dials it, and both are members of one
# folder under one id. An edit at each end must reach the other, records and
# bytes. Their binary is built with the HOST's go from their checkout as it is
# (CGO off, `-o` into our target/, nothing of theirs moves) and the pair is
# printed: an unpinned or dirty pair is not a number to quote.
#   make crossimpl-wb-folder                       # WB_REPO defaults to the sibling
XI_WB_REPO ?= $(abspath ../entity-workbench-go)
XI_WB_GOWORK ?=
XI_WB_BIN  := target/xi-folder/entity-shell
crossimpl-wb-folder: image
	@command -v go >/dev/null 2>&1 || { echo ">>> crossimpl-wb-folder INCONCLUSIVE: no go on the host to build their shell"; exit 2; }
	@test -d $(XI_WB_REPO)/shell/cmd/entity-shell || { echo ">>> crossimpl-wb-folder INCONCLUSIVE: no entity-workbench-go at $(XI_WB_REPO)"; exit 2; }
	@mkdir -p $(dir $(XI_WB_BIN))
	@echo ">>> building entity-workbench-go's entity-shell @ $$(git -C $(XI_WB_REPO) describe --always --dirty)"
	cd $(XI_WB_REPO) && GOWORK=$(XI_WB_GOWORK) CGO_ENABLED=0 go build -o $(abspath $(XI_WB_BIN)) ./shell/cmd/entity-shell
	$(call RUN,cargo test -p entity-browser-backend --test crossimpl_workbench_folder -- --ignored --nocapture $(or $(XI_WB_TEST),crossimpl_one_folder_between),$(if $(RUST_LOG),-e RUST_LOG=$(RUST_LOG),) -e XI_WB_SHELL=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/$(XI_WB_BIN) -e XI_PAIR="ours $$(git describe --always --dirty) / workbench-go $$(git -C $(XI_WB_REPO) describe --always --dirty)")

# Increment 1's shape, natively: our peer only DIALS IN (a browser cannot
# listen), and their shell must share a folder with it. RED at workbench-go
# aa5284e (`BW-28d-2`: a peer that dialed in had no name); green from d4da489,
# which names it by short alias or full id. Pins their fix.
crossimpl-wb-folder-dial-in:
	@$(MAKE) --no-print-directory crossimpl-wb-folder XI_WB_TEST=crossimpl_a_peer_that_only_dials_in

# What a front end that is not our window reaches on B, ungranted and as its
# manager (arch -13-b §1.4, AD-19; B-376). A measurement: it prints each answer.
# XI_WB_GOWORK=<file> builds their shell in a workspace of your choosing (empty:
# Go's own lookup), for when their tip does not build against core-go's.
crossimpl-wb-admin:
	@$(MAKE) --no-print-directory crossimpl-wb-folder XI_WB_TEST=crossimpl_what_workbench_go_reaches_on_b

# === crossimpl-wb-folder-live — FILES increment 1 with the PAGE (A-28h-3) =====
# The page ↔ workbench leg arch calls "the one cell of the operator's goal that
# has never run": `crossimpl-wb-folder-dial-in`'s shape with a real browser in
# place of our backend peer. `rig.sh` with XI_MODE=folder — their shell with
# REAL grants and a REPL the spike types into, our dist/, one Firefox — and
# `spike_folder_from_wb.py` names each phase. Same knobs as the feed gate
# (XI_CORE_GO_REF, XI_SLOT, BUILD=1).
.PHONY: crossimpl-wb-folder-live
crossimpl-wb-folder-live: image
	@command -v podman >/dev/null 2>&1 || { echo ">>> crossimpl-wb-folder-live SKIPPED: no podman"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	@echo ">>> crossimpl-wb-folder-live: a browser joins a folder an entity-workbench-go peer holds"
	@rc=0; XI_MODE=folder bash tools/e2e/crossimpl-live/rig.sh || rc=$$?; \
	 XI_MODE=folder bash tools/e2e/crossimpl-live/rig.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> crossimpl-wb-folder-live: PASS"; \
	 else echo ">>> crossimpl-wb-folder-live: FAIL (rc=$$rc) — the checks table names the phase"; fi; \
	 exit $$rc

# `BW-27b-1`: the chain A — B — C, A and B ours, C their shell; A and C dial B.
crossimpl-wb-chain:
	@$(MAKE) --no-print-directory crossimpl-wb-folder XI_WB_TEST=crossimpl_chain_a_b_c

# === crossimpl-site — G-PIN-4, run HERE instead of exchanged in packets =====
# ============================================================================
# `APP-CONVENTION-SEMANTIC-CONTENT-SITE` §9's reproducible-publish check —
# one fixture, two publishers, identical site root — run as a COMMAND rather
# than as a round trip. It drives `tests/fixtures/gpin4-joint/site.json`
# through entity-workbench-go's own `entitysdk` site types and entity-core-go's
# own `core/tree`, and reports every key where their answer differs from the
# one this repo computed into `EXPECTED.json`.
#
# The same boundary `crossimpl-go` draws: we CONSUME the other seat's types, we
# do not model them. Nothing is written into either sibling tree — the module's
# `replace` directives are read-only paths.
#
# Scope is links 2 and 3 (entity bytes, trie root), which are what the
# convention pins. Source-directory ingest is deliberately NOT compared: §9
# specifies no authoring format, frontmatter is "optional local flavor not the
# contract" and title-derivation is a MAY, so two conformant publishers may
# lower one markdown file differently. See the module doc for the argument.
#
# Host dependency it does NOT hide: a `go` toolchain. Same call `crossimpl-go`
# already makes for its leg — a cross-impl gate consumes the other side's
# language, and putting Go into this repo's Rust image to avoid saying so would
# be hiding it rather than removing it.
GPIN4_DIR  = tools/crossimpl/gpin4
WBG_REPO  ?= $(PARENT)/entity-workbench-go
.PHONY: crossimpl-site

crossimpl-site:
	@command -v go >/dev/null || { \
	  echo "FATAL: no 'go' on PATH. This gate runs the OTHER seat's publisher;"; \
	  echo "       it does not reimplement one, so it needs their toolchain."; exit 1; }
	@test -d $(WBG_REPO)/entitysdk || { \
	  echo "FATAL: no $(WBG_REPO)/entitysdk — this gate consumes entity-workbench-go's"; \
	  echo "       own site types. Clone it beside this repo."; exit 1; }
	@test -d $(GO_REPO)/core || { \
	  echo "FATAL: no $(GO_REPO)/core — their entitysdk builds over entity-core-go."; exit 1; }
	@cd $(GPIN4_DIR) && GOWORK=off go run . -fixture $(CURDIR)/tests/fixtures/gpin4-joint

# List what `T=` and `UNTIL=` accept. Reads the test source, so it can never
# drift from what actually runs — and needs neither the image nor Selenium.
e2e-phases:
	@echo "T=<substring of a test name> — the independent tests:"
	@awk '/^#\[tokio::test/{f=1;next} f&&/^async fn/{sub(/\(.*/,"");print "  " $$3;f=0}' tests/e2e_worker.rs
	@echo
	@echo "UNTIL=<phase> — phases of worker_boots_and_opens_all_windows, in run order:"
	@sed -n '/^const PHASE_ORDER/,/^];/p' tests/e2e_worker.rs | sed -e '1d' -e '$$d' -e 's/^/ /'

# === noscript-check — the apex, seen by something that does not run JS ======
# ============================================================================
# The apex is a WASM SPA, so a crawler that does not execute JavaScript sees an
# EMPTY BODY — while the published sites sit right there under /sites/ as plain
# crawlable HTML that nothing linked to. `index.html` carries a <noscript>
# landing now; this is the only thing that can prove it, because **the e2e
# suite drives a browser with JS ON by definition** and no phase there can ever
# see this surface.
#
# Runs the browser BOTH ways and requires the JS-on run to hide the landing —
# a landing that is always visible would satisfy a one-sided check and would
# mean every ordinary visitor sees the fallback. Mutation-checked in both
# directions (drop the `!important` -> red on visibility; drop the inline
# `display:none` -> red on the control).
#
# === builds-manifest — GIVE A BAD BUILD SOMEWHERE TO FALL BACK TO (C9) =======
#
# Retains the assembled tree's shell at /builds/<build_id>/index.html and records
# it in /builds.json. Row 10: today `/` is the only shell and each deploy
# overwrites it, so the previous Entry is destroyed while all its Assets survive
# — and there is no rollback mechanism whatsoever (design §3.0's own table).
#
# RUN IT LAST. It reads the shell that will actually be served, so it has to come
# after wasm-release AND after the publish, which is why `site-dist` calls it as a
# third sub-make rather than listing it as a prerequisite (prerequisites are
# order-independent under -j, and this target exists to depend on an order).
#
#   NOTES=…       the changelog line a person reads in the recovery UI
#   RELEASED_AT=… publish timestamp. Passed IN, never read from the clock, so a
#                 re-run is reproducible. (build-stamp.sh carries no timestamp on
#                 purpose; builds.json is a publish fact, not a build fact.)
#   KEEP=N        how many shells to retain (default 3, ~50 KB each)
#   PRUNE=1       remove shells beyond KEEP. Opt-in, and it NEVER removes an
#                 asset a surviving shell names — a retained build whose bundle
#                 was pruned is a slot that 404s at the moment it is needed.
#   MIN_ROLLBACK_INDEX=N  advance the anti-rollback floor. Monotone; only for a
#                 build that fixes something not safely rollback-able, and only
#                 AFTER it is known good.
BUILDS_KEEP ?= 3
.PHONY: builds-manifest
builds-manifest:
	$(call RUN,cargo run --quiet --bin entity-browser -- builds $(DIST) --keep=$(BUILDS_KEEP) $(if $(NOTES),--notes="$(NOTES)",) $(if $(RELEASED_AT),--released-at="$(RELEASED_AT)",) $(if $(PRUNE),--prune,) $(if $(MIN_ROLLBACK_INDEX),--min-rollback-index=$(MIN_ROLLBACK_INDEX),))

# === fleet-probe — WHAT IS DEPLOYED, and can it still be corrected? (C16) =====
#
# Two answers from one set of requests, both of which a deploy leaves open:
#
#   INVENTORY — which build is each domain on? A branch is bookkeeping; the only
#   authority is the artifact the domain serves. Measured 2026-08-26: both live
#   domains were on `archive/dev-0.9.0`, reachable from NEITHER `dev` nor
#   `master`, and no branch comparison would have said so. `build-stamp.sh` had
#   made this answerable and nobody had asked.
#
#   HEADERS — is any MUTABLE url cached beyond correction? That is brick-matrix
#   #7/#8, and #9 (browser AND cdn) has no remedy at all. This half was blocked
#   on C15: a probe needs a rule to check against, and there were four
#   disagreeing ones. It now imports the same `is_immutable` the serve path uses.
#
# GET, never HEAD — Cloudflare does not populate its cache from a HEAD, so a
# HEAD probe can report headers the cached path never produces.
#
# NOT in `make lint` and not in any gate: it talks to live origins. It belongs in
# the deploy runbook — run it BEFORE a cutover to record what is out there, and
# AFTER to prove the new headers landed.
#
#   make fleet-probe DOMAINS="https://example.org https://other.org"
#
# Exit 0 clean - 1 a mutable url is cached dangerously - 2 a domain was
# unreachable (INCONCLUSIVE: "could not check" is never "healthy").
# Under-caching an immutable file is reported and does NOT fail the run — it is
# slow, not unrecoverable, and conflating the two directions is how the rule went
# wrong in the first place.
.PHONY: fleet-probe
fleet-probe:
	@test -n "$(DOMAINS)" || { echo '!! DOMAINS= is required, e.g. make fleet-probe DOMAINS="https://example.org"'; exit 2; }
	python3 tools/fleet-probe.py $(DOMAINS)

# NOT in `make lint`: it needs Selenium on :4444, which `lint` must not. Run it
# when index.html changes. **Never beside `e2e-worker`** — that suite's
# `setup()` DELETEs every session on the grid, so the two take each other down.
.PHONY: noscript-check
noscript-check: wasm
	python3 tools/noscript-check.py $(DIST)

# `make csp-probe` — is the app frame's network policy actually ENFORCED?
#
# `make test` gates the DERIVATION (`src/domain/apps/app_reach.rs`); only an engine can tell
# us whether it honours a `<meta>` policy inside a sandboxed, opaque-origin
# `srcdoc` frame, which is the delivery every third-party app takes. This asks
# Firefox and Chrome directly, over three origins it serves itself.
#
# It runs IN THE IMAGE (`--network host`), so the host still needs only make +
# podman: the probe is stdlib-only and speaks W3C WebDriver over HTTP rather
# than importing selenium. It needs a node — `make e2e-grid` first.
#
# **Never beside `e2e-worker`**, for `noscript-check`'s reason: that suite's
# setup DELETEs every session on the grid.
#
# Exit 0 all checks pass — 1 a check failed — **2 INCONCLUSIVE**: the control
# arm (an UNPOLICED frame reaching the ungranted origin) did not pass, so every
# "blocked" in the run is the rig rather than the policy.
.PHONY: csp-probe
csp-probe: image
	@$(call RUN,python3 tools/e2e/csp-probe/probe.py --webdriver $(strip $(WEBDRIVER)) \
	  --browser $(if $(CSP_BROWSER),$(CSP_BROWSER),firefox),--network host)

# `make csp-probe-webkit` — the same CSP probe in WebKitGTK, the engine the desktop app runs (`B-52`
# item 2: S6/S7 ask whether the desktop shell's page policy narrows the app floor, and until this every
# answer was Firefox's). Driven in-process through WebKit's JS API (`memory_probe.WebKitGtk`), under
# Xvfb in entity-core-rust's probe image — the image and the ⛔ no-`--network host` reason are
# `memory-probe-webkit`'s, below. Exit codes are the probe's: 0 pass, 1 a check failed, 2 inconclusive.
.PHONY: csp-probe-webkit
csp-probe-webkit:
	@podman build -q -t $(WEBKIT_PROBE_IMAGE) -f ../entity-core-rust/tools/browser-probes/Dockerfile.webkit \
	  ../entity-core-rust/tools/browser-probes >/dev/null
	@podman run --rm -e DISPLAY=:99 -e WEBKIT_DISABLE_DMABUF_RENDERER=1 -e WEBKIT_DISABLE_COMPOSITING_MODE=1 -v $(CURDIR):/work:Z -w /work \
	  --entrypoint /bin/sh $(WEBKIT_PROBE_IMAGE) -c 'Xvfb :99 -screen 0 1920x1200x24 -nolisten tcp >/dev/null 2>&1 & \
	  for _ in $$(seq 1 100); do [ -e /tmp/.X11-unix/X99 ] && break; sleep 0.1; done; \
	  exec dbus-run-session -- python3 tools/e2e/csp-probe/probe.py --browser webkit'

# `make memory-probe` — what does the tab hold, and does deleting give it back? (`B-153`)
#
# One headless Firefox on the grid, the System Monitor's own exact WASM figure across boot / add N
# files / close / delete / reload (`tools/e2e/memory-probe/memory_probe.py`). It runs IN THE IMAGE
# and serves dist/ on **localhost** — a secure context, so `MEMORY_PROBE_QUERY='?worker=1'` reaches
# the Worker arm — and ASSERTS the arm it booted on. Needs a node: `make e2e-grid` first (and not
# beside `e2e-worker`, whose setup deletes every session on the grid).
#
#   make memory-probe WEBDRIVER=http://localhost:4481 [MEMORY_PROBE_FILES=40 MEMORY_PROBE_MB=10]
#   make memory-probe MEMORY_PROBE_QUERY='?allocfail=8388608'    # a real OOM → the banner (exit 3)
#   make memory-probe MEMORY_PROBE_ARGS=--quota-kib=20480        # a real full disk → the save banner
#
# Budgets (`PLAN-2026-11-15-a` §4): boot ≤ 32 MiB is asserted. Reload-after-delete is printed, and
# asserted only with MEMORY_PROBE_RESIDENCY=1 — it is red until the store stops mirroring every body
# (§P2), and a target that is always red teaches people to ignore it.
# Exit 0 ok · 1 a reading was not taken · 3 the instance died · 4 over budget.
MEMORY_PROBE_PORT ?= 8497
MEMORY_PROBE_FILES ?= 20
MEMORY_PROBE_MB ?= 10
MEMORY_PROBE_QUERY ?=
MEMORY_PROBE_ARGS ?=
.PHONY: memory-probe
memory-probe: wasm
	@$(call RUN,sh tools/e2e/memory-probe/run.sh $(DIST) $(MEMORY_PROBE_PORT) "$(MEMORY_PROBE_QUERY)" \
	  --webdriver=$(strip $(WEBDRIVER)) --files=$(MEMORY_PROBE_FILES) --mb=$(MEMORY_PROBE_MB) --budget-boot-mib=32 \
	  $(if $(MEMORY_PROBE_RESIDENCY),--budget-reload-over-boot-mib=8,) $(MEMORY_PROBE_ARGS),--network host)

# `make memory-probe-webkit` — the same probe in WebKitGTK, the engine the Tauri desktop app runs
# (`B-153` P0.6; every figure before it was Firefox, then Chromium). Debian's webkit2gtk-4.1 under Xvfb,
# from entity-core-rust's probe image (`tools/browser-probes/Dockerfile.webkit`), driven through
# WebKit's own JS API (`memory_probe.py`, `WebKitGtk`): no WebDriver. Direct arm, as the desktop runs.
# ⛔ NOT `--network host`: X11's abstract sockets live in the network namespace, so on the host's
# another seat's `:99` answers, our Xvfb exits ("server already running", hidden by the redirect),
# and WebKit dies on that foreign server's MIT-SHM (`BadValue`). The page is served in here anyway.
WEBKIT_PROBE_IMAGE ?= entity-browser-webkit-probe
.PHONY: memory-probe-webkit
memory-probe-webkit: wasm
	@podman build -q -t $(WEBKIT_PROBE_IMAGE) -f ../entity-core-rust/tools/browser-probes/Dockerfile.webkit \
	  ../entity-core-rust/tools/browser-probes >/dev/null
	@podman run --rm -e DISPLAY=:99 -e WEBKIT_DISABLE_DMABUF_RENDERER=1 -e WEBKIT_DISABLE_COMPOSITING_MODE=1 -v $(CURDIR):/work:Z -w /work \
	  --entrypoint /bin/sh $(WEBKIT_PROBE_IMAGE) -c 'Xvfb :99 -screen 0 1920x1200x24 -nolisten tcp >/dev/null 2>&1 & \
	  for _ in $$(seq 1 100); do [ -e /tmp/.X11-unix/X99 ] && break; sleep 0.1; done; \
	  exec dbus-run-session -- sh tools/e2e/memory-probe/run.sh $(DIST) $(MEMORY_PROBE_PORT) "$(MEMORY_PROBE_QUERY)" \
	  --engine=webkit --files=$(MEMORY_PROBE_FILES) --mb=$(MEMORY_PROBE_MB) --budget-boot-mib=32 \
	  $(if $(MEMORY_PROBE_RESIDENCY),--budget-reload-over-boot-mib=8,) $(MEMORY_PROBE_ARGS)'

# `make save-full-probe` — a REAL full disk, and saving comes back (`B-153` P0.5). Firefox is given a
# 250 MiB limit (an origin gets a fifth: ~50 MiB), 40 MiB of it is filled by another database, two
# 10 MiB files are added and cannot be saved. Then the filler is deleted. Asserted: the person is told
# the disk is full, saving resumes once space comes back, and both files survive a reload (exit 5 if not).
.PHONY: save-full-probe
save-full-probe:
	@$(MAKE) --no-print-directory memory-probe MEMORY_PROBE_FILES=2 MEMORY_PROBE_MB=10 \
	  MEMORY_PROBE_ARGS='--quota-kib=256000 --quota-filler-mib=40 --keep=1'

# `make memory-probe-apps` — what does each app cost while it runs, and what is left when it closes?
# Firefox's `about:memory` from a second tab (`apps_memory_probe.py`). Against a running preview:
#
#   make preview SCENARIO=memory APPS_SRC=../entity-apps/dist        # serves :8600, release build
#   make memory-probe-apps WEBDRIVER=http://localhost:4481 [MEMORY_APPS_ARGS='--only=iade --repeat=3']
MEMORY_APPS_URL ?= http://localhost:8600/
MEMORY_APPS_ARGS ?=
.PHONY: memory-probe-apps
memory-probe-apps: image
	@$(call RUN,python3 tools/e2e/memory-probe/apps_memory_probe.py $(MEMORY_APPS_URL) \
	  --webdriver=$(strip $(WEBDRIVER)) $(MEMORY_APPS_ARGS),--network host)

# Do the windowing modes look like what they claim — `desktop` AND `tiled`?
# Geometry inside a shadow root, so no native test can reach it: the first cut
# of this feature passed every native test with the taskbar down the RIGHT-HAND
# EDGE and the palette still a sidebar. Serves the current `dist/` itself (port
# DESKTOP_PROBE_PORT) and drives the real Settings control and the real taskbar.
#
#   make e2e-grid GRID_PORT=4466        # first, and NOT on :4444 if something
#   make desktop-probe WEBDRIVER=http://localhost:4466
#
# ⚠ An app IS mounted (the baked `calculator`) and its iframe's element identity
# is checked across a minimize and across four arrangement changes — but NOT
# that the document inside kept running. See
# docs/plans/DESIGN-2026-10-25-a-WINDOWING-MODES-… §5.
# ⚠ If :8111 is already taken (a serve left running), pass
# DESKTOP_PROBE_PORT=<free> — the bind failure is silent and the run then
# measures whatever the OTHER server is serving.
#
# ⛔⛔ THIS TARGET CANNOT REACH THE WORKER ARM, AND NOTHING ELSE SAYS SO (B-49).
# It serves dist/ on the host's LAN IP over plain HTTP so a phone or another
# machine can load it. **OPFS requires a secure context**; a LAN IP is not one
# (`localhost` is). So a `?worker=1` load through this URL does NOT reach the
# Worker arm: the worker bootstrap FAILS, the app silently downgrades to Direct
# on a FRESH EPHEMERAL IDENTITY each boot, and every durable claim becomes
# false. The log says so (`opfs: false`, `worker bootstrap failed`,
# `ephemeral primary … saved nowhere`).
#
# Harmless for THIS target — its phases are all Direct and it makes no Worker
# claim. It is a loaded gun for whoever extends it, and the cost is already
# measured: a session's ad-hoc probe copied this URL shape, measured on the
# downgraded arm, and printed a confident `⇒ CONFIRMED` for a mechanism it was
# not exercising (`AUDIT-2026-10-29-b` §6.6).
#
# ⇒ **Any probe that claims an arm must ASSERT the arm it got**, from main.rs's
# `boot: peer host arm selected`, as a PRECONDITION — never read afterwards as
# colour. `make e2e-worker` drives `localhost:8092`, which IS a secure context,
# and its `want_arm == "DurableWorker"` assertions are why it measures the arm
# it names. Checked, not assumed.
DESKTOP_PROBE_PORT ?= 8111
.PHONY: desktop-probe
desktop-probe: wasm
	@python3 tools/cors-serve.py dist $(DESKTOP_PROBE_PORT) >/tmp/desktop-probe-serve.log 2>&1 & \
	 SERVE_PID=$$!; \
	 trap "kill $$SERVE_PID 2>/dev/null" EXIT; \
	 sleep 2; \
	 HOST_IP=$$(ip -4 addr show scope global | grep -oP '(?<=inet )[\d.]+' | head -1); \
	 echo ">>> desktop-probe: serving dist/ on $$HOST_IP:$(DESKTOP_PROBE_PORT)"; \
	 python3 tools/e2e/desktop-probe/probe.py \
	   --webdriver $(strip $(WEBDRIVER)) \
	   --browser $(if $(DESKTOP_BROWSER),$(DESKTOP_BROWSER),firefox) \
	   --url http://$$HOST_IP:$(DESKTOP_PROBE_PORT)/

# `make desktop-press` — THE DESKTOP ITSELF, driven as a person drives it (`B-381`, 12-16 (j)): the
# Tauri binary and its B, on a display of their own (`kwin_wayland --virtual`) and a private session
# bus, through WebKit's own WebDriver. `PRESS=build` (the default) opens Repositories on B, presses
# **Build** on this repository and follows the build in the Builds window to its end; `PRESS=layout`
# measures the Repositories window with a long file open at three widths; `PRESS=grants` gives a real
# browser full access and takes it back, timing both sides (`GRID=`); `PRESS=save` builds a two-file
# repository on B's runner and presses Show and Save on its output (`B-384`). Screenshots and a timeline
# land in PRESS_OUT. Needs a Wayland session's runtime dir, `kwin_wayland`, `WebKitWebDriver` and
# Python selenium on the host; B runs this repository's build on the host's podman, as it does for you.
# Every process it starts is bounded by PRESS_BOUND seconds, the display and the driver included.
# ⭐ **A machine that never built here** (`B-406`): `FRESH_STORE=1` gives podman an empty store under
# PRESS_OUT, so B pulls its runner and builds the step's image from the version's `Dockerfile`; `SRC=<dir>`
# is what B versions as this repository (a fresh `git clone`); `PRESS_BUILD_S` is how long the driver waits
# for the build (default 2400). All pass through the environment.
#
#   make desktop-press
#   make desktop-press PRESS=layout PRESS_OUT=~/.cache/scratch/press-layout PRESS_BOUND=300
#   make desktop-press FRESH_STORE=1 SRC=~/.cache/scratch/fresh/clone PRESS_BOUND=10800 PRESS_BUILD_S=10200
PRESS ?= build
PRESS_OUT ?= $(HOME)/.cache/scratch/desktop-press
PRESS_BOUND ?= 2400
.PHONY: desktop-press
desktop-press: tauri
	@sh tools/e2e/desktop-press/run.sh $(PRESS) $(TAURI_BIN) $(PRESS_OUT) $(PRESS_BOUND)

# RTC_SLOT — which parallel copy of the WebRTC rig every target below uses.
#
# This box has six worktrees and the rig's names, networks, ports and /tmp paths
# were all fixed literals. Every `e2e-webrtc-*` target opens with a `teardown`,
# so a second seat starting any WebRTC gate did not collide with an in-flight
# run — it DEMOLISHED it, and the victim's failure read as a product defect.
# 487b100e closed the same hazard for `e2e-worker` with a refusal; the WebRTC rig
# is the entry point that fix did not enumerate.
#
# The rig now refuses an occupied slot and names this variable as the way out.
# Slot 0 is byte-identical to every invocation before it existed; slots 1-9 each
# get their own containers, networks, ports (offset by slot*10) and /tmp files.
#
#   make e2e-webrtc-meet RTC_SLOT=1
#
# `export` rather than threading it through fourteen recipes: a knob that each
# target has to remember to pass is one the next target added here will not.
RTC_SLOT ?= 0
export RTC_SLOT

# The two-browser §6.5 WebRTC gate — the terminal S5 validation. Unlike
# `e2e-worker` (ONE Selenium session on :4444), this stands up TWO firefox
# containers on a shared podman bridge + a real signaling node: the only
# topology in which browser↔browser ICE succeeds. Rootless pasta mirrors the
# host IP into a default-network container, so a host-net pair advertises
# colliding candidates and ICE fails; the bridge gives distinct routable IPs.
# See tools/e2e/webrtc-rung1/README.md + the "WebRTC / two-browser" gotcha in
# AGENTS.md.
#
# It orchestrates podman DIRECTLY (creates a network, runs containers, rebuilds
# the signaling node from core-rust HEAD to defeat build-skew), so it runs on
# the HOST, not via $(call RUN) — podman-in-podman would defeat the point. Host
# needs make + podman + python3 (python3 already drives the existing e2e).
#
# Fail-closed: the rig's BIDIRECTIONAL verdict (both channels open AND both
# directions status=200) is the exit code. Containers/node/dist-server are torn
# down before (clean slate) and after (cleanup) regardless of outcome.
#
# require_fresh_dist — THE precondition for every gate that CONSUMES a `dist/`
# it did not build. $(1) is the target's own name, for the BUILD=1 hint.
#
# **It asks TWO questions, and the second one is new.** *Is there a dist* was
# already asked, seventeen times, by seventeen hand-written copies of one `test
# -f` — C15's defect verbatim, and the duplication is why the second question
# could not simply be added in one place. *Is that dist made of the commits on
# disk* was asked nowhere, and these are the gates where it matters most: they
# exercise §6.5 establishment, keepalive and liveness, which live in the kernel's
# `core/peer` — a path dependency with no cross-repo lockfile, owned by a seat
# that shares this box. A `dist/` built before `keepalive.rs` moved reads as a
# product red.
#
# **These targets rebuild ONLY with `BUILD=1`.** That default is right — a
# WebRTC gate takes minutes of container choreography and you often run several
# against one bundle — but it means the bundle's age is unbounded, and the
# existence guard is satisfied by a dist from last week. `--strict` so a
# mismatch refuses instead of being measured; `DIST_PAIR_OK=1` waives it.
#
# **Found by enumerating, not by noticing.** The ledger's rule — *when you add a
# guard, enumerate every entry point into the thing you are guarding, not the one
# in front of you* — is what turned up these seventeen after `SKIP_BUILD=1` and
# `make serve` had been wired. Two greps for `trunk build` reported them as
# rebuilding, because the string `make wasm` appears in their error MESSAGE; only
# reading a recipe settled it. A false-clean from a careless instrument, while
# building a guard against false-cleans.
define require_fresh_dist
	@test -f $(DIST)/entity-worker_bg.wasm || { echo "!! $(DIST)/ not built — run 'make wasm' first (or 'make $(1) BUILD=1')"; exit 1; }
	@./tools/dist-pair-check.sh $(DIST) --strict
endef

# ⭐ **A real browser page types into a shell on B, and the page says how its echo came back**
# (`B-426`, 12-21 (g)). Headless Chrome boots dist/, dials a B of the rig's own (a test binary, the
# terminal on), is given full access, opens the Terminal and types; the driver reports the window's
# *Keys echo in N ms* line and the page's terminal log. `LINK_MS=<n>`: B behind a slow link, `n` ms
# each way. Exit 0 pushed · 1 read back or failed · 2 inconclusive. Ports: Selenium 4471, dist 8491.
# Every part is a named container removed by name, and B's half ends itself on the driver's `done`.
#   make e2e-terminal                 # loopback
#   make e2e-terminal LINK_MS=115     # a phone's 230 ms round trip
RIG_DIR := target/terminal-rig
e2e-terminal:
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-terminal)
	@podman rm -f ebr-term-chrome ebr-term-serve >/dev/null 2>&1 || true
	@rm -rf $(RIG_DIR) && mkdir -p $(RIG_DIR)
	@podman run -d --rm --name ebr-term-chrome --shm-size=2g -p 4471:4444 docker.io/selenium/standalone-chrome:latest >/dev/null
	@podman run -d --rm --name ebr-term-serve $(PODMAN_LABEL_OPT) --network host -v $(PARENT):$(CONTAINER_SRC_ROOT) -w $(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR)) $(IMAGE) python3 tools/cors-serve.py $(DIST) 8491 >/dev/null
	@rc=0; $(MAKE) --no-print-directory _e2e-terminal-b >$(RIG_DIR)/b.log 2>&1 & \
	 RIG_DIR=$(RIG_DIR) RIG_SE=http://localhost:4471 python3 -u tools/e2e/terminal-rig/drive.py >$(RIG_DIR)/drive.log 2>&1 || rc=$$?; \
	 cat $(RIG_DIR)/drive.log; \
	 touch $(RIG_DIR)/done; wait; \
	 podman rm -f ebr-term-chrome ebr-term-serve >/dev/null 2>&1; \
	 echo "--- B's half: $(RIG_DIR)/b.log"; grep -E '^\[rig\]|panicked|test result' $(RIG_DIR)/b.log; \
	 if [ $$rc -eq 0 ]; then echo ">>> e2e-terminal: PUSHED"; elif [ $$rc -eq 2 ]; then echo ">>> e2e-terminal: INCONCLUSIVE (rc=2)"; else echo ">>> e2e-terminal: READ BACK or FAILED (rc=$$rc)"; fi; exit $$rc
# B's half of `e2e-terminal`, in the image like every cargo run; started by it, never by hand.
_e2e-terminal-b: image
	$(call RUN,cargo test -p entity-browser-backend --test a_browser_types_into_b -- --ignored --nocapture,--network host -e RIG_DIR=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/$(RIG_DIR) $(if $(LINK_MS),-e LINK_MS=$(LINK_MS),))

# Requires dist/ (build once with `make wasm`); `BUILD=1` rebuilds it here.
e2e-webrtc:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc SKIPPED: podman not found on host (this gate manages containers directly)"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc)
	@echo ">>> e2e-webrtc: two-browser §6.5 WebRTC S5 gate (host podman)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc: PASS"; else echo ">>> e2e-webrtc: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

# Two-browser CHAT over WebRTC — the app/chat full-flow live gate. Reuses the
# same infra as e2e-webrtc (bridge + 2 firefox + signaling node + dist), but
# drives the chat spike: both peers open Chat, bind the 1:1 (peer-id input), and
# a message must cross the data channel BOTH ways. Proves delivery is transport-
# agnostic (worker-mode WebRTC via ChatDelivery's poll path).
e2e-webrtc-chat:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-chat SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-chat)
	@echo ">>> e2e-webrtc-chat: two-browser chat over §6.5 WebRTC (host podman)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; SPIKE=spike_chat_over_webrtc.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-chat: PASS"; else echo ">>> e2e-webrtc-chat: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

# THE LOBBY ROOM IN THREE BROWSERS (B-415, B-419) — CHAT-LOBBY-LINE over WebRTC: A–B and B–C bind, A and
# C never connect; A's lobby message reaches C from B (signed, checked at C), and C's reaches A. RTC_THIRD=1
# adds rtc-c to the shared bridge. ~4 min.
.PHONY: e2e-webrtc-lobby
e2e-webrtc-lobby:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-lobby SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-lobby)
	@echo ">>> e2e-webrtc-lobby: the lobby room along a line of three browsers over §6.5 WebRTC (host podman)"
	@RTC_THIRD=1 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; RTC_THIRD=1 SPIKE=spike_lobby_over_webrtc.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 RTC_THIRD=1 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-lobby: PASS"; else echo ">>> e2e-webrtc-lobby: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

# COMES BACK AFTER AWAY (B-275) — a chat reconnects with nobody pressing Reconnect.
# Two browsers chat; B leaves for AWAY_S (200 s, past A's two-minute drop window),
# comes back and sends. PASS = A receives it. RED at cfd9e96f (before the side that
# stayed kept listening). ~8 min. The cut is marked for the §11.5 split.
.PHONY: e2e-webrtc-comes-back e2e-webrtc-pause
e2e-webrtc-comes-back:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-comes-back SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-comes-back)
	@echo ">>> e2e-webrtc-comes-back: a chat comes back by itself after one side was away (host podman)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; SPIKE=spike_comes_back_after_away.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-comes-back: PASS"; else echo ">>> e2e-webrtc-comes-back: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

# A PHONE BACK FROM THE BACKGROUND (B-277) — `podman pause` freezes B's browser
# with its connection open (the phone in a pocket); gates how fast A notices, and
# how fast B->A works again after the unpause, with nobody pressing Reconnect.
# Budgets: NOTICE_BUDGET_S (12) · BACK_BUDGET_S (8) · AWAY_S (150). Same rig.
e2e-webrtc-pause:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-pause SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-pause)
	@echo ">>> e2e-webrtc-pause: a phone back from the background reconnects fast (host podman)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; SPIKE=spike_comes_back_after_pause.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-pause: PASS"; else echo ">>> e2e-webrtc-pause: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

# MEET THEN CHAT — the whole product claim: name -> id -> connection -> message.
# Same infra again, but nothing is handed to the browsers in the URL: they add the
# signaling node to their own connector registry through the Shell, reload (so
# provisioning resolves from that choice — InitParams.webrtc is Init-only), both
# `meet tag <label>`, and chat over the id each one LEARNED. This is the gate that
# covers the shipped path; e2e-webrtc-chat covers the mechanism with the node, the
# peer id and `?webrtc_enable=1` all supplied by the harness.
#
# GREEN. It was not, for most of a session, and the cause was entirely in the
# harness: it submitted each Shell command once, immediately after clicking
# "+ Shell". That click only QUEUES an action — the window is created on the next
# frame — so the first attempt found no input element and typed nothing, then
# reported the command as ignored. It read as a post-reload app freeze because the
# pre-reload Shell had already been opened and typed into. Every interaction now
# retries until the app visibly responds, waits for the window before typing, and
# reads the app's own output for confirmation; the spike's docstring has the
# measured trace and what was ruled out on the way.
# The SAME journey with step 3's reload REMOVED — the regression gate for late
# arming (`src/adapters/connectivity/late_establish.rs`). Until 2026-09-07 the §6.5 seam was a
# constructor argument, so a rendezvous node chosen mid-session could not reach
# the running peer: a fresh profile (a private window, a first visit, a freshly
# launched desktop) was findable and unreachable for its whole first session,
# which reached the operator as "they detect each other but chat doesn't work".
# Direct arm only — the Worker arm takes provisioning from Init-only
# `InitParams`, so there the reload is genuinely still required, and the spike
# refuses rather than passing a run that proves nothing.
.PHONY: e2e-webrtc-meet-noreload
e2e-webrtc-meet-noreload:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-meet-noreload SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-meet-noreload)
	@echo ">>> e2e-webrtc-meet-noreload: add a connector mid-session, NO reload, then chat"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; NO_RELOAD=1 SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-meet-noreload: PASS"; else echo ">>> e2e-webrtc-meet-noreload: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

.PHONY: e2e-webrtc-stall
# ONE SIDE STALLS — the long-running-peer report, in a browser.
#
# Two browsers meet and chat, then A's main thread is blocked so its frames stop
# the way a backgrounded tab's do, while B keeps its Chat open and keeps
# offering. Then both send again. This is the configuration the report describes
# and the one NO gate here has ever run: every other WebRTC gate drives both
# browsers continuously.
#
# It is the browser evidence for H1/H2, which are fixed in `entity-core-rust` at
# `c3f2b76` and — until this runs — only ever in THEIR unit tests. Both fixes
# are present at `ad52ab0`: `find_counterpart_offer` takes the newest offer and
# carries an `already_answered` guard, and `carrier::connection` re-dials when
# the cached node connection's reader has ended.
#
# STALL_SECS has ONE validity bound and then CLASSIFIES — `stall_preconditions`
# prints which case the run is testing, because they answer different questions:
#   <= 30s   REFUSED — `wake_probe::decide` returns NoGap, so nothing re-checks
#            anything and a green run would be satisfied by its fallback
#    40s     stale-offers    gap noticed, offers still in the bucket, link UP
#    90s     gap-only        offers expired, link still believed up
#   150s     connection-dies past the 130s liveness deadline
#            (max_missed 3 x (interval 30s + timeout 10s) + 10s grace) — the
#            REPORTED shape, and the only one reaching the establishment path
#
# MEASURED 2026-09-15, kernel ad52ab0, and both results are worth knowing:
#   40s  → PASS. gap 40013ms seen by A, none by B (control), channel SURVIVED
#          (opens 1->1), delivery resumed on the first send.
#   150s → INCONCLUSIVE (exit 2), and far more informative than a pass: A's gap
#          was 150007ms, yet the channel STILL survived — so nothing had to
#          re-establish — while B logged **9 §6.5 failures** at
#          `role=answerer, sdp_exchange=INCOMPLETE, bucket 8->0 msg(s)`, which
#          is a CORRELATION failure by `WebRtcError::Timeout`'s own definition.
#          ⇒ B was rebuilding a path it still had. The reported END state is
#          still not reproduced, because a one-sided freeze does not kill the
#          existing data channel; that needs the node-restart variant.
# Direct arm (it implies NO_RELOAD, like the other in-session gates).
e2e-webrtc-stall:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-stall SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-stall)
	@echo ">>> e2e-webrtc-stall: meet, chat, freeze ONE side $(or $(STALL_SECS),40)s, chat again"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; NO_RELOAD=1 STALL_SECS=$(or $(STALL_SECS),40) SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-stall: PASS"; \
	 elif [ $$rc -eq 2 ]; then echo ">>> e2e-webrtc-stall: INCONCLUSIVE (rc=2) — the run could not put the mechanism at risk; see the precondition line above"; \
	 else echo ">>> e2e-webrtc-stall: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

.PHONY: e2e-webrtc-node-restart
# THE NODE GOES AWAY AND COMES BACK — H2's discriminator, in a browser.
#
# H2 is *"the WebRTC carrier holds a dead connection to the rendezvous node
# forever"*. It was fixed upstream at `c3f2b76` (`carrier::connection` checks
# `reader_ended()` and re-dials) and, until this target, only ever in THEIR unit
# tests — no rig here had taken the node away, so nothing here had seen either
# the defect or the fix.
#
# ⭐ THE DISCRIMINATING ACTION MUST NEED THE NODE. Two browsers with an open data
# channel keep talking with the node in the bin, so a gate asserting delivery
# passes with the carrier permanently wedged. The assertion is therefore a
# SECOND MEET at a fresh tag — a round trip through the node by construction —
# plus the un-assertion that the conversation they already had is untouched,
# because a node is an introducer and not a relay (§1.3).
#
# The node returns at the SAME peer id (`--keypair`, a stable identity the rig
# generates per run and removes on teardown). Ephemeral is the node's own
# default and is right for a stateless introducer; here it would make a failure
# to reconnect explained by the identity change, which is a different finding.
# The restart subcommand asserts the identity did not move before returning.
#
# Three states, like its siblings: a restart that failed, or one that ran before
# the peers had ever spoken, is INCONCLUSIVE and not a pass.
e2e-webrtc-node-restart:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-node-restart SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-node-restart)
	@echo ">>> e2e-webrtc-node-restart: meet, chat, KILL THE NODE, meet again"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; NO_RELOAD=1 NODE_RESTART=1 SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-node-restart: PASS"; \
	 elif [ $$rc -eq 2 ]; then echo ">>> e2e-webrtc-node-restart: INCONCLUSIVE (rc=2) — the run could not put the mechanism at risk; see the panel above"; \
	 else echo ">>> e2e-webrtc-node-restart: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

.PHONY: e2e-webrtc-node-restart-control
# THE CONTROL FOR THE GATE ABOVE, AND IT IS NOT OPTIONAL READING.
#
# Identical run with the node NOT restarted. It exists because two earlier cuts
# of that gate's assertion measured nothing and this arm is what caught both:
# `met_ids` scrapes a CUMULATIVE shell scrollback, so a membership test was
# already true before the second meet; and read as a count it does not move in
# EITHER arm, because a second meet never re-announces a peer the shell has
# already introduced. A flat count would have been published as H2 reproduced.
#
# Run it whenever the restart gate's verdict changes. If this arm also reports
# `node lines after the mark: A=0 B=0`, the observable is broken and the other
# arm's red is a rig fault, not a finding.
e2e-webrtc-node-restart-control:
	@command -v podman >/dev/null 2>&1 || { echo ">>> SKIPPED: podman not found on host"; exit 0; }
# The ONLY one of the seventeen that had no `BUILD=1`, so `require_fresh_dist`
# was advertising a flag it did not have. Added rather than special-cased in the
# macro — and for a CONTROL it is the better default anyway: the control and the
# arm it controls should be built the same way, which is the whole premise of
# reading one against the other.
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-node-restart-control)
	@echo ">>> e2e-webrtc-node-restart-control: the same run, node untouched"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; NO_RELOAD=1 NODE_RESTART=1 NODE_RESTART_CONTROL=1 SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> control: PASS — the observable works, so a red on the restart arm is a finding"; \
	 else echo ">>> control: rc=$$rc — the observable itself is in question; do NOT read the restart arm"; fi; \
	 exit $$rc

.PHONY: e2e-signaling-node
# The rung-1 rig's signaling node, built INSIDE the image into this repo's own
# target dir — the rig's own `cargo build` needs a host toolchain, which a
# make+podman host does not have. Built from whatever entity-core-rust the image
# mounts, i.e. the same checkout `make wasm` linked dist/ against.
E2E_NODE_BIN := target/e2e-node/debug/entity-signaling-node
# With CORE_RUST_REF the kernel is a READ-ONLY git-archive mount, and the kernel
# commits no Cargo.lock, so cargo must write one: the build runs from a writable
# copy inside the container (B-132 — a pinned node build had never worked).
e2e-signaling-node: image
	$(call RUN,$(if $(CORE_RUST_REF),cp -a ../entity-core-rust /tmp/core && cd /tmp/core,cd ../entity-core-rust) && CARGO_TARGET_DIR=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/target/e2e-node cargo build -p entity-signaling-node 2>&1 | tail -3)
	@test -x $(E2E_NODE_BIN) && echo ">>> signaling node: $(E2E_NODE_BIN)"

.PHONY: e2e-webrtc-find-peers
# THE ONE-BUTTON PATH: both browsers type the node's address into Peer
# Connections and press "Find peers here" — no Shell, no connector form, no
# reload, no Meet form — then chat over the id the lobby meet turned up.
# Direct arm only (it implies NO_RELOAD).
e2e-webrtc-find-peers:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-find-peers SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-find-peers)
	@echo ">>> e2e-webrtc-find-peers: type an address, press Find peers here, then chat"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; FIND_PEERS=1 SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-find-peers: PASS"; else echo ">>> e2e-webrtc-find-peers: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

e2e-webrtc-meet:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-meet SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-meet)
	@echo ">>> e2e-webrtc-meet: two browsers meet at a name, then chat (host podman)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-meet: PASS"; else echo ">>> e2e-webrtc-meet: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

# SAME LAN, THE WAY A REAL BROWSER DOES IT — row 1 of
# reviews/ANALYSIS-NAT-REACHABILITY. Same shared-bridge topology as
# e2e-webrtc-meet, but with mDNS host-candidate obfuscation ON: candidates carry
# `{uuid}.local` names resolved over multicast, which is what Chrome and Firefox
# actually send and what every other gate here turns OFF so the rig works.
#
# It is a separate target rather than a default because the NAT rigs need raw-IP
# host candidates (`.local` does not resolve between isolated networks, and
# `traverse` is about srflx anyway) — so the pref belongs to the topology that
# is genuinely a LAN, not to the spike.
#
# The gate asserts the pref IS IN EFFECT (at least one `.local` candidate on both
# sides, printed on pass) before crediting the connection. Without that a green
# run cannot be told from the ordinary raw-IP run — Firefox scopes obfuscation by
# permission state, so a set pref that never bites is a real outcome.
#
# Proven 2026-08-19: `.local` on both sides, **0 reflectors**, message delivered
# both ways. Two people on one Wi-Fi need neither STUN nor TURN.
e2e-webrtc-lan:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-lan SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-lan)
	@echo ">>> e2e-webrtc-lan: same LAN, mDNS .local host candidates, no reflector"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; E2E_MDNS=1 SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-lan: PASS — host candidates alone, as a real browser sends them"; \
	 else echo ">>> e2e-webrtc-lan: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

# FILE OVER WEBRTC — the stretch goal's payload. Same ladder as e2e-webrtc-meet
# (nothing handed to the browsers; they add the node, reload, meet at a name),
# but the last phase transfers a FILE instead of a chat message: A `offer`s
# deterministic multi-chunk bytes, B `offers` A to see the manifest, B `pull`s
# and must report the same byte count AND the same content id.
#
# What it proves that the chat gates cannot: a **browser served it**. Every
# other transfer path targets `entity://{peer}/local/files`, whose handler is
# native-only, so two browsers had nobody to receive; this runs over
# `system/content` + an offer manifest, which every peer has. And the payload is
# multi-chunk on purpose — a single-chunk file passes with the receiver's
# closure walk deleted.
#
# Neither browser is ever given the other's address, so there is no WebSocket
# between them to fall back to: bytes that arrive crossed the §6.5 data channel.
# THE OTHER PERSON CLOSED THE TAB — the positive half of the wake arc, and the
# first gate here that watches a live WebRTC connection DIE.
#
# Every other WebRTC gate proves a channel opens and carries bytes. None of them
# has ever asserted what happens when one stops working, which is why a dead
# channel could be invisible for 30s (or, when idle, indefinitely) with the
# whole suite green.
#
# A and B chat both ways, then B navigates away. A must stop saying "Connected".
# GREEN as of 2026-09-08: **6/6 at 0.5s** on fresh rigs, across both handshake
# roles. It landed RED the same day tracking a real defect and was closed by two
# `core/peer` fixes, never by moving `DEMOTE_BUDGET_S` (12s) — the property we
# WANT. 40 and 75 were both tried while it was red; 75 did not pass either.
#
# **It was bimodal, not flaky, and the reason is worth knowing before you read a
# failure here.** A §6.5 link is ONE connection carrying TWO handshake roles: the
# offerer becomes the §7.4.1 initiator (it decides who speaks HELLO first, NOT
# who dials — both ICE agents fire outbound). Peer ids are fresh each run, so A
# is the dialer in some runs and the acceptor in others, and the two roles read
# that one channel through completely different code. Both halves had the same defect and only
# the dialer's was found first — a 50/50 result from a deterministic gate. The
# log panel therefore prints on PASS too, with role needles in it.
#
# Asserted on the RENDERED Peer Connections row, because the claim is that a
# person stops being told they are connected to someone who is gone — with the
# premise (chat crossed both ways AND the row read Connected first) asserted
# separately, since "not Connected" is also what a peer that never connected says.
DEMOTE_BUDGET_S ?= 12
e2e-webrtc-vanish:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-vanish SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-vanish)
	@echo ">>> e2e-webrtc-vanish: two browsers chat, one vanishes, the other must notice (<$(DEMOTE_BUDGET_S)s)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; DEMOTE_BUDGET_S="$(DEMOTE_BUDGET_S)" SPIKE=spike_peer_vanishes.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-vanish: PASS — a vanished peer is noticed in seconds"; \
	 else echo ">>> e2e-webrtc-vanish: FAIL (rc=$$rc) — read the premise lines first: a gate that never connected proves nothing"; fi; \
	 exit $$rc

# A FEED READ OVER THE LIVE CHANNEL — the third leg, which had no browser gate.
#
# `feed_route` plans three legs and two of them were gated end to end:
#
#   published  ->  a_published_feed_reaches_a_browser_over_its_authors_own_origin
#   mirror     ->  a_gathered_feed_reaches_a_browser_that_cannot_reach_its_author
#   live       ->  NOTHING, until this target
#
# `feed_peer::PeerFeedSource` is wired into the shipped Feed window and every
# assertion about it was native, against a `FeedSource` double resolving a key
# out of a map. This is the operator's question — *the transport isn't specific
# to the feature* — made falsifiable: two browsers meet at a name, A posts to its
# own feed, B follows A and reads it, with no origin registered for anybody.
#
# ⭐ THE ROW THAT MAKES IT NON-VACUOUS IS `data-via`. A gate that only checked
# "B can see A's posts" would pass on an HTTP fallback and pass on a mirror. The
# panel publishes which leg served it as a stable non-localized attribute, so
# `via == feed.via.live` is the claim and entries arriving by any other leg is a
# FAIL. The spike prints the leg it actually got.
#
# Run it for ANY change to `feed_peer`, `feed_route`, `feed_fetch`'s poller, or
# the live dispatch path. FEED_POSTS=n varies how many entries A writes (>1 by
# default on purpose: a one-element list does not exercise the enumeration
# fallback's collect-sort-truncate at all).
FEED_POSTS ?= 3
e2e-webrtc-feed:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-feed SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-feed)
	@echo ">>> e2e-webrtc-feed: two browsers meet at a name, then one READS THE OTHER'S FEED over the live channel ($(FEED_POSTS) posts)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; FEED_POSTS="$(FEED_POSTS)" SPIKE=spike_feed_over_webrtc.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-feed: PASS — a feed was read over the live channel, and the LIVE leg is what served it"; \
	 else echo ">>> e2e-webrtc-feed: FAIL (rc=$$rc) — read the via line FIRST: entries served by 'feed.via.published' is this gate working, not failing"; fi; \
	 exit $$rc

FILE_SIZE ?= 4500000
e2e-webrtc-file:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-file SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-file)
	@echo ">>> e2e-webrtc-file: two browsers meet at a name, then one SERVES a file ($(FILE_SIZE) bytes)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; FILE_SIZE="$(FILE_SIZE)" SPIKE=spike_file_over_webrtc.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-file: PASS — a file crossed between two browsers"; \
	 else echo ">>> e2e-webrtc-file: FAIL (rc=$$rc) — read which phase failed: offer (serving), offers (the manifest crossing), or pull (the closure walk)"; fi; \
	 exit $$rc

# Files' *Shared with me*, in two browsers, in the order a person does it: meet,
# B looks (nothing shared), A makes a folder + file and shares it with B, B asks
# again on the SAME connection (connect:renew under it — B-104), opens it, saves
# the file. Window-only: no Shell verb, no hand-built grant.
.PHONY: e2e-webrtc-shared-folder
# The operator's sentence end to end (`B-130`, HANDOFF-2026-11-11-f next-ready 1):
# two browsers loaded the way the desktop's app server hands them out, meeting
# in Peer Connections (no Shell), a folder shared and kept, Wordsmith saving on
# A through `x-fs`, B opening and editing its kept copy, and A's still-open app
# reloading with B's words. Needs a dist that CARRIES THE APPS, built here with
# the desktop's own publish settings (BUILD=1), into $(DOC_DIST) so dist/ is
# untouched.
#   make e2e-webrtc-doc-app BUILD=1 DIST_PAIR_OK=1    build + run
#   DOC_APP=notebook|spreadsheets|code-editor          another DocLink app
DOC_DIST ?= dist-docflow
.PHONY: e2e-webrtc-doc-app
e2e-webrtc-doc-app:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-doc-app SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) --no-print-directory wasm DIST=$(DOC_DIST)
	@python3 tools/apps-slim.py $(APPS_SRC) $(APPS_SLIM)-docflow $(APPS_EXCLUDE)
	@$(MAKE) --no-print-directory site OUT=$(DOC_DIST) APPS_DIST=$(APPS_SLIM)-docflow NO_SITES=1 DEPLOY_CONFIG=1 SURFACE=chrome ALLOW_DIRTY=1; rc=$$?; rm -rf $(APPS_SLIM)-docflow; exit $$rc
endif
	@test -f $(DOC_DIST)/entity-worker_bg.wasm || { echo "!! $(DOC_DIST)/ not built — run 'make e2e-webrtc-doc-app BUILD=1'"; exit 1; }
	@./tools/dist-pair-check.sh $(DOC_DIST) --strict
	@echo ">>> e2e-webrtc-doc-app: two browsers, Peer Connections, Files, $${DOC_APP:-wordsmith} — the whole sentence"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; RIG_DIST=$(DOC_DIST) SPIKE=spike_doc_app_round_trip.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-doc-app: PASS"; \
	 else echo ">>> e2e-webrtc-doc-app: FAIL (rc=$$rc) — the checks table names the step"; fi; \
	 exit $$rc

e2e-webrtc-shared-folder:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-shared-folder SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-shared-folder)
	@echo ">>> e2e-webrtc-shared-folder: two browsers, Files' Shared with me, share after connect"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; SPIKE=spike_shared_folder_over_webrtc.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-shared-folder: PASS"; \
	 else echo ">>> e2e-webrtc-shared-folder: FAIL (rc=$$rc) — the checks table names the phase"; fi; \
	 exit $$rc

# ⭐ `B-227` slice 4 — THE HAND RUN, SCRIPTED (`DESIGN-2026-11-29-a` §5). The
# shared-folder gate with `HAND_RUN=1`: the boot log read (H0), an edit arriving
# with nobody pressing (H1), into an UNFOCUSED window (H2), B's whole browser
# frozen past A's liveness deadline and thawed (H3, `podman pause` — the K-73
# shape), and a 3-deep tree with a level over a page (H5). Every surface is
# screenshot into HAND_RUN_DIR for the human pass, which is the one part of a
# hand run no script replaces. ~25 min. `tools/e2e/webrtc-rung1/hand_run.py`.
HAND_RUN_DIR ?= $(CURDIR)/artifacts/hand-runs/$(shell date +%Y-%m-%d-%H%M)
.PHONY: hand-run
hand-run:
	@command -v podman >/dev/null 2>&1 || { echo ">>> hand-run SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,hand-run)
	@echo ">>> hand-run: the shared-folder gate + H0-H5 faults; screenshots -> $(HAND_RUN_DIR)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; HAND_RUN=1 HAND_RUN_DIR=$(HAND_RUN_DIR) SPIKE=spike_shared_folder_over_webrtc.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> hand-run: PASS — now read the screenshots in $(HAND_RUN_DIR)"; \
	 else echo ">>> hand-run: FAIL (rc=$$rc) — the checks table names the phase; screenshots in $(HAND_RUN_DIR)"; fi; \
	 exit $$rc

# B-164's BROWSER GATE: the shared-folder ladder to phase 7, then A stops sharing
# and B's read on the token it ALREADY HOLDS is refused (a revoke, not the token's
# 1 h ttl), then B's renew finds nothing. WITHDRAW=reload reloads A's page straight
# after the press, so the next boot's pass has to finish the withdrawal; WITHDRAW=hidden
# puts A's tab in the background after it (a regression row; the duty clock's gate is
# `SYNC_HIDDEN=1 ENGINE_B=chrome make e2e-webrtc-shared-folder` — Chromium, because Firefox
# keeps a hidden tab's frames running, throttled). Both arms:
# MODE=direct (default) / MODE=worker. The native rows are `share::withdrawal_tests`.
.PHONY: e2e-webrtc-share-withdrawal
WITHDRAW ?= 1
e2e-webrtc-share-withdrawal:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-share-withdrawal SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-share-withdrawal)
	@echo ">>> e2e-webrtc-share-withdrawal: two browsers, a folder shared then withdrawn (WITHDRAW=$(WITHDRAW))"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; SHARE_WITHDRAW=$(WITHDRAW) SPIKE=spike_shared_folder_over_webrtc.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-share-withdrawal: PASS"; \
	 else echo ">>> e2e-webrtc-share-withdrawal: FAIL (rc=$$rc) — the checks table names the phase"; fi; \
	 exit $$rc

# THE SAME TRANSFER FROM A COLD PROFILE — no reload, so nothing was ever read
# out of localStorage at boot. This is the arm that matches what a person
# actually does: open the app for the first time, add a rendezvous node, send
# a file. It exists because `e2e-webrtc-file`'s reload is exactly what warms
# the profile — `resolve_provisioning_quietly`'s middle source is the
# localStorage selection mirror, readable only at boot — so every file run
# this repo has ever done was on the warm path, and none of them could have
# exhibited the 2026-09-07 establisher defect.
#
# Distinct from `e2e-webrtc-meet-noreload`: that one proves a late-armed seam
# carries a chat message (one dispatch, one entity). This proves it carries a
# multi-chunk closure walk over `system/content`, which is a different load on
# the same seam and is what the original report was trying to do.
#
# Direct arm only — the spike refuses on Worker rather than passing a run that
# proves nothing, since `InitParams.webrtc` is Init-only upstream.
.PHONY: e2e-webrtc-file-noreload
e2e-webrtc-file-noreload:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-file-noreload SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-file-noreload)
	@echo ">>> e2e-webrtc-file-noreload: cold profile, connector added mid-session, NO reload, then SERVE a file ($(FILE_SIZE) bytes)"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; NO_RELOAD=1 FILE_SIZE="$(FILE_SIZE)" SPIKE=spike_file_over_webrtc.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-file-noreload: PASS — a file crossed from a COLD profile, no reload"; \
	 else echo ">>> e2e-webrtc-file-noreload: FAIL (rc=$$rc) — read which phase failed: the in-session arm (step 1), the meet, offer (serving), offers (the manifest crossing), or pull (the closure walk)"; fi; \
	 exit $$rc

# THE SAME FILE TRANSFER, ACROSS TWO DIFFERENT ENGINES — and the reason this
# target exists is that its absence hid a shipped defect.
#
# Every WebRTC gate above is Firefox↔Firefox. That is the one pair which cannot
# exhibit a data-channel message-size defect: Firefox negotiates a ~1 GiB
# `maxMessageSize` and fragments internally, where Chromium advertises 262 144
# and does not — and a pair takes the SMALLER of the two. So when a real
# Android(Chrome) → desktop(Firefox) transfer of a 6.5 MB photo stalled after one
# progress line, `make e2e-webrtc-file` was green and stayed green. Not green by
# inheritance (AP31): green because **the failing configuration was not in the
# test population at all**.
#
# Two deliberate differences from `e2e-webrtc-file`, both load-bearing:
#
#   · `ENGINE_B=chrome` — MIXED, not Chrome↔Chrome. A same-engine pair of either
#     kind agrees with itself; the ceiling that bit us is the one two DIFFERENT
#     engines negotiate, and it is also what a phone talking to a laptop is.
#   · `FILE_SIZE` defaults to the operator's actual file (6.5 MB, several FastCDC chunks),
#     not the 700 000 the Firefox gate uses. That spans more than one `file_offer::FETCH_BATCH`
#     batches, so it exercises repeated multi-megabyte responses rather than one.
#
# Slower and heavier than the Firefox gate (it pulls a second Selenium image and
# moves 6.5 MB), so it is its own target rather than the default. Run it for ANY
# change to the data-channel pump, the transfer batch sizes, or `file_offer`.
CROSS_FILE_SIZE ?= 6500000
e2e-webrtc-file-crossengine:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-file-crossengine SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-file-crossengine)
	@echo ">>> e2e-webrtc-file-crossengine: A=firefox B=chrome, $(CROSS_FILE_SIZE) bytes"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; ENGINE_A=firefox ENGINE_B=chrome FILE_SIZE="$(CROSS_FILE_SIZE)" \
	   SPIKE=spike_file_over_webrtc.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-file-crossengine: PASS — a file crossed between two DIFFERENT engines"; \
	 else echo ">>> e2e-webrtc-file-crossengine: FAIL (rc=$$rc) — check the engines the spike printed before reading anything else; a run where both came up firefox proves nothing"; fi; \
	 exit $$rc

# §4.5.1's AUTOMATIC half: the node is started serving a reflector and PUBLISHES
# it in `advertise`; the browsers are handed nothing and type nothing. They add
# the connector, ask the node what it serves, store the answer on the row, and
# the ICE agent comes up configured.
#
# The contrast with `e2e-webrtc-meet E2E_ICE=…` is the whole point: that proves a
# user CAN type a reflector, this proves they no longer have to. Passing here
# with an empty `ice=` on the connector row is what says the automatic half
# works end to end — node → advertise → registry row → provisioning → ICE agent.
#
# ICE_URI is deliberately a plain (unreachable) STUN address by default: this
# gate asserts the reflector reaches the AGENT, not that it traverses anything.
# `e2e-webrtc-traverse` is what proves traversal, and it drives real media.
ICE_URI ?= stun:198.51.100.7:3478
e2e-webrtc-advertised:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-advertised SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-advertised)
	@echo ">>> e2e-webrtc-advertised: the node publishes its reflector (§4.5.1); the browsers type NOTHING"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; E2E_NODE_REFLECTION="$(ICE_URI)" SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-advertised: PASS"; else echo ">>> e2e-webrtc-advertised: FAIL (rc=$$rc)"; fi; \
	 exit $$rc

# The NEGATIVE control: the same two browsers, but on ISOLATED networks with no
# route between them — what "two peers behind different NATs" looks like to the
# app. Rendezvous still works (both reach the node through the host); the data
# channel must NOT open, because `resolve_webrtc_provisioning` hardcodes
# `ice_servers: Vec::new()` and host candidates cannot cross.
#
# PASSING MEANS THE CONNECTION FAILED, on purpose. This is the instrument that
# measures the ICE gap rather than reasoning about it, and it is the standing
# answer to "e2e-webrtc-meet is green, so we work on the internet" — that gate
# runs on ONE subnet, where host candidates always work.
#
# When ICE servers land (EXTENSION-SIGNALING §4.5.1 reflection endpoints), flip
# EXPECT_NO_MEDIA off and this same rig becomes the positive NAT-traversal gate.
e2e-webrtc-nat:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-nat SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-nat)
	@echo ">>> e2e-webrtc-nat: NEGATIVE control — two isolated networks, media must NOT cross"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; TOPOLOGY=split EXPECT_NO_MEDIA=1 SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-nat: PASS (discovery works, media does not — the ICE gap, measured)"; \
	 else echo ">>> e2e-webrtc-nat: FAIL (rc=$$rc) — read the RESULT line above; media crossing is the interesting case"; fi; \
	 exit $$rc

# The POSITIVE traversal rig: two peers behind two SEPARATE NAT routers, each
# with its own external address, plus a self-hosted STUN responder on the
# transit network (`tools/e2e/webrtc-rung1/nat_topology.sh`). This is the
# topology `e2e-webrtc-nat` cannot build — host masquerade gives both peers ONE
# external address, which is why a STUN result there is unreadable.
#
# GREEN: two peers behind two separate NATs meet at a name and exchange messages
# over WebRTC, first negotiation, 5 offer deposits/side (inside §11.5's bound of
# 8), 3/3 runs. This is the gate that says "works across networks" — the shared
# bridge gates never could.
#
# It was red until the RIG was fixed, not the app: the routers were ACCEPTING
# unsolicited inbound UDP, which confirmed a conntrack entry occupying the exact
# reply tuple each peer's own outbound punch needed, so both sides were remapped
# to ports the other had never heard of. A real NAT drops that packet. See
# nat_topology.sh. The `bucket_full` and `Unknown ufrag` failures that looked
# like app bugs were downstream of it and vanished with it.
#
# Needs `make wasm` first. Builds two small images on first run (a router with
# iptables, a firefox with iproute2); both are cached afterwards.
e2e-webrtc-traverse:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-traverse SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-traverse)
	@echo ">>> e2e-webrtc-traverse: two peers, two NATs, one STUN — does media cross?"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; TOPOLOGY=nat SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-traverse: PASS — media crossed two NATs (the traversal gate)"; \
	 else echo ">>> e2e-webrtc-traverse: FAIL (rc=$$rc) — read the '§6.5 establishment' block: the FIRST failure per side is the informative one, the last reports consequences"; fi; \
	 exit $$rc

# `make e2e-webrtc-idle` — the OTHER half of the §10.3 seam gate.
#
# EXTENSION-NETWORK Amendment 14 requires the connection the seam returns to
# survive idle ("a punched NAT mapping expires on silence and an idle punched
# connection dies in a way no same-host test reproduces"), and §11.5's gate says
# "a direct punched transport that SURVIVES IDLE". `e2e-webrtc-traverse` proves
# establishment and carriage and then tears down — this runs the same rig, goes
# quiet for longer than the routers' UDP mapping lives, and speaks again.
#
# The two knobs are a pair and the gate checks their ratio: IDLE_SECS must
# exceed UDP_TIMEOUT or the mapping was never at risk and the run is refused
# rather than reported green. Defaults 90s quiet against a 30s mapping (3x);
# 30s is inside the range real home routers use for UDP.
#
# It also reports WHICH MECHANISM held the mapping open, by counting packets
# across each router during the quiet window — because if the app chatters, the
# mapping was refreshed by traffic and the run has tested nothing. That number
# is the point, not a diagnostic: arch asked for it so the next substrate can
# reuse the result.
IDLE_SECS ?= 90
UDP_TIMEOUT ?= 30
e2e-webrtc-idle:
	@command -v podman >/dev/null 2>&1 || { echo ">>> e2e-webrtc-idle SKIPPED: podman not found on host"; exit 0; }
ifneq ($(strip $(BUILD)),)
	@$(MAKE) wasm
endif
	$(call require_fresh_dist,e2e-webrtc-idle)
	@echo ">>> e2e-webrtc-idle: two NATs, $(IDLE_SECS)s of silence against a $(UDP_TIMEOUT)s UDP mapping"
	@bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true
	@rc=0; TOPOLOGY=nat SPIKE=spike_meet_then_chat.py SPIKE_ARGS="" \
	   IDLE_SECS=$(IDLE_SECS) UDP_TIMEOUT=$(UDP_TIMEOUT) \
	   bash tools/e2e/webrtc-rung1/rung1_repro.sh || rc=$$?; \
	 bash tools/e2e/webrtc-rung1/rung1_repro.sh teardown >/dev/null 2>&1 || true; \
	 echo; if [ $$rc -eq 0 ]; then echo ">>> e2e-webrtc-idle: PASS — the transport survived $(IDLE_SECS)s of silence (read the 'mechanism' line before quoting this)"; \
	 elif [ $$rc -eq 2 ]; then echo ">>> e2e-webrtc-idle: INCONCLUSIVE — the transport behaved correctly; the RUN could not establish that it was tested. Read the 'mechanism' line: today this exits 2 because the chat poll keeps the link busy at ~50 pkt/s/side, so nothing goes idle. That is a finding, not a failure."; \
	 else echo ">>> e2e-webrtc-idle: FAIL (rc=$$rc) — idle survival genuinely broke (no delivery, or the channel was rebuilt). This is the state that means a regression"; fi; \
	 exit $$rc

# Tauri desktop (DEBUG WASM by default + debug backend, logs to stdout).
# Use this for development — the fast dev loop. Debug WASM is STABLE in Tauri:
# the `[profile.dev.package.*]` overrides in Cargo.toml (curve25519-dalek,
# ed25519-dalek, sha2, block-buffer → overflow-checks=false) already neutralize
# the only debug-build panics, so there is NO reason to pay the release tax to
# just run the app. The old default was `wasm-release` (fat LTO + codegen-
# units=1 + wasm-opt -Oz) — three whole-module, non-incremental passes that
# re-run from scratch every launch (caching can't touch them), which is why it
# took "forever". Those belong to `tauri-bundle` (shipping size), not the dev
# loop. Want the size-optimized artifact here anyway? `make tauri-run
# TAURI_WASM=wasm-release`. (With debug WASM the WebKit Inspector source-maps
# Rust again; the release profile strips that.)
#
# NOTE: Same unified bundle as `make wasm`; runtime boot detects Tauri
# and forces Direct mode (src/main.rs). WebKitGTK ≤ 2.52 lacks
# `WorkerNavigator.storage`, so worker-mode OPFS init HARD-FAILS there
# (it does not silently in-memory — build_async returns Err, which would
# round-trip and fall back to Direct+banner). We preemptively force Direct
# in Tauri to skip that wasted failed-worker spawn. Browser deployments get
# worker-mode automatically via capability detection. Tracked in
# WORKER-MODE-LIVING-DOC §3.6.
TAURI_WASM ?= wasm
tauri:
	@DIST='$(DIST)' TARGET_DIR='$(TARGET_DIR)' EXTRA_RUN_ENV='$(EXTRA_RUN_ENV)' ./tools/build-lock.sh $(MAKE) --no-print-directory _tauri

_tauri: $(TAURI_WASM)
	# Re-embed the freshly-built frontend. `tauri::generate_context!()`
	# (src-tauri/src/lib.rs) reads ../dist at macro-expansion time, but
	# cargo's incremental compiler can't see that dependency — so when only
	# dist/ changed it leaves lib.rs "up to date" and embeds the STALE
	# frontend (you launch an old UI). We bypass Tauri's CLI asset pipeline
	# here (raw `cargo build`), so nothing else tracks it. Touching the
	# embedding source forces a re-expand + re-embed every build. Cheap:
	# the $(TAURI_WASM) prerequisite reran the frontend build anyway (trunk
	# rewrites dist/), so this is never a wasted no-op.
	$(call RUN,touch src-tauri/src/lib.rs && cd src-tauri && cargo build)
	@echo ""
	@echo "Built: $(TAURI_BIN)"
	@echo "Launch (containerized, needs a display on the host): make tauri-run"
	@echo "Inspector: right-click → Inspect Element in the WebView"

# Tauri — build and run in one step, CONTAINERIZED with display passthrough.
# Host needs only make + podman (webkit2gtk lives in the image); it does need a
# display to present the window (Wayland or X11). rm -rf .tauri-home for a fresh
# cold-boot profile. See the RUN_GUI macro for the passthrough mechanics.
tauri-run: tauri-port-preflight tauri
	$(call RUN_GUI,$(TAURI_BIN))

# Build in the container, RUN NATIVELY on the host — the conventional desktop
# model, and the SIMPLE one: the container-built binary is a normal host process,
# so NONE of the containerization-at-runtime plumbing applies. Your REAL $HOME,
# your real filesystem (the file-transfer share is just `~/.entity/tori-share`
# in your actual home — no SHARE_DIR mount), the native display (no passthrough,
# no SELinux flag, no keep-id). The build stays fully containerized (no host
# cargo/rust); the ONLY host runtime dep is the WebKitGTK library the binary
# dynamically links — a GUI runtime lib, not a build toolchain. Missing it? this
# prints how to get it and stops. NOTE: on an IMMUTABLE distro (Silverblue/
# Kinoite) you can't layer a lib onto the host cheaply — there, don't use this;
# use `make tauri-run HOST_HOME=1` (the container supplies webkit like a Flatpak,
# HOST_HOME gives it your real filesystem). This target is for mutable hosts.
host-run: tauri-port-preflight tauri
	@if ! ldconfig -p 2>/dev/null | grep -q libwebkit2gtk-4.1.so.0; then \
	  echo "native run needs the WebKitGTK 4.1 runtime the binary links against."; \
	  if [ -f /run/ostree-booted ]; then \
	    echo "  This is an IMMUTABLE (ostree) host — don't layer libs onto it. Instead:"; \
	    echo "      make tauri-run HOST_HOME=1   # container carries webkit; runs on your real \$$HOME"; \
	  else \
	    echo "    sudo dnf install webkit2gtk4.1            # Fedora"; \
	    echo "    sudo apt install libwebkit2gtk-4.1-0      # Debian / Ubuntu"; \
	    echo "  (everything else it needs — gtk3, libsoup3 — is already present here.)"; \
	    echo "  Or run fully containerized instead: make tauri-run"; \
	  fi; \
	  exit 1; \
	fi
	@# **WebKitGTK's WebRTC backend is GStreamer, and a host missing its
	@# elements gets a WebView whose RTCPeerConnection constructs and then
	@# gathers nothing.** Not fatal — the app boots, meets, and simply never
	@# connects — which is exactly the shape that cost three sessions to find,
	@# so it warns rather than passing in silence. The container path has these
	@# baked in (see the Dockerfile); host-run borrows the host's.
	@if ! ls /usr/lib64/gstreamer-1.0/libgstwebrtc.so /usr/lib/x86_64-linux-gnu/gstreamer-1.0/libgstwebrtc.so >/dev/null 2>&1; then \
	  echo "!! no GStreamer webrtcbin on this host — peer-to-peer connections will not work."; \
	  echo "   The app will still boot and still MEET other devices; nothing will connect."; \
	  echo "    sudo dnf install gstreamer1-plugins-bad-free gstreamer1-plugins-good   # Fedora"; \
	  echo "    sudo apt install gstreamer1.0-plugins-bad gstreamer1.0-nice            # Debian / Ubuntu"; \
	  echo "   (or run fully containerized: make tauri-run)"; \
	fi
	@echo "==> running the container-built binary NATIVELY on the host"
	@$(if $(strip $(REPOS)),$(_repos_host_links) && echo "==> B versions at start: $(REPOS)",true)
	$(_repos_host_env)$(TAURI_BIN)

# **B with no window** (`B-398`): `entity-browser-node`, the native peer as a program of its own, with
# the release app embedded (`node/build.rs` reads `dist/`, which `wasm-release` has just written). It
# links no graphics stack, so the window's GPU-library collisions (`B-383`) cannot reach it; a browser
# on `http://localhost:<app-server port>/` is its window. Staged as `artifacts/entity-browser-node_<v>_linux_x64`.
#   make node                 # then: ./artifacts/entity-browser-node_<v>_linux_x64   (Ctrl-C stops it)
node: wasm-release
	$(call RUN,touch node/build.rs && cargo build --release -p entity-browser-node)
	@mkdir -p artifacts && cp -f target/release/entity-browser-node artifacts/entity-browser-node_$(DIST_VERSION)_linux_x64
	@echo "  staged  artifacts/entity-browser-node_$(DIST_VERSION)_linux_x64  ($$(du -h artifacts/entity-browser-node_$(DIST_VERSION)_linux_x64 | cut -f1))"

# ⭐ **A domain's peer builds the code host's published version, headless, and exits** (`B-407`; meta
# `-18-d` BR-18d-1). `DOMAIN_DATA` is the domain's data directory (`PUBLISH_KEYS_ROOT/<domain>/`, the
# `ENTITY_DATA_DIR` its `publish` runs with): its key `publish/keypair` is LOADED, never made, and its one
# store is `publish/repos/{peer}/`. Nothing listens. Exit 0 the build ended · 1 failed or refused · 2 bad
# words. `OUT_FILES=<dir>`: each output as a plain file there, with its `.sha256` (BR-18d-3).
# `SCRATCH=<dir>`: the build's runs and image contexts; default `${XDG_CACHE_HOME:-~/.cache}/entity-publish/<domain>/`,
# and never inside `DOMAIN_DATA` (meta `-21-h` MB-18a-3).
# ⚠ Runs the binary ON THE HOST, as `host-run` does, because the build's steps are the host's
# rootless podman (`memory/containers-and-the-host`); built in the image like every binary here.
#   make domain-build DOMAIN_DATA=~/.config/entity-publish/theentitysystem.org \
#        CODE_ORIGIN=https://entitychurch.org CODE_PEER=<its peer id> REPO=entity-browser-rust
domain-build: image
	@test -n "$(DOMAIN_DATA)" -a -n "$(CODE_ORIGIN)" -a -n "$(CODE_PEER)" -a -n "$(REPO)" || { echo "domain-build: DOMAIN_DATA, CODE_ORIGIN, CODE_PEER and REPO are required (make help)" >&2; exit 2; }
	$(call RUN,cargo build -p entity-browser-node)
	$(CARGO_TARGET)/debug/entity-browser-node build --data=$(DOMAIN_DATA) --origin=$(CODE_ORIGIN) --author=$(CODE_PEER) --repo=$(REPO) $(if $(VERSION),--version=$(VERSION),) $(if $(OUT_FILES),--out=$(OUT_FILES),) $(if $(SCRATCH),--scratch=$(SCRATCH),)

# Build a portable **AppImage** — a single self-contained file bundling the
# binary + webkit2gtk + every runtime lib (Tauri's bundler). This is the
# RELEASE-distribution artifact: it runs on other Linux hosts with NO dev
# toolchain (no podman, no make, no host webkit). Built fully in-container
# (`APPIMAGE_EXTRACT_AND_RUN=1` because the container has no FUSE; the bundler
# downloads linuxdeploy/appimagetool). `touch lib.rs` forces a fresh dist/
# re-embed (same reason as `make tauri`). First cut for release builds — see
# docs/RELEASE-READINESS.md when we harden it (icon set, signing, deb/rpm).
# NOTE: to *run* an AppImage the target host needs FUSE; on a FUSE-less host
# (this immutable box included) launch it with `--appimage-extract-and-run`.
appimage: wasm-release
	$(call RUN,touch src-tauri/src/lib.rs && cd src-tauri && APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=1 cargo tauri build --bundles appimage)
	$(call RUN,./tools/appimage-repack.sh src-tauri/target/release/bundle $(DIST_VERSION))
	@echo ""
	@echo "=== portable AppImage(s) built ==="
	@find src-tauri/target -name '*.AppImage' -exec ls -lh {} \; 2>/dev/null | awk '{print "  " $$NF "  (" $$5 ")"}'
	@echo "  run on a FUSE host:      ./<name>.AppImage"
	@echo "  run on a FUSE-less host: ./<name>.AppImage --appimage-extract-and-run"

# Content-baked desktop bundle: embed the SPA **plus published sites/apps** into
# the Tauri binary, served same-origin from the WebView's asset protocol (no
# server, fully offline). The ordering is load-bearing and is exactly why plain
# `make tauri` can't do it: wasm-release FIRST (trunk WIPES dist/), THEN publish
# INTO dist/ (cleans only its own roots — sites/content/{peer} — leaving the SPA),
# THEN embed. Same publish knobs as `make site`
# (INGEST / APPS_DIST / CONFIG_SITE / SURFACE / WINDOW_TYPE / LOCKED / IDENTITY_SEED);
# --deployment-config is implied (a baked bundle must boot into its content).
#
# INGEST / APPS_DIST may point ANYWHERE (absolute or relative) — the recipe stages
# them into repo-local dirs first, because the publish runs in a container that
# only bind-mounts this repo (so an external path isn't visible inside). You do
# NOT copy anything by hand:
#   make tauri-bundle-run APPS_DIST=../entity-apps/dist CONFIG_SITE=demo
#
# NOTE: a returning desktop app keeps its DURABLE config, which wins over the
# baked deployment config (persisted > fetched > build-time). A fresh install
# boots into the baked content; to re-test, clear ~/.local/share/<app-identifier>.
# (HOISTED to the top of the file — `federation`'s own `EXTRA_RUN_ENV :=` is a
# target-specific IMMEDIATE assignment, and Make expands those where it reads
# them, so a `:=` defined below its first use expands to the empty string and
# the container gets `APPS_DIST=` with nothing saying so. See the block beside
# the declarations.)
# The FOURTH axis, and it had no make variable at all until 2026-09-17 —
# `--gather` shipped on 2026-09-12, five days after `FEED=` was added for
# exactly this reason and recorded in AGENTS.md as *"an axis with a flag and no
# staged make variable is an axis a person cannot publish."* The lesson was
# written down one axis over and did not fire on the axis that landed next.
#
#   GATHER='<peer_id>@<dir> <peer_id>@<dir>'   → --gather=<peer>@<staged> …
#
# Space-separated because §6 lets one publish carry several authors, and the
# spelling is the CLI's so a refusal naming `--gather` reads back here without
# a lookup. Each source is staged under the AUTHOR's own peer id rather than an
# ordinal: `parse_gathers` already refuses the same author twice (one subject,
# one derived key), so the id is unique by the rule that matters and a stage
# path cannot collide without the binary having already refused.
GATHER_STAGE := .gather-stage
# The FIFTH axis (`B-374`), staged in the commit that adds `--repo`, for the rule above:
#
#   PUBLISH_REPOS='<dir> <id>=<dir> …'   → --repo=<staged> · --repo=<id>=<staged> …
#
# Each directory is staged to `.repos-stage/<id or the directory's name>`, so the id the binary makes
# from the name is the one the caller's directory has. A git checkout stages only the files its git
# lists, plus `.git` (the publish versions a checkout as its git sees it, so the container's
# `dir::stage` must see the same view): never `target/`, which `cp -r` copied whole before
# `dir::stage` filtered it (meta MB-15a-3; 139 GB logical on a working checkout). Anything else is
# copied whole. ⛔ **A `)` in a case pattern here closes make's `$(if` — write `(pattern)`**
# (MB-15a-1; gate `tools/make-recipe-lint.sh`). ⚠ Not `REPOS`: that is B's at-start set.
REPOS_STAGE := .repos-stage
repo_stage_name = $(if $(findstring =,$(1)),$(word 1,$(subst =, ,$(1))),$(notdir $(patsubst %/,%,$(1))))
# The author half and the directory half of one `peer@dir` spec.
gather_peer = $(word 1,$(subst @, ,$(1)))
gather_dir  = $(word 2,$(subst @, ,$(1)))
# Stage an out-of-mount INGEST / APPS_DIST into repo-local dirs, so a path
# ANYWHERE on the host works with a publish that runs in a container mounting
# only the parent meta dir.
#
# **This is shared by every publish target on purpose.** It lived only on
# `tauri-bundle` for a while, and the consequence was not "site is less
# convenient" — it was that the real sources (papers and entity-apps, which sit
# in a sibling meta tree) had to be hand-copied before `make site` could see
# them at all. A manual copy step is a step you can skip, and skipping the
# APPS_DIST half is exactly the omission that deletes a domain's whole apps
# tree. Convenience here removes a footgun, it does not just save typing.
#
# Always copies when the variable is set, rather than testing whether the path
# happens to be inside the mount: one behaviour is predictable, and "it worked
# on my machine because my checkout was in the right place" is the failure this
# replaces.
#
# Skipped entirely under VERIFY=1: `--verify` walks the OUTPUT directory and
# never reads a source (that is the whole point — a shipped tree can be checked
# without still having what produced it), so staging there would copy a
# multi-hundred-megabyte corpus to look at none of it.
define stage_publish_sources
	$(if $(VERIFY),,@rm -rf $(INGEST_STAGE) $(APPS_STAGE) $(FEED_STAGE) $(GATHER_STAGE) $(REPOS_STAGE))
	$(if $(VERIFY),,$(if $(INGEST),@echo "==> staging INGEST=$(INGEST) → $(INGEST_STAGE)/ (the publish container mounts only this repo)"))
	$(if $(VERIFY),,$(if $(INGEST),@cp -r $(INGEST) $(INGEST_STAGE)))
	$(if $(VERIFY),,$(if $(APPS_DIST),@echo "==> staging APPS_DIST=$(APPS_DIST) → $(APPS_STAGE)/"))
	$(if $(VERIFY),,$(if $(APPS_DIST),@cp -r $(APPS_DIST) $(APPS_STAGE)))
	$(if $(VERIFY),,$(if $(FEED),@echo "==> staging FEED=$(FEED) → $(FEED_STAGE)/"))
	$(if $(VERIFY),,$(if $(FEED),@cp -r $(FEED) $(FEED_STAGE)))
	$(if $(VERIFY),,$(if $(GATHER),@mkdir -p $(GATHER_STAGE); for g in $(GATHER); do \
	  peer=$${g%%@*}; dir=$${g#*@}; \
	  if [ "$$peer" = "$$dir" ] || [ -z "$$peer" ] || [ -z "$$dir" ]; then \
	    echo "make: GATHER spec '$$g' is not <peer_id>@<dir>" >&2; exit 1; fi; \
	  echo "==> staging GATHER=$$g → $(GATHER_STAGE)/$$peer/"; \
	  cp -r "$$dir" "$(GATHER_STAGE)/$$peer"; \
	done))
	$(if $(VERIFY),,$(if $(PUBLISH_REPOS),@mkdir -p $(REPOS_STAGE); for r in $(PUBLISH_REPOS); do \
	  case "$$r" in (*=*) name=$${r%%=*}; dir=$${r#*=};; (*) dir=$$r; name=$$(basename "$$dir");; esac; \
	  if [ ! -d "$$dir" ]; then echo "make: PUBLISH_REPOS entry '$$r' is not a directory" >&2; exit 1; fi; \
	  mkdir -p "$(REPOS_STAGE)/$$name" || exit 1; \
	  if [ -e "$$dir/.git" ] && command -v git >/dev/null 2>&1; then \
	    echo "==> staging PUBLISH_REPOS=$$r → $(REPOS_STAGE)/$$name/ (the files its git lists, and .git)"; \
	    git -c safe.directory='*' -C "$$dir" ls-files -z --cached --others --exclude-standard \
	      > "$(REPOS_STAGE)/.$$name.list" || exit 1; \
	    tar -C "$$dir" --null --no-recursion --ignore-failed-read -T "$(REPOS_STAGE)/.$$name.list" -cf - \
	      | tar -C "$(REPOS_STAGE)/$$name" -xf - || exit 1; \
	    cp -r "$$dir/.git" "$(REPOS_STAGE)/$$name/.git" || exit 1; \
	    rm -f "$(REPOS_STAGE)/.$$name.list"; \
	  else \
	    echo "==> staging PUBLISH_REPOS=$$r → $(REPOS_STAGE)/$$name/"; \
	    cp -r "$$dir/." "$(REPOS_STAGE)/$$name/" || exit 1; \
	  fi; \
	done))
endef
define unstage_publish_sources
	@rm -rf $(INGEST_STAGE) $(APPS_STAGE) $(FEED_STAGE) $(GATHER_STAGE) $(REPOS_STAGE)
endef
# What `tools/make-recipe-lint.sh` expands under `make -n` on every branch, then hands to `sh -n`.
# Never run it without `-n`: it stages and unstages, and publishes nothing.
_publish-staging-recipe:
	$(stage_publish_sources)
	$(unstage_publish_sources)
# The flags every staged publish passes — the staged paths, never the caller's.
#
# ── THE SITE ARM HAS NO DEFAULT, HERE OR IN THE BINARY ────────────────────────
# `publish` takes exactly one of `--ingest=` / `--demo-sites` / `--no-sites` and
# REFUSES silence (`SiteSource`, src/domain/content_site/publish.rs). The make spelling
# is deliberately the same three words, so a refusal naming `--demo-sites` is
# read back here as `DEMO_SITES=1` without having to look anything up:
#
#   INGEST=<dir>    a render/ emit           → --ingest=<staged>
#   DEMO_SITES=1    the bundled demo set     → --demo-sites
#   NO_SITES=1      a feed-only/apps-only    → --no-sites
#
# **Do NOT give this a default.** Defaulting to `--demo-sites` when INGEST is
# empty reproduces, one layer up, exactly the defect that was fixed one layer
# down: silence publishing content nobody asked for, over a domain's real sites,
# exiting 0. The release-coordination seat's estate configuration reached the same rule for the
# same reason — *"all three are required and none of them defaults."*
#
# Nothing is emitted under VERIFY=1 and that is correct: `--verify` reads an
# output tree and resolves no source, so the binary returns before the arm is
# examined.
SITE_ARM_FLAG = $(if $(VERIFY),,$(if $(INGEST),--ingest=$(INGEST_STAGE),$(if $(DEMO_SITES),--demo-sites,$(if $(NO_SITES),--no-sites,))))
APPS_STAGED_FLAG   = $(if $(APPS_DIST),--ingest-apps=$(APPS_STAGE),)
FEED_STAGED_FLAG   = $(if $(FEED),--ingest-feed=$(FEED_STAGE),)
GATHER_STAGED_FLAG = $(foreach g,$(GATHER),--gather=$(call gather_peer,$(g))@$(GATHER_STAGE)/$(call gather_peer,$(g)))
REPOS_STAGED_FLAG  = $(foreach r,$(PUBLISH_REPOS),--repo=$(if $(findstring =,$(r)),$(call repo_stage_name,$(r))=,)$(REPOS_STAGE)/$(call repo_stage_name,$(r)))
# The SIXTH axis (`B-407` BR-18d-2): PUBLISH_BUILDS='<repository id> <peer>/<repository id> …' → --builds=…
# each. Nothing to stage: the builds are read from the store `make domain-build` wrote, the publisher's
# own (`{ENTITY_DATA_DIR}/publish/repos/{peer}/`). Only the repositories named have their builds published.
BUILDS_FLAG = $(foreach b,$(PUBLISH_BUILDS),--builds=$(b))

# THE ONE publish flag list: every make knob that maps to a `publish` flag, in one
# place. `site`, `site-serve` and `_tauri-bundle` each kept their own copy, and the
# copies drifted (B-132: site-serve dropped PLAN/VERIFY/HTML_ONLY/PUBLISHED_AT,
# _tauri-bundle dropped PREFIX/HTML_ONLY/PUBLISHED_AT). A target that differs sets a
# knob, it does not fork the list. Recursive (`=`), so target-specific values apply.
#   DEPLOY_CONFIG   emitted unless empty or 0 (site-serve and _tauri-bundle default 1)
#   PUBLISH_LIVE_FLAG  `--live=$(LIVE)` only when LIVE is set; site-serve always passes
#                   it, because an EMPTY --live= is its relative "open in live" banner
PUBLISH_LIVE_FLAG = $(if $(LIVE),--live=$(LIVE),)
PUBLISH_FLAGS = $(if $(PLAN),--plan,) $(if $(VERIFY),--verify,) $(SITE_ARM_FLAG) $(APPS_STAGED_FLAG) $(FEED_STAGED_FLAG) $(GATHER_STAGED_FLAG) $(REPOS_STAGED_FLAG) $(BUILDS_FLAG) $(if $(PREFIX),--prefix=$(PREFIX),) $(PUBLISH_LIVE_FLAG) $(if $(HTML_ONLY),--html-only,) $(if $(filter-out 0,$(DEPLOY_CONFIG)),--deployment-config,) $(if $(REGISTRY_PIN),--registry-pin=$(REGISTRY_PIN),) $(REGISTER_ORIGIN_FLAGS) $(REGISTER_APPS_ORIGIN_FLAGS) $(SUPERSEDE_FLAGS) $(if $(ALLOW_OUT_OF_SET_LINKS),--allow-out-of-set-links,) $(if $(SURFACE),--surface=$(SURFACE),) $(if $(APP_THEME),--app-theme=$(APP_THEME),) $(if $(WINDOW_TYPE),--window-type=$(WINDOW_TYPE),) $(if $(WINDOW_TARGET),--window-target=$(WINDOW_TARGET),) $(if $(LOCKED),--locked,) $(if $(CONFIG_SITE),--config-site=$(CONFIG_SITE),) $(if $(SET_HOME),--set-home,) $(if $(IDENTITY_SEED),--identity-seed=$(IDENTITY_SEED),) $(if $(DEMO_IDENTITY),--demo-identity,) $(if $(PUBLISHED_AT),--published-at=$(PUBLISHED_AT),)
# SUPERSEDE="OLD=NEW OLD2=NEW2" → --supersede=… each (it had no make knob at all).
SUPERSEDE_FLAGS = $(foreach x,$(SUPERSEDE),--supersede=$(x))
_tauri-bundle: DEPLOY_CONFIG := 1
_tauri-bundle: EXTRA_RUN_ENV := -e ENTITY_DATA_DIR=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/$(PUBLISH_DATA_DIR)
tauri-bundle:
	@DIST='$(DIST)' TARGET_DIR='$(TARGET_DIR)' EXTRA_RUN_ENV='$(EXTRA_RUN_ENV)' ./tools/build-lock.sh $(MAKE) --no-print-directory _tauri-bundle

# Ask publish's two refusals BEFORE the release build, not after it: both were
# measured at 328 s in (2026-11-12, B-132). Same rules as publish.rs — exactly one
# site arm, and something on some axis.
_tauri-bundle-args:
	@$(if $(strip $(SITE_ARM_FLAG)),,echo "tauri-bundle: no site arm — set exactly one of INGEST=<dir>, DEMO_SITES=1, NO_SITES=1 (publish refuses silence)" >&2; exit 2)
	@$(if $(strip $(DEMO_SITES)$(INGEST)$(APPS_DIST)$(FEED)$(GATHER)$(PUBLISH_REPOS)),,echo "tauri-bundle: NO_SITES=1 with no APPS_DIST, FEED, GATHER or PUBLISH_REPOS — nothing to publish" >&2; exit 2)

_tauri-bundle: _tauri-bundle-args wasm-release
	@mkdir -p $(PUBLISH_DATA_DIR)
	$(stage_publish_sources)
	$(call RUN,cargo run --quiet --bin entity-browser -- publish dist $(PUBLISH_FLAGS))
	$(unstage_publish_sources)
	$(call RUN,touch src-tauri/src/lib.rs && cd src-tauri && cargo build)
	@echo ""
	@echo "Built content-baked desktop app: $(TAURI_BIN)"
	@echo "Launch: make tauri-bundle-run  (or run the binary directly on a desktop session)"

tauri-bundle-run: tauri-bundle
	$(call RUN_GUI,$(TAURI_BIN))

# The desktop with the entity-apps baked in — the apps demo in one command.
# Rendezvous and the app server are on by default (memory/desktop-tauri), so a
# browser on another machine opens the URL System Overview shows and gets the
# same apps.
#
#   make tauri-apps-run            build + launch
#   make tauri-apps-run FRESH=1    from a clean desktop profile (.tauri-home)
#   make tauri-apps                build only
#
# APPS_SRC is the live entity-apps checkout (BR-9); the old archived copy
# lacked every app added since, Nix (unkernel) among them.
# APPS_EXCLUDE drops the disk-image VMs: the full dist is 1.7 GB, ~1.3 GB of it
# those six, and baking that in OOMs the build container (rustc SIGKILL,
# 2026-11-11). Both Nix machines stay in — they fetch packages from
# cache.nixos.org, so they are small (66 MB; the slim set is 331 MB, measured
# 2026-12-01). Set APPS_EXCLUDE= to try the full set on a bigger CAP_MEM.
APPS_SRC     ?= ../entity-apps/dist
APPS_EXCLUDE ?= eterm 9front reactos alpine tinycore tinkeros
APPS_SLIM    := .apps-slim
.PHONY: tauri-apps tauri-apps-run tauri-port-preflight _tauri-apps _tauri-bundle _tauri-bundle-args _tauri _wasm _wasm-release
# Refuse BEFORE the multi-minute build if the app-server port is held — the
# desktop will not serve there, and a visitor gets whatever holds it instead
# (2026-11-11: a six-day-old dist-site container; tools/port-preflight.sh).
# Listed first so a serial make checks it before building anything.
tauri-port-preflight:
	@./tools/port-preflight.sh $(or $(ENTITY_BROWSER_APP_PORT),8081) $(or $(ENTITY_BROWSER_PEER_PORT),4041)
tauri-apps:
	@DIST='$(DIST)' TARGET_DIR='$(TARGET_DIR)' EXTRA_RUN_ENV='$(EXTRA_RUN_ENV)' ./tools/build-lock.sh $(MAKE) --no-print-directory _tauri-apps

_tauri-apps:
	@python3 tools/apps-slim.py $(APPS_SRC) $(APPS_SLIM) $(APPS_EXCLUDE)
	$(MAKE) tauri-bundle APPS_DIST=$(APPS_SLIM) NO_SITES=1 SURFACE=chrome WASM_OPT=$(or $(WASM_OPT),0) WASM_PROFILE=$(or $(WASM_PROFILE),desktop)
	@rm -rf $(APPS_SLIM)

tauri-apps-run: tauri-port-preflight tauri-apps
	$(if $(FRESH),rm -rf $(TAURI_HOME),)
	$(call RUN_GUI,$(TAURI_BIN))

# Regenerate the compute-program fixture bundles (assets/programs/*.json)
# by running the UNCHANGED workbench-go authoring code in the pinned golang
# image and dumping the authored entities + per-tick oracle hashes
# (tools/program-dump; DESIGN-COMPUTE-PROGRAM-HOST-POC.md). Go is a
# fixture-generation dependency only — never part of the app toolchain.
# Needs the sibling checkouts ../entity-workbench-go and ../entity-core-go.
program-fixtures:
	mkdir -p assets/programs
	podman run --rm $(PODMAN_LABEL_OPT) \
		-v $(PARENT):$(CONTAINER_SRC_ROOT) \
		-v program-dump-gocache:/go/pkg/mod \
		-w $(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/tools/program-dump \
		docker.io/library/golang:1.25-bookworm@sha256:c268a04d59aea0b180ed9946a658cfab9e7b3391dc90eed6e4969ccff98c851f \
		sh -c "go mod tidy && go run . -out ../../assets/programs"

# Serve whatever is currently in $(DIST) (no rebuild). Fast, but does NOT
# guarantee the bundle is current — use `make build-serve` when you need
# certainty you're serving the latest optimized build.
#
# **Honors `DIST=`, and until 2026-09-02 it did not** — this recipe passed the
# literal `dist` while `site-dist` printed `make serve DIST=$(SITE_DIST_OUT)` as
# its own closing advice, so the one command for reviewing the *uploadable* tree
# silently served the SPA-only one instead. AP37: a documented invocation is a
# coupling no compiler maintains. It matters beyond tidiness because `dist/`
# carries **no `entity-deployment.json`** and `dist-site/` does, so the two trees
# differ in exactly the behaviour anyone would be serving them to compare.
#
# **It REPORTS the build pair and never refuses on it.** `serve` not rebuilding
# means it will happily serve a bundle older than the tree — and eyeballing
# behaviour in a browser IS measuring, so the staleness has to be visible. But
# serving a known-old dist on purpose is legitimate, so this is a report:
# refusing would be obnoxious, and saying nothing is how a kernel that moved
# mid-session reads as a product defect.
serve:
	@echo "  → $(SCHEME)://localhost:$(PORT)/   serving $(DIST)/   (override: make serve PORT=8082 DIST=dist-site)"
	@test -f $(DIST)/index.html || { echo "!! $(DIST)/index.html is missing — nothing to serve. Build first (make wasm / make site-dist)."; exit 1; }
	@./tools/dist-pair-check.sh $(DIST) || true
	$(call RUN_SERVE,$(DIST))

# Build WITH the demo apps (incl. the L5 Ping + Life demos) and serve — the
# one-command way to actually try L5 app-hosting in a real browser. Open the
# Apps window → "Life (L5)" to watch Conway's Life run in a WASM entity-peer
# inside a same-origin sandboxed iframe. (The demos are on by default now, so a
# plain `make serve` after any build works too; this just guarantees a fresh one.)
serve-demo: image
	$(call RUN,trunk build --features demo-apps --dist $(DIST) && ./tools/check-dist.sh $(DIST))
	@echo ""
	@echo "  → http://localhost:$(PORT)   — open the Apps window → 'Life (L5)'"
	@echo ""
	$(call RUN_SERVE,dist)

# Build the SHIPPING (release-optimized) WASM, then serve it — always the
# latest. Use this when you want certainty you're running the real
# optimized release artifact (`make serve` alone does NOT rebuild). Prints
# the bundle sizes so you can see it's the optimized build. Slower than
# `make serve` because the release profile is opt-level=z + fat LTO.
build-serve: wasm-release
	@echo ""
	@echo "=== SHIPPING (release-optimized) build — serving latest ==="
	@ls -lh dist/*.wasm 2>/dev/null | awk '{print "  " $$9 "  " $$5}'
	@echo "  → $(SCHEME)://localhost:$(PORT)   (override with: make build-serve PORT=8082)"
	@echo ""
	$(call RUN_SERVE,dist)

# ---------------------------------------------------------------------------
# pair-serve — serve an app that is ALREADY paired with this machine's node.
#
# THE PAIRING PROBLEM, AND WHY THIS IS THE ANSWER. Joining a rendezvous means
# getting a Base58 peer id onto the other device. Every channel for that is
# bad: retyping it across a room is where a real two-machine run actually
# stalls (and a typo presents as a connectivity failure), and the QR scanner
# needs a camera, which `getUserMedia` denies on the plain-http LAN origin you
# are necessarily on.
#
# But the side channel was never needed: **this machine is already serving the
# app to that device**, so the URL they have to type anyway can BE the pairing.
# `build.rs` bakes the node into the bundle; a browser that merely LOADS
# `http://<this-ip>:$(PORT)` is provisioned — nothing to copy, no QR, no
# reload, no Shell verb.
#
# The identity store makes discovery free: a backend peer is stored as
# `~/.entity/backend-peers/{peer_id}` — **the filename IS the peer id** — so
# this needs no crypto and no running Tori.
#
# Override either half explicitly:
#   make pair-serve NODE_PEER=2K… NODE_ADDR=ws://10.0.0.5:4041
BACKEND_PEER_DIR := $(HOME)/.entity/backend-peers
# Newest FIRST (`ls -t`). The sidecar `.meta` files are empty in this layout —
# no label, no flags, nothing to choose by — so mtime is the only real signal
# on disk, and it is the right one: the identity Tori touched most recently is
# the one it is running. Defaulting to it and SAYING SO beats asking the
# operator to pick between two opaque Base58 strings using information that does
# not exist (which is what the first version of this did).
NODE_CANDIDATES := $(shell ls -1t $(BACKEND_PEER_DIR) 2>/dev/null | grep -vE '\.(meta|pub|toml)$$')
NODE_PEER ?= $(firstword $(NODE_CANDIDATES))
LAN_IP ?= $(shell ip -4 addr show scope global 2>/dev/null | grep -oE 'inet [0-9.]+' | awk '{print $$2}' | head -1)
NODE_ADDR ?= $(if $(LAN_IP),ws://$(LAN_IP):4041,)

pair-serve: EXTRA_RUN_ENV := -e ENTITY_WEBRTC_NODE_PEER=$(NODE_PEER) -e ENTITY_WEBRTC_NODE_ADDR=$(NODE_ADDR)
pair-serve: pair-check wasm-release
	@echo ""
	@echo "=== serving a PRE-PAIRED build ==="
	@echo "  node    $(NODE_PEER)"
	@echo "  at      $(NODE_ADDR)"
	@echo ""
	@echo "  On the phone / the other computer, open:"
	@echo "      http://$(LAN_IP):$(PORT)"
	@echo "  That is the whole pairing. Nothing to copy, nothing to type."
	@echo "  Then: Peer Connections -> Meet -> same word on both -> File Transfer."
	@echo ""
	$(call RUN_SERVE,dist)

# Refuse BEFORE the release build rather than after it. A missing half bakes
# nothing (build.rs panics on a half-config), and the ambiguous case must be a
# question rather than a guess: picking one of several identities silently
# would serve a build pointed at a node nobody is running, which fails as "the
# rendezvous is empty" — the failure this target exists to abolish.
.PHONY: pair-check
pair-check:
	@if [ -z "$(NODE_PEER)" ]; then \
	  echo "pair-serve: no backend peer identity found in $(BACKEND_PEER_DIR)."; \
	  echo "  Start Tori once so it creates one:"; \
	  echo "    make host-run   then  System Overview -> Rendezvous -> Start"; \
	  exit 1; \
	fi
	@echo "using node identity  $(NODE_PEER)"
	@echo "  (most recently used in $(BACKEND_PEER_DIR))"
	@if [ "$(words $(NODE_CANDIDATES))" -gt 1 ]; then \
	  echo "  other identities on this machine, newest first:"; \
	  for p in $(filter-out $(NODE_PEER),$(NODE_CANDIDATES)); do \
	    echo "    $$p   last used $$(date -r $(BACKEND_PEER_DIR)/$$p '+%Y-%m-%d %H:%M')"; \
	  done; \
	  echo "  override with: make pair-serve NODE_PEER=<id>"; \
	fi
	@echo "  Tori shows the id it is actually running in System Overview -> Rendezvous."
	@echo "  If it differs from the line above, pass it explicitly."
	@if [ -z "$(NODE_ADDR)" ]; then \
	  echo "pair-serve: could not determine this machine's LAN address."; \
	  echo "  Pass it: make pair-serve NODE_ADDR=ws://<this-machine-ip>:4041"; \
	  exit 1; \
	fi

# Publish — render the site set to static no-JS HTML (the legacy-web /
# CDN / permalink projection). Headless native, no browser: builds a peer,
# reads its sites off the tree ([A] reader), projects them to
# `dist/static-demo/sites/{peer}/{site}/…` ([B1] emitter). Override the
# output dir: `make site OUT=path/to/dir`. OUT must stay UNDER the repo tree
# (the default is repo-relative): publish runs in-container with only the parent
# meta dir bind-mounted, so an absolute OUT like `/tmp/x` writes to the
# container's throwaway /tmp and the result never reaches the host. Today the source is a fresh
# peer seeded from whichever SITE ARM you name — publishing a
# durable dedicated hosting peer's real tree is the deferred peer-source
# seam (src/domain/content_site/publish.rs). Serve the result with `make serve`
# (open /static-demo/sites/<peer>/) or the printed python3 one-liner.
# Emits BOTH forms into one dir: legacy-web `.html` (sites/{peer}/…, no-JS)
# AND entity-native `.bin` content data (content/… + {peer}/sites/…, what a
# live peer ingests). Sites-scoped — never the whole peer tree.
#
#   ⚠ THE SITE ARM IS REQUIRED — exactly one of INGEST= / DEMO_SITES=1 /
#   NO_SITES=1, and `make site` with none of them REFUSES. Silence used to mean
#   "publish the bundled demo set", which is the same command line as forgetting
#   INGEST=, and the clean is wholesale — so the forgetful publish replaced a
#   domain's real sites with demo ones under that domain's own identity and
#   exited 0. The three are the same three words `publish` prints in its refusal.
#
#   INGEST=<dir>    source sites from an on-disk ingest directory (disk→tree) —
#                   any generator's output OR a hand-authored folder. One site
#                   dir, or a parent of many.
#                   Format: docs/architecture/guides/PUBLISH-INGEST-FORMAT.md;
#                   worked example: examples/entity-demo/ (make site INGEST=…).
#   DEMO_SITES=1    publish the bundled demo + entity-info set, ON PURPOSE. The
#                   dev loop, and the two estate domains that serve it.
#   NO_SITES=1      publish NO sites: a domain whose content is a feed and/or
#                   apps. Pair it with FEED= and/or APPS_DIST=; on its own the
#                   publish carries nothing and is refused. A site-free
#                   DEPLOY_CONFIG=1 emits no `home_site` and needs
#                   SURFACE=chrome, or SURFACE=window with a WINDOW_TARGET.
#   FEED=<dir>      source this peer's OWN FEED from a directory of authored
#                   posts (`*.md`, each with a `+++` TOML block carrying
#                   `created_at`) — the third publish axis, same staging and
#                   same one-projector publish as INGEST. Opt-in like APPS_DIST
#                   and for the same reason: a publish that invented an empty
#                   feed would claim every site publisher has one.
#                   Worked example: examples/entity-demo/feed/
#                   (make site FEED=examples/entity-demo/feed).
#   PREFIX=<path>   the per-peer HOSTING SCOPE: nest everything (.html, .bin,
#                   deployment-config origin) under {OUT}/{PREFIX}/… so a domain
#                   can host many isolated peers side by side. Empty (default) =
#                   the domain root, byte-identical to the un-prefixed layout.
#                   Validated (no leading/trailing /, no .., not sites/content).
#   LIVE=<origin>   add the "open in live entity browser" banner ([F2]).
#   HTML_ONLY=1     skip the .bin content data (dumb-CDN-only).
#   DEPLOY_CONFIG=1 also emit /entity-deployment.json (cut 2b) so a GENERIC SPA
#                   bundle served from this origin boots into the published home
#                   site — no per-domain WASM rebuild. SURFACE=<chrome|site|
#                   window> (default window), WINDOW_TYPE=<name> (default
#                   "Site Browser", used when SURFACE=window),
#                   WINDOW_TARGET=<entity+ref://…> (WHAT that window opens at —
#                   a window type says which viewer, this says what it is
#                   looking at; refused unless SURFACE=window, and refused when
#                   the address routes to a different viewer),
#                   LOCKED=1 (kiosk,
#                   SURFACE=site only), CONFIG_SITE=<id> (default demo),
#                   APP_THEME=<name> (the domain's default app theme, `app_theme`:
#                   a name from the Appearance theme list; a visitor's own choice
#                   wins; unset keeps the domain's; an unknown name fails the
#                   publish — meta -21-p, BR-21o-2). Origin =
#                   LIVE if set, else same-origin. chrome = the workspace;
#                   window = maximized window (default a Site Browser), escapable;
#                   site = full-viewport overlay (add LOCKED=1 for a kiosk).
#                   Details:
#                   docs/architecture/guides/GUIDE-DEPLOYMENT-AND-CONFIGURATION.md
#   REGISTRY_PIN=<PEER_ID[@ORIGIN]>  seed the §7.4 preloaded NAME REGISTRY into
#                   /entity-deployment.json (`name_registry_pin`), so a visitor
#                   resolves names through that registry before typing anything.
#                   Same PEER_ID@ORIGIN spelling as `registry --bind` — it is the
#                   same pair, and a second spelling is a second thing to get
#                   wrong. Bare peer-id = same origin. **Needs DEPLOY_CONFIG=1**:
#                   the pin rides in that file, and `publish` refuses the
#                   combination without it rather than emitting a pin nothing
#                   carries.
#                   Validated at the emitter (`parse_registry_pin`) — a
#                   non-canonical peer-id is refused HERE, where an operator can
#                   read the refusal, rather than dropped silently at a
#                   consumer's machine (audit F9's rule). That validation is the
#                   entire reason this flag exists as a passthrough: without it
#                   the only route was hand-editing the emitted JSON, which
#                   bypasses exactly the check the emitter is for. Honoured by
#                   `site`, `site-dist` (inherited), `site-serve` and
#                   `tauri-bundle`; NOT by `site-bare`, which emits no
#                   deployment config at all.
#   IDENTITY_SEED=<64-hex>  publish under a SPECIFIC system identity (any
#                   `entity_system_seed`-form hex seed) so each site/deployment
#                   gets its own stable peer-id. Bad seed fails the build.
#                   Default (empty) = the DURABLE publisher identity, load-or-
#                   generated once under PUBLISH_DATA_DIR (see below) and reused
#                   across runs — the peer-id is the site address, so it must not
#                   drift. DEMO_IDENTITY=1 uses the fixed demo seed (dev/testing).
#   PUBLISH_DATA_DIR=<dir>  where the durable publisher keypair lives
#                   (default .entity-publish/, gitignored). Both `site`
#                   (in-container, via the parent mount) and `site-serve`
#                   (host) point ENTITY_DATA_DIR here, so both publish under the
#                   SAME identity even though publish runs `podman run --rm`.
# === Apps — the second publish mode: point at a pre-built dist directory ===
# Apps are opaque, self-contained HTML iframe bundles + an `index.json` catalog
# (the entity-apps `dist/` shape). The tool knows nothing app-specific — it just
# ingests a directory via `--ingest-apps=<dir>`. BUILDING that dist is the app
# repo's own concern (exactly as rendering content is the author's), so the
# release pipeline only ever CONSUMES a finished directory — no build step here.
#   APPS_DIST=<dir>   a pre-built apps dist directory to ingest alongside content.
#                     Empty (default) = the bundled demo app seed baked into the
#                     publish binary. Like INGEST/OUT: for the containerized
#                     `site` target the dir must live UNDER the repo tree (only
#                     the meta dir is bind-mounted); `site-serve` runs host
#                     cargo and accepts any path. e.g.
#   make site-serve INGEST=examples/entity-demo APPS_DIST=~/path/to/entity-apps/dist
APPS_DIST ?=
# Deployment-config startup surface (used by publish / site-serve when
# DEPLOY_CONFIG is set): chrome | site | window (default window + a Site Browser
# window type). LOCKED=1 makes a SURFACE=site overlay a kiosk. Ignored without a
# config; the publish binary supplies the defaults when these are empty.
SURFACE ?=
APP_THEME ?=
WINDOW_TYPE ?=
LOCKED ?=
OUT ?= dist/static-demo
# PLAN=1 — resolve the sources and report what the publish WOULD add/keep/remove,
# writing nothing. A publish replaces the whole projection under its prefix, so a
# subset of the source set DELETES the rest; this is how you find that out first.
#   exit 0 = nothing removed · exit 2 = the plan REMOVES sites · exit 1 = error
# So `make site PLAN=1 … && make site …` is a gate that refuses to run a
# destructive publish, with no extra flags. Same knobs as a real publish — plan
# what you are about to run, not an approximation of it.
PLAN ?=
# The §7.4 preloaded registry pin (see the knob table above). Empty = no pin,
# which is the shipped default: a catch-all registry chosen for everybody is how
# two app tiers ship two, so a pin is always a per-deployment decision.
REGISTRY_PIN ?=
# REGISTER_ORIGINS=<PEER@ORIGIN> [<PEER@ORIGIN> …] — other publishers this
# deployment points at but does NOT host, one `--register-origin=` per entry
# (`publish.rs`'s `parse_registered_origins`, B-76). What makes a multi-publisher
# app estate expressible: one apex naming the editor peer, the weather peer and
# the art peer, none of which publish into this out-dir.
#
# ⚠ **Space-separated, so every entry needs its `@ORIGIN`** — the flag refuses a
# missing half at the emitter, which is where an operator can read the refusal.
# Needs DEPLOY_CONFIG=1 for the same reason REGISTRY_PIN does: the registration
# rides in /entity-deployment.json and a flag with no document to ride in does
# nothing, silently.
#
# **Honoured EVERYWHERE `--registry-pin` is** (AP44: if the rule needs the word
# "every", the structure enforces it) — `site`, `site-dist` (inherited),
# `site-serve`, `tauri-bundle`. NOT `site-bare`, which emits no deployment
# config at all.
REGISTER_ORIGINS ?=
REGISTER_ORIGIN_FLAGS = $(foreach o,$(REGISTER_ORIGINS),--register-origin=$(o))
# REGISTER_APPS_ORIGINS=<PEER@ORIGIN> [<PEER@ORIGIN> …] — the same registration,
# for a publisher this domain lists for its APPS only: on My apps, and its sites
# are not fetched at boot, so they do not fill this domain's Site Browser
# (`apps_only` in /entity-deployment.json, B-257 chunk 4). A peer may be in one
# of the two lists, not both. Needs DEPLOY_CONFIG=1, like REGISTER_ORIGINS.
REGISTER_APPS_ORIGINS ?=
REGISTER_APPS_ORIGIN_FLAGS = $(foreach o,$(REGISTER_APPS_ORIGINS),--register-apps-origin=$(o))
# An out-of-set `site:`/`entity://` link — one naming a target OUTSIDE this
# export set — is a publish FAILURE. Such a link is resolved against THIS peer
# and ships a 404 (measured on production; the projection href carries no host
# component, so a cross-DOMAIN target cannot be expressed at all today — author
# it as an absolute https:// URL).
#
# **This was a warning until 2026-08-23, and the flip was the concession's
# stated expiry, not a tightening.** It warned for one reason — refusing would
# have broken the per-domain builds shipping at that moment, over seven authored
# links in content this repo does not own. `entity-core-papers` swept them
# (`ef3f662`); verified here across all five domains of the corpus (0 remaining)
# and by publishing all four domains under the refusal (412 pages, 0 dangling).
#
# ALLOW_OUT_OF_SET_LINKS=1 downgrades it to a warning — for a deliberately
# partial set mid-migration. STRICT_LINKS=1 is still accepted and is now a no-op
# (it asked for the default), so an existing caller keeps working.
# Honoured by `site`, `site-dist` (inherited), `site-serve` and `tauri-bundle`;
# `site-bare` is a single site, so there is no set to be outside of.
# Background: docs/plans/DESIGN-CROSS-DOMAIN-SITE-LINKS.md
ALLOW_OUT_OF_SET_LINKS ?=
STRICT_LINKS ?=
# VERIFY=1 — walk an ALREADY-published OUT dir and prove the two-hop chain
# resolves: every .bin pointer cracks, names a blob that exists, and whose bytes
# hash to the address it claims. Runs the SAME check the browser runs per fetch,
# so a clean result means a visitor's client will not reject anything either.
# Needs no sources (it reads the output dir), so it works on a tree you kept.
#   exit 0 = clean · exit 2 = BROKEN pointers · exit 1 = error
# Orphan blobs are reported, not failed — nothing links to them, and a tree
# mid-cutover legitimately holds blobs its pointers have not adopted yet.
VERIFY ?=
# Persist the publisher identity across `--rm` runs: point ENTITY_DATA_DIR at the
# repo-local dir, which is visible in-container via the existing parent mount.
site: EXTRA_RUN_ENV := -e ENTITY_DATA_DIR=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/$(PUBLISH_DATA_DIR)
site: image
	$(check_build_pair)
	$(call CHECK_IN_TREE,site,$(OUT),OUT)
	@mkdir -p $(PUBLISH_DATA_DIR)
	$(stage_publish_sources)
	$(call RUN,cargo run --quiet --bin entity-browser -- publish $(OUT) $(PUBLISH_FLAGS))
	$(unstage_publish_sources)

# ============================================================================
# === site-dist — THE UPLOADABLE PRODUCTION WEB TREE =========================
# ============================================================================
# **This is the artifact a domain actually serves, and until now it had no
# name.** `make site` emits the CONTENT HALF ONLY: its root index.html is a
# redirect to /sites/ and there is no wasm. Uploading that to a bucket root
# REPLACES THE LIVE SPA WITH A REDIRECT PAGE and orphans every app bundle —
# `.bin` bundles under {peer}/apps/** reachable only through the SPA, which
# nothing in the static HTML projection links to. Production serves the SPA at
# the apex with content under /sites/ (verified: entitycoreprotocol.org returns
# <title>Entity Browser</title> and loads entity-browser-*_bg.wasm).
#
# The composition existed in two places and neither emitted an uploadable tree:
# `site-serve` builds it and SERVES it, `tauri-bundle` builds it and EMBEDS it
# in a desktop binary. So the only written record of the rule was a comment on
# a DESKTOP target, which is not where anyone doing a web release is reading.
#
# THE ORDERING IS LOAD-BEARING: wasm-release FIRST (trunk WIPES its dist dir),
# THEN publish INTO it (the publish cleans only its own roots — sites/, content/,
# {peer}/ — leaving the SPA). Reverse them and you ship a content-less shell.
#
# It is TWO SUB-MAKES rather than two prerequisites, deliberately: prerequisites
# are order-independent under `make -j`, and the one thing this target exists to
# guarantee is an order. A parallel build would race trunk's wipe against the
# publish and produce a tree that is wrong intermittently — the worst possible
# failure for a release artifact. Command-line knobs (INGEST, APPS_DIST,
# DEMO_IDENTITY, PREFIX, LIVE, CONFIG_SITE, …) propagate to sub-makes on their
# own; INGEST/APPS_DIST may point ANYWHERE (they are staged, see
# stage_publish_sources).
#
# DEPLOY_CONFIG defaults to 1 here for the same reason site-serve defaults it:
# without /entity-deployment.json the SPA boots to its own seed and every
# published site appears MISSING. A production upload needs it, and nothing
# else enforces that.
#
#   make site-dist INGEST=<papers/render/output> APPS_DIST=<entity-apps/dist>
#   make site-dist SITE_DIST_OUT=dist-ecp CONFIG_SITE=home LIVE=https://example.org
SITE_DIST_OUT ?= dist-site
SITE_DIST_TARGET ?= target-publish
SITE_DIST_DEPLOY_CONFIG ?= 1
# WHICH TWO COMMITS IS THIS BUILD MADE OF? Runs on the host (plain git, no
# image) — `make build-pair` to see it.
#
# **THE GUARD GOES ON EVERY TARGET THAT HANDS BYTES TO SOMEONE ELSE, and the
# reason is a hole meta-devops found in the first cut (2026-09-09).** That cut
# guarded `site-dist` only — the release target *we* run — while their
# production pipeline calls `make site`. So the commit message said "the site
# publish is built locally, where nothing pinned anything, which is the one path
# that reaches a deployer", and then guarded the path it could see. **Guarding
# the path you happen to run is the defect, not the fix** (AP44: if the rule
# needs the word "every", the structure has to enforce it).
#
# COVERED — every verb that emits something a third party could serve or install:
#   site · site-dist · site-bare · registry · dist · dist-web
# DELIBERATELY NOT COVERED, and stated so the next reader does not re-derive it:
#   federation      — a LOCAL multi-domain rig into dist-federation/, for testing
#                     the chain on this box. Nobody serves it.
#   builds-manifest — reads an ALREADY-BUILT shell whose pair is already stamped
#                     in it. Checking the working tree there answers a question
#                     about a build that has already happened, which is the wrong
#                     question, and would red on a tree edited since the build.
#
# `site-dist` calls `site` twice, so a release run prints the pair three times.
# That is a duplicated CALL SITE, not a duplicated rule — the extra check in
# `site-dist` is a fail-fast, so a bad pair costs a second instead of a ten-minute
# `wasm-release` first. Keep both.
define check_build_pair
	@./tools/build-pair.sh --check
endef

# TWO QUESTIONS, AND THE CAMPAIGN BRACKET NEEDS BOTH. `check_build_pair` reads
# the two CHECKOUTS; `dist-pair-check.sh` reads the ARTIFACT and compares them.
# The filed rule is "run `make build-pair` at the start and end of any
# measurement campaign" — which only works if this target reports the thing
# being measured, not just the trees.
#
# **THE ARTIFACT REPORT COMES FIRST, and the ordering is the whole point.** A
# make recipe stops at its first failing line, and `check_build_pair` refuses on
# a dirty tree — the NORMAL state mid-campaign, when you have uncommitted work
# and are measuring it. Putting the refusal first swallowed the artifact answer
# in exactly the case the rule was written for; measured on the first run of this
# target, against this session's own dirty tree. Report, then refuse.
#
# The rationale sits HERE rather than in the recipe because recipe `#` lines are
# echoed: fourteen lines of prose scrolled past before the answer on a target
# whose whole job is to be a quick read.
.PHONY: build-pair
build-pair:
	@./tools/dist-pair-check.sh $(DIST) || true
	@echo ""
	$(check_build_pair)

site-dist:
	@echo "==> the build PAIR — a release artifact is (our commit, entity-core-rust commit)"
	@echo "    We link the kernel by path dependency with no cross-repo lockfile, so a"
	@echo "    local build takes tools/core-rust.pin (or CORE_RUST_REF=<ref>) and BUILDS"
	@echo "    that commit — exported with git archive and mounted over the"
	@echo "    sibling path, so the checkout's state cannot reach the artifact at all."
	@echo "    ALLOW_DIRTY=1 waives a dirty tree of OURS; a pin needs no waiver."
	$(check_build_pair)
	$(MAKE) wasm-release DIST=$(SITE_DIST_OUT) TARGET_DIR=$(SITE_DIST_TARGET)
	$(MAKE) site OUT=$(SITE_DIST_OUT) DEPLOY_CONFIG=$(SITE_DIST_DEPLOY_CONFIG)
	@echo ""
	@echo "==> verifying the tree we are about to be able to upload"
	$(MAKE) site OUT=$(SITE_DIST_OUT) VERIFY=1
	@echo ""
	@echo "==> retaining this shell as a rollback target (C9)"
	$(MAKE) builds-manifest DIST=$(SITE_DIST_OUT)
	@echo ""
	@echo "=== uploadable web tree: $(SITE_DIST_OUT)/ ==="
	@echo "  pair:    $$(./tools/build-pair.sh)   ← quote BOTH to a deployer; the shell stamps them"
	@echo "  objects: $$(find $(SITE_DIST_OUT) -type f | wc -l)   size: $$(du -sh $(SITE_DIST_OUT) | cut -f1)"
	@echo "  apex:    SPA (index.html + wasm)   content: sites/ + content/"
	@echo "  apps:    $$(find $(SITE_DIST_OUT) -path '*/app/application/releases/*/*.bin' | wc -l) release(s), $$(find $(SITE_DIST_OUT) -path '*/app/application/catalog.bin' | wc -l) catalog(s)"
	@echo "  config:  $$(test -f $(SITE_DIST_OUT)/entity-deployment.json && echo entity-deployment.json || echo 'MISSING — the SPA will show no published sites')"
	@echo "  serve it locally:  make serve DIST=$(SITE_DIST_OUT)"

# Bare-root SSG: render ONE site at the domain root (no sites/{peer}/{site}/
# prefix, no entity branding) — the "just a site generator" output. Pick the
# site with `SITE=<id>`. Output dir = OUT (default `dist/static-bare`). Serve
# with `make serve`-style static server and open /.
#
# It takes the SAME site arm as `site` (`INGEST=` / `DEMO_SITES=1`), which it
# could not before — the arm brought staging with it, so `make site-bare
# INGEST=<any host dir> SITE=<id>` now works where the only route used to be the
# bundled demo set. `NO_SITES=1` is refused here by the binary, correctly: this
# mode renders a site.
OUT_BARE ?= dist/static-bare
site-bare: image
	$(check_build_pair)
	$(call CHECK_IN_TREE,site-bare,$(OUT_BARE),OUT_BARE)
	$(stage_publish_sources)
	$(call RUN,cargo run --quiet --bin entity-browser -- publish $(OUT_BARE) --bare-root $(SITE_ARM_FLAG) $(if $(SITE),--site=$(SITE),) $(if $(LIVE),--live=$(LIVE),))
	$(unstage_publish_sources)

# Publish a NAME REGISTRY — the second half of the naming chain, and until now
# the only publish verb with no make target (audit F3): the sole route was a bare
# `cargo run`, which a podman-only host does not have. `make site` publishes
# content; this publishes the names that point at it, under a DIFFERENT identity
# (a name-issuer that is also the thing it names is one key doing two jobs).
#
#   make registry BIND='--bind=foundation.example=2KGT…@https://foundation.example'
#   make registry REGISTRY_OUT=dist-reg TTL_DAYS=90 BIND='--bind=a=PID@ORIGIN --bind=b=PID2@ORIGIN2'
#
# Keep REGISTRY_OUT OUT of `dist/` — trunk wipes it (see the `federation` note).
#
# BIND is passed through verbatim, so every flag keeps its `=` (the CLI takes no
# space-separated values — see `registry_publish::run`). The @ORIGIN half is
# REQUIRED (arch D10). The identity is the durable registry keypair under
# $(PUBLISH_DATA_DIR) unless you pass --identity-seed= inside SEED.
# `make federation` is the batteries-included version of this for local testing.
REGISTRY_OUT ?= dist-registry
registry: EXTRA_RUN_ENV := -e ENTITY_DATA_DIR=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/$(PUBLISH_DATA_DIR)
registry: image
	@[ -n "$(BIND)" ] || { echo "make registry: BIND is required, e.g."; \
	  echo "  make registry BIND='--bind=NAME=PEER_ID@ORIGIN'"; \
	  echo "  (the @ORIGIN half is not optional — arch D10)"; exit 1; }
	$(check_build_pair)
	$(call CHECK_IN_TREE,registry,$(REGISTRY_OUT),REGISTRY_OUT)
	@mkdir -p $(PUBLISH_DATA_DIR)
	$(call RUN,cargo run --quiet --bin entity-browser -- registry $(REGISTRY_OUT) $(BIND) $(if $(TTL_DAYS),--ttl-days=$(TTL_DAYS),) $(SEED))
	@echo ""
	@echo "==> verifying the tree we just emitted (the chain hangs from this root)"
	$(call RUN,cargo run --quiet --bin entity-browser -- registry $(REGISTRY_OUT) $(SEED) --verify)

# === THE standard "build everything fresh, publish, and serve" command ===
# One command, ONE origin, to test the whole round-trip end-to-end. It ALWAYS
# rebuilds the SPA first (no stale-bundle guessing — the #1 cause of "the root
# doesn't work / do I have an old build?"), publishes ALL sites (full
# projection, NOT bare) in BOTH forms (legacy-web `.html` + entity-native
# `.bin`) INTO `dist/` itself with the live banner pointed at the SPA, then
# serves `dist/` on a SINGLE port:
#
#   ▶ live entity browser (the SPA)  → http://localhost:PORT/              (default 8480)
#   ▶ static published sites         → http://localhost:PORT/sites/        (same origin)
#
# Same origin: the SPA owns `/`, the static projection owns `/sites/…` (its
# root-absolute links resolve), the `.bin` content data owns `/content/` +
# `/<peer>/`. Browse `/sites/` (lists the sites) → a static page carries the
# "open in live" banner → clicking it lands in the SPA at `/?site=self/…` (the
# static→live round-trip, same origin). The SPA overlay's "Live link" + "Static
# link" share controls round-trip the other way. Publishing into `dist/` writes
# only `sites/`, `content/`, `<peer>/` — it never touches the SPA's index.html
# or bundles.
#   PORT=<n>   the one serve + banner port (default 8480)
#   LIVE=<origin>  ADVANCED. Default EMPTY = same-origin: the published config
#                  and the static→live banner are RELATIVE, so the SAME `dist/`
#                  works at localhost here AND dropped on any CDN/R2 ROOT with no
#                  rebuild (portability is the default — we do NOT bake a domain).
#                  Set LIVE=https://host ONLY to pin a deliberate cross-origin
#                  banner. NEVER set LIVE=http://localhost for a bundle you ship
#                  (it serves a content-less shell off your machine — guarded).
PORT ?= 8480
LIVE ?=
# The serving target (site-serve) publishes into an ISOLATED
# copy of the SPA bundle here — NOT the shared, git-ignored `dist/`. `make wasm`
# and `make e2e-worker` rebuild/republish `dist/` as a side effect, which would
# otherwise wipe a running deployment out from under you. SERVE_DIR lives under
# /tmp (fully outside the repo), so background work on `dist/` can never touch
# what you're serving. Override SERVE_DIR=<path under /tmp> to relocate.
SERVE_DIR ?= /tmp/entity-serve
# Snapshot the freshly-built `dist/` (the SPA bundle: index.html + wasm + js)
# into SERVE_DIR. SAFETY: the rm is constrained to a path UNDER /tmp via a
# shell case-guard — it can never touch the repo, '/', '$$HOME', or an empty
# value (only a path under /tmp is ever auto-cleaned).
define snapshot_serve_dir
	@dir='$(SERVE_DIR)'; case "$$dir" in \
	  /tmp/?*) ;; \
	  *) echo "refusing SERVE_DIR='$$dir' (only /tmp/* is auto-cleaned; set SERVE_DIR to a path under /tmp)"; exit 1 ;; \
	esac
	@echo "==> snapshot fresh SPA ($(DIST)/) → isolated serve dir $(SERVE_DIR) (background builds can't clobber it)"
	@rm -rf "$(SERVE_DIR)"
	@mkdir -p "$(SERVE_DIR)"
	@cp -a $(DIST)/. "$(SERVE_DIR)/"
endef
# Output-isolated from the canonical dist/ + target/ so this can run
# CONCURRENTLY with `make tauri-run` (which keeps dist/ + target/). Override
# DIST=/TARGET_DIR= to relocate. See the DIST/TARGET_DIR header note.
site-serve: DIST       := dist-publish
site-serve: TARGET_DIR := target-publish
# Durable publisher identity, translated to its in-container path (SERVE_DIR is
# mounted below; PUBLISH_DATA_DIR rides the existing parent mount). Mirrors the
# `site` / `tauri-bundle` targets so all three publish under ONE identity.
site-serve: EXTRA_RUN_ENV := -e ENTITY_DATA_DIR=$(CONTAINER_SRC_ROOT)/$(notdir $(CURDIR))/$(PUBLISH_DATA_DIR)
# site-serve emits the deployment-config by DEFAULT, so the served SPA
# cold-boots into the published content (registers the publish peer's origin +
# lands on its home site) — otherwise the SPA shows only its own boot seed and
# your published sites appear missing. Turn it off with DEPLOY_CONFIG=0.
site-serve: DEPLOY_CONFIG := 1
site-serve: PUBLISH_LIVE_FLAG = --live=$(LIVE)
site-serve: wasm
	$(snapshot_serve_dir)
	@mkdir -p $(PUBLISH_DATA_DIR)
	$(stage_publish_sources)
	$(call RUN,cargo run --quiet --bin entity-browser -- publish $(SERVE_DIR) $(PUBLISH_FLAGS),-v $(SERVE_DIR):$(SERVE_DIR))
	$(unstage_publish_sources)
	@echo ""
	@echo "=== fresh build + published sites — serving on :$(PORT) (one origin, isolated $(SERVE_DIR)) ==="
	@echo "  ▶ live entity browser (SPA):  http://localhost:$(PORT)/"
	@echo "  ▶ static published sites:     http://localhost:$(PORT)/sites/   (banner → live)"
	@echo "  (hard-refresh once if an older build is cached)"
	@echo ""
	$(call RUN_SERVE,$(SERVE_DIR),-v $(SERVE_DIR):$(SERVE_DIR))

# ============================================================================
# === dist — ADR-0023 Mode 1: the shippable artifact for THIS host ===========
# ============================================================================
# `make dist` produces the end-user installers for the host you are standing
# on. `make dist-web` produces the browser SPA tarball (host-independent).
# Both land in $(ARTIFACTS)/ under the fleet-wide filename scheme
# `{name}_{version}_{os}_{arch}.{ext}` (ADR-0023).
#
# WHERE THE PLATFORM MATRIX LIVES — read this before adding a target here.
# It is NOT in this file. ADR-0023 gives the matrix exactly ONE home so it
# cannot drift, and for this repo that home is the tag-triggered workflow's
# `strategy.matrix` (.github/workflows/release.yml). There is deliberately no
# `dist-linux` / `dist-windows` / `dist-macos` family (ADR-0023 rejects it as
# the industry least-favored, drift-prone shape) and no `make release`
# (a release is an ACT — `git tag vN` on green master, ADR-0015). Adding a
# platform is a one-line add to that matrix. `make` only ever knows the host.
#
# There is also no `dist-all`: ADR-0023 permits one as a local dry-run escape
# hatch, but it assumes GoReleaser's cross-compiler. We bundle with Tauri
# (docs/adr/0002 — a .dmg needs macOS, a .msi needs Windows), so a `dist-all`
# on a Linux box could only ever produce the Linux third of a release while
# its name promised the whole thing. A verb that lies is worse than no verb.
DIST_NAME    ?= entity-browser
# Single source of truth for the version: the crate. src-tauri/Cargo.toml and
# tauri.conf.json carry the same string — `make dist` FAILS if they disagree
# (see the version-coherence guard below), so a release can't ship a binary
# whose installer metadata claims a different version.
DIST_VERSION ?= $(shell sed -n 's/^version *= *"\([^"]*\)".*/\1/p' Cargo.toml | head -1)
ARTIFACTS    ?= artifacts

# Host detection. `_host_*` is what this machine IS and is never overridden;
# `DIST_*` is what you are asking for and defaults to the host. Overriding
# DIST_OS is how you cross-build: `make dist DIST_OS=windows`.
_uname_s := $(shell uname -s)
_uname_m := $(shell uname -m)
ifeq ($(_uname_s),Linux)
  _host_os := linux
endif
ifeq ($(_uname_s),Darwin)
  _host_os := macos
endif
ifneq (,$(findstring MINGW,$(_uname_s))$(findstring MSYS,$(_uname_s))$(findstring CYGWIN,$(_uname_s)))
  _host_os := windows
endif
_host_os ?= unknown
ifneq (,$(filter x86_64 amd64,$(_uname_m)))
  _host_arch := x64
endif
ifneq (,$(filter aarch64 arm64,$(_uname_m)))
  _host_arch := arm64
endif
_host_arch ?= $(_uname_m)

DIST_OS   ?= $(_host_os)
DIST_ARCH ?= $(_host_arch)

# Which bundle formats, keyed on the REQUESTED os — not the host, or asking for
# windows on Linux would try to build .deb.
ifeq ($(DIST_OS),linux)
  # Tauri bundles all three natively on Linux — no host dpkg/rpmbuild needed.
  DIST_BUNDLES ?= deb,rpm,appimage
endif
ifeq ($(DIST_OS),macos)
  DIST_BUNDLES ?= dmg,app
endif
ifeq ($(DIST_OS),windows)
  ifeq ($(_host_os),windows)
    DIST_BUNDLES ?= msi,nsis
  else
    # Cross-building: NSIS only. `.msi` is WiX, and tauri-bundler gates
    # `PackageType::WindowsMsi` behind `#[cfg(target_os = "windows")]` — off a
    # Windows host that arm does not exist and the request is silently
    # *ignored* ("ignoring msi"), so asking for it would hand you a release
    # that is quietly missing a file. NSIS is deliberately NOT gated; the
    # bundler's own comment says "don't restrict to windows as NSIS installers
    # can be built in linux+macOS using cargo-xwin".
    DIST_BUNDLES ?= nsis
  endif
endif
DIST_BUNDLES ?=
comma := ,

# --- Cross-building ---------------------------------------------------------
# Empty when building for the host, which is the normal case.
#
# Windows-from-Linux WORKS and is proven here: cargo-xwin supplies the MSVC
# CRT/SDK, clang+lld link the PE, and Tauri drives makensis. What you get is
# `_setup.exe`, not `.msi` (see above).
#
# macOS is NOT cross-buildable and this is not a licence quibble: in
# tauri-bundler `mod macos` is itself `#[cfg(target_os = "macos")]`, so the
# `.app`/`.dmg` bundlers are compiled OUT of the binary on any other host —
# there is no code to call. (Underneath that, linking Cocoa/WebKit needs
# Apple's SDK, whose licence restricts use to Apple hardware.) macOS artifacts
# come from a macOS runner; the release workflow uses GitHub's free ones.
DIST_TARGET :=
DIST_CROSS  :=
_cross_unsupported :=
ifneq ($(DIST_OS),$(_host_os))
  ifeq ($(DIST_OS),windows)
    ifeq ($(DIST_ARCH),arm64)
      DIST_TARGET := aarch64-pc-windows-msvc
    else
      DIST_TARGET := x86_64-pc-windows-msvc
    endif
    DIST_CROSS := --runner cargo-xwin --target $(DIST_TARGET)
  else
    _cross_unsupported := 1
  endif
endif

# Tauri's NSIS template (tauri-cli 2.12.6) includes `Win\RestartManager.nsh`, which NSIS added in 3.10,
# and the image's Debian bookworm `nsis` is 3.08: a cross-built installer stopped at makensis with
# *could not find "Win\RestartManager.nsh"* after the compile succeeded (12-22 (y); `B-451`). Tauri runs
# `makensis` from PATH and strips NSISDIR, so a cross build puts `tools/nsis/makensis` first on PATH: the image's
# makensis with NSIS 3.11's header as an include path. Only when cross-building, only while the image lacks it.
# `STATIC_VCRUNTIME=true` on the `cargo tauri build` below: `tauri-build`'s `msvc` arm links the C runtime
# statically only when it is set, and without it the `.exe` imports `VCRUNTIME140{,_1}.dll`, which a clean
# Windows 11 does not have — the installer installed and the app did not start (meta `-22-m`, measured on
# Windows 11 26H2; fixed and re-measured `-22-n`; `B-451`). Inert for the Linux targets (`gnu`).
DIST_NSIS_PREP := $(if $(DIST_CROSS),{ [ -e /usr/share/nsis/Include/Win/RestartManager.nsh ] || export PATH=$$PWD/../tools/nsis:$$PATH; } &&,)

# cargo puts a cross build under target/<triple>/, a host build directly under
# target/ — the staging step has to be told which.
DIST_BUNDLE_ROOT := src-tauri/$(CARGO_TARGET)$(if $(DIST_TARGET),/$(DIST_TARGET),)/release/bundle

# cargo-xwin downloads Microsoft's CRT and Windows SDK headers, which is a
# licence you accept, not one we can accept on your behalf in a committed file.
# One env var, once.
XWIN_ACCEPT_LICENSE ?=
define check_cross_supported
	@if [ -n "$(_cross_unsupported)" ]; then \
	  echo "make dist: cannot build $(DIST_OS) artifacts on a $(_host_os) host."; \
	  echo "  tauri-bundler compiles its macOS bundlers out entirely off a macOS host"; \
	  echo "  (\`mod macos\` is #[cfg(target_os = \"macos\")]) — there is nothing to call."; \
	  echo "  Use a macOS machine or the macos leg of .github/workflows/release.yml."; \
	  exit 1; \
	fi
	@if [ -n "$(DIST_CROSS)" ] && [ -z "$(XWIN_ACCEPT_LICENSE)" ]; then \
	  echo "Cross-building Windows needs Microsoft's CRT + Windows SDK headers,"; \
	  echo "which cargo-xwin downloads under Microsoft's licence. Accept it explicitly:"; \
	  echo ""; \
	  echo "    make dist DIST_OS=windows XWIN_ACCEPT_LICENSE=1"; \
	  echo ""; \
	  exit 1; \
	fi
endef

# Guard: the version string lives in FIVE files plus every workspace member, and a release must agree on all.
# Cheap to check, and the failure it prevents (an installer that advertises
# 0.8.0 while the binary is 0.9.0) is invisible until a user reports it.
#
# It said "three" until 2026-09-20 and checked three. The two lockfiles are the
# ones a bump forgets, and they fail differently: cargo silently REWRITES a stale
# entry on the next build, which dirties the tree — and a dirty tree is what
# `build-pair --check` refuses, so the symptom arrives as "this release is not
# reproducible" rather than as "you missed a version".
#
# ⚠ Each lockfile carries ~40 OTHER crates at our old version — they are
# entity-core-rust's, which versions on its own line. Match on the `name =` line
# above, never on the version alone; a blind bump relabels the whole kernel.
define check_dist_version
	@v='$(DIST_VERSION)'; [ -n "$$v" ] || { echo "dist: could not read version from Cargo.toml"; exit 1; }; \
	t=$$(sed -n 's/^version *= *"\([^"]*\)".*/\1/p' src-tauri/Cargo.toml | head -1); \
	j=$$(sed -n 's/.*"version" *: *"\([^"]*\)".*/\1/p' src-tauri/tauri.conf.json | head -1); \
	lr=$$(awk '/^name = "entity-browser-rust"$$/{getline; sub(/^version = "/,""); sub(/"$$/,""); print; exit}' Cargo.lock); \
	lt=$$(awk '/^name = "entity-browser-tauri"$$/{getline; sub(/^version = "/,""); sub(/"$$/,""); print; exit}' src-tauri/Cargo.lock); \
	[ -n "$$lr" ] && [ -n "$$lt" ] || { \
	  echo "dist: could not find our own package in a lockfile (Cargo.lock='$$lr' src-tauri/Cargo.lock='$$lt')"; \
	  echo "      that is a broken check, not a passing one — fix it before releasing."; exit 1; }; \
	[ "$$v" = "$$t" ] && [ "$$v" = "$$j" ] && [ "$$v" = "$$lr" ] && [ "$$v" = "$$lt" ] || { \
	  echo "dist: version mismatch — Cargo.toml=$$v src-tauri/Cargo.toml=$$t tauri.conf.json=$$j"; \
	  echo "                         Cargo.lock=$$lr src-tauri/Cargo.lock=$$lt"; \
	  echo "      all five must match before a release can be built."; exit 1; }; \
	ms=$$(sed -n '/^members *=/{s/.*\[//; s/\].*//; s/[",]/ /g; p;}' Cargo.toml); \
	[ -n "$$ms" ] || { echo "dist: could not read the workspace members from Cargo.toml — a broken check, not a passing one."; exit 1; }; \
	bad=''; for m in $$ms; do \
	  mv=$$(sed -n 's/^version *= *"\([^"]*\)".*/\1/p' $$m/Cargo.toml | head -1); \
	  mn=$$(sed -n 's/^name *= *"\([^"]*\)".*/\1/p' $$m/Cargo.toml | head -1); \
	  [ -n "$$mn" ] && [ "$$mv" = "$$v" ] || bad="$$bad $$m/Cargo.toml=$$mv"; \
	  for lf in Cargo.lock src-tauri/Cargo.lock; do \
	    lv=$$(awk -v n="name = \"$$mn\"" '$$0==n{getline; sub(/^version = "/,""); sub(/"$$/,""); print; exit}' $$lf); \
	    [ -z "$$lv" ] || [ "$$lv" = "$$v" ] || bad="$$bad $$lf:$$mn=$$lv"; \
	  done; \
	done; \
	[ -z "$$bad" ] || { echo "dist: workspace member version mismatch (want $$v):$$bad"; exit 1; }; \
	echo "dist: version $$v agrees across the five files and $$(echo $$ms | wc -w) workspace members"
endef

# The guard on its own — the members came in after it was written (`worker/`, `files-handler/`
# sat at 0.10.0 in a 0.11.0 tree on 12-04), so the population is DERIVED from `members`, never listed.
.PHONY: dist-version-check
dist-version-check:
	$(check_dist_version)

# Preflight for the native runner: in the container these are guaranteed by
# the image, on a host they are the contributor's to install, and the error
# cargo gives ("no such subcommand: tauri") does not say how to fix it.
define check_native_toolchain
	@if [ "$(NATIVE)" = "1" ]; then \
	  command -v cargo >/dev/null 2>&1 || { echo "dist-native needs a host Rust toolchain (rustup.rs); or drop NATIVE=1 to build in the container."; exit 1; }; \
	  cargo tauri --version >/dev/null 2>&1 || { echo "dist-native needs the Tauri CLI:  cargo install --locked tauri-cli --version 2.12.6  (the image's; older bundlers over-bundle libwayland, B-398)"; exit 1; }; \
	  command -v trunk >/dev/null 2>&1 || { echo "dist-native needs Trunk:  cargo install --locked trunk@0.21.14  (+ rustup target add wasm32-unknown-unknown)"; exit 1; }; \
	fi
endef

# The desktop installers for this host. Ships the GENERIC app (no baked site
# content) — that is the thing an end user installs. A content-baked
# distributable is a different product: publish into dist/ first, exactly as
# `tauri-bundle` does, then bundle.
#
# NO_STRIP=1 + APPIMAGE_EXTRACT_AND_RUN=1 are inherited from the proven
# `appimage` target: the container has no FUSE, so linuxdeploy/appimagetool
# must self-extract, and its strip pass is unreliable there.
# Preflight is its OWN prerequisite, ahead of `image`, so an impossible request
# (macOS from Linux) is refused in a second instead of after a container build.
dist-preflight:
	@[ -n "$(DIST_BUNDLES)" ] || { echo "make dist: unrecognized target '$(DIST_OS)/$(DIST_ARCH)' (host $(_uname_s)/$(_uname_m))."; \
	  echo "  Set them explicitly:  make dist DIST_OS=linux DIST_ARCH=x64 DIST_BUNDLES=deb,rpm,appimage"; exit 1; }
	$(check_cross_supported)

dist: dist-preflight $(DIST_IMAGE_DEP)
	$(check_build_pair)
	$(check_dist_version)
	$(check_native_toolchain)
	@echo "==> dist $(DIST_NAME) $(DIST_VERSION) — $(DIST_OS)/$(DIST_ARCH) [$(DIST_BUNDLES)]$(if $(DIST_TARGET), cross → $(DIST_TARGET),)$(if $(NATIVE), (native runner),)"
	$(call DIST_RUN,$(WASM_RELEASE_CMD))
	$(call DIST_RUN,touch src-tauri/src/lib.rs && cd src-tauri && $(DIST_NSIS_PREP) APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=1 XWIN_ACCEPT_LICENSE=$(XWIN_ACCEPT_LICENSE) STATIC_VCRUNTIME=true cargo tauri build $(DIST_CROSS) --bundles $(DIST_BUNDLES))
	$(if $(filter appimage,$(subst $(comma), ,$(DIST_BUNDLES))),$(call DIST_RUN,./tools/appimage-repack.sh $(DIST_BUNDLE_ROOT) $(DIST_VERSION)))
	@./tools/dist-stage.sh "$(DIST_NAME)" "$(DIST_VERSION)" "$(DIST_OS)" "$(DIST_ARCH)" "$(DIST_BUNDLE_ROOT)" "$(ARTIFACTS)"

# The browser SPA as a release artifact — the static bundle you drop on a CDN
# or any static origin. Host-independent (it is wasm), so CI builds it ONCE
# rather than per matrix leg, and its filename carries no os/arch.
dist-web: $(DIST_IMAGE_DEP)
	$(check_build_pair)
	$(check_dist_version)
	$(check_native_toolchain)
	@mkdir -p $(ARTIFACTS)
	$(call DIST_RUN,$(WASM_RELEASE_CMD))
	$(call DIST_RUN,tar -czf $(ARTIFACTS)/$(DIST_NAME)_$(DIST_VERSION)_web.tar.gz -C $(DIST) .)
	@echo ""
	@echo "=== web SPA artifact ==="
	@ls -lh $(ARTIFACTS)/$(DIST_NAME)_$(DIST_VERSION)_web.tar.gz | awk '{print "  " $$9 "  (" $$5 ")"}'

# ADR-0019's `-native` opt-in spelled as a verb. Same recipes, host toolchain.
dist-native:
	@$(MAKE) dist NATIVE=1
dist-web-native:
	@$(MAKE) dist-web NATIVE=1

# --- ADR-0023 Amendment 1: `publish` is a RESERVED verb ---------------------
# It means ONE thing fleet-wide — push a built package to its language's
# native registry (crates.io/npm/…). This repo has no such package, so it does
# not define the verb; what used to live here (emit a content site to a
# directory) is now `site` / `site-bare` / `site-serve`.
#
# These stubs exist ONLY to convert stale muscle memory and stale scripts into
# a readable message instead of "No rule to make target". Delete them after
# one release. NOTE the app's own CLI is a separate namespace and is
# UNCHANGED: `entity-browser publish <dir>` is still the command, and
# PUBLISH_DATA_DIR/PUBLISH-INGEST-FORMAT still name it — the reservation
# governs `make` verbs only.
publish publish-bare publish-serve:
	@echo 'make $@ was renamed — "publish" is a reserved verb (ADR-0023 Amendment 1).'
	@echo ''
	@echo '    make $(patsubst publish%,site%,$@)'
	@echo ''
	@echo '  Same recipe, same knobs, new name. The app CLI is a different'
	@echo '  namespace and did NOT change: entity-browser publish <dir>'
	@exit 1

.PHONY: e2e-webrtc-vanish
.PHONY: e2e-webrtc-file program-fixtures native test lint wasm wasm-release wasm-test-protocol wasm-measurement e2e-worker e2e-phases e2e-webrtc e2e-webrtc-chat e2e-webrtc-meet e2e-webrtc-nat tauri tauri-run host-run node appimage tauri-bundle tauri-bundle-run serve build-serve check-dist site site-dist site-bare site-serve dist dist-preflight dist-web dist-native dist-web-native publish publish-bare publish-serve e2e-webrtc-advertised e2e-webrtc-traverse e2e-webrtc-idle e2e-webrtc-lan fleet-probe builds-manifest

