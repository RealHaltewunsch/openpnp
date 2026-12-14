#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
vision="${LUMEN_VISION_DIR:-$HOME/Documents/PNPMachine/lumen-vision}"
python="$vision/.venv/bin/python"
pilot="$vision/data/bottom-soic8-pilot"
prepared="$pilot/prepared"
run="$pilot/runs/presence-$(date +%Y%m%d-%H%M%S)"

if [[ ! -s "$prepared/preparation.json" ]]; then
    "$python" "$repo/scripts/vision/prepare_soic8_training.py" --pilot "$pilot"
fi

mkdir -p "$pilot/runs"
mkdir "$run"
printf 'Run directory: %s\n' "$run"
cd "$repo/vision-service"
"$python" -B -m vision_data train --root "$prepared" \
    --labels "$prepared/labels.jsonl" --splits "$prepared/splits.json" \
    --encoder-manifest "$pilot/encoder/manifest.json" \
    --output "$run/presence.npz" --predictions "$run/predictions.jsonl" | tee "$run/training.log"
"$python" "$repo/scripts/vision/prepare_soic8_training.py" --pilot "$pilot" \
    --review-predictions "$run/predictions.jsonl" | tee "$run/feedback.log"
printf 'Results: %s\n' "$run"
