#!/bin/bash
# Adds the program of this plugin to an image of build-rust-image.sh (formats/plugin/tools/add-program.sh). The image is
# changed: give a copy.
# Usage: add-program.sh IMAGE
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
exec "$HERE/../../formats/plugin/tools/add-program.sh" "$HERE" "$@"
