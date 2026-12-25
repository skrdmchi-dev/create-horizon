#!/bin/bash
# Compiles the mod's unit tests with the launcher's own compiler and libraries, and runs them.
# Build the mod once with the launcher first: that makes the libraries.
#
#   bash scripts/run_unit_tests.sh            # all tests
#   bash scripts/run_unit_tests.sh jei::      # only tests with this in their name
cd "$(dirname "$0")/.." || exit 1
L="$(cygpath -m "$APPDATA")/horizon-launcher"
P=$(ls -d "$L"/native/prebuilt/c666da0*-x86_64-pc-windows-gnu | head -1)
B=$(ls -dt "$L"/native/prebuilt-build/api-c666da0* | head -1)
T="$L/rust/1.99.1-x86_64-pc-windows-gnu/bin"
O=$(mktemp -d)
trap 'rm -rf "$O"' EXIT
"$T/rustc.exe" --edition 2024 -C prefer-dynamic --cap-lints allow --test --crate-name create \
    -L "dependency=$P/api/deps" -L "dependency=$P/api/host" -L "dependency=$P/runtime/deps" -L "dependency=$B" \
    --extern "mod_api=$P/runtime/deps/mod_api.dll" --extern "mod_vocab=$P/runtime/deps/mod_vocab.dll" \
    --out-dir "$(cygpath -m "$O")" src/lib.rs || exit 1
PATH="$(cygpath "$P/runtime/deps"):$(cygpath "$T"):$PATH" "$O/create.exe" "$@"
