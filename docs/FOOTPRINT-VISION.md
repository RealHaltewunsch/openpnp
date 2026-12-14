# Gehäusefamilien für Bottom Vision

[Footprint-Inventar](FOOTPRINT-INVENTORY.csv) aus den 445 KiCad-Footprints in `easyeda2kicad.pretty`. Es enthält den Originalnamen, die vorgeschlagene Familie, die Zahl der Außenanschlüsse, mögliche Exposed Pads und die Geometrie der elektrischen Kupferpads. 42 Einträge verteilen sich auf 20 Gruppen mit übereinstimmenden Padgeometrien im Inventar. Die Gruppierung ist unabhängig von der Position des Footprint-Ursprungs und von Vierteldrehungen. Andere Körpermaße, Pin-1-Zuordnungen und mechanische Unterschiede bleiben am Originalfootprint zu prüfen. Die erkannten Innenpads sind Kandidaten für ein Exposed Pad. Die Bibliothek wurde unverändert gelesen.

`SOT235` und `SOT23-5` werden als **SOT-23-5** zugeordnet. Im lokalen Bestand gibt es fünf SOT-23-5- und einen TSOT-23-5-Eintrag. Der niedrigere TSOT bleibt als Variante erkennbar. Schmale SOIC-8 und SOIC-8-EP können für den Anwesenheitskopf dieselbe Oberfamilie verwenden. Das sichtbare EP bleibt ein eigenes Merkmal für Pose und Variantenprüfung. Die vier SOIC-8-Einträge umfassen auch eine breitere Bauform. Gleiche Pinzahl allein reicht deshalb nicht zur Zuordnung. [Offizielle KiCad-Namenskonvention](https://klc.kicad.org/footprint/f3/f3.4/)

## Aufnahmeprioritäten

| Reihenfolge | Geometrie | Erste Aufnahmen |
|---|---|---|
| 1 | SOIC-8 schmal, SOIC-8-EP | Zwei Exemplare pro Variante im Datum-Pilot. Danach zusätzliche Picks und normale Leerbilder im selben Setup. |
| 2 | SOT-23-3, SOT-23-5, SOT-23-6, SOD-123 und SOD-323 | Unterschiedliche Anschlussmuster und sichtbare Polaritätsmerkmale abdecken. |
| 3 | Chip-Bauformen 0402, 0603, 0805, 1206 | Zuerst Bildauflösung und sichtbare Kontaktkanten prüfen. Widerstände typischerweise modulo 180° auswerten. |
| 4 | SOIC-14/16, TSSOP/MSOP, QFN/DFN mit und ohne EP, QFP | Gehäuseabmessungen, Raster und Anschlussanzahl variieren. Pin 1 nur bei sichtbarer Asymmetrie bewerten. |
| 5 | BGA/LGA, Steckverbinder und Sondergehäuse | Eigene räumliche Merkmale und Referenzbilder vorsehen. |

Für Bauformen außerhalb der privaten Bibliothek sind die offiziellen KiCad-Pakete und die jeweiligen Maßzeichnungen die Ausgangsbasis. Das Inventar liefert Auswahlgruppen für die Aufnahme. Für eine optische Vorlage werden reale Abmessungen von Körper und Anschlüssen verwendet, da Lötflächen auf der Platine anders aussehen können als die Bauteilunterseite. [KiCad-Standardbibliotheken](https://kicad.github.io/footprints/)

Die lokale LCSC-Sammlung enthält 82 Produktdatensätze und 162 JPEGs. Darunter sind 17 Einträge mit der Paketangabe SOIC-8 und ein Eintrag mit SOIC-8-EP. Paketangaben und Bilder dienen intern zur Teileauswahl und Plausibilitätsprüfung. Die lokalen Rechtehinweise beschränken die Verwendung auf private Auswertung und weisen keine Trainingslizenz aus. Die Trainingsbilder kommen aus unseren eigenen Bottom-Aufnahmen.

## Neue Bauform aus einem Testpick referenzieren

1. Der allgemeine Detektor liefert Anwesenheit, Kontur beziehungsweise Anschlussmerkmale und eine grobe Pose. Geometrie und Symmetrie aus der Bauform grenzen die möglichen Winkel ein.
2. Beim Testpick merkt sich OpenPnP eine bestätigte Referenzaufnahme mit Düse, Tip, Kamerakonfiguration, gemeldetem C-Winkel und geprüfter Bildpose. Der Bediener bestätigt gegebenenfalls Pin 1 oder die gewünschte Referenzorientierung.
3. Bei weiteren Picks wird die aktuelle Unterseite mit der Referenz verglichen. Dazu werden Position und Rotation der Gehäuse- oder Anschlussmerkmale relativ zur Vorlage bestimmt. Eine zweite, unabhängig gepickte Aufnahme mit bekannter Winkeldifferenz prüft die Drehrichtung, bevor die Korrektur freigegeben wird.
4. Eine symmetrische Unterseite bleibt mehrdeutig. Dann gilt der Winkel modulo der nachgewiesenen Symmetrie. Eine eindeutige Pin-1-Ausrichtung benötigt ein sichtbares Merkmal oder eine separat bestätigte Orientierung aus der Zuführung. Bei niedriger Sicherheit oder einer geänderten Optik wird die Referenz erneut geprüft.

Dieser Ablauf ist das Ziel für den nächsten Prototyp. Der Aufnahmepilot liefert dafür Referenzbilder und Metadaten.
