#!/bin/sh
set -eu

model_id=Inkling-2-Mini-oQ4e-mtp
model_path="${1:-$HOME/Documents/LocalAI/$model_id}"
state="$HOME/Documents/LocalAI/openpnp-inkling"
if [ ! -f "$model_path/config.json" ] || [ ! -f "$model_path/mtp.safetensors" ]; then
    printf 'Inkling checkpoint missing at %s\n' "$model_path" >&2
    exit 1
fi
model_path=$(cd "$model_path" && pwd -P)
mkdir -p "$state/models"
ln -sfn "$model_path" "$state/models/$model_id"
if [ ! -f "$state/model_settings.json" ]; then
    printf '%s\n' '{"version":3,"models":{"Inkling-2-Mini-oQ4e-mtp":{"max_context_window":32768,"max_tokens":512}}}' \
        > "$state/model_settings.json"
fi

exec omlx serve --headless --base-path "$state" --model-dir "$state/models" \
    --no-hf-cache --host 127.0.0.1 --port 8394 --max-concurrent-requests 1 \
    --max-image-side-length 2048 --memory-guard aggressive --no-cache
