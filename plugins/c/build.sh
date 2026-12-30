#!/bin/bash
# The plugin "C and C++" as one file, from a finished image of build-c-image.sh (formats/plugin/tools/build.sh):
#   build.sh --image FILE --sha256 HEX --publisher publisher.json --koval PATH --output DIR
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
exec "$HERE/../../formats/plugin/tools/build.sh" "$HERE" "$@"
