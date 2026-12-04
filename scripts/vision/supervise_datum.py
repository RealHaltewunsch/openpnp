"""Review Datum PCB training labels with local Inkling before training."""

import argparse
import base64
from collections import Counter
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import time
from urllib.error import HTTPError, URLError
from urllib.request import ProxyHandler, Request, build_opener

from PIL import Image, ImageDraw

from datum_training import CROP_PX, INPUT_PX, MARKS, read_jsonl

ENDPOINT = "http://127.0.0.1:8000/v1/chat/completions"
MODEL = "Inkling-2-Mini-oQ4e-mtp"
TILE = 180
SOURCE_TILE = 144
VERDICTS = {"centered", "covered", "unclear"}
SAMPLING = {"temperature": 0, "max_tokens": 320, "reasoning_effort": "none", "thinking_budget": 64}
PROMPT = """Inspect the labeled close-up tiles from one real PCB image. Each cyan target is a candidate
for the center of the small circular copper fiducial. Four cyan ticks indicate its center without
covering it. Use only visible image evidence. A PCB grid intersection, printed white crosshair,
screw, large ring or glare alone does not count as a visible copper fiducial.
For each named tile choose exactly one:
centered: the actual small circular copper dot is visible and centered between the cyan ticks.
covered: a physical cover hides the copper dot at the target. For other cases use unclear.
unclear: absent, outside the image, uncertain, overexposed, or candidate is off the copper dot.
The FID1 target in the panel can be the expected position under a cover, so do not assume there
is a visible dot. Reflections through a cover do not make a covered dot visible.
The overview shows the board context near the home mark. Ignore blank tiles.
Answer with a JSON object mapping only the requested IDs to these values.
Do not add commentary or coordinates. Example shape: {"FID1":"centered","FID3":"unclear"}.
Requested IDs: """


def api_key():
    if key := os.environ.get("OMLX_API_KEY"):
        return key
    path = Path.home() / ".omlx" / "settings.json"
    try:
        key = json.loads(path.read_text()).get("auth", {}).get("api_key")
    except FileNotFoundError:
        key = None
    if not key:
        raise ValueError("oMLX API key missing. Set OMLX_API_KEY or configure it in local oMLX.")
    return key


def panel(row, marks):
    """Use original pixels and place the crosshair around the proposed coordinate."""
    with Image.open(row["source"]) as original:
        sheet = Image.new("RGB", (3 * TILE, 2 * TILE), "#1b1b1b")
        draw = ImageDraw.Draw(sheet)
        for i, mark in enumerate(marks):
            u, v = row["xy_input_px"][MARKS.index(mark)]
            ox, oy = row["crop_origin_px"]
            x, y = (round(o + (p + .5) * CROP_PX / INPUT_PX - .5)
                    for o, p in ((ox, u), (oy, v)))
            radius = SOURCE_TILE // 2
            tile = original.crop((x-radius, y-radius, x+radius, y+radius)).convert("RGB")
            tile = tile.resize((TILE-20, TILE-20), Image.Resampling.BICUBIC)
            col, top = i % 3 * TILE, i // 3 * TILE
            sheet.paste(tile, (col+10, top+20))
            draw.text((col+6, top+4), mark, fill="white")
            cx, cy = col+TILE//2, top+(TILE+20)//2
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                draw.line((cx+dx*24, cy+dy*24, cx+dx*34, cy+dy*34), fill="#27ffff", width=2)
        ox, oy = row["crop_origin_px"]
        context = original.crop((ox, oy, ox+CROP_PX, oy+CROP_PX)).convert("RGB")
        sheet.paste(context.resize((TILE-20, TILE-20), Image.Resampling.LANCZOS),
                    (2*TILE+10, TILE+20))
        draw.text((2*TILE+6, TILE+4), "PCB overview", fill="white")
    buffer = BytesIO()
    sheet.save(buffer, format="PNG")
    return buffer.getvalue()


def parse_verdicts(content, marks):
    content = content.strip()
    if content.startswith("```") and content.endswith("```"):
        content = content.split("\n", 1)[1][:-3].strip()
    result = json.loads(content)
    if (not isinstance(result, dict) or set(result) != set(marks)
            or any(not isinstance(value, str) or value not in VERDICTS for value in result.values())):
        raise ValueError("Inkling did not return one valid verdict per requested mark")
    return result


def ask(image, marks, model, key):
    prompt = PROMPT + ", ".join(marks)
    encoded = base64.b64encode(image).decode("ascii")
    payload = json.dumps({
        "model": model, **SAMPLING,
        "messages": [{"role": "user", "content": [
            {"type": "text", "text": prompt},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64," + encoded}},
        ]}],
    }).encode()
    request = Request(ENDPOINT, data=payload, headers={
        "Authorization": "Bearer " + key, "Content-Type": "application/json",
    })
    opener = build_opener(ProxyHandler({}))
    for attempt in range(3):
        try:
            with opener.open(request, timeout=120) as response:
                result = json.load(response)
            if result.get("model") != model:
                raise RuntimeError("oMLX returned a different model")
            choice = result["choices"][0]
            content = choice["message"].get("content")
            if choice.get("finish_reason") != "stop" or not isinstance(content, str):
                raise ValueError("Inkling response is incomplete")
            return parse_verdicts(content, marks), "reviewed"
        except HTTPError as error:
            if error.code not in {429, 500, 502, 503, 504} or attempt == 2:
                raise RuntimeError(f"Local oMLX returned HTTP {error.code}") from error
        except (URLError, TimeoutError) as error:
            if attempt == 2:
                raise RuntimeError("The local oMLX request failed three times") from error
        except (ValueError, KeyError, IndexError):
            if attempt == 2:
                # A nonconforming response supplies no usable label evidence.
                # It is kept in the report but never reused as a successful review.
                return dict.fromkeys(marks, "unclear"), "invalid_response"
        time.sleep(2**attempt)


def reviewed_row(row, verdicts):
    labels = row["landmarks"].copy()
    for mark, state in labels.items():
        expected = {0: "covered", 1: "centered"}.get(state)
        if expected is not None and verdicts.get(mark) != expected:
            labels[mark] = -1
    return {**row, "landmarks": labels, "inkling_original_landmarks": row["landmarks"],
            "inkling_verdicts": verdicts}


def pilot_rows(rows):
    picks = {}
    for row in rows:
        cohort = row.get("cohort", "rgb")
        key = (cohort, row["light"], row["landmarks"]["FID1"])
        if key not in picks and -1 not in row["landmarks"].values():
            picks[key] = row
    return list(picks.values())


def supervise(labels, model, pilot):
    labels = labels.resolve()
    rows = read_jsonl(labels)
    if not rows or any("inkling_verdicts" in row for row in rows):
        raise ValueError("Provide the original, nonempty label manifest")
    if pilot:
        rows = pilot_rows(rows)
    key = api_key()
    prefix = labels.stem + ("-inkling-pilot" if pilot else "-inkling")
    report = labels.with_name(prefix + "-review.jsonl")
    output = labels.with_name(prefix + ".jsonl")
    cache = {entry["cache_key"]: entry for entry in read_jsonl(report)
             if entry["status"] == "reviewed"} if report.exists() else {}
    counts = Counter()
    updated = []
    with report.open("a", encoding="utf-8", buffering=1) as journal:
        for index, row in enumerate(rows, start=1):
            marks = [mark for mark in MARKS if row["landmarks"][mark] >= 0]
            if marks:
                view = panel(row, marks)
                fingerprint = hashlib.sha256(
                    json.dumps([model, SAMPLING, PROMPT, row["source"], marks]).encode() + view
                ).hexdigest()
                entry = cache.get(fingerprint)
                if entry is None:
                    verdicts, status = ask(view, marks, model, key)
                    entry = {"cache_key": fingerprint, "source": row["source"],
                             "cohort": row.get("cohort", "rgb"), "split": row["split"],
                             "model": model, "status": status, "verdicts": verdicts}
                    journal.write(json.dumps(entry) + "\n")
                verdicts = entry["verdicts"]
                counts[entry["status"]] += 1
            else:
                verdicts = {}
                counts["no_label_candidates"] += 1
            checked = reviewed_row(row, verdicts)
            counts["masked_points"] += sum(
                old >= 0 and checked["landmarks"][mark] == -1
                for mark, old in row["landmarks"].items()
            )
            updated.append(checked)
            if pilot or index == 1 or index % 25 == 0 or index == len(rows):
                print(f"{index}/{len(rows)} | {dict(counts)}", flush=True)
    if not pilot:
        # Keep the old manifest and report intact if the review cannot support training.
        for split in ("train", "validation"):
            split_labels = [row["landmarks"] for row in updated if row["split"] == split]
            if not {0, 1} <= {item["FID1"] for item in split_labels} or not any(
                all(item[mark] == 1 for mark in MARKS[1:]) for item in split_labels
            ):
                raise ValueError(f"{split} lacks reviewed visible/covered FID1 or a full set of corners")
    temporary = output.with_name(output.name + ".tmp")
    with temporary.open("w", encoding="utf-8") as file:
        for row in updated:
            file.write(json.dumps(row) + "\n")
    temporary.replace(output)
    print(f"Review: {report}\nLabels: {output}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--labels", type=Path, required=True)
    parser.add_argument("--model", default=MODEL)
    parser.add_argument("--pilot", action="store_true", help="Review only a mixed sample; write separate files")
    args = parser.parse_args()
    supervise(args.labels, args.model, args.pilot)


if __name__ == "__main__":
    main()
