# Fotos für die Rundlaufmessung

`Collect_Nozzle_Runout.js` erfasst N1 und N2 nacheinander über der Bottom-Kamera. Während der Aufnahme jeder Düse bleiben XY und die automatisch gefundene Prüf-Z-Höhe konstant. Montiere auf beiden Düsen dieselbe Tip-Bauform von Hand oder lass beide Werkzeugaufnahmen nackt. Pro Düse gibt es zwei Durchgänge mit je 13 Positionen im 30°-Raster einschließlich beider Endpunkte. Der erste fährt 360° vorwärts, der zweite denselben Bereich zurück. Das letzte Bild jeder Düse wird am exakten Startwinkel aufgenommen. Ein gemeinsamer Lauf enthält 52 Bilder. Der Wendepunkt ist in beiden Durchgängen enthalten.

## Beaufsichtigter Start

1. Starte in OpenPnP **Scripts → Vision → Collect_Nozzle_Runout**. Für eine manuelle Installation kopiere [Collect_Nozzle_Runout.js](../src/main/resources/scripts/Vision/Collect_Nozzle_Runout.js) in `%USERPROFILE%\.openpnp2\scripts\Vision\`.
2. Aktiviere und home die Maschine wie gewohnt, überprüfe beide Düsen physisch auf Bauteile. Für die nackte Werkzeugaufnahme verwende das Label `bare`.
3. Gib nur das gemeinsame Tip-Label ein, etwa `N24` oder `bare`. Prüfe vor der Bestätigung den freien Anfahrweg, den gesamten Suchbereich von **Z 1 bis 10 mm** für beide gegenläufig gekoppelten Düsen sowie die C-Drehung einschließlich Kabeln. Die im Dialog genannten C-Endpunkte gelten für beide Richtungen.
4. Überwache den Lauf. Bei einem Fehler endet er am letzten erreichten Zustand. Prüfe die Maschine vor weiteren Bewegungen. Halte zum sofortigen Stoppen die reguläre Maschinenabschaltung bereit.

Vor der ersten Bewegung prüft das Skript für beide Düsen alle Fotopositionen und die Position über der Kamera auf Safe Z. Das Skript verlangt eine abgebildete C-Steuerungsachse ohne Wrap-Around. Wenn die konfigurierten Winkelgrenzen weniger als 360° erlauben, bricht es vor der Bewegung ab. Die Anfahrt nutzt die Safe-Z-Funktion des gesamten Kopfes. Vor der XY-Anfahrt müssen beide Düsen in ihren Safe-Z-Bereichen liegen. Nach jeder Serie hebt das Skript am Startwinkel wieder auf Safe Z an. Die mechanische Freigängigkeit gegenüber Kamera, Werkzeugen und Kabeln muss vor Ort geprüft werden.

## Autofokus

Am Startwinkel jeder Düse sucht das Skript die Saugbohrung mit einer Java-Bildauswertung ohne OpenCV und bewertet die Schärfe des Helligkeitsübergangs entlang ihrer Ellipse. Die Tip-Bezeichnung bestimmt das Suchfenster für den Bohrungsdurchmesser. Es prüft zunächst Z 1–10 mm in 1-mm-Schritten, danach die Umgebung des besten Messpunkts in 0,25-mm-Schritten. Pro Höhe mittelt es die Schärfewertung aus zwei Aufnahmen. Das Skript wählt den besten gemessenen Punkt für die gesamte Winkelserie dieser Düse und ändert Z während der Rundlaufmessung nicht. Ein schwacher oder flacher Schärfeverlauf sowie ein Maximum am Rand des Suchbereichs führen zum Abbruch. Wenn die Bohrung in einem Bild nicht zuverlässig gefunden wird, zählt seine Höhe nur mit zwei gültigen Aufnahmen für die Fokuswahl. Die Methode setzt die ursprüngliche Auflösung der Bottom-Kamera voraus. Bei einem älteren OpenPnP-Build lädt das Skript den Detektor aus `%USERPROFILE%\.openpnp2\vision-tools\nozzle-bore-focus-java.jar`; im aktuellen Quellstand ist er Teil der Anwendung.

`session.json` enthält pro Düse die geprüften Höhen, ihre Schärfewerte und die gewählte Höhe `focus_z_mm`. Die 52 gespeicherten PNGs gehören zur Rundlaufmessung. Die Fokusproben werden als Messwerte protokolliert.

## Kompensation und Auswertung

Normale `ReferenceNozzle.moveTo`-Aufrufe rechnen vorhandene Rundlaufkompensation in XY und einen aktiven Rotation-Mode-Offset in C ein. OpenPnP blendet bei der eingebauten Neukalibrierung den Werkzeug-Kameraoffset aus und setzt dabei Kalibrierdaten zurück. Das Aufnahmeskript verwendet ebenfalls die gemeinsame Kameramitte. Für jede Prüfposition erzeugt es die Achskoordinaten über `SuppressDynamicCompensation` und übergibt sie direkt an den OpenPnP-Bewegungsplaner. So bleiben die statischen Maschinentransformationen wirksam. Die Kalibrierung, der C-Offset und die Werkzeugwechsel-Konfiguration bleiben gespeichert.

Unter `%USERPROFILE%\.openpnp2\vision-data\runout-<ID>\` liegen die verlustfreien PNGs in der vollständigen Auflösung des gelieferten Kamerabilds, `session.json` und `frames.jsonl`. Die Kamera kann bereits ihre üblichen Bildtransformationen anwenden. `commanded_mm_deg` und `reported_mm_deg` verwenden dieselbe Koordinatenbasis ohne dynamische Düsenkompensation. `reported_openpnp_tool_mm_deg` zeigt zusätzlich die normale kompensierte Werkzeugposition. Gewünschte und gemeldete Achskoordinaten stehen je Bild separat zur Verfügung. Die gemeldeten Positionen stammen aus OpenPnP und sind keine unabhängigen Messungen der mechanischen Lage.

Prüfe zuerst den Sitzungsstatus `completed` und 52 PNGs im gemeinsamen Ordner. `session.json` enthält den Winkelbereich und Bildzähler je Düse. Gruppiere `frames.jsonl` nach `nozzle_id` und prüfe pro Gruppe 26 Bilder sowie konstante X/Y/Z-Achswerte. Der letzte Datensatz jeder Gruppe muss `returned_to_start=true` und dieselben gemeldeten Achskoordinaten wie der erste haben. Öffne anschließend die PNGs mit `ImageRead` und `DetectNozzleEdge` wie in der [Düsenprüfung](NOZZLE-INSPECTION.md) beschrieben. Verwende für die gewählte Höhe und Kontur dasselbe Suchfenster für alle Winkel. Vergleiche die gemessene Kreismitte bei gleichen Winkeln zwischen Hin- und Rückfahrt und die Mitte des letzten Bilds mit der des ersten. Daraus lassen sich richtungsabhängige Abweichungen und Rückkehrfehler von der winkelabhängigen Bewegung der Kontur unterscheiden. Millimeterwerte benötigen eine geprüfte Skalierung an der Messebene.

Der Offline-Test verwendet die OpenPnP-Testmaschine mit NullDriver und simulierter Kamera. Er prüft die Ablehnung eines eingeschränkten C-Bereichs, zwei unterschiedliche Fokuslagen zwischen den groben Rasterpunkten, die Aufnahmen trotz vorhandener Testkompensation, die Rückkehr zum Startwinkel und die Rückfahrt auf Safe Z bei gegenläufig gekoppelten Düsen. Im Rückvergleich mit je einem vorhandenen N045-Bild je Höhe und Düse lag das Maximum auf beiden Düsen bei Z 6 mm. Der Autofokus mit Bohrungserkennung ist an der Maschine noch zu prüfen.


## Z-Reihen zur Überprüfung des Autofokus aufnehmen

1. Montiere auf N1 und N2 dieselbe Tip-Bauform von Hand. Beide Düsen bleiben ohne Bauteil. Prüfe den freien Bereich für beide gekoppelten Z-Achsen.
2. Starte unter **Scripts → Vision** das Skript **Collect_Focus_Series** und gib die Tip-Bezeichnung ein. Das Skript hält XY und C je Düse fest und speichert auf jeder Höhe Z 1–10 mm drei Bilder. Eine Reihe umfasst 60 PNGs. Der Ordner `%USERPROFILE%\.openpnp2\vision-data\focus-<Tip>-<ID>\` wird am Ende angezeigt. Für nackte Werkzeugaufnahmen lautet das Label `bare`.
3. Starte **Review_Focus_Series** und wähle den Aufnahmeordner. Vergleiche die vergrößerte Bildmitte bei den verschiedenen Z-Höhen. Wähle je Düse ein Bild mit möglichst klarer Saugbohrung oder **Unsicher**. Die Auswahl wird separat in `focus-reference.json` gespeichert. Sie kann später wiederholt werden.
4. Wiederhole die Aufnahme für die verfügbaren Tips. Eine weitere Reihe nach erneutem Montieren oder bei anderer üblicher Beleuchtung ist für die Prüfung besonders wertvoll. Lass die Ordner mit allen Originalbildern und Metadaten zusammen.


### Feinauflösung und Inkling-Vergleich

Für eine Feinreihe in `Collect_Focus_Series` den Tip und die Grenzen eingeben. `N045;5;7` nimmt von Z 5 bis 7 mm einschließlich beider Grenzen in 0,25-mm-Schritten auf. Das sind 54 PNGs. Alle Zielhöhen bleiben im bereits verwendeten Bereich von 1 bis 10 mm.

Auf dem Mac kann `inkling_focus.py` einen lokal verfügbaren Aufnahmeordner mit laufendem oMLX auswerten. Das Skript zeigt dem Modell vergrößerte Bildausschnitte in gemischter Reihenfolge mit Buchstaben und ohne Höhenangaben. Es speichert die Vorschläge und Unsicherheit pro Düse und Wiederholung getrennt von der manuellen Referenz.

```sh
python3 vision-service/scripts/nozzle/inkling_focus.py /pfad/zur/focus-N045-Sitzung --out dist/inkling-n045
```

Der erste Blindvergleich nutzte zwei der drei Wiederholungen pro Düse aus der N045-Grobreihe. Inkling setzte Z 6 mm in allen vier Vergleichen auf Platz eins und markierte einen davon als unsicher. Die manuelle Bewertung wählte ebenfalls auf beiden Düsen Z 6 mm. Ob Inkling Viertelmillimeter zuverlässig unterscheiden kann, muss die Feinreihe zeigen.
