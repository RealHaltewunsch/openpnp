# Halbautomatische Aufnahmen ohne Toolchanger

Die Skripte laden und entladen **keine** Tips. Du bestückst die Maschine von Hand und startest die passende Aufnahme über **Scripts → Vision**.

| Skript | Aufnahme |
| --- | --- |
| `Collect_Empty_Nozzles` | N1 und N2, beide physisch ohne Tip: 180 Bilder |
| `Collect_Manual_Tips` | N1 und N2 mit derselben, von Hand montierten Tip-Bauform: 180 Bilder |

## Ablauf

1. Maschine wie gewohnt aktivieren und homen. Beide Düsen müssen ohne Bauteil sein.
2. Zunächst beide Werkzeugaufnahmen ohne Tip vorbereiten und `Collect_Empty_Nozzles` starten.
3. Danach Tips von Hand auf N1/N2 stecken. `Collect_Manual_Tips` starten. Es nimmt zuerst N1 und anschließend N2 auf.
4. Die **auf beiden Seiten tatsächlich montierte Tip-Bezeichnung einmal** eingeben, z. B. `N24`. Die möglicherweise veraltete Software-Zuordnung wird nur separat als `reported_tip_id` gespeichert und nicht als Tip-Label übernommen.
5. Für den nächsten Tip von Hand umrüsten und das gemeinsame Skript erneut starten.

Pro XY-Position werden nacheinander **Z = 1, 2, …, 10 mm** aufgenommen. Innerhalb dieses Stapels bleibt XY gleich; es gibt keine Zwischenfahrt auf Safe Z. Erst für die nächste XY-Position erfolgt eine Safe-Z-Fahrt. Das Raster umfasst neun XY-Positionen (−0,5 / 0 / +0,5 mm um die konfigurierte Bottom-Kamera).

N1 und N2 haben gegenläufig gekoppelte Z-Achsen. Während der Aufnahme einer Düse bewegt sich daher auch die andere Z-Achse mit. Der Bereich 1–10 mm muss für beide Werkzeugaufnahmen beziehungsweise montierten Tips frei sein. Die Skripte prüfen Achsgrenzen und warten vor Aufnahmen auf Stillstand. Bei einem Fehler stoppen sie ohne automatische Rückfahrt oder Werkzeugwechsel.

## Dateien

Windows-Skriptordner: `C:\Users\Julius\.openpnp2\scripts\Vision`.

Jeder Lauf erstellt einen eigenen Ordner unter `C:\Users\Julius\.openpnp2\vision-data\empty-<ID>` mit PNG-Dateien, `frames.jsonl` und `session.json`. Gespeichert werden Skriptname, Düse, manuelle Tip-Bezeichnung, gemeldete Software-Tip-ID, Zeit, gewünschte und gemeldete Z-Höhe sowie XYZC beider Düsen. Links/rechts sind Herkunftsangaben, keine getrennten Zielklassen.

[Aufnahme- und Trainingsplan](REAL-VISION-DATA-PLAN.md)
