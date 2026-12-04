# Training für das Datum-PCB

Der Pilot trainiert ein ONNX-Modell, das fünf Heatmaps für FID1 bis FID5 ausgibt. OpenPnP kann später die optische Mitte direkt aus FID1 bestimmen. Die anderen vier Marken bilden auf PCB-0004 REV00 ein Rechteck von 20 × 15 mm. Aus ihren Mittelpunkten berechnet man Translation, Drehung und Pixel/mm auf der PCB-Ebene. FID1 bietet bei freier Sicht einen zusätzlichen geometrischen Kontrollpunkt. Die KiCad-Positionen stehen im Labelskript. Die aufgedruckte Skala ist für eine separate Messung und Gegenprobe vorgesehen.

Der Pilot verwendet einen 1024 × 1024 px großen Ausschnitt um die aus der Aufnahmeposition erwartete PCB-Mitte. Das Modell verarbeitet den auf 448 × 448 verkleinerten RGB-Ausschnitt. FID1 bleibt bei abgedeckter Mitte ein Negativ-Label, auch wenn sich ihre Sollposition aus den Ecken berechnen lässt. Diese Sollposition darf später nicht als erkannte Homing-Marke behandelt werden.

## Daten auf dem Mac

Beide Windows-Originalserien wurden kopiert und anhand ihrer Manifeste auf Vollständigkeit geprüft. Je Lauf gibt es 225 PNGs, jeweils 75 unter warmem, neutralem und kaltem Ringlicht. `fiducial-capture-1796377973418` zeigt die freie Mitte, `fiducial-capture-1796379351872` die abgedeckte Mitte. Inkling bestätigt das für zwei neutrale Stichproben über das lokale oMLX. Die Pixelkoordinaten entstehen aus Bildregistrierung im Original-PNG, optischen Vorlagen und geometrischen Plausibilitätsprüfungen. Diese Labels sind automatisch erzeugte Kandidaten. Unklare Punkte werden beim Training maskiert.

`prepared/label-review.jpg` zeigt die Validierungspositionen und verworfene Kandidaten. Prüfe dort stichprobenartig, ob die Punkte auf den Kupfermitten liegen. `prepared/labels.jsonl` protokolliert Quelle, Wegpunkt, Licht, Bewertung und Bildkoordinaten. Alle Farben und Wiederholungen eines physischen Wegpunkts bleiben zusammen. Die fünf Validierungswegpunkte stammen aus denselben beiden Aufnahmesitzungen. Für eine Freigabe sind weitere unabhängige Sitzungen mit sichtbarer und abgedeckter Mitte nötig. Die neu aufgenommenen Serien zeigen dieselbe physische Platinenorientierung. Die Rotation wird im Training leicht variiert. Eine reale Drehänderung muss separat vermessen werden.

Der kombinierte Satz verwendet **alle 1.410 Bilder aus dem bisherigen Homing-Trainingssplit** (692 sichtbare, 718 abgedeckte Marken). Sie werden für denselben Eingabeausschnitt neu aufbereitet. FID1 übernimmt die vorhandenen Labels. Für die Ecken wurden die alten Vollbilder erneut ausgewertet. In 606 Bildern erfüllten die vier Eckmarken die optischen und geometrischen Kriterien. In 690 Fällen blieb die Zuordnung unklar, in 114 lag mindestens eine benötigte Bildregion zu nah am Rand oder außerhalb des Bildes. Die Eckkanäle dieser 804 Bilder werden maskiert. Der frühere historische Testblock bleibt ausgespart. Im neuen Split liegen 360 RGB-Bilder plus 1.410 historische Bilder im Training und 90 RGB-Bilder in der Validierung. Die beiden Datenquellen erhalten im Training im Mittel gleich viele Ziehungen.

## Inkling prüfen lassen und trainieren

Der Startbefehl lässt Inkling über das lokale oMLX auf `127.0.0.1:8000` die vorhandenen Labelkandidaten alter und neuer Bilder prüfen. Inkling sieht vergrößerte Ausschnitte aus dem Original und eine PCB-Übersicht. Die Prüfungen bestätigen eine sichtbare und zentrierte Marke, eine abgedeckte Mitte oder markieren die Stelle als unklar. Widersprüche zum vorhandenen Label und unklare Antworten maskieren nur die betroffene Marke. Vorher schon fehlende oder unklare Labels bleiben maskiert. Die Bildregistrierung liefert weiterhin die Pixelkoordinaten.

Auf dem Mac im Terminal ausführen.

```sh
datum_data=/Users/julius/Documents/PNPMachine/lumen-vision/data/datum-rgb
datum_python=/Users/julius/Documents/PNPMachine/lumen-vision/.venv/bin/python
datum_scripts=/Users/julius/openpnp/scripts/vision
"$datum_python" "$datum_scripts/supervise_datum.py" --labels "$datum_data/prepared/labels-training.jsonl" &&
"$datum_python" "$datum_scripts/train_datum.py" \
  --labels "$datum_data/prepared/labels-training-inkling.jsonl" \
  --output "$datum_data/runs/datum-pilot-$(date +%Y%m%d-%H%M%S)"
```

Der Supervisor nutzt den Schlüssel aus `OMLX_API_KEY` oder aus der lokalen oMLX-Konfiguration. Erfolgreiche Einzelprüfungen stehen in `labels-training-inkling-review.jsonl`. Derselbe Befehl setzt einen unterbrochenen Prüflauf anhand dieses Protokolls fort. Das geprüfte Manifest entsteht erst nach Abschluss. Bei Verbindungsfehlern oder fehlender Klassenabdeckung startet das Training nicht. Mit `--pilot` am Supervisor lassen sich vorab acht gemischte Stichproben mit getrennten Ausgabedateien prüfen.

Der Startbefehl nutzt standardmäßig Apple MPS und 30 Epochen. Die Ausgabe enthält `landmarks.pt`, `landmarks.onnx`, `settings.json` und `metrics.jsonl`. Die Validierungszahlen erfassen übersehene Marken, Fehlfreigaben bei abgedeckter Mitte, Positionsfehler sowie Abweichungen für Maßstab, Drehung und aus den Eckmarken abgeleitete Mitte. Die Zielwerte stammen in diesem Pilot aus den automatischen Bildlabels. Das Training schreibt ausschließlich in den Ergebnisordner.

Der aktuelle Homing-Detektor verwendet einen eigenen Ein-Punkt-Vertrag. Den neuen Export zuerst auf einem unabhängigen RGB-Testsplit prüfen und dann für eine Offline-Auswertung nach Windows kopieren. Für die spätere Integration den Maßstab anhand der PCB-Skala und die XY-Bewegung anhand einer zweiten unabhängigen Strecke prüfen. Nach erfolgreicher Übertragung die Mac-Rohkopien bei Bedarf löschen. Labels, Modell, Metriken und die Originale auf Windows behalten.

## Vorhandenen Export offline prüfen

```sh
datum_project=/Users/julius/Documents/PNPMachine/lumen-vision
datum_data="$datum_project/data/datum-rgb"
"$datum_project/.venv/bin/python" /Users/julius/openpnp/scripts/vision/evaluate_datum.py \
  --model "$datum_data/runs/datum-fid1-hard-peaks-20261204-142638/landmarks.onnx" \
  --labels "$datum_data/prepared/labels-training-inkling.jsonl" \
  --archive-project "$datum_project"
```

Der Decoder sucht jede Eckmarke in ihrem eigenen Quadranten. Maßstab, Drehung und Mittelpunkt aus der PCB-Geometrie werden nur bei vier gültigen Eckpunkten und plausibler Skalierung, Orientierung und Anpassung ausgegeben. Die Grenzen gelten für die aktuelle Top-Kamera und die erwartete Orientierung der Datum-PCB. FID1 hat ein eigenes Suchfenster um die Sollposition mit einem Radius von 88 Originalpixeln. Eine akzeptierte Eckgeometrie kann eine abgedeckte FID1 nicht freigeben. Der Benchmark arbeitet mit aufgezeichneten Bildern. Die beiden RGB-Sitzungen ersetzen keine Maschinenabnahme.

Für einen weiteren Trainingslauf können vorhandene Gewichte mit `--resume-weights Pfad/landmarks.pt` geladen werden. `--homing-peak-weight` aktiviert einen zusätzlichen Verlust für starke falsche FID1-Peaks. Beide Parameter lassen sich mit `--epochs` und `--learning-rate` kombinieren. Die aufgezeichneten Testbilder bleiben außerhalb des Trainings.

Für den geprüften zweiten Export wurden sechs Epochen mit Lernrate `0.00015` und Peak-Gewicht `0.045` trainiert. Im historischen Replay akzeptierte er 243/243 freie Marken, 0/243 abgedeckte Marken und 0/45 Fehlkandidaten. Der bisherige ONNX-Detektor erreichte 240/243, 0/243 und 0/45. Für akzeptierte Marken mit Positionsreferenz lag der Positionsfehler im 95. Perzentil bei 2,09 Originalpixeln (bisher 2,17). Die optische Nachmessung der sichtbaren Kupferkante im Originalbild reduzierte den Wert auf 2,00 Pixel. Sie verändert nur die Position bereits akzeptierter Marken. In der RGB-Validierung bestanden alle 63 Bilder mit vier Inkling-geprüften Ecklabels die Geometrieprüfung. Die p95-Abweichungen gegenüber den Labels betrugen 0,19 % in X und 0,60 % in Y sowie 0,21° beim Winkel.



## Weitertraining mit Inkling-Nachprüfung

```sh
/Users/julius/openpnp/scripts/vision/run_datum_feedback.sh
```

Der Befehl prüft alle nutzbaren Trainingsbilder mit dem zuletzt geprüften ONNX-Export. Er testet auch leicht verschobene Ausschnitte aus den Original-PNGs, um Abweichungen zwischen Sollposition und Bildlage zu prüfen. Aus den auffälligsten Fällen untersucht Inkling bis zu 120 Ausschnitte. Der Bericht unterscheidet verfehlte Marken, konkurrierende Peaks und Grenzfälle mit geringem Abstand zur Entscheidungsschwelle. Wenn Inkling das vorhandene Label bestätigt, erhält die betroffene Marke beim Weitertraining dreifaches Verlustgewicht. Widersprüche landen im Prüfprotokoll und werden für den betroffenen Ausschnitt maskiert. Bestätigte verschobene Ausschnitte kommen zusätzlich ins Training. Das ursprüngliche Labelmanifest bleibt erhalten.

Der Befehl trainiert standardmäßig zwölf weitere Epochen mit allen nutzbaren Trainingsbildern je Epoche. Für einen längeren Lauf lässt sich davor zum Beispiel `DATUM_EPOCHS=30` setzen. Danach bewertet er Ausgangs- und Folgemodell auf denselben unveränderten RGB-Validierungsbildern und dem historischen Testblock. Der Ergebnisordner enthält separate Replay-Berichte. Inkling-Prüfungen werden bei einem Neustart aus dem Protokoll wiederverwendet.

Für den frischen Abnahmetest zwei neue RGB-Sitzungen mit freier und abgedeckter FID1 im selben Kamerasetup erfassen. Das Labelskript `datum_training.py prepare` erzeugt daraus ein eigenes `labels.jsonl`. Dieses Manifest als einziges Argument an `run_datum_feedback.sh` übergeben. So bleiben die zusätzlichen Sitzungen vollständig außerhalb von Fehlersuche und Training. Der Befehl weist Sitzungen zurück, die im vorhandenen Trainings- oder Validierungsmanifest stehen.

## Labeldaten neu vorbereiten

```sh
data=/Users/julius/Documents/PNPMachine/lumen-vision/data/datum-rgb
/Users/julius/Documents/PNPMachine/lumen-vision/.venv/bin/python \
  /Users/julius/openpnp/scripts/vision/datum_training.py prepare \
  --visible "$data/fiducial-capture-1796377973418" \
  --covered "$data/fiducial-capture-1796379351872" \
  --output "$data/prepared"
```

Anschließend den historischen Trainingssplit zum RGB-Manifest hinzufügen.

```sh
old=/Users/julius/Documents/PNPMachine/lumen-vision/data/models/fiducial-supervisor-comparison/prepared/qwen-large
/Users/julius/Documents/PNPMachine/lumen-vision/.venv/bin/python \
  /Users/julius/openpnp/scripts/vision/datum_training.py add-history \
  --labels "$data/prepared/labels.jsonl" \
  --visible "$old/positive" --covered "$old/negative"
```

Zum Schluss die historischen Eckmarken ergänzen.

```sh
/Users/julius/Documents/PNPMachine/lumen-vision/.venv/bin/python \
  /Users/julius/openpnp/scripts/vision/datum_training.py history-geometry \
  --labels "$data/prepared/labels-combined.jsonl"
```
