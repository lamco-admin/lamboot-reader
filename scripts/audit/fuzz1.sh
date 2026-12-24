#!/bin/bash
t=$1; secs=${2:-300}
export CARGO_TARGET_DIR=/var/tmp/reader-audit/target-fuzz TMPDIR=/var/tmp/reader-audit/fuzz/tmp PATH=$PATH:/usr/sbin
mkdir -p $TMPDIR /var/tmp/reader-audit/fuzz/artifacts/$t
cd ~/lamboot-reader-audit
~/.claude/scripts/memcap -m 8 -- nice -n 10 cargo +nightly fuzz run $t --target x86_64-unknown-linux-gnu -- /var/tmp/reader-audit/fuzz/corpus/$t -artifact_prefix=/var/tmp/reader-audit/fuzz/artifacts/$t/ -max_total_time=$secs -rss_limit_mb=2048 -timeout=10 -use_value_profile=1 2>&1 | tail -6
ls /var/tmp/reader-audit/fuzz/artifacts/$t | head
