#!/usr/bin/env bash
# Both entry points update the same workspace manifests and root lockfile.
set -euo pipefail
exec node "$(dirname "$0")/bump-version.mjs" "$@"
