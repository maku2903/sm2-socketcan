#!/bin/bash
set -euo pipefail
cd -- "$(dirname -- "$0")"
if (( $# )); then echo "Usage: ./uninstall.sh" >&2; exit 1; fi
if (( EUID )); then exec sudo ./scripts/manage remove; fi
exec ./scripts/manage remove
