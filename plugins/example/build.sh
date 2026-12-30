#!/bin/bash
# The example plugin as one file. It needs a C compiler and Python, so an image of plugins/c/build-c-image.sh does:
#   build.sh --image FILE --sha256 HEX --publisher publisher.json --koval PATH --output DIR
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
exec "$HERE/../../formats/plugin/tools/build.sh" "$HERE" "$@"
