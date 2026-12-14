"""Offline catalog, Inkling proposals and review for Bottom Vision images."""

import argparse
import base64
from collections import Counter, defaultdict
from contextlib import contextmanager
from datetime import datetime, timezone
from hashlib import sha256
from html import escape
from io import BytesIO
import json
import math
import os
from pathlib import Path
import tempfile
from time import perf_counter
from urllib import error, request

from PIL import Image, ImageDraw

IMAGE_TYPES = {"PNG": "image/png", "JPEG": "image/jpeg", "WEBP": "image/webp"}
PRESENCE = ("present", "absent", "unclear")
AMBIGUITY = ("none", "180", "mirror", "symmetric")
PROMPT_VERSION = "bottom-vision-v3"
REVIEWABLE_PROMPTS = ("bottom-vision-v1", "bottom-vision-v2", PROMPT_VERSION)
PROMPT = """Inspect this bottom-camera photo from a pick-and-place machine.
Is a separate electronic component visibly held by the suction tool?
A bare metal nozzle, mounted empty tip, circular suction hole, reflection,
and edges of the machine are not components. If no separate component is
visible and the tool is clear, return absent. If too blurred, cropped or
otherwise inconclusive, return unclear. Do not guess.
Return one JSON object with part_presence (present, absent, or unclear),
reason (one short sentence), and pose (null unless present and measurable).
For a measurable component use pose with center_px [x,y], size_px [width,height]
along its rotated axes, angle_deg clockwise from image +x in [-180,180],
ambiguity (none, 180, mirror, or symmetric). Top left is (0,0).
Do not report pose for a nozzle, empty tip or uncertain image.
The original raster is {width} by {height} pixels. Use original pixel units."""
PROBE = """
As a separate geometry check, if the central suction bore is visibly defined,
also include tool_center_px [x,y] in original pixels. Otherwise set it to null.
This is only the bore center and never part pose."""
REFERENCE_PROMPT = """Locate the electronic component in this reference bottom-camera image.
It may appear by itself. Ignore the backdrop, lighting and any suction tip. If no
distinct part can be identified, use unclear and null pose. Return one JSON object:
part_presence (present or unclear), reason (at most eight words), pose (null or
an object with center_px [x,y], size_px [width,height] along its rotated axes,
angle_deg clockwise from image +x in [-180,180], and ambiguity (none, 180, mirror,
or symmetric)). Image top left is (0,0). The original image is {width} x {height}
pixels. Use these pixel units. Enclose the component body, not the background."""



def jsonl(path):
    with path.open(encoding="utf-8-sig") as stream:
        return [json.loads(line) for line in stream if line.strip()]


def optional_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig")) if path.is_file() else {}


def write_jsonl(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", delete=False,
                                     dir=path.parent) as stream:
        tmp = Path(stream.name)
    try:
        with tmp.open("w", encoding="utf-8") as stream:
            for row in rows:
                print(json.dumps(row, ensure_ascii=False, allow_nan=False), file=stream)
        tmp.replace(path)
    finally:
        tmp.unlink(missing_ok=True)


@contextmanager
def output_lock(path):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.with_name(path.name + ".lock").open("a+b") as lock:
        try:
            if os.name == "nt":
                import msvcrt

                lock.seek(0)
                msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl

                fcntl.flock(lock.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as exc:
            raise ValueError(f"Output already in use: {path}") from exc
        yield


def indexed(rows, key="image"):
    items = {}
    for row in rows:
        identity = row[key]
        if identity in items:
            raise ValueError(f"Duplicate {key}: {identity}")
        items[identity] = row
    return items


def image_path(root, relative):
    path = (root / relative).resolve()
    if not path.is_relative_to(root.resolve()) or not path.is_file():
        raise ValueError(f"Invalid source image path: {relative}")
    return path


def read_image(root, row):
    data = image_path(root, row["image"]).read_bytes()
    if sha256(data).hexdigest() != row["sha256"]:
        raise ValueError(f"Source image changed: {row['image']}")
    return data


def catalog(root):
    if not root.is_dir():
        raise ValueError(f"Photo directory missing: {root}")
    root = root.resolve()
    sidecars = {}
    for path in sorted(root.rglob("*")):
        if path.suffix.lower() not in {".png", ".jpg", ".jpeg", ".webp"} or not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        path = image_path(root, relative)
        folder = path.parent
        if folder not in sidecars:
            session = optional_json(folder / "session.json")
            frames_path = folder / "frames.jsonl"
            frames = indexed(jsonl(frames_path)) if frames_path.exists() else {}
            sidecars[folder] = (session, frames)
        session, frames = sidecars[folder]
        frame = frames.get(path.name, {})
        data = path.read_bytes()
        with Image.open(BytesIO(data)) as photo:
            size, mime = list(photo.size), IMAGE_TYPES[photo.format]
            photo.verify()
        if frame.get("size_px", size) != size:
            raise ValueError(f"Image dimensions differ from frames.jsonl: {relative}")
        operator = None
        state = session.get("state")
        tip = session.get("tip_label")
        if (session.get("label_source") == "operator" and state in ("bare_nozzle", "empty_tip")
                and frame.get("state") == state and frame.get("part_present") is False
                and frame.get("tip_label") == tip
                and ((state == "empty_tip" and isinstance(tip, str) and tip.strip())
                     or (state == "bare_nozzle" and tip is None))):
            operator = {"part_presence": "absent", "source": "operator",
                        "state": state, "tip_label": tip}
        default_session = path.parent.relative_to(root).as_posix() if path.parent != root else root.name
        yield {
            "version": 1, "image": relative, "size_px": size, "mime": mime,
            "sha256": sha256(data).hexdigest(),
            "session_id": str(session.get("session_id") or default_session),
            "specimen_id": frame.get("specimen_id") or session.get("specimen_id"),
            "session_meta": session or None, "frame_meta": frame or None,
            "operator_label": operator,
        }


def sample(rows, count):
    if not count:
        return rows
    groups = defaultdict(list)
    for row in rows:
        groups[row["session_id"], (row["frame_meta"] or {}).get("nozzle_id")].append(row)
    result = []
    for group in groups.values():
        size = min(count, len(group))
        result.extend(group[(2 * index + 1) * len(group) // (2 * size)] for index in range(size))
    return result


def numeric(value):
    return type(value) in (float, int) and math.isfinite(value)


def pair(value, bounds, positive=False):
    return (isinstance(value, list) and len(value) == 2
            and all(numeric(v) and (0 < v <= limit if positive else 0 <= v < limit)
                    for v, limit in zip(value, bounds)))


def validate_label(label, size):
    if not isinstance(label, dict) or label.get("part_presence") not in PRESENCE:
        raise ValueError("Invalid part_presence")
    pose = label.get("pose")
    if pose is not None:
        if (label["part_presence"] != "present" or not isinstance(pose, dict)
                or set(pose) != {"center_px", "size_px", "angle_deg", "ambiguity"}
                or not pair(pose["center_px"], size)
                or not pair(pose["size_px"], [math.hypot(*size)] * 2, positive=True)
                or not numeric(pose["angle_deg"]) or abs(pose["angle_deg"]) > 180
                or pose["ambiguity"] not in AMBIGUITY):
            raise ValueError("Invalid part pose for this image")
    return {"part_presence": label["part_presence"], "pose": pose}


def query_inkling(args, row, data):
    width, height = row["size_px"]
    prompt = REFERENCE_PROMPT if args.reference_parts else PROMPT
    payload = {
        "model": args.model, "temperature": 0,
        "max_tokens": 320, "reasoning_effort": "none", "thinking_budget": 128,
        "messages": [{"role": "user", "content": [
            {"type": "text", "text": prompt.format(width=width, height=height)
             + (PROBE if args.probe_tool else "")},
            {"type": "image_url", "image_url": {"url":
             f"data:{row['mime']};base64," + base64.b64encode(data).decode("ascii")}},
        ]}],
    }
    call = request.Request(f"http://127.0.0.1:{args.port}/v1/chat/completions",
                           data=json.dumps(payload).encode(),
                           headers={"Content-Type": "application/json"})
    start = perf_counter()
    with request.build_opener(request.ProxyHandler({})).open(call, timeout=180) as response:
        reply = json.load(response)
    if reply.get("model") != args.model:
        raise ValueError(f"Unexpected model in response: {reply.get('model')}")
    choice = reply["choices"][0]
    content = choice["message"].get("content")
    audit = {"raw_response": content, "seconds": round(perf_counter() - start, 3),
             "usage": reply.get("usage"), "finish_reason": choice.get("finish_reason")}
    try:
        if choice.get("finish_reason") != "stop" or not isinstance(content, str):
            raise ValueError("Incomplete response")
        raw = json.loads(content.strip().removeprefix("```json").removesuffix("```").strip())
        label = validate_label(raw, row["size_px"])
        tool = raw.get("tool_center_px") if args.probe_tool else None
        if tool is not None and not pair(tool, row["size_px"]):
            raise ValueError("Tool center outside original raster")
        reason = raw.get("reason")
        if not isinstance(reason, str) or not reason.strip():
            raise ValueError("Missing explanation")
        return audit | {"label": label, "tool_center_px": tool, "reason": reason}
    except ValueError as exc:
        return audit | {"label": {"part_presence": "unclear", "pose": None},
                        "tool_center_px": None, "validation_error": str(exc)}


def annotate(args):
    rows = jsonl(args.catalog)
    prompt_version = "reference-parts-v3" if args.reference_parts else PROMPT_VERSION
    previous = indexed(jsonl(args.output)) if args.output.exists() else {}
    for row in rows:
        entry = previous.get(row["image"])
        if entry and (entry["sha256"] != row["sha256"] or entry["model"] != args.model
                      or entry["model_version"] != args.model_version
                      or entry["prompt_version"] != prompt_version
                      or entry["probe_tool"] != args.probe_tool):
            raise ValueError("Existing proposals use different inputs; choose a fresh output")
    for row in sample(rows, args.per_group):
        key = row["image"]
        if key in previous:
            continue
        response = query_inkling(args, row, read_image(args.root, row))
        previous[key] = row | response | {
            "status": "proposed", "label_source": "inkling", "model": args.model,
            "model_version": args.model_version, "prompt_version": prompt_version,
            "probe_tool": args.probe_tool,
        }
        write_jsonl(args.output, previous.values())
        print(key, response["label"]["part_presence"], response["seconds"], flush=True)
    print(f"{len(previous)} stored proposals")


def review_report(args):
    rows = jsonl(args.input)
    blocks = []
    for row in rows:
        photo = Image.open(BytesIO(read_image(args.root, row))).convert("RGB")
        photo.thumbnail((660, 380))
        width, height = row["size_px"]
        scale_x, scale_y = photo.width / width, photo.height / height
        label = row.get("label") or row.get("operator_label") or {}
        pose = label.get("pose")
        line = ImageDraw.Draw(photo)
        if pose:
            cx, cy = pose["center_px"]
            half_w, half_h = (v / 2 for v in pose["size_px"])
            angle = math.radians(pose["angle_deg"])
            cos, sin = math.cos(angle), math.sin(angle)
            corners = [((cx + x*cos - y*sin)*scale_x, (cy + x*sin + y*cos)*scale_y)
                       for x, y in [(-half_w, -half_h), (half_w, -half_h),
                                    (half_w, half_h), (-half_w, half_h)]]
            line.line(corners + corners[:1], fill="#74f6ff", width=2)
        tool = row.get("tool_center_px")
        if tool:
            x, y = tool[0]*scale_x, tool[1]*scale_y
            line.ellipse((x-5, y-5, x+5, y+5), outline="#ffdb4d", width=2)
        encoded = BytesIO()
        photo.save(encoded, format="JPEG", quality=86)
        jpeg = base64.b64encode(encoded.getvalue()).decode("ascii")
        details = {key: row.get(key) for key in ("image", "sha256", "size_px", "session_id",
                   "operator_label", "model_version", "label", "tool_center_px",
                   "reason", "validation_error")}
        source = image_path(args.root, row["image"]).as_uri()
        blocks.append(f'<section><a href="{escape(source, quote=True)}"><img alt="Aufnahme" '
                      f'src="data:image/jpeg;base64,{jpeg}"></a>'
                      f'<pre>{escape(json.dumps(details, indent=2, ensure_ascii=False))}</pre></section>')
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        '<!doctype html><meta charset="utf-8"><title>Bottom-Vision-Bildprüfung</title>'
        '<style>body{font:16px system-ui;margin:2rem;color:#17233a;background:#edf2f7}'
        'main{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(520px,100%),1fr));gap:1rem}'
        'section{background:white;padding:1rem;border-radius:.5rem}img{width:100%;height:auto}'
        'pre{white-space:pre-wrap;overflow-wrap:anywhere}</style>'
        '<h1>Bottom-Vision-Bildprüfung</h1><p>Türkis: Bauteilpose. Gelb: Testpunkt für die '
        'Saugbohrung. Das Bild öffnet das Original.</p><main>' + "".join(blocks) + "</main>",
        encoding="utf-8")


def import_review(args):
    catalog_rows = indexed(jsonl(args.catalog))
    proposals = indexed(jsonl(args.proposals)) if args.proposals else {}
    reviewed = indexed(jsonl(args.output)) if args.output.exists() else {}
    decisions = indexed(jsonl(args.decisions))
    for key, decision in decisions.items():
        row = catalog_rows.get(key)
        if not row or decision.get("sha256") != row["sha256"]:
            raise ValueError(f"Review does not match catalog photo and hash: {key}")
        read_image(args.root, row)
        reviewer, source = decision.get("reviewer"), decision.get("label_source")
        if not isinstance(reviewer, str) or not reviewer.strip():
            raise ValueError(f"Reviewer missing: {key}")
        provenance = {"model_version": None}
        if source == "inkling":
            proposal = proposals.get(key)
            if (not proposal or proposal["sha256"] != row["sha256"]
                    or proposal.get("status") != "proposed"
                    or proposal.get("prompt_version") not in REVIEWABLE_PROMPTS):
                raise ValueError(f"No matching Inkling proposal: {key}")
            label = proposal["label"]
            provenance = {name: proposal[name] for name in ("model", "model_version", "prompt_version")}
        elif source == "operator":
            label = row["operator_label"]
        elif source in ("manual", "imported"):
            label = decision.get("label")
        else:
            raise ValueError(f"Unsupported label_source: {source}")
        specimen = decision.get("specimen_id", row["specimen_id"])
        if specimen is not None and (not isinstance(specimen, str) or not specimen.strip()):
            raise ValueError(f"Invalid specimen_id: {key}")
        reviewed[key] = row | provenance | {
            "label": validate_label(label, row["size_px"]), "status": "reviewed",
            "label_source": source, "reviewer": reviewer,
            "reviewed_at_utc": datetime.now(timezone.utc).isoformat(),
            "specimen_id": specimen, "review_note": decision.get("review_note"),
        }
    write_jsonl(args.output, reviewed.values())
    print(dict(Counter(row["label"]["part_presence"] for row in reviewed.values())))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)

    def options(name, *paths):
        sub = commands.add_parser(name)
        for path in paths:
            sub.add_argument("--" + path, type=Path, required=True)
        return sub

    scan = options("scan", "root", "output")
    scan.add_argument("--per-group", type=int, default=0, help="sample per session/nozzle")
    suggest = options("annotate", "root", "catalog", "output")
    suggest.add_argument("--per-group", type=int, default=1, help="0 processes the whole catalog")
    suggest.add_argument("--port", type=int, default=8394)
    suggest.add_argument("--model", default="Inkling-2-Mini-oQ4e-mtp")
    suggest.add_argument("--model-version", required=True)
    mode = suggest.add_mutually_exclusive_group()
    mode.add_argument("--probe-tool", action="store_true")
    mode.add_argument("--reference-parts", action="store_true",
                      help="benchmark component localization on external reference photos")
    options("review-report", "root", "input", "output")
    review = options("import-review", "root", "catalog", "decisions", "output")
    review.add_argument("--proposals", type=Path)
    train = options("train", "root", "labels", "splits")
    train.add_argument("--encoder-manifest", type=Path)
    train.add_argument("--output", type=Path)
    train.add_argument("--predictions", type=Path, help="Write per-image scores for offline review")
    train.add_argument("--check-only", action="store_true")
    args = parser.parse_args()
    if getattr(args, "per_group", 0) < 0:
        parser.error("--per-group must be non-negative")
    # All generated files must live outside the input image tree.
    if getattr(args, "output", None) and args.output.resolve().is_relative_to(args.root.resolve()):
        parser.error("--output must be outside the source photo directory")
    try:
        if args.command == "scan":
            rows = list(catalog(args.root))
            if not rows:
                raise ValueError("No supported images found")
            selected = sample(rows, args.per_group)
            write_jsonl(args.output, selected)
            print(f"{len(selected)} of {len(rows)} photos; "
                  f"{len({row['session_id'] for row in rows})} sessions; "
                  f"{sum(row['operator_label'] is not None for row in selected)} operator labels")
        elif args.command == "annotate":
            with output_lock(args.output):
                annotate(args)
        elif args.command == "review-report":
            review_report(args)
        elif args.command == "import-review":
            with output_lock(args.output):
                import_review(args)
        else:
            from .training import run
            run(args)
    except error.HTTPError as exc:
        parser.exit(2, f"HTTP {exc.code}: {exc.read(2048).decode(errors='replace')}\n")
    except (OSError, ValueError, KeyError) as exc:
        parser.exit(2, f"{exc}\n")


if __name__ == "__main__":
    main()
