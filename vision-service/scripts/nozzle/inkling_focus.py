"""Blind visual comparison of focus planes in an OpenPnP focus series, using local oMLX."""

import argparse
import base64
import io
import json
from pathlib import Path
import random
from urllib import request

from PIL import Image, ImageDraw


def compare(folder, rows, model, port, seed):
    if not 2 <= len(rows) <= 16:
        raise ValueError("Compare between 2 and 16 sampled heights per nozzle")
    rows = sorted(rows, key=lambda row: row["requested_z_mm"])
    random.Random(seed).shuffle(rows)
    letters = "ABCDEFGHIJKLMNOP"
    tile, columns = 240, 4
    sheet = Image.new("RGB", (columns * tile, ((len(rows) + columns - 1) // columns) * tile), "#303030")
    draw = ImageDraw.Draw(sheet)
    for index, row in enumerate(rows):
        path = (folder / row["image"]).resolve()
        if path.parent != folder:
            raise ValueError("Frame path is outside the capture directory")
        with Image.open(path) as image:
            w, h = image.size
            center = w // 2, h // 2
            half = min(64, w // 2, h // 2)
            crop = image.crop((center[0] - half, center[1] - half, center[0] + half, center[1] + half))
            x, y = index % columns * tile, index // columns * tile
            sheet.paste(crop.resize((224, 208), Image.Resampling.NEAREST), (x + 8, y + 24))
            draw.text((x + 12, y + 3), letters[index], fill="white")
    buffer = io.BytesIO()
    sheet.save(buffer, "PNG")
    encoded = base64.b64encode(buffer.getvalue()).decode("ascii")
    prompt = (
        "Compare these magnified microscope crops of the SAME empty nozzle at different unknown Z levels. "
        "Each tile has a letter. Rank up to three tiles by the sharpness of the dark central suction bore's rim. "
        "Prefer the narrowest clean dark-to-light transition around the bore. Ignore overall brightness, outer rings, "
        "glare, apparent bore size and tile order. Return JSON only: "
        '{"ranking":["A","B","C"],"uncertain":false}. If you cannot rank reliably, use uncertain=true.'
    )
    payload = {"model": model, "max_tokens": 320, "temperature": 0, "reasoning_effort": "none",
               "thinking_budget": 64, "messages": [{"role": "user", "content": [
                   {"type": "text", "text": prompt},
                   {"type": "image_url", "image_url": {"url": "data:image/png;base64," + encoded}}]}]}
    call = request.Request(f"http://127.0.0.1:{port}/v1/chat/completions",
                           data=json.dumps(payload).encode(), headers={"Content-Type": "application/json"})
    with request.build_opener(request.ProxyHandler({})).open(call, timeout=120) as response:
        message = json.load(response)["choices"][0]["message"]["content"]
    mapping = dict(zip(letters, rows))
    try:
        cleaned = message.strip().removeprefix("```json").removeprefix("```").removesuffix("```").strip()
        choice = json.loads(cleaned)
        ranking = choice["ranking"]
        uncertain = choice["uncertain"]
        if (not isinstance(ranking, list) or not isinstance(uncertain, bool) or len(ranking) > 3
                or len(set(ranking)) != len(ranking) or any(label not in mapping for label in ranking)
                or (not uncertain and not ranking)):
            raise ValueError("Invalid ranking")
    except (AttributeError, KeyError, TypeError, ValueError):
        ranking, uncertain = [], True
    candidates = [{"tile": label, "z_mm": mapping[label]["requested_z_mm"],
                   "image": mapping[label]["image"]} for label in ranking]
    return {"candidates": candidates, "uncertain": uncertain, "raw_response": message,
            "tiles": {label: row["image"] for label, row in mapping.items()}}, buffer.getvalue()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--model", default="Inkling-2-Mini-oQ4e-mtp")
    parser.add_argument("--port", type=int, default=8394)
    parser.add_argument("--repeats", type=int, nargs="+", default=[1, 2])
    args = parser.parse_args()
    folder = args.folder.resolve()
    rows = [json.loads(line) for line in (folder / "frames.jsonl").read_text(encoding="utf-8").splitlines()]
    session = json.loads((folder / "session.json").read_text(encoding="utf-8"))
    if session["status"] != "completed" or session["script"] != "Collect_Focus_Series.js":
        parser.error("Use a completed Collect_Focus_Series recording")
    args.out.mkdir(parents=True, exist_ok=True)
    result = {"session": folder.name, "tip_label": session["tip_label"], "model": args.model,
              "source": "inkling_blind_proposal", "comparisons": []}
    for nozzle in session["nozzles"]:
        for repeat in args.repeats:
            frames = [row for row in rows if row["nozzle_name"] == nozzle and row["focus_repeat"] == repeat]
            if sorted(row["requested_z_mm"] for row in frames) != session["z_positions_mm"]:
                parser.error(f"Incomplete Z series for {nozzle}, repeat {repeat}")
            comparison, sheet = compare(folder, frames, args.model, args.port, 845 + repeat)
            (args.out / f"{nozzle}-{repeat}.png").write_bytes(sheet)
            comparison.update(nozzle=nozzle, repeat=repeat)
            result["comparisons"].append(comparison)
            (args.out / "inkling-focus.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
            print(nozzle, repeat, comparison["candidates"], "uncertain:", comparison["uncertain"], flush=True)


if __name__ == "__main__":
    main()
