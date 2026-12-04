# Aufnahme und Training mit echten Maschinendaten

## 1. Leere Werkzeuge aufnehmen

Zuerst beide nackten Werkzeugaufnahmen mit `Collect_Empty_Nozzles` fotografieren. Danach werden Tips ausschließlich von Hand montiert. `Collect_Manual_Tips` nimmt N1 und N2 nacheinander auf. Auf beiden Seiten wird dieselbe Tip-Bauform von Hand montiert und ihre Bezeichnung einmal eingegeben; der Bediener koordiniert das Umrüsten und startet das gemeinsame Skript.

Je Düse und Zustand werden neun XY-Positionen angefahren. Pro XY-Position folgen ohne Zwischenfahrt nacheinander die absoluten Z-Höhen 1 bis 10 mm. Das ergibt 90 Bilder pro Werkzeugzustand, für beide nackten Düsen zusammen 180. Die Bedienung beschreibt [EMPTY-NOZZLE-CAPTURE.md](EMPTY-NOZZLE-CAPTURE.md).

Die übergebene Konfiguration enthält zwölf Tips, sechs je Düse. Die Changer-Zuordnung wird nach dem Fehlwechsel manuell neu eingelernt; die Aufnahmeskripte verwenden und verändern sie nicht. Die tatsächliche Tip-Bezeichnung wird vom Bediener eingegeben. Der gemeldete Software-Tip bleibt getrennte Metainformation. N1/N2-Z sind gegenläufig gekoppelt; beide Werkzeuge müssen im Aufnahmebereich frei bleiben.

Links/rechts werden **nicht** als zu unterscheidende Klassen trainiert. Sie sind zwei Herkunftsangaben innerhalb derselben Aufgabe. Tip-ID, XYZC, Zeit und Aufnahmesitzung bleiben Metadaten. Beide Zustände `bare_nozzle` und `empty_tip` haben `part_present=false`. Maschinenzustand und Bedienerbestätigung sind noch kein Beweis für das tatsächliche Bild; die ersten Aufnahmen jedes Werkzeugwechsels prüfen.

Die synthetischen Modelle bleiben als Software-Testfixtures erhalten. Die leeren Fotos liefern Negativbeispiele. Für das Training von Anwesenheit und Pose brauchen wir zusätzlich geprüfte Aufnahmen mit tatsächlich gehaltenen Bauteilen.

## SOIC-8-Pilot direkt an der Bottom-Kamera

1. Im Maschinenpanel die Düse auswählen. Den tatsächlich verwendeten Tip montieren und die Düse mit der normalen Maschinensteuerung in eine geprüfte Bildposition über der Bottom-Kamera bringen. Das Bild und den freien Bereich für beide gekoppelten Z-Achsen kontrollieren.
2. **Scripts → Vision → Capture_SOIC8_Pilot** öffnen. Eine Serien-ID wie `pilot-01` und den tatsächlich montierten Tip eingeben. Für einen leeren Tip bleibt die Exemplar-ID frei. Für ein von Hand bestätigtes, gehaltenes SOIC-8 die physische Exemplar-ID eingeben, etwa `SOIC8-001`. Dieselbe physische Baugruppe behält ihre ID über mehrere Picks.
3. Pro Start entsteht genau ein unverändertes PNG mit Metadaten unter `%USERPROFILE%\.openpnp2\vision-data\soic8-<Serien-ID>\`. Die Serien-ID für zusammengehörende Leer- und Bauteilbilder im gleichen Kamera-Setup wiederverwenden. Auflösung, Bildtransformation und bei der Capture-Kamera die eingestellte Belichtung und Verstärkung werden abgeglichen. Die Beleuchtung zwischen den Zuständen gleich lassen.
4. Für unterschiedliche Posen und unabhängige Picks die Maschine zwischen den Aufnahmen selbst bedienen. Das Skript zeichnet die gemeldete XYZC-Pose auf und schaltet das konfigurierte Kameralicht für die Aufnahme. Pumpe, Toolchanger und Achsen werden über die normale Maschinenbedienung gesteuert. Die Bilder visuell prüfen. Die Pose des Bauteils wird anschließend im Bottom-Bild beschriftet.

## 2. Bauteile mit Top und Bottom erfassen

Die Komponentenliste kommt vom Bediener. Für jede Familie erfassen wir Abmessungen, Höhe, geeignete Tips, Symmetrie und mehrere physische Exemplare.

1. Düse an einer geprüften vorderen Ladeposition parken. Bediener wählt das tatsächliche Part und setzt es bei kontrolliertem Vakuum auf.
2. Bauteil auf einer eingemessenen freien Messfläche am Datum Board ablegen. Die Homing-Markierung selbst frei halten.
3. Mit der Top-Kamera tatsächliche Kontur, Mittelpunkt, Größe und Orientierung bestimmen und kontrollieren. Das Messverfahren braucht eine gültige Kalibrierung auf der Bauteilebene; Abmessungen mit Datenblatt oder Referenzmaß prüfen. [OpenCV-Kamerakalibrierung](https://docs.opencv.org/4.x/d9/d0c/group__calib3d.html).
4. Bauteil wieder aufnehmen und Bottom-Bilder über geprüfte XYZC-Positionen sammeln. Der erneute Pick kann Mittelpunkt und Winkel verändern: Die vorherige Top-Messung darf nicht ungeprüft als Bottom-Label gelten.

Vor dem Beschriften festlegen, ob die Pose Körper oder Anschlussflächen beschreibt. Mittelpunkt, gedrehtes Rechteck beziehungsweise Keypoints werden kontrollierte Bildlabels. Maschinen-XYZ sind Zusatzinformationen und keine unabhängige Pixel-Ground-Truth.

Bei Widerständen die 180-Grad-Symmetrie berücksichtigen. Ein von unten nicht sichtbares Pin-1-Merkmal bei SOIC-8 erlaubt ebenfalls keine visuell gesicherte eindeutige Orientierung. Solche Mehrdeutigkeiten explizit behandeln.

Dieser Bauteilablauf wird erst im nächsten Skript umgesetzt. Das aktuelle Skript steuert keine Pumpe und legt keine Komponenten ab.

## 3. Daten prüfen und trainieren

Erst Schärfe, Belichtung, Beschnitt, Maßstab, richtige Tips und Labels kontrollieren. Die gespeicherte Bottom-Konfiguration hat unterschiedliche X-/Y-Maßstäbe; diese vor metrischen Labels an den verwendeten Höhen mit einem Referenzobjekt prüfen. Insbesondere für 0402 muss die optische Auflösung ausreichen.

Training, Validierung und Test nach Aufnahmesitzung, Tag und physischem Exemplar trennen. Keine fast identischen Nachbarbilder desselben Sweeps auf Training und Test verteilen. Die Trennung erfolgt vor Augmentation; das finale Testset bleibt zurückgehalten. [Datensatztrennung](https://developers.google.com/machine-learning/crash-course/overfitting/dividing-datasets), [Datenleckage](https://scikit-learn.org/stable/common_pitfalls.html).

Zunächst Leerzustand/Bauteilanwesenheit prüfen. Mit den positiven Bauteilaufnahmen anschließend den Pose-Kopf am gemeinsamen Encoder trainieren; ein eingefrorener Encoder mit trainiertem Kopf ist der erste zu messende Ansatz. Auslieferung über den vorhandenen ONNX-Manifestvertrag.

Abnahme anhand falscher Freigaben leerer Düsen, Erkennungsrate, Mittelpunktfehler in Pixeln/mm, Größenfehler, symmetriebezogenem Winkelfehler und Laufzeit. Toleranzen aus den konkreten Parts und Bestückungsanforderungen ableiten. Erst unabhängige gespeicherte Bilder, dann einen beaufsichtigten Maschinenversuch auswerten.
