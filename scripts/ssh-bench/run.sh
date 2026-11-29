#!/bin/sh
# Runs the cm-ssh benchmark against a throwaway local sshd and writes the results table.
#
#   scripts/ssh-bench/run.sh [--rtt 0,20,80] [--runs 2] [--only commands,file,tree,resync]
#
# Data (1 GiB file, 5,000-file folder) and the sshd live under /private/tmp/cm-ssh-bench.
# Results go to scripts/ssh-bench/results-<date>.md unless --out is given.
set -eu
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target/ssh-bench}"
scripts/ssh-bench/sshd.sh start
trap 'scripts/ssh-bench/sshd.sh stop' EXIT INT TERM
cargo build --release -p cm-ssh --example ssh_bench
OUT="scripts/ssh-bench/results-$(date +%Y-%m-%d).md"
"$CARGO_TARGET_DIR/release/examples/ssh_bench" --out "$OUT" "$@"
echo "wrote $OUT"
