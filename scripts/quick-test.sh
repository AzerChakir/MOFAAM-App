#!/usr/bin/env bash
# Quick local test before a release. Safe on your own machine: nothing here
# touches your firewall, DNS, systemd or browser settings.
#
#   scripts/quick-test.sh            Rust, end-to-end daemon test, Flutter (about 2-4 min)
#   scripts/quick-test.sh --package  also builds the .deb and tests it in a
#                                    throwaway Docker container (needs Docker)
#
# Same checks as CI, except the root firewall tests (integration.sh), which
# only run in CI or a disposable VM.
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
PACKAGE=0
[[ "${1:-}" == "--package" ]] && PACKAGE=1

GREEN=$'\e[32m'; RED=$'\e[31m'; YELLOW=$'\e[33m'; BOLD=$'\e[1m'; OFF=$'\e[0m'
[[ -t 1 ]] || { GREEN=""; RED=""; YELLOW=""; BOLD=""; OFF=""; }
RESULTS=()
FAILED=0

step() {
  local name="$1"; shift
  local start=$SECONDS log
  log="$(mktemp)"
  printf '%s▶ %s%s\n' "$BOLD" "$name" "$OFF"
  if "$@" >"$log" 2>&1; then
    RESULTS+=("${GREEN}✔${OFF} $name ($((SECONDS - start)) s)")
  else
    FAILED=1
    RESULTS+=("${RED}✘${OFF} $name ($((SECONDS - start)) s)")
    tail -n 40 "$log"
    printf '%s  ↑ last lines of the output. Run the step alone to see everything.%s\n' "$RED" "$OFF"
  fi
  rm -f "$log"
}
skip() { RESULTS+=("${YELLOW}–${OFF} $1 (skipped: $2)"); }

# Rust core, daemon and CLI
if command -v cargo >/dev/null; then
  step "Rust format" cargo fmt --all -- --check
  step "Rust lint (clippy)" cargo clippy --workspace --all-targets -- -D warnings
  step "Rust unit tests" cargo test --workspace
  if command -v dig >/dev/null; then
    step "Daemon end-to-end (dev-run.sh)" platforms/linux/tests/dev-run.sh
  else
    skip "Daemon end-to-end (dev-run.sh)" "install dnsutils for dig"
  fi
else
  skip "Rust checks" "cargo not found"
fi

# Flutter app
if command -v flutter >/dev/null; then
  step "Flutter packages" bash -c "cd app && flutter pub get"
  step "Flutter format" bash -c "cd app && dart format --output=none --set-exit-if-changed ."
  step "Flutter analyze" bash -c "cd app && flutter analyze"
  step "Flutter widget tests" bash -c "cd app && flutter test"
else
  skip "Flutter checks" "flutter not found"
fi

# Package (optional)
if [[ $PACKAGE == 1 ]]; then
  if [[ ! -x platforms/linux/build-deb.sh ]]; then
    skip "Package" "build-deb.sh isn't on this branch yet"
  elif ! docker info >/dev/null 2>&1; then
    skip "Package" "Docker isn't running"
  else
    step "Build .deb" platforms/linux/build-deb.sh
    step "Test .deb in a throwaway container" docker run --rm \
      -v "$ROOT/dist":/dist:ro -v "$ROOT/platforms/linux/tests":/t:ro \
      -e MOFAAM_ALLOW_DEB_TEST=1 ubuntu:24.04 bash -c '/t/deb-test.sh /dist/mofaam_*.deb'
  fi
fi

echo
printf '%sSummary%s\n' "$BOLD" "$OFF"
printf '  %s\n' "${RESULTS[@]}"
if [[ $FAILED == 0 ]]; then
  printf '%sAll checks passed.%s Next: try the app by hand (docs/LOCAL-TESTING.md).\n' "$GREEN" "$OFF"
else
  printf '%sSomething failed. Fix it before releasing.%s\n' "$RED" "$OFF"
fi
exit $FAILED
