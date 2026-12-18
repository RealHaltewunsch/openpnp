# OpenPnP – Arbeitsplan

## Rust-Port

Ziel ist ein vollständiger Windows-x64-Port in Rust mit MSI-Auslieferung und
**0 Java-Dateien im Branch**. Bestehende Maschinenkonfigurationen, Jobs und
Benutzerdaten müssen weiter funktionieren. Der Ausgangscommit hatte 795
Java-Dateien. Der aktuelle Stand hat 791 nach vier Löschungen ungenutzter
Klassen. Die ältere Funktionsschätzung unten misst diesen Abbau nicht.

### Nächste Schritte in dieser Reihenfolge

1. **Windows-Start und -Auslieferung auf Rust umstellen.**
   - `openpnp.bat` startet die Rust-Anwendung (Release/Debug-Build oder
     MSI-Installation via `HKCU\Software\OpenPnP\Rust\Installer`). Erledigt.
   - `scripts/build-windows.ps1` ist ein Kompatibilitäts-Shim, der
     `packaging/windows/build.ps1` (Rust-MSI via WiX 3) aufruft; CI und
     Release verwenden nur den neuen Weg. Erledigt.
   - Doku-Bereinigung: `docs/DINOv3-and-Packaging.md` §4.4 markiert die alten
     jpackage-Skripte als Legacy-Shims. Erledigt.
   - Löschprüfung alte Paketierung: `scripts/stage-windows-vision-service.ps1`
     und `scripts/test-windows-vision-service.ps1` liefern weiterhin die
     eingebettete CPython-Runtime, Wheel-Abhängigkeiten und Modelle für den
     alten Installer (`staging/app/vision-service`), werden aber von CI und
     Skripten nicht mehr aufgerufen. Der Rust-MSI bindet derzeit **keine**
     Vision-Runtime ein; der Dienst läuft nur aus dem Checkout via
     `vision-service/start-windows.ps1` mit System-Python. Die Löschung der
     alten Staging-Skripte bleibt daher offen, bis die Rust-Paketierung eine
     gleichwertige Vision-Bereitstellung nachweist.
   - Offen: MSVC-Abnahme unter Windows (Installation, Startmenü, CLI, Upgrade
     von einem früher ausgelieferten Paket, Deinstallation; Maschinenkonfiguration
     und Jobs behalten dieselben Hashes). Der GNU-Lebenszyklus ist geprüft
     (`openpnp-rust-check-1214-01`, 2.6.10 → 2.6.11 bestanden). Der Wechsel vom
     alten Windows-Paket ist offen. Der Windows-PC (`windows-pc`) hat WiX 3 unter
     `%USERPROFILE%\wix`, ein GNU-Devkit und die Rust-1.85-MSVC-Toolchain in
     `%USERPROFILE%\.rustup`, aber keinen MSVC-Linker (keine VS-Build-Tools).
2. **Produktiven Blade10-Bestückungsablauf in Rust abnehmen.** Den Vorabcheck
   für U1 mit unveränderter Maschinenkonfiguration wiederholen. DirectShow
   mit den gespeicherten Kamera-IDs und den Vision-Dienst mit produktiven
   Modellen prüfen. Die Compact-Abfragen `M3427 T1` und `M3427 T2` am
   Controller bestätigen. Danach bei freigegebenem Testaufbau den Ablauf
   vom Homing bis zur bestätigten Ablage samt Fehlerabbruch prüfen.
   `ReferencePnpJobProcessor.java` und die verwendeten Java-Feeder dürfen
   erst entfallen, wenn auch ihre übrigen unterstützten Abläufe ersetzt
   und ihre Aufrufer umgestellt sind. Die Abnahme eines Jobs allein reicht
   dafür nicht.
3. **Java nach Funktionsbereichen abbauen.** Für Controller, Feeder,
   Kamera/Vision, Maschineneinrichtung und Desktop jeweils die konkreten
   Java-Dateien mit Rust-Ersatz, verbleibenden Aufrufern und Prüfnachweis
   hier festhalten. Erste Kandidaten sind `GcodeDriver.java`,
   `GcodeAsyncDriver.java`, `ReferenceSlotAutoFeeder.java`,
   `SlotSchultzFeeder.java`, `OpenPnpCaptureCamera.java`,
   `ReferenceBottomVision.java` und `VisionServiceController.java`.
   Beim Entfernen die Java-Aufrufer, Registrierung und ersetzte Tests mit
   umstellen. Legacy-Klassennamen in gespeicherten XML-Dateien müssen
   weiterhin von Rust gelesen werden können.
4. **Java vollständig herauslösen und den Endstand prüfen.** Java-Einstiege
   wie `Main.java` und `MainFrame.java` sowie Maven und die alte
   Installer-Kette entfernen, sobald ihre restlichen Aufgaben abgedeckt
   sind. Abnahme erst bei leerer Ausgabe von `git ls-files '*.java'` und
   nachgewiesen JVM-freiem Windows-Build, Tests, Installation, Start und
   produktivem Bestückungsablauf.

**Nach jedem zusammenhängenden Arbeitspaket diese Liste aktualisieren.**
Pro Paket die tatsächlich entfernten Java-Dateien, die verbleibende Anzahl
aus `git ls-files '*.java'`, Commit, Prüfnachweis und den nächsten offenen
Schritt festhalten. Rust-Code ohne Java-Löschung als Portierung oder
Vorbereitung verbuchen, nicht als Java-Abbau. Tests bei Bedarf gebündelt
unter Windows ausführen. macOS und Linux liegen außerhalb dieses Port-Auftrags.

### Bisheriger Funktionsstand

| Bereich | Gewicht | Ausgangsstand | Aktuell | Geprüfter Stand und nächste Abnahme |
| --- | ---: | ---: | ---: | --- |
| Desktop | 15 | 4 | 7 | Offline-Planung und Kamera waren vorhanden. Live-Job und Safe-Z-Einrichtung sind angebunden. Ein vollständiger Bedienablauf mit Einrichtung, Kalibrierung und maschineller Fehlerbehebung fehlt noch. |
| CLI und Dateikompatibilität | 10 | 5 | 8 | Lesen, Import und Simulation waren vorhanden. Rust nutzt bestehende Konfigurationsordner, bearbeitet Jobs und führt sie aus. Weitere reale Maschinenkonfigurationen und gespeicherte Jobvarianten prüfen. |
| Maschinensteuerung | 15 | 3 | 8 | Aus einer Positionsabfrage wurde eine persistente Steuerung mit Bewegungsbestätigung, Sensoren und Safe-Z-XY-Jog. Früherer Controller-Test bestätigte Homing und XY. Erweiterte Fehlerfälle, Rückmeldungen und weitere Treiberkonfigurationen prüfen. |
| Jobausführung | 20 | 3 | 10 | Aus Vorschau und Simulation wurde ein Live-Pick-and-Place-Ablauf mit Vakuumprüfungen, Feedern, Rotationsmodi und Wiederherstellung bestätigter Platzierungen. Automatischer Düsenwechsel, weitere Feeder und ein produktiver Maschinenlauf fehlen. |
| Kamera und Vision | 15 | 4 | 6 | Auf die Einzelbildaufnahme, Kalibrierungsdaten und Inferenz folgten Live-Korrekturen für Sprossenlöcher und Bottom-Vision. Reale Abnahme, Beleuchtungssteuerung, Kalibrierabläufe und lose Teile bleiben offen. |
| Maschineneinrichtung | 10 | 1 | 5 | Rust kann roh homen, die Referenzmarke auf Safe Z anfahren, optisch messen und das XY-System korrigieren. Die kombinierte Sequenz ist mit Testdoppeln geprüft. Abnahme an der Maschine und die vollständige Einrichtung fehlen. |
| Installer, CI und Release | 15 | 0 | 9 | Windows x64 GNU wurde installiert, gestartet, aktualisiert und deinstalliert. Die reguläre MSVC-Auslieferung und ein signierter Release stehen aus. |
| **Gesamt** | **100** | **20** | **53** | **+33 Prozentpunkte seit dem Ausgangsstand** |

- [x] **Einmalig vorgeladenes Teil in Rust aufnehmen.** Der simulierte Live-Job bestätigt `SkipNext`, speichert danach `Normal` und nutzt beim nächsten Pick den Vorschub. Bei einem fehlgeschlagenen Pick bleibt die Konfiguration bytegenau erhalten.
- [x] **Auto-Feeder mit gespeicherten numerischen Aktorwerten ansteuern.** Die Steuerungstests prüfen die gerenderten Befehle und lehnen Fahrbefehle, ungültige Werte und Überschneidungen mit Boolean-Ausgängen ab.
- [x] **Beleuchtung bei der visuellen Referenzfahrt aus der Maschinenkonfiguration steuern.** Das Steuerungstestdoppel bestätigt die Lichtbefehle vor und nach der Aufnahme gemäß den gespeicherten Einstellungen. Die physische Licht- und Kameraabnahme steht aus.
- [x] **Kameraprofile beim Wechsel der Maschinenkonfiguration neu laden.** Der Desktop-Test prüft, dass ein asynchroner Lesevorgang kein altes Profil wiederherstellt.
- [x] **Gespeicherte Lichtbefehle bei Live-Streifenvision und Bottom-Inspektion verwenden.** Die Steuerungstests prüfen das Schalten bei erfolgreicher Aufnahme und Vision-Fehlern. Die Hardwareabnahme bleibt offen.
- [x] **Passiven Düsenwechsel als G-Code vorschauen.** `tip-change-preview` prüft gespeicherte Wege, Segmentgeschwindigkeiten, Safe Z und Achsgrenzen. Leere oder fehlende Zwischenpunkte werden wie in Java übersprungen. Kalibrierte Magazine, Aktoren und der produktive Wechsel bleiben offen.
- [x] **Passiven Düsenwechsel als Maschineneinrichtung ausführen.** CLI und Desktop prüfen jede gemeldete Position und speichern die Düse erst nach Bestätigung des physischen Zustands. Ein abgeschlossener Wechsel kann nach einem Neustart bestätigt werden. Der CLI-Loopback prüft Erfolg und fehlerhafte Positionsmeldung. Hardwareabnahme und automatische Wechsel innerhalb eines Jobs bleiben offen.
- [x] **Gespeicherten XY-Versatz kalibrierter Düsenmagazine vorschauen.** Die Offline-Vorschau berücksichtigt geeignete gespeicherte Kalibrierungen in beiden Richtungen. Live-Kalibrierung und reale Fahrten mit Kalibrierversatz stehen aus.
- [x] **Runde Leiterplatten-Fiducials messen und auf Safe Z anfahren.** Der CLI-Test richtet einen vorhandenen Job aus zwei synthetischen Aufnahmen aus. Ein Loopback-Test prüft die Anfahrt und bestätigte Aufnahmeposition mit gespeichertem Kameraversatz. Reale Bilder und automatische Anfahrt während eines Jobs bleiben offen.
- [x] **Kreismitte im Desktop vorschlagen.** Das Kamerafenster zeigt den erkannten Mittelpunkt zur Kontrolle an. Die Messung wird nach Prüfung aufgezeichnet und wie eine manuelle Markierung exportiert.
- [x] **Fiducials eines Boards oder Panels in einer Controller-Sitzung erfassen.** Die CLI prüft die Anfahrten und gibt die CSV erst nach der vollständigen Messung und Ausrichtungsprüfung aus. Die Integration dieses Ablaufs in Bestückungsjobs bleibt offen.
- [x] **Bestückungsjobs vor dem ersten Pick automatisch ausrichten.** CLI und Desktop können ausgewählte Boards und Panels mit der Oberkamera in derselben Controller-Sitzung messen und den korrigierten Ablauf neu prüfen. Die reale Abnahme bleibt offen.
- [x] **Gebündelte Rust-Änderungen für Windows x64 MSVC kompilieren und linten.** Für `7b17b6f53` liefen `cargo check` und Clippy mit Rust 1.85.0, `--locked --all-features --all-targets --target x86_64-pc-windows-msvc` und bei Clippy mit `-D warnings`. Das war ein Cross-Check auf dem Entwicklungsrechner. Linken, Laufzeit und MSI werden auf Windows geprüft.
- [ ] Unter Windows prüfen, dass ein nach der Planung geänderter Job vor dem Controller-Zugriff abgewiesen wird. Der Live-Lauf verwendet die ursprüngliche Jobdatei für Ergebnis und Journal. Auch die Änderungserkennung für verknüpfte Board- und Paneldateien bei Live-Start, Ergebnisexport und Journal-Wiederherstellung unter Windows prüfen.
- [ ] Unter Windows prüfen, dass aktivierte Bottom-Vision bei fehlender Teilehöhe vor der Controller-Verbindung mit Teilenummer abbricht. Rust ermittelt Inspektionshöhen für alle vorgesehenen Teile vorab.
- [ ] Unter Windows prüfen, dass ein fehlender oder nicht bereiter Bottom-Vision-Dienst den Job vor der Controller-Verbindung stoppt. Der Live-Lauf prüft Encoder und Bottom-Vision-Modell über den Dienststatus.
- [ ] Im Windows-Desktop die Wiederherstellung bestätigter Platzierungen aus einem unterbrochenen Job abnehmen. Der neue Eintrag im Job-Menü verwendet denselben Journal-Export wie die CLI und lässt die Maschinenreservierung bestehen.
- [ ] Im Windows-Desktop prüfen, dass der Jobfortschritt erst nach bestätigten und protokollierten Platzierungen steigt und bei einem Abbruch sichtbar bleibt.
- [ ] Unter Windows prüfen, dass der Live-Lauf fehlende oder mehrdeutige DirectShow-Kameras vor dem Öffnen des Controllers meldet. Bei gleichen Anzeigenamen über „Find cameras“ im Live-Job-Dialog die eindeutige Geräte-ID auswählen.
- [ ] Unter Windows prüfen, dass ein über das Machine-Menü gewählter COM-Port für Einrichtung und Live-Job gilt und beim Wechsel der Maschinenkonfiguration zurückgesetzt wird.
- [ ] `run --preflight-only` und „Check job before connecting“ im Desktop unter Windows mit der produktiven Konfiguration prüfen. Die Vorprüfung umfasst auch den Controller-Verbindungstyp und die gespeicherte Fiducial-Kamerakalibrierung ohne Controller-Verbindung und ohne Job- oder Journaldateien zu schreiben.
- [x] **Realen Blade10-Job mit der vorhandenen Windows-Maschinenkonfiguration laden und simulieren.** Für `04bbf2a48` las Rust die Konfiguration und plante auf einer isolierten Kopie für U1 drei Operationen ohne Düsenwechsel. Originaldaten blieben unangetastet und der Controller wurde nicht geöffnet.
- [x] **Explizites `PartOff=None` unter Windows prüfen.** Für `627b38e9b` bestanden 45 Bibliothekstests und 13 Live-Job-Tests auf Windows x64 GNU. Das Controller-Testdoppel bestätigte bei zwei Platzierungen genau zwei Ventilöffnungen und zwei Abschaltungen sowie vier PartOn-Abfragen.
- [x] **Vakuumeinstellungen des produktiven Blade10-Profils portieren.** Für `25abacde9` bestanden 45 Bibliothekstests und 14 Live-Job-Tests unter Windows x64 GNU. Das Testdoppel bestätigte die Messung vor dem Rückzug von der Pickhöhe sowie die konfigurierbare PartOn-Messung vor der Ablage. Der reale Blade10-Vorabcheck passiert die Vakuumprüfung.
- [x] **DirectShow-Geräte auf dem Windows-PC mit portablem FFmpeg erkennen.** Der Windows-Test für `616bbc318` bestätigte die explizite Wahl des FFmpeg-Pfads, die simulierte Aufnahme und PNG-Ausgabe. Mit einer portablen, von WinGet hashgeprüften FFmpeg-Kopie erkannte Rust zwei reale DirectShow-Kameras.
- [x] **Kamerarollen und vorhandene Windows-Laufzeit ermitteln.** Die registrierten Kamera-IDs ordnen XC-CAMERA der Top-Kamera und Innomaker-U20CAM-1080p-WDR der Bottom-Kamera zu. Die vorhandene eingebettete Python-Laufzeit startete einen JVM-freien Dienst auf einem lokalen Testport. Die mitgelieferten synthetischen Testmodelle meldeten beide Köpfe als bereit. Der Prozess wurde nach dem Vorabcheck beendet.
- [ ] **Blade10-Vorabcheck und physische Prüfung mit produktiven Modellen fortsetzen.** Der Vorabcheck mit realer Konfiguration und den zugeordneten Kameras erreichte die Compact-Vakuumabfrage `M3427 T1`. Rust erkennt die in der Konfiguration als VAC1/VAC2-Lesebefehle hinterlegten Selektoren `T1` und `T2` jetzt separat. Native Windows- und Controller-Prüfung stehen aus. `camera-devices --machine machine.xml` kann die gespeicherten Profile mit der DirectShow-Geräteliste abgleichen.
- [ ] Einen Bestückungsjob an einer autorisierten Maschine vollständig in Rust abnehmen. Referenzfahrt, Einrichtung, Feeder, Kamera, Aufnahme, Korrektur, Ablage und sichere Fehlerbehandlung prüfen.
- [ ] Unter Windows die neuen Live-Pfade für `ReferenceSlotAutoFeeder` und `SlotSchultzFeeder` mit gespeicherten Bankzuweisungen im Modus `Normal` prüfen. Teilezuordnung, rotierte Pick-Offsets, Anfahrt und Aktorfolge prüfen. Für `ReferenceSlotAutoFeeder` zusätzlich `Disable` und einmaliges `SkipNext` einschließlich Abbruch vor bestätigtem Pick prüfen.
- [ ] Automatischen Düsenwechsel im Live-Job ausführen und physisch bestätigen. `preview --tip-change-paths` gibt die gespeicherten Wege für passive Wechsel direkt im geplanten Job aus. Windows-Abnahme der Vorschau und Integration in den Live-Lauf stehen aus.
- [ ] Fehlende Feeder-, Düsenwechsel-, Kalibrierungs- und Desktop-Abläufe portieren. Bestehende Maschinen-XMLs und Jobs anhand realer Konfigurationen weiter prüfen.
- [x] **Gebündelte Rust-Tests auf dem Windows-PC ausführen.** Für `04bbf2a48` bestanden mit dem x64-GNU-Ziel 158 Rust-Tests und zusätzlich der simulierte DirectShow-/PNG-Test. Dazu gehörten die Ablehnung einer geänderten Jobdatei, die Journal-Wiederherstellung mit geänderter Boarddatei und einmaliges Slot-Feeder-`SkipNext` einschließlich Fehlpick.
- [x] **Windows-GNU-MSI auf dem Windows-PC prüfen.** Für `04bbf2a48` bestanden Installation, sichtbarer Start über das Startmenü nach Installation und Upgrade, Upgrade von 2.6.10 auf 2.6.11 und Deinstallation. Die installierte CLI simulierte den vorhandenen Job. Konfiguration und Jobs behielten ihre Hashes. Beide MSI-Versionen wurden aus demselben Quellstand gebaut. Ein früherer Lauf für `21bc57f22` hatte denselben Lebenszyklus bestanden.
- [ ] Aktuelles Windows-x64-MSI mit MSVC abnehmen. Der manuelle Workflow verwendet das tatsächliche MSI aus `VERSION.txt` für Upgrade, Datenerhalt und Deinstallation. Desktop-Start und Upgrade von einem früher ausgelieferten MSI separat im interaktiven Windows-Konto prüfen.
- [ ] JVM-freie Build-, Test-, Start- und Release-Wege durchgängig belegen. Java-Komponenten erst nach Prüfung ihrer Ersatzfunktionen entfernen. Auf dem Branch liegen noch **791 `.java`-Dateien**.

## OpenPnP Vision – Arbeitsplan

**Stand 11. Dezember 2026.** Die erweiterte Top-Kalibrierung ist gespeichert. Auf Windows liegen 1.426 ältere Leerbilder und eine als abgeschlossen protokollierte SOIC-8-Pilotserie mit 134 Bildern für N1 und 132 für N2, jeweils inklusive Fokusbildern. Die Pilotserie muss noch gesichtet und für die Auswertung aufbereitet werden.

Ziel ist es, ein aufgenommenes Bauteil über der Bottom-Kamera zu vermessen, XY und Drehung zu korrigieren und es in einem Tray oder auf einer Leiterplatte abzulegen. Für lose verteilte Teile kommt davor die Top-Kamera zum Einsatz. Sie ermittelt ihre Lage, Drehung und einen geeigneten Ansaugpunkt im Aufnahmebereich.

## Erledigt

- [x] **Visual Home und Top-Kalibrierung in 2.6.11 geprüft.** Visual Home mit `datum-feedback-20261204-144342` war an der Maschine erfolgreich. Die gespeicherte erweiterte Top-Kalibrierung umfasst bei Z 5,60 mm 375 Punkte mit 4 Ausreißern und bei Z 1,60 mm 352 Punkte mit 11 Ausreißern. RMS 3,71 px über die 712 verwendeten Punkte. Die Verzeichnungskorrektur war dabei ausgeschaltet. Abnahme unter allen drei Ringlichtprofilen steht separat aus.
- [x] **Bottom-Kamera und Düsenmessung in den Windows-Testbuild integriert.** 2.6.11 enthält die Bohrungserkennung für Vorschau, initiale und erweiterte Kalibrierung sowie den optionalen Fokus-Scan der initialen Kalibrierung. Die N045-Drehserie wurde offline vollständig erkannt. Der frühere 2D-Maßstab auf N1 mit leerem N045 betrug bei Z 5,75 mm X 0,01798978 und Y 0,01792670 mm/px. Für die neuen Aufnahmen zählt das Kamera-Setup nach der aktuellen Maschinenkalibrierung. [Bedienung der Düsenprüfung](docs/NOZZLE-INSPECTION.md)
- [x] **Bottom-Leerbilder und Labelpfad erprobt.** 1.260 PNGs aus den Grundserien beider nackter Düsen und sechs Tip-Bauformen plus 166 PNGs aus Fokus- und Drehreihen. 14 Negative wurden im Labelpilot geprüft. Der lokale Inkling-/oMLX-Pfad für Labelvorschläge, der DINOv3-Encoder unter ONNX Runtime und die Bottom-Vision-Anbindung an OpenPnP sind erprobt. Die mitgelieferten Gewichte sind Testmodelle. [Label- und Trainingspipeline](docs/VISION-DATA-PIPELINE.md)
- [x] **SOIC-8-Aufnahmeablauf gebaut und offline getestet.** **Scripts → Vision → SOIC-8 - Einzelbild manuell** schreibt pro Start ein Original-PNG samt Serien-ID, Exemplar-ID, XYZC, Düse, Tip und Kameraeinstellungen. Dieselbe Serien-ID für zusammengehörige Leer- und Bauteilbilder verwenden. Bei leerem Tip bleibt die Exemplar-ID frei. [Aufnahmeablauf](docs/REAL-VISION-DATA-PLAN.md#soic-8-pilot-direkt-an-der-bottom-kamera)
- [x] **Datum-Feedback-Modell trainiert, geprüft und in OpenPnP eingebaut.** Der Datenbestand kombiniert 450 RGB-Aufnahmen unter warmem, neutralem und kaltem Ringlicht mit 1.410 historischen Trainingsbildern. Inkling hat Labels geprüft und Grenzfälle für das Nachtraining markiert. Im historischen Replay erkannte der Kandidat 243/243 sichtbare Mittelpunkte und akzeptierte 0/243 abgedeckte Mittelpunkte. In der RGB-Validierung bestanden 63/63 vollständig gelabelte Bilder die Geometrieprüfung. [Training und Datenprüfung](docs/DATUM-PCB-TRAINING.md)

## 1. Jetzt – erste SOIC-8-Serie direkt an der Bottom-Kamera

- [x] **Bildserie mit N1 und N2 für Bauteile implementiert.** Zwei Teile von den Datum-Plätzen aufnehmen, getrennt fokussieren und positionsweise erfassen. Das Skript wählt unter den Rasterreihenfolgen und Düsenwechseln den kürzesten berechneten XY-Weg. SOIC-8 und SOIC-8-EP sind Vorlagen, weitere Teile stammen aus der OpenPnP-Bibliothek oder werden als freies Muster erfasst. [Bildserie](docs/REAL-VISION-DATA-PLAN.md#bildserie-an-beiden-datum-plätzen)
- [x] **Zweidüsenserie mit zwei normalen SOIC-8 an der Maschine aufgenommen.** Windows-Sitzung `soic8-2c976d3c-38c3-470f-8daa-0c4dd8451c85`. Die protokollierten Fokuspositionen liegen bei Z 6,42 mm für N1 und Z 6,92 mm für N2.
- [ ] **SOIC-8-Serie sichten und SOIC-8-EP aufnehmen.** Fokusbilder und Z/XY-Serie auf scharfe Gehäusekanten und sichtbare Kontakte prüfen. Freiraum der gekoppelten Z-Achsen mit zwei gehaltenen Teilen dokumentieren und den EP-Typ unter vergleichbaren Bedingungen aufnehmen.
- [ ] **Passende Leeraufnahmen und weitere Picks ergänzen.** Beide N14-Tips im gleichen Kamera- und Lichtsetup leer aufnehmen. Für unabhängige Beispiele weitere Picks mit sichtbaren Winkelvarianten erfassen und die Bilder auf Schärfe, Beschnitt und sichtbare Anschlüsse prüfen.
- [ ] **Danach gezielt ergänzen.** Weitere physische Exemplare und unabhängige Sitzungen. Bei den Positiven unterschiedliche Winkel, leichte außermittige Picks und typische Reflexe erfassen. Bei den Negativen gezielt leere Tips nach Fehlpick, Reflexe und gegebenenfalls das freie Kamerafeld aufnehmen. Freies Kamerafeld separat beschriften. Historische Leerbilder nach Setup und Qualität sichten. Fokus- und Drehreihen bleiben Kalibrierdaten, bis einzelne Bilder als Trainingsnegative geprüft sind.
- [ ] **Labels und Splits freigeben.** Anwesenheit, Mittelpunkt, Größe und Winkel im Originalbild prüfen. Für die Pose eine einheitliche Referenz aus Gehäuse oder Anschlussflächen festlegen. Pin 1 nur bei sichtbarem Merkmal labeln. Unklare Posen kennzeichnen. Mindestens drei getrennte Sitzungen mit getrennten Exemplar-IDs vorsehen, damit Training, Validierung und ein zurückgehaltenes Testset jeweils geprüfte Positive und Negative enthalten. Wiederholungen eines Picks oder desselben physischen Exemplars bleiben zusammen.

## 2. Parallel – Maschinenabnahme und gezielte Datum-Aufnahmen

- [ ] **Bottom-Setup an der Maschine abschließen und dokumentieren.** Gemeinsame Arbeitshöhe und Maßstab bestätigen, XY-Versatz zur Bottom-Kamera je Düse prüfen und den N045-Rundlauf auf N1 und N2 mit einer Wiederholmessung abnehmen. Nur bei einem konkreten Fokus- oder Erkennungsproblem eine zusätzliche Z-Reihe für den betroffenen Tip aufnehmen.
- [ ] **Datum-PCB bei beiden realen Z-Ebenen unabhängig prüfen.** Frische, getrennt gehaltene Aufnahmen bei Z 5,60 und 1,60 mm mit warmem, neutralem und kaltem Ringlicht. Je Profil ein paar mittige und außermittige Ansichten mit sichtbarem FID1 und Eckmarken sowie gezielte Negative mit abgedeckter FID1 oder störenden Reflexen. Modelltreffer, falsche Treffer, Lage, Drehung und Wiederholbarkeit vergleichen. Visual Home auf der primären Ebene für alle drei Profile an der Maschine bestätigen.
- [ ] **Dieselbe Datum-Serie für Skala und Bewegung nutzen.** Je Ebene eine unveränderte Top-Aufnahme mit eindeutig lesbaren Skalenstrichen bekannter physischer Abstände sichern. Dazu gemeldete Maschinenpose und definierte X- und Y-Versätze aufzeichnen. Eine zweite Strecke zur Prüfung zurückhalten. Den optischen Maßstab aus der Skala und den tatsächlichen Weg aus der Bildverschiebung bestimmen. Bei Bedarf X aus beiden Anfahrrichtungen vergleichen. Diese Referenzen sind für spätere metrische Top-Aufnahmen mit Ablage und erneutem Pick gedacht. Die ersten Bottom-Pixellabels können direkt aus dem Bottom-Bild geprüft werden.

## 3. Bottom-Vision – Pose korrigieren und Ablage prüfen

- [x] **445 Footprints aus easyeda2kicad inventarisiert und mit Aufnahmeprioritäten ergänzt.** Geometriegleiche Padbilder markiert, Namensvarianten zusammengeführt und EP separat erfasst. [Aufnahmeprioritäten und Inventar](docs/FOOTPRINT-VISION.md)
- [x] **Zwei Aufnahmegruppen aus Lagerliste und Einsatzrangliste ausgewählt.** 20 häufig verwendete Teile mit eigener Footprint-Geometrie und 20 ergänzende Bauformen, darunter MOSFETs, Spulen und Mikrocontroller. [Aufnahmeauswahl mit LCSC-IDs](docs/VISION-AUFNAHMEAUSWAHL.md)
- [ ] **KiCad-Geometrie an echten Bildern prüfen.** Für SOIC-8 und SOIC-8-EP zunächst Pad-Anordnung, Footprint-Ursprung und STEP-Ausrichtung abgleichen. Aus STEP Umriss und sichtbare Anschlüsse für Top- und Bottom-Ansicht projizieren und mit echten Bildern vergleichen. Geprüfte Projektionen als Referenzen oder synthetische Masken nutzen. Bei fehlendem oder abweichendem CAD-Modell eine bestätigte Testpick-Aufnahme verwenden.
- [ ] **Bauformübergreifende Pose mit Testpick-Referenz erproben.** Eine bestätigte Aufnahme eines neuen Teils als temporäre Vorlage nutzen und einen unabhängigen Pick mit bekannter Drehung auswerten. XY-Versatz und Winkel samt Mehrdeutigkeit ausgeben. Wenn etwa 0° und 180° im Bottom-Bild gleich aussehen, die eindeutige Orientierung über ein sichtbares Merkmal oder eine bereits bestätigte Pin-1-Lage aus der Top-Ansicht absichern. Ohne eindeutige Orientierung keine polarisierte Platzierung freigeben. [Ablauf und Abnahmekriterien](docs/FOOTPRINT-VISION.md#neue-bauform-aus-einem-testpick-referenzieren)
- [ ] **SOIC-8 zuerst auf Anwesenheit, dann Pose trainieren.** Geprüfte Labels lokal mit Inkling als Vorschlagshilfe aufbereiten. Den Anwesenheitskopf mit eingefrorenem DINOv3-Encoder trainieren. Danach Mittelpunkt, Abmessungen und Winkel aus geprüften Positivbildern ergänzen. Den ONNX-Export mit dem vorhandenen Manifest und dem Vision Service prüfen.
- [ ] **XY-/C-Korrektur und Ablage an der Maschine abnehmen.** Mit SOIC-8 und SOIC-8-EP mehrere unabhängige Picks mit verschiedenen Drehungen und außermittigem Sitz auswerten. XY-Versatz relativ zur Düse und Drehkorrektur anwenden, die Restabweichung mit einer Kontrollaufnahme messen und die tatsächliche Lage nach Ablage in einem Tray-Fach sowie auf den PCB-Pads prüfen. Fehlpicks, übersehene Teile, Positions- und Winkelfehler sowie Laufzeit erfassen.
- [ ] **Danach die Aufnahmeauswahl erweitern.** Zuerst TL072CDT (`C6961`) und TPS5430DDAR (`C9864`) für den Vergleich der beiden SOIC-Varianten nutzen, anschließend weitere Teile nach Tip und Größe bündeln. Ganze Gehäusegeometrien für den Testpick-Vergleich zurückhalten. Bei 0402 zuerst prüfen, ob Körper und Kontakte in der verfügbaren Auflösung getrennt sichtbar sind, und die 180°-Symmetrie berücksichtigen. [Aufnahmereihenfolge](docs/VISION-AUFNAHMEAUSWAHL.md#start-und-nutzen-für-das-modell)

## 4. Loose Parts Feeder – Top-Pick und Bottom-Korrektur verbinden

- [ ] **Lose Teile mit der Top-Kamera lokalisieren.** Zuerst einen bekannten Bauteiltyp lose in einem definierten Bereich verteilen. Pro Teil Umriss, Mittelpunkt, Drehung und einen für die Düse geeigneten Ansaugpunkt bestimmen. Mit der kalibrierten Kamera auf der tatsächlichen Ansaugebene in Maschinenkoordinaten umrechnen. Überlappende, abgeschnittene oder ungeeignet liegende Teile überspringen.
- [ ] **Top-Erkennung in den vorhandenen Loose-Part-Feeder einbinden.** Einen geeigneten Kandidaten auswählen, aufnehmen und den Pick prüfen. Danach über der Bottom-Kamera Sitz und Winkel messen und korrigieren. An mehreren zufälligen Ausgangslagen prüfen, ob die Teile im Tray oder auf dem PCB in der vorgegebenen Orientierung landen. Die Erkennung gemischter, unbekannter Bauteiltypen ist eine eigene Aufgabe.
