# Düsenprüfung in OpenPnP

`DetectNozzleEdge` ist eine OpenPnP-Pipeline-Stufe für leere Werkzeuge über der Bottom-Kamera. Sie misst wahlweise die Saugbohrung oder die sichtbare Außenkante direkt im Originalbild. Am Rand werden Stützpunkte gesucht, eine Ellipse angepasst und der Mittelpunkt sowie der mittlere Achsendurchmesser in Pixeln ausgegeben. Die Stufe liefert eine leere Ergebnisliste, wenn die Kante zu wenig zusammenhängenden Kontrast hat oder außerhalb des Suchfensters liegt. Der Replay-Bericht enthält zusätzlich beide Ellipsenachsen, den Anteil der verwendeten radialen Stützpunkte und den Median der Abweichung zur angepassten Ellipse. Diese Abweichung beschreibt die Qualität der Anpassung an die ausgewählten Kantenpunkte.

## In OpenPnP verwenden

In einem Build mit der neuen Stufe zuerst ein gespeichertes BGR-Bild via `ImageRead` laden. `Handle As Captured` ausschalten, damit Auflösung und Koordinaten erhalten bleiben. Zum Kontrollieren der Bohrung `DetectNozzleEdge` mit `Bore` hinzufügen und die erwartete Pixelspanne der Bohrung an der gewählten Prüfhöhe einstellen. Für die Außenkante eine weitere Instanz mit `Outer` und passenden Außengrenzen hinzufügen. `DrawCircles` kann die Ergebnisse anzeigen. Die Testklasse prüft die gespeicherte Pipeline mit `ImageRead` und beiden Stufen.

Für einen späteren Einsatz in der bestehenden Düsenkalibrierung kann die Bohrungsstufe `results` heißen. Sie liefert genau das von OpenPnP akzeptierte Format `List<Circle>`. Wenn die Kalibrierung ihren erwarteten Mittelpunkt über `MaskCircle.center` bereitstellt, wird dieser als Suchzentrum verwendet. Die Außenmessung benötigt einen anderen Stufennamen, damit die Kalibrierung genau einen Mittelpunkt erhält. Das Repo behält seine Standardpipeline. Der Test schreibt weder Maschinenkonfiguration noch Toolchanger-Daten.

Die Parameter `Min Bore Px` und `Max Bore Px` geben an, wo die Stufe die **erwartete** Bohrung sucht. Die Außengrenzen kommen bei `Outer` hinzu. Diese Bereiche sind Suchfenster. Welche Durchmesser, Abstände und Kombinationen akzeptiert werden, muss die Anwendung nach einem Vergleich mit unabhängigen Aufnahmen festlegen. Kalibrierung und Typprüfung sind zwei verschiedene Verwendungen desselben Bildbefunds. Für eine Typprüfung kann die Software-Tip-ID den erwarteten Tip angeben, die beobachtete Geometrie kommt aus der Kamera.

## Replay auf Windows

Die ersten Auswertungen verwenden die vorhandenen Sitzungen mit 1920 × 1080 Pixeln aus `vision-data`. Die Replay-Anwendung nutzt genau denselben Java-Detektor wie die OpenPnP-Stufe. Sie wählt breite Suchfenster nach Bediener-Tip und Z-Höhe, prüft den Bildhash aus dem Katalog und liest die Fotos ohne Änderungen. Die Fenster stammen aus der visuellen Sichtung der Bilder und enthalten keine Referenzmessungen. Die Auswertung weist deshalb Streuung und Erkennungsquote für erwartete Konturen aus. Sie misst keine unabhängige Typklassifikationsrate.

```powershell
Set-Location "$env:USERPROFILE\openpnp-vision-lab"
$lib = 'C:\Program Files\OpenPnP\app\lib\*'
$photos = "$env:USERPROFILE\.openpnp2\vision-data"
$py = "$env:USERPROFILE\lumen-vision\.venv\Scripts\python.exe"
New-Item -ItemType Directory -Force nozzle-classes | Out-Null
javac --release 11 -cp $lib -d nozzle-classes NozzleReplay.java NozzleGeometry.java
java -cp "nozzle-classes;$lib" NozzleReplay $photos pilot/catalog.jsonl nozzle-next
& $py -B summarize.py nozzle-next
Invoke-Item nozzle-next/report.html
```

Der Bericht enthält alle Kombinationen aus Tip, Düse und Z. Die Durchmesserspannweite pro Zeile entsteht über die neun absichtlich unterschiedlichen XY-Positionen. Für die Auswertung der Mittelpunktverschiebung wird dieselbe kommandierte XY-Position über Z gepaart. Die angegebenen Werte beziehen sich auf die Aufnahme bei Z 6 und sind das 90. Perzentil über diese Paare. Das ist eine Z-Empfindlichkeit im Bild. Wiederholungen am selben XYZ und Winkel wären nötig, um zeitliche Wiederholbarkeit oder Rundlauf zu bestimmen.

Bei einer automatischen Prüfung eine definierte Z-Höhe pro Profil und auf beiden Düsen dieselbe Konturdefinition verwenden. Ein mehrfacher Montage- beziehungsweise Wechseltest ist der nächste Abnahmeschritt für Grenzwerte. Millimeterwerte erfordern separat geprüfte X/Y-Skalierung an der Messebene. Das Bild von unten erfasst keine Dichtheit oder axiale Einstecktiefe.

## Ergebnis auf den vorhandenen Aufnahmen

Der final geprüfte Replay liegt auf Windows unter `openpnp-vision-lab\nozzle-run-03`. Alle 1.260 Originaldateien stimmten mit den Hashes im Katalog überein. Der Detektor lieferte 1.260 Bohrungsanpassungen und 1.149 Außenanpassungen (91,2 %). Der Median der Detektorzeit auf Windows betrug 4,6 ms pro Bild ohne Dateizugriff und Dekodierung. Bei Z 8 lieferten 124 von 126 Bildern eine Außenanpassung. Für die verwendbaren Konturen dieser Z-Ebene betrug der Median der gruppenweisen P90-Abweichungen zum jeweiligen Durchmessermedian 1,1 px für die Bohrung und 1,4 px für außen. Bei derselben XY-Position lag die P90-Verschiebung der Bohrungsmitte beim Vergleich Z 8 zu Z 6 in der am stärksten betroffenen Gruppe bei 6,2 px. Beim Vergleich Z 1 zu Z 6 waren es 23,5 px.

| Profil | Z (mm) | N1 Bohrung / außen (px) | N2 Bohrung / außen (px) |
| --- | ---: | ---: | ---: |
| Nackte Düse | 9 | 66,2 / 213,4 | 62,5 / 207,6 |
| N045 | 8 | 20,9 / 373,6 | 20,4 / 373,3 |
| N08 | 8 | 39,1 / 377,2 | 38,7 / 368,4 |
| N14 | 9 | 61,2 / 372,1 | 68,3 / 363,8 |
| N24 | 8 | 76,4 / 374,4 | 75,2 / 374,7 |
| N40 | 8 | 73,4 / 377,7 | 70,7 / 374,2 |
| N75 | 6 | 70,5 / 504,4 | 66,2 / 498,2 |

Die Tabelle zeigt gemessene Mediane, keine Abnahmegrenzen. N24 auf N2 springt von 150,7 px bei Z 3 auf 93,3 px bei Z 4, obwohl die Einzelmessungen auf jeder Höhe eng zusammenliegen. Hier ist ein Wechsel der sichtbaren Ringkante plausibel. N75 auf N2 hat bei Z 10 Außenergebnisse von 374,9 bis 424,0 px und liefert bei Z 6 reproduzierbarere Außenwerte. Für den Einsatz als Typprüfung sind insbesondere nahe Profile wie N24 und N40 separat zu validieren.

Die native OpenPnP-Pipeline wurde auf Windows mit zwei gespeicherten N24-Bildern bei Z 8 überprüft. Eingestellt waren 60–95 px für die Bohrung und 350–405 px für außen. Die Pipeline lieferte sowohl für N1 als auch für N2 je einen Kreis pro Stufe. Die Bohrungsmitte in Originalpixeln lag bei N1 auf (960,0; 521,6) und bei N2 auf (959,8; 518,2). Die bestehenden Kalibrierungsparameter auf der Maschine wurden dabei nicht geladen oder geändert.

## Schärfste Z-Ebene im vorhandenen Sweep suchen

Der Encoder und die OpenPnP-Kantenstufe liefern keinen Schärfewert. Das optionale Replay-Werkzeug `focus.py` vergleicht den lokalen Helligkeitsübergang an der im Originalbild gemessenen Saugbohrung über die vorhandenen Z-Höhen. Die Auswertung weist alle Höhen innerhalb von 5 % des höchsten medianen Scores als Kandidaten aus. Ein falscher Ring, eine zu kleine Bohrung oder starke Reflexe können den Vergleich verfälschen. Die Ausgabe dient der Wahl einer festen Prüf-Z-Höhe für die Aufnahme. Für eine automatische Z-Korrektur ist sie ungeprüft.

```powershell
& $py -B focus.py --root $photos --measurements nozzle-run-03/measurements.jsonl --profile N40 --profile N75
```

Die Testauswertung hatte neun Bilder je Höhe und Düse. Für N40 lag das Maximum auf N1 bei Z 5 mm und auf N2 bei Z 4 mm. Für N75 lagen Z 2 und Z 3 mm auf beiden Düsen innerhalb von 5 % des höchsten Scores. Die Messreihe hat Schritte von 1 mm. Eine engere Suche um das Maximum in neuen Aufnahmen kann die Schärfezone genauer eingrenzen. Für den Rundlauf wird anschließend bei festem XY und einer festen Z-Höhe über verschiedene C-Winkel aufgenommen. Die vorhandenen Z-Sweeps liefern diese Drehreihe nicht.
