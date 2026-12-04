# OpenPnP Vision – Arbeitsplan

**Stand 4. Dezember 2026.** Nächstes Ziel ist ein erster Datensatz mit tatsächlich gehaltenen SOIC-8 für die Bottom Vision. Es gibt bereits 1.426 Leerbilder und einen geprüften Labelpfad. Die nächste Trainingsrunde braucht freigegebene Positivbilder und passende Negative in jedem Datensatz-Split.

## Erledigt

- [x] Aufnahme ohne Toolchanger für beide nackten Düsen und sechs manuell montierte Tip-Bauformen. Auf Windows liegen 1.426 Leerbilder, davon 1.260 aus den Grundserien und 166 aus Fokus- und Drehreihen. Der Labelpilot hat 14 Negative geprüft. Geprüfte positive Bauteilbilder fehlen.
- [x] Bohrungsmessung, Autofokus, Rundlaufberechnung und Hintergrundkalibrierung in Java umgesetzt. N045 fokussierte in der eingebauten Prüfung auf beiden Düsen bei Z 6,00 mm. Der Java-Detektor fand die Bohrung in allen 52 gespeicherten Drehbildern. Bei Wiederholungen am selben Winkel lagen die Mittelpunkte höchstens 0,44 px auseinander. Der Kalibrierlauf einschließlich Fehlerabbruch wurde simuliert.
- [x] Lokalen Label- und Trainingspfad für Windows erprobt. Inkling läuft zur Labelvorbereitung über oMLX und liefert Vorschläge für die Sichtprüfung. Der exportierte DINOv3-Encoder wurde unter Windows mit ONNX Runtime ausprobiert. OpenPnP kann den Bottom-Vision-Dienst aufrufen. Die mitgelieferten Gewichte sind Testmodelle.
- [x] OpenPnP 2.6.2 über GitHub Actions als Windows-MSI gebaut. Starttest, Java-Matrix und 275 lokale Java-Tests waren erfolgreich. [Testrelease](https://github.com/RealHaltewunsch/openpnp/releases/tag/v2.6.2-nozzle-test.2)
- [x] **Bottom-Kamera prüfen und 2D-Maßstab speichern.** Der erweiterte Override ist ausgeschaltet. X+ und Y+ wurden am Livebild geprüft. Der Maschinenlauf auf N1 mit leerem N045 hat den Fokus bei absolut Z 5,75 mm gefunden und X 0,01798978 mm/px sowie Y 0,01792670 mm/px gespeichert. Die Messhöhe steht im Windows-Log und dient als Referenz für diesen Maßstab. [Bedienung der Maßstabsmessung](docs/NOZZLE-INSPECTION.md)

## 1. Jetzt starten – SOIC-8-Aufnahme vorbereiten

- [x] **Kleinen Bottom-Kamera-Aufnahmeablauf bauen und offline testen.** Ein beaufsichtigter Pilot beginnt mit einem von Hand bestätigten SOIC-8-Pick und einer Aufnahme in geprüfter Stellung. Original-PNG, Aufnahmesitzung, Exemplar-ID, XYZC, Düse, Tip und Kameraeinstellungen speichern. Derselbe Ablauf soll eindeutig leere Aufnahmen mitnehmen. Die Pose lässt sich bei klar sichtbarer Kontur direkt im Bottom-Bild prüfen. [Aufnahmeablauf](docs/REAL-VISION-DATA-PLAN.md)
- [ ] **Windows-Testbuild vorbereiten**, der die neuen nativen Funktionen für Arbeitshöhe und Düsenversatz enthält. Der bisherige 2.6.2-Installer entstand vor diesen Änderungen. Mit der Aufnahmevorbereitung parallel beginnen.

## 2. Nächster Maschinenblock – Kalibrierung und Pilotaufnahmen

- [ ] **Homing bei Warm-, Neutral- und Kaltlicht abnehmen.** Den Testbuild mit Rückfall auf die konfigurierte Fiduzialerkennung an der Maschine prüfen. Mit dem vorhandenen Fiduzial-Aufnahmeskript Rohbilder je Ringlichtprofil erfassen, einschließlich des aktuell abgelehnten Profils. Zwischen den Farbserien Belichtung, Verstärkung, Weißabgleich und Bildausschnitt vergleichbar halten. Sichtbare und abgedeckte Marken getrennt markieren. Ganze Sitzungen für den Test zurückhalten. [Aufnahme- und Abnahmeplan](docs/NOZZLE-INSPECTION.md#trainingsbilder-für-wechselndes-homing-ringlicht)

- [ ] **Einmal N045 auf N1 und N2 montieren.** Beide Düsen bleiben ohne Bauteil. Freigängigkeit für beide gekoppelten Z-Achsen prüfen. Mit dem nativen Kameradialog gemeinsame Arbeitshöhe und Maßstab messen und speichern. Danach je Düse den XY-Versatz im **Offset Wizard** bestimmen und die Kameramitte im Livebild prüfen. Anschließend je Düse den Rundlauf über **Inspect bore** und **Calibrate** abnehmen. Fokus-Z, Anzahl der Winkel und `Bore runout calibration stored` protokollieren. Mit einer zweiten Messung je Düse die Wiederholbarkeit prüfen. [Bedienung der Düsenprüfung](docs/NOZZLE-INSPECTION.md)
- [ ] **Passende Negative und erste Positive im selben Kamerasetup erfassen.** Leeres Bildfeld sowie den tatsächlich für SOIC-8 verwendeten Tip leer fotografieren. Ist dafür ein anderer Tip als N045 nötig, ihn montieren und seine Eignung prüfen. Anschließend einige SOIC-8-Bilder mit wiederholtem Pick aufnehmen und noch an der Maschine auf Schärfe, Beschnitt und sichtbare Geometrie prüfen. Bei brauchbaren Bildern die Serie über weitere physische Exemplare und unabhängige Sitzungen erweitern. Randpositionen und Reflexe gezielt ergänzen. Vorhandene Leerbilder bei abweichender Kameraausrichtung separat kennzeichnen. Drehreihen bleiben Kalibrierdaten, bis einzelne Bilder als Trainingsnegative geprüft sind.
  Für erste beaufsichtigte Bilder genügt eine Düse mit geprüftem Aufnahmeweg und scharfem, sicher nutzbarem Kamerabild. Falls die Abnahme der zweiten Düse länger dauert, den ersten Bildpilot mit der freigegebenen Düse durchführen.
- [ ] **SOIC-8-Bilder prüfen.** Anwesenheit, Mittelpunkt, Größe und sichtbare Orientierung im Originalbild prüfen. Pin 1 nur bei sichtbarem Merkmal eindeutig labeln. Inkling darf Labels vorschlagen. Unklare Bilder bleiben `unclear` und gehen nicht ins Training.
- [ ] **Datensatz freigeben.** Training, Validierung und Test nach Aufnahmesitzung und physischem Exemplar trennen. Jeder Split braucht geprüfte positive und negative Bilder. Das Testset für die abschließende Bewertung zurückhalten. [Label- und Trainingspipeline](docs/VISION-DATA-PIPELINE.md)

## Parallel oder nach dem ersten Pilot – Datum-PCB und weitere Tips

- [ ] **Datum-PCB-Skala als Referenz für XY-Bewegung und Bildmaßstab nutzen.** Die Skalenstriche mit der Top-Kamera erfassen und ihren bekannten Abstand als Referenz verwenden. Auf der PCB-Ebene für X und Y prüfen, ob die kommandierte Bewegung mit der optisch gemessenen Strecke übereinstimmt. Aus derselben Aufnahmereihe den Top-Kamera-Maßstab in Pixel/mm bestimmen und beides an einer zweiten Strecke überprüfen. Diese Kalibrierung ist Voraussetzung für metrische Top-Referenzen im späteren Ablauf mit Ablage und erneutem Pick. Erste Bottom-Pixel-Labels lassen sich direkt im Bottom-Bild prüfen.
- [ ] Weitere Tip-Profile bedarfsweise prüfen. Eine gezielte Z-Reihe ist sinnvoll, wenn der konkrete Tip keinen brauchbaren Fokus findet.

## 3. Danach – trainieren und in OpenPnP abnehmen

- [ ] Den Anwesenheitskopf auf Windows mit eingefrorenem DINOv3-Encoder trainieren. Anschließend das Pose-Training für die geprüften Positivbilder ergänzen und den Export mit dem vorhandenen ONNX-Manifest und dem Vision Service prüfen. Inkling bleibt in der Datenaufbereitung.
- [ ] Vor der Freigabe messbare Grenzen für leere Düsen mit falscher Freigabe, übersehene Teile, XY- und symmetriebezogenen Winkelfehler sowie Laufzeit festlegen. Das unabhängige Testset zuerst offline auswerten. Danach an der Maschine Fehldetektion, Abbruch und Ausrichtung in einem beaufsichtigten SOIC-8-Lauf prüfen.
- [ ] 0402 erst nach dem SOIC-8-Nachweis ergänzen. Optische Auflösung und 180°-Symmetrie gesondert bewerten. Danach die weiteren Vision-Prozesse in OpenPnP einzeln auf realen Daten umstellen und vor dem Ablösen ihrer bisherigen OpenCV-Pfade abnehmen.

**Build-Referenz.** Der lokale Apple-Silicon-Build von 2.6.2 hat den Starttest bestanden. [Release-Pipeline von 2.6.2](https://github.com/RealHaltewunsch/openpnp/actions/runs/46913793959)
