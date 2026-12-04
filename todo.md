# OpenPnP Vision – Arbeitsplan

**Stand 2. Dezember 2026.** Nächstes Ziel ist eine nachweislich funktionierende Bottom Vision für ein real gehaltenes SOIC-8. Dazu zuerst die Bottom-Kamera und die N045-Rundlaufkalibrierung an der Maschine abnehmen. Anschließend den ersten kleinen Datensatz im selben Kamerasetup erfassen, prüfen und für einen ONNX-Testlauf verwenden.

## Erledigt

- [x] Aufnahme ohne Toolchanger für beide nackten Düsen und sechs manuell montierte Tip-Bauformen. Auf Windows liegen 1.426 Leerbilder, davon 1.260 aus den Grundserien und 166 aus Fokus- und Drehreihen. Der Labelpilot hat 14 Negative geprüft. Geprüfte positive Bauteilbilder fehlen.
- [x] Bohrungsmessung, Autofokus, Rundlaufberechnung und Hintergrundkalibrierung in Java umgesetzt. N045 fokussierte in der eingebauten Prüfung auf beiden Düsen bei Z 6,00 mm. Der Java-Detektor fand die Bohrung in allen 52 gespeicherten Drehbildern. Bei Wiederholungen am selben Winkel lagen die Mittelpunkte höchstens 0,44 px auseinander. Der Kalibrierlauf einschließlich Fehlerabbruch wurde simuliert.
- [x] Lokalen Label- und Trainingspfad für Windows erprobt. Inkling läuft zur Labelvorbereitung über oMLX und liefert Vorschläge für die Sichtprüfung. Der exportierte DINOv3-Encoder wurde unter Windows mit ONNX Runtime ausprobiert. OpenPnP kann den Bottom-Vision-Dienst aufrufen. Die mitgelieferten Gewichte sind Testmodelle.
- [x] OpenPnP 2.6.2 über GitHub Actions als Windows-MSI gebaut. Starttest, Java-Matrix und 275 lokale Java-Tests waren erfolgreich. [Testrelease](https://github.com/RealHaltewunsch/openpnp/releases/tag/v2.6.2-nozzle-test.2)

## 1. Jetzt abschließen – Kamera und N045 an der Maschine

- [x] **Bottom-Kamera prüfen und 2D-Maßstab speichern.** Der erweiterte Override ist ausgeschaltet. X+ und Y+ wurden am Livebild geprüft. Der Maschinenlauf auf N1 mit leerem N045 hat den Fokus bei absolut Z 5,75 mm gefunden und X 0,01798978 mm/px sowie Y 0,01792670 mm/px gespeichert. Die Messhöhe steht im Windows-Log und dient als Referenz für diesen Maßstab. [Bedienung der Maßstabsmessung](docs/NOZZLE-INSPECTION.md)
- [ ] **Gemeinsame Kamera-Arbeitshöhe abnehmen.** Der native Kameradialog im Bereich **Units Per Pixel** sucht den Fokus auf N1 und N2, misst den Maßstab an der gemeinsamen Schärfeebene und speichert beides nach Bestätigung. Den realen Lauf mit beiden manuell montierten N045 durchführen und die gespeicherte Höhe im Log prüfen.
- [ ] **N1 und N2 über der Bottom-Kamera zentrieren.** Den nativen **Offset Wizard** jeder Düse nach der Kamera-Arbeitshöhe verwenden, den gemessenen XY-Versatz speichern und die Kameramitte im Livebild prüfen.
- [ ] **N045 auf N1 und N2 abnehmen.** Beide Düsen bleiben ohne Bauteil. Freigängigkeit im Fokusintervall für beide gekoppelten Z-Achsen prüfen. Erst **Bohrung prüfen**, dann den regulären **Kalibrieren**-Aufruf mit aktivem Bohrungsautofokus starten. Abschluss je Düse anhand von `Bore runout calibration stored`, Fokus-Z, Anzahl der Winkel und gespeicherter Kompensation dokumentieren. Eine zweite Messung pro Düse zeigt die Wiederholbarkeit. Die zwei bisherigen Dialogmeldungen belegen die Einzelprüfung.
- [ ] **Datum-PCB-Skala als Referenz für XY-Bewegung und Bildmaßstab nutzen.** Die Skalenstriche mit der Top-Kamera erfassen und ihren bekannten Abstand als Referenz verwenden. Auf der PCB-Ebene für X und Y prüfen, ob die kommandierte Bewegung mit der optisch gemessenen Strecke übereinstimmt. Den Bildmaßstab in Pixel/mm bestimmen und beide Messungen an einer zweiten Strecke überprüfen.
- [ ] **Tip für die SOIC-8-Aufnahme festlegen und prüfen.** Falls dafür ein anderer Tip eingesetzt wird, diesen mit derselben Bedienung testen. Weitere Tip-Profile anschließend bedarfsweise abnehmen. Eine gezielte Z-Reihe ist sinnvoll, wenn der konkrete Tip keinen brauchbaren Fokus findet. [Bedienung der Düsenprüfung](docs/NOZZLE-INSPECTION.md)

## 2. Als Nächstes starten – erster Bottom-Vision-Datensatz

Die Skriptvorbereitung kann parallel zur Maschinenabnahme beginnen. Die Aufnahmen beginnen nach Freigabe von Kamera und Aufnahmetip.

- [ ] **SOIC-8-Aufnahmeskript vorbereiten und offline testen.** Bediener setzt das Bauteil von Hand auf und bestätigt Typ und Exemplar. Den Ablauf mit geprüfter Ladeposition, freier Messfläche am Datum Board, Top-Referenz und anschließendem Bottom-Bild nach erneutem Pick vorbereiten. Die Homing-Markierung bleibt frei. Verlustfreie Bilder, Aufnahme-ID, XYZC, Tip und Kameraeinstellungen speichern. Das erneute Greifen kann die Pose ändern. Die Top-Referenz hilft beim Prüfen, die Bottom-Pose wird im Bottom-Bild beschriftet. [Aufnahmeablauf](docs/REAL-VISION-DATA-PLAN.md)
- [ ] **Nach der Kameraprüfung gezielte Negative aufnehmen.** Kurze unabhängige Sitzungen mit leerem Bildfeld, leeren Tips nach erneuter Montage, Reflexen und sinnvollen Randpositionen erfassen. Vorhandene Bilder sichten und bei abweichender Kameraausrichtung separat kennzeichnen. Negative und Positive unter denselben vorgesehenen Kameraeinstellungen erfassen. Die Zahl der bisherigen Leerbilder erfordert keinen weiteren vollständigen Sweep vor dem SOIC-8-Pilot.
- [ ] **Erste SOIC-8-Serie aufnehmen.** Mehrere physische Exemplare und unabhängige Aufnahmen mit neuem Pick verwenden. Positive Anwesenheit, Mittelpunkt, Größe und sichtbare Orientierung in den Originalbildern prüfen. Pin 1 nur als eindeutig labeln, wenn er im Bottom-Bild erkennbar ist. Inkling darf Labels vorschlagen. Unklare Bilder bleiben `unclear` und gehen nicht ins Training.
- [ ] **Datensatz freigeben.** Training, Validierung und Test nach Aufnahmesitzung und physischem Exemplar trennen. Jeder Split braucht geprüfte positive und negative Bilder. Das Testset für die abschließende Bewertung zurückhalten. [Label- und Trainingspipeline](docs/VISION-DATA-PIPELINE.md)

## 3. Danach – trainieren und in OpenPnP abnehmen

- [ ] Den Anwesenheitskopf auf Windows mit eingefrorenem DINOv3-Encoder trainieren. Anschließend das Pose-Training für die geprüften Positivbilder ergänzen und den Export mit dem vorhandenen ONNX-Manifest und dem Vision Service prüfen. Inkling bleibt in der Datenaufbereitung.
- [ ] Vor der Freigabe messbare Grenzen für leere Düsen mit falscher Freigabe, übersehene Teile, XY- und symmetriebezogenen Winkelfehler sowie Laufzeit festlegen. Das unabhängige Testset zuerst offline auswerten. Danach an der Maschine Fehldetektion, Abbruch und Ausrichtung in einem beaufsichtigten SOIC-8-Lauf prüfen.
- [ ] 0402 erst nach dem SOIC-8-Nachweis ergänzen. Optische Auflösung und 180°-Symmetrie gesondert bewerten. Danach die weiteren Vision-Prozesse in OpenPnP einzeln auf realen Daten umstellen und vor dem Ablösen ihrer bisherigen OpenCV-Pfade abnehmen.

**Nebenläufiger Build-Status.** Der macOS-Job von 2.6.2 wartet auf einen GitHub-Runner. Der lokale Apple-Silicon-Build hat den Starttest bestanden. [Release-Pipeline](https://github.com/RealHaltewunsch/openpnp/actions/runs/46913793959)
