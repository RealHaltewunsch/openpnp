"""Summarize a Java nozzle replay by nozzle, Z and XY sweep position."""

import argparse
from collections import defaultdict
from html import escape
import json
from math import hypot
from pathlib import Path
from statistics import median, quantiles


def p90(values):
    return quantiles(values, n=10, method="inclusive")[-1] if len(values) > 1 else values[0]


def round_value(value):
    return round(value, 2) if value is not None else None


def aggregate(rows, name):
    edges = [row[name] for row in rows if row[name] is not None]
    if not edges:
        return {"count": 0}
    diameter = [edge["diameter_px"] for edge in edges]
    middle = median(diameter)
    return {
        "count": len(edges),
        "center_px": [round_value(median([edge[key] for edge in edges])) for key in ("x_px", "y_px")],
        "median_diameter_px": round_value(middle),
        "min_diameter_px": round_value(min(diameter)),
        "max_diameter_px": round_value(max(diameter)),
        "p90_abs_from_median_diameter_px": round_value(p90([abs(d - middle) for d in diameter])),
        "median_fit_residual_px": round_value(median([edge["median_residual_px"] for edge in edges])),
    }


def summary(rows):
    by_z = defaultdict(list)
    sweeps = defaultdict(list)
    for row in rows:
        tip, nozzle, z = row["profile"], row["nozzle"], row["requested_z_mm"]
        xy = row["commanded_mm_deg"]
        sweeps[tip, nozzle, xy["x"], xy["y"]].append(row)
        by_z[tip, nozzle, z].append(row)
    same_xy_drift = defaultdict(list)
    for (tip, nozzle, _, _), strip in sweeps.items():
        anchor = next((row["bore"] for row in strip if row["requested_z_mm"] == 6), None)
        if anchor is None:
            continue
        for row in strip:
            if row["bore"]:
                same_xy_drift[tip, nozzle, row["requested_z_mm"]].append(
                    hypot(row["bore"]["x_px"] - anchor["x_px"],
                          row["bore"]["y_px"] - anchor["y_px"]))
    groups = []
    for (tip, nozzle, z), values in sorted(by_z.items()):
        drift = same_xy_drift[tip, nozzle, z]
        groups.append({
            "profile": tip, "nozzle": nozzle, "z_mm": z, "images": len(values),
            "bore": aggregate(values, "bore"), "outer": aggregate(values, "outer"),
            "paired_center_samples": len(drift),
            "center_shift_from_z6_p90_px": round_value(p90(drift) if drift else None),
        })
    latencies = [row["elapsed_ms"] for row in rows]
    return {
        "images": len(rows),
        "bore_found": sum(row["bore"] is not None for row in rows),
        "outer_found": sum(row["outer"] is not None for row in rows),
        "median_detector_ms": round_value(median(latencies)),
        "p90_detector_ms": round_value(p90(latencies)),
        "groups": groups,
    }


def make_html(report, rows):
    def cells(group, name):
        edge = group[name]
        count = f"{edge['count']}/{group['images']}"
        if edge["count"] == 0:
            return f"<td>{count}<td>–<td>–"
        return (f"<td>{count}<td>{edge['median_diameter_px']:.1f}"
                f"<td>{edge['min_diameter_px']:.1f}–{edge['max_diameter_px']:.1f}")

    table = []
    for g in report["groups"]:
        center = g["bore"].get("center_px")
        delta = g.get("center_shift_from_z6_p90_px")
        table.append(
            f"<tr><td>{escape(g['profile'])}<td>{escape(g['nozzle'])}<td>{g['z_mm']}"
            + cells(g, "bore") + cells(g, "outer")
            + f"<td>{'–' if center is None else f'{center[0]:.1f}, {center[1]:.1f}'}"
            + f"<td>{'–' if delta is None else f'{delta:.1f}'}"
        )

    samples = []
    for row in sorted(rows, key=lambda r: (r["profile"], r["nozzle"], r["requested_z_mm"])):
        if "overlay" not in row:
            continue
        bore = "–" if row["bore"] is None else f"{row['bore']['diameter_px']:.1f} px"
        outer = "–" if row["outer"] is None else f"{row['outer']['diameter_px']:.1f} px"
        samples.append(
            f"<figure><img loading='lazy' src='{escape(row['overlay'], quote=True)}' alt='Kontur'>"
            f"<figcaption>{escape(row['profile'])} · {escape(row['nozzle'])} · Z {row['requested_z_mm']} mm"
            f"<br>Bohrung {bore} · Außen {outer}</figcaption></figure>"
        )
    return """<!doctype html><meta charset="utf-8"><title>OpenPnP Düsenprüfung</title>
<style>
body{font:16px system-ui;color:#17233a;background:#edf2f7;margin:2rem auto;max-width:1180px;padding:0 1rem}
main{background:white;border-radius:12px;padding:1.5rem}th,td{text-align:right;padding:.35rem .6rem;border-bottom:1px solid #ddd}
th{background:#e8eef5}table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}
section{display:grid;grid-template-columns:repeat(auto-fit,minmax(210px,1fr));gap:.8rem}figure{margin:0}
img{width:100%;height:auto;display:block}figcaption{padding:.4rem 0 .8rem}.table{overflow:auto}
</style><main><h1>OpenPnP Düsenprüfung</h1>""" + f"""
<p>{report['images']} Originalaufnahmen · {report['bore_found']} Bohrungen · {report['outer_found']} Außenkanten.
Median der reinen Messzeit {report['median_detector_ms']:.1f} ms.</p>
<h2>Stabilität nach Düse und Höhe</h2>
<p>Durchmesser in Originalpixeln. Spannweite über die XY-Positionen dieser Gruppe.
Die Mittelpunktverschiebung vergleicht dieselbe XY-Position mit Z 6 und gibt das 90. Perzentil an.
Eine gefundene Kontur kann bei Glanz oder Unschärfe einen anderen Ring treffen. Prüfbilder zeigen die Auswahl.</p>
<div class="table"><table><thead><tr><th>Profil<th>Düse<th>Z (mm)<th>Bohrung gefunden<th>Ø Median<th>Ø Min–Max
<th>Außen gefunden<th>Ø Median<th>Ø Min–Max<th>Mitte (x, y)<th>Δ zu Z 6 (P90)</thead><tbody>
{''.join(table)}</tbody></table></div>
<h2>Prüfbilder</h2><p>Grün zeigt die Bohrung, Magenta die Außenkante. Die Anzeige zeigt einen Ausschnitt.</p>
<section>{''.join(samples)}</section></main>
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    args = parser.parse_args()
    with (args.run / "measurements.jsonl").open(encoding="utf-8") as dataset:
        rows = [{"bore": None, "outer": None} | json.loads(line) for line in dataset]
    report = summary(rows)
    (args.run / "summary.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    (args.run / "report.html").write_text(make_html(report, rows), encoding="utf-8")
    print({key: value for key, value in report.items() if key != "groups"})


if __name__ == "__main__":
    main()
