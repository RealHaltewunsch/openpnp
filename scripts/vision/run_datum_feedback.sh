#!/usr/bin/env bash
# Run offline review, training and replay. Optional argument: independent test manifest.
set -euo pipefail

scripts_dir=$(cd "$(dirname "$0")" && pwd)
datum_project=${DATUM_PROJECT:-"$HOME/Documents/PNPMachine/lumen-vision"}
datum_python="$datum_project/.venv/bin/python"
datum_data="$datum_project/data/datum-rgb"
datum_base=${DATUM_BASE_RUN:-"$datum_data/runs/datum-fid1-hard-peaks-20261204-142638"}
datum_labels="$datum_data/prepared/labels-training-inkling.jsonl"
datum_feedback="$datum_data/prepared/labels-training-feedback.jsonl"
datum_run="$datum_data/runs/datum-feedback-$(date +%Y%m%d-%H%M%S)"
datum_epochs=${DATUM_EPOCHS:-12}
export PYTHONDONTWRITEBYTECODE=1

if (( $# > 1 )); then
    echo "Usage: $0 [independent-test-labels.jsonl]" >&2
    exit 2
fi

if (( $# == 1 )); then
    "$datum_python" - "$datum_labels" "$1" <<'PY'
import json
from pathlib import Path
import sys

def manifest(path):
    return [json.loads(line) for line in Path(path).read_text().splitlines() if line.strip()]

known, test = map(manifest, sys.argv[1:])
known_sessions = {row["session"] for row in known}
known_sources = {Path(row["source"]).resolve() for row in known}
if not test or any(row["session"] in known_sessions or
                   Path(row["source"]).resolve() in known_sources for row in test):
    raise SystemExit("The additional test must contain separately captured sessions.")
if not {0, 1} <= {row["landmarks"]["FID1"] for row in test}:
    raise SystemExit("The additional test needs visible and covered FID1 examples.")
PY
fi

"$datum_python" "$scripts_dir/mine_datum.py"     --model "$datum_base/landmarks.onnx" --labels "$datum_labels"
"$datum_python" "$scripts_dir/train_datum.py"     --labels "$datum_feedback" --resume-weights "$datum_base/landmarks.pt"     --epochs "$datum_epochs" --learning-rate .00015 --homing-peak-weight .045     --all-training-images --output "$datum_run"

for datum_variant in baseline candidate; do
    if [[ "$datum_variant" == baseline ]]; then
        datum_model="$datum_base/landmarks.onnx"
    else
        datum_model="$datum_run/landmarks.onnx"
    fi
    "$datum_python" "$scripts_dir/evaluate_datum.py" --model "$datum_model"         --labels "$datum_labels" --archive-project "$datum_project"         | tee "$datum_run/$datum_variant-replay.jsonl"
    if (( $# == 1 )); then
        "$datum_python" "$scripts_dir/evaluate_datum.py" --model "$datum_model"             --labels "$1" --split all | tee "$datum_run/$datum_variant-independent.jsonl"
    fi
done
printf 'Results: %s\n' "$datum_run"
