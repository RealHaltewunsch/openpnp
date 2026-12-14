#!/usr/bin/env python3
"""Render STEP undersides with KiCad and an orthographic triangle rasterizer.

Requires numpy, Pillow, cadquery-ocp-novtk and KiCad 10's kicad-cli.
"""
import argparse
import hashlib
import json
import math
import shutil
import subprocess
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image
from OCP.BRep import BRep_Tool
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.IFSelect import IFSelect_RetDone
from OCP.STEPControl import STEPControl_Reader
from OCP.TopAbs import TopAbs_FACE, TopAbs_SOLID
from OCP.TopExp import TopExp_Explorer
from OCP.TopLoc import TopLoc_Location
from OCP.TopoDS import TopoDS


def subshapes(shape, kind, cast):
    explorer = TopExp_Explorer(shape, kind)
    while explorer.More():
        yield cast(explorer.Current())
        explorer.Next()


def read_mesh(path):
    reader = STEPControl_Reader()
    if reader.ReadFile(str(path)) != IFSelect_RetDone or not reader.TransferRoots():
        raise ValueError(f"Could not read STEP: {path}")
    shape = reader.OneShape()
    BRepMesh_IncrementalMesh(shape, 0.01)
    solids = list(subshapes(shape, TopAbs_SOLID, TopoDS.Solid)) or [shape]
    meshes = []
    for solid in solids:
        triangles = []
        for face in subshapes(solid, TopAbs_FACE, TopoDS.Face):
            location = TopLoc_Location()
            mesh = BRep_Tool.Triangulation_s(face, location)
            if mesh is None:
                continue
            transform = location.Transformation()
            vertices = [mesh.Node(i).Transformed(transform).Coord()
                        for i in range(1, mesh.NbNodes() + 1)]
            for index in range(1, mesh.NbTriangles() + 1):
                triangles.append([vertices[node - 1] for node in mesh.Triangle(index).Get()])
        if triangles:
            meshes.append(np.array(triangles))
    if not meshes:
        raise ValueError(f"STEP contains no renderable faces: {path}")
    return meshes


def rasterize(meshes, center, size, pixels_per_mm):
    # KiCad views the flipped model from above. In source STEP coordinates,
    # image X/Y follow STEP X/Y, and lower Z is closer to the camera.
    depth = np.full((size, size), np.inf)
    rgba = np.zeros((size, size, 4), dtype=np.uint8)
    bottom_z = min(mesh[:, :, 2].min() for mesh in meshes)
    top_z = max(mesh[:, :, 2].max() for mesh in meshes)
    height = max(top_z - bottom_z, 0.01)
    for mesh in meshes:
        for triangle in mesh:
            points = (triangle[:, :2] - center) * pixels_per_mm + size / 2
            left, top = np.maximum(0, np.floor(points.min(axis=0)).astype(int))
            right, bottom = np.minimum(size, np.ceil(points.max(axis=0)).astype(int))
            a, b, c = points
            u, v = b - a, c - a
            area = u[0] * v[1] - u[1] * v[0]
            if abs(area) < 1e-8:
                continue
            y, x = np.ogrid[top:bottom, left:right]
            dx, dy = x + 0.5 - a[0], y + 0.5 - a[1]
            wb = (dx * v[1] - dy * v[0]) / area
            wc = (u[0] * dy - u[1] * dx) / area
            z = triangle[0, 2] + wb * (triangle[1, 2] - triangle[0, 2]) + wc * (triangle[2, 2] - triangle[0, 2])
            region = depth[top:bottom, left:right]
            visible = (wb >= 0) & (wc >= 0) & (wb + wc <= 1) & (z < region)
            region[visible] = z[visible]
            # Encode visible surface height even when the STEP is a single fused solid.
            shade = 55 + 170 * np.exp(-5 * np.maximum(0, z[visible] - bottom_z) / height)
            pixels = rgba[top:bottom, left:right]
            pixels[visible, :3] = shade[:, None]
            pixels[visible, 3] = 255
    return Image.fromarray(rgba)


def kicad_board(step, center, bounds):
    # A ring defines KiCad's framing. Its central opening stays transparent.
    hole = 1.65 * max(np.abs(bounds[:, :2] - center).flatten())
    outside = hole * 1.4
    outlines = []
    for radius in (outside, hole):
        outlines.append(f'(gr_rect (start {50 - radius} {50 - radius}) '
                        f'(end {50 + radius} {50 + radius}) '
                        '(stroke (width 0.01) (type default)) (fill none) (layer "Edge.Cuts"))')
    x, y = center
    model = json.dumps(str(step), ensure_ascii=False)
    return f'''(kicad_pcb (version 20241229) (generator pcbnew)
(general (thickness 1.6))
(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
{" ".join(outlines)}
(footprint "Render" (layer "F.Cu") (at 50 50)
  (model {model} (offset (xyz {-x} {y} {bounds[1, 2] + 1}))
    (scale (xyz 1 1 1)) (rotate (xyz 180 0 0)))))'''


def raytrace(cli, board, profile, extent, size, pixels_per_mm):
    with tempfile.TemporaryDirectory(prefix="step-bottom-") as directory:
        pcb = Path(directory) / "render.kicad_pcb"
        pcb.write_text(board)
        output = pcb.with_suffix(".png")
        command = [cli, "pcb", "render", "--side", "top", "--quality", "basic",
                   "--background", "transparent", "--width", "1050", "--height", "1050",
                   "--light-camera", profile[0], "--light-side", profile[1], "-o", str(output), str(pcb)]
        result = subprocess.run(command, capture_output=True, text=True, timeout=60)
        if result.returncode or not output.is_file():
            raise RuntimeError(result.stdout + result.stderr)
        with Image.open(output) as original:
            width, height = original.size
            patch = original.convert("RGBA").crop((width * 0.19, height * 0.19,
                                                    width * 0.81, height * 0.81))
    alpha = patch.getchannel("A")
    bounds = alpha.point(lambda value: 255 if value >= 128 else 0).getbbox()
    if not bounds or min(bounds[0], bounds[1], patch.width - bounds[2], patch.height - bounds[3]) < 2:
        raise RuntimeError("KiCad render has no isolated outline within the board opening")
    width, height = bounds[2] - bounds[0], bounds[3] - bounds[1]
    if abs((width / height) / (extent[0] / extent[1]) - 1) > 0.04:
        raise RuntimeError("KiCad outline proportions differ from the STEP mesh")
    dimensions = tuple(max(1, round(length * pixels_per_mm)) for length in extent)
    part = patch.crop(bounds).resize(dimensions, Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (size, size))
    canvas.paste(part, ((size - part.width) // 2, (size - part.height) // 2))
    return canvas


def render_part(step, output, cli, size, pixels_per_mm, angles):
    meshes = read_mesh(step)
    all_points = np.concatenate(meshes).reshape(-1, 3)
    bounds = np.array([all_points.min(axis=0), all_points.max(axis=0)])
    extent = np.ptp(bounds[:, :2], axis=0)
    center = bounds[:, :2].mean(axis=0)
    if np.linalg.norm(extent) * pixels_per_mm > size - 4:
        raise ValueError(f"{step.name} does not fit at this scale. Increase --size or reduce --pixels-per-mm.")
    board = kicad_board(step, center, bounds)
    bases = {"raster": rasterize(meshes, center, size, pixels_per_mm),
             "ray-front": raytrace(cli, board, ("0.70", "0.12"), extent, size, pixels_per_mm),
             "ray-side": raytrace(cli, board, ("0.20", "0.70"), extent, size, pixels_per_mm)}
    entries = []
    for mode, base in bases.items():
        for angle in angles:
            name = f"{step.stem}__{mode}__{angle:03d}.png"
            base.rotate(angle, resample=Image.Resampling.BICUBIC).save(output / name)
            entries.append({"file": name, "mode": mode, "angle_ccw_image_deg": angle})
    return {"step": str(step), "step_sha256": hashlib.sha256(step.read_bytes()).hexdigest(),
            "step_center_xy_mm": center.tolist(), "extent_xy_mm": extent.tolist(), "images": entries}


def main():
    mac_cli = Path("/Applications/KiCad/KiCad.app/Contents/MacOS/kicad-cli")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", nargs="+", type=Path)
    parser.add_argument("--output", required=True, type=Path, help="New directory for images and manifest")
    parser.add_argument("--kicad-cli", default=shutil.which("kicad-cli") or str(mac_cli))
    parser.add_argument("--size", type=int, default=512)
    parser.add_argument("--pixels-per-mm", type=float, default=48)
    parser.add_argument("--angle-step", type=int, default=30)
    parser.add_argument("--extra-angles", nargs="+", type=int, default=[15, 45, 135, 225, 315],
                        help="Additional counterclockwise in-plane angles in degrees")
    args = parser.parse_args()
    if (args.size < 16 or not math.isfinite(args.pixels_per_mm) or args.pixels_per_mm <= 0
            or not 1 <= args.angle_step <= 360):
        parser.error("Use a size of at least 16, a positive scale and an angle step from 1 to 360")
    paths = [path.resolve() for path in args.step]
    if any(not path.is_file() for path in paths) or len({path.stem for path in paths}) != len(paths):
        parser.error("Input files must exist and have distinct basenames")
    version = subprocess.check_output([args.kicad_cli, "version"], text=True).strip()
    if args.output.exists():
        parser.error("Choose a new output directory")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    angles = sorted(set(range(0, 360, args.angle_step)) | {angle % 360 for angle in args.extra_angles})
    with tempfile.TemporaryDirectory(prefix=".step-bottom-", dir=args.output.parent) as stage:
        batch = Path(stage) / "batch"
        batch.mkdir()
        manifest = {"view": "bottom", "projection": "orthographic", "kicad_version": version,
                    "size_px": args.size, "pixels_per_mm": args.pixels_per_mm,
                    "rotation": "in_plane_after_render",
                    "parts": [render_part(path, batch, args.kicad_cli, args.size,
                                          args.pixels_per_mm, angles) for path in paths]}
        (batch / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
        batch.rename(args.output)


if __name__ == "__main__":
    main()
