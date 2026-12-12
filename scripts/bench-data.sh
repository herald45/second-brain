#!/usr/bin/env bash
# Download the public benchmarks used by sb-bench into bench/data/ (git-ignored).
#   LongMemEval (Wu et al., 2024), MIT: https://github.com/xiaowu0162/LongMemEval
#   LoCoMo (Maharana et al., 2024), CC BY-NC 4.0: https://github.com/snap-research/locomo
# Checksums in bench/SHA256SUMS pin the exact files the published results used.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p bench/data
fetch() {
  local url=$1 out=bench/data/$2
  if [ ! -s "$out" ]; then
    curl -fsSL --retry 3 -o "$out.part" "$url"
    mv "$out.part" "$out"
  fi
}
fetch https://huggingface.co/datasets/xiaowu0162/longmemeval-cleaned/resolve/main/longmemeval_s_cleaned.json longmemeval_s_cleaned.json
fetch https://huggingface.co/datasets/xiaowu0162/longmemeval-cleaned/resolve/main/longmemeval_oracle.json longmemeval_oracle.json
fetch https://raw.githubusercontent.com/snap-research/locomo/main/data/locomo10.json locomo10.json
if [ -f bench/SHA256SUMS ]; then
  (cd bench/data && sha256sum -c ../SHA256SUMS)
else
  (cd bench/data && sha256sum longmemeval_s_cleaned.json longmemeval_oracle.json locomo10.json) > bench/SHA256SUMS
  echo "wrote bench/SHA256SUMS"
fi
