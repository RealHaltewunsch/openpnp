# Düsenprüfung in OpenPnP

`DetectNozzleEdge` ist eine OpenPnP-Pipeline-Stufe für leere Werkzeuge über der Bottom-Kamera. Sie misst wahlweise die Saugbohrung oder die sichtbare Außenkante direkt im Originalbild. Am Rand werden Stützpunkte gesucht, eine Ellipse angepasst und der Mittelpunkt sowie der mittlere Achsendurchmesser in Pixeln ausgegeben. Die Stufe liefert eine leere Ergebnisliste, wenn die Kante zu wenig zusammenhängenden Kontrast hat oder außerhalb des Suchfensters liegt. Der Replay-Bericht enthält zusätzlich beide Ellipsenachsen, den Anteil der verwendeten radialen Stützpunkte und den Median der Abweichung zur angepassten Ellipse. Diese Abweichung beschreibt die Qualität der Anpassung an die ausgewählten Kantenpunkte.

## In OpenPnP verwenden

In einem Build mit der neuen Stufe zuerst ein gespeichertes BGR-Bild via `ImageRead` laden. `Handle As Captured` ausschalten, damit Auflösung und Koordinaten erhalten bleiben. Zum Kontrollieren der Bohrung `DetectNozzleEdge` mit `Bore` hinzufügen und die erwartete Pixelspanne der Bohrung an der gewählten Prüfhöhe einstellen. Für die Außenkante eine weitere Instanz mit `Outer` und passenden Außengrenzen hinzufügen. `DrawCircles` kann die Ergebnisse anzeigen. Die Testklasse prüft die gespeicherte Pipeline mit `ImageRead` und beiden Stufen.

Für einen späteren Einsatz in der bestehenden Düsenkalibrierung kann die Bohrungsstufe `results` heißen. Sie liefert genau das von OpenPnP akzeptierte Format `List<Circle>`. Wenn die Kalibrierung ihren erwarteten Mittelpunkt über `MaskCircle.center` bereitstellt, wird dieser als Suchzentrum verwendet. Die Außenmessung benötigt einen anderen Stufennamen, damit die Kalibrierung genau einen Mittelpunkt erhält. Das Repo behält seine Standardpipeline. Der Test schreibt weder Maschinenkonfiguration noch Toolchanger-Daten.

Die Parameter `Min Bore Px` und `Max Bore Px` geben an, wo die Stufe die **erwartete** Bohrung sucht. Die Außengrenzen kommen bei `Outer` hinzu. Diese Bereiche sind Suchfenster. Welche Durchmesser, Abstände und Kombinationen akzeptiert werden, muss die Anwendung nach einem Vergleich mit unabhängigen Aufnahmen festlegen. Kalibrierung und Typprüfung sind zwei verschiedene Verwendungen desselben Bildbefunds. Für eine Typprüfung kann die Software-Tip-ID den erwarteten Tip angeben, die beobachtete Geometrie kommt aus der Kamera.

## Visuelles Homing

Ab 2.6.5 prüft OpenPnP beim eingerichteten visuellen Homing die Datum-Marke FID1 mit `datum-feedback-20261204-144342`. Das Java-Modul schneidet 1024 × 1024 Originalpixel um die erwartete Position aus, verkleinert sie auf 448 × 448 und akzeptiert einen Treffer nur im 88-Pixel-Suchfenster. Zusätzlich gilt der konfigurierte Maschinen-Suchradius. Die Eckkanäle werden in der Offline-Geometrieprüfung ausgewertet. Für die Homing-Korrektur ist allein die erkannte FID1 maßgeblich.

Für den beaufsichtigten Test die vorhandene Homing-Konfiguration verwenden und den normalen Homing-Befehl starten. Im OpenPnP-Log bestätigt `ONNX visual homing: datum-feedback-20261204-144342 accepted FID1` den Modellpfad. Bei einer Ablehnung bricht das visuelle Homing standardmäßig ab und schreibt das Bild unter `homing-diagnostics`. Der konfigurierte klassische Rückfall ist über `-Dopenpnp.vision.onnxHomingFallback=true` ausdrücklich aktivierbar. Maschinen mit anderen Homing-Marken können mit `-Dopenpnp.vision.onnxHoming=false` die klassische visuelle Erkennung wählen.

Das Modell ist unter `org/openpnp/vision/alternative/datum-homing.onnx` im Programm enthalten. SHA-256 `e18b690f289f75ec8b4ca39727a83551ee24437e5deb0a81aa37b377f80ff67e`.

### Top-Kamera-Kalibrierung mit Datum FID1

Der Assistent verwendet das ONNX-Modell zur Messung von FID1 auf beiden Datum-PCBs. Wähle **Preview Datum FID1** für die primäre Marke und **Preview secondary Datum FID1** für das um 180° gedrehte Board auf der tieferen Ebene. Die Vorschau zeigt den erkannten Mittelpunkt ohne Fahrt. **Accept** verwendet dasselbe Modell für den Messlauf. Ist eine gültige erweiterte Kamera-Kalibrierung aktiv, erfasst **Accept** die neue XY-Position mit dem vorhandenen Maßstab an der jeweiligen Z-Ebene.

**Advanced camera Top calibration** verwendet den Detektor während der Messung an beiden Höhen. Auch das Anlernen des visuellen Homings, Offsets zusätzlicher Capture-Kameras anhand der Primärmarke sowie die auf FID1 beruhende XY-Spiel- und Genauigkeitskalibrierung verwenden diese Erkennung. Die separate Z-Tastung und die Erkennung von Düsen und Testobjekten behalten ihre eigenen Messverfahren.

Der ONNX-Pfad prüft FID1 im Suchfenster. Er verwendet keinen eingegebenen Pixeldurchmesser. Der geometrische Nominaldurchmesser der vorhandenen Marke beträgt 1 mm. In der niedrigeren Top-Kamera-Auflösung wird der Bildausschnitt auf den Trainingsmaßstab gebracht. Für die tiefere Ebene kann das Modell bei starkem Farbstich zusätzlich den Graustufenausschnitt prüfen. Maschinen mit anderen Kalibriermarken können über `-Dopenpnp.vision.datumCalibration=false` die klassische Kalibrierung auswählen.

### Fiduzialpositionen nach einer XY-Verschiebung neu einlernen

Wenn Höhe und Kameraaufbau gleich geblieben sind, die XY-Positionen unter **Machine Setup → Heads → ReferenceHead H1 → Configuration** aktualisieren. Dazu **Homing Method** vorübergehend auf **None** stellen, **Apply** klicken und die Maschine per Endschalter referenzieren. Top jeweils auf den Mittelpunkt des kleinen Kupferpunkts zentrieren. Die angezeigten Kamera-X/Y-Werte unter **Locations → Homing Fiducial** und für die versetzten Kalibriermarken unter **Calibration Rig → Primary Fiducial** bzw. **Secondary Fiducial** eintragen. Sind Homing und Primary dieselbe physische Marke, verwenden beide dieselben X/Y-Werte. Die vorhandenen Z-Werte, Durchmesser und Kameraparameter bei reiner XY-Verschiebung beibehalten.

Anschließend **ResetToFiducialLocation** wieder aktivieren, **Apply** klicken und **Visual Test** ausführen. Der Test fährt die Marke an und prüft die Erkennung ohne Änderung des Koordinatenursprungs. Nach erfolgreicher Prüfung **File → Save Configuration** wählen und normal homen.

### Trainingsbilder für wechselndes Homing-Ringlicht

1. Nach erfolgreichem Homing mit der Top-Kamera auf die Datum-Marke fahren. Auflösung, Bildtransformation, Belichtung, Verstärkung und Weißabgleich festhalten. Der Bildausschnitt muss die Homing-Marke mit sichtbaren Details zeigen.
2. **15-Compact-Fiduzial-Aufnahmen** schaltet **Top Ring Light** auf warm, neutral und kalt und nimmt bei jeder Farbe dieselbe Positionsliste auf. Die Standard-Serie fährt bis 10 mm um die Marke und schreibt 225 Original-PNGs im Ordner `fiducial-capture-…` unter der OpenPnP-Konfiguration. Jeder Eintrag enthält Lichtprofil, Ringlichtbefehl und Positionsindex. Das Skript stellt den ursprünglichen Aktorbefehl auch im Fehlerfall wieder her. Bei aktivierter Maschine und intakter Verbindung stellt es auch den vorherigen Ein/Aus-Zustand wieder her. Bei einer vollständig abgedeckten Marke den Lauf als negative Sitzung kennzeichnen.
3. Mit mehreren unabhängigen Sitzungen pro Lichtprofil arbeiten. Sichtbare Marken, abgedeckte Marken und ähnliche Konturen als getrennte Fälle prüfen. Ganze Sitzungen für die Auswertung zurückhalten. Das Training kann die realen Lichtprofile durch moderate Änderungen einzelner Farbkanäle, der Helligkeit und des Kontrasts ergänzen.
4. Bei sichtbaren Marken die Annahmerate und den Mittelpunktfehler je Lichtprofil ausweisen. Bei abgedeckten Marken und Verwechslungsfällen falsche Annahmen zählen. Zusätzlich einen Test mit einem ausgelassenen Lichtprofil durchführen. Im Maschinenlauf Modelltreffer und Rückfall auf den bisherigen Detektor getrennt protokollieren.

## Bohrung prüfen und Rundlauf kalibrieren

Die Seite **Kalibrierung** des montierten Tips enthält **Saugbohrung und Fokus**. Für eine nackte Düse den in der Maschine eingerichteten Stand-in wählen und die gewünschte Düse in der Maschinensteuerung auswählen. Die Tip-Auswahl gibt dem Detektor den erwarteten Durchmesserbereich. Sie ist keine bildbasierte Identitätsprüfung.

1. Maschine homen, beide Düsen ohne Bauteil lassen und die Tip-Montage prüfen. Für den beaufsichtigten ersten Lauf die automatische Nachkalibrierung auf **Manuell** stellen.
2. Untere und obere absolute Z-Grenze an der Bottom-Kamera eintragen. Das Intervall muss 2 bis 10 mm breit sein und für **beide** gekoppelten Düsen über den gesamten Weg geprüft sein. Bei N045 ist Z 5 bis 7 mm aus der vorhandenen Feinreihe ein Startpunkt für die eigene Maschine, sofern der Bereich für die aktuelle Montage frei ist. Der Autofokus prüft zunächst grob in 1-mm-Schritten und um das Maximum in 0,25-mm-Schritten. Er verwirft schwache oder flache Kurven und Maxima am Intervallrand.
3. **Bohrung prüfen** starten. OpenPnP zeigt die gefundene Z-Höhe, den Bohrungsmittelpunkt und den Durchmesser an und fährt auf Safe Z zurück. Mittelpunkt und Durchmesser sind Pixelwerte im aufgenommenen Kamerabild. Diese Prüfung speichert keine Kompensation.
4. **Bohrungsautofokus für Rundlauf verwenden** aktivieren und den regulären **Kalibrieren**-Knopf verwenden. OpenPnP hält XY und das automatisch gewählte Z während der Winkelmessung fest. Die gespeicherte Rundlaufkompensation und der Drehmodus-Offset werden bei der Zieltransformation unterdrückt. Das Ergebnis wird nach einer vollständigen Messreihe und der Rückfahrt auf Safe Z gespeichert. Eine unklare Winkelaufnahme bricht die Messung ab und die bisherige Kompensation bleibt gültig.

Die Option wird pro Tip gesetzt. Bohrungsmessung, Autofokus, Rundlauf und die optionale Kalibrierung von Helligkeit und Schlüsselfarbe verwenden Java. Die Hintergrundkalibrierung maskiert den Tip, glättet das Bild und wertet die HSV-Kanäle aus. Das Speicherformat der Schwellenwerte bleibt gleich. Die Kamerabildaufbereitung und die separate Kamerakalibrierung nutzen weiterhin die bisherigen OpenPnP-Pfade. ONNX ist für die Bauteilerkennung in Bottom Vision vorgesehen.

Vor dem Rundlauf muss die Bottom-Kamera ein Bild liefern, in dem eine X-Bewegung der Maschine horizontal und eine Y-Bewegung vertikal abgebildet wird. Die Skalierung muss zur gewählten Fokus-Z-Höhe passen. Wenn die fortgeschrittene Kalibrierung die alten Bildtransformationen überschreibt und dabei deaktiviert oder ungültig ist, bricht OpenPnP die Rundlaufmessung vor der ersten Bewegung ab. Die Prüfung in Pixeln bleibt verfügbar.

Eine Meldung mit Fokus-Z, Mittelpunkt und Durchmesser gehört zur Prüfung eines einzelnen Winkels. Nach einer erfolgreichen Rundlaufmessung schreibt OpenPnP `Bore runout calibration stored` mit der Anzahl der Messwinkel und der Kalibrierungsinformation ins Log. Der Kalibrierungsstatus im Dialog zeigt die gespeicherte Kompensation an.

### Gemeinsame Arbeitshöhe und Maßstab der Bottom-Kamera messen

In **Machine Setup → Cameras → Bottom → General Configuration → Units Per Pixel** auf **Arbeitshöhe und Maßstab der Bottom-Kamera messen** klicken. Die Funktion verwendet klassische Bildtransformationen und den 2D-Maßstab. Der Menüeintrag unter **Scripts → Vision** ist eine Verknüpfung zu diesem Dialog. N045 auf N1 und N2 von Hand montieren, beide Düsen ohne Bauteil lassen und die Maschine homen. Den freigegebenen absoluten Z-Bereich in mm eingeben, beispielsweise `5;7`. Vor dem Start den gesamten Weg zur Bottom-Kamera einschließlich der gekoppelten Z-Achsen und des XY-Bereichs von ±0,5 mm an allen möglichen Messhöhen bestätigen.

OpenPnP misst die Bohrungsschärfe nacheinander für beide Düsen in 0,25-mm-Schritten. Es wählt eine gemeinsame Ebene, an der der schwächere der beiden relativ zum eigenen Maximum bewerteten Schärfewerte am besten ist. Beide Werte müssen dort mindestens 95 % ihres jeweiligen Maximums erreichen. Bei einem schwachen Fokus, einem Maximum am Rand oder fehlender gemeinsamer Schärfezone bleibt die Konfiguration erhalten.

An der gemeinsamen Höhe misst OpenPnP für beide Düsen die Bohrungsverschiebung bei ±0,5 mm in X und Y, prüft die Achsen und fährt auf Safe Z zurück. Die beiden Maßstabsmessungen müssen auf X und Y jeweils innerhalb von 5 % übereinstimmen. Nach **Ja** speichert OpenPnP ihre Mittelwerte unter **Units Per Pixel** und die gemeinsame Höhe unter **Default Working Plane**. Die beiden einzelnen Fokus-Z-Werte stehen im Log. Der Rundlauf wird weiter separat pro Düse und Tip kalibriert.

### Düsen über der Bottom-Kamera zentrieren

Nach der Messung von Arbeitshöhe und Maßstab **Machine Setup → Heads → Nozzles → N1 → Offset Wizard → XY-Versatz zur Bottom-Kamera messen** öffnen. Einen leeren N045 auf dieser Düse von Hand montieren. Die Bottom-Kamera anfahren und die Drehung über den gesamten Weg für beide gekoppelten Düsen freigeben. OpenPnP berechnet den XY-Versatz aus sechs gleichmäßig verteilten Winkeln auf der gespeicherten Arbeitshöhe und zieht die Düsen anschließend auf Safe Z zurück. Das Ergebnis bestätigen und für N2 wiederholen.

Die Korrektur wird je Düse und Kamera gespeichert. Das Anfahren der Kameramitte und die Bauteilerkennung verwenden sie. Kopf-Offsets und das Drehen mit Rundlaufkompensation behalten ihre eigene Kalibrierung. Bei einem älteren Rundlaufmodell, das den statischen Versatz bereits in die Düsenbewegung einrechnet, verwendet OpenPnP diese vorhandene Korrektur und vermeidet eine Doppelkorrektur.

### Initiale und erweiterte Bottom-Kamera-Kalibrierung

In **Issues & Solutions → Determine the up-looking camera … position and initial calibration** ein leeres Tip auf der angegebenen Düse über die Kameramitte fahren. **Preview nozzle bore** markiert die Saugluftbohrung und zeigt ihren gemessenen Durchmesser in Pixeln. **Accept** verwendet diese Kontur bei den X/Y-Messfahrten und mittelt die Zentren aus mehreren Düsenwinkeln. Die Option **Use Auto-Focus** bewertet dieselbe Bohrung beim Z-Scan.

**Advanced camera Bottom calibration** prüft die Bohrung auf jeder Kalibrierhöhe und bestimmt den Pixeldurchmesser aus dem Kamerabild. Bei manueller Ausführung zeigt OpenPnP vor den Messfahrten die erkannte Bohrung an. Der Kalibrierablauf verfolgt die Bohrung in der Nähe der erwarteten Bildposition und mittelt die Messungen bei 0° und 180°. Fehlende Messpunkte werden verworfen. Bei zu vielen Fehldetektionen wird die Kalibrierung abgebrochen.

### Offline-Abnahme

Verglichen wurden 42 Kamerabilder bei Z 4, 6 und 8 mm mit beiden Düsen und den Profilen N045, N08, N14, N24, N40, N75 und nackter Düse. Java fand alle 42 Bohrungen. Gegenüber dem bisherigen OpenCV-Kantendetektor betrug die Abweichung des Mittelpunkts im Median 0,32 px und maximal 3,54 px. 37 Bilder lagen innerhalb von 1 px. Die größten Differenzen betrafen N75 und die nackte Düse auf N2. Die Vergleichsbilder zeigen keine vollständigen Drehungen und der bisherige Detektor ist eine Vergleichsmessung. In der separaten N045-Feinreihe mit 54 Bildern lag der höchste Median des Java-Schärfewerts auf beiden Düsen bei Z 6,00 mm. Auf N1 lagen Z 6,00 und 6,25 mm nahezu gleichauf.

Der automatisierte Test verwendet einen simulierten Treiber mit gekoppelten Z-Achsen und einem definierten Rundlauf. Er prüft Autofokus, Winkelmessung, die unveränderte Kompensation bei einer reinen Prüfung sowie den Abbruch mit Rückkehr auf Safe Z bei einem unbrauchbaren Bild. Der erste beaufsichtigte Lauf an der Maschine beginnt mit N045. Er dient der Prüfung der tatsächlich erreichbaren Z-Höhe, der Bildqualität beim Drehen und der Wiederholbarkeit der Rundlaufwerte.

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
