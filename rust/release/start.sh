#!/bin/sh
set -eu
umask 077
here=$(CDPATH='' cd -P "$(dirname "$0")" && pwd)
state=${REFACTORED_STATE:-"$HOME/.factorio-server-refactored"}
port=${REFACTORED_PORT:-8707}
set -- "$here/refactored" dashboard serve "$state" "$port" "$@"
if [ -n "${REFACTORED_LOADER:-}" ]; then
    : "${REFACTORED_LIBRARY_PATH:?Set the matching glibc library directory}"
    exec "$REFACTORED_LOADER" --library-path "$REFACTORED_LIBRARY_PATH" "$@"
fi
exec "$@"
