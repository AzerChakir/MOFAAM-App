#!/usr/bin/env bash
# Opens the MOFAAM app connected to the dev daemon (start scripts/dev-daemon.sh
# first). Pass --release to try the optimized build, as users get it.
# While it runs, press r in this terminal for hot reload, q to quit.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT/app"
export MOFAAM_SOCKET=/tmp/mofaam-dev/mofaam.sock
[[ -S "$MOFAAM_SOCKET" ]] || echo "Note: the dev daemon isn't running; the app will say the service isn't running. Start scripts/dev-daemon.sh." >&2
flutter pub get >/dev/null
exec flutter run -d linux "$@"
