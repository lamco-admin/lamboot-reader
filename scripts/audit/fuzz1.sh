#!/bin/bash
# fuzz1.sh TARGET [SECONDS]: runs one fuzz target (default 300 s) with corpus and artifacts under
# $AUDIT_DIR/fuzz. Needs a nightly toolchain and cargo-fuzz. Prefix it with a memory cap if the host needs one.
set -eu
: "${AUDIT_DIR:?set AUDIT_DIR to a scratch folder}"
t=$1; secs=${2:-300}
export CARGO_TARGET_DIR=$AUDIT_DIR/target-fuzz TMPDIR=$AUDIT_DIR/fuzz/tmp
mkdir -p "$TMPDIR" "$AUDIT_DIR/fuzz/artifacts/$t" "$AUDIT_DIR/fuzz/corpus/$t"
cd "$(dirname "$0")/../.."
cargo +nightly fuzz run "$t" --target x86_64-unknown-linux-gnu -- "$AUDIT_DIR/fuzz/corpus/$t" -artifact_prefix="$AUDIT_DIR/fuzz/artifacts/$t/" -max_total_time="$secs" -rss_limit_mb=2048 -timeout=10 -use_value_profile=1 2>&1 | tail -6
ls "$AUDIT_DIR/fuzz/artifacts/$t" | head
