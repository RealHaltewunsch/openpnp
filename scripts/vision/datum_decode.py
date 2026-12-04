"""Decode Datum PCB heatmaps in their respective search windows."""
import numpy as np

from datum_training import CROP_PX, HEATMAP_PX, INPUT_PX, MARKS, affine

STRIDE = INPUT_PX / HEATMAP_PX
SOURCE_PER_INPUT = CROP_PX / INPUT_PX
# Use the known PCB orientation. FID1 also has a tighter search about nominal.
MID = HEATMAP_PX // 2
CORNER_WINDOWS = ((0, MID, 0, MID), (0, MID, MID, HEATMAP_PX),
                  (MID, HEATMAP_PX, 0, MID), (MID, HEATMAP_PX, MID, HEATMAP_PX))
HOMING_RADIUS_SOURCE_PX = 88
_axis = (np.arange(HEATMAP_PX) + .5 - MID) * STRIDE * SOURCE_PER_INPUT
HOMING_WINDOW = np.hypot(_axis[:, None], _axis) <= HOMING_RADIUS_SOURCE_PX


def decode(logits, threshold=0.0):
    """Return coordinates in model-input pixels and per-landmark acceptance."""
    values = np.asarray(logits)
    if values.shape != (len(MARKS), HEATMAP_PX, HEATMAP_PX):
        raise ValueError(f"Unexpected landmark heatmap shape: {values.shape}")
    points = np.zeros((len(MARKS), 2))
    scores = np.full(len(MARKS), -np.inf)
    for index, field in enumerate(values):
        if not np.isfinite(field).all():
            continue
        if index == 0:
            region = np.where(HOMING_WINDOW, field, -np.inf)
            top = left = 0
        else:
            top, bottom, left, right = CORNER_WINDOWS[index - 1]
            region = field[top:bottom, left:right]
        y, x = np.unravel_index(region.argmax(), region.shape)
        peak = region[y, x]

        def subpixel(before, after):
            if not np.isfinite([before, after]).all() or before + after >= 2 * peak:
                return 0.0
            return float(np.clip(.5 * (before - after) / (before + after - 2 * peak), -.5, .5))

        dx = subpixel(region[y, x - 1], region[y, x + 1]) if 0 < x < region.shape[1] - 1 else 0
        dy = subpixel(region[y - 1, x], region[y + 1, x]) if 0 < y < region.shape[0] - 1 else 0
        points[index] = (STRIDE * (left + x + dx), STRIDE * (top + y + dy))
        scores[index] = peak
    return points, scores, scores >= threshold


def geometry(points, accepted):
    """Fit the four 20 × 15 mm PCB corners and reject implausible geometry.

    The pilot limits are for the existing Top camera and PCB orientation.
    Coordinates and residuals are in original image pixels, relative to the crop.
    """
    if not all(accepted[1:]) or not np.isfinite(points[1:]).all():
        return None
    measured = points * SOURCE_PER_INPUT
    transform, projected = affine(measured)
    basis = transform[:2]
    scales = np.linalg.norm(basis, axis=1)
    if not np.all((33 <= scales) & (scales <= 43)) or np.linalg.det(basis) <= 0:
        return None
    angles = np.rad2deg(np.arctan2([basis[0, 1], -basis[1, 0]],
                                  [basis[0, 0], basis[1, 1]]))
    residual = float(np.linalg.norm(projected[1:] - measured[1:], axis=1).max())
    if np.max(np.abs(angles)) > 12 or abs(angles[0] - angles[1]) > 5 or residual > 8:
        return None
    return transform, projected


def refine_homing(image, estimate):
    """Refine an accepted FID1 with the visible edge of its 1 mm copper pad.

    The independent optical fit is limited to four original pixels. An
    ambiguous edge leaves the network's estimate in place.
    """
    from scipy.ndimage import gaussian_filter, map_coordinates

    origin = np.rint(estimate).astype(int) - 33
    if np.any(origin < 0) or np.any(origin + 67 > image.size):
        return estimate
    cropped = image.crop((*origin, *(origin + 67))).convert("L")
    pixels = gaussian_filter(np.asarray(cropped, dtype=float), .7)
    theta = np.arange(64) * 2 * np.pi / 64
    directions = np.column_stack((np.cos(theta), np.sin(theta)))
    radii = np.arange(13, 25, .5)
    offsets = directions[:, None, :] * radii[None, :, None]
    points = estimate - origin + offsets
    profile = map_coordinates(pixels, points[..., ::-1].transpose(2, 0, 1), order=1)
    contrast = -np.gradient(profile, axis=1)
    edges = contrast.argmax(axis=1)
    strength = contrast[np.arange(len(edges)), edges]
    valid = (edges > 0) & (edges < len(radii) - 1) & (strength > max(1.5, np.median(strength) * .3))
    if valid.sum() < 44:
        return estimate
    loci = offsets[np.arange(len(edges)), edges]
    design = np.column_stack((2 * loci, np.ones(len(loci))))
    squared = (loci**2).sum(axis=1)
    for _ in range(3):
        dx, dy, constant = np.linalg.lstsq(design[valid], squared[valid], rcond=None)[0]
        delta = np.array([dx, dy])
        radius = np.sqrt(max(0, constant + delta @ delta))
        residual = np.abs(np.linalg.norm(loci - delta, axis=1) - radius)
        median = np.median(residual[valid])
        filtered = valid & (residual < np.clip(2.5 * median, .8, 2))
        if filtered.sum() < 36:
            break
        valid = filtered
    if np.linalg.norm(delta) > 4 or median > 1.3:
        return estimate
    return estimate + .5 * delta
