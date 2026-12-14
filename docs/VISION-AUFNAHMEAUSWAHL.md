# Aufnahmeplan für 40 Teile aus der Lagerliste

**Stand 9. Dezember 2026.** Die Auswahl verbindet die Bestellliste mit der KiCad-Einsatzrangliste über die LCSC-ID. Die Spalte **Bestellmenge** summiert die dokumentierten Bestellzeilen. Die verfügbare Menge am Lager kann davon abweichen. Ein Gedankenstrich bedeutet, dass es keinen eindeutigen Ranglisteneintrag zur LCSC-ID gab. Die Platzierungen verstehen sich gemäß Rangliste einschließlich gespeicherter Projektversionen und als unbestückt markierter Symbole.

## A · Häufig verwendete Teile mit eigener Footprint-Geometrie

Die Reihenfolge folgt der Zahl der Platzierungen. Bei geometrisch identischen Pads oder Varianten derselben bekannten physischen Bauform zählt das häufiger verwendete Teil. So teilen sich `C0603` und `R0603` im Inventar dieselbe Padgeometrie. `R0805` und `R0805_NEW` wurden für den Aufnahmeplan als eine Widerstandsbauform zusammengefasst. 0402-Kondensator und 0402-Widerstand bleiben wegen ihrer unterschiedlichen Padlayouts und sichtbaren Körper getrennt. Bei Gleichstand folgt die Auswahl überwiegend der Rangliste. Für den letzten Platz mit sechs Verwendungen hat TOLL-8L Vorrang vor einem zusätzlichen SOP-8, weil es das Bildspektrum stärker erweitert.

| LCSC | Bauteil | Gehäuse für die Aufnahme | Platzierungen | Bestellmenge | Aufnahme |
|---|---|---|---:|---:|---|
| `C96446` | CL10A106MA8NRNC | MLCC 0603 | 140 | 220 | Standard |
| `C45783` | CL21A226MAQNNNE | MLCC 0805 | 84 | 20 | Standard |
| `C17414` | 0805W8F1002T5E | Widerstand 0805 | 36 | 100 | Standard |
| `C307331` | CL05B104KB54PNC | MLCC 0402 | 24 | 50 | Kleine Kontaktflächen |
| `C2128` | 1N4148WS | SOD-323 | 22 | 50 | Kathodenmerkmal prüfen |
| `C487445` | VKML2102A221MV | Elko Ø 12,5 mm | 22 | 45 | Standbild, dann geeigneten Tip prüfen |
| `C7502713` | DSK210 | SOD-123FL | 20 | 20 | Flache Anschlüsse und Polarität |
| `C2858866` | MTP2920-100MC | Leistungsspule 28 × 27 × 21,5 mm | 18 | 10 | Standbild zuerst |
| `C108769` | XT30UPB-F30.G.Y | XT30, Through-Hole | 17 | 20 | Standbild, separate Aufnahme mit Halterung |
| `C25744` | 0402WGF1002TCE | Widerstand 0402 | 12 | 100 | Kleine Kontaktflächen |
| `C2286` | KT-0603R | LED 0603 | 10 | 100 | Polungsmerkmal prüfen |
| `C2915632` | SMTSO3015CTJ | Distanzbolzen Ø 5,6 mm | 10 | 20 | Standbild zuerst, rotationssymmetrisch |
| `C485687` | AOD66923 | MOSFET TO-252-2 / DPAK | 9 | 40 | Kühlfahne und asymmetrische Anschlüsse |
| `C41415578` | ZEMS0603-4R7M | Spule 7 × 6,6 mm | 8 | 10 | Anschlussflächen und Reflexe |
| `C844087` | WSLP2010R0100FEA | Shunt 2010 | 8 | 10 | Breite Metallkontakte |
| `C2843547` | M1601B | SOT-23-3, Körper 1,6 mm breit laut Footprint | 7 | 5 | Zwei gegen einen Anschluss |
| `C151135` | 0466001.NRHF | Sicherung 1206 | 6 | 20 | Kontaktflächen und Reflexe |
| `C2880035` | CD43 820M 82UH | Spule CD43, 4,5 × 4 mm | 6 | 100 | Runde Bauform |
| `C144198` | MCP4725A0T-E/CH | SOT-23-6 | 6 | 20 | Zwei Reihen mit je drei Anschlüssen |
| `C22385347` | SP40N01GTO | MOSFET TOLL-8L | 6 | 30 | Großer freiliegender Metallbereich |

Die große MTP2920-Spule, den hohen Elko, den XT30 und den Distanzbolzen zuerst im Stand erfassen. Für eine Aufnahme als *gehaltenes* Teil brauchen sie einen passenden Tip oder eine Halterung und einen separat geprüften Aufnahmeweg. Standbilder bleiben als Geometriereferenz gekennzeichnet. Falls der Schwerpunkt zunächst ausschließlich auf gehaltenen SMD-Teilen liegt, sind MX5052SL (`C22396835`, 6 Platzierungen), ASR-M-3-0.5F (`C469426`, 4) und SMF100CA (`C2943837`, 3) mögliche Ersatzkandidaten. Ihre Ähnlichkeit zu bereits erfassten Gehäusen ist bei der Auswahl zu berücksichtigen.

## B · Ergänzende Bauformen und anspruchsvolle Unterseiten

Diese Auswahl ergänzt A um einen schmaleren SOT-23-MOSFET, einen SOT-353, weitere Spulen, zwei Mikrocontroller und ein Funkmodul. Die übrigen Teile decken Exposed Pads, dichte Anschlussreihen, flache Kontaktflächen und andere Orientierungshinweise ab. Gängige Bauformen können dabei mit verschiedenen Körpermaßen vorkommen. Für 37 der 40 Teile gibt es eine KiCad-Zuordnung. Ihre Padgeometrien sind im Inventar verschieden. Für die drei Teile ohne KiCad-Zuordnung dient die Bestellliste als Gehäusereferenz.

| LCSC | Bauteil | Gehäuse für die Aufnahme | Platzierungen | Bestellmenge | Aufnahme |
|---|---|---|---:|---:|---|
| `C6961` | TL072CDT | SOIC-8 schmal | 2 | 10 | Erste Datum-Paarserie |
| `C9864` | TPS5430DDAR | SOIC-8 mit EP | 2 | 15 | Zweite Datum-Paarserie |
| `C22469448` | HL3400 | MOSFET SOT-23-3, Körper 1,3 mm breit laut Footprint | 6 | 40 | Schmalere Variante zum SOT-23-3 in A |
| `C672154` | DMN32D2LDF-7 | MOSFET-Array SOT-353 | 1 | 10 | Kleine asymmetrische Anschlussanordnung |
| `C46594346` | FTC160808S3R3MBCA | Chipspule 0603 | 2 | 15 | Dunkler Körper und kleine Kontakte |
| `C135265` | SMNR4020-68UH | Spule 4 × 4 × 2 mm | – | 100 | Quadratischer Körper |
| `C5349681` | APH0530T2R2M | Spule 5,4 × 5,2 mm | 2 | 25 | Kontaktgeometrie einer anderen Baugröße |
| `C2847560` | MDA1050-3R3M | Spule 10 × 11 mm | – | 20 | Große abgeschirmte SMD-Spule |
| `C393540` | APM32F103C8T6 | MCU LQFP-48, 7 × 7 mm | – | 5 | Vier Anschlussreihen |
| `C15742` | STM32F405RGT6 | MCU LQFP-64, 10 × 10 mm | 2 | 8 | Vier Anschlussreihen mit höherer Pinzahl |
| `C3040594` | ESP32-S2-SOLO-2-N4 | ESP32-S2-Funkmodul, SMD-41P laut Einkauf | 3 | 10 | KiCad-Zuordnung verweist auf S3-WROOM. Footprint vor Pose-Label prüfen |
| `C2891839` | AMS1117-3.3 | SOT-223-3 | – | 10 | Kühlfahne als Richtungsmerkmal |
| `C43862` | TPS55340PWPR | HTSSOP-14-EP | – | 5 | Feines Raster mit Exposed Pad |
| `C2842775` | BQ25303JRTER | WQFN-16-EP, 3 × 3 mm | 1 | 25 | Kontaktflächen ohne sichtbare Beinchen |
| `C967633` | LSM6DS3TR-C | LGA-14, 2,5 × 3 mm | 2 | 5 | Kleines Raster unter dem Gehäuse |
| `C601650` | BQ7692003PWR | TSSOP-20 | 2 | 3 | Feines Raster ohne EP |
| `C42379244` | EL357N(C)(TA)-G | Optokoppler SOP-4, 2,54-mm-Raster | – | 35 | Wenige breite Pins und große Spannweite |
| `C2682774` | X32258MSB4SI | Quarz 3225-4P | 2 | 10 | Vier Kontaktflächen auf kleiner Unterseite |
| `C2688874` | BVN-Z-R0005-1.0 | Vierpol-Shunt 1216 | 5 | 15 | Vier Metallflächen und starke Reflexe |
| `C7420361` | SS220 | SMA / DO-214AC | 5 | 20 | Größere polare Diode |

## Start und Nutzen für das Modell

1. **Zuerst die beiden SOIC-Paare aus B.** Je zwei physische TL072CDT mit `C6961`, danach zwei TPS5430DDAR mit `C9864` auf den Datum-Plätzen aufnehmen. Getrennte Serien-IDs verwenden. Dazu passende leere Tips im gleichen Bottom-Setup sichern. Der Datum-Paarablauf ist auf diese beiden SOIC-8-Varianten ausgelegt.
2. **Danach A in vergleichbaren Tip- und Größenblöcken aufnehmen.** Pro Gehäuse mehrere unabhängige Picks und sichtbare Drehungen erfassen. Jede Art von Fehlpick oder leerem Tip separat beschriften. Bei ausgelassenen oder unpassenden Teilen den Grund am Datensatz festhalten.
3. **B für den Testpick gezielt einplanen.** Für ausgewählte Gehäuse eine bestätigte Referenzaufnahme sowie mindestens einen separaten Pick bei bekannter Drehung vorsehen. Für den Nachweis der Übertragbarkeit einige ganze Gehäusegeometrien aus dem allgemeinen Training heraushalten. Die Testpick-Referenz und die anschließenden Prüfaufnahmen gehören zu verschiedenen Picks. Eine eindeutige Pin-1-Orientierung setzt ein sichtbares Merkmal oder eine separat bestätigte Zuführorientierung voraus.
