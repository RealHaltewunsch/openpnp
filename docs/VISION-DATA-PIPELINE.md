# Lokale Labels für OpenPnP Bottom Vision

Fotos, Katalog, Prüfliste und Training liegen auf Windows. oMLX führt Inkling auf dem Mac aus. Beide Rechner verwenden `127.0.0.1:8394`. Der bestehende SSH-Zugang transportiert die Bilder verschlüsselt vom Windows-Endpunkt zum Mac. Die Pipeline greift ausschließlich auf gespeicherte Dateien zu.

## Start auf dem Mac

Im OpenPnP-Repo mit oMLX 0.8.4 im Suchpfad starten.

```sh
./vision-service/scripts/start-inkling-mac.sh
```

Der vorhandene Checkpoint heißt `~/Documents/LocalAI/Inkling-2-Mini-oQ4e-mtp`. Falls ein anders benannter Ordner vorliegt, kann dessen Pfad als erstes Argument angegeben werden. Das Startskript nutzt ein eigenes oMLX-Profil unter `~/Documents/LocalAI/openpnp-inkling`. Es setzt für dieses Modell einen Kontext von 32.768 Tokens und maximal 512 Ausgabetokens. Der Server verarbeitet eine Bildanfrage gleichzeitig. Das reguläre Speicherprofil wies das 16,47-GiB-Modell beim ersten Bild mit HTTP 507 ab. Das Profil `aggressive` mit aktiver Speicherüberwachung und ohne SSD-Prefix-Cache funktionierte auf diesem 32-GB-Mac. Die Bilder im Pilot lagen unter der konfigurierten Kantenlänge von 2048 px. oMLX kann sie intern für den Vision-Encoder aufbereiten. Der Client beschränkt jede Antwort auf maximal 320 Tokens, davon bis zu 128 für das Denken. Die unten aufgeführten Pilotzeiten wurden mit 64 Denktokens gemessen. Das ist unabhängig vom Kontextlimit für den gesamten Request.

In einem zweiten Mac-Terminal den Tunnel starten und offen halten.

```sh
ssh -NT -o ExitOnForwardFailure=yes -o ServerAliveInterval=20 \
  -R 127.0.0.1:8394:127.0.0.1:8394 windows-pc
```

## Probe auf Windows

Die Kopie des Werkzeugs und der erste Lauf liegen in `C:\Users\Julius\openpnp-vision-lab`. Die Anleitung nutzt das vorhandene Python 3.12 aus `lumen-vision` mit Pillow. Training braucht zusätzlich NumPy und ONNX Runtime. Aus dem Mac-Repo lassen sich die Module mit folgendem Befehl aktualisieren.

```sh
scp -r vision-service/vision_data vision-service/vision_service windows-pc:openpnp-vision-lab/
```

Die Befehle in Windows PowerShell legen die Dateien für einen weiteren Pilot unter `next` an.

```powershell
Set-Location "$env:USERPROFILE\openpnp-vision-lab"
$py = "$env:USERPROFILE\lumen-vision\.venv\Scripts\python.exe"
$photos = "$env:USERPROFILE\.openpnp2\vision-data"
$version = 'mlx-community/Inkling-2-Mini-oQ4e-mtp@3eea042751cd296b7266628a8342c1749242e1fe; oMLX 0.8.4'
curl.exe --fail http://127.0.0.1:8394/v1/models

& $py -B -m vision_data scan --root $photos --output next/catalog.jsonl
& $py -B -m vision_data annotate --root $photos --catalog next/catalog.jsonl --output next/proposals.jsonl --per-group 1 --model-version $version
& $py -B -m vision_data review-report --root $photos --input next/proposals.jsonl --output next/review.html
Invoke-Item next/review.html
```

`scan` erfasst Pfad relativ zum Eingabeordner, SHA-256, Originalgröße und die unveränderten Metadaten aus `session.json` und `frames.jsonl`. Explizite Leerlabels brauchen übereinstimmende Angaben aus beiden Dateien. Die Software-Tip-ID sowie links/rechts bleiben Herkunft. Ein wiederholter `annotate`-Aufruf mit derselben Ausgabedatei, demselben Modell und denselben Parametern überspringt gespeicherte Vorschläge. Ein Fehler bei Übertragung oder Serverzugriff beendet den Aufruf und der Lauf lässt sich wiederholen. Unvollständige oder ungültige Antworten werden als `unclear` mit Fehlergrund gespeichert. Für einen bewussten neuen Modellversuch eine neue Ausgabedatei wählen. `--per-group 0` verarbeitet den gesamten Katalog. Im Pilot wurde ausschließlich die kleine Stichprobe annotiert.

### Prüfen und importieren

Nach der Bildprüfung je Entscheidung eine JSON-Zeile mit `image`, `sha256`, `reviewer` und `label_source` schreiben. `inkling` übernimmt den unveränderten Vorschlag, `operator` das explizite Bedienerlabel. `manual` und `imported` erwarten zusätzlich `label` mit `part_presence` und optional `pose`. Zulässige Anwesenheitswerte sind `present`, `absent` und `unclear`. Ein geprüftes Leerlabel sieht so aus.

```json
{"image":"session-a/000001.png","sha256":"SHA-256 aus dem Katalog","reviewer":"Prüfperson","label_source":"imported","label":{"part_presence":"absent","pose":null}}
```

Bei Positivbildern die physische `specimen_id` als global eindeutige ID mitgeben, falls sie in den Metadaten fehlt. Bei sicher messbarer Pose sind `center_px`, `size_px`, `angle_deg` und `ambiguity` erforderlich. Die Mitte und Seitenlängen verwenden das Originalbild, der Winkel läuft im Uhrzeigersinn ab der Bild-X-Achse. `pose: null` ist für Präsenzlabels ohne gesicherte Pose zulässig und bei leerer oder unklarer Aufnahme erforderlich. `--probe-tool` schreibt testweise die Position der Saugbohrung separat. `--reference-parts` dient der Geometrieprüfung an Fremdbildern und seine Vorschläge lassen sich nicht per `label_source: inkling` als Produktionslabels freigeben.

```powershell
& $py -B -m vision_data import-review --root $photos --catalog next/catalog.jsonl --decisions next/decisions.jsonl --proposals next/proposals.jsonl --output next/reviewed.jsonl
```

Für ausschließlich importierte oder manuelle Entscheidungen kann `--proposals` entfallen. `reviewed.jsonl` ist die gemeinsame Eingabe für das Training, unabhängig von der Quelle. Der Prüfpfad kontrolliert Foto und Hash und hält Prüfer, Zeitpunkt und Modellversion fest.

### Trainingsprüfung und erster Kopf

`splits.json` ordnet jede Aufnahmesitzung genau einem Split zu, zum Beispiel `{"session-a":"train","session-b":"validation","session-c":"test"}`. Dieselbe physische Baugruppe kann in mehreren Sitzungen vorkommen. Dann müssen ihre Sitzungen im selben Split liegen. Das Training kontrolliert Bildhashes und Exemplar-IDs über die Splits hinweg. Es überspringt geprüfte `unclear`-Labels. Für jeden Split müssen geprüfte positive und negative Bilder vorliegen.

```powershell
& $py -B -m vision_data train --root $photos --labels pilot/tuned-reviewed.jsonl --splits pilot/splits.json --check-only
& $py -B -m vision_data train --root $photos --labels pilot/tuned-reviewed.jsonl --splits pilot/splits.json --encoder-manifest encoder/manifest.json --output next/presence.npz
```

Der erste Kopf ist ein einfacher linearer Anwesenheitsklassifikator mit eingefrorenem DINOv3-Bildencoder. `scripts/export_data_encoder.py` exportiert lokale timm-Gewichte für ViT-S/16 oder ViT-B/16 mit `--backbone`, `--weights` und `--output`. Das Preprocessing verwendet RGB und 256 × 256 Eingangspixel mit der Normalisierung aus dem Backbone. Das Merkmal enthält den globalen Token und ein räumliches 4 × 4 Patch-Raster. Der Encoder benutzt dieselbe ONNX-Ladelogik und Bildvorverarbeitung wie der Vision Service. Der Pilot verwendet die bereits lokal vorhandenen ViT-B/16-Gewichte. In ONNX Runtime auf dem Mac wich der Export bei festem 256-Pixel-Testinput um maximal 0,000018 von PyTorch ab. Unter Windows lieferte derselbe Graph auf zwei Originalbildern gültige Merkmale der Form `[1, 13056]`. Das Paket liegt auf Windows unter `openpnp-vision-lab\encoder`.

Die derzeitige OpenPnP-Schnittstelle erwartet bei `DETECTED` eine vollständige Bauteilpose. Ein separat überprüfter Anwesenheitskopf ist deshalb ein Offline-Ergebnis. Für einen Dienstexport braucht es eine Poseausgabe samt Prüfung an unveränderten Originalbildern. Dafür fehlen repräsentative Positivaufnahmen der tatsächlichen OpenPnP-Bottom-Kamera, mehrere identifizierte physische Exemplare pro Bauform, visuell geprüfte Rechtecke mit einheitlichem Bezug auf Körper oder Anschlussflächen und gegebenenfalls Symmetrie- bzw. Pin-1-Labels. Für kleine Teile soll die Auflösung in Pixeln sichtbar ausreichen. Geprüfte Fehlsaugungen, verdeckte Konturen, unterschiedliche Höhen und Lichtzustände ergänzen die normalen Picks. Ein späterer Homing-Kopf kann denselben Encoder und eigene Labels für Fiduzial-Sichtbarkeit und Mittelpunkt verwenden.

## Pilot vom 2. Dezember 2026

- `vision-data` enthält 1.260 PNGs mit 1920 × 1080 aus sieben Sitzungen (nackte Düsen und sechs leere Tip-Bauformen). Die manuelle Bildprüfung umfasste je ein Bild pro Düse und Sitzung aus dem mittleren Bereich der Sweeps.
- Inkling erkannte im ersten Lauf 13 von 14 leeren Werkzeugen. Eine Antwort erreichte das Tokenlimit. Die Sichtprüfung bestätigte dafür das Bedienerlabel. Mit dem Limit von 64 Denktokens erkannte Inkling alle 14 leeren Werkzeuge und lieferte durchgehend `pose: null`. Die mediane Antwortzeit sank von 9,6 auf 6,1 Sekunden. Der zweite Prüflauf übernahm 13 Inkling-Vorschläge und ein separat erfasstes Importlabel.
- Der ältere LumenPnP-Replay lieferte sechs Fremdbilder mit Hash-gebundenen Originalpixel-Referenzen. Der separate Lokalisierungsprompt lieferte nach der Optimierung sechs vollständige Posen in median 4,5 statt 13,3 Sekunden. Der Abstand zur Referenzmitte lag bei 1,2–18,8 px. Die Größen und Winkel sind für automatische Labels unzureichend. Beim QFP lieferte Inkling 190 × 190 px für eine Referenzgröße von 273 × 273 px. Beim Steckverbinder lag das vorhergesagte Rechteck sichtbar quer zur sichtbaren Kontur. Die sichtbaren Anschlussflächen und die Gehäusekanten müssen beim Labeln einheitlich behandelt werden. Der produktive Prompt für tatsächlich gehaltene Teile lieferte auf den Fremdbildern im ersten Lauf fünfmal `unclear` und einmal `absent`. Diese externen Referenzen bleiben im Geometrievergleich.
- Die Windows-Ausgaben liegen in `openpnp-vision-lab\pilot`, darunter `tuned-review.html`, `tuned-proposals.jsonl`, `tuned-reviewed.jsonl` sowie `tuned-replay-review.html` und `replay-pixel-comparison.json`. Die lokale Kopie der Prüfberichte liegt auf dem Mac unter `~/Documents/PNPMachine/openpnp-vision-pilot`. Der Wiederanlauf übersprang alle 14 gespeicherten Vorschläge. Der Katalog inklusive aller Bildhashes und Metadaten war vor und nach dem Pilot identisch. Die Trainingsprüfung meldete 6/4/4 Negative und 0/0/0 Positive für Training, Validierung und Test. Es wurden keine Kopfgewichte erzeugt.
