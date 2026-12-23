# OpenPnP – Arbeitsplan

## Rust-Port

Ziel ist ein vollständiger Windows-x64-Port von OpenPnP in Rust mit
MSI-Auslieferung und **0 Java-Dateien im Branch**. Bestehende
Maschinenkonfigurationen, Jobs, Bauteil- und Paketdaten müssen weiter
funktionieren. Der Ausgangscommit hatte 795 Java-Dateien. Der aktuelle Stand
hat 510 im Arbeitsbaum: 286 Java-Dateien wurden entfernt, eine gemeinsame
Wizard-Basisdatei kam hinzu (285 Netto-Löschungen); zuletzt entfielen
`SimpleOcr`/`OcrUtils`, `MjpgCaptureCamera` mit Wizard sowie
`DetectCircularSymmetry`.

**Fokus:** Es geht um den allgemeinen OpenPnP-Port, nicht um Blade10, eine
einzelne Leiterplatte oder eine bestimmte Maschine. Zuerst wird die Struktur
des Programms portiert. Danach folgen die einzelnen Funktionen. Eine konkrete
Maschine dient nur als Kompatibilitätstest, nicht als Entwurfsziel.

### Nächste Schritte in dieser Reihenfolge

1. **Programmstruktur und Architektur nach Rust portieren.**
   - Die zentrale Anwendungsstruktur aus Java (`Main`, `Configuration`,
     `model`, `spi`, `machine`, `vision`, `gui`) in klare Rust-Module
     übertragen.
   - Verantwortlichkeiten trennen: Start und Konfiguration, Core-Modell,
     Maschinen- und Hardware-Schnittstellen (SPI), Vision, Jobausführung,
     Desktop-Oberfläche und CLI.
   - Bestehende Rust-Module (`src/machine.rs`, `src/job.rs`, `src/feeder.rs`,
     `src/camera*.rs`, `src/controller.rs`, `src/motion.rs`, `src/runtime/`,
     `src/desktop/`) in diese Struktur einordnen und gemeinsame Typen statt
     verstreuter Sonderlösungen nutzen.
   - Offene Strukturentscheidungen dokumentieren, bevor Feature-Code
     verschoben wird.
2. **Core-Modell und Konfiguration portieren.**
   - `Configuration` als zentrale geladene OpenPnP-Konfiguration aufbauen:
     `machine.xml`, `parts.xml`, `packages.xml`, `boards.xml`, `panels.xml`,
     `vision-settings.xml` und Jobdateien.
   - Zentrale Modeltypen aus `org.openpnp.model` schrittweise portieren:
     Einheiten und Längen, `Part`, `Package`, `Board`, `Panel`, `Placement`,
     `Job`, `Fiducial`, `VisionSettings` und zugehörige XML-Kompatibilität.
   - Bestehende XML-Klassennamen und gespeicherte Konfigurationen lesbar
     halten. Laden, Validieren und verlustfreies Speichern mit Tests abdecken.
3. **Desktop-Shell und MainFrame-Struktur portieren.**
   - Die Rust-Desktop-Anwendung an die Panel- und Menüstruktur von
     `MainFrame` annähern: Job, Panels, Boards, Parts, Packages, Vision,
     Feeders, Machine Setup, Issues and Solutions und Log.
   - Vorhandene Rust-Funktionen in diese Shell einhängen und fehlende
     Panels als klaren Portierungsstand kennzeichnen.
   - Menüs, Konfigurationswechsel, Dialoge und gemeinsame Zustandsverwaltung
     von der einzelnen Jobansicht trennen.
   - **Hinweis zur Oberfläche:** Die aktuelle eframe/egui-Oberfläche wird als
     unzureichend bewertet. Die neue Desktop-Oberfläche wird mit egui/eframe
     neu aufgebaut; Entscheidung und Plan stehen im Abschnitt „Neue
     Desktop-Oberfläche“.
4. **Allgemeine OpenPnP-Funktionen bereichsweise portieren und Java abbauen.**
   - Reihenfolge: Controller und Treiber, Achsen und Bewegung, Feeder und
     Zuführung, Kameras und Vision, Düsen und Düsenwechsel, Kalibrierung und
     Einrichtung, Jobprozessor und Platzierung.
   - Pro Bereich die Java-Klassen, Rust-Ersatz, verbleibende Aufrufer und
     Tests festhalten. Java erst entfernen, wenn Aufrufer, Registrierung und
     ersetzte Tests umgestellt sind.
   - Gespeicherte XML-Klassennamen bleiben in Rust lesbar.
5. **JVM-freien Endstand prüfen.**
   - Java-Einstiege (`Main.java`, `MainFrame.java`), Maven und die alte
     Installer-Kette entfernen, sobald die restlichen Aufgaben abgedeckt sind.
   - Abnahme erst bei leerer Ausgabe von `git ls-files '*.java'` und
     nachgewiesenem JVM-freiem Windows-Build, Tests, Installation, Start und
     allgemeinem Bestückungsablauf.

**Nach jedem zusammenhängenden Arbeitspaket diese Liste aktualisieren.**
Pro Paket die tatsächlich entfernten Java-Dateien, die verbleibende Anzahl
aus `git ls-files '*.java'`, Commit, Prüfnachweis und den nächsten offenen
Schritt festhalten. Rust-Code ohne Java-Löschung als Portierung oder
Vorbereitung verbuchen, nicht als Java-Abbau. Tests bei Bedarf gebündelt
unter Windows ausführen. macOS und Linux liegen außerhalb dieses Port-Auftrags.

### Neue Desktop-Oberfläche (Entscheidung: egui/eframe)

**Nutzeranforderung (21. Dezember 2026):** Die aktuelle OpenPnP-Oberfläche ist
unzureichend („terrible“). Für den Rust-Port wird eine neue Desktop-Oberfläche
gewünscht. Die bestehende eframe/egui-Oberfläche in `src/desktop/` (eframe
0.31.1 mit egui/glow) soll nicht als endgültige Oberfläche weiter ausgebaut
werden; sie wird mit egui/eframe neu aufgebaut.

**Entscheidung (21. Dezember 2026):** Der Nutzer hat **egui/eframe** für die
neue Desktop-Oberfläche gewählt. Gründe: Der aktuelle Build-Pfad und die
vorhandene Rust-Logik bleiben nutzbar, es gibt keine WebView und keine
Website-Oberfläche, und mit `egui_dock` (andockbare Panels), `egui_extras`
(virtualisierte Tabellen) sowie `egui_plot` (Live-Diagramme) stehen passende
Bausteine bereit. Die direkte Bildanzeige eignet sich für Kamera und Vision.
Alternativen (iced, Slint, GPUI sowie Dioxus Desktop und experimentelle
Toolkits) wurden geprüft und für diesen Umbau verworfen. egui bleibt eine
0.x-Reihe; die neue Oberfläche braucht daher einen klaren Aufbau, ein eigenes
Theme und Versionspflege. Die Bausteine müssen vor dem Hinzufügen mit Rust 1.85
und dem vorhandenen eframe/egui 0.31.1 abgestimmt werden.

- **Ziele und Mindestanforderungen:** native Windows-x64-Desktop-Anwendung
  (keine Website/Web-Oberfläche), vereinbar mit Rust 1.85, dem aktuellen
  GNU-Build und dem späteren MSVC-Build, GPL-3-kompatible Abhängigkeiten,
  Arbeitsoberfläche mit mehreren Panels/Menüs, datendichten Tabellen und
  Formularen, Zoom/Pan für Job-/Board-Vorschau, Live-Kamera- und
  Vision-Bildanzeige mit Overlays, Dialoge/Wizards, Tastenkürzel,
  Drag-and-drop und Dateiauswahl sowie Hintergrund-Threads mit
  Fortschritt/Abbruch für Job, Kamera und Maschineneinrichtung.
- **Abzudeckende OpenPnP-Bereiche:** Job/Placements bearbeiten und ausführen,
  Boards/Panels, Parts/Packages, Feeders, Vision/Pipelines, Machine Setup,
  Issues and Solutions und Log. Die aktuelle Oberfläche ist in vielen
  Konfigurationsbereichen nur lesend (Parts, Packages, Vision, Feeders,
  Machine Setup); Bearbeitung und Java-Wizards fehlen. Boards/Panels zeigen
  Modelldaten, aber keine vollständige Bearbeitung. Jobbearbeitung,
  Offline-Simulation, Live-Lauf, Kamera-Fenster und einfache
  Maschineneinrichtung sind vorhanden.
- **Bausteine und Versionen:** eframe/egui 0.31.1 mit dem `glow`-Renderer und
  `rfd` 0.15.3 bleiben die Basis; ein Wechsel auf wgpu ist nicht geplant, damit
  der GNU-Build stabil bleibt. Passend zu egui 0.31.1 werden exakt
  `egui_extras = 0.31.1` (virtualisierte Tabellen),
  `egui_plot = 0.32.1` (interaktive Diagramme) und `egui_dock = 0.16.0`
  (Andock-Panels, optional mit `serde` für Layoutzustand) gewählt; alle drei
  kommen hinter das bestehende Feature `desktop`. Die Versionen werden in
  Phase 1 mit `Cargo.lock` und Rust 1.85 geprüft. egui 0.32.3 wäre die letzte
  noch mit Rust 1.85 kompatible Generation, ist für den Umbau aber nicht
  nötig; egui 0.33 oder neuer verlangt mindestens Rust 1.88. Abhängigkeiten
  mit `windows-sys >= 0.61` werden vermieden, weil der Windows-GNU-Build damit
  Linkerprobleme bekommen kann.
- **Zielstruktur:** `main.rs` bleibt für eframe-Start, Fenster und Laden des
  CLI-Pfads zuständig. Neu entstehen `app.rs` (`DesktopApp`,
  `eframe::App::update`, Tastenkürzel, Befehlsschleife), `state.rs`
  (testbarer Sitzungszustand: Konfiguration, Job, bearbeitete Änderungen,
  Auswahl, Filter, Simulation, Aufgabenstatus; UI-Zustand: Dock-Baum, Tabs,
  Dialoge, Zoom/Pan, Tabellensortierung), `commands.rs` (`AppCommand`, damit
  Menüs, Werkzeugleiste, Kürzel und Panels Aktionen sammeln und erst nach dem
  Zeichnen anwenden), `theme.rs`, `dock.rs` (`PanelTab`,
  Standard-`DockState`, Layout zurücksetzen), `panels/` (Job, Boards, Panels,
  Parts, Packages, Vision, Feeders, Machine Setup, Issues, Log, Simulation,
  Live-Lauf, Einrichtung), `widgets/` (Bildbetrachter mit Zoom/Pan/Overlays,
  Tabellen, Formularzeilen, Statusanzeige, Dialoge) und `tasks.rs`
  (Hintergrund-Threads mit `mpsc`, Fortschritt und Abbruch). Vorhandene Logik
  in `camera.rs`, `preview.rs` und `playback.rs` bleibt erhalten und wird als
  Panel-Inhalt eingebunden.
- **Standard-Arbeitsfläche:** Obere Menü- und Werkzeugleiste (Job öffnen,
  speichern, verwerfen, Journal wiederherstellen; Ansicht; Werkzeuge;
  Diagnose). Andockbarer Arbeitsbereich mit Platzierungstabelle links,
  Job-/Board-Vorschau in der Mitte, Platzierungsdetails und Issues rechts
  sowie Log, Offline-Simulation und Diagnose als untere Tabs. Kamera und
  Machine Setup sind Tabs oder eigene Fenster. Alle zehn bisherigen Bereiche
  bleiben über das Ansicht-Menü erreichbar; das Layout lässt sich zurücksetzen
  und wird nur im App-Zustand gespeichert, nie in Maschinen- oder Jobdateien.
- **Umbauplan in Phasen:**
  1. **Bestand und Sicherheitsnetz:** Verhalten der vorhandenen Dateien unter
     `src/desktop/` (`main.rs`, `shell.rs`, `job.rs`, `preview.rs`,
     `playback.rs`, `camera.rs`, `live_run.rs`, `setup.rs`) erfassen, die 26
     Desktop-Tests als Basis erhalten und die öffentlichen Schnittstellen aus
     `src/runtime/`, `src/job.rs` und `src/configuration.rs` nicht verändern.
     Die drei neuen Crates hinter `desktop` hinzufügen und mit
     `cargo check --locked --all-features`, Clippy und Tests unter Rust 1.85 /
     GNU prüfen; kein UI-Verhalten ändern. Danach gemeinsamen App-Zustand,
     Designregeln und Panel-Landkarte entwerfen. Kein Big-Bang-Umbau.
  2. **`shell.rs` in Module aufteilen:** Die etwa 3.400 Zeilen große Datei in
     App-Zustand/Router, Panel-Module (Job, Panels, Boards, Parts, Packages,
     Vision, Feeders, Machine Setup, Issues and Solutions, Log) und gemeinsame
     Widgets (Tabellen, Formulare, Dialoge, Statusleiste, Fehleranzeige)
     gliedern. Vorhandene Funktionen und Tests bleiben dabei erhalten.
  3. **Dock-Layout und Shell:** `egui_dock` als Arbeitsfläche einführen,
     Menüs, Werkzeugleiste, Tabs, andockbare Panel-Fenster sowie ein klares
     Theme aufbauen. Status-, Fortschritts- und Abbruchanzeige für
     Hintergrundaufgaben zusammenführen; Tastenkürzel, Dateidialoge und
     Drag-and-drop anbinden. Bestehende Simulations-, Live-, Setup- und
     Kamera-Fenster in das neue Layout überführen.
  4. **Panels und Formulare fertigstellen:** Parts, Packages, Vision, Feeders,
     Machine Setup sowie Boards/Panels und Job mit Bearbeitung, Validierung
     und Dialogen/Wizards ausbauen, soweit die Rust-Modelle das tragen. Fehlende
     Backend-Funktionen klar als Portierungsstand kennzeichnen statt falsche
     Bedienelemente zu zeigen. Issues and Solutions und Log anbinden.
  5. **Kamera, Vision und Live-Abläufe:** Zoom/Pan für Kamera- und
     Vision-Bilder mit Overlays, Pipeline-Vorschau und Live-Bildanzeige in das
     Dock-Layout einbinden. Lange Job-, Kamera- und Einrichtungsaufgaben über
     Hintergrund-Threads mit Fortschritt und Abbruch führen; der UI-Thread
     bleibt frei von blockierender Arbeit.
  6. **Tests und Abnahme:** Die 26 Desktop-Tests und die vorhandenen
     Integrationstests erhalten und um Zustands- und Panel-Tests ergänzen.
     `cargo test --locked --all-features`, Clippy und `cargo fmt --all --check`
     bestehen; GNU-Build jetzt und MSVC-Build später prüfen. Alte Oberfläche
     erst entfernen, wenn die neue Oberfläche die Abläufe übernimmt; die
     Oberfläche anschließend visuell prüfen und dokumentieren.
- **Stand 21. Dezember 2026 (Phase 1 umgesetzt, Commit `7e654033` und Push auf `codex/rust-port`):**
  `egui_extras 0.31.1`, `egui_plot 0.32.1` und `egui_dock 0.16.0` (mit `serde`)
  sind als optionale Abhängigkeiten hinter dem Feature `desktop` eingetragen
  und in `Cargo.lock` aufgelöst; eframe/egui 0.31.1 mit `glow`, `rfd` 0.15.3
  und der GNU-Build-Pfad bleiben unverändert. `src/desktop/shell.rs` ist
  mechanisch in die Module `boards_panels`, `feeders`, `format`, `issues_log`,
  `machine`, `parts_packages`, `tests`, `vision` und `widgets` unter
  `src/desktop/shell/` aufgeteilt; alle Labels, Reihenfolgen, Funktionen und
  die 10 Shell-Tests (26 Desktop-Tests) bleiben unverändert. Geprüft mit
  Rust 1.85.0: `cargo +1.85.0 test --locked --all-features` bestand mit 665
  Tests (0 Fehler), Clippy `--all-features --all-targets -- -D warnings`,
  `cargo +1.85.0 fmt --all --check` und `git diff --check` bestanden; zwei
  bestehende Clippy-1.85-Hinweise in `src/photon/protocol.rs` und
  `src/vision/pipeline_exec.rs` wurden ohne Verhaltensänderung behoben. Es
  wurden keine Java-Dateien entfernt; verbleibend: 585. Die Desktop-Oberfläche
  wurde nicht visuell geprüft.
- **Stand 21. Dezember 2026 (Phase 2 umgesetzt, Commit `878fb2d3` und Push auf `codex/rust-port`):**
  `src/desktop/state.rs` trennt `SessionState` (Konfiguration, Job, bearbeitete
  Platzierungen, Simulation, Kamera, Live-Lauf/Einrichtung) von `UiState`
  (Dock-Layout, Suche, Filter, Auswahl, Vorschau, ausstehende Navigation).
  `src/desktop/commands.rs` sammelt UI-Aktionen als `AppCommand` in einer
  `CommandQueue` und wendet sie nach dem Zeichnen an; `main.rs` nutzt dafür
  `Deref` auf `SessionState`, damit die 26 bestehenden Desktop-Tests erhalten
  bleiben. `src/desktop/theme.rs` enthält Palette, Schrift/Visuals und
  Dock-Stil; `src/desktop/dock.rs` definiert `MainPanel` und das
  `egui_dock`-Standardlayout (Job mittig, links Parts/Packages/Feeders, rechts
  Boards/Panels/Vision/Machine Setup, unten Issues and Solutions/Log) mit
  Wiederherstellung geschlossener Tabs und Layout-Reset. `shell.rs` und die
  Panel-Module zeichnen in Dock-Tabs; die Werkzeugleiste hat ein View-Menü für
  alle Panels und „Reset layout“. Geprüft mit Rust 1.85.0 auf
  `x86_64-pc-windows-gnu`: `cargo +1.85.0 test --locked --all-features`
  bestand mit 675 Tests (0 Fehler), davon 36 Desktop-Tests (26 bestehende und
  10 neue für Zustand, Befehle, Theme und Dock); Clippy
  `--all-features --all-targets -- -D warnings`, `cargo +1.85.0 fmt --all
  --check` und `git diff --check` bestanden. Es wurden keine Java-Dateien
  entfernt; verbleibend: 585. Die neue Oberfläche wurde nicht visuell geprüft.
- **Stand 21. Dezember 2026 (Phase 3 umgesetzt, Commit `a902b734` und Push auf `codex/rust-port`):**
  `MainPanel` enthält zusätzlich `Simulation`, `LiveRun`, `Setup` und `Camera`
  (14 Tabs); das Standardlayout zeigt sie rechts (Camera, Setup) und unten
  (Simulation, Live Run). Die bisherigen Fenster „Offline simulation“,
  „Run job on machine“, „Machine setup“ und „Camera preview“ zeichnen als
  Dock-Tabs statt als eigene Fenster. `CameraWindow::tick` und
  `show_panel`, `LiveRun::poll` und `show_panel` sowie `SetupJog::poll` und
  `show_panel` trennen Hintergrundabfrage und Darstellung; Tab-Schließen
  räumt Kamera-, Simulations-, Live- und Setup-Zustand auf, Job, Live-Lauf
  und Setup sind während laufender Aufgaben nicht schließbar. Die
  Werkzeugleiste öffnet den passenden Tab für Simulation, Live-Lauf,
  Maschineneinrichtung und Kamera; eine Statusleiste unten zeigt laufende
  Live- und Setup-Aufgaben mit Fortschritt, Abbrechen/Stopp und
  „Show“-Schaltflächen. Der Simulations-Export läuft über
  `AppCommand::ExportSimulation`, der Abbruch über `CancelLiveRun`. Geprüft
  mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`: `cargo +1.85.0 test --locked
  --all-features` bestand mit 677 Tests (0 Fehler), davon 38 Desktop-Tests
  (36 bestehende und 2 neue für Dock-Befehl und Kamera-Panel); Clippy
  `--all-features --all-targets -- -D warnings`, `cargo +1.85.0 fmt --all
  --check` und `git diff --check` bestanden. Es wurden keine Java-Dateien
  entfernt; verbleibend: 585. Die Oberfläche wurde nicht visuell geprüft.
- **Stand 21. Dezember 2026 (Phase 3 visuell geprüft, Commit `d4d31173` und Push auf `codex/rust-port`):**
  Die Desktop-Oberfläche wurde unter Windows x64 GNU mit isolierten Kopien
  der Konfiguration (`%USERPROFILE%\.openpnp2`-XML-Dateien) und der
  Beispieljobs `pnp-test` und `EAT001` gestartet und per Screenshot geprüft;
  Originale und Kopien blieben unverändert, es entstanden keine Job-,
  Journal- oder Lock-Dateien. Behoben wurden: helles System-Theme (erzwungenes
  dunkles Theme über `Context::set_theme(Theme::Dark)`, vollständige
  Widget-/Hintergrundfarben und bessere Kontraste), das unbalancierte
  Standardlayout (links 24 %, Mitte 50 %, rechts 26 %; rechts oben
  Boards/Panels/Vision, rechts unten Camera/Setup/Machine Setup, unten Issues
  and Solutions/Log/Simulation/Live Run), zu schmale Tab-Leisten
  (`minimum_width` 48, dunklere Tab-Leiste, sichtbare Trenner), gequetschte
  Job-Platzierungsliste (235/185 px, umgebrochene Seitenfilter), überlaufende
  Kamera-Bedienelemente (umgebrochene Zeilen, 200-px-Auswahlfelder, kürzerer
  Leertext), fehlende Pfeilglyphen (`→` durch `->` ersetzt), veraltete
  Fenster-Texte („Tab“ statt „Fenster“) und lange Board-/Panel-Pfade
  (Dateiname im Titel, gekürzte Pfadzeilen mit Tooltip). Geprüft mit Rust
  1.85.0: `cargo +1.85.0 test --locked --all-features` bestand mit 679 Tests
  (0 Fehler), davon 40 Desktop-Tests; Clippy
  `--all-features --all-targets -- -D warnings`, `cargo +1.85.0 fmt --all
  --check` und `git diff --check` bestanden. Es wurden keine Java-Dateien
  entfernt; verbleibend: 585. Verbleibende Lesbarkeitsgrenze: breite
  Datentabellen (Parts, Packages, Feeders, Vision, Machine Setup,
  Boards/Panels) scrollen in schmalen Panels horizontal; das gehört zum
  Ausbau der Tabellen in Phase 4.
- **Stand 21. Dezember 2026 (helles Theme statt Dunkelmodus, Commit `fa355b1d` und Push auf `codex/rust-port`):**
  Auf Nutzerwunsch wurde der erzwungene Dunkelmodus durch ein helles Theme
  ersetzt: `Context::set_theme(Theme::Light)` und `Visuals::light()` mit
  hellem Hintergrund (236, 241, 245), nahezu weißen Panels (250, 251, 252),
  dunklem Text (28, 36, 44), dunklem Grau-Blau für Nebentext (78, 92, 104),
  dunklem Teal (0, 112, 100) und dunklem Amber (158, 82, 0) für Warnungen;
  Tab-, Button-, Auswahl- und Trennlinienfarben sowie die Theme-Tests wurden
  passend umgestellt. Vorschau-Gitter, Auswahl- und Fiduzialringe sowie die
  Farbe bereits platzierter Bauteile wurden für den hellen Hintergrund
  angepasst; die Kamera-Messmarke bekam einen weißen Halo. Mit isolierten
  Kopien der `%USERPROFILE%\.openpnp2`-Konfiguration und des Beispieljobs
  `EAT001` unter Windows x64 GNU per Screenshot geprüft (Hauptansicht,
  Fehlerleiste, Vision, Setup, Machine Setup, Live Run, Auswahl); Originale
  und Kopien blieben unverändert, keine Job-, Journal- oder Lock-Dateien,
  temporäre Dateien entfernt. Geprüft mit Rust 1.85.0: `cargo +1.85.0 test
  --locked --all-features` bestand mit 679 Tests (0 Fehler), davon 40
  Desktop-Tests; Clippy `--all-features --all-targets -- -D warnings`,
  `cargo +1.85.0 fmt --all --check` und `git diff --check` bestanden. Es
  wurden keine Java-Dateien entfernt; verbleibend: 585.
- **Stand 21. Dezember 2026 (Phase 4 umgesetzt, Commit `8efc772d` und Push auf `codex/rust-port`):**
  Gemeinsame Tabellen- und Formularbausteine in
  `src/desktop/shell/widgets.rs` (virtualisierte `egui_extras`-Tabellen mit
  größenänderbaren Spalten, gekürzten Zellen mit Tooltip, Zeilenauswahl,
  Suchfeld, umgebrochenen Detailformularen mit Zeilenumbruch für lange IDs
  und Pfade, Validierungshinweisen und eigenem ID-Bereich pro Tabelle) sowie
  `PanelState` in `state.rs` (persistente Filter/Auswahl je Panel und
  Machine-Abschnitt; Reset beim Konfigurationswechsel). Parts, Packages,
  Feeders, Vision, Machine Setup sowie Boards/Panels sind auf
  Master-Detail-Tabellen mit Suchfilter, Detailformularen und
  Validierungswarnungen umgebaut (fehlende Teile/Pakete, unbekannte Höhen,
  fehlende kompatible Tipps, Pipeline-Validierung, fehlende
  Treiber/Achsen/Düsen/Tips, ungültige Platzierungen); Machine Setup hat
  einen umgebrochenen Abschnittswähler für Konfiguration und
  Referenzeinträge. Lange Zellen werden in Tabellen gekürzt und per Tooltip
  sowie im Detailformular vollständig lesbar; breite Raster wurden entfernt.
  Bearbeitung ist weiterhin nicht angeschlossen und in den Panels klar als
  Portierungsstand markiert (für Boards/Panels existieren Rust-XML-Helfer,
  aber keine Dialoge/Wizards; Parts/Packages/Vision/Machine haben noch keine
  Schreib-Backends). Visuell mit isolierten Kopien der
  `%USERPROFILE%\.openpnp2`-Konfiguration, des Beispieljobs `EAT001` und
  einer Kopie von `pnp-test`-Board/-Panel in temporärer Konfiguration unter
  Windows x64 GNU per Screenshot geprüft (Parts, Packages, Feeders, Vision,
  Boards, Panels, Machine Setup, Zeilenauswahl, Validierung); dabei
  Tabellenhöhe bei wenigen Zeilen, Umbruch langer IDs/Pfade und
  Widget-ID-Kollisionen mehrerer Tabellen in Machine Setup behoben. Originale
  und Kopien blieben unverändert, keine Job-, Journal- oder Lock-Dateien,
  temporäre Dateien entfernt. Geprüft mit Rust 1.85.0: `cargo +1.85.0 test
  --locked --all-features` bestand mit 692 Tests (0 Fehler), davon 53
  Desktop-Tests (40 bestehende und 13 neue für Tabellen-/Detail-Helfer und
  Panels); Clippy `--all-features --all-targets -- -D warnings`,
  `cargo +1.85.0 fmt --all --check`, `git diff --check` und der GNU-Build
  bestanden. Es wurden keine Java-Dateien entfernt; verbleibend: 585.
- **Stand 21. Dezember 2026 (Verlustfreie Konfigurationsbearbeitung, Paket 1: Boards/Panels und Parts/Packages, Commit `836cd7ef` und Push auf `codex/rust-port`):**
  In `src/configuration/edit.rs` wurden verlustfreie XML- und Dateihelfer für
  `parts.xml` und `packages.xml` ergänzt (`PartValues`, `PackageValues`,
  `add/update/remove_part`, `add/update/remove_package` mit `_xml`-Varianten,
  Validierung und `From<&Part>`/`From<&Package>`). Geändert werden nur Felder,
  deren Modellwert sich ändert; Kommentare, unbekannte Attribute/Elemente,
  Legacy-Klassennamen, Fußabdruck-Pads und unveränderte Zahlenformate bleiben
  byteweise erhalten. Paket-Updates decken Beschreibung, Tape-Angabe,
  Vakuum-/Blow-off-Werte, Körpermaße/Einheit und kompatible Tips ab; der
  `class`-Wert der Tip-Liste bleibt erhalten. Hinzufügen legt fehlende
  Katalogdateien mit Standardwurzel an, Ändern/Löschen verlangen die Datei.
  Schreibvorgänge sind atomar und validieren das vollständige Ergebnis vor dem
  Schreiben; Fehler lassen Dateien unverändert.
  In der Desktop-Oberfläche sind die Boards/Panels-Dialoge an die vorhandenen
  XML-Helfer angebunden: Referenz hinzufügen (mit Existenz-/Modellprüfung und
  Dateiauswahl), Referenz entfernen (mit Bestätigung), Name/Maße bearbeiten
  sowie ausgewählte Platzierung/Fiduzial bearbeiten (aktiviert, Teil, Rang,
  Kommentar, Fehlerbehandlung, Lage/Einheiten). Hinzufügen/Entfernen von
  Platzierungen/Fiduzialen, Panel-Kinder/Pseudo-IDs/Legacy-Felder und
  Lötpasten-Pads bleiben klar gekennzeichnet lesend. Parts und Packages haben
  Dialoge zum Hinzufügen, Bearbeiten und Löschen mit geprüfter Eingabe,
  Warnungen (fehlendes Paket, unbekannte Höhe, leere Tip-Liste) und der
  Java-Regel, dass Packages mit verwendenden Teilen nicht gelöscht werden;
  reine Legacy-Package-Zeilen ohne `packages.xml`-Eintrag sind geschützt.
  Pad-Geometrie bleibt beim Package-Edit unverändert. Erfolgreiche Änderungen
  laden die Konfiguration neu und wählen den geänderten Eintrag aus. Die
  Aktionsknöpfe in schmalen Panels umbrechen statt die Breite zu sprengen.
  Tests: neue Integrationstests `tests/configuration_parts_packages_edit.rs`
  (7 Tests) auf temporären Kopien von `JobProcessorTest` und der
  Standardkataloge aus `src/main/resources/config`; sie prüfen
  Hinzufügen/Ändern/Löschen, Verlustfreiheit von Kommentaren, Pads,
  Legacy-Klassen und unveränderten Einträgen, semantische No-op-Updates,
  Einheiten, fehlende Kataloge, Validierungsfehler ohne Dateiänderung und
  unveränderte Original-Fixtures. Dazu 8 neue Desktop-Tests (61 gesamt) für
  Dialogformulare, Referenzpfade, Löschschutz und temporäre Kataloge.
  Visuell auf isolierten Kopien der `%USERPROFILE%\.openpnp2`-Dateien,
  einer Kopie von `board.board.xml`, `pnp-test`-Board/-Panel und `EAT001`
  unter Windows x64 GNU geprüft: Teil `UI-TEST-PART` über den Dialog
  hinzugefügt (dynamische Warnung verschwindet nach Höhenänderung), Package
  `UI-TEST-PKG` mit Maßen und Tips hinzugefügt, Board-Name auf `UI board`
  geändert und neu geladen; Originalsha256sums unverändert, Kopien nur an
  den erwarteten Dateien geändert, keine Job-, Journal- oder Lock-Dateien,
  temporäre Daten entfernt. Der zuletzt ergänzte Knopfumbruch in schmalen
  Panels wurde gebaut, nach Trennung der Remote-Desktop-Sitzung aber nicht
  erneut visuell geprüft. Geprüft mit Rust 1.85.0: `cargo +1.85.0 test
  --locked --all-features` bestand mit 707 Tests (0 Fehler), davon 61
  Desktop-Tests; Clippy `--all-features --all-targets -- -D warnings`,
  `cargo +1.85.0 fmt --all --check`, `git diff --check` und der GNU-Build
  bestanden. Es wurden keine Java-Dateien entfernt; verbleibend: 585.
- **Stand 22. Dezember 2026 (Feeder-Cutover: Live-Verhalten, Bearbeitung und Java-Abbau, Commit `e107ab59` auf `codex/rust-port`):**
  - Live-Laufzeit: `ReferencePushPullFeeder` führt Live-Push/Pull-Bewegungen mit
    Feed-Optionen, Mehrteile-Zyklus, Aktuator/Peel-Off, Verzögerungen und
    Zählstand aus; `BlindsFeeder` unterstützt Abdecktypen/-aktionen,
    Pocket-Weiterzählung, Fiduzialkalibrierung und `CheckOpen`-Prüfung per
    Vision; LoosePart, AdvancedLoosePart und Heap nutzen die Head-Down-Kamera
    mit Pipeline-Auswertung und Pick-Korrektur; Drag/Lever nutzen
    Template-Matching mit AOI und Pick-Korrektur; Strip-Vision unterstützt
    Parallaxe und Auto-Setup; neue Pipeline-Stufe `FitEllipseContours`;
    Cursor-/Zustandspersistenz für PushPull, Blinds und Tray erweitert.
    Ereignisse und Loopback-Tests für PushPull, Blinds, Drag/Lever, Loose/Heap
    und Strip sind in `tests/live_feeders.rs`, `tests/drag_feeder.rs`,
    `tests/lever_feeder.rs`, `tests/feeder_java_removal.rs` sowie den
    Unit-Tests ergänzt.
  - Verlustfreie Bearbeitung: `src/configuration/edit.rs` bietet typisierte
    Feeder-Werte und `add/update/remove_feeder(_xml)` für alle 17 Klassen
    einschließlich Drag/Lever, Strip, PushPull, Blinds, Tray/RotatedTray,
    Photon, Heap und LoosePart/Varianten. Kommentare, unbekannte XML-Elemente,
    Legacy-Klassennamen, Einheiten und unveränderte Attribute bleiben erhalten;
    Slot-Platzhalter sind gegen Löschen geschützt. Das Feeders-Panel in
    `src/desktop/shell/feeders.rs` hat Dialoge zum Hinzufügen, Bearbeiten und
    Löschen mit klassenspezifischen Feldern, Validierung und Neuladen. 9
    Backend-Tests und 7 Feeder-Desktop-Tests (65 Desktop-Tests gesamt) prüfen
    Verlustfreiheit, Runden, Validierungsfehler und temporäre Kopien.
  - Java-Abbau: genau die 24 Dateien der Rentirement-Gruppe 9 wurden gelöscht
    (9 direkte Feeder-Klassen inklusive `StripTapeHoleDetector`, 11 Wizards,
    `ReferenceFeeder.java`, 3 Java-Tests). Die gemeinsame Basis
    `org.openpnp.spi.base.AbstractFeeder` wurde erweitert und die gemeinsame
    Wizard-Basis als neue Datei
    `src/main/java/org/openpnp/gui/support/AbstractFeederConfigurationWizard.java`
    erhalten; Aufrufer und Registrierungen in `ReferenceMachine`,
    `SimulationModeMachine`, `ReferenceNozzle`, `ReferencePnpJobProcessor`,
    `CalibrationSolutions`, `FeedersPanel`, `FeedersTableModel`, Neoden4,
    Pandaplacer und `FeederVisionHelper` sind umgestellt. Ein rigoroser
    Java-Quellenscan findet keine Codeverweise mehr auf die entfernten Klassen.
    `tests/feeder_java_removal.rs` prüft Dateiabwesenheit, den Scan und die
    weitere Lesbarkeit gespeicherter XML-Klassennamen.
  - Prüfnachweis mit Rust 1.85.0: `cargo +1.85.0 test --locked --all-features`
    bestand mit **740 Tests (0 Fehler)**, davon **65 Desktop-Tests**;
    `cargo +1.85.0 clippy --locked --all-features --all-targets -- -D warnings`,
    `cargo +1.85.0 fmt --all --check` und `git diff --check` bestanden.
    Verbleibende Java-Quellen unter `src/main/java` und `src/test/java` (555
    Dateien) übersetzen mit `javac` gegen `target/lib/*` ohne Fehler (nur
    Deprecation-Warnungen). Keine reale Maschinen-/Feederhardwareabnahme; die
    neuen Dialoge wurden nicht visuell in einer laufenden Desktop-Sitzung
    geprüft.
  - Verbleibende bekannte Lücken: `SimpleOcr`/OCR-Aktionen (Blinds-Array-Label,
    PushPull-OCR) bleiben im Live-Pfad eng abgelehnt; die mechanische
    Heap-Sequenz mit Rühr-/Stocher-/Dropbox-/Vakuumlogik ist noch nicht
    portiert (Heap-Live nutzt die Bildfindung und Pick-Korrektur); PushPull-
    Kalibrierung korrigiert die Pick-Pose, verschiebt aber noch nicht die
    vorberechneten Push/Pull-Feed-Koordinaten und persistiert keine
    Kalibrierungsstatistik; Drag/Lever-Vision korrigiert die Pick-Pose, nicht
    den Feed-Start. Reale Feeder-/Slotbänke bleiben offen.
  - Java-Entfernung: **24 Dateien gelöscht** (1 gemeinsame Basis neu);
    verbleibend **562 Java-Dateien im Arbeitsbaum** (517 indizierte
    Hauptdateien + 1 neue Basis, 37 Tests, 6 Skript-Beispiele, 1 NozzleReplay).
    `git ls-files '*.java' | wc -l` liefert nach dem Commit 562. Kein Push.
**Stand 22. Dezember 2026 (Motion-Cutover: Live-Verhalten, Bearbeitung und Java-Abbau, Commit `604f4244` auf `codex/rust-port`):**
- Live-Laufzeit und Bewegung: `src/model/{driver,actuator}.rs`, `src/controller.rs`,
  `src/gcode.rs`, `src/motion.rs`, `src/motion_profile.rs`, `src/routes.rs` und
  `src/runtime/{actuator,live,live_plan,auto_feed}.rs` ersetzen Treiber-,
  Aktor- und Signaler-Logik. Live-Plan und Interlocks nutzen die
  Maschinengeschwindigkeit als nominelle Geschwindigkeit; Tip-Wechsel- und
  Backlash-Faktoren sowie Geschwindigkeitsbereiche sind angebunden.
  `motion_profile.rs` liest Motion-Profile und gespeicherte
  `<motion-planner>`-Konfiguration typisiert. `ControllerQuery` lädt doppelte
  `CONNECT_COMMAND`-Einträge tolerant und lehnt sie erst beim Start mit der
  erwarteten Meldung ab.
- Verlustfreie Bearbeitung und Desktop-Dialoge: `src/configuration/edit.rs`
  liest und schreibt Treiberwerte einschließlich
  `send-on-change-feed-rate`, `send-on-change-acceleration`,
  `send-on-change-jerk` und `firmware-configuration` verlustfrei. Die
  Maschinen-Dialoge in `src/desktop/shell/machine.rs` behalten beim
  Klassenwechsel die ursprüngliche ID, beim Aktor `original_head_id` und beim
  Treiber die Firmware-Konfiguration; Async-Schalter sind standardmäßig an;
  `Neoden4Signaler` ist bearbeitbar; der Interlock-Zustand zeigt ohne Angabe
  `SwitchedOn` und erhält unveränderte Auslassungen; der Geschwindigkeitshinweis
  nennt „Fraction 0..1 (1 = 100%)“; leere `DriverCommandForm`-Zeilen bleiben
  erhalten. Checkboxen für die Sende-über-Änderung-Optionen und eine
  schreibgeschützte Firmware-Konfigurationsanzeige sind ergänzt.
- Java-Abbau: genau **40 Dateien** gelöscht, davon die 39 Dateien der
  Rentirement-Gruppe G06 (5 Aktoren/Signaler direkt in `reference`, 11
  Treiber-Hauptklassen, 7 Treiber-Wizards, 1 Aktor samt Wizard, 2 Signaler
  samt Wizards, 6 Aktor-Wizards in `reference/wizards`, 4 Tests) und
  zusätzlich `GcodeDriverSolutions.java`. Aufrufer und Registrierungen in
  `NeoDen4Driver`, `NeoDen4FeederActuator`,
  `NeoDen4FeederActuatorConfigurationWizard`, `ContactProbeNozzle`,
  `ReferenceMachine`, `SimulationModeMachine`, `ActuatorSolutions`,
  `AxisSolutions`, `HeadSolutions`, `Solutions`, `AbstractActuator` und den
  Java-Tests sind umgestellt. `tests/motion_java_removal.rs` prüft
  Dateiabwesenheit, Quellenscan und weitere Lesbarkeit gespeicherter
  XML-Klassennamen.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **796 Tests (0 Fehler)**,
  davon **71 Desktop-Tests**; `cargo clippy --locked --all-features
  --all-targets -- -D warnings`, `cargo fmt --all --check` und
  `git diff --check` bestanden. Die 515 Java-Quellen unter `src/main/java` und
  `src/test/java` übersetzen mit `javac` gegen `target/lib/*` ohne Fehler
  (6 Warnungen). Der MSVC-Linker fehlt weiterhin, daher nur GNU-Build; reale
  Serial-/TCP-Controller und Aktoren wurden nicht getestet, die Dialoge nicht
  visuell in einer laufenden Desktop-Sitzung geprüft.
- Verbleibende bekannte Lücken: Der Live-Planer führt Bewegungen sequenziell
  ohne Lookahead/Interpolation aus; G-Code-Konsole, Treiber-/Planner-Wizards
  und Plannerschnittstellen fehlen in der Desktop-Oberfläche; `ScriptActuator`
  bleibt ohne Scripting-Engine abgelehnt; simulierte Transporte, Neoden4- und
  Sound-Signaler-Wiedergabe sowie Interlock-Geschwindigkeitsbegrenzungen je
  Düse außerhalb der Tip-Wechsel-Faktoren sind nicht live abgenommen.
- Java-Entfernung: **40 Dateien gelöscht**; verbleibend **522 Java-Dateien im
  Arbeitsbaum** (515 unter `src/main/java` und `src/test/java`, 6
  Skript-Beispiele, 1 `NozzleReplay`). `git ls-files '*.java' | wc -l` liefert
  nach dem Commit 522. Push auf `codex/rust-port`.
- **Nächster Schritt:** Java-Retirement-Karte unten: Feeder-Cutover (Rang 9)
  und Motion-Cutover (Rang 5, 39 Dateien plus `GcodeDriverSolutions.java`) sind
  umgesetzt. Nächster praktischer Kandidat sind **Kameras und
  Linsenkalibrierung** (Rang 7, 37 Java-Dateien); zuvor sind für die
  Vision-Feeder die fehlenden Stufen `SimpleOcr` und `DetectCircularSymmetry`
  zu portieren. Danach folgen Vision-Pipeline, Bottom-Vision/Service und
  Maschinen-Setup. Offene Motion-Restpunkte sind Lookahead/Interpolation,
  G-Code-Konsole und Planner-/Treiber-Wizards, Scripting-Engine und
  Hardwareabnahme. Offene Feeder-Restpunkte sind
  OCR-Integration, die vollständige Heap-Mechanik, PushPull-Feedkoordinaten-
  und Statistik-Kalibrierung sowie Hardwareabnahme. Daneben bleiben Phase 5
  (Kamera-/Vision-Zoom/Pan, Pipeline-Vorschau, Live-Bildanzeige,
  Hintergrund-Threads mit Fortschritt und Abbruch), Pad-Bearbeitung,
  ID-Umbenennungen mit Referenzprüfung sowie das Hinzufügen/Entfernen von
  Platzierungen offen.

**Stand 22. Dezember 2026 (Visuelle Prüfung der Motion-Dialoge, Commit `38896f48` auf `codex/rust-port`):**
- Sichtprüfung mit kopierter Konfiguration: Die Desktop-App wurde mit einer
  Kopie von `%USERPROFILE%\.openpnp2` unter Mesa/llvmpipe gestartet (die
  Hardware-OpenGL-Ausgabe blieb in dieser Sitzung weiß; kein App-Fehler).
  Geprüft wurden Treiber-, Aktor- und Signaler-Dialoge (Bearbeiten, Hinzufügen,
  Löschen) bei maximiertem Fenster (2560×1392) und im Standardfenster
  (1162×792), einschließlich Scrollen, Filterauswahl und Fehleranzeige. In der
  Kopie wurden dafür drei Test-Signaler (ActuatorSignaler, SoundSignaler,
  unbekannte Klasse) ergänzt; die echte Konfiguration blieb unverändert
  (sieben Dateien per SHA-256 geprüft), und es entstanden keine Job-, Journal-
  oder Sperrdateien.
- Behobene Layout- und Zustandsfehler:
  - Treiberdialog wuchs durch die lange monospace Firmware-Zeile auf ca.
    1432 px Breite; Firmware-Text und lange IDs/Scopes umbrechen jetzt,
    Firmware hat einen Volltext-Tooltip. Dialogbreiten sind auf 580/560/520 px
    (Löschen 480–520 px) begrenzt, die Scrollhöhe passt sich an die Fensterhöhe
    an, und Fehlermeldungen bleiben über dem sichtbaren Fußbereich.
  - Jedes Öffnen eines Dialogs erhält eine neue Generation für Fenster- und
    Scroll-ID; Scrollposition und Fenstergröße werden nicht mehr zwischen
    Einträgen oder Bearbeiten/Löschen geteilt, und die Scrollleiste liegt am
    Dialogrand statt mitten im Inhalt.
  - Die Auswahl in Aktor-, Treiber- und Signalerlisten folgt jetzt den sichtbar
    gefilterten Zeilen, sodass Bearbeiten/Löschen und Hinweise nie auf einen
    ausgeblendeten Eintrag zielen (visuell mit Filter `SIG_RUN` geprüft).
  - Klasse und Klassenname vorhandener Einträge sind schreibgeschützt (kein
    versehentliches Zurücksetzen der Einstellungen); die HTTP-/Script-/
    Thermistor-Felder hängen nur noch von der Klasse ab. Profilwert-Felder
    sind deaktiviert, solange „Set“ nicht gewählt ist; neue Interlock-Monitore
    starten mit `SwitchedOn`; Geschwindigkeitsgrenzen zeigen den Hinweis
    dauerhaft im Label; alte Validierungsfehler verschwinden bei der nächsten
    Bearbeitung; „Set“ statt „Use saved location“ in neuen Dialogen.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **798 Tests (0 Fehler)**;
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Java wurde nicht
  geändert; verbleibend **522 Java-Dateien im Arbeitsbaum**. Kein Java-Abbau in
  diesem Schritt. Push auf `codex/rust-port`.

**Stand 22. Dezember 2026 (Modale Motion-Dialoge, Tab-Wechsel und Treiberfelder, Commit `7bb9a8d6` auf `codex/rust-port`):**
- Die Motion-Dialoge (Treiber, Aktor, Signaler; Bearbeiten, Hinzufügen, Löschen)
  nutzen jetzt `egui::Modal` mit blockierendem Hintergrund. Sie schließen über
  „Close“, „Cancel“, Klick auf den Hintergrund oder Escape. Beim Wechsel vom
  Tab „Machine Setup“ zu einem anderen Tab oder beim Schließen des Tabs wird
  der Dialogzustand über einen Sichtbarkeitsmarker pro egui-Pass verworfen;
  beim Zurückwechseln erscheint kein alter Dialog und keine alte
  Scrollposition. Die bisherige Breiten-, Scroll- und Fehlerbegrenzung bleibt
  erhalten; die Scrollhöhe ist auf `(Fensterhöhe - 230).clamp(120, 580)`
  angepasst.
- Abgleich aller `DriverValues`-Felder mit dem Treiberdialog: Acht zuvor nur
  erhaltene, aber nicht bearbeitbare Einstellungen haben jetzt Eingabefelder:
  Backlash-Offset X/Y/Z/R, Nicht-Rechtwinkligkeitsfaktor,
  Backlash-Vorschubfaktor, Unendlich-Timeout (ms) sowie Homing-Fiducial
  (Einheiten und X/Y/Z/R mit „Set“). Leere optionale Felder bleiben `None`;
  vorhandene Werte werden verlustfrei geschrieben. Die Firmware-Diagnose
  (`detected-firmware`, `reported-axes`, `configured-axes`) bleibt absichtlich
  schreibgeschützt; `relative-deviation`/`variable` der Send-on-Change-Elemente
  bleiben unverändert erhalten. Keine Backend-Änderung nötig.
- Neue Tests: `motion_dialog_closes_when_machine_setup_is_not_visible`
  (Sichtbarkeit, Tabwechsel, explizites Schließen),
  `driver_dialog_edits_preserved_geometry_timeout_and_homing_fields`
  (Laden, No-op-Roundtrip, Bearbeiten, Validierungsfehler, leere Optionalfelder)
  und `edits_preserved_driver_backlash_geometry_timeout_and_homing_fields`
  (verlustfreie XML-Roundtrips im Backend). Nicht in diesem Durchgang visuell
  geprüft; die Sichtprüfung bezieht sich auf Commit `38896f48`.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **801 Tests (0 Fehler)**;
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Java wurde nicht
  geändert; verbleibend **522 Java-Dateien im Arbeitsbaum**. Kein Java-Abbau in
  diesem Schritt. Push auf `codex/rust-port`.

**Stand 22. Dezember 2026 (Sichtprüfung der Motion-Dialoge und Layoutkorrekturen, Commit `1c4412a2` auf `codex/rust-port`):**
- Sichtprüfung mit kopierter Konfiguration: Die Desktop-App wurde mit einer
  Kopie von `%USERPROFILE%\.openpnp2` unter Mesa/llvmpipe gestartet und im
  Standardfenster (1162×792) sowie maximiert (2560×1392) bedient. Geprüft
  wurden Bearbeiten, Hinzufügen und Löschen von Treiber- und Aktordialog,
  Scrollen und Scroll-Reset beim Wiederöffnen, Validierungsfehler,
  Abbrechen/Close/Escape und der Tab-Klick bei offenem Dialog. Der Klick auf
  „Packages“ bei offenem Dialog schließt nur den Dialog; der aktive Tab bleibt
  „Parts“. Beim Wechsel Camera ↔ Machine Setup und zurück erscheint kein
  alter Dialog.
- Befund und Korrekturen:
  - Die Zeile X/Y/Z/R in `motion_location_row` (Homing-Fiducial im
    Treiberdialog, Head offsets im Aktordialog) ragte mit vier 72-px-Feldern
    und Standardabstand über die 360-px-Feldspalte hinaus. Die Felder sind
    jetzt 64 px breit mit 6 px Abstand; die Zeile bleibt einzeilig und endet
    mit ca. 8 px Abstand zur rechten Feldkante (in beiden Fenstergrößen
    geprüft).
  - Die Dialoge erhielten bisher bei jedem Öffnen eine neue `egui::Area`-ID.
    Dadurch lief beim ersten sichtbaren Frame ein Grid-Sizing mit fehlender
    ID-Zeile und überlappenden Klassenname-Zeilen. Bearbeiten-Dialoge nutzen
    jetzt eine feste Area-/Grid-ID je Dialogart; die Generation bleibt für
    Scroll- und Fehler-IDs erhalten und setzt die Scrollposition beim
    Wiederöffnen auf den Anfang zurück. Zusätzlich ist eine passende
    `default_size` gesetzt, damit egui den ersten Sizing-Pass nicht auf
    600×400 beschneidet. Löschen-Dialoge behalten generationsabhängige IDs.
  - Hinweis: Beim allerersten Öffnen einer Bearbeiten-Dialogart je
    App-Sitzung kann der Debug-Build mit llvmpipe im ersten Frame noch den
    Sizing-Pass zeigen; im Release-Build nicht geprüft. Ab dem zweiten Öffnen
    (auch sofort danach) ist der Aufbau sauber.
- Geprüfte Zustände: Die Validierung zeigt bei „Infinity timeout“ = `abc` die
  Meldung „Infinity timeout must be a whole number.“ und hält den Dialog
  offen; die Meldung verschwindet bei der nächsten Eingabe. Abbrechen
  verwirft Änderungen; gespeicherte Werte (u. a. Infinity timeout 30000,
  Backlash -0.75/0.25, Nicht-Rechtwinkligkeit 0.02, Homing-Fiducial in Inch
  1.5/2.25) erscheinen nach dem Wiederöffnen und in der Zusammenfassung.
  Die kopierte `machine.xml` behält dabei ihren Hash `f0ee2b3f…` aus dem
  früheren Speichertest; die echten Konfigurationsdateien sind per SHA-256
  unverändert, und in der Kopie gibt es keine Job-, Journal- oder
  Sperrdateien.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **801 Tests (0 Fehler)**;
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Java wurde nicht
  geändert; verbleibend **522 Java-Dateien im Arbeitsbaum**. Kein Java-Abbau in
  diesem Schritt. Push auf `codex/rust-port`.

**Stand 22. Dezember 2026 (Markierung geänderter Motion-Dialoge und Bestätigung vor dem Verwerfen, Commit `3c318a74` auf `codex/rust-port`):**
- Geänderte Felder in den Bearbeiten-Dialogen für Treiber, Aktor und Signaler
  werden jetzt erkannt und sichtbar markiert:
  - Jeder Dialog merkt sich beim Öffnen einen normalisierten Schnappschuss des
    Formulars (ohne Fehlermeldung, Bestätigungsstatus und Schnappschuss
    selbst). Die verschachtelten Formularstrukturen und Dialogzustände leiten
    `PartialEq` ab; `is_modified` vergleicht den aktuellen Zustand mit dem
    Schnappschuss. Fehlermeldungen allein markieren nicht als geändert, und
    das Zurücksetzen eines Felds auf den Ausgangswert entfernt die Markierung
    wieder. Bei „Klasse ändern“ in Hinzufügen-Dialogen bleibt der ursprüngliche
    Schnappschuss erhalten, sodass ein Klassenwechsel als Änderung gilt und
    ein Zurückwechseln die Markierung aufhebt.
  - Alle bearbeitbaren Felder zählen, einschließlich G-Code-Befehlen
    (Hinzufügen, Entfernen, Bearbeiten), Interlock-Feldern, Profil-Aktivierung,
    Profilwerten und verknüpften Aktoren sowie Lage-, Längen- und
    Basiswerten. Löschen-Dialoge haben keine Felder und gelten nie als
    geändert.
  - Im Kopf des Dialogs erscheint bei Änderungen die amberfarbene Markierung
    `Modified` mit dem Tooltip „Unsaved changes. Save to keep them, or confirm
    before discarding.“.
- Bestätigung vor dem Verwerfen:
  - „Cancel“, „Close“, Escape oder ein Klick auf den Hintergrund schließen
    einen geänderten Dialog nicht mehr sofort. Beim ersten Auslösen erscheint
    im Fußbereich die amberfarbene Frage `Discard unsaved changes?` mit den
    Schaltflächen `Discard changes` (schließt ohne Speichern) und
    `Keep editing` (setzt die Bestätigung zurück und behält alle Eingaben).
    Die Schaltflächen „Save“/„Cancel“ weichen währenddessen der Rückfrage; das
    Formular ist gesperrt, damit sich die Felder unter der Rückfrage nicht
    ändern, und „Close“ sowie die Rückfrage bleiben bedienbar.
  - Ein weiteres „Cancel“, „Close“, Escape oder Hintergrund-Klick während der
    Rückfrage verwirft nichts, sondern schließt nur die Rückfrage und kehrt
    zum Bearbeiten zurück. Nur `Discard changes` schließt ohne Speichern.
    Unveränderte Dialoge und Löschen-Dialoge schließen weiterhin sofort;
    „Save“ speichert unverändert und schließt bei Erfolg, bei einem
    Validierungsfehler bleibt der Dialog samt Markierung offen.
- Neue Tests: `motion_dialog_tracks_modified_fields_and_reverts`
  (Hinzufügen/Bearbeiten/Zurücksetzen für Treiber, Aktor und Signaler,
  Befehle, Klassenwechsel, Lage/Länge, Interlock, Profile, Fehlermeldungen,
  Löschen nie geändert) und
  `motion_dialog_dismiss_requires_confirmation_for_modified_edits`
  (sofortiges Schließen ohne Änderung, Rückfrage beim ersten Verwerfen,
  Zurücksetzen der Rückfrage beim zweiten, `Keep editing`, wiederholtes
  Verwerfen verwirft nie, Zurücksetzen aller Felder schließt sofort,
  Löschen schließt sofort).
- Sichtprüfung mit kopierter Konfiguration: Die Desktop-App wurde mit einer
  Kopie von `%USERPROFILE%\.openpnp2` unter Mesa/llvmpipe maximiert
  (2560×1392) gestartet. Geprüft im Treiber-Bearbeiten-Dialog: ohne Änderung
  keine Markierung und Escape schließt sofort; nach Ändern des Namens
  erscheint `Modified` in Amber; „Cancel“ zeigt die Rückfrage mit gesperrtem
  Formular; „Keep editing“ stellt „Save“/„Cancel“ wieder her, Name und
  Markierung bleiben; Zurücksetzen des Namens entfernt die Markierung;
  Escape mit Änderung zeigt die Rückfrage; ein Klick auf den Hintergrund
  schließt die Rückfrage und kehrt zum Bearbeiten zurück; „Close“ zeigt die
  Rückfrage erneut; „Discard changes“ schließt den Dialog, der gespeicherte
  Name bleibt unverändert. Die sechs kopierten und die sechs echten
  Konfigurationsdateien sind per SHA-256 unverändert, und in der Kopie gibt es
  keine Job-, Journal- oder Sperrdateien.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **803 Tests (0 Fehler)**;
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Java wurde nicht
  geändert; verbleibend **522 Java-Dateien im Arbeitsbaum**. Kein Java-Abbau in
  diesem Schritt. Kein Push (nicht beauftragt).
- **Nächster Schritt:** unverändert Kameras und Linsenkalibrierung (Rang 7,
  37 Java-Dateien); zuvor für die Vision-Feeder `SimpleOcr` und
  `DetectCircularSymmetry` portieren. Offene Motion-Restpunkte bleiben
  Lookahead/Interpolation, G-Code-Konsole, Planner-/Treiber-Wizards,
  Scripting-Engine und Hardwareabnahme.

**Stand 22. Dezember 2026 (Stabile erste Frame-Geometrie der Motion-Dialoge, Commit `1ce8e2c3` auf `codex/rust-port`):**
- Ursache: egui misst die letzte Spalte eines `Grid` im ersten Pass mit der
  minimalen Zellbreite. Weil der verborgene Sizing-Pass des modalen Dialogs
  diesen ersten Grid-Pass enthält, brachen lange umbrochene Labels (ID, Klasse,
  Klassenname, Scope, Firmware) zunächst auf sehr schmaler Breite um. Die
  gespeicherten Zeilenhöhen wichen dadurch im ersten sichtbaren Frame von den
  Folge-Frames ab: Beim Treiber und Aktor verschoben sich die Class- und
  Class-name-Zeilen, beim Signaler zusätzlich Dialogfläche und Mittelpunkt.
- Korrektur: Der neue Helfer `motion_wrapped_cell` reserviert für umbrochene
  Labels in der Feldspalte der Treiber-, Aktor- und Signalerformulare die
  endgültige Spaltenbreite `MOTION_FORM_FIELD_COLUMN_WIDTH = 368.0` px (360 px
  Textfeld plus 2×4 px TextEdit-Rand). Damit messen der verborgene
  Sizing-Pass und die sichtbaren Frames dieselben Zeilenhöhen und
  Spaltenbreiten; die erste sichtbare Frame entspricht den Folge-Frames.
- Neuer Regressionstest
  `motion_edit_dialogs_keep_stable_first_frame_geometry`: rendert Bearbeiten und
  Hinzufügen für Treiber, Aktor und Signaler headless bei 1280×900 über vier
  egui-Frames. Er prüft, dass Frame 0 (Sizing-Pass) nichts malt, der Dialog
  mittig sitzt, die Überschrift vorhanden ist und die Frames 1–3 in
  Dialogfläche, Textgeometrie und Widget-Geometrie mit dem eingeschwungenen
  Frame 3 übereinstimmen. Vor der Korrektur wich Frame 1 bei Treiber und Aktor
  (Class-/Class-name-Zeilen) sowie beim Signaler (Fläche und Mittelpunkt) ab.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **804 Tests (0 Fehler)**;
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Java wurde nicht
  geändert; verbleibend **522 Java-Dateien im Arbeitsbaum**. Kein Java-Abbau in
  diesem Schritt. In diesem Durchgang keine visuelle Desktop-Sitzung; die erste
  sichtbare Frame-Geometrie wurde per Headless-Test geprüft. Kein Push (nicht
  beauftragt).
- **Nächster Schritt:** unverändert Kameras und Linsenkalibrierung (Rang 7,
  37 Java-Dateien); zuvor für die Vision-Feeder `SimpleOcr` und
  `DetectCircularSymmetry` portieren. Offene Motion-Restpunkte bleiben
  Lookahead/Interpolation, G-Code-Konsole, Planner-/Treiber-Wizards,
  Scripting-Engine und Hardwareabnahme.

**Stand 23. Dezember 2026 (SimpleOcr portiert, Start Kamera-/Linsenkalibrierungs-Cutover, 4 Java-Dateien entfernt, Commit `09cffe1a` und Push auf `codex/rust-port`):**
- `SimpleOcr` von Java nach Rust portiert: neues Modul `src/vision/ocr.rs`
  (Schrifterkennung per Vorlagenabgleich wie Java: Zeichenvorlagen aus
  `ab_glyph`-Schriften, TM_CCOEFF_NORMED, `matMaxima`-Maxima, Bonus/Malus- und
  Zeilenlogik, `OcrModel` und `OcrUtils`-Helfer), Katalogeintrag in
  `src/vision/pipeline.rs` (`Ported`, Java-Vorgaben) und Executor in
  `src/vision/pipeline_exec.rs` mit `PipelineStageResult::Ocr`. Neue
  Laufzeit-Überschreibungen über `PipelineContext.properties` wie
  `CvPipeline.setProperty` (`SimpleOcr.alphabet`, `.fontName`, `.fontSizePt`).
  `ab_glyph 0.2.33` ist jetzt direkte Abhängigkeit (war schon über egui in
  `Cargo.lock`). Schriften werden über Systemverzeichnisse aufgelöst; fehlt die
  Schrift, dient die mitgelieferte Atkinson Hyperlegible Next als Rückfall.
  Der `[Barcode]`-Pseudoschrift-Pfad (ZXing) ist nicht portiert und liefert
  einen klaren Fehler.
- `BlindsFeeder-DefaultPipeline.xml`, `ReferenceStripFeeder-DefaultPipeline.xml`
  und die `FeederVisionHelper`-Pipelines lesen und validieren jetzt ohne
  unbekannte Stufen; BlindsFeeder und PushPull sind vollständig ausführbar.
  `FeederVisionHelper.java` hält das OCR-Modell ohne die gelöschte Klasse als
  `Object` und liest `getText()` per Reflexion; Import und Registrierung in
  `CvPipelineEditor.java` sind entfernt.
- Start des Kamera-/Linsenkalibrierungs-Cutovers: `MjpgCaptureCamera` nach
  Rust portiert (`src/capture.rs`: `capture_mjpg_url` mit `ureq`, JPEG-Rahmen
  von SOI bis EOI, 16-MiB-Grenze; HTTP-URLs als Gerät wie
  `--device http://…` ersetzen FFmpeg). `src/model/camera.rs` liest `mjpgURL`
  und `timeout` (Vorgabe 3000 ms) und setzt die Java-Vorgaben der Klasse
  (0,04233 mm/Pixel, Blickrichtung Down). Java `MjpgCaptureCamera.java` und
  `MjpgCaptureCameraWizard.java` sind gelöscht, die Registrierung in
  `ReferenceMachine.java` ist entfernt.
- Linsenkalibrierung: `verify_lens_map` in `src/camera_image.rs` portiert die
  Java-Prüfung `BottomCalibrationGeometry.verify` (Sensorradius, tangentiale
  Grenze, Binärsuche, Vorschau-Rechteck, Horizont, Mindeststeigung 0,05). Sie
  bleibt eigenständig und wird beim Laden gespeicherter Kalibrierungen nicht
  aufgerufen, damit Altkalibrierungen mit dokumentierter Faltung lesbar
  bleiben. `BottomCalibrationGeometry.java` bleibt vorerst, weil
  `AdvancedCalibration.processBottomCalibrationData` sie beim Fitten aufruft.
  `CameraCalibrationUtils`, `LensCalibrationParams`, `AdvancedCalibration`,
  Autofokus/Settling/Batch, Wizards und die übrigen Provider sind offen;
  gespeicherte `mjpg_timeout_ms` sind noch nicht an die Aufnahme verdrahtet,
  `https://` braucht ein TLS-Merkmal für `ureq`.
- Tests: neu `tests/vision_ocr.rs` (8 Tests: Katalogvorgaben, synthetische
  Erkennung mit Bundeschrift, Überschreibungen, fehlende Einheiten/Barcode,
  Zeichenstile, automatische Größe, OcrUtils-Helfer), `tests/camera_capture.rs`
  (5 Tests mit lokalem HTTP-Server), `tests/camera_calibration.rs` (4 Tests aus
  `BottomCalibrationGeometryTest` und Bildmodus-Verhalten) sowie MJPEG-Vorgaben
  in `tests/camera_model.rs`; `pipeline_*`-Tests angepasst; zwei Inline-Tests
  in `ocr.rs`.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **839 Tests (0 Fehler,
  81 Testprogramme)**; `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die 504
  Java-Quellen unter `src/main/java` und `src/test/java` übersetzen mit
  `javac` gegen `target/lib/*` ohne Fehler (6 Warnungen). Keine
  Desktop-Sitzung und keine visuelle Prüfung (keine UI-Änderung). Commit
  `09cffe1a` auf `codex/rust-port`, anschließend Push.
- Java-Entfernung: **4 Dateien gelöscht** (`SimpleOcr.java`, `OcrUtils.java`,
  `MjpgCaptureCamera.java`, `MjpgCaptureCameraWizard.java`); verbleibend
  **511 Java-Dateien im Arbeitsbaum** (504 unter `src/main/java` und
  `src/test/java`, 6 Skript-Beispiele, 1 `NozzleReplay`). `git ls-files
  '*.java' | wc -l` liefert nach dem Commit 511.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen
  (verlustfreie Kamera-Bearbeitung und Wizards, Autofokus/Settling/Batch,
  Bottom-Kalibrierablauf, übrige Provider); SimpleOcr-`[Barcode]`-Pfad und die
  13 verbleibenden Pipeline-Stufen bleiben offen.

**Stand 23. Dezember 2026 (Vision-Stufen-Cutover, 7 Java-Dateien entfernt, Commit `59a7d40e` und Push auf `codex/rust-port`):**
- Sieben Vision-Pipeline-Stufenklassen von Java nach Rust portiert und
  gelöscht: `DetectEdgesCanny`, `HistogramEqualizeAdaptive`, `DrawEllipses`,
  `FitEllipseContours`, `ConvertModelToKeyPoints`, `DrawKeyPoints`,
  `DrawTemplateMatches`. Ihre Importe und Registrierungen in
  `CvPipelineEditor.java` sind entfernt; die Stufenbeschreibungen in
  `src/vision/pipeline.rs` sind auf `Ported` umgestellt.
- Neue Rust-Module: `src/vision/image_filters.rs` (Canny mit
  Schwellwerttausch, selektives CLAHE) und
  `src/vision/circular_symmetry.rs` (Kern von `DetectCircularSymmetry` mit
  allen drei Score-Modi). `src/vision/pipeline_exec.rs` enthält Executoren für
  die sieben Stufen und `DetectCircularSymmetry` inklusive Keypoint-Ergebnis,
  Template-Match-Beschriftung und Diagnosezeichnung.
- `DetectCircularSymmetry.java` bleibt vorerst, weil `VisionSolutions` die
  statische `findCircularSymmetry`-Methode und die verschachtelten Typen
  `ScoreRange`/`SymmetryScore` aufruft. Stock-Pipelines wie
  `ReferenceFiducialLocator-TemplatePipeline.xml` und
  `FeederVisionHelper-ColorKeyed-Pipeline.xml` bleiben mit den alten
  XML-Klassennamen lesbar und validieren ohne Warnungen; die
  `ReferenceStripFeeder-DefaultPipeline.xml` ist jetzt vollständig
  ausführbar.
- Neue Regressionstests in `tests/pipeline_stage_cutover.rs` (7 Tests:
  Dateiabwesenheit und Java-Quellenscan, Lesbarkeit der Stock-Pipelines,
  Katalogvorgaben, Canny, CLAHE, Ellipsen/Keypoints/Template-Matches,
  Kreissymmetrie); die bisherigen Canny-„nicht ausführbar“-Erwartungen in
  `tests/pipeline_stages.rs`, `tests/pipeline_detectors.rs` und
  `tests/pipeline_execution.rs` zeigen jetzt auf weiterhin nicht portierte
  Stufen (`DetectFixedCirclesHough`, `SimpleBlobDetector`, `GrabCut`), und
  `tests/pipeline_feeder_stages.rs` unterscheidet den weiterhin
  OCR-abhängigen BlindsFeeder vom nun ausführbaren Strip-Feeder.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **819 Tests (0 Fehler)**;
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die 508
  Java-Quellen unter `src/main/java` und `src/test/java` übersetzen mit
  `javac` gegen `target/lib/*` ohne Fehler (6 Warnungen). Keine
  Desktop-Sitzung und keine visuelle Prüfung (keine UI-Änderung). Commit
  `59a7d40e` auf `codex/rust-port`, anschließend Push.
- Java-Entfernung: **7 Dateien gelöscht**; verbleibend **515 Java-Dateien im
  Arbeitsbaum** (508 unter `src/main/java` und `src/test/java`, 6
  Skript-Beispiele, 1 `NozzleReplay`). `git ls-files '*.java' | wc -l` liefert
  nach dem Commit 515.
- **Nächster Schritt:** Kameras und Linsenkalibrierung (Rang 7, 37
  Java-Dateien); zuvor für die Vision-Feeder `SimpleOcr` portieren.

**Stand 23. Dezember 2026 (Java/OpenCV-Referenzfixtures für die Port-Parität, Commit `41eb1964` und Push auf `codex/rust-port`):**
- Neues Fixture-Paket `tests/fixtures/vision-parity/` mit 18 Referenzfällen,
  Eingabe-PNGs, 16 erwarteten Java/OpenCV-Ausgabe-PNGs und
  `cases.json`-Manifest inklusive Pipeline-XML, Ergebnismodellen und
  dokumentierten Toleranzen. Die Herkunft ist im Manifest belegt: Java
  21.0.13.1 und OpenCV 4.5.5, erzeugt mit den Original-Java-Stufenklassen aus
  `target/classes` (einschließlich der vor dem Cutover entfernten Klassen).
  Abgedeckt sind unter anderem Farbe/Grau/HSV, Schwellwerte, Gauß- und
  Median-Blur, Masken, Canny, CLAHE, Konturen/Ellipsen, `MinAreaRect`,
  Keypoints, Template-Matching mit Zeichnung, Kreissymmetrie und `SimpleOcr`.
- Neuer Integrationstest `tests/vision_parity.rs` vergleicht Bilder und
  Ergebnismodelle der Rust-Stufen mit den Java-Referenzen. RotatedRects und
  Keypoints werden wegen abweichender Konturreihenfolge über die nächste
  Mitte zugeordnet; AA-/Hershey-Rastertoleranzen und ausgeschlossene
  Textbereiche sind im Manifest begründet. Kreissymmetrie wird einschließlich
  Diagnose- und Heatmap-Overlay pixelgenau verglichen.
- Die Parität deckte echte Abweichungen auf und korrigierte sie: 15-Bit-
  `BGR2GRAY`, OpenCV-Gauß-Kernel für Sigma 0, Median-Replicate-Rand, HSV-
  Fixed-Point-Umwandlung, CLAHE-Padding/LUT, Canny-NMS/Hysterese,
  `FitEllipseAMS`, rohe HSV-Kanäle in `MaskHsv`, BGR-Kanalreihenfolge in
  CLAHE, `indexedColor`-HSL-Gleitkommarechnung, `DrawKeyPoints` mit Radius 3
  ohne Orientierungslinie sowie AWT-kompatible OCR-Schriftmetriken. Bestehende
  Tests wurden an das nachweislich OpenCV-konforme Verhalten angepasst
  (Canny-Kantenlage, CLAHE-Kanalzuordnung, HSV-Blauwert 171, Gauß-Eckwert,
  OCR-Zeilenhöhe).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-gnu`:
  `cargo test --locked --all-features` bestand mit **840 Tests (0 Fehler)**;
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die Paritätsarbeit
  änderte kein Java; zusammen mit dem Kreissymmetrie-Cutover verbleiben
  **510 Java-Dateien im Arbeitsbaum**. Commit `41eb1964` und Push auf
  `codex/rust-port`.
- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover
  fortsetzen; die neuen Fixtures dienen als Paritätsregression für die
  portierten Vision-Stufen.

**Stand 23. Dezember 2026 (Kreissymmetrie-Cutover abgeschlossen, 1 Java-Datei entfernt, Commit `41eb1964` und Push auf `codex/rust-port`):**
- `DetectCircularSymmetry.java` ist gelöscht; Import und Registrierung in
  `CvPipelineEditor.java` sind entfernt. `VisionSolutions.java` verwendet die
  gelöschte Stufe nicht mehr: Die statische Legacy-Suche und die Typen
  `ScoreRange`, `SymmetryScore`, `SymmetryCircle` sind als verschachtelte
  Java-Kopie in der Klasse erhalten (keine Java-Rust-Brücke vorhanden). Die
  gespeicherten XML-Klassennamen und Property-Namen in
  `CalibrateCameraProcess.java` und `AdvancedCalibration.java` bleiben lesbar.
- `src/vision/circular_symmetry.rs` bildet jetzt das Java-Verhalten vollständig
  ab: 3-Kanal-Farb- und 1-Kanal-Grauauswertung, `ScoreRange` (`min_score`,
  `max_score`, `final_score`, `score_heat`), Rekursion/Super-Sampling,
  Diagnosezeichnung und Heatmap. Die neue API `find_circular_symmetry_in_place`
  liefert `CircularSymmetryOutput` mit Treffern und `ScoreRange`; der bisherige
  Wrapper bleibt erhalten.
- `src/vision/pipeline_exec.rs` wertet `propertyName`-Überschreibungen für
  `.diameter`, `.maxDistance`, `.searchWidth`, `.searchHeight` und `.center`
  aus (`Number`/`Integer`/`Length` sowie `Point`/`Location`, inklusive
  Kamera-Maßstab, Java-Rundung und Fehlern bei fehlendem Kamera-Maßstab).
  `heatMap` und `diagnostics` werden an die neue In-Place-Ausführung
  weitergereicht.
- Java/OpenCV-Paritätsfixtures um exakte Referenz-PNGs für
  `circular_symmetry_diagnostics` und `circular_symmetry_heat_map` erweitert
  (jetzt 18 Fälle, 16 erwartete PNGs; erzeugt mit der Originalklasse aus
  `target/classes` unter Java 21.0.13.1/OpenCV 4.5.5, Toleranz 0). Neue Tests
  in `tests/pipeline_stage_cutover.rs` decken Dateiabwesenheit,
  Property-Overrides mit Längen-/Punkt-/Location-Umrechnung, Heatmap an/aus und
  die unveränderte Bildausgabe ohne Diagnose ab.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc` (rust-lld mit
  16-MiB-Stack für das Debug-CLI): `cargo test --locked --all-features` bestand
  mit **845 Tests (0 Fehler)**; `cargo clippy --locked --all-features
  --all-targets -- -D warnings`, `cargo fmt --all --check` und
  `git diff --check` bestanden. 503 Java-Quellen unter `src/main/java` und
  `src/test/java` übersetzen mit `javac` gegen `target/lib/*` ohne Fehler
  (6 bestehende Deprecation-Warnungen).
- Java-Entfernung: **1 Datei gelöscht** (`DetectCircularSymmetry.java`);
  verbleibend **510 Java-Dateien im Arbeitsbaum** (503 unter `src/main/java`
  und `src/test/java`, 6 Skript-Beispiele, 1 `NozzleReplay`).
  `git ls-files '*.java' | wc -l` liefert nach Commit `41eb1964` **510**.
  Commit `41eb1964` und Push auf `codex/rust-port`.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen;
  offen sind insbesondere die Rust-Anbindung der Kalibrierungspipelines und
  die verbleibenden Kamera-/Wizard-Klassen.

**Stand 23. Dezember 2026 (SimpleOcr-Cutover im aktuellen Arbeitsstand verifiziert):**
- Der SimpleOcr-Cutover war bereits mit Commit `09cffe1a` abgeschlossen und
  mit `6a5dee6c` in `todo.md` festgehalten: `SimpleOcr.java` und
  `OcrUtils.java` sind gelöscht (2 der 4 in `09cffe1a` entfernten Java-Dateien),
  `FeederVisionHelper.java` nutzt den gelöschten Klassentyp nicht mehr
  (OCR-Modell als `Object` mit Reflexion), Import und Registrierung in
  `CvPipelineEditor.java` sind entfernt. Die Rust-Seite umfasst
  `src/vision/ocr.rs`, Katalogeintrag und Executor, Property-Overrides sowie
  `tests/vision_ocr.rs`, die Feeder-Pipeline-Tests und den Parity-Fall
  `simple_ocr`.
- Erneute Prüfung im Arbeitsstand: keine SimpleOcr-/OcrUtils-Referenzen mehr im
  Java-Quellcode; der Legacy-XML-Klassenname bleibt lesbar.
  `tests/vision_ocr.rs` bestand mit 8 Tests; `cargo test --locked
  --all-features` bestand mit **845 Tests (0 Fehler)**, `cargo clippy --locked
  --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und
  `git diff --check` bestanden.
- Java-Entfernung unverändert: **2 Dateien** (`SimpleOcr.java`, `OcrUtils.java`)
  für dieses Paket, insgesamt 4 in `09cffe1a`; `git ls-files '*.java' | wc -l`
  liefert nach Commit `41eb1964` **510** (510 Dateien im Arbeitsbaum). Commit
  `41eb1964` und Push auf `codex/rust-port`.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte
  Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad und die noch nicht
  verdrahteten OCR-Aktionen der Rust-Live-Feeder.

**Stand 23. Dezember 2026 (Paritätsprüfung mit frischem Blick gehärtet, Arbeitsstand ohne neuen Commit):**
- Fixtures und Vergleicher überarbeitet: typisierte Manifest-Struktur mit
  strenger Prüfung von Dateien, Provenienz, Namen und Toleranzen; nicht-vakuante
  Bildbudgets (`max_mismatched_pixels` und `max_total_channel_diff`); echte
  Zeichen-Toleranzen statt `max_channel_diff=255` für `fit_ellipse_draw` und
  `min_area_rect_keypoints`; engere Ignore-Rechtecke für `template_match_draw`;
  neuer Fixture-Fall `clahe_color_first_channel` (19 Fälle). Die Provenienz
  nennt jetzt `59a7d40e^` für die sieben Stufen und `09cffe1a^` für
  SimpleOcr/OcrUtils. Die Kreissymmetrie-Beschreibung nennt korrekt einen
  stärksten Kreis; das Zwei-Ziel-Verhalten wurde mit Java/OpenCV für
  `maxDiameter=48` bestätigt.
- Rust-Fixes: gemeinsame `luminance`- und Reflect101-Helfer aus
  `image_filters.rs` statt duplizierter Implementierungen; falscher
  Gaussian-Blur-Rand in `pipeline_exec.rs` behoben; tote Parameter in
  `clahe_tile_lut` entfernt; `min_area_rect` auf die OpenCV-Rohwinkelform
  normalisiert, sodass `ConvertModelToKeyPoints` die Java-Winkel ohne
  90°-Toleranz teilt; doppelte `InternalCircle`-Struktur in
  `circular_symmetry.rs` entfernt. Neue Tests decken Rand-Blur, Rohwinkel und
  Mehrziel-Kreissymmetrie ab.
- Java-Entfernung: **0 Dateien** in diesem Review, weiterhin **510 Java-Dateien
  im Arbeitsbaum** (`git ls-files '*.java' | wc -l` liefert 510). Der letzte
  Paket-Commit bleibt `41eb1964`, dokumentiert mit `4cfa29cc`; dieser
  Review-Stand ist nicht committet oder gepusht (nicht beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test
  --locked --all-features` bestand mit **848 Tests (0 Fehler)**; `cargo clippy
  --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all
  --check` und `git diff --check` bestanden.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte
  Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht
  verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von
  SimpleOcr `autoDetectSize` (benötigt eine Pipeline-API-Erweiterung).

**Stand 23. Dezember 2026 (Java/OpenCV-Paritätsfixtures für die restlichen portierten Vision-Stufen, Arbeitsstand ohne neuen Commit):**
- 25 neue Java/OpenCV-Referenzfälle in `tests/fixtures/vision-parity/cases.json`
  ergänzt (19 vorhandene + 25 neue = **44 Fälle**; 36 erwartete PNGs, 8
  Eingabe-PNGs). Neu abgedeckt sind alle 33 noch fehlenden reinen Bild-,
  Geometrie-, Modell- und Template-Stufen: `ThresholdAdaptive`, `MaskPolygon`,
  `MaskRectangle`, `SetColor`, `Normalize`, `Rotate`, `DrawImageCenter`,
  `HistogramEqualize`, `DetectEdgesRobertsCross`, `DetectEdgesLaplacian`,
  `Add`, `AffineWarp`/`AffineUnwarp`, `FilterContours`/`DrawContours`,
  `MinEnclosingCircle`/`DrawCircles`, `FilterRects`/`OrientRotatedRects`/
  `SelectSingleRect`/`SizeCheck`/`DrawRotatedRects`, `ConvertModelToPoints`,
  `DilateModel`, `ReadModelProperty`, `DetectCirclesHough`,
  `DetectLinesHough`, `MaskModel`, `ComposeResult`, `ClosestModel`,
  `CreateModelTemplateImage`, `MatchPartTemplate` und `MatchPartsTemplate`.
  Die erwarteten PNGs wurden mit den Original-Java-Klassen unter Java 21 und
  OpenCV 4.5.5 erzeugt; die Provenienz nennt zusätzlich die Git-Quellen
  `941db920^`, `9aef43c0^` und `96920fdb^`. Neue Eingabe: `inputs/lines_bw.png`.
  Nicht als Offline-Referenzfixture abgedeckt sind die fünf reinen
  I/O-/Kamera-Stufen `ImageCapture`, `ImageWrite`, `ImageWriteDebug`,
  `ReadPartTemplateImage` und `WritePartTemplateImage`: Sie benötigen Kamera,
  Debug-Logging, reale Konfigurations-/Teiledaten oder schreiben Dateien und
  sind bereits mit temporären Verzeichnissen in `tests/pipeline_feeder_stages.rs`
  getestet.
- Paritätsvergleicher erweitert: neue Ergebnistypen `rotated_rect`, `points`,
  `number` und `lines` (ein einziges Einzel-Item, strikte Anzahlen,
  eins-zu-eins-Zuordnung, ungeordnete Linienendpunkte). Zehn neue
  Bildtoleranzen sind im Manifest mit gemessenen Werten und Gründen belegt
  (Masken-/Kontur-Rasterung, Rotation/Histogramm/Glättungsrundung,
  AA-Zeichnung, `warpAffine`-Rundung); Hough-Kreise und -Linien sowie alle
  Modell-/Template-Ergebnisse stimmen ohne Ergebnistoleranz.
- Die Paritätsfälle deckten echte Rust-Abweichungen auf und korrigierten sie:
  Adaptive-Threshold-Kebab-Properties und 8-Bit-Mittelwert-Quantisierung,
  Roberts-Cross-Anker/Reflect101-Rand, Laplacian-Vorzeichen/Reflect101 mit
  8-Bit-Sättigung, `Add`-Scalar-Semantik von Java `Scalar(double)` (nur
  Kanal 0 skaliert), umgekehrte externe `findContours`-Reihenfolge,
  `centerColor`-Farbtag, `OcrModel`-Properties in `ReadModelProperty`,
  OpenCV-nahe Hough-Gradient-/Probabilistic-Portierungen sowie der inklusive
  Pixelumfang von OpenCV `RotatedRect.boundingRect()` (+1) inklusive
  Template-Rotation. Bestehende Tests wurden an das nachweislich
  Java/OpenCV-konforme Verhalten angepasst (`Add`-Subtraktion,
  Roberts-/Laplacian-Outputpositionen, Konturindex, Template-Bounding-Box).
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum**
  (`git ls-files '*.java' | wc -l` liefert 510). Der letzte Paket-Commit bleibt
  `4cfa29cc`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht
  beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test
  --locked --all-features` bestand mit **848 Tests (0 Fehler)** einschließlich
  des 44-Fall-Paritätstests; `cargo clippy --locked --all-features
  --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff
  --check` bestanden.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte
  Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht
  verdrahteten OCR-Aktionen der Rust-Live-Feeder, die Persistenz von SimpleOcr
  `autoDetectSize` und die fünf oben genannten I/O-/Kamera-Paritätslücken.

**Stand 23. Dezember 2026 (Offline-Paritätsfixtures für I/O- und Kamera-Pipeline-Stufen, Arbeitsstand ohne neuen Commit):**
- 6 neue Java/OpenCV-Referenzfälle in `tests/fixtures/vision-parity/cases.json`
  ergänzt (44 bestehende + 6 = **50 Fälle**; 42 erwartete PNGs, 8
  Eingabe-PNGs). Neu: `image_write_file`, `image_write_debug_file`,
  `read_part_template_image_part`, `read_part_template_image_package_fallback`,
  `write_part_template_image` und `image_capture_injected_frame`. Damit sind die
  fünf bisher offenen I/O-/Kamera-Stufen `ImageWrite`, `ImageWriteDebug`,
  `ReadPartTemplateImage`, `WritePartTemplateImage` und `ImageCapture` offline
  abgedeckt.
- Paritäts-Harness (`tests/vision_parity.rs`) erweitert: optionale
  Manifestfelder `seed_files`, `context` (`configuration_directory`, `part_id`,
  `package_id`, `debug_directory`) und `output_files` (exakter Pfad oder ein
  `*` im Dateinamen, genau ein Treffer). Pro Fall wird bei Bedarf ein isoliertes
  `tempfile::TempDir` angelegt, `__TEMP__` im Pipeline-XML ersetzt,
  Seed-Dateien werden hineinkopiert und geschriebene PNGs pixelgenau gegen
  die Java-Referenz geprüft. Pfade müssen relativ ohne `..` sein; die
  Temp-Verzeichnisse liegen außerhalb des Repos und werden automatisch
  entfernt.
- Java-Referenzen mit JDK 21 und OpenCV 4.5.5 erzeugt: `ImageWrite` wurde aus
  `9aef43c0^` in ein temporäres Classes-Verzeichnis kompiliert;
  `ReadPartTemplateImage`, `WritePartTemplateImage` und `ImageWriteDebug`
  nutzten temporäre `Configuration`-Verzeichnisse (Read-Fälle mit Seed
  `templates/top-P1.png` bzw. `templates/top-PKG1.png` und Kontext P1/PKG1;
  erwartetes `RotatedRect`: `x=12.0, y=10.0, width=24.0, height=20.0,
  angle=0.0`). `ImageWriteDebug` lief mit tinylog DEBUG; `ImageCapture` nutzte
  eine Fake-`Camera`, die den injizierten Fall-Frame lieferte, nachdem
  `ImageRead` eine andere Szene geladen hatte. Alle sechs neuen Fälle stimmen
  ohne Bildtoleranz überein.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum**
  (`git ls-files '*.java' | wc -l` liefert 510). HEAD/letzter Commit bleibt
  `4ef47c3d`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht
  beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test
  --locked --all-features` bestand einschließlich des 50-Fall-Paritätstests;
  `cargo clippy --locked --all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte
  Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht
  verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr
  `autoDetectSize`; die fünf I/O-/Kamera-Paritätslücken sind geschlossen.

**Stand 23. Dezember 2026 (Paritätsabdeckungs-Wächter und manifestgesteuerte Ergebnistoleranzen, Arbeitsstand ohne neuen Commit):**
- Neuer Abdeckungswächter `tests/vision_parity_coverage.rs`: Er liest alle
  Pipeline-XMLs aus `tests/fixtures/vision-parity/cases.json` und vergleicht
  die abgedeckten Stufenklassen mit allen ausführbaren Stufen aus
  `stage_catalog()` (`StageExecutionSupport::Ported`). Fehlt eine ausführbare
  Stufe im Manifest und steht sie nicht in der expliziten Liste
  `PARITY_STAGE_EXCLUSIONS` (aktuell leer, da alle **58 ausführbaren Stufen**
  abgedeckt sind), schlägt der Test mit den vollqualifizierten Klassennamen
  fehl. Einträge in der Ausschlussliste werden auf doppelte Einträge, leere
  Begründungen, nicht ausführbare Klassen und veraltete, bereits abgedeckte
  Klassen geprüft.
- Verbleibende Ergebnistoleranzen aus dem Vergleichscode in das Manifest
  verschoben: `cases.json` und `tests/vision_parity.rs` unterstützen nun
  `result_tolerance` pro Fall mit `coordinate`, `diameter`, `center`, `size`,
  `angle`, `template_score`, `ocr_score`, `number` und `reason`. Alle
  hartcodierten Vergleichstoleranzen (inklusive der `1e-6`-Quadratachsenprüfung)
  wurden entfernt; ohne Manifesteintrag wird exakt (Toleranz 0) verglichen.
  Validierung prüft endliche, nichtnegative Werte, eine Pflichtbegründung bei
  positiven Toleranzen und die passende Ergebnisart. Gemessene, nach oben
  gerundete Toleranzen stehen nur bei den zehn Fällen mit realen
  Gleitkomma-/Schriftabweichungen (`fit_ellipse_draw`,
  `min_area_rect_keypoints`, `template_match_draw`, `simple_ocr`,
  `affine_warp_unwarp`, `min_enclosing_circle_draw`,
  `min_area_rect_filter_orient_select`, `dilate_model_points`,
  `compose_result`, `closest_model`); die übrigen 40 Fälle vergleichen exakt.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum**
  (`git ls-files '*.java' | wc -l` liefert 510). HEAD/letzter Commit bleibt
  `4ef47c3d`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht
  beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test
  --locked --all-features` bestand mit **849 Tests (0 Fehler)** einschließlich
  des 50-Fall-Paritätstests und des neuen Abdeckungswächters; `cargo clippy
  --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all
  --check` und `git diff --check` bestanden.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte
  Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht
  verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr
  `autoDetectSize`.

**Stand 23. Dezember 2026 (Branch- und Edge-Case-Paritätsfixtures für die neu abgedeckten Vision-Stufen, Arbeitsstand ohne neuen Commit):**
- 38 neue Java/OpenCV-Referenzfälle in `tests/fixtures/vision-parity/cases.json`
  ergänzt (50 bestehende + 38 = **88 Fälle**; 68 erwartete PNGs, 8
  Eingabe-PNGs). Neu: Gaussian- und invertierter Adaptive-Threshold; `Add` mit
  Skalaren 1/0/-0.5 und Subtraktion; invertierte Masken (`MaskCircle`,
  `MaskRectangle`, `MaskPolygon`, `MaskHsv`, `MaskModel`); `Rotate`
  0/90/180/270/-45; alle sechs fehlenden `HistogramEqualize`-Kanalvarianten und
  die vier fehlenden CLAHE-Kanalvarianten; `FilterContours`-Grenze inklusive
  `-1`-Sentinel, `FilterRects`-Grenzen/Aspect-only/getauschte Grenzen und
  `SizeCheck` exakte Toleranzgrenze; sechs Hough-Parametervariationen für Kreise
  und Linien inklusive leerer Ergebnisse. `EXPECTED_CASE_COUNT` in
  `tests/vision_parity.rs` auf 88 gesetzt; Provenienznotizen aktualisiert.
  Gemessene Toleranzen mit Begründung gibt es nur für
  `mask_polygon_inverted`, `mask_model_inverted`, `rotate_90`, `rotate_180`,
  `rotate_270`, `rotate_negative_45`, drei `HistogramEqualize`-Kanalvarianten
  sowie `filter_contours_unset_max`, `filter_rects_aspect_only` und
  `filter_rects_swapped_limits`; alle übrigen neuen Fälle vergleichen exakt.
- Die Paritätsfälle deckten echte Rust-Abweichungen auf und korrigierten sie:
  `HistogramEqualize` wählte RGB-Kanäle statt Java/OpenCV-BGR-Kanälen (`First`
  = Blau, `Third` = Rot, Paare entsprechend) und `FilterRects` nahm `.abs()`
  auf Grenzwerte, was vorzeichenbehaftete Grenzen von Java
  `Math.max`/`Math.min` abweichen ließ. `Rotate` berechnet die Bounding-Box
  jetzt wie Javas `RotatedRect.points()`/`boundingRect()` in doppelter
  Genauigkeit inklusive Floor/Ceil/+1, womit die 90°-/180°-/270°-Größen exakt
  zu Java passen. Neue Regression in `tests/pipeline_feeder_stages.rs` prüft
  alle sieben Kanalauswahlen; `tests/pipeline_more.rs` erwartet für `First`
  jetzt korrekt den blauen Kanal.
- Java-Referenzen mit JDK 21 und OpenCV 4.5.5 in temporären Verzeichnissen
  erzeugt; fehlende Quellen aus `941db920^` (`ThresholdAdaptive`,
  `MaskRectangle`, `MaskPolygon`, `Rotate`, `HistogramEqualize`,
  `DetectLinesHough`) und `9aef43c0^` (`SizeCheck`) in ein temporäres
  Classes-Verzeichnis vor `target/classes` kompiliert; keine echte
  Benutzerkonfiguration verwendet, alle Temp-Dateien entfernt.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum**
  (`git ls-files '*.java' | wc -l` liefert 510). HEAD/letzter Commit bleibt
  `4ef47c3d`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht
  beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test
  --locked --all-features` bestand mit **850 Tests (0 Fehler)** einschließlich
  des 88-Fall-Paritätstests und des Abdeckungswächters; `cargo clippy --locked
  --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und
  `git diff --check` bestanden.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte
  Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht
  verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr
  `autoDetectSize`.

**Stand 23. Dezember 2026 (Überprüfung der neuen Paritätsfixtures, Vergleichererweiterungen und Hough-/Template-Ports, Arbeitsstand ohne neuen Commit):**
- Manifest jetzt **92 Fälle** (50 bestehende inklusive sechs I/O-/Kamera-Fälle + 42 Branch-/Edge-Case-Fixtures) und **69 erwartete PNGs**. Ergänzt wurden `clahe_color_all_channels`, `filter_contours_unset_min` sowie die Lücken `filter_rects_derived_length` und `filter_rects_derived_width` für die abgeleiteten Breiten-/Längengrenzen (`sizeType=1`); Provenienznotizen und `EXPECTED_CASE_COUNT` angepasst.
- Vergleicher (`tests/vision_parity.rs`): relative Pfade für Eingabe-, erwartete Bild- und Ausgabepfade validiert; `units_per_pixel_mm` positiv und endlich; `IgnoreRect` überlauffrei; NaN/Inf-Werte umgehen keine Toleranzen mehr in Vergleichern, Nächster-Nachbar- und Linienzuordnung. Der Abdeckungswächter `tests/vision_parity_coverage.rs` zählt nur aktivierte Stufen, lehnt aktivierte nicht ausführbare Stufen ab, prüft Ausschlüsse und doppelte/leere Namen und sammelt Manifestfehler.
- Hough-Ports: `DetectCirclesHough` weist `param1`/`param2 <= 0` und Durchmesser außerhalb des `i32`-Bereichs zurück, entfernt überflüssige Canny-Klemmung und Pufferduplikat; `DetectLinesHough` ohne willkürliche 1024-Linien-Grenze. Die statische Validierung verlangt jetzt auch `param1`/`param2 > 0` (wie OpenCV und der Executor). Java/OpenCV-4.5.5-Proben bestätigten `dp < 1`, gleiche Kreis-Durchmesserbereiche und das Rundungsverhalten von `HoughLinesP`; neue Regressionstests in `tests/pipeline_detectors.rs` und `tests/pipeline_stages.rs`.
- Template-/Rust-Korrekturen: `bounding_size()` erhält die `+1`-Ausdehnung aus Java `RotatedRect.boundingRect()`; camelCase-Farbtags (`<centerColor>`) sind getestet; unnötige Clippy-Ausnahme in `image_filters.rs` entfernt.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l`). HEAD bleibt `4ef47c3d`; Arbeitsstand nicht committet oder gepusht.
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features` bestand mit **853 Tests (0 Fehler)** einschließlich des 92-Fall-Paritätstests und des Abdeckungswächters; `cargo clippy --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr `autoDetectSize`.

**Nachtrag 23. Dezember 2026 (fokussierter Coverage-Guard-Test, Arbeitsstand ohne neuen Commit):**
- `missing_executable_stage_fails_unless_explicitly_excluded` in `tests/vision_parity_coverage.rs` prüft, dass der Abdeckungswächter eine fehlende ausführbare Stufe ohne expliziten Ausschluss meldet und sie mit explizitem Ausschluss akzeptiert. Die Validierung wurde dafür in `check_manifest_coverage` ausgelagert und vom echten Manifest-Test mitgenutzt.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l`). Letzter Commit bleibt `73107d7f`; dieser Nachtrag ist nicht committet oder gepusht (nicht beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features --test vision_parity_coverage` bestand mit **2 Tests (0 Fehler)**; `cargo fmt --all --check` und `git diff --check` bestanden.
- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr `autoDetectSize`.

**Stand 23. Dezember 2026 (Überprüfung von Coverage-Guard und manifestgesteuerten Ergebnistoleranzen, Arbeitsstand ohne neuen Commit):**
- `tests/vision_parity_coverage.rs`: Kurze bzw. Legacy-Stufennamen werden über `stage_descriptor` auf kanonische Katalognamen aufgelöst. Dadurch zählen kurze Namen in Manifest und Ausschlüssen korrekt, und doppelte Ausschlüsse über Kurz- und Vollnamen werden erkannt. Leere Ausschlussklassennamen werden gemeldet. Fokussierte Tests decken fehlende ausführbare Stufen mit und ohne Ausschluss, Kurznamen sowie ungültige Manifest- und Ausschlusseinträge ab.
- `tests/vision_parity.rs`: `coordinate` ist jetzt in der Gültigkeitsprüfung der Toleranzfelder enthalten; leere oder Whitespace-Begründungen werden auch bei Nulltoleranz abgelehnt; Winkelbudgets müssen bei RotatedRects unter 90° und bei KeyPoints unter 180° liegen. Die Vergleichshelfer behandeln NaN/Inf und negative Toleranzen immer als Fehler; zwei fokussierte Tests prüfen Validierung und Vergleich. Alle 15 `result_tolerance`-Einträge im Manifest wurden geprüft; keine Änderungen nötig.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l`). Letzter Commit bleibt `73107d7f`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features` bestand mit **858 Tests (0 Fehler)** einschließlich 3 Tests in `vision_parity.rs` (92-Fall-Parität) und 4 Tests in `vision_parity_coverage.rs`; `cargo clippy --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden.
- **Nächster Schritt:** Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr `autoDetectSize`.

**Nachtrag 23. Dezember 2026 (Negative Tests für den Paritätsvergleicher, Arbeitsstand ohne neuen Commit):**
- Vier fokussierte Tests in `tests/vision_parity.rs` prüfen, dass der Vergleicher Bilder über dem Pixel- und Gesamtbudget, verschobene RotatedRect-Ergebnisse (Mitte, Größe, Winkel), NaN/Inf-Werte in Ergebnis und Toleranz sowie fehlende erwartete Bild- und Ausgabedateien zurückweist; exakte Grenzwerte werden akzeptiert.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l`). Letzter Commit bleibt `5eab42a3`; dieser Nachtrag ist nicht committet oder gepusht (nicht beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features --test vision_parity comparator_rejects` bestand mit **4 Tests (0 Fehler)**; `cargo fmt --all --check` und `git diff --check` bestanden.
- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr `autoDetectSize`.

**Stand 23. Dezember 2026 (Audit der Paritätstoleranzen, exakte OpenCV-Nachbildung und Abweichungs-Guard, Arbeitsstand ohne neuen Commit):**
- Toleranz-Audit: **15 von 22 Bildtoleranzen** und **12 von 15 Ergebnistoleranzen** durch exakte Vergleiche ersetzt; keine Toleranz wurde gelockert. Entfallen sind die Bildtoleranzen für `normalize_color`, vier `histogram_equalize*`-Fälle, alle fünf `rotate_*`-Fälle, `create_model_template_image` sowie alle vier Maskenfälle; entfallen sind außerdem alle MinAreaRect-abgeleiteten Ergebnistoleranzen (`min_area_rect_keypoints`, `affine_warp_unwarp`, `min_area_rect_filter_orient_select`, `dilate_model_points`, `compose_result`, `closest_model`, `filter_contours_unset_max`, alle vier `filter_rects_*`) und die Ergebnistoleranz von `min_enclosing_circle_draw`.
- Exakte Nachbildung statt Toleranz: `Normalize`/`HistogramEqualize` runden mit `round_ties_even`; `Rotate`, `CreateModelTemplateImage` und `AffineWarp` nutzen die OpenCV-Festkomma-`warpAffine`-Interpolation (INTER_LINEAR, 5-Bit-Bilineartabelle, Nullrand); Masken nutzen die OpenCV-`fillPoly`-Rasterung mit Ganzzahl-Scanlines und Grenzlinien; `MinAreaRect`/`rotatingCalipers` ist als Float32-Port umgesetzt; `FitEllipse` rundet die Ausgabefelder auf Float32 und der Eigenvektor-Iterator läuft bis 64 Iterationen; `MinEnclosingCircle` nutzt Float32 sowie OpenCV-`EPS = 1e-4`. 17 Ergebniszahlen im Manifest stehen als exakte Dezimalexpansionen, damit `serde_json` sie ohne 1-ULP-Fehler liest; die Raw-Erwartung in `tests/pipeline_more.rs` ist angepasst.
- Verbleibend sind nur **7 Bildtoleranzen** (`fit_ellipse_draw`, `min_area_rect_keypoints`, `template_match_draw`, `contours_filter_draw`, `min_enclosing_circle_draw`, `min_area_rect_filter_orient_select`, `dilate_model_points`; Renderer-/LINE_AA-/Hershey-/AWT-Unterschiede) und **3 Ergebnistoleranzen** (`fit_ellipse_draw` Winkel `8e-6`, gemessen `7.63e-6`; `template_match_draw` Template-Score `5e-7`, gemessen `2.14e-7`; `simple_ocr` OCR-Score `0.091`, gemessen `0.090642` aus AWT- versus Rust-Font-Rasterung).
- Guard in `tests/vision_parity.rs`: `DeviationGuard` erfasst für jeden Toleranzvergleich die tatsächlich gemessene Abweichung (Bildbudgets sowie Ergebnis-Koordinaten, Durchmesser, Mitte, Größe, Winkel, Template-/OCR-Score und Zahlenwert). Fehlschläge nennen gemessene Abweichung und Toleranz; `cargo test ... --test vision_parity -- --nocapture` gibt einen deterministischen Bericht aller gemessenen Abweichungen aus; positive Toleranzfelder ohne gemessenen Vergleich lassen den Fall fehlschlagen. Neue Regression `deviation_guard_reports_measured_offset_and_tolerance`; die bestehenden Negativtests nutzen die Guard-API. Die Begründung zu `min_area_rect_keypoints` wurde an den gemessenen Gesamtdiff **21766** angepasst; alle übrigen gemessenen Werte stimmen mit den Manifest-Begründungen überein. Manifest weiterhin 92 Fälle / 69 erwartete PNGs, `EXPECTED_CASE_COUNT = 92`.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l` liefert 510). Letzter Commit bleibt `5eab42a3`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features` bestand mit **863 Tests (0 Fehler)** einschließlich 8 Tests in `vision_parity.rs` (92-Fall-Parität und Guard-Test) und 4 Tests in `vision_parity_coverage.rs`; `cargo clippy --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden. Temp-Logs wurden entfernt; `dist-appimage/` blieb unberührt.
- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr `autoDetectSize`.

**Stand 23. Dezember 2026 (Eigenschafts- und Branch-Abdeckung im Paritäts-Coverage-Guard, Arbeitsstand ohne neuen Commit):**
- `tests/vision_parity_coverage.rs` verfolgt jetzt zusätzlich zu den 58 ausführbaren Stufen deren **196 Eigenschaftspfade** und **119 Enum-/Boolean-Zweigpfade** aus `stage_catalog()`. Eigenschaften gelten als abgedeckt, wenn ein Manifestfall sie explizit setzt (inklusive Legacy-/camelCase-/Bindestrich-Aliase) oder der Katalog einen Default liefert; optionale Eigenschaften ohne Default brauchen einen Fixture-Wert oder einen expliziten Ausschluss. Zweige gelten über den effektiven Wert (explizit oder Default) als abgedeckt. Der statische Pfadgraph umfasst damit katalogdefinierte Eigenschaften und Enum-/Boolean-Werte; Zahlen-/Zeichen-Sonderfälle bleiben Fixture-Sache.
- Manifestfehler werden für unbekannte Eigenschaften, doppelte kanonische Zuweisungen über Aliase, falsche Werttypen und unbekannte Enum-Werte gemeldet. `CoverageCheck.missing_paths` listet alle nicht abgedeckten Pfade; der echte Manifesttest verlangt leere Fehler-, Stufen- und Pfadlisten.
- **59 explizite Ausschlüsse** in `PARITY_PATH_EXCLUSIONS` dokumentieren die aktuell nicht abgedeckten Pfade: 3 optionale Eigenschaften ohne Default (`DrawTemplateMatches::color`, `ImageCapture::settleFirst`, `ImageCapture::settleOption`) und 56 Enum-/Boolean-Zweige. Die Begründungen unterscheiden reale ungetestete Zweige, geteilte Rust-Pfade (`Rgb2Gray`/`Gray2Rgb`, nicht-External-`FindContours`-Modi), ignorierte Logging-/Kamera-Flags, den abgelehnten `handleAsCaptured=true`-Pfad und die noch nicht abgedeckten OCR-/Geometrieoptionen. Die Ausschlussprüfung lehnt leere Felder, unbekannte Pfade, nicht ausführbare Stufen, Duplikate, veraltete Einträge (bereits vom Manifest abgedeckt) und Pfadausschlüsse für komplett ausgeschlossene Stufen ab.
- Drei neue fokussierte Tests prüfen ungedeckte Pfade bis zum expliziten Ausschluss, ungültige Ausschlüsse sowie Manifestfehler für unbekannte Eigenschaften, falsche Typen, ungültige Enum-/Boolean-Werte und Alias-Duplikate; die vier bestehenden Stage-Coverage-Tests bleiben erhalten.
- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l` liefert 510). Letzter Commit bleibt `5eab42a3`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht beauftragt).
- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features` bestand mit **866 Tests (0 Fehler)** einschließlich 7 Tests in `vision_parity_coverage.rs` und 8 in `vision_parity.rs` (92-Fall-Parität); `cargo clippy --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden. Temp-Dateien wurden entfernt; `dist-appimage/` blieb unberührt.
- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr `autoDetectSize`.

**Stand 23. Dezember 2026 (Java-/OpenCV-Referenzfixtures für Kamera- und Linsenkalibrierung, Arbeitsstand ohne neuen Commit):**
+- Neuer Fixture-Satz `tests/fixtures/camera-parity/` mit `machine.xml`, `cases.json`, einem deterministischen 160×120-Eingabebild und sechs Java-/OpenCV-4.5.5-Referenz-Remaps; erzeugt mit JDK 21, `target/classes` und der eingebetteten OpenCV-4.5.5-Native-Bibliothek aus den echten Java-Klassen (`AdvancedCalibration`, `LensCalibrationParams`, `ImageCamera.getUnitsPerPixel`/`getCalibratedHeadOffsets`, `Calib3d.initUndistortRectifyMap`, `Imgproc.remap(INTER_LINEAR)`).
+- Sieben Manifestfälle decken ab: Advanced-Bottom-Kalibrierung mit `alpha-percent` 0/50/100 (virtuelle Kameramatrix und -größe 160×68/79/91, Remap, Z-abhängige Skalierung bei Default-Z/0/10 mm), Advanced-Top mit Spiegelung und Nulldistorstion (160×86, Skalierung bei Default-Z/0/20 mm), Legacy-Linsenverzerrung mit achsenabhängigem `units-per-pixel` (0,025/0,03), gespeicherte Offsets mit Inch-Kopf- und Millimeter-Kalibrierungsoffsets samt Rotation sowie deaktivierte Advanced-Kalibrierung als Gate (Offsets gleich Kopfdaten).
+- Neuer Paritätstest `tests/camera_parity.rs` prüft Manifest/Provenienz, exakte Fallliste, virtuelle Matrix/Größe, alle Skalierungen, gespeicherte Offsets und die Remaps. Alle sechs Bilder stimmen pixelgenau mit OpenCV überein (`largest_channel_diff=0`, `mismatched_pixels=0`, `total_channel_diff=0`); Zahlen weichen höchstens um `7e-15` (virtuelle Matrix) bzw. `1.5e-14` (gespeicherte Offsets) ab, geprüft mit `1e-12` Double-Rundungstoleranz.
+- Dabei gefundene und behobene Java-Abweichungen: `ReferenceCamera::calibrated_head_offsets` und `saved_camera_offsets_from_model` übernahmen die Rotation des Kalibrierungsoffsets, obwohl Java `Location.add` nur X/Y/Z addiert und die Kopfrotation beibehält (Testerwartungen 49 → 45 angepasst); die virtuelle Bildgröße wird wie beim OpenCV-JNI-`Size` abgeschnitten statt gerundet; `undistortPoints` bildet die Float32-Punkteingaben/-ausgaben und Iterationen nach; das Remap nutzt die OpenCV-4.5.5-Festkomma-Bilineararithmetik (5-Bit-Bruchteile, 15-Bit-Gewichte, Nullrand).
+- Neue öffentliche Zugriffe: `camera::saved_camera_offsets_for`, `CameraImageTransform::advanced_virtual_camera_matrix` und `CameraImageTransform::advanced_virtual_image_size`.
+- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l` liefert 510). Letzter Commit bleibt `5eab42a3`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht beauftragt).
+- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features` bestand mit **867 Tests (0 Fehler)** einschließlich des neuen `tests/camera_parity.rs`; `cargo clippy --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden. Temp-Generator und -Dateien wurden entfernt; `dist-appimage/` blieb unberührt.
+- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr `autoDetectSize`.
+
**Stand 23. Dezember 2026 (Exakte OpenCV-4.5.5-LINE_8-Konturzeichnung für `contours_filter_draw`, Arbeitsstand ohne neuen Commit):**
+- `DrawContours` zeichnet Umrisse jetzt über einen eigenen Port des OpenCV-4.5.5-Pfads `cvDrawContours`/`ThickLine`/`FillConvexPoly`/`Line2`/`Circle` für nicht-antialiasing LINE_8 mit Ganzzahlkonturen, geschlossenen Kanten, `flags = 2` pro Kante und Festkomma-Koordinaten (`XY_SHIFT = 16`). Die bestehenden Füll- und übrigen Zeichenpfade bleiben unverändert.
+- Die Bildtoleranz für `contours_filter_draw` wurde vollständig aus `tests/fixtures/vision-parity/cases.json` entfernt; der Fall wird jetzt exakt verglichen. Gemessene Abweichung: **374 → 0** fehlerhafte Pixel, Gesamtkanaldifferenz **95370 → 0**, größte Kanaldifferenz **0**. Es verbleiben **6 Bildtoleranzen** (`fit_ellipse_draw`, `min_area_rect_keypoints`, `template_match_draw`, `min_enclosing_circle_draw`, `min_area_rect_filter_orient_select`, `dilate_model_points`) und **3 Ergebnistoleranzen**.
+- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l` liefert 510). Letzter Commit bleibt `5eab42a3`; dieser Arbeitsstand ist nicht committet oder gepusht (nicht beauftragt).
+- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features` bestand mit **867 Tests (0 Fehler)** einschließlich der 92-Fall-Parität ohne `contours_filter_draw`-Toleranz; `cargo test --locked --all-features --test vision_parity` bestand mit 8 Tests; `cargo clippy --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden. `dist-appimage/` blieb unberührt.
+- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben der nicht portierte `[Barcode]`/ZXing-Pfad, die noch nicht verdrahteten OCR-Aktionen der Rust-Live-Feeder und die Persistenz von SimpleOcr `autoDetectSize`.
+
**Nachtrag 23. Dezember 2026 (DeviationGuard-Bildbericht bei erlaubten Pixelfehlern, Arbeitsstand ohne neuen Commit):**
+- `compare_image` in `tests/vision_parity.rs` meldet `image: largest_channel_diff` nur noch dann als eigenständige Toleranz, wenn `max_mismatched_pixels == 0` ist. Bei einem erlaubten Mismatch-Budget bleibt `max_channel_diff` lediglich die Klassifizierungsschwelle; der Bericht zeigt dann nur `mismatched_pixels` und `total_channel_diff`. Die Manifestprüfung verlangt den `largest_channel_diff`-Messwert entsprechend nur noch für eigenständige Pixeltoleranzen.
+- Neuer fokussierter Test `deviation_guard_omits_channel_threshold_when_mismatches_are_allowed`: Ein Pixel mit Differenz 50 besteht bei `max_channel_diff=49`, `max_mismatched_pixels=1` und `max_total_channel_diff=50`; der Bericht enthält keinen eigenständigen `largest_channel_diff`-Eintrag, aber `mismatched_pixels measured=1 tolerance=1` und `total_channel_diff measured=50 tolerance=50`. Der komplementäre Fall ohne erlaubte Mismatches meldet `largest_channel_diff` weiterhin als Toleranz.
+- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l`). Letzter Commit bleibt `5eab42a3`; dieser Nachtrag ist nicht committet oder gepusht (nicht beauftragt).
+- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features` bestand mit **868 Tests (0 Fehler)** einschließlich 9 Tests in `vision_parity.rs`; `cargo clippy --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden.
+- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover fortsetzen.
+
**Nachtrag 23. Dezember 2026 (Review und Nachschärfung von Toleranzaudit und DeviationGuard, Arbeitsstand ohne neuen Commit):**
+- Bildfehlermeldungen unterscheiden jetzt die Klassifizierungsschwelle `max_channel_diff` vom Mismatch-Budget; bei einem Fehler des Gesamtkanaldifferenz-Budgets durch Pixel unterhalb der Schwelle werden jetzt Nichtnull-Differenz-Bounding-Box und Beispiele ausgegeben. Die Beispielerzeugung formatiert nur noch die ersten fünf sowie bis zu fünf Mismatch-Beispiele statt jedes abweichende Pixel.
+- `compare_image` nutzt durchgehend `record_if_tracked`; reine `ignore_rects`-Fälle mit Nullbudgets erzeugen keine `tolerance=0`-Meldungen mehr, echte Abweichungen werden weiterhin erfasst. `DeviationGuard::report_lines` gibt alle Messungen verlustfrei in Einfügereihenfolge aus und paart bei gleichem Scope/Feld keine maximale Messung mehr mit einer fremden Toleranz.
+- Die Manifest-Nachprüfung „produced no measured comparison“ wurde in `missing_measurement_errors` extrahiert; `largest_channel_diff` wird nur noch für eigenständige Pixeltoleranzen (`max_mismatched_pixels == 0`) verlangt. Neue Tests decken erlaubte Mismatches, eigenständige Schwelle, Nullbudget-`ignore_rects` und widersprüchliche Toleranzen für denselben Scope ab. Die RotatedRect-Winkelvalidierung verlangt bei positiver Winkeltoleranz ohne Key-Points jetzt ein nicht-quadratisches erwartetes Rechteck, passend zur Laufzeitmessung.
+- Bereinigung: Die identische OpenCV-4.5.5-`BilinearTab_i`-Tabelle liegt jetzt einmal in `src/image_tools.rs` (`opencv_bilinear_table`, mit Einheitstest) und wird von `camera_image.rs` und `vision/template_stages.rs` genutzt. `DrawContours` begrenzt die Strichstärke auf OpenCVs Maximum 32767 (mit Test); gefüllte Kreise nutzen vereinheitlicht den exakten OpenCV-Mittelpunkt-Port statt zweier Füllalgorithmen.
+- Die dokumentierten Toleranzen bleiben unverändert: **6 Bildtoleranzen** und **3 Ergebnistoleranzen**; keine Toleranz wurde gelockert.
+- Java-Entfernung: **0 Dateien**; weiterhin **510 Java-Dateien im Arbeitsbaum** (`git ls-files '*.java' | wc -l`). Letzter Commit bleibt `5eab42a3`; dieser Nachtrag ist nicht committet oder gepusht (nicht beauftragt).
+- Prüfnachweis mit Rust 1.85.0 auf `x86_64-pc-windows-msvc`: `cargo test --locked --all-features` bestand mit **872 Tests (0 Fehler)** einschließlich 12 Tests in `vision_parity.rs` und 151 Bibliothekstests; `cargo clippy --locked --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden. `dist-appimage/` blieb unberührt.
+- **Nächster Schritt:** unverändert Kamera-/Linsenkalibrierungs-Cutover fortsetzen; bekannte Grenzen bleiben die dokumentierten LINE_AA-/Bildtoleranzen und der nicht portierte `[Barcode]`/ZXing-Pfad.
+
### Java-Retirement-Karte (Stand 23. Dezember 2026)

Grundlage der Karte ist der Stand vor dem Feeder-Cutover:
`git ls-files '*.java' | wc -l` ergab **585** Dateien (538 unter
`src/main/java`, 40 unter `src/test/java`, 6 Skript-Beispiele unter
`src/test/resources/config/ScriptingTest`, 1
`vision-service/scripts/nozzle/NozzleReplay.java`). Die 20 Cutover-Gruppen
unten erfassen jede dieser 585 Dateien genau einmal; Java-Tests sind der
Gruppe des geprüften Subsystems zugeordnet. Die Rangfolge sortiert nach der
Zahl der Java-Dateien, die ein vollständiger Cutover entfernen kann
(Gleichstand = gleicher Rang). Sie ist keine Umsetzungsreihenfolge: Gruppen
mit vielen Dateien (Desktop, SPI, Modell) hängen von allen anderen ab und
fallen zuletzt. Nach dem SimpleOcr-Port, dem Start des Kamera-Cutovers und dem
Kreissymmetrie-Cutover (Arbeitsstand 23. Dezember 2026) verbleiben
**510 Java-Dateien** (585 − 24 gelöschte Feeder-Dateien + 1 neue gemeinsame
Basisdatei − 40 gelöschte Motion-Dateien, davon 39 aus G06 und
`GcodeDriverSolutions.java` − 7 gelöschte Vision-Pipeline-Stufenklassen −
1 `SimpleOcr` − 1 `OcrUtils` − 2 MJPEG-Kamera/Wizard − 1
`DetectCircularSymmetry`). Der laufende Cutover betrifft **Kameras und
Linsenkalibrierung (Rang 7, noch 35 Dateien)**; danach Vision-Pipeline,
Bottom-Vision/Service und Maschinen-Setup. Der Kern von
`DetectCircularSymmetry` ist portiert und die Java-Stufe gelöscht;
`VisionSolutions` enthält die frühere Hilfssuche lokal.

| Rang | Cutover-Gruppe | Java-Dateien | Kurzinhalt/Pfade |
| ---: | --- | ---: | --- |
| 1 | Desktop-UI, Shell, Panels, Dialoge und Swing-Hilfen | 141 | `Main.java`; `gui/**` (140) |
| 2 | Vision-Pipeline-Stufenklassen | 45 | `vision/pipeline/stages/**` ohne `ScriptRun` |
| 3 | SPI-Verträge und abstrakte Basen | 50 | `spi/**` (32) und `spi/base/**` (18) |
| 4 | Kernmodell und Konfiguration | 45 | `model/**` (43) und 2 Modelltests |
| 5= | Maschinen-Setup: Achsen, Heads, Düsen, Tips, Property Sheets | 39 | `machine/reference` (6), `axis` inkl. Wizards (14), `reference/wizards` (12), `psh` (7) |
| 5= | Motion control: Treiber, Aktoren, Signaler (Cutover umgesetzt) | 39 | `driver` (18), Aktoren/Signaler inkl. `reference` (11), Aktor-Wizards (6), 4 Tests |
| 7 | Kameras und Linsenkalibrierung (Cutover begonnen) | 35 | `camera/**` (28), `reference` (5), 2 Tests |
| 8 | Hilfsfunktionen (Geometrie, Vision, Reise, UI) | 30 | `util/**` (27) und 3 Tests |
| 9 | Feeder (Cutover umgesetzt) | 24 | `feeder/**` (20), `ReferenceFeeder`, 3 Tests |
| 10= | Vision-Pipeline-Kern und Editor-UI | 17 | `vision/pipeline` (7), `vision/pipeline/ui` (9), `CvStageTest` |
| 10= | Bottom-Vision, Alternativen, ONNX/Fiduzial und Vision-Dienst | 17 | `vision/alternative` (5), `vision/service` (2), 10 Tests |
| 12 | Events, Listener, Logging, Übersetzungen und Imgur | 16 | `events` (9), `logging` (2), `imgur` (1), Root-Listener/Übersetzung (3), Test |
| 13= | Vision-Hilfsalgorithmen, Düsenmessung und Kalibrierhilfen | 14 | `vision/*.java` (9), 5 Tests |
| 13= | NeoDen4-Maschinen-Plugin | 14 | `machine/neoden4` (8) und Wizards (6) |
| 15 | Java-Scripting, Beispiele, Tests und `ScriptRun` | 13 | `scripting` (3), `ScriptRun`, 6 Beispielskripte, 3 Tests |
| 16= | Maschinen-Vision: Bottom-Vision, Fiduzial, Provider | 11 | `machine/reference/vision` (5) und Wizards (6) |
| 16= | Maschinen-Lösungen und Kalibrierprüfungen | 11 | `solutions` (10) und `VisionSolutionsTest` |
| 18 | Jobprozessor und Simulation | 9 | 4 Hauptklassen/Wizards und 5 Job-Tests |
| 19 | Pandaplacer-Plugin | 3 | `machine/pandaplacer` (3) |
| 20 | Java-Replay-Werkzeug `NozzleReplay` | 1 | `vision-service/scripts/nozzle/NozzleReplay.java` |

#### Gruppen im Detail (in Rangfolge)

1. **Desktop-UI, Shell, Panels, Dialoge und Swing-Hilfen — 141 Dateien.**
   - Inhalt: `Main.java`; `gui/` direkt 22, `gui/components` 24 plus 6
     Reticles, `gui/support` 61, `gui/tablemodel` 11, `gui/wizards` 7,
     `gui/processes` 4, `gui/viewers` 2, `gui/panelization` 2,
     `gui/importer` 1.
   - Rust-Ersatz: `src/desktop/**` (`main`, `state`, `commands`, `dock`,
     `theme`, `job`, `preview`, `playback`, `camera`, `live_run`, `setup`,
     `shell.rs`, `shell/{boards_panels,parts_packages,feeders,machine,vision,issues_log,widgets,format}.rs`),
     `src/import.rs`, `src/gerber.rs`, `src/kicad_mod.rs`,
     `src/configuration/edit.rs`.
   - Blocker: Machine Setup, Feeders und Vision sind noch lesend;
     Pipeline-Editor/-Vorschau, Kamera-Kalibrier-, ROI-, Z-, Board-Location-
     und Panelisierungsdialoge fehlen; Zoom/Pan und Hintergrundaufgaben mit
     Fortschritt/Abbruch fehlen; Issues-and-Solutions-Prüfungen und
     Dateilogging sind unvollständig; 83 Java-Wizards hängen an
     `gui/support`; `Main`/`MainFrame` und Maven/Alt-Installer fallen erst beim
     End-Cutover, wenn alle Bedienabläufe in Rust geprüft sind.
2. **Vision-Pipeline-Stufenklassen — 45 Dateien.**
   - Inhalt: alle 46 Klassen unter `vision/pipeline/stages/**` außer
     `ScriptRun.java` (inklusive `stages/convert/ColorConverter.java`).
   - Rust-Ersatz: `src/vision/pipeline.rs` (61 Stufenbeschreibungen mit
     Vorgaben/Validierung), `src/vision/pipeline_exec.rs` (58 native
     ausführbare Stufenklassen; 32 der 45 verbleibenden Java-Stufen haben
     bereits einen Rust-Executor), `src/vision/image_filters.rs` (Canny,
     CLAHE), `src/vision/circular_symmetry.rs`, `src/vision/ocr.rs`,
     `src/vision/template_stages.rs`; Nachweise in `tests/pipeline_*.rs`,
     `vision_feeder_pipelines.rs`, `template_stages.rs`, `vision_ocr.rs`.
   - Blocker: 13 Stufen sind nicht ausführbar. Als `RequiresOpenCv` markiert:
     `DetectFixedCirclesHough`, `MinAreaRect`. Ohne Katalogeintrag/Executor:
     `ActuatorWrite`, `ColorConverter`, `CreateFootprintTemplateImage`,
     `CreateShapeTemplateImage`, `DetectNozzleEdge`, `DetectRectangleHough`,
     `DetectRectlinearSymmetry`, `GrabCut`, `ParameterBool`,
     `ParameterNumeric`, `SimpleBlobDetector`. Die Java-Hülle
     `DetectCircularSymmetry.java` bleibt vorerst, weil `VisionSolutions` die
     statische `findCircularSymmetry`-Methode und `ScoreRange`/`SymmetryScore`
     nutzt; der Rust-Executor und `src/vision/circular_symmetry.rs` sind aktiv.
     Der SimpleOcr-`[Barcode]`-Pfad (ZXing) ist offen. Für GrabCut,
     SimpleBlobDetector und die verbleibenden Symmetrie-/Hough-Varianten ist
     eine Pure-Rust-Umsetzung oder dokumentierte Streichung nötig;
     Java-Standardpipelines, Wizards und `PipelineControls` verweisen noch auf
     die Klassen.
3. **SPI-Verträge und abstrakte Basen — 50 Dateien.**
   - Inhalt: `spi/*.java` (32) und `spi/base/*.java` (18).
   - Rust-Ersatz: `src/spi/mod.rs` (Traits für Machine, Head, Camera, Feeder,
     Axis, Driver, Actuator, Nozzle, VisionProvider, PartAlignment,
     JobProcessor), `src/spi/concrete.rs` (konfigurationsgestützte Typen),
     `src/model/**`, `src/configuration.rs`, `src/machine.rs`, `src/runtime/**`,
     `src/controller.rs`, `src/camera*.rs`, `src/feeder.rs`, `src/vision.rs`.
   - Blocker: Java-Maschinen-, NeoDen4-, Pandaplacer- und GUI-/Wizard-Klassen
     erweitern oder nutzen diese Verträge. Eigene Rust-Verträge fehlen noch
     für `FocusProvider`, `FiducialLocator`, `MotionPlanner`, `PnpJobPlanner`,
     `Signaler`, `CameraBatchOperation`, `VisionSettings`,
     `PropertySheetHolder`, `WizardConfigurable`, `Locatable`/`Movable`,
     `Definable`, `LinearInputAxis`/`TransformedAxis`. Die konfigurations-
     gestützten SPI-Typen ersetzen noch nicht das gesamte Hardwareverhalten;
     `MachineListener` und Event-Verdrahtung sind Java. Löschung erst nach
     Maschinen-/UI-Aufrufern oder beim End-Cutover.
4. **Kernmodell und Konfiguration — 45 Dateien.**
   - Inhalt: `model/**` (43) sowie `ModelUnitsTest` und
     `CalculateBoardLocationTests`.
   - Rust-Ersatz: `src/model/**` (24 Module), `src/configuration.rs`,
     `src/configuration/edit.rs`, `src/machine.rs`, `src/job.rs`,
     `src/job/files.rs`, `src/geometry.rs`, `src/xml.rs`; Nachweise in
     `tests/configuration*.rs`, `board_models.rs`, `job_models.rs`,
     `*_model.rs`, `machine_structure.rs`, `vision_settings.rs`.
   - Blocker: Java-Modell bleibt Basis für JAXB-/XML-Annotationen, Listener,
     Bindings und alle Java-Subsysteme. Rust fehlen vollständige Entsprechungen
     für `Volume`/`VolumeUnit`, `Motion`/`MotionProfile`/`AbstractMotionPath`/
     `AxesLocation`, `GeometricPath2D`, `RegionOfInterest`, `VisionCompositing`,
     `Solutions`, `PartSettingsHolder`/`PartSettingsRoot`, die allgemeine
     `PlacementsHolder`-Hierarchie und `PseudoPlacement`. Verlustfreie
     Schreib-Backends fehlen für Vision-Settings, Maschine, Feeder, Achsen,
     Kameras, Treiber und Aktoren; Fußabdruck-Pads, Platzierungen,
     Panel-Kinder und Legacy-IDs sind nicht vollständig bearbeitbar.
     `Configuration` enthält außerdem Locale-/Dienst-Lebenszyklus, Listener,
     Imgur- und Scripting-Nebenwirkungen.
5. **Maschinen-Setup: Achsen, Heads, Düsen, Tips, Property Sheets — 39 Dateien.**
   - Inhalt: `machine/reference` direkt 6 (`ContactProbeNozzle`, `ReferenceHead`,
     `ReferenceMachine`, `ReferenceNozzle`, `ReferenceNozzleTip`,
     `ReferenceNozzleTipCalibration`), `axis` 6 plus Wizards 8,
     `reference/wizards` 12 (ohne Job-, Aktor- und Kamera-Wizards), `psh` 7.
   - Rust-Ersatz: `src/model/{machine,head,nozzle,nozzle_tip,axis,job_processor}.rs`,
     `src/machine.rs`, `src/configuration.rs`, `src/spi/**`, `src/motion.rs`,
     `src/runtime/{setup,tip_change,live_vacuum,vacuum,live_plan,live}.rs`,
     `src/simulation.rs`, `src/camera/homing.rs`, `src/alignment.rs`,
     `src/desktop/setup.rs`, `src/desktop/shell/machine.rs` (lesend).
   - Blocker: kein verlustfreies Maschinen-Schreib-Backend, Machine Setup ist
     lesend und Komponenten-Wizards fehlen. Düsen-Tip-Kalibrierung/Rundlauf
     (`ReferenceNozzleTipCalibration`) ist nicht portiert; nur passive
     unkalibrierte Wechsel und gespeicherte Vision-Vorschau existieren.
     `ContactProbeNozzle`-Antastfunktionen fehlen; Jobprozessor/Simulation sind
     teilweise (Ein-/Zweidüsen-Live-Jobs, Single-Nozzle-Planer, kein
     Mehrdüsen-Tip-Planer). Richtungsabhängige Backlash-Kompensation wird im
     Live-Pfad abgelehnt. `ReferenceMachine` registriert fast alle Subsysteme
     und hat 25 externe Java-Referenzen; 20 Setup-Wizards und 7
     Property-Sheet-Halter brauchen Rust-UI. Später Kern-Cutover nach Treibern, Kameras, Feedern und
     Vision.
6. **Motion control: Treiber, Aktoren, Signaler — 39 Dateien (Cutover umgesetzt, Commit `604f4244`).**
   - Inhalt: `driver` 11 plus Wizards 7, `reference/actuator` 1 plus Wizard 1,
     `reference/signaler` 2 plus Wizards 2, `reference` direkt 5
     (`ActuatorInterlockMonitor`, `HttpActuator`, `ReferenceActuator`,
     `ReferenceActuatorProfiles`, `ScriptActuator`), Aktor-Wizards 6; Tests
     `AdvancedMotionTest`, `GcodeDriverTest`, `HttpActuatorTest`, `TestDriver`.
     Zusätzlich wurde `GcodeDriverSolutions.java` entfernt.
   - Rust-Ersatz: `src/model/{driver,actuator}.rs`, `src/controller.rs`,
     `src/gcode.rs`, `src/motion.rs`, `src/motion_profile.rs`, `src/routes.rs`,
     `src/runtime/{actuator,live,live_plan,live_vacuum,auto_feed}.rs`,
     `src/spi/{mod,concrete}.rs`, `src/configuration/edit.rs`,
     `src/desktop/shell/{machine,format}.rs` sowie `tests/motion_*.rs`,
     `tests/actuator_model.rs` und `tests/driver_model.rs`.
   - Verbleibende Lücken: Der Live-Planer führt Bewegungen sequenziell ohne
     Lookahead/Interpolation aus; G-Code-Konsole, Treiber-/Planner-Wizards und
     Plannerschnittstellen fehlen in der Desktop-Oberfläche; `ScriptActuator`
     bleibt ohne Scripting-Engine abgelehnt; simulierte Transporte, Neoden4-
     und Sound-Signaler-Wiedergabe sowie Hardwareprüfung mit realen
     Serial-/TCP-Controllern und Aktoren stehen aus.
7. **Kameras und Linsenkalibrierung — 35 Dateien (Cutover begonnen).**
   - Inhalt: `machine/reference/camera` direkt 14, `camera/calibration` 4,
     `camera/wizards` 10, `ReferenceCameraBatchOperation`, 4 Kamera-Wizards aus
     `reference/wizards`; Tests `AdvancedCalibrationImageModeTest`,
     `BottomCalibrationGeometryTest`.
   - Rust-Ersatz: `src/model/camera.rs` (inklusive MJPEG-Vorgaben),
     `src/capture.rs` (FFmpeg und HTTP-MJPEG; `capture_mjpg_url`),
     `src/capture/discovery.rs` (FFmpeg/DirectShow), `src/camera.rs`,
     `src/camera_image.rs` (virtuelle Matrix, Distortion/Rektifizierung,
     Maßstab/Offsets, `verify_lens_map`),
     `src/camera/{fiducials,homing,fiducial_circle}.rs`,
     `src/desktop/camera.rs`, `src/desktop/camera/**`,
     `src/desktop/shell/machine.rs` (lesend).
   - Blocker: Aufnahme ist FFmpeg (`dshow`/`avfoundation`/`v4l2`) und
     HTTP-MJPEG (`https://` braucht ein TLS-Merkmal für `ureq`; gespeicherte
     `mjpg_timeout_ms` sind noch nicht verdrahtet); native
     `OpenPnpCaptureCamera`, GStreamer, OpenCV-Kamera, ONVIF, Webcams, Bild-,
     Simulated-Up-, Switcher-, Broadcasting- und Settling-Kamera sind nicht
     portiert. Für Alt-/Nischen-Provider ist eine Produktentscheidung nötig
     (XML-Klassennamen müssen lesbar bleiben). Kalibrier-Workflows und
     Wizards, Weißabgleich/Transformationen/Position/Autofokus/Settling/
     Batch-Betrieb, Bottom-Kalibrierablauf und `CameraSolutions`-Integration
     fehlen; keine verlustfreie Kamera-Bearbeitung/UI.
     `BottomCalibrationGeometry.java` bleibt, weil Java-`AdvancedCalibration`
     sie beim Fitten aufruft; der Rust-Ersatz `verify_lens_map` ist aktiv.
     Zwei Tests und Java-Aufrufer (`ReferenceMachine`, Property Sheets,
     `CameraSolutions`, GUI-Prozesse/Wizards) umstellen; reale DirectShow-,
     Licht- und Bottom-Kamera-Abnahme offen.
8. **Hilfsfunktionen (Geometrie, Vision, Reise, UI) — 30 Dateien.**
   - Inhalt: `util/**` (27) sowie `Utils2DTest`, `QuickHullTest`,
     `TavellingSalesmanTest`.
   - Rust-Ersatz: `src/geometry.rs`, `src/model/**`, `src/alignment.rs`,
     `src/routes.rs`, `src/simulation.rs`; `src/image_tools.rs`,
     `src/camera_image.rs`, `src/vision/{pipeline_exec,template_stages}.rs`,
     `src/nozzle.rs`, `src/tape_vision.rs`; `src/feeder.rs`,
     `src/controller.rs`, `runtime/{auto_feed,live_strip_camera,strip_vision,live_tray,live_plan}.rs`;
     `src/xml.rs`, `src/configuration/edit.rs`,
     `src/desktop/{state,commands,shell/widgets}.rs`.
   - Blocker: keine vollständige OpenCV-/OCR-Parität (`SimpleOcr`, `GrabCut`,
     `SimpleBlobDetector`, Symmetrie-Stufen; `OcrUtils`, `KernelUtils`,
     `OpenCvUtils`). Travel/TSP, QuickHull, CameraWalker und Zyklen-/Graph-
     Helfer sind nicht vollständig portiert; Mehrdüsen-Tip-Planer fehlt.
     `GcodeServer` ist ein Java-Testhelfer (nur nötig, falls Tests bleiben).
     Generische Helfer hängen an Java Beans/Swing/tinylog und fallen nach den
     Aufrufern; die drei Tests brauchen Rust-Abdeckung in Geometrie/Route/
     Simulation.
9. **Feeder — 24 Dateien (Cutover am 22. Dezember 2026 umgesetzt).**
   - Entfernt: `machine/reference/feeder` direkt 9, `feeder/wizards` 11,
     `ReferenceFeeder` und die 3 Tests `BlindsFeederTest`,
     `StripTapeAutoSetupTest`, `StripTapeHoleDetectorTest`; eine gemeinsame
     Java-Wizard-Basis (`org.openpnp.gui.support.AbstractFeederConfigurationWizard`)
     bleibt für andere Plugins erhalten.
   - Rust-Ersatz: `src/feeder.rs` (Parser/Zustand für Auto, Tube, Tray/
     RotatedTray, Strip, Drag, Lever, PushPull, Blinds, LoosePart,
     AdvancedLoosePart, Heap, Photon, Schultz/Slot, Rapid; `Cursor`,
     `FeedSlot`, `parse_live_feeder`, `live_pockets_with_vision`, Strip-Auto-Setup),
     `src/runtime/{live,live_plan,auto_feed,live_tray,live_strip_camera,strip_vision,photon}.rs`,
     `src/tape_vision.rs`, `src/simulation.rs`, `src/configuration/edit.rs` und
     `src/desktop/shell/feeders.rs` (verlustfreie Bearbeitung für alle 17
     Klassen). Live: PushPull-Feedsequenz, Blinds-Abdeckung/CheckOpen, Kamera-
     Vision für Loose/Advanced/Heap, Template-Vision für Drag/Lever,
     Strip-Parallaxe und Auto-Setup. Testersatz in `tests/live_feeders.rs`,
     `tests/drag_feeder.rs`, `tests/lever_feeder.rs`, `tests/feeder_java_removal.rs`,
     `tests/tape_vision.rs`, `tests/other_feeders.rs`, `tests/schultz_blinds_feeder.rs`,
     `tests/pushpull_feeder.rs` sowie Unit-Tests; Java-Quellen kompilieren mit
     `javac` (555 Dateien, 0 Fehler; nur Deprecation-Warnungen).
   - Verbleibend (kein Java-Blocker): OCR-Aktionen (`SimpleOcr`, Blinds-Array-
     Label, PushPull-OCR) sind im Live-Pfad eng abgelehnt; die komplette
     Heap-Mechanik (Rühren/Stochern/Dropbox/Vakuumdifferenz) ist noch nicht
     portiert; PushPull-Kalibrierung verschiebt noch keine vorberechneten
     Feed-Koordinaten und speichert keine Statistik; Drag/Lever-Vision
     korrigiert die Pick-Pose, nicht den Feed-Start. Reale Feeder-/Slotbank-
     Abnahme bleibt offen.
10. **Vision-Pipeline-Kern und Editor-UI — 17 Dateien.**
    - Inhalt: `vision/pipeline` direkt 7 (`CvPipeline`, `CvStage`, `Stage`,
      `Property`, Terminal-/Parameterbasen), `vision/pipeline/ui` 9,
      `CvStageTest`.
    - Rust-Ersatz: `src/model/vision_settings.rs` (`CvPipeline`, `CvStage`,
      Eigenschaften/Parameter, XML-Roundtrip), `src/vision/pipeline.rs`
      (Beschreibungen/Vorgaben/Validierung), `src/desktop/shell/vision.rs`
      (lesende Zusammenfassung); Tests `vision_settings.rs`,
      `pipeline_stages.rs`, Shell-Vision-Tests.
    - Blocker: kein Rust-Pipeline-Editor, keine Stufen-Umsortierung, kein
      Eigenschafts-Editor, Bildbetrachter oder Ergebnispanel. 15 Java-Dateien
      nutzen `PipelineControls`/`CvPipelineEditor`/Editor-UI (6 Feeder-Wizards,
      Kamera-/Nozzle-Tip-Kalibrier-Wizards); 28 Java-Hauptdateien nennen
      `CvPipeline` und 10 `CvStage` außerhalb von Vision/Scripting, darunter
      Modelleinstellungen, `ReferenceBottomVision`, Wizards und
      `ReferenceFiducialLocator`. `CvStageTest` erst nach Abdeckung der
      Java-Testsuite ersetzen.
11. **Bottom-Vision, Alternativen, ONNX/Fiduzial und Vision-Dienst — 17 Dateien.**
    - Inhalt: `vision/alternative` 5 (`BottomVisionEngine`,
      `DatumCalibrationFiducial`, `LocalBottomVisionClient`,
      `OnnxFiducialDetector`, `OnnxHomingFiducial`), `vision/service` 2; Tests
      `OnnxBottomVisionSettingsTest`, `OnnxBottomVisionTest`,
      `ReferenceBottomVisionInheritanceTest`, `ReferenceBottomVisionOffsetTest`,
      `ReferenceBottomVisionTest`, `ReferenceFiducialLocatorTest`,
      `VisionCompositingTest`, `LocalBottomVisionClientTest`,
      `OnnxFiducialDetectorTest`, `VisionServiceControllerTest`.
    - Rust-Ersatz: `src/vision.rs` (`VisionClient::health/infer/infer_rgb`,
      `VisionTask::{BottomVision,Homing}`), `src/runtime/live_bottom_camera.rs`,
      `src/runtime/bottom_alignment.rs` (`correct_bottom_place`),
      `src/camera/{fiducials,homing,fiducial_circle}.rs`,
      `src/desktop/camera/{fiducials,inference}.rs`, `src/desktop/setup.rs`,
      `src/desktop/live_run.rs`; `vision-service/` (Python-ONNX-Dienst,
      synthetische Modelle, HTTP-Vertrag).
    - Blocker: kein Rust-Lebenszyklus für den Vision-Dienst (Start/Stopp/
      Health-Überwachung, gebündelte Python-Wahl, Installationsdialog/
      Einstellungen); `VisionServiceController` bleibt dafür nötig.
      Windows-Start des Dienstes ist laut README ungeprüft, synthetische
      Gewichte sind keine produktiven Teiledetektoren. Der Dienstvertrag kennt
      nur `bottom-vision` und `homing`; Entsprechungen für
      `OnnxFiducialDetector`, `OnnxHomingFiducial`, `DatumCalibrationFiducial`
      und `BottomVisionEngine` fehlen. OpenCV-Bottom-Pipelines brauchen die 22
      fehlenden Pipeline-Stufen; `OpenCvVisionProvider` fehlt. Java-Aufrufer
      (`ReferenceBottomVision` 7, `ReferenceFiducialLocator` 5,
      `BottomVisionSettings` 12, `FiducialVisionSettings` 9,
      `AbstractPartAlignment` 4, `AbstractPartSettingsHolder` 3, Wizards/GUI)
      umstellen; Modellklassen bleiben bis zum Modell-/Vision-Cutover.
      Produktive ONNX- und Hardwareabnahme offen.
12. **Events, Listener, Logging, Übersetzungen und Imgur — 16 Dateien.**
    - Inhalt: `events` 9, `logging` 2, `imgur` 1, Root-Dateien
      `ConfigurationListener`, `CameraListener`, `Translations` (3),
      `LocalisationTest`.
    - Rust-Ersatz: kein allgemeiner Event-Bus; direkte Callbacks sowie
      `src/desktop/{state,commands,main}.rs` für Konfigurations-Reload und
      Auswahlwiederherstellung; Rust-stdout/stderr und Desktop-Fehlerzustand
      in `src/desktop/shell/issues_log.rs`; für Übersetzungen und Imgur gibt es
      keinen Ersatz.
    - Blocker: Java-Events/Listener werden von Swing-Panels, Tabellen,
      Maschinenklassen und Kameras aufgerufen; Verhalten vor Löschung
      portieren. Dateilogging/tinylog und Diagnose-Upload (Imgur) sind nicht
      portiert; Entscheidung nötig. `translations.properties` und sechs
      lokalisierte Bundles werden von 124 Java-Dateien genutzt; Rust muss
      Übersetzungen übernehmen oder Java-Lokalisierung dokumentiert aufgeben.
      `LocalisationTest` erst nach dieser Entscheidung entfernen.
13. **Vision-Hilfsalgorithmen, Düsenmessung und Kalibrierhilfen — 14 Dateien.**
    - Inhalt: `vision/*.java` 9 (`BottomCalibrationTrace`, `FluentCv`,
      `LensCalibration`, `NozzleBackgroundImage`, `NozzleBoreFocus`,
      `NozzleGeometry`, `Ransac`, `SimpleHistogram`, `TemplateImage`); Tests
      `OpenCvTest`, `VisionUtilsTest`, `NozzleBackgroundImageTest`,
      `NozzleBoreFocusTest`, `NozzleGeometryTest`.
    - Rust-Ersatz: `src/camera_image.rs` (gespeicherte erweiterte
      Linsenkalibrierung), `src/vision/pipeline_exec.rs` (teilweise `FluentCv`),
      `src/vision/template_stages.rs` (teilweise `TemplateImage`/Matching),
      `src/nozzle.rs` (`inspect_bore`, `inspect_file`, `BoreSearch`,
      `BoreInspection`, `BoreMeasurement`, Fokusmessung),
      `vision-service/scripts/nozzle/{focus,inkling_focus}.py`,
      `src/camera/{fiducials,homing}.rs` und `src/runtime/bottom_alignment.rs`
      (teilweise).
    - Blocker: keine Rust-Ports von `Ransac`, `SimpleHistogram`, vollständigem
      `FluentCv`, vollständigem `NozzleGeometry` (Außenkante, Ellipsenachsen/
      Residuen, Replay-JSON), `NozzleBackgroundImage.maskAndBlur` und
      `BottomCalibrationTrace`. `LensCalibration` mit Schachbrett-/Kreisgitter-
      Erkennung und Kalibrierlösung fehlt (Rust wendet nur gespeicherte
      Parameter an). `NozzleGeometryTest` braucht `DetectNozzleEdge`.
      Java-Aufrufer (`FluentCv` 5, `NozzleBoreFocus` 5, `Ransac` 3,
      `BottomCalibrationTrace` 3, `TemplateImage` 3, `LensCalibration` 1,
      `NozzleBackgroundImage` 1, `SimpleHistogram` 1) in Kamera, Düsen-Tip,
      Autofokus, Bottom-Kalibrierung, Solutions, Blinds/FeederVisionHelper,
      Kalibrierprozess und `TemplateImageControl` umstellen. `OpenCvTest` prüft
      nur Java-OpenCV-Laden, `VisionUtilsTest` Java-Utils/Swing; ohne OpenCV-
      Linken in Rust sind Pure-Rust-Ports oder dokumentierte Streichungen
      nötig.
14. **NeoDen4-Maschinen-Plugin — 14 Dateien.**
    - Inhalt: `machine/neoden4` 8 (`NeoDen4Driver`, Feeder-Aktor, Kameras,
      Kamera-Treiber/-Handler, Feeder, Signaler, Switcher-Kamera) und 6 Wizards.
    - Rust-Ersatz: kein eigener NeoDen4-Code; generisches `src/machine.rs` und
      `src/model/**` lesen/speichern Klassennamen tolerant,
      `src/spi/concrete.rs` ist nur konfigurationsgestützt,
      `src/desktop/shell/machine.rs` zeigt Einträge lesend.
    - Blocker: vollständiger Rust-Port von Treiber, Feeder, Kamera, Aktor und
      Signaler inklusive optionaler nativer Kamera-DLL (`NeodenCamera.dll`/
      `libneodencam`, JNA) und UI nötig, oder ausdrückliche Produktentscheidung,
      das Plugin als nicht unterstützt zu streichen und XML lesbar zu halten.
      Externe Java-Referenzen und 6 Wizards umstellen; keine eigenen Tests im
      Paket.
15. **Java-Scripting, Beispiele, Tests und `ScriptRun` — 13 Dateien.**
    - Inhalt: `scripting` 3 (`ScriptEngineKeyedPooledObjectFactory`,
      `ScriptFileWatcher`, `Scripting`), `vision/pipeline/stages/ScriptRun.java`,
      6 Java-Beispiele unter `src/test/resources/config/ScriptingTest/**`; Tests
      `EmptyNozzleCaptureScriptTest`, `NozzleRunoutCaptureScriptTest`,
      `ScriptingTest`.
    - Rust-Ersatz: keiner. `src/vision/pipeline.rs` markiert `ScriptRun` als
      `RequiresScripting`; `pipeline_exec.rs` lehnt es mit „requires the Java
      scripting engine, which is not ported“ ab.
    - Blocker: Produktentscheidung nötig: Rust-Scripting-Engine/API umsetzen
      oder Scripting dokumentiert als nicht unterstützt streichen. `ScriptRun`
      ist nicht ausführbar; Tests nutzen Nashorn/BeanShell/JS-Capture-Skripte.
      Java-Aufrufer `ScriptActuator`, `ScriptingSolutions`,
      `ScriptActuatorConfigurationWizard`, `ReferenceMachine`, `MainFrame`,
      `Configuration` und `CvPipelineEditor` umstellen/entfernen; Beispiel-
      Java-Skripte, Event-Watcher-Ressourcen und Testfixtures erst danach löschen.
16. **Maschinen-Vision: Bottom-Vision, Fiduzial, Provider — 11 Dateien.**
    - Inhalt: `machine/reference/vision` direkt 5 (`AbstractPartAlignment`,
      `AbstractPartSettingsHolder`, `OpenCvVisionProvider`, `ReferenceBottomVision`,
      `ReferenceFiducialLocator`) und `vision/wizards` 6
      (Bottom-/Fiduzial-/ONNX-/OpenCV-Provider-/BottomVision-/Fiduzial-Wizards).
    - Rust-Ersatz: `src/vision.rs`, `src/vision/{pipeline,pipeline_exec,template_stages}.rs`,
      `src/runtime/{live_bottom_camera,bottom_alignment}.rs`,
      `src/camera/{fiducials,fiducial_circle,homing}.rs`,
      `src/model/vision_settings.rs`, `src/desktop/camera/inference.rs`,
      `src/desktop/shell/vision.rs` (lesend), Python-Vision-Köpfe.
    - Blocker: nur zwei Vision-Service-Aufgaben; kein `OpenCvVisionProvider` und
      keine OpenCV-Pipeline-Ausführung für Bottom/Fiduzial; kein vollständiger
      ONNX-Bottom-/Fiduzial-Detektor jenseits des Python-Dienstes; der Live-Pfad
      akzeptiert nur eine aktive Alignment-Klasse und braucht explizite Kamera-/
      Dienstkonfiguration. Pipeline-Editor, Bottom-Settings-UI, Kalibrier- und
      Fiduzial-Konfiguration sowie Bottom-Kalibrierprozess fehlen. Java-Aufrufer
      (`ReferenceBottomVision` 7, `ReferenceFiducialLocator` 5,
      `AbstractPartAlignment` 4, `AbstractPartSettingsHolder` 3, Wizards/GUI)
      umstellen; mit Rang 2, 10, 11 und 17 koordinieren. Produktive Modelle und
      Hardwareabnahme offen.
17. **Maschinen-Lösungen und Kalibrierprüfungen — 11 Dateien.**
    - Inhalt: `machine/reference/solutions` 10 (`ActuatorSolutions`,
      `AxisSolutions`, `CalibrationSolutions`, `CameraSolutions`,
      `GcodeDriverSolutions`, `HeadSolutions`, `KinematicSolutions`,
      `NozzleTipSolutions`, `ScriptingSolutions`, `VisionSolutions`) und
      `VisionSolutionsTest`.
    - Rust-Ersatz: nur Teilbausteine: `src/desktop/shell/issues_log.rs` zeigt
      Ladewarnungen/Fehler (vollständige Java-Issues-and-Solutions-Prüfungen
      ausdrücklich nicht portiert), `src/runtime/setup.rs`,
      `src/camera/homing.rs`, `src/alignment.rs`, `src/motion.rs` liefern
      einzelne Homing-/Fiduzial-/Rebase-/Kinematik-Operationen.
    - Blocker: kein Rust-Issues-and-Solutions-Rahmenwerk mit Prüf-/Anwenden-
      Ablauf. Alle zehn Bereiche fehlen: Aktor-/Achsen-/Head-/Düsen-Tip-
      Kalibrierung, G-Code-Befehlsvorschläge, Kamera-Settling/-Kalibrierung,
      kinematische und Kalibrier-Meilensteine, Vision-Lösungen.
      `ScriptingSolutions` hängt an der Scripting-Entscheidung;
      `VisionSolutionsTest` braucht Ersatz. Lösungen ändern Konfigurationen,
      daher zuerst verlustfreies Maschinen-Schreib-Backend und die Ziel-
      Subsysteme; Java-Solutions-UI/-Modell-Aufrufer umstellen. Später Cutover.
18. **Jobprozessor und Simulation — 9 Dateien.**
    - Inhalt: `ReferencePnpJobProcessor`, `SimulationModeMachine`,
      `ReferencePnpJobProcessorConfigurationWizard`,
      `SimulationModeMachineConfigurationWizard`; Tests `BasicJobTest`,
      `JobProcessorTest`, `ReferenceJobProcessorRetryTests`, `SampleJobTest`,
      `SamplePanelizedJobTest`.
    - Rust-Ersatz: `src/model/job_processor.rs`, `src/job.rs`/`src/job/**`,
      `src/runtime/{live,live_plan,live_vacuum,vacuum,auto_feed,setup}.rs`,
      `src/simulation.rs`, `src/desktop/{live_run,job}.rs`; Tests
      `job_processor_{runtime,retries,settings,model}`, `job_files`, `jobs`,
      `live_job`, `simulation`.
    - Blocker: Live-Pfad unterstützt Ein-/Zweidüsen-Jobs; Simulation nutzt
      einen sequenziellen Single-Nozzle-Planer und keinen Java-Mehrdüsen-Tip-
      Planer. Jobprozessor-Einstellungen, vollständige Retry-/Sample-Abläufe
      und `SimulationModeMachine`-Verhalten fehlen; Tests hängen an
      `CameraListener`/MPEG-Listener und vollständigen Fehlerabläufen.
      `ReferenceMachine`-Registrierung, Wizard und GUI-Job-Panel-Aufrufer
      umstellen; Abnahme mit realen und synthetischen Jobs.
19. **Pandaplacer-Plugin — 3 Dateien.**
    - Inhalt: `machine/pandaplacer` 3 (`AbstractPandaplacerVisionFeeder`,
      `BambooFeederAutoVision`, `BambooFeederAutoVisionConfigurationWizard`).
    - Rust-Ersatz: kein eigener Code; nur generische XML-Klassennamen-Toleranz.
      Java nutzt OpenCV-/Vision-Feeder-Pipelines.
    - Blocker: Entscheidung nötig, ob Feed-Aktorik, Post-Pick-Aktorik,
      Vision-Pipeline, Kalibrierauslöser und Wizard in Rust portiert oder als
      nicht unterstützt dokumentiert werden (XML bleibt lesbar). Wizard und
      externe Aufrufer bereinigen; keine eigenen Tests.
20. **Java-Replay-Werkzeug `NozzleReplay` — 1 Datei.**
    - Inhalt: `vision-service/scripts/nozzle/NozzleReplay.java`.
    - Rust-Ersatz: teilweise `src/nozzle.rs` sowie
      `vision-service/scripts/nozzle/{focus,inkling_focus}.py`; `focus.py` liest
      noch das Java-Format `measurements.jsonl`. Kein Rust-CLI zum Wiederabspielen
      eines Fotokatalogs mit SHA-256-Prüfung und `measurements.jsonl`/HTML-
      Bericht.
    - Blocker: vollständiger `NozzleGeometry`-/`DetectNozzleEdge`-Port und
      gleiche JSON-Ausgabe; `docs/NOZZLE-INSPECTION.md` nennt noch
      `javac`/`java`-Befehle. Ersetzen oder Werkzeug samt Dokumentation streichen.

**Abdeckungsnachweis (Summe 585):**

- G01 Desktop-UI 141 = `Main` 1 + `gui` direkt 22 + `components` 24 +
  `components/reticle` 6 + `support` 61 + `tablemodel` 11 + `wizards` 7 +
  `processes` 4 + `viewers` 2 + `panelization` 2 + `importer` 1.
- G02 Pipeline-Stufen 53 = `stages` direkt 53 + `stages/convert` 1 −
  `ScriptRun` 1 (in G15).
- G03 SPI 50 = `spi` 32 + `spi/base` 18.
- G04 Kernmodell 45 = `model` 43 + 2 Root-Tests.
- G05 Maschinen-Setup 39 = `reference` direkt 6 + `axis` 6 + `axis/wizards` 8 +
  `reference/wizards` 12 + `psh` 7.
- G06 Motion control 39 = `reference` direkt 5 + `driver` 11 +
  `driver/wizards` 7 + `actuator` 1 + `actuator/wizards` 1 + `signaler` 2 +
  `signaler/wizards` 2 + `reference/wizards` 6 + 4 Tests.
- G07 Kameras 37 = `camera` direkt 15 + `camera/calibration` 4 +
  `camera/wizards` 11 + `reference` direkt 1 + `reference/wizards` 4 +
  2 Tests.
- G08 Hilfsfunktionen 31 = `util` 28 + 3 Root-Tests.
- G09 Feeder 24 = `feeder` direkt 9 + `feeder/wizards` 11 + `reference`
  direkt 1 (`ReferenceFeeder`) + 3 Tests.
- G10 Pipeline-Kern/UI 17 = `vision/pipeline` direkt 7 + `pipeline/ui` 9 +
  `CvStageTest` 1.
- G11 Bottom-Vision/Service 17 = `vision/alternative` 5 + `vision/service` 2 +
  10 Tests.
- G12 Events/Logging/Übersetzungen 16 = `events` 9 + `logging` 2 + `imgur` 1 +
  3 Root-Dateien (`ConfigurationListener`, `CameraListener`, `Translations`) +
  `LocalisationTest` 1.
- G13 Vision-Hilfen 14 = `vision/*.java` 9 + 5 Tests.
- G14 NeoDen4 14 = `machine/neoden4` 8 + `machine/neoden4/wizards` 6.
- G15 Scripting 13 = `scripting` 3 + `ScriptRun` 1 + 6 Beispielskripte +
  3 Tests.
- G16 Maschinen-Vision 11 = `machine/reference/vision` direkt 5 +
  `vision/wizards` 6.
- G17 Solutions 11 = `machine/reference/solutions` 10 + `VisionSolutionsTest` 1.
- G18 Jobprozessor/Simulation 9 = 2 Hauptklassen + 2 Wizards + 5 Root-Tests.
- G19 Pandaplacer 3 = `machine/pandaplacer` 3.
- G20 NozzleReplay 1 = `vision-service/scripts/nozzle/NozzleReplay.java` 1.

Summe der 20 Gruppen: 141 + 53 + 50 + 45 + 39 + 39 + 37 + 31 + 24 + 17 +
17 + 16 + 14 + 14 + 13 + 11 + 11 + 9 + 3 + 1 = **585**. Darin enthalten:
538 Hauptklassen, 40 Java-Testklassen, 6 Beispielskripte und `NozzleReplay`.

### Allgemeine Kompatibilitäts- und Abnahmearbeiten

- Bestehende Maschinenkonfigurationen, Jobs, Board-, Panel-, Parts- und
  Packages-Dateien mit Rust lesen und ohne Verlust bearbeiten können.
- Controller-Typen und Treiber allgemein abdecken, nicht nur einen
  konfigurierten G-Code-Treiber.
- DirectShow-, Licht- und Kameraabnahme sowie Vision-Dienst mit produktiven
  Modellen an einer autorisierten Maschine prüfen.
- Windows-Desktop-Abläufe prüfen: Konfigurationswechsel, COM-Port-Wahl,
  Journal-Wiederherstellung, Fortschrittsanzeige, Kameraauswahl und
  Vorabprüfung.
- Windows-x64-MSI mit MSVC abnehmen und JVM-freie Installation, Upgrade,
  Start und Deinstallation belegen. Der Windows-PC hat derzeit keinen
  MSVC-Linker; der GNU-Lebenszyklus ist geprüft.

### Java-Abbau nach Funktionsbereichen (Stand 22. Dezember 2026)

Ausgangsstand der Aufstellung waren **585** Java-Dateien (`git ls-files '*.java'
| wc -l` vor dem Feeder-Cutover; 538 unter `src/main/java`, 40 unter
`src/test/java`, 6 Skript-Beispiele unter
`src/test/resources/config/ScriptingTest`, 1
`vision-service/scripts/nozzle/NozzleReplay.java`). Nach dem Feeder-Cutover
(Commit `e107ab59`) enthält der Branch **562 Java-Dateien** (517 Hauptdateien
+ 1 gemeinsame Wizard-Basis, 37 Testklassen, 6 Skript-Beispiele, 1
`NozzleReplay`); `git ls-files '*.java' | wc -l` liefert 562. Entfernt
wurden insgesamt 234 Java-Dateien, eine gemeinsame Basisdatei kam hinzu (233
Netto-Löschungen). Die übrigen Klassen ohne direkte Erwähnung sind überwiegend
JUnit-Testklassen sowie Pipeline- oder JAXB-Klassen, die per Reflection,
Paket-Scan, JAXB oder XML-Klassenname geladen werden.

Legacy-Klassennamen in gespeicherten XML-Dateien bleiben lesbar:
`GcodeDriver`/`GcodeAsyncDriver` in `src/controller.rs:378`, `src/gcode.rs:55`,
`src/runtime/live_plan.rs:173-177`; `ReferenceSlotAutoFeeder`/`SlotSchultzFeeder`
in `src/feeder.rs:11-23` und `src/runtime/live_plan.rs:14-25`;
`OpenPnpCaptureCamera` in `src/capture/discovery.rs:53`; `ReferenceBottomVision`
in `src/runtime/live_bottom_camera.rs:23`. Die Rust-Tests bauen die gespeicherten
Fully-Qualified-Namen ebenfalls nach (`tests/live_job.rs:73,623,711,1334`,
`tests/controller_setup.rs:46`, `src/runtime/live_vacuum.rs:388`).

#### Controller: `GcodeDriver.java`, `GcodeAsyncDriver.java`

- **Java-Dateien:** `machine/reference/driver/GcodeDriver.java`,
  `GcodeAsyncDriver.java` (erbt von `GcodeDriver`), `AbstractReferenceDriver.java`,
  `AbstractMotionPlanner.java`, `ReferenceAdvancedMotionPlanner.java`,
  `ReferenceDriverCommunications.java`, `SerialPortCommunications.java`,
  `TcpCommunications.java`, `SimulatedCommunications.java`, `NullDriver.java`,
  `NullMotionPlanner.java`; Wizards `driver/wizards/GcodeAsyncDriverSettings.java`,
  `GcodeDriverConsole.java`, `GcodeDriverGcodes.java`, `GcodeDriverSettings.java`;
  Tests `src/test/java/GcodeDriverTest.java`,
  `org/openpnp/machine/photon/PhotonFeederLoadingTest.java`.
- **Rust-Ersatz:** `src/controller.rs` (`ControllerQuery::load`, `connect`,
  `begin_live`, `execute_move`, `execute_boolean`, `execute_numeric`,
  `read_position`, `read_actuator`, `home_for_setup`, `rebase_rotation`,
  `rebase_xy`, `validate_live_*`, `write_controller_configuration`),
  `src/gcode.rs` (`GcodeConfiguration`, `CommandSession`, `preview_absolute_move`,
  `preview_rotation_rebase`, `preview_xy_rebase`, `boolean_commands`,
  `numeric_actuator_commands`, `actuator_read`, `response_patterns`),
  `src/motion.rs` (`Kinematics`), `src/routes.rs` (`preview_routes`,
  `BooleanActuation`, `NumericActuation`), `src/runtime/live_plan.rs`
  (`LivePlan`, `LiveAction`), `src/runtime/setup.rs`. CLI: `preview`, `run`,
  `controller-position`, `controller-actuator`, `controller-jog-xy`,
  `controller-rebase-rotation`, `controller-tip-change`, `configure-controller`,
  `axes`.
- **Verbleibende Java-Aufrufer:** `machine/photon/PhotonFeeder.java:248-253`,
  `machine/reference/ContactProbeNozzle.java:885-937`,
  `ReferenceMachine.java:508-509` (Registrierung), `SimulationModeMachine.java:568-591`,
  `axis/ReferenceControllerAxis.java:170` (Kommentar),
  `driver/GcodeAsyncDriver.java`, `driver/GcodeDriver.java`,
  `driver/wizards/GcodeAsyncDriverSettings.java`, `GcodeDriverConsole.java`,
  `GcodeDriverGcodes.java`, `GcodeDriverSettings.java`,
  `solutions/ActuatorSolutions.java`, `AxisSolutions.java`,
  `GcodeDriverSolutions.java`, `HeadSolutions.java`,
  `spi/base/AbstractDriver.java`, `GcodeDriverTest.java`,
  `PhotonFeederLoadingTest.java`.
- **Prüfnachweis:** `tests/controller.rs`, `tests/controller_live.rs`,
  `tests/gcode.rs`, `tests/motion.rs`, `tests/routes.rs`, `tests/live_job.rs`
  (`live_async_driver_requires_reported_retract_before_confirming_placement`).
  Auf Windows: Rust-1.85-MSVC-Cross-Check und Clippy für `7b17b6f53`; 158 Tests
  unter x64-GNU für `04bbf2a48`; 45 Bibliothekstests und 13 Live-Job-Tests für
  `627b38e9b`; 164 Tests und Clippy für `920500200`.
- **Blocker:** Java ist weiterhin die Basis für Untertreiber, Pre-Move-Befehle,
  Motion Planner, `ContactProbeNozzle`, `PhotonFeeder`, `SimulationModeMachine`,
  G-Code-Wizards und `GcodeDriverTest.java`. Rust unterstützt genau einen
  konfigurierten G-Code-Treiber, lehnt `supporting-pre-move` ab und verlangt
  beim `GcodeAsyncDriver` `reported-location-confirmation`. Vor dem Entfernen
  müssen diese Aufrufer und unterstützten Treiberfunktionen umgestellt sein.

#### Feeder: `ReferenceSlotAutoFeeder.java`, `SlotSchultzFeeder.java`

- **Java-Dateien:** `machine/reference/feeder/ReferenceSlotAutoFeeder.java`
  (erbt von `ReferenceAutoFeeder.java`), `SlotSchultzFeeder.java` (erbt von
  `SchultzFeeder.java`), Wizards
  `feeder/wizards/ReferenceSlotAutoFeederConfigurationWizard.java`,
  `SlotSchultzFeederConfigurationWizard.java`; verwandte Klassen
  `ReferenceAutoFeeder.java`, `ReferenceTubeFeeder.java`,
  `ReferenceStripFeeder.java`, `ReferencePushPullFeeder.java`,
  `ReferenceHeapFeeder.java`, `BlindsFeeder.java`,
  `ReferenceLoosePartFeeder.java`, `AdvancedLoosePartFeeder.java`,
  `StripTapeHoleDetector.java` und die zugehörigen Wizards; Tests
  `BlindsFeederTest.java`, `StripTapeAutoSetupTest.java`,
  `StripTapeHoleDetectorTest.java`. (`ReferenceDragFeeder` und
  `ReferenceLeverFeeder` wurden inzwischen live portiert und mit ihren Wizards
  entfernt.)
- **Rust-Ersatz:** `src/feeder.rs` (`Feeder::parse`, `Feeder::parse_slot`,
  `slot_assignment`, `slot_pick_pose`, `live_pockets_with_vision`,
  `requires_live_vision`), `src/machine.rs` (`feeders`), `src/runtime/auto_feed.rs`,
  `src/runtime/live_plan.rs` (Feeder-Vorprüfung), `src/runtime/live_tray.rs`
  (`TrayCursors::confirm_pick`, `confirm_observed_pick`,
  `confirm_skipped_auto_pick`, `confirm_tip_change`, `persist_xml`),
  `src/runtime/live_vacuum.rs`, `src/runtime/live_strip_camera.rs`,
  `src/runtime/strip_vision.rs`, `src/simulation.rs` (`simulate`). CLI:
  `preview --auto-feed --vacuum`, `simulate`, `run`. Rust liest die
  Slot-Zuordnung aus `ReferenceAutoFeederSlot.banks` und
  `SchultzFeederSlot.banks` (`src/feeder.rs:22-23`).
- **Feeder-Cutover (22. Dezember 2026):** Die 24 Klassen/Wizards/Tests der
  Feeder-Gruppe sind entfernt; `ReferenceMachine` und die übrigen Aufrufer
  enthalten keine Codeverweise mehr. Die gemeinsamen Java-Basen
  `org.openpnp.spi.base.AbstractFeeder` und
  `org.openpnp.gui.support.AbstractFeederConfigurationWizard` bleiben für
  Neoden4-, Pandaplacer- und Slot-Feeder-Wizards erhalten.
- **Prüfnachweis:** `tests/live_job.rs` (`live_auto_feeder_defaults_omitted_values_to_boolean_off`,
  `live_numeric_auto_feeder_executes_only_qualified_outputs`,
  `live_schultz_feeder_approaches_before_feed_and_reuses_the_numeric_address_for_post_pick`,
  `live_auto_feeder_skip_next_is_consumed_only_after_confirmed_pick`,
  `live_cli_feeds_each_tray_pocket_for_its_placement`,
  `static_strip_persists_pockets_and_vision_strip_requires_camera_preflight`,
  `live_strip_camera_checks_position_and_image_before_pick`), `tests/routes.rs`,
  `tests/simulation.rs`, `tests/tape_vision.rs`. Auf Windows: Slot-`SkipNext`
  und Fehlpick im 158-Test-Lauf für `04bbf2a48`; 13 Live-Job-Tests für
  `627b38e9b`; 14 für `25abacde9`; 164 Tests für `920500200`.
- **Blocker:** Kein Java-Blocker mehr für die Feeder-Gruppe. Offen bleiben
  OCR-Aktionen, die vollständige Heap-Mechanik, PushPull-Feedkoordinaten- und
  Statistik-Kalibrierung, Drag/Lever-Feed-Start-Korrektur sowie die reale
  Feeder-/Slotbank-Abnahme (Loopback- und Offline-Tests sind vorhanden).

#### Kamera/Vision: `OpenPnpCaptureCamera.java`, `ReferenceBottomVision.java`, `VisionServiceController.java`

- **Java-Dateien:** `machine/reference/camera/OpenPnpCaptureCamera.java`,
  `vision/ReferenceBottomVision.java`, `vision/service/VisionServiceController.java`,
  `vision/service/VisionServiceInstallationDialog.java`; verwandte Klassen
  `camera/ReferenceCamera.java`, `ImageCamera.java`, `SimulatedUpCamera.java`,
  `BottomCameraCalibration.java`, `OpenCvCamera.java`, `GstreamerCamera.java`,
  `Webcams.java` und Wizards unter `camera/wizards/`;
  `vision/ReferenceFiducialLocator.java`, `OpenCvVisionProvider.java`,
  `AbstractPartAlignment.java`, `model/BottomVisionSettings.java`,
  `OnnxBottomVisionSettings.java`, `vision/alternative/*`, `vision/pipeline/**`.
  Tests: `ReferenceBottomVisionTest.java`, `ReferenceBottomVisionOffsetTest.java`,
  `ReferenceBottomVisionInheritanceTest.java`, `OnnxBottomVisionTest.java`,
  `OnnxBottomVisionSettingsTest.java`, `VisionCompositingTest.java`,
  `VisionServiceControllerTest.java`, `LocalBottomVisionClientTest.java`,
  `OnnxFiducialDetectorTest.java`, `AdvancedCalibrationImageModeTest.java`,
  `BottomCalibrationGeometryTest.java`, `NozzleBackgroundImageTest.java`.
- **Rust-Ersatz:** `src/capture.rs` (`capture`, `capture_rgb`, `capture_raw_rgb`),
  `src/capture/discovery.rs` (`discover`, `match_directshow_profiles`,
  `check_live_devices`), `src/camera.rs` (`CameraCalibration`, `CameraFrame`,
  `CameraProfile`, `camera_profiles`), `src/camera_image.rs`,
  `src/camera/fiducials.rs`, `src/camera/fiducial_circle.rs`,
  `src/camera/homing.rs`, `src/vision.rs` (`VisionClient::health`, `infer`,
  `infer_rgb`), `src/nozzle.rs` (`inspect_bore`, `inspect_file`),
  `src/tape_vision.rs` (`detect_row`, `detect_file`),
  `src/runtime/live_bottom_camera.rs`, `src/runtime/bottom_alignment.rs`,
  `src/runtime/live_strip_camera.rs`, `src/runtime/strip_vision.rs`,
  `src/desktop/camera.rs` und `src/desktop/camera/{fiducials,frame,inference}.rs`.
  CLI: `camera-devices`, `camera-capture`, `camera-frame`, `vision health`,
  `vision infer`, `vision homing-measurement`, `measure-fiducial`,
  `controller-measure-fiducial`, `controller-visual-home`, `nozzle-focus`,
  `tape-vision`, `run` mit `--bottom-camera-device`, `--strip-camera-device`,
  `--fiducial-*`.
- **Verbleibende Java-Aufrufer:** `OpenPnpCaptureCamera`:
  `ReferenceMachine.java:462`, `camera/ImageCamera.java`,
  `camera/SimulatedUpCamera.java`, `OpenPnpCaptureCameraConfigurationWizard.java`,
  `solutions/CameraSolutions.java`, `vision/alternative/DatumCalibrationFiducial.java`.
  `ReferenceBottomVision`: `ReferenceMachine.java:202`,
  `vision/ReferenceFiducialLocator.java`, `BottomVisionSettingsConfigurationWizard.java`,
  `ReferenceBottomVisionConfigurationWizard.java`, `gui/FeedersPanel.java`,
  `gui/wizards/PackageCompositingWizard.java`, `solutions/AxisSolutions.java`,
  `model/BottomVisionSettings.java`, `OnnxBottomVisionSettings.java`,
  `util/VisionUtils.java` und sieben Java-Tests. `VisionServiceController`:
  `gui/MainFrame.java:515`, `gui/PartsPanel.java:205`,
  `gui/VisionSettingsPanel.java:165,231`, `vision/ReferenceBottomVision.java:700`,
  `VisionServiceInstallationDialog.java`, `VisionServiceControllerTest.java`.
- **Prüfnachweis:** `tests/camera.rs`, `tests/capture.rs`, `tests/vision.rs`,
  `tests/fiducial_camera.rs`, `tests/nozzle.rs`, `tests/tape_vision.rs`,
  `tests/live_job.rs` (`live_bottom_camera_corrects_placement_and_stops_on_inference_failure`,
  `live_strip_camera_checks_position_and_image_before_pick`), Unit-Tests in
  `src/capture/discovery.rs`, `src/runtime/live_bottom_camera.rs`,
  `src/runtime/bottom_alignment.rs`, `src/camera/fiducial_circle.rs`,
  `src/desktop/camera*.rs`. Auf Windows: `616bbc318` prüfte FFmpeg-Pfad,
  simulierte Aufnahme und PNG; `7e74fe896` ordnete gespeicherte Profile
  DirectShow-Pfaden zu; die eingebettete Python-Laufzeit startete einen
  JVM-freien Dienst mit synthetischen Modellen für beide Köpfe. Für
  `9c7bd63f` bestanden lokale Tests, Clippy und fmt sowie 167 Windows-Tests
  unter x64 GNU. Produktive Vision-Modelle und reale Bottom-Vision-Abnahme
  stehen offen.
- **Blocker:** Java-Kamera- und Vision-Aufrufer sowie Wizards sind noch aktiv.
  Rust ersetzt die Kameraerfassung nur über FFmpeg und hat keinen Ersatz für
  Installation und Start des Python-Vision-Dienstes; `VisionServiceController`
  bleibt daher für den Dienstlebenszyklus nötig. OpenCV-Pipelines und
  `OpenCvVisionProvider` sind nicht portiert. Erweiterte Kamerakalibrierung wird
  im Live-Pfad unterstützt (virtuelle Kameramatrix, Verzeichnungs- und
  Rektifizierungs-Remap, Maßstab aus virtueller Brennweite und gespeicherte
  Kalibrierversätze). Die reale DirectShow-, Licht- und Bottom-Vision-Abnahme
  an der Maschine steht aus.

#### Maschineneinrichtung

- **Java-Dateien:** `machine/reference/ReferenceMachine.java`,
  `ReferenceHead.java`, `ReferenceNozzle.java`, `ReferenceNozzleTip.java`,
  `ReferenceNozzleTipCalibration.java`, `axis/*.java` mit `axis/wizards/*.java`,
  `solutions/CalibrationSolutions.java`, `KinematicSolutions.java`,
  `NozzleTipSolutions.java`, `CameraSolutions.java`, `HeadSolutions.java`,
  `vision/ReferenceFiducialLocator.java`; Desktop-Einrichtung:
  `gui/MachineSetupPanel.java`, `MachineControlsPanel.java`,
  `JogControlsPanel.java`, `gui/wizards/*`.
- **Rust-Ersatz:** `src/runtime/setup.rs` (`jog_xy_at_safe_z`,
  `rebase_rotation_at_safe_z`, `visual_home_at_safe_z`,
  `measure_fiducial_at_safe_z`, `measure_fiducials_at_safe_z`,
  `prepare_fiducials`, `capture_fiducials_on_controller`),
  `src/camera/homing.rs`, `src/camera/fiducial_circle.rs`,
  `src/camera/fiducials.rs`, `src/alignment.rs` (`Alignment::fit`, `apply`),
  `src/nozzle.rs` (`inspect_bore`), `src/runtime/tip_change.rs`
  (`preview_tip_change`, `preview_tip_change_with_saved_vision`,
  `execute_passive_tip_change`, `inspect_passive_tip_change`,
  `finalize_passive_tip_change`), `src/motion.rs`, `src/routes.rs`,
  `src/desktop/setup.rs`. CLI: `init-config`, `check-config`, `axes`,
  `controller-jog-xy --home`, `controller-rebase-rotation`,
  `controller-measure-fiducial`, `controller-visual-home`,
  `controller-tip-change`, `finalize-tip-change`, `tip-change-preview`,
  `configure-controller`.
- **Verbleibende Java-Aufrufer:** `ReferenceMachine.java` registriert und
  initialisiert die Einrichtungsklassen; `gui/MachineSetupPanel.java` und die
  Axis-/Nozzle-/Feeder-Wizards binden Kalibrierung und Einstellungen an die
  Java-Oberfläche. Die Java-Kalibrierklassen (`ReferenceNozzleTipCalibration`,
  `CalibrationSolutions`, `NozzleTipSolutions` usw.) haben aktive Aufrufer in
  der Java-Anwendung und in Java-Tests.
- **Prüfnachweis:** `tests/controller_setup.rs`, `tests/controller_live.rs`
  (`setup_home_verifies_raw_xyz_and_preserves_unrelated_rotation`),
  `tests/tip_change.rs` (fünf Tests), `tests/alignment.rs`, `tests/nozzle.rs`,
  `tests/camera.rs`, `tests/fiducial_camera.rs`, Unit-Tests in
  `src/camera/homing.rs` und `src/camera/fiducial_circle.rs`. Auf Windows:
  GNU-MSI-Lebenszyklus und Vorabchecks; reale Einrichtungsabnahme steht aus.
- **Blocker:** Die vollständige Einrichtung (Düsen-Tip-Kalibrierung und
  Rundlauf, erweiterte Kamerakalibrierung, Achsen- und Feeder-Konfiguration)
  ist noch nicht portiert. Die kombinierte Sequenz ist nur mit Testdoppeln
  geprüft; Hardwareabnahme und physischer Düsenwechsel im Live-Job stehen aus.
  Deshalb bleiben `ReferenceMachine.java` und die Java-Einrichtungsklassen
  vorerst bestehen.

#### Desktop

- **Java-Dateien:** `src/main/java/org/openpnp/Main.java`, `gui/MainFrame.java`,
  `gui/JobPanel.java`, `JobPlacementsPanel.java`, `MachineSetupPanel.java`,
  `MachineControlsPanel.java`, `JogControlsPanel.java`, `FeedersPanel.java`,
  `BoardsPanel.java`, `PartsPanel.java`, `PackagesPanel.java`,
  `VisionSettingsPanel.java`, `LogPanel.java`, `IssuesAndSolutionsPanel.java`,
  `gui/components/CameraPanel.java`, `CameraView.java`, Importeure und
  Panelisierungsdialoge sowie die Wizards unter `gui/wizards/` und
  `gui/components/` (zusammen 164 Dateien unter `org/openpnp/gui`).
- **Rust-Ersatz:** `src/desktop/main.rs` (Job öffnen, bearbeiten, speichern,
  simulieren, Journals wiederherstellen), `src/desktop/preview.rs`,
  `src/desktop/playback.rs`, `src/desktop/live_run.rs` (Live-Job-Dialog mit
  Vorabprüfung, Kameraauswahl, Fortschritt), `src/desktop/setup.rs`
  (Maschineneinrichtung und passiver Düsenwechsel), `src/desktop/camera.rs` und
  `src/desktop/camera/{fiducials,frame,inference}.rs`; gemeinsame Logik in
  `src/runtime/`, `src/job.rs`, `src/machine.rs`, `src/import.rs`.
- **Verbleibende Java-Aufrufer:** `Main.java` startet die Java-Anwendung,
  `MainFrame.java` baut Menü, Panels und den Vision-Dienst-Schalter ein. Alle
  gui-Panels und Wizards sind noch Teil des Java-Programms.
- **Prüfnachweis:** Unit-Tests in `src/desktop/main.rs`
  (`simulated_copy_restarts_with_remaining_placements_and_preserves_source`,
  `staging_can_be_reversed_without_creating_a_job_change`),
  `src/desktop/playback.rs` (drei Tests), `src/desktop/camera.rs` (fünf Tests),
  `src/desktop/camera/fiducials.rs` (zwei), `src/desktop/camera/frame.rs` (zwei),
  `src/desktop/camera/inference.rs` (eins). Auf Windows: Start über das
  Startmenü nach Installation und Upgrade mit dem GNU-MSI ist bestanden; die
  Abnahme von Journal-Wiederherstellung, Fortschrittsanzeige, COM-Port-Wechsel,
  Kameraauswahl und Vorabprüfung im Windows-Desktop steht offen.
- **Blocker:** Der vollständige Bedienablauf mit Einrichtung, Kalibrierung und
  maschineller Fehlerbehebung fehlt; mehrere Java-Panels und Wizards haben
  keinen Rust-Ersatz. Java-Einstiege `Main.java` und `MainFrame.java` können
  erst entfernt werden, wenn diese Abläufe abgedeckt und geprüft sind.

**Nächster offener Schritt zum Java-Abbau:** Zuerst die allgemeine
Programmstruktur und danach die verbleibenden Funktionen der Kandidaten und
ihrer Aufrufer ersetzen; erst danach Klassendatei, Registrierung, Wizards und
ersetzte Tests gemeinsam entfernen. Dieses Arbeitspaket ist reines Inventar
und Vorbereitung, kein Java-Abbau.

**Arbeitspaket 20. Dezember 2026:** Java-Dateien entfernt: 0; verbleibend:
**791** (`git ls-files '*.java'`). Frühere Rust-Commits: `920500200` (passive
Düsenwechsel im Live-Job), `9c7bd63f` (erweiterte Kamerakalibrierung),
`5fe582ec` (AGENTS.md und todo.md). 164 bzw. 167 Windows-Tests unter x64 GNU
und lokale Prüfungen bestanden; Inventar siehe oben. Kein Java-Abbau, nur
Portierung und Vorbereitung. **Fokuswechsel:** Die frühere Ausrichtung auf
einen einzelnen Bestückungsjob/Blade10 wurde beendet. Nächster offener Schritt
ist der allgemeine Struktur-Port des Programms (Configuration, Model/SPI,
Desktop-Shell) ohne neue Maschinenoptimierung; in diesem Paket wurde kein
neuer Commit erstellt.

**Arbeitsstand 20. Dezember 2026 (Struktur-Port, nicht committet):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/configuration.rs` / `src/machine.rs`: zentrale `Configuration` lädt
  Maschine, Parts, Packages sowie Boards-, Panels- und Vision-Settings-Kataloge
  und wird in CLI, Desktop, Playback, Runtime und Live-Pfad verwendet. Die
  Maschinenstruktur (Treiber, Achsen, Heads, Düsen, Kameras, Aktoren) wird
  gelesen und im Desktop angezeigt.
- `src/model/`: Grundmodelle portiert (`LengthUnit`, `Length`, `Point`,
  `Location`, `Area`, `Rectangle`, `Part`, `Package`, `Footprint`, `Pad`)
  sowie `Board`, `Panel`, `HolderLocation`, `Placement`, `PlacementType` und
  die `Fiducial`-Schnittstelle mit legacy-kompatiblem XML-Parsing und Tests.
- `src/spi/`: Kernverträge für Maschine, Head, Kamera, Feeder, Treiber,
  Achsen, Aktor, Düse, Vision und Jobprozessor als Rust-Traits. In
  `src/spi/concrete.rs` sind konkrete, konfigurationsgestützte Typen
  (`ConfigMachine`, `ConfigHead`, `ConfigNozzle`, `ConfigCamera`,
  `ConfigAxis`, `ConfigDriver`, `ConfigActuator`, `ConfigFeeder`) angebunden;
  Kennungen und Zustand sind echt, Hardware-Aktionen melden klar, dass keine
  Hardware-Schnittstelle verbunden ist.
- `src/desktop/`: MainFrame-Shell mit zehn Bereichen; Job, Boards, Panels,
  Parts, Packages, Vision, Feeders, Machine Setup, Issues and Solutions und
  Log zeigen echte geladene Zustände. Fehlende Bearbeitung, Windows- und
  Dateilogging-Funktionen bleiben klar gekennzeichnet.
- Prüfung: alle lokalen Tests, Clippy und `cargo fmt --check` bestanden. Die
  Desktop-Oberfläche wurde nicht visuell geprüft; Windows wurde nicht erneut
  geprüft. Kein Java-Abbau und kein Commit.
- Nächster offener Schritt: die neuen `Board`-, `Panel`- und
  `Placement`-Modelle in Konfiguration, Job- und Desktop-Boards/Panels
  einbinden, danach Bearbeiten und Speichern der Konfiguration sowie die
  Feature-Portierung je Java-Bereich fortsetzen.

**Arbeitspaket 20. Dezember 2026 (Modelleinbindung, nicht committet):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/configuration.rs`: `BoardReference` trägt das geladene
  `Board`-Modell (`board`), `PanelReference` das geladene `Panel`-Modell
  (`panel`). Dateien werden über `Board::load` / `Panel::load` gelesen;
  fehlende oder defekte Dateien erzeugen weiterhin Warnungen und werden
  übersprungen, Duplikate und relative Pfade bleiben wie bisher. Die
  Legacy-Attribute `class` und `name` bleiben über `class_name` und `name`
  erhalten (`src/model/board.rs`, `src/model/panel.rs`).
- `src/job.rs`: Der Jobplaner nutzt statt eigener `Placements`/`Placement`-
  Parser die Modelle `Board`, `Panel`, `Placement`, `HolderLocation` und
  `Location`. Modernes `<root-panel>`, Panel-Kinder, Board- und Paneldateien
  werden über die Modellparser gelesen; Legacy-`<board-locations>`,
  `<panels><panel>`-Arrays, Spiegelung auf der Unterseite, Status- und
  Enabled-Maps, Pseudo-Fiducials und Abhängigkeitsprüfung bleiben erhalten.
  `<fiducials>` in Boarddateien werden nun ebenfalls über das Modell gelesen.
- `src/desktop/shell.rs`: Die Boards- und Panels-Bereiche zeigen echte
  Modelldaten: Abmessungen mit Einheiten und mm-Umrechnung, Platzierungs- und
  Fiducial-Zählungen, Platzierungstabellen, Panel-Kinder, Pseudo-IDs und
  Legacy-Array-Angaben. Fehlende Einheiten führen zu einer klaren Anzeige
  statt zu einem Absturz.
- Prüfung: `cargo test --locked --all-features`, `cargo clippy --locked
  --all-features --all-targets -- -D warnings`, `cargo fmt --all --check` und
  `git diff --check` bestanden. Neue Tests decken die geladenen Legacy-Modelle
  in `tests/configuration.rs` und die Formatierung in `src/desktop/shell.rs`
  ab. Die Desktop-Oberfläche wurde nicht visuell geprüft; Windows wurde nicht
  erneut geprüft. Kein Java-Abbau; Commit `4219fd60`.
- Nächster offener Schritt: Bearbeiten und verlustfreies Speichern der
  Konfiguration sowie die Anbindung von `ConfigMachine` an Runtime und
  Machine Setup, danach die Feature-Portierung je Java-Bereich fortsetzen.

**Arbeitspaket 20. Dezember 2026 (Konfigurationsbearbeitung und SPI-Anbindung, nicht committet):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/configuration/edit.rs` und `src/configuration.rs`: verlustfreie
  XML-Bearbeitung für Boards und Panels (Name, Abmessungen, Platzierungsfelder,
  Legacy-Tags und -Typen), Katalogbearbeitung für `boards.xml`/`panels.xml`
  sowie atomisches Speichern mit Validierung. Tests in
  `tests/configuration_edit.rs`.
- `src/spi/concrete.rs`, `src/runtime.rs`, `src/desktop/shell.rs`: typisierte
  Zugriffe auf `ConfigMachine`; `JobRun` besitzt die konfigurationsgestützte
  SPI-Maschine; Machine Setup zeigt die Maschine über diese SPI-Typen.
- `src/runtime/vacuum.rs`: Vakuumprüfung nutzt `Configuration` und das
  `Package`-Modell statt direktem `packages.xml`-Parsing.
- Prüfung: `cargo test --locked --all-features`, Clippy mit
  `-D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden.
  Desktop nicht visuell geprüft, Windows nicht erneut geprüft. Kein Java-Abbau
  und kein Commit für dieses Paket.
- Nächster offener Schritt: Feature-Portierung je Java-Bereich fortsetzen,
  zuerst Controller-/Treiberfunktionen (z. B. Pre-Move-Befehle) und weitere
  Feeder-Typen.

**Arbeitspaket 20. Dezember 2026 (Pre-Move und VisionSettings-Modell, nicht committet):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/gcode.rs`, `src/controller.rs`, `src/runtime/live_plan.rs`,
  `src/runtime/setup.rs`: `supporting-pre-move` wird nicht mehr pauschal
  abgelehnt. Der Treiber liest `supporting-pre-move` sowie Achsenbefehle und
  Auflösung aus `machine.xml`; `using-letter-variables` zusammen mit
  Pre-Move bleibt ein klarer Konfigurationsfehler. Live- und Setup-Bewegungen
  liefern die vorherige Achsenkoordinate, setzen `{Coordinate}` ein und senden
  die Pre-Move-Befehle vor dem Hauptbefehl. Offline-Vorschauen ohne vorherige
  Position (Routen, CLI, Tip-Change-Vorschau) lassen Pre-Move-Befehle aus;
  Live-Pfad und Setup verwenden die strenge Variante. Tests in
  `tests/gcode.rs`, `tests/controller_live.rs` und `src/runtime/live_plan.rs`.
- `src/model/vision_settings.rs`, `src/model/mod.rs`, `src/configuration.rs`:
  VisionSettings als Modell mit gemeinsamen Feldern, Bottom-/Fiducial-Typen,
  ONNX-Erkennung, Pipeline-Metadaten und Parameterzuordnungen portiert; die
  Konfiguration nutzt das Modell statt eines eigenen Parsers. Die vollständige
  OpenCV-Pipeline wird noch nicht ausgeführt oder bearbeitet. Tests in
  `tests/vision_settings.rs` und `tests/configuration.rs`.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Desktop nicht
  visuell geprüft, Windows nicht erneut geprüft. Kein Java-Abbau. Commit und
  Push: `cd6fab35` auf `codex/rust-port`.
- Nächster offener Schritt: Pre-Move auch in Offline-Vorschauwegen mit
  bekannter Ausgangsposition nutzen und danach weitere Feeder-Typen sowie
  Kamera-/Vision-Pipelines bereichsweise portieren.

**Arbeitspaket 20. Dezember 2026 (Job-Modell, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/model/job.rs` und `src/model/mod.rs`: `org.openpnp.model.Job` als
  Modell portiert mit Version, modernem `<root-panel>`, verlustfreien
  Legacy-`<panels>`-Arrays, Legacy-`<board-locations>` (`LegacyJobLocation`),
  allen vier State-Maps, Job-Fehlerbehandlung sowie Zustands-Helfern für
  Placed-, Enabled-, Check-Fiducials- und Error-Handling-Zustände.
- `src/job.rs` und `src/job/files.rs`: Der Jobplaner und die Job-XML-
  Bearbeitung nutzen das `Job`-Modell statt des privaten `JobDefinition`-
  Parsers. Array-Spiegelung, Status- und Enabled-Maps, Pseudo-Fiducials,
  Abhängigkeitsprüfung und XML-Ausgabe bleiben unverändert. Tests in
  `tests/job_models.rs`, `tests/jobs.rs` und `tests/job_files.rs`.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Desktop nicht
  visuell geprüft, Windows nicht erneut geprüft. Kein Java-Abbau. Commit und
  Push auf `codex/rust-port` nach Abschluss dieses Pakets.
- Nächster offener Schritt: Pre-Move in Offline-Vorschauwegen mit bekannter
  Ausgangsposition nutzen und weitere Feeder-Typen sowie Kamera-/Vision-
  Pipelines bereichsweise portieren.

**Arbeitspaket 20. Dezember 2026 (Pre-Move in Offline-Vorschauen und ReferenceDragFeeder, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/routes.rs`: Kontakt- und Rückzugspunkt nutzen den jeweils vorherigen
  Routenpunkt als Ausgangsposition für Pre-Move-Befehle; die erste Anfahrt
  nutzt eine optionale bekannte Startposition (`preview_routes_with_start`).
  Ohne Startposition bleiben Pre-Move-Befehle an der ersten Anfahrt aus.
- `src/runtime/tip_change.rs`, `src/runtime.rs`: Spätere Rack-Punkte nutzen
  den vorherigen Punkt für Pre-Move; neue Vorschauvarianten mit bekannter
  Startposition. Die Live-Ausführung berechnet die Befehle vor der Bewegung
  aus der tatsächlich gemeldeten Controllerposition.
- `src/main.rs`: Wiederholbare Option `--previous-axis AXIS=COORD` für
  `axes`, `simulate --motion` und `tip-change-preview`, um bekannte
  Ausgangspositionen in Offline-Vorschauen anzugeben. Ohne die Option bleibt
  das bisherige Verhalten erhalten.
- `src/feeder.rs`, `src/machine.rs`, `src/runtime/auto_feed.rs`: Der nächste
  Feeder-Typ `ReferenceDragFeeder` ist als Modell und Offline-Vorschau
  portiert: Pick-Position, Start-/Endposition, Teilungsabstand mit dem
  Legacy-Verhalten von zwei Bauteilen bei 2 mm, Zuführgeschwindigkeit,
  Rückzug, Abzugs-Aktor, Aktor-Bewegungen über `MOVE_TO_COMMAND` sowie
  Head-Offsets und Soft-Limits. Die Offline-Vorschau nutzt die tatsächlich
  übergebene Zuführrate und zeigt das Aktor-Sequenzmuster als Ereignis.
  Die Live-Vorprüfung lehnt Drag-Feeder-Zuführungen klar ab. Tests in
  `tests/drag_feeder.rs`, `tests/routes.rs` und `tests/tip_change.rs`.
- Bekannte Grenzen: Drag-Feeder mit Vision sind in der Offline-Vorschau
  abgelehnt; ebenso transformierte Aktorachsen, `supporting-pre-move`,
  mehrere Treiber im gebündelten Vorschauereignis und die Live-Ausführung
  von Drag-Zuführungen. Die Java-Abkürzung, die bei 0402-Paketnamen
  automatisch 2 mm Teilung setzt, ist nicht nachgebildet; explizite 2-mm-
  Teilung funktioniert. Head-Safe-Z-Bewegungen sind nicht in der Aktor-
  Sequenz enthalten.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Desktop nicht
  visuell geprüft, Windows nicht erneut geprüft. Kein Java-Abbau. Commit
  `8d2c6e1a` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Drag-Feeder-Live-Ausführung und weitere
  Feeder-Typen (z. B. `ReferenceLeverFeeder`) sowie Kamera-/Vision-Pipelines
  bereichsweise portieren.

**Arbeitspaket 20. Dezember 2026 (ReferenceLeverFeeder, Vision-Pipeline-Modell und ReferenceNozzleTip, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/feeder.rs`, `src/runtime/auto_feed.rs`, `tests/lever_feeder.rs`:
  `ReferenceLeverFeeder` als Modell und Offline-Vorschau portiert. Gemeinsamer
  Aktor-Feeder-Parser für Drag und Lever, Push-/Rücklaufzyklen alle 4 mm,
  2-mm-Zweiteilung mit übersprungenem zweiten Feed, Abzugs-Aktor,
  Double-Aktoren, Head-Offsets und Soft-Limits. Die Offline-Vorschau ist in
  Auto-Feed integriert, die Live-Vorprüfung lehnt sie klar ab. Bei deaktivierter
  Vision liefert die Simulation wie Java die gespeicherte Pick-Position; der
  Zwei-Part-Zyklus läuft trotzdem weiter. Tests in `tests/lever_feeder.rs`.
- `src/model/vision_settings.rs`, `src/model/mod.rs`, `tests/vision_settings.rs`:
  `VisionSettings` nutzt jetzt ein strukturelles `CvPipeline`-/`CvStage`-Modell
  mit typisierten Eigenschaften (`PipelineValue`), Attributen, Farben,
  Positionen und generischen Objekten. Geordnete Eigenschaften, unbekannte
  XML-Elemente, Bearbeitungs-API und Validierung erhalten das gespeicherte
  Layout verlustfrei. Die Typen sind über `model` erneut exportiert. Die
  OpenCV-Stufen werden noch nicht ausgeführt.
- `src/model/nozzle_tip.rs`, `src/model/mod.rs`, `src/machine.rs`,
  `src/configuration.rs`, `tests/nozzle_tip.rs`: `ReferenceNozzleTip` mit
  Wechselgeometrie, Geschwindigkeiten, Teileerkennung, Kalibrierungs-
  einstellungen und Pipeline-Metadaten portiert. `MachineConfiguration` lädt
  und speichert die Düsenspitzen; `Configuration` bietet Zugriffe darauf.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Desktop nicht
  visuell geprüft, Windows nicht erneut geprüft. Kein Java-Abbau. Commit
  `26227a11` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Weitere allgemeine Feeder- und
  Maschinenkonfigurationen portieren, Düsenspitzen-Wechsel und
  Vision-Pipeline-Ausführung anbinden sowie weitere Java-Bereiche abbauen.

**Arbeitspaket 20. Dezember 2026 (Auto-/Tube-Feeder, ReferenceNozzle-Modell und Desktop-Modellansichten, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/feeder.rs`, `src/runtime/auto_feed.rs`, `tests/auto_tube_feeder.rs`:
  `ReferenceAutoFeeder` und `ReferenceTubeFeeder` mit gespeicherten Feldern,
  Retry-Version-Migration, Feed-Optionen, Aktor-Auflösung und
  Offline-Vorschauen portiert. Slot-Auto-Feeder nutzen das gespeicherte
  Slot-Offset als Pick-Position. `SkipNext`/`Disable` überspringen die
  Aktorbewegung, ohne den Post-Pick-Aktor zu verlieren. Tests in
  `tests/auto_tube_feeder.rs`.
- `src/model/nozzle.rs`, `src/model/mod.rs`, `src/machine.rs`,
  `src/configuration.rs`, `tests/nozzle_model.rs`: `ReferenceNozzle` als
  Konfigurationsmodell mit Head-Offsets, Achsen, Dwell-Zeiten, Düsenwechsel,
  Vakuum-/Ausblasaktoren, Rotationsmodi, Artikulationswinkeln,
  kompatiblen Spitzen und Bottom-Camera-Offsets portiert. `MachineConfiguration`
  lädt alle Köpfe und validiert IDs sowie geladene Spitzen; `Configuration`
  bietet Zugriffe auf die Referenzmodelle. Tests in `tests/nozzle_model.rs`.
- `src/desktop/shell.rs`: Vision-Panel zeigt Typ und Pipeline-Stufen mit
  aufklappbarer Stufenliste; Feeder-Panel und Machine Setup zeigen
  konfigurierte Feeder mit Retry-Zählern; Machine Setup zeigt Düsenspitzen mit
  Wechselgeometrie, Teileerkennung und Kalibrierungszusammenfassung.
- Bekannte Grenzen: Die neuen Vorschauen für Auto-/Tube-Feeder sind offline;
  die Live-Ausführung von Drag-/Lever-Zuführungen bleibt abgelehnt.
  Aktor-Typ-Migrationen aus Legacy-XML werden validiert statt automatisch
  umgeschrieben. Desktop nicht visuell geprüft, Windows nicht erneut geprüft.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Kein Java-Abbau.
  Commit `0dff8401` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Kamera- und Kopfkonfiguration portieren,
  weitere Feeder-Typen modellieren, Vision-Stufenkatalog ausbauen und danach
  Java-Aufrufer schrittweise ersetzen.

**Arbeitspaket 20. Dezember 2026 (ReferenceCamera-Modell, ReferencePushPullFeeder und Vision-Stufenkatalog, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/model/camera.rs`, `src/model/mod.rs`, `src/machine.rs`,
  `src/configuration.rs`, `tests/camera_model.rs`: `ReferenceCamera` als
  Konfigurationsmodell mit Blickrichtung, Achsen, Head-Offsets, Units-per-Pixel,
  Bildgeometrie, Lichtverhalten, Transformationen, Weißabgleich/Gamma,
  Retry-/Fokus-/Settling-Einstellungen, Objektiv-/Kalibrierungsmetadaten und
  Capture-Eigenschaften portiert. Maschinen- und Head-Kameras werden geladen
  und auf doppelte oder fehlende IDs geprüft; `Configuration` bietet Zugriffe.
- `src/feeder.rs`, `src/runtime/auto_feed.rs`, `tests/pushpull_feeder.rs`:
  `ReferencePushPullFeeder` als Modell mit Pick-Geometrie, Teilungs- und
  Zuführwerten, Precision-Statistik, Pipeline, OCR-Region und
  Kalibrierungsauslöser portiert. Offline-Vorschau und Simulation berücksichtigen
  Feedanzähler, `SkipNext` und `Disable`; die Live-Vorprüfung lehnt Push-Pull-
  Zuführungen klar ab.
- `src/vision/pipeline.rs`, `src/vision.rs`, `tests/pipeline_stages.rs`:
  Katalog von 35 bekannten Java-Vision-Stufen mit Eigenschaftstypen,
  Vorgabewerten, Enum-/Bereichsprüfung, Stufenreferenzen und tolerantem Umgang
  mit unbekannten Klassen. Keine Stufe führt Bilder aus; der Ausführungsstatus
  wird ausgewiesen.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Desktop nicht
  visuell geprüft, Windows nicht erneut geprüft. Kein Java-Abbau. Commit
  `0f4a6c38` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Head-Konfiguration, weitere Feeder-Modelle und
  Desktop-Ansichten für Düsen/Kameras portieren; danach Java-Aufrufer schrittweise
  durch die Rust-Modelle ersetzen.

**Arbeitspaket 20. Dezember 2026 (ReferenceHead, Schultz-/Blinds-Feeder und Desktop-Ansichten, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/model/head.rs`, `src/model/mod.rs`, `src/machine.rs`,
  `src/configuration.rs`, `tests/head_model.rs`: `ReferenceHead` mit
  ID/Name/Klasse, visueller Homing-Methode, Vakuumpumpensteuerung,
  Park-/Soft-Limit-/Kalibrierpositionen, Fiduzialgrößen, Düsenlösung und
  Kind-IDs für Düsen, Kameras und Aktoren portiert. Legacy-camelCase und
  fehlende Head-IDs mit stabilen Fallback-IDs bleiben lesbar; `Configuration`
  bietet Zugriffe auf die Referenzköpfe.
- `src/feeder.rs`, `src/runtime/auto_feed.rs`, `tests/schultz_blinds_feeder.rs`:
  `SchultzFeeder`, `SlotSchultzFeeder` und `BlindsFeeder` als gespeicherte
  Modelle mit Aktor-/Retry-/Feed-Optionen, Blind-Geometrie, Fiduzial- und
  Pocket-Berechnung, Cover-/OCR-Einstellungen und Standard-Pipeline portiert.
  Offline-Vorschauen und Simulation sind angebunden; Blinds-Cover-Bewegung,
  OCR und Vision-Kalibrierung bleiben offline.
- `src/desktop/shell.rs`: Machine Setup zeigt Referenzdüsen mit Head,
  Achsen, Offsets, Rotationsmodus, Dwell, Wechsel-/Vakuum-/Ausblaseinstellungen
  und kompatiblen Spitzen sowie Referenzkameras mit Blickrichtung,
  Auflösung, Offsets, Achsen, Transformationen, Licht- und
  Kalibrierungsübersicht. Lesende Darstellung ohne visuelle Prüfung.
- Bekannte Grenzen: Laufzeit-Homing, Pumpen-Timing und Bewegung sind nicht an
  die neuen Modelle angebunden; Legacy-Aktor-Typmigrationen werden geprüft,
  nicht automatisch umgeschrieben. Windows nicht erneut geprüft.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Kein Java-Abbau.
  Commit `4480ac31` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Aktor-Konfiguration und restliche Feeder-Modelle
  portieren, Vision-Stufenausführung ausbauen und Java-Aufrufer schrittweise
  durch die Rust-Modelle ersetzen.

**Arbeitspaket 20. Dezember 2026 (ReferenceActuator, weitere Feeder-Modelle und reine Rust-Pipeline-Ausführung, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/model/actuator.rs`, `src/model/mod.rs`, `src/machine.rs`,
  `src/configuration.rs`, `tests/actuator_model.rs`: `ReferenceActuator` mit
  Werttypen, Ein-/Aus-Vorgaben, Treiber-/Indexzuordnung, Koordination,
  Interlock-Monitor, Profilen, Maschinenzustands-Aktuierung, Achsen und
  Head-Offsets portiert. Maschinen- und Head-Aktoren werden geladen und auf
  doppelte oder leere IDs geprüft; `Configuration` bietet Zugriffe.
- `src/feeder.rs`, `tests/other_feeders.rs`: `ReferenceLoosePartFeeder`,
  `AdvancedLoosePartFeeder`, `ReferenceHeapFeeder` und `PhotonFeeder` mit
  gespeicherter Konfiguration, Standard-Pipelines, Vorschauen und
  Simulations-Pick-Positionen portiert. Live-Zuführungen bleiben für nicht
  unterstützte Feeder abgelehnt.
- `src/vision/pipeline_exec.rs`, `src/vision.rs`,
  `tests/pipeline_execution.rs`: reine Rust-Ausführung für Kernstufen wie
  `ConvertColor` (Grau/BGR/RGB), `Threshold`, `ThresholdAdaptive`,
  `BlurGaussian`, `BlurMedian`, `MaskCircle`, `MaskPolygon`, `SetColor`,
  `Normalize`, `Rotate` und `DrawImageCenter`. Deaktivierte Stufen werden
  übersprungen; nicht unterstützte Stufen oder Eigenschaften liefern klare
  Fehler. Die bestehende Katalogzusammenfassung bleibt unverändert.
- Bekannte Grenzen: Laufzeit-Aktuierung und Treiberverhalten sind nicht an das
  Aktuormodell angebunden; Treiber-/Achsenreferenzen werden erfasst, nicht auf
  Existenz geprüft. HSV/HLS-Konvertierung, Histogramme, Detektor-/Modellstufen,
  Bilddatei-Ein-/Ausgabe und Skriptstufen bleiben nicht portiert. Desktop
  nicht visuell geprüft, Windows nicht erneut geprüft.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden (nach Korrektur
  der bestehenden Fehlermeldungstexte für Pumpen- und Aktor-IDs gezielt
  `routes`/`actuator_model` wiederholt). Kein Java-Abbau. Commit `407fd9b2`
  und Push auf `codex/rust-port`.
- Nächster offener Schritt: Treiber- und Maschinenkonfiguration portieren,
  weitere Pipeline-Stufen ausführen, Desktop-Ansichten für Kopf/Aktoren
  ergänzen und danach Java-Aufrufer schrittweise ersetzen.

**Arbeitspaket 20. Dezember 2026 (ReferenceDriver-Modell, weitere Pipeline-Stufen und Desktop-Ansichten für Kopf/Aktoren, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/model/driver.rs`, `src/model/mod.rs`, `src/machine.rs`,
  `src/configuration.rs`, `tests/driver_model.rs`: `ReferenceDriver` mit
  G-code-/Async-Einstellungen, Kommandovorlagen, seriellen/TCP-/simulierten
  Kommunikationsdaten, Bewegungs-/Kalibrierfeldern, Achsenbindungen und
  Legacy-Migration portiert. Maschinen- und direkte Treiber werden geladen;
  fehlende IDs älterer Nicht-G-code-Treiber erhalten stabile `driver-N`-IDs,
  doppelte IDs werden abgelehnt. `Configuration` bietet Zugriffe auf die
  Treibermodelle.
- `src/vision/pipeline_exec.rs`, `tests/pipeline_more.rs`: zusätzliche reine
  Rust-Stufen `MaskHsv`, `MaskRectangle`, `HistogramEqualize`,
  `DetectEdgesRobertsCross` und `DetectEdgesLaplacian` mit Eigenschafts-
  validierung und klaren Fehlern für nicht unterstützte Optionen.
- `src/desktop/shell.rs`: Machine Setup zeigt Referenzköpfe mit Homing-,
  Pumpen-, Park-/Soft-Limit-, Fiduzial- und Düsenlösungsdaten sowie
  Referenzaktoren mit Treiber/Index, Werttyp, Koordination, Interlock,
  Profilen, Zustands-Aktuierung und Achsen/Offsets.
- Bekannte Grenzen: Laufzeit-Controller und G-code-Pfade lesen weiterhin
  eigenständig XML; `subDrivers` und vollständige verschachtelte Achsen sind
  nicht modelliert. Weitere Pipeline-Stufen wie Canny/HSV-Konvertierung bleiben
  bewusst nicht ausführbar. Desktop nicht visuell geprüft, Windows nicht erneut
  geprüft.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Kein Java-Abbau.
  Commit `b69cc0ae` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Achsenmodell portieren, Treibermodell in die
  G-code-Konfiguration einbinden, Desktop-Treiberansichten ergänzen und danach
  Java-Aufrufer schrittweise ersetzen.

**Arbeitspaket 20. Dezember 2026 (ReferenceAxis, G-code-Modellanbindung und Desktop-Treiberansichten, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/model/axis.rs`, `src/model/mod.rs`, `src/machine.rs`,
  `src/configuration.rs`, `tests/axis_model.rs`: `ReferenceAxis` für
  Controller-, Linear-Transform-, virtuelle, gemappte und Cam-Achsen mit
  Typ, Treiber, Buchstabe, Auflösung, Einheiten, Grenzwerten, Beschleunigung,
  Ruck, Soft-Limits, Homing/Backlash, Transformkoeffizienten und Legacy-
  Migrationen portiert. Achsen werden in `MachineConfiguration` geladen,
  auf doppelte/fehlende IDs geprüft und über `Configuration` angeboten.
- `src/gcode.rs`, `tests/gcode_model.rs`: Die G-code-Konfiguration leitet
  Einheiten, Buchstaben-/Pre-Move-Flags, Feedrate-Begrenzung, Kommentar-
  behandlung und Kommandovorlagen aus `ReferenceDriver` ab. Legacy-Verhalten
  für fehlende `max-feed-rate` und den Konflikt aus Buchstabenvariablen plus
  Pre-Move bleibt erhalten.
- `src/desktop/shell.rs`: Machine Setup zeigt Referenztreiber mit Klasse,
  Kommunikations-/Serien-/TCP-/Simulationsdaten, Bewegungs-/Async-Werten,
  Kommandoliste und Achsenbindungen; die Feeder-Zusammenfassung zeigt Klasse,
  Feed-Optionen, Pick-Position und gespeicherte Aktor-/Retry-Details.
- Bekannte Grenzen: Laufzeit-Kinematik und Controller nutzen weiterhin ihre
  bestehende XML-Auswertung; Achsen-Treiber-/Input-Referenzen werden erfasst,
  nicht auf Existenz geprüft. Desktop nicht visuell geprüft, Windows nicht
  erneut geprüft.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Kein Java-Abbau.
  Commit `628b9da0` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Achsenmodell in Bewegungs-/Controller-Auswertung
  einbinden, weitere Pipeline-Stufen ausführen, Desktop-Achsenansicht ergänzen
  und danach Java-Aufrufer schrittweise ersetzen.

**Arbeitspaket 20. Dezember 2026 (Achsenmodell-Anbindung, Detektor-Pipeline-Stufen und Desktop-Achsenansicht, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/motion.rs`, `src/controller.rs`, `tests/motion_axis_model.rs`:
  Bewegungs-Kinematik und Controller-Abfragen leiten Achsentyp, Bindungen,
  Soft-Limits, Safe-Zones, Home, Linear-/Mapped-/Cam-Transformationen und
  Einheiten aus `ReferenceAxis` ab. Legacy-camelCase und frühere
  Rotations-Soft-Limits bleiben kompatibel.
- `src/vision/pipeline_exec.rs`, `tests/pipeline_detectors.rs`: reine
  Rust-Stufen `FindContours`, `FilterContours`, `DetectCirclesHough`,
  `DetectLinesHough`, `DrawContours` und `DrawCircles` mit Ergebnismodellen
  für Konturen, Kreise und Linien. Kreiszentren werden wie beim OpenCV-
  Gradienten-Hough über alle Radien akkumuliert; Kandidaten bleiben nach
  Stimmenzahl geordnet. Filter ohne Fläche ergeben leere Listen; fehlende
  oder falsche Vorgängerergebnisse liefern klare Fehler.
- `src/desktop/shell.rs`: Machine Setup zeigt Referenzachsen mit Art, Typ,
  Treiber, Buchstabe, Auflösung, Bewegungs-/Home-Werten, Soft-Limits,
  Safe-Zones, Backlash/Homing, Transform-Eingängen/Koeffizienten sowie
  Mapped-/Cam-Daten.
- Bekannte Grenzen: Laufzeit-Homing, Beschleunigungsplanung und Controller-
  Ausführung bleiben unverändert; Detektorstufen sind vereinfachte reine
  Rust-Umsetzungen und kein OpenCV-Ersatz. Desktop nicht visuell geprüft,
  Windows nicht erneut geprüft.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Kein Java-Abbau.
  Commit `eeb6f1b0` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Weitere Maschinenkonfigurationen und
  Jobprozessor-Einstellungen portieren, Pipeline-Ergebnisse in
  Vision-Abläufe einbinden und Java-Aufrufer schrittweise ersetzen.

**Arbeitspaket 20. Dezember 2026 (Kamera-Modellanbindung, Jobprozessor-Konfiguration und Pipeline-Katalog im Desktop, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/camera.rs`, `tests/camera_model_integration.rs`: Kamera-Kalibrierung
  und Kameraprofile leiten gespeicherte Werte wie Units-per-Pixel,
  Head-Offsets, Tiefenkalibrierung, Default-Z, 3D-Flag und Blickrichtung aus
  `ReferenceCamera` ab; Legacy-camelCase und bisherige Bild-/Kalibrierungs-
  pfade bleiben erhalten.
- `src/model/job_processor.rs`, `src/model/mod.rs`, `src/machine.rs`,
  `src/configuration.rs`, `tests/job_processor_model.rs`:
  `ReferencePnpJobProcessor` mit gespeicherten Planner- und
  Jobprozessor-Einstellungen (Job-Reihenfolge, Retry-/Fault-Grenzen,
  Step-/Mehrdüsen-/Kalibrierungsoptionen, Fiduzial-Ebene, Vorrotation)
  portiert. Das optionale `<pnp-job-processor>`-Element wird geladen und auf
  Duplikate geprüft; `Configuration` bietet einen Zugriff.
- `src/desktop/shell.rs`: Das Vision-Panel zeigt Katalogzusammenfassung,
  bekannte/unbekannte Stufen, Ausführungsstatus mit Begründung sowie
  Validierungswarnungen je Pipeline. Lesende Darstellung ohne visuelle
  Prüfung.
- Bekannte Grenzen: Laufzeit-Jobplanung nutzt das Jobprozessor-Modell noch
  nicht; andere Planner-Klassen bleiben nur über den Klassennamen lesbar.
  Bildtransformationen und erweiterte Kalibrierung nutzen weiterhin ihre
  bestehenden Parser. Windows nicht erneut geprüft.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Kein Java-Abbau.
  Commit `8c2b6a82` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Jobprozessor-Einstellungen in Planung/Ausführung
  anbinden, Pipeline-Ergebnisse in Vision-Abläufe einbinden und weitere
  Java-Aufrufer durch Rust ersetzen.

**Arbeitspaket 20. Dezember 2026 (Modellanbindung in Laufzeitpfaden und Entfernung doppelter XML-Parser, Commit/Push nach Abschluss):**
Java-Dateien entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`).
- `src/simulation.rs`, `src/runtime.rs`, `src/runtime/live.rs`,
  `src/runtime/live_plan.rs`, `tests/job_processor_runtime.rs`: Jobplanung
  nutzt `ReferencePnpJobProcessor` (`simulate_ordered` mit den allgemeinen
  Job-Reihenfolgen Part, PartHeight, PartBoard, HeightPartBoard, BoardPart,
  PickLocation, PickPlaceLocation und Unsorted; Tipp-Reihenfolgen behalten
  die Rangfolge). `JobRun::new` und die Live-Planung nutzen die gespeicherte
  Reihenfolge, die Offline-Vorschau behält die bisherige Rangfolge.
  `fiducial_level` ordnet Fiduzialmarken nach Verschachtelungsebene.
  Planner-Strategie, Retry-Grenzen, Feeder-Fault-Werte, Stepping,
  Mehrdüsen-Optimierung und Vorrotation werden geladen und angeboten, haben
  aber noch keine Laufzeitwirkung.
- `src/runtime/live_plan.rs`, `src/runtime/live.rs`: Treiber-, Kopf-, Düsen-
  und Achsdaten für die Live-Ausführung kommen aus `ReferenceDriver`,
  `ReferenceHead`, `ReferenceNozzle` und `ReferenceAxis` statt aus doppelten
  XML-Feldzugriffen. Rohes XML bleibt für Maschinenklasse, Feeder-Elemente
  und Legacy-Erkennung der fehlenden `max-feed-rate`.
- `src/model/camera.rs`, `src/camera.rs`, `src/camera_image.rs`,
  `src/camera/homing.rs`, `src/capture/discovery.rs`,
  `src/runtime/live_bottom_camera.rs`, `src/runtime/live_strip_camera.rs`,
  `tests/camera_runtime_model.rs`: Kamera-Kalibrierung, Bildtransformation,
  Homing, DirectShow-Profilzuordnung und Live-Kameras nutzen
  `ReferenceCamera` einschließlich erweiterter Kalibrierungsvektoren,
  Settle-Zeiten, Lichtdaten und gespeicherter Offsets. `strip_vision` blieb
  unverändert, weil es Feeder-Felder liest.
- `src/model/head.rs`, `src/model/actuator.rs`, `src/model/axis.rs`,
  `src/runtime/actuator.rs`, `src/runtime/vacuum.rs`,
  `src/runtime/live_vacuum.rs`, `src/runtime/tip_change.rs`,
  `src/runtime/setup.rs`, `src/controller.rs`, `src/gcode.rs`,
  `src/motion.rs`, `tests/head_actuator_axis_runtime.rs`: Kopf-, Aktor-,
  Düsen- und Achsdaten in Vakuumprüfung, Düsenwechsel, Einrichtung,
  Controller-Abfragen, G-code und Kinematik kommen aus den Modellen;
  doppelte Feldparser wurden entfernt. `routes.rs` enthielt keinen XML-Parser.
  Rohes XML bleibt für G-code-Verbindungs-/Befehlselemente in Teilpfaden des
  Controllers und für die explizite Achslängen-Syntaxprüfung in `SetupHome`.
  Die strukturelle Prüfung doppelter `vacuum-actuator-name`-Elemente bleibt,
  weil `ReferenceNozzle` sie noch nicht validiert.
- Prüfung: `cargo test --locked --all-features` (391 Tests), Clippy mit
  `-D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden.
  Kein Java-Abbau. Commit `add2710` und Push auf `codex/rust-port`.

**Arbeitspaket 20. Dezember 2026 (17 ungenutzte Java-Klassen entfernt und restliche XML-Duplikate bereinigt, Commit/Push nach Abschluss):**
Java-Dateien entfernt: **17**; verbleibend: **774** (`git ls-files '*.java'`:
707 unter `src/main/java`, 62 unter `src/test/java`, 6 Skript-Beispiele,
1 Vision-Skript).
- Entfernte Java-Klassen (jeweils repo-weit ohne Referenz, Test,
  Reflection-, JAXB-, Importer- oder Pipeline-Ladepfad):
  `gui/ScriptAction.java`, `gui/components/SeparatorComboBox.java`,
  `gui/support/{AreaCellValue,BoundProperty,PartConverter,PropertyEdit,VolumeCellValue,VolumeConverter}.java`,
  `gui/tablemodel/{HeadsTableModel,PadsTableModel}.java`,
  `model/{GeometricArea,MassUnit}.java`,
  `util/{CameraLatencyTest,CaptureTest,FiniteStateMachine,IconViewer}.java`,
  `vision/pipeline/ui/StandaloneEditor.java`.
- Bewusst behalten: Importer-Klassen (Laden per Paket-Scan),
  `model/eagle/xml/ObjectFactory.java` (JAXB) und Pipeline-Stufen
  (XML-Klassenname).
- `src/model/driver.rs`, `src/controller.rs`, `src/runtime/live_plan.rs`,
  `tests/runtime_model_cleanup.rs`: Treiberverbindung, Timeout, Einheiten,
  Buchstabenvariablen, Befehlsvorlagen und Setup-Homing nutzen
  `ReferenceDriver`/`DriverCommand`. Gespeicherte Anwesenheitsflags erhalten
  die Legacy-Unterscheidung für fehlende `max-feed-rate` und optionale
  Kommunikationsabschnitte; die Maschinenklassenprüfung nutzt
  `MachineStructure`. Rohes XML bleibt für die Treiberelementsuche und
  -bearbeitung in `gcode_driver` sowie die explizite Achslängen-Syntaxprüfung.
- `src/feeder.rs`, `src/runtime/strip_vision.rs`: Das Strip-Modell trägt
  Klasse, `vision-enabled`, Parallaxdurchmesser, Extrapolationsdistanz und
  gespeicherte Referenzlochdaten; Strip-Vision liest diese Felder aus dem
  Modell. Die Live-Planung liest Feeder-Elemente weiterhin roh, weil
  feeder-spezifische Live-Prüfungen kein gemeinsames Modell nutzen.
- Maven/Java-Compile war auf dem Windows-PC nicht verfügbar (`mvn` fehlt);
  die Java-Prüfung erfolgte repo-weit per `git grep` auf Namen und
  Reflection-Pfade.
- Prüfung: `cargo test --locked --all-features` (inkl.
  `job_processor_runtime`, `camera_runtime_model`,
  `head_actuator_axis_runtime`, `runtime_model_cleanup`), Clippy mit
  `-D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden.
  Commit `700adaf` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Java-Aufrufer vollständig ersetzter Bereiche
  umstellen und weitere Java-Klassen nach jeweiligem Bereich entfernen;
  verbleibende Laufzeit-XML-Pfade (Feeder-Live-Prüfungen, G-code-
  Treiberelement-Bearbeitung) und nicht umgesetzte Jobprozessor-Einstellungen
  schrittweise anbinden.

**Arbeitspaket 20. Dezember 2026 (Weitere Jobprozessor-Einstellungen, restliche Live-XML-Pfade und CSV-Importer-Portierung, Commit/Push nach Abschluss):**
Java-Dateien entfernt: **4**; verbleibend: **770** (`git ls-files '*.java'`:
703 unter `src/main/java`).
- `src/simulation.rs`, `src/runtime/live_bottom_camera.rs`, `src/runtime/live.rs`,
  `tests/job_processor_settings.rs`: Die gespeicherte Planner-Strategie und
  `optimize-multiple-nozzles` steuern die Reisekosten-Reihenfolge (Minimize und
  StartAsPlanned optimieren, FullyAsPlanned und deaktivierte Optimierung
  behalten die Auftragsreihenfolge). Fixtures ohne `<planner>`-Element und
  tipp-basierte bzw. ungesortete Auftragsreihenfolgen behalten die bisherige
  Reihenfolge, weil der Java-Mehrdüsen-Tipp-Planer nicht portiert ist.
  `max-vision-retries` wiederholt Bottom-Vision-Inferenzversuche bis
  `max(1, max-vision-retries)` und gibt den letzten Fehler zurück.
- `src/model/job_processor.rs`-Einstellungen `max-placement-retries`,
  `feeder-fault-limit`, `feeder-fault-window-size`, `stepping-to-next-motion`
  und `pre-rotate-all-nozzles` werden geladen, an `JobRun` angeboten und
  geprüft, haben aber noch keine Laufzeitwirkung: Rust stoppt bei nicht
  bestätigten Fehlern ohne verzögerte Fehlerwiederholung mit Nebenwirkungen,
  führt einzelne Düsen sequenziell ohne untergeordneten Vorrotationsschritt
  aus und hat keine Pause-/Schrittsteuerung wie das Java-JobPanel.
- `src/model/nozzle.rs`, `src/runtime/actuator.rs`, `src/runtime/auto_feed.rs`,
  `src/runtime/vacuum.rs`, `src/runtime/live_vacuum.rs`, `src/runtime/setup.rs`,
  `src/runtime/live_strip_camera.rs`, `src/runtime/live_tray.rs`,
  `src/runtime/tip_change.rs`, `src/runtime/vacuum.rs`, `src/feeder.rs`,
  `src/controller.rs`, `tests/live_xml_models.rs`: Aktor-, Kopf-, Düsen-,
  Achsen- und Treiberdaten in weiteren Live-Pfaden kommen aus den Modellen;
  `ReferenceNozzle` prüft doppelte `vacuum-actuator-name`- und
  `vacuum-sense-actuator-name`-Kinder. `CameraLight::from_model` ersetzt
  Rohknoten in Setup und Strip-Kamera, die alte `CameraLight::load`-Signatur
  bleibt für den Bottom-Kamera-Pfad erhalten.
- Verbleibende Roh-XML-Pfade: `src/runtime/live_plan.rs` liest Feeder-Elemente
  weiterhin roh (feeder-spezifische Live-Prüfungen haben noch kein gemeinsames
  Modell), `src/controller.rs` liest Treiberelemente für Bearbeitung mit
  Quellpositionen und explizite Achslängen-Syntaxprüfungen, `live_tray.rs`
  liest Tray-Attribute für exakte Quellbereiche und Migrationen, `feeder.rs`
  liest Maschinen-Speed, Slot-/Feeder-Bank-Struktur und Achsen-Soft-Limit-
  Anwesenheit. `NozzleTip` hat noch keine Anwesenheitsflags für Vakuumlevel.
- `src/import.rs`, `src/main.rs`, `tests/import.rs`: DipTrace-CSV und
  Labcenter-Proteus-PKP sind in Rust portiert (Header, Anführungszeichen,
  optionale Stock-Codes, Thou-Einheiten, Seiten- und Rotationsregeln); CLI
  `import` bietet `dip-trace-csv`, `proteus-pkp` und `--stock-codes`.
  `--unmirrored-bottom-x` gilt nur noch für KiCad-Formate.
- Entfernte Java-Klassen (jeweils ohne Java-Test- oder direkte Aufrufreferenz):
  `gui/support/SvgIcon.java` (durch frühere GUI-Löschungen verwaist),
  `gui/importer/AltiumCsvImporter.java` (Altium-CSV in Rust ersetzt),
  `gui/importer/DipTraceImporter.java` und
  `gui/importer/LabcenterProteusImporter.java` (beide in Rust portiert; nur per
  BoardImporter-Paket-Scan geladen). `ReferenceCsvImporter` und
  `EagleBoardImporter` bleiben mangels Rust-Ersatz bestehen.
- Prüfung: `cargo test --locked --all-features`, Clippy mit `-D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden (nach Korrektur
  der Reisekosten-Optimierung, damit `tests/runtime.rs` die bisherige
  Reihenfolge behält). Commit `e77d663` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Feeder-Live-Pfade in `live_plan.rs` auf ein
  gemeinsames Feeder-Modell umstellen, verzögerte Platzierungs-/Feeder-Fehler
  mit Retry- und Fault-Grenzen portieren, offene Importer (`ReferenceCsv`,
  `EagleBoard`) prüfen und weitere vollständig ersetzte Java-Klassen entfernen.

**Arbeitspaket 20. Dezember 2026 (Verzögerte Retries, Feeder-Faults, Stepping/Vorrotation, Feeder-Modell und Eagle-/Reference-CSV-Importer, Commit/Push nach Abschluss):**
Java-Dateien entfernt: **88**; verbleibend: **682** (`git ls-files '*.java'`:
614 unter `src/main/java`, 61 unter `src/test/java`).
- `src/job.rs`, `src/runtime.rs`, `src/runtime/live.rs`,
  `tests/job_processor_retries.rs`: `JobPlan` trägt die Job-weite
  Fehlerbehandlung und Platzierungs-Overrides; `effective_error_handling`
  löst wie Java Platzierung vor Job auf. Bei `Defer` werden Fehler nur für
  feedergebundene Operationen verzögert: eine fehlgeschlagene Aktion bleibt
  mit `deferred-retry-pending` ausstehend, bis `max-placement-retries`
  erreicht ist; `Alert` und abbrechende Fehler bzw. Abbruch stoppen sofort
  ohne Feeder-Fault. Feeder-Faults werden neueste zuerst im Fenster
  `feeder-fault-window-size` gezählt; Erfolge werden vermerkt, und bei
  `feeder-fault-limit` wird der Feeder deaktiviert und weitere Schritte
  werden abgelehnt. Zustände sind über `deferred_retry_pending`,
  `feeder_disabled`, `feeder_faults` und `placement_processing_count`
  abfragbar. Die Live-Ausführung stoppt bei Fehlern weiterhin ohne erneutes
  Abspielen von Controller-Aktionen und meldet den ausstehenden Defer-Zustand
  zur Maschinenabstimmung; die Feeder-Faulthistorie bleibt pro Lauf.
- `src/runtime.rs`, `src/desktop/playback.rs`: `JobRun::pause()` pausiert
  weiterhin sofort (bestehende Desktop-Tests bleiben unverändert). Die neue
  Methode `request_pause()` bildet die Java-JobPanel-Pause nach: mit
  `stepping-to-next-motion=true` laufen nicht bewegende logische Operationen
  (z. B. feste Feeder-Aktionen) noch zu Ende, dann pausiert der Lauf vor der
  nächsten Bewegung; mit `false` pausiert er sofort. Der Pause-Knopf der
  Desktop-Wiedergabe nutzt `request_pause()`.
- `src/feeder.rs`, `src/runtime/live_plan.rs`, `src/runtime/auto_feed.rs`,
  `src/model/nozzle_tip.rs`, `src/runtime/live_vacuum.rs`: Die Validierung
  aktiver Feeder (erlaubte Feed-Optionen, feste Pick-Position mit expliziten
  x/y/z-Achsen, unterstützte Live-Klassen, Vision-Pockets) liegt nun als
  `parse_live_feeder`/`LiveFeeder` im Feeder-Modell; `require_location_axes`
  beseitigt die doppelte Standortprüfung in `auto_feed.rs`. `NozzleTip`
  speichert die Anzahl der Vakuumlevel-Kinder, sodass `live_vacuum.rs` keine
  Tip-XML mehr liest. Die Vorrotation ist angebunden: Speichert die Maschine
  ein `<pnp-job-processor>`-Element mit `pre-rotate-all-nozzles=true`, wird
  bei Pick/Place vor der Horizontalbewegung ein reiner Drehschritt auf
  Safe Z eingefügt, wenn sich die Rotation ändert; mit `false` oder ohne
  gespeichertes Jobprozessor-Element bleiben die bisherigen kombinierten
  Bewegungen erhalten.
- Verbleibende Roh-XML-Pfade in diesen Dateien: `live_plan.rs` liest weiterhin
  Maschinen-, Kopf-, Achsen-, Treiber-, Backlash- und Tip-Strukturen roh;
  die übrigen Pfade in `controller.rs`, `live_tray.rs` und `feeder.rs`
  (Slot-/Bank-Struktur, Maschinen-Speed, Soft-Limit-Anwesenheit) bleiben
  bestehen.
- `src/import.rs`, `src/main.rs`, `tests/import.rs`: `reference-csv` ist in
  Rust portiert (Header-Muster, Komma/Tab/Semikolon, Anführungszeichen,
  UTF-16-BOM, Mil-Umrechnung, optionale Seite/Höhe/Kommentar, Rotation und
  Fiduziale; Höhe wird gelesen, aber nicht ausgegeben, weil die CLI nur
  Board-XML schreibt). `eagle-board` parst Eagle-`.brd`-XML inklusive DTD,
  sortierten Element-Platzierungen, gespiegelter Rotation für unten,
  leerer Package-Teil-IDs und Optionen `--library-prefix`, `--top-only`,
  `--bottom-only`; fehlende Package-Definitionen ergeben wie in Java
  Platzierungen, Pads-/Package-Dateien werden nicht ausgegeben. Die
  Importtests umfassen jetzt 14 Tests, davon 7 neue für Reference CSV und
  Eagle.
- Entfernte Java-Klassen (88 Dateien, keine verbleibenden Java-Referenzen laut
  `git grep`): `gui/importer/CsvImporter.java`,
  `gui/importer/ReferenceCsvImporter.java`,
  `gui/importer/EagleBoardImporter.java`,
  `model/eagle/EagleLoader.java`, `src/test/java/EagleLoaderTest.java` sowie
  alle 83 JAXB-Klassen unter `src/main/java/org/openpnp/model/eagle/xml/`.
  `EagleMountsmdUlpImporter` samt Test, Eagle-Beispieldateien und
  Übersetzungsschlüssel bleiben unverändert.
- Prüfung: Maven 3.9.9 wurde lokal unter
  `C:\Users\Julius\openpnp-rust-check-1214-01\apache-maven-3.9.9`
  installiert; `mvn -o -q -DskipTests test-compile` (Java-Haupt- und
  Testquellen nach den 88 Löschungen) bestand offline. Die Java-Tests wurden
  nicht ausgeführt. `cargo test --locked --all-features`, Clippy mit
  `-D warnings`, `cargo fmt --all --check` und `git diff --check` bestanden
  (nach Korrektur der Pause-Rückmeldung für zwei bestehende Desktop-Tests).
  Commit `a0c4db9` und Push auf `codex/rust-port`.
- Nächster offener Schritt: Roh-XML-Pfade in `controller.rs`, `live_tray.rs`,
  `feeder.rs` und die Maschinenstrukturen in `live_plan.rs` auf die Modelle
  umstellen, Java-Tests mit Maven ausführen, verzögerte Live-Fehler mit
  Maschinenabstimmung absichern und weitere vollständig ersetzte
  Java-Klassen entfernen.

**Arbeitspaket 21. Dezember 2026 (Live-XML-Modelle, verzögerte Live-Fehler mit Maschinenabstimmung und Eagle-mountsmd-ULP-Importer, Commit `4749a4b`):**
Java-Dateien entfernt: **92**; verbleibend: **678** (`git ls-files '*.java'`:
611 unter `src/main/java`, 60 unter `src/test/java`, 6 unter
`src/test/resources`, 1 unter `vision-service/scripts/nozzle`). In diesem
Paket wurden 4 Dateien entfernt.
- `src/model/machine.rs`, `src/model/axis.rs`, `src/controller.rs`,
  `src/runtime/live_tray.rs`, `src/feeder.rs`, `src/runtime/live_plan.rs`:
  `ReferenceMachine` liefert Maschinen-Speed, gespeicherte Achsen und
  Aktuatoren; `LengthSyntax` hält Anwesenheit, Wert und Einheit der
  Achsenlängen fest, sodass Hub- und Soft-Limit-Prüfungen aus dem Achsenmodell
  kommen. Feeder-Slot-Banken und `auto_feeder_feed_options` sind typisiert,
  und `live_plan.rs` liest Maschine, Kopf, Achsen, Treiber, Düsen, Tips und
  Backlash aus `MachineConfiguration`. Roh-XML bleibt in `controller.rs` und
  `live_tray.rs` nur für verlustfreie Quellbereichsbearbeitung und
  Validierung, in `live_plan.rs` nur zum Auffinden der Feeder-Knoten für
  `feeder::parse_live_feeder` sowie in den Feeder-Komponentenparsern.
  Tests in `src/model/machine.rs`, `src/model/axis.rs`, `tests/controller_setup.rs`
  und `tests/live_xml_models.rs` decken Modellwerte und Fehlerfälle ab.
- `src/runtime.rs`, `src/runtime/live.rs`, `tests/job_processor_retries.rs`,
  `tests/live_deferred_retry.rs`: `DeferredRetrySnapshot` beschreibt einen
  ausstehenden Defer-Retry vollständig (Operation, Feeder, Platzierung,
  Zähler, Fault-Fenster und Deaktivierung); `Record::Failed` trägt optionale
  Defer- und Reconciliation-Felder und bleibt mit alten Journals lesbar.
  `require_reconciliation`, `reconciliation_required` und
  `acknowledge_reconciliation` sperren Retry und Neustart, bis die Maschine
  abgeglichen wurde. Fehler bei Tray-, Skip-, Tip- und Journalbestätigung nach
  Controller-Aktionen gelten als abbrechend und lösen keinen Defer-Fault aus.
  Ein Windows-Loopback-Test prüft, dass Live-Fehler keine Controller-Aktionen
  wiederholen, die Reservierung erhalten bleibt, der Journalzustand stimmt und
  eine zuvor bestätigte Platzierung wiederhergestellt werden kann.
- `src/import.rs`, `src/main.rs`, `tests/import.rs`: Der Eagle-`mountsmd.ulp`-
  Importer ist in Rust portiert (`eagle-mountsmd-ulp`), inklusive
  `--bottom-input`, Seitenableitung aus `.mnb` und Java-kompatibler
  Feldaufteilung (Wert wird bei fehlender Package-Spalte zum Footprint und
  verworfen, zusätzliche Wörter werden ignoriert). Die Tests decken die
  Beispieldateien (90/92, 16/15 und 4 Platzierungen), Fehlerzeilen und
  Seitenzuordnung ab; der Importtest umfasst nun 16 Tests.
- Entfernte Java-Klassen (4 Dateien, keine verbleibenden Java-Referenzen laut
  `git grep`): `gui/importer/EagleMountsmdUlpImporter.java`,
  `src/test/java/EagleMountsmdUlpImporterTest.java`,
  `gui/importer/KicadPosImporter.java` und
  `gui/importer/KicadPosImporterDialog.java`. Übersetzungsschlüssel und
  Ressourcen bleiben unverändert.
- Prüfung: `cargo test --locked --all-features` bestand mit 439 Tests in 60
  Zielen (0 Fehler); Clippy mit `--all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die vollständigen
  Java-Tests mit Maven 3.9.9 und JDK 21 bestanden offline (`mvn -o test`:
  Tests run: 291, Failures: 0, Errors: 0, Skipped: 3, BUILD SUCCESS in 7:27
  min). Der MSVC-Linker fehlt weiterhin, daher nur GNU-Build; die
  Desktop-Oberfläche wurde nicht visuell geprüft. Commit `4749a4b` und Push auf
  `codex/rust-port`.
- Nächster offener Schritt: weitere vollständig ersetzte Java-Klassen portieren
  und entfernen; die verbleibende Roh-XML-Nutzung für Quellbereichsbearbeitung,
  Validierung und Feeder-Suche weiter abbauen sowie Live-Fehlerpfade an realer
  Hardware und in der Desktop-Oberfläche prüfen.

**Arbeitspaket 21. Dezember 2026 (Gerber-Lötpasten- und KiCad-Footprint-Import, Tray-Feeder-Modell und Pipeline-Aufräumen, Commit `22f7438`):**
Java-Dateien entfernt: **102**; verbleibend: **668** (`git ls-files '*.java'`:
601 unter `src/main/java`, 60 unter `src/test/java`, 6 unter
`src/test/resources`, 1 unter `vision-service/scripts/nozzle`). In diesem
Paket wurden 10 Dateien entfernt.
- `src/gerber.rs`, `src/model/board.rs`, `src/model/mod.rs`, `src/main.rs`,
  `tests/import.rs`: Der RS-274X-Parser für Lötpasten-Pads ist aus
  `Rs274xParser` portiert (FS/MO/AD, Rechteck-, Kreis-, Obround- und
  Polygon-Aperturen, Zoll und Millimeter, D03-Flashes mit
  `D%02d-%03d`-Namen, Regionen wie in Java ignoriert, Java-Koordinatenrundung
  mit `decimalLength - 1`). `BoardPad`, `BoardPadType` und `BoardPadShape`
  lesen und schreiben `<solder-paste-pads>` mit den Java-Klassennamen
  `Pad$RoundRectangle`, `Pad$Circle` und `Pad$Ellipse`; `Board` lädt diese
  Pads mit. Der CLI-Befehl `import --format gerber-solder-paste` unterstützt
  `--bottom-input`; eine `.GBP`-Eingabe wird automatisch der Unterseite
  zugeordnet. Die beiden neuen Importtests prüfen die CLI mit den
  Demo-Board-Dateien `.GTP` und `.GBP`.
- `src/kicad_mod.rs`, `src/main.rs`, `tests/import.rs`: Der
  `.kicad_mod`-Importer ist aus `KicadModImporter` portiert (nur SMD-Pads auf
  `F.Cu` oder `*.Cu`, Formen `rect`/`circle`/`oval`/`roundrect`, Y-Vorzeichen
  wie in Java gedreht, Rotation und Roundness, unbekannte Formen werden
  übersprungen, fehlerhafte Zahlen ergeben Fehler). Der Befehl
  `import-footprint --format kicad-mod` gibt einen `<footprint>`-XML-Ausschnitt
  für `packages.xml` aus; ein CLI-Test prüft den Ausschnitt.
- `src/feeder.rs`, `src/runtime/live_tray.rs`, `src/vision/pipeline.rs`:
  Standard- und Rotated-Tray-Feeder bilden das Java-Verhalten vollständig ab
  (Feed-Count 0 wählt das erste Fach, Überlauf wird auf die Kapazität
  begrenzt, X-/Y-Hauptachse, Offsets, Rotation und Legacy-Migration). Der
  Live-Pfad erlaubt `SkipNext` und `Disable` auch beim Standard-Tray,
  setzt `SkipNext` nach der Bestätigung auf `Normal` zurück und hält bei
  `Disable` das Fach. Die veralteten Deskriptoren für die programmatischen
  Stufen `SetModel` und `SetResult` wurden entfernt.
- Entfernte Java-Klassen (10 Dateien, keine verbleibenden Java-Referenzen laut
  `git grep`): `gui/importer/KicadModImporter.java`,
  `gui/importer/SolderPasteGerberImporter.java`,
  `gui/importer/SolderPasteGerberImporterDlg.java`,
  `gui/importer/rs274x/Rs274xParser.java`,
  `machine/reference/feeder/ReferenceTrayFeeder.java`,
  `ReferenceRotatedTrayFeeder.java`,
  `wizards/ReferenceTrayFeederConfigurationWizard.java`,
  `ReferenceRotatedTrayFeederConfigurationWizard.java` und
  `vision/pipeline/stages/SetModel.java`, `SetResult.java`. In
  `BoardPlacementsPanel`, `PackageVisionWizard`, `Footprint` und
  `ReferenceMachine` wurden die verbliebenen Aufrufe und Registrierungen
  entfernt; Übersetzungsschlüssel und Ressourcen bleiben unverändert.
- Prüfung: `cargo test --locked --all-features` bestand mit 462 Tests in 60
  Zielen (0 Fehler); Clippy mit `--all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die vollständigen
  Java-Tests mit Maven 3.9.9 und JDK 21 bestanden offline (`mvn -o test`:
  Tests run: 291, Failures: 0, Errors: 0, Skipped: 3, BUILD SUCCESS in 7:26
  min). Der
  MSVC-Linker fehlt weiterhin, daher nur GNU-Build; die Desktop-Oberfläche
  wurde nicht visuell geprüft und reale Hardware nicht getestet. Commit
  `22f7438` und Push auf `codex/rust-port`.
- Nächster offener Schritt: weitere vollständig ersetzte Java-Klassen portieren
  und entfernen; die verbleibende Roh-XML-Nutzung für Quellbereichsbearbeitung,
  Validierung und Feeder-Suche weiter abbauen sowie Live-Fehlerpfade an realer
  Hardware und in der Desktop-Oberfläche prüfen.

**Arbeitspaket 21. Dezember 2026 (RapidFeeder, Pipeline-Parität und Live-String-Ansteuerung, Commit `941db92`):**
Java-Dateien entfernt: **18**; verbleibend: **650** (`git ls-files '*.java'`:
583 unter `src/main/java`, 60 unter `src/test/java`, 6 unter
`src/test/resources`, 1 unter `vision-service/scripts/nozzle`). Seit dem
Ausgangsstand wurden 145 Java-Dateien entfernt.
- `src/feeder.rs`, `src/routes.rs`, `src/gcode.rs`, `src/runtime/actuator.rs`,
  `src/runtime/auto_feed.rs`, `src/desktop/playback.rs`, `tests/rapid_feeder.rs`:
  RapidFeeder ist als Modell und Vorschau portiert (Standort, Scanbereich,
  Scan-Schritt, Adresse, Pitch mit Java-Standardwerten und `null`-Adresse).
  Der `RAPIDFEEDER`-Aktor wird zuerst am Head und danach an der Maschine
  gesucht. Seine String-Ansteuerung bildet `"<address> <pitch>"` sowie
  `ACTUATE_STRING_COMMAND` mit `Id`, `Name`, `Index` und `StringValue` ab;
  fehlende oder falsch typisierte Aktoren und ungültige Vorlagen werden mit
  Java-kompatiblen Fehlern abgelehnt. Die sieben neuen Tests decken Parsing,
  Simulation, Vorschau, Head-/Maschinen-Aktor und Fehlerfälle ab.
- Live-String-Pfad: `LiveAction::ActuateString` in `src/runtime/live_plan.rs`
  ersetzt die bisherige numerische Platzhalteraktion. `src/controller.rs`
  führt `execute_string`, `validate_live_string` und
  `live_string_output_channel` ein; `src/runtime/live.rs` prüft String-Ausgaben
  vor der Ausführung und erkennt Adresskonflikte mit Boolean- und
  Numerik-Ausgängen. String-Ansteuerungen müssen einzeilige, druckbare M-Codes
  sein; bekannte Ausgangs-M-Codes werden mit begrenzten Argumenten geprüft,
  Bewegungs-, Homing-, Programmsteuerungs-, Abfrage-, Konfigurations-,
  Warte- und Reset-M-Codes werden abgelehnt. Der Windows-Loopback-Test in
  `tests/live_job.rs` führt `M603 A1 8` aus und prüft die Ablehnung unsicherer
  Vorlagen vor dem Senden.
- Pipeline: `src/vision/pipeline.rs` und `src/vision/pipeline_exec.rs` wurden
  für die 16 vollständig portierten Stufen fertiggestellt (u. a. unbegrenzte
  ungerade Kernel-/Blockgrößen, Java-Ganzzahlkürzung und Schwellenverhalten,
  Zeichenstärke). `tests/pipeline_stages.rs`, `tests/pipeline_execution.rs`
  und `tests/pipeline_detectors.rs` decken die portierten Deskriptoren und
  Paritätsfälle ab; `src/desktop/shell.rs` prüft den Status `Threshold` als
  portiert.
- Entfernte Java-Klassen (18 Dateien, keine verbleibenden Java-Referenzen laut
  `git grep`): `machine/rapidplacer/RapidFeeder.java`,
  `RapidFeederConfigurationWizard.java`, `machine/reference/feeder/ReferenceSlotAutoFeeder.java`,
  `SchultzFeeder.java`, `SlotSchultzFeeder.java`,
  `wizards/ReferenceSlotAutoFeederConfigurationWizard.java`,
  `SchultzFeederConfigurationWizard.java`,
  `SlotSchultzFeederConfigurationWizard.java` sowie
  `vision/pipeline/stages/DetectEdgesLaplacian.java`,
  `DetectEdgesRobertsCross.java`, `DetectLinesHough.java`,
  `DrawImageCenter.java`, `HistogramEqualize.java`, `MaskPolygon.java`,
  `MaskRectangle.java`, `Rotate.java`, `SetColor.java` und
  `ThresholdAdaptive.java`. In `ReferenceMachine`, `CvPipelineEditor`,
  `HistogramEqualizeAdaptive`, `CalibrationSolutions` und `BasicJobTest` wurden
  die verbliebenen Aufrufe bereinigt. Die sechs Pipeline-Klassen
  `BlurMedian`, `DetectCirclesHough`, `DrawCircles`, `DrawContours`,
  `Normalize` und `Threshold` sowie `ReferenceAutoFeeder` und
  `ReferenceTubeFeeder` mit ihren Wizards bleiben vorerst im Java-Baum, weil
  Standard-Pipelines und Java-Testkonfigurationen diese Klassennamen laden;
  ihre Rust-Deskriptoren gelten weiterhin als portiert.
- Prüfung: `cargo test --locked --all-features` bestand mit 477 Tests in 61
  Zielen (0 Fehler); Clippy mit `--all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die vollständigen
  Java-Tests mit Maven 3.9.9 und JDK 21 bestanden offline (`mvn -o test`:
  Tests run: 291, Failures: 0, Errors: 0, Skipped: 3, BUILD SUCCESS in 7:32
  min). Der MSVC-Linker fehlt weiterhin, daher nur GNU-Build; die
  Desktop-Oberfläche wurde nicht visuell geprüft und reale Hardware nicht
  getestet. Commit `941db92` und Push auf `codex/rust-port`.
- Nächster offener Schritt: die verbleibenden teilweise oder nicht portierten
  Pipeline-Stufen (`ConvertColor`, `BlurGaussian`, `MaskCircle`, `MaskHsv`,
  `FindContours`, `FilterContours` und weitere), deren Java-Ressourcen sowie
  die übrigen ersetzten Feeder- und Maschinenklassen portieren und entfernen;
  die zurückgehaltenen Java-Klassen erst beim endgültigen Entfernen der
  Java-Start- und Standard-Pipeline-Nutzung löschen. Die Live-String-Ausgabe
  an realer Hardware und in der Desktop-Oberfläche prüfen.

**Arbeitspaket 21. Dezember 2026 (Pipeline-Stufen fertiggestellt und sechs Java-Stufen entfernt, Commit `9aef43c0`):**
Java-Dateien entfernt: **6**; verbleibend: **644** (`git ls-files '*.java'`:
577 unter `src/main/java`, 60 unter `src/test/java`, 6 unter
`src/test/resources`, 1 unter `vision-service/scripts/nozzle`). Seit dem
Ausgangsstand wurden 151 Java-Dateien entfernt.
- `src/vision/pipeline_exec.rs`, `src/vision/pipeline.rs`, `tests/pipeline_*.rs`:
  ConvertColor unterstützt alle 12 Java-Farbraumcodes (BGR/RGB/Grau sowie
  HSV/HLS halb und voll); MaskHsv bildet Histogramm-Autoanpassung,
  Soft-Edge/Soft-Factor, Binärmaske und die Legacy-Invert-Migration ab;
  FindContours führt FloodFill und die Tc89-Näherungen deterministisch aus;
  FilterContours nutzt die Java-Grenzwerte. BlurGaussian und MaskCircle wurden
  gegen Java geprüft. Die Deskriptoren dieser sechs Stufen gelten jetzt als
  portiert.
- Neue reine Rust-Ausführer und Ergebnismodelle (`DetectedRotatedRect`, Points,
  RotatedRects/RotatedRect, Arbeitsmodell): ImageWrite, MinEnclosingCircle,
  MinAreaRectContours, ConvertModelToPoints, DilateModel, SelectSingleRect,
  SizeCheck, OrientRotatedRects und DrawRotatedRects.
  `tests/pipeline_model_stages.rs` und die erweiterten Pipeline-Tests decken
  Schreiben, minimale Hüllkreise, RotatedRect-Berechnung,
  Auswahl/Dilatierung/Punkte, Größenprüfung, Orientierung und Zeichnen ab.
- Entfernte Java-Klassen (6 Dateien, keine verbleibenden Java-/XML-Referenzen
  laut `git grep`): `vision/pipeline/stages/ImageWrite.java`,
  `MinEnclosingCircle.java`, `ConvertModelToPoints.java`, `DilateModel.java`,
  `SelectSingleRect.java`, `SizeCheck.java`. Im `CvPipelineEditor` wurden die
  zugehörigen Importe und Registrierungen entfernt.
- Prüfung: `cargo test --locked --all-features` bestand mit 485 Tests
  (0 Fehler); Clippy mit `--all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die vollständigen
  Java-Tests mit Maven 3.9.9 und JDK 21 bestanden offline (`mvn -o test`:
  Tests run: 291, Failures: 0, Errors: 0, Skipped: 3, BUILD SUCCESS). Der
  MSVC-Linker fehlt weiterhin, daher nur GNU-Build; die Desktop-Oberfläche
  wurde nicht visuell geprüft und reale Hardware nicht getestet. Commit
  `9aef43c0` und Push auf `codex/rust-port`.
- Bekannte Grenzen: `ImageRead`, `MinAreaRect`, `DrawEllipses`,
  `MatchTemplate`, `CreateModelTemplateImage`, `DetectCircularSymmetry`,
  `SimpleOcr`, `HistogramEqualizeAdaptive` und weitere Stock-Pipeline-Stufen
  bleiben nicht portiert oder nur als Deskriptor erfasst; `ActuatorWrite`,
  `CreateShapeTemplateImage`, `DetectRectangleHough`, `GrabCut`,
  `ReadModelProperty`, `ScriptRun` und die Pipeline-UI bleiben in Java, weil
  Kamera-/Maschinenkontext, AWT, OpenCV-Algorithmen oder Skripting fehlen.
  Stock-Pipeline-Klassen wie `ConvertColor`, `BlurGaussian`, `MaskCircle`,
  `MaskHsv`, `FindContours` und `FilterContours` bleiben im Java-Baum, weil
  Java-Standardpipelines und Testkonfigurationen sie laden.
- Nächster offener Schritt: weitere Stock-Pipeline-Stufen (`MinAreaRect`,
  `DrawEllipses`, `FitEllipseContours`, `MatchTemplate`,
  `CreateModelTemplateImage`, `DetectCircularSymmetry`, `ImageRead` mit
  Kameraemulation, `SimpleOcr`) in Rust ausführen und danach die
  Java-Standardpipeline-Nutzung samt zurückgehaltener Stufenklassen ersetzen;
  anschließend die übrigen Feeder-, Maschinen-, GUI-, Test- und
  Skript-Java-Klassen abbauen.

**Arbeitspaket 21. Dezember 2026 (Photon-Feeder-Subsystem portiert und 53 Java-Dateien entfernt, Commit `b537b0ee`):**
Java-Dateien entfernt: **53**; verbleibend: **591** (`git ls-files '*.java'`:
544 unter `src/main/java`, 40 unter `src/test/java`, 6 unter
`src/test/resources`, 1 unter `vision-service/scripts/nozzle`). Seit dem
Ausgangsstand wurden 204 Java-Dateien entfernt.
- `src/photon/protocol.rs`, `tests/photon_protocol.rs`, `tests/support/photon.rs`:
  das vollständige Photon-Protokoll ist portiert (Paketbildung und CRC8-Prüfung,
  Fehlercodes, Bus mit Sende-/Empfangsverwaltung, Aktuator-Schnittstelle sowie
  die zehn Kommando-/Antwortpaare GetFeederAddress, GetFeederId, GetVersion,
  IdentifyFeeder, InitializeFeeder, MoveFeedBackward, MoveFeedForward,
  MoveFeedStatus, ProgramFeederFloorAddress und UninitializedFeedersRespond).
  107 Protokolltests bestehen.
- `src/photon/feeder.rs`, `src/photon/slots.rs`, `tests/photon_feeder.rs`:
  `PhotonProperties` (FeederCommunicationMaxRetry, MaxFeederAddress und
  FeederSlots-Eigenschaft), Slot-Tabelle mit XML-Laden, Anzeigename/Name,
  Enabled-Prüfung, Standort- und Offset-Prüfung, Pick-Pose aus Slot-Standort
  und gedrehtem Offset, Issues, Take-Back, Feed-Optionen, Hardware-ID- und
  Slot-Adress-Suche, Adresserkennung, Initialisierung, Job-Vorbereitung,
  Feed-/Ein-Millimeter-Ablauf und Feeder-Suche sind portiert. 41 Feedertests
  bestehen.
- Live-Anbindung: `src/runtime/photon.rs`, `ActuatorValueQuery` in
  `src/controller.rs` (Standardbefehl `M485 {Value}` und Regex
  `rs485-reply: (?<Value>.*)`, PhotonFeederData-Aktuator), `PhotonActuation` in
  `src/routes.rs`, `LiveAction::PhotonFeed`, `auto_feed::Action::Photon`,
  Weitergabe der Photon-Pick-Posen durch `JobRun`/`LivePlan` sowie Neuplanung
  nach Slot-Erkennung und Registrierung. `LivePhoton` lädt die aktiven
  Photon-Feeder, ermittelt vor jeder Bewegung Slot-Adresse und Initialisierung
  und führt den Feed über den Daten-Aktuator aus; bei `moveWhileFeeding` fährt
  die Düse zuvor auf Safe Z an die Pick-Position. `tests/live_photon.rs` prüft
  mit Loopback-Firmware Erkennung, Feed-Payload, Annäherung vor dem Feed,
  Kontakt Z-3, Vakuumreihenfolge, Platzierung und die Vorabprüfung ungültiger
  Konfigurationen (3 Tests).
- Entfernte Java-Klassen (33 unter `src/main/java`, 20 unter
  `src/test/java`): `PhotonFeeder`, `PhotonFeederSlots`, `PhotonProperties`,
  vier Exception-Klassen, sieben Protokollkernklassen, zehn Kommandos, zwei
  Sheets, sieben GUI-/Wizard-Klassen sowie alle 20 Photon-Test- und
  Hilfsklassen. In `ReferenceMachine.java` wurden Import und Registrierung von
  `PhotonFeeder.class` entfernt; `git grep` findet keine verbleibenden
  Java-Referenzen auf das Paket.
- Prüfung: `cargo test --locked --all-features` bestand mit 636 Tests
  (0 Fehler); Clippy mit `--all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die Java-Tests
  mit Maven 3.9.9 und JDK 21 bestanden offline (`mvn -o test`: Tests run: 125,
  Failures: 0, Errors: 0, Skipped: 3, BUILD SUCCESS). Der MSVC-Linker fehlt
  weiterhin, daher nur GNU-Build; die Desktop-Oberfläche wurde nicht visuell
  geprüft und reale Photon-Hardware nicht getestet. Commit `b537b0ee` und Push
  auf `codex/rust-port`.
- Bekannte Grenzen: Die Photon-Konfigurationswizards, Sheets und die
  Feeder-Suchoberfläche wurden nicht in die Rust-Desktop-Oberfläche portiert;
  `findAllFeeders` ist nur als Rust-API vorhanden, und ein Take-Back-Pfad für
  Photon-Feeder ist im Live-Lauf nicht angebunden. Die Pick-Pose wird vor dem
  Job aus der Slot-Tabelle aufgelöst.
- Nächster offener Schritt: die übrigen Referenz-Feeder (`ReferenceAutoFeeder`,
  `ReferenceTubeFeeder`, `ReferenceStripFeeder`, `ReferenceDragFeeder`,
  `ReferenceLeverFeeder`, `ReferencePushPullFeeder`,
  `ReferenceLoosePartFeeder`, `AdvancedLoosePartFeeder`, `ReferenceHeapFeeder`,
  `BlindsFeeder`, `Neoden4Feeder`, `BambooFeederAutoVision`) samt zugehörigen
  Wizards sowie die restlichen Maschinen-, GUI-, Test- und
  Skript-Java-Klassen portieren und entfernen; die Live-String- und
  Photon-Ausgabe an realer Hardware und in der Desktop-Oberfläche prüfen.

**Arbeitspaket 21. Dezember 2026 (Drag- und Lever-Feeder live portiert und vier Java-Dateien entfernt, Commit `1d8d369f`):**
Java-Dateien entfernt: **4**; verbleibend: **587** (`git ls-files '*.java'`:
540 unter `src/main/java`, 40 unter `src/test/java`, 6 unter
`src/test/resources`, 1 unter `vision-service/scripts/nozzle`). Seit dem
Ausgangsstand wurden 208 Java-Dateien entfernt.
- `src/feeder.rs`: Die Live-Vorabprüfung akzeptiert `ReferenceDragFeeder` und
  `ReferenceLeverFeeder` mit festem Standort (x/y/z), normalen Feed-Optionen und
  deaktivierter Vision; Vision-fähige Feeder und veränderliche Feed-Optionen
  werden vor dem Verbindungsaufbau abgelehnt. Ein nicht auflösbarer
  Peel-off-Aktuator wird beim Lever-Feeder wie in Java ignoriert. Die
  Vision-Fehlermeldung der Vorschau ist für Offline- und Live-Pfad vereinheitlicht.
- Live-Ausführung: `auto_feed::Action::FeedSteps` und
  `StepPreview::feed_steps` reichen die vorgeprüften Drag-/Lever-Schritte an den
  Live-Planer weiter, ohne die Offline-Vorschau zu verändern.
  `LivePlan::compile_feeder_steps` wandelt die Schritte in geprüfte
  `LiveAction::Move`-, `Actuate`- und `ActuateNumeric`-Aktionen um, prüft
  Treiber, Achsen, Soft-Grenzen, Einheiten und gerenderte Befehle und hebt die
  Düse vor und nach dem Feed auf Safe Z. Die verfolgte Rohachs-Position wird
  nach Aktuatorbewegungen aktualisiert; Richtungs-Backlash auf bewegten Achsen
  wird vor der Bewegung abgelehnt. Der 2-mm-Teileabstand überspringt wie in der
  Vorschau jeden zweiten physischen Feed.
- Entfernte Java-Klassen (4 Dateien): `ReferenceDragFeeder.java`,
  `ReferenceLeverFeeder.java`, `ReferenceDragFeederConfigurationWizard.java` und
  `ReferenceLeverFeederConfigurationWizard.java`. In `ReferenceMachine.java`
  wurden die beiden Importe und Klassenregistrierungen entfernt; `git grep`
  findet keine verbleibenden Java-/XML-Referenzen, nur historische Kommentare
  in Pandaplacer-, PushPull- und FeederVisionHelper-Dateien.
- Prüfung: `tests/live_feeders.rs` prüft mit Loopback-Firmware Drag-Feed mit
  Peel-off, Backoff und Feed-Geschwindigkeit, Lever-Push/Rücklauf, den
  2-mm-Skiptakt sowie die Vorabprüfung vision-fähiger Feeder (4 Tests);
  `tests/feeder_java_removal.rs` lädt und simuliert die alten XML-Klassennamen
  (2 Tests). `tests/drag_feeder.rs` besteht mit 10, `tests/lever_feeder.rs` mit
  12 Tests. `cargo test --locked --all-features` bestand mit 648 Tests
  (0 Fehler); Clippy mit `--all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die Java-Tests
  mit Maven 3.9.9 und JDK 21 bestanden offline (`mvn -o test`: Tests run: 125,
  Failures: 0, Errors: 0, Skipped: 3, BUILD SUCCESS in 6:43 min). Der
  MSVC-Linker fehlt weiterhin, daher nur GNU-Build; die Desktop-Oberfläche wurde
  nicht visuell geprüft und reale Hardware nicht getestet. Commit `1d8d369f`
  und Push auf `codex/rust-port`.
- Bekannte Grenzen: Vision-fähige Drag-/Lever-Feeder (Template-Matching)
  bleiben im Live-Lauf nicht unterstützt und werden vor der Verbindung
  abgelehnt; der Java-2-mm-Fallback `isPart0402()` über die Package-ID
  (`C0402`/`R0402`) ist in Rust nicht abgebildet, es gilt der konfigurierte
  `part-pitch`. Die Wizards wurden nicht in die Desktop-Oberfläche portiert.
- Nächster offener Schritt: die übrigen Referenz-Feeder (`ReferenceAutoFeeder`,
  `ReferenceTubeFeeder`, `ReferenceStripFeeder`, `ReferencePushPullFeeder`,
  `ReferenceLoosePartFeeder`, `AdvancedLoosePartFeeder`, `ReferenceHeapFeeder`,
  `BlindsFeeder`, `Neoden4Feeder`, `BambooFeederAutoVision`) samt zugehörigen
  Wizards sowie die restlichen Maschinen-, GUI-, Test- und
  Skript-Java-Klassen portieren und entfernen; für die Vision-Feeder zuerst
  die fehlenden Pipeline-Stufen (Kamera-Lesen, Template-Matching, Modell-Stufen)
  und die Live-Vorabprüfung anbinden; die Live-Ausgabe an realer Hardware und
  in der Desktop-Oberfläche prüfen.

**Arbeitspaket 21. Dezember 2026 (Vision-Pipeline-Stufen für Vision-Feeder portiert und zwei Java-Klassen entfernt, Commit `96920fdb`):**
Java-Dateien entfernt: **2**; verbleibend: **585** (`git ls-files '*.java'`:
538 unter `src/main/java`, 40 unter `src/test/java`, 6 unter
`src/test/resources`, 1 unter `vision-service/scripts/nozzle`). Seit dem
Ausgangsstand wurden 210 Java-Dateien entfernt.
- `src/vision/pipeline.rs`, `src/vision/pipeline_exec.rs` und das neue
  `src/vision/template_stages.rs`: Die fehlenden reinen Rust-Stufen der
  Loose-Part-/Heap-Feeder-Pipelines sind ausführbar: `ImageCapture`,
  `ImageRecall`, `Add`, `ImageRead`, `ImageWriteDebug`,
  `ReadPartTemplateImage`, `ComposeResult`, `MaskModel`, `ClosestModel`,
  `CreateModelTemplateImage`, `WritePartTemplateImage`, `MatchTemplate`,
  `MatchPartTemplate`, `MatchPartsTemplate`, `FilterRects`, `AffineWarp`,
  `AffineUnwarp` und `ReadModelProperty` (18 Stufen, davon `ImageRead` und
  `ImageWriteDebug` von `RequiresOpenCv` auf `Ported` umgestellt).
  `PipelineContext` und `execute_pipeline_with_context` liefern
  Konfigurationsordner, Part-/Package-ID, Debug-Ordner und Pixelmaßstab für
  Datei- und Template-Stufen; die Pipeline führt Bilder früherer Stufen mit
  und liefert neue Ergebnisvarianten für Zahlen, Punkte, Template-Treffer und
  Affin-Transformationen. Legacy-XML mit Bindestrich-Eigenschaftsnamen und
  numerisch gespeicherten Stufennamen-Referenzen bleibt lesbar und ausführbar;
  normale String-Eigenschaften bleiben strikt typgeprüft. Alle 12 gespeicherten
  Loose-Part-, AdvancedLoosePart- und Heap-Default-, Trainings- und
  DropBox-Pipelines validieren als vollständig ausführbar.
- Entfernte Java-Klassen (2 Dateien): `AffineUnwarp.java` und
  `ReadModelProperty.java`. In `CvPipelineEditor.java` wurden die beiden
  Importe und Klassenregistrierungen entfernt; `git grep` findet keine
  verbleibenden Java-, XML- oder Properties-Referenzen mehr.
- Prüfung: neue Tests `tests/pipeline_feeder_stages.rs` (6 Tests),
  `tests/template_stages.rs` (7 Tests) und `tests/vision_feeder_pipelines.rs`
  (4 Tests, u. a. synthetischer Loose-Part-Lauf, Template-Datei-E/A und
  Part-Template-Matching); `tests/pipeline_stages.rs` wartet `ImageRead` als
  portiert. `cargo test --locked --all-features` bestand mit 665 Tests
  (0 Fehler, zuvor 648); Clippy mit `--all-features --all-targets -- -D warnings`,
  `cargo fmt --all --check` und `git diff --check` bestanden. Die Java-Tests
  mit Maven 3.9.9 und JDK 21 bestanden offline (`mvn -o test`: Tests run: 125,
  Failures: 0, Errors: 0, Skipped: 3, BUILD SUCCESS). Der MSVC-Linker fehlt
  weiterhin, daher nur GNU-Build; die Desktop-Oberfläche wurde nicht visuell
  geprüft und reale Hardware nicht getestet. Commit `96920fdb` und Push auf
  `codex/rust-port`.
- Bekannte Grenzen: `SimpleOcr` und `DetectCircularSymmetry` bleiben für die
  übrigen Blinds-, Strip- und FeederVisionHelper-Pipelines unportiert. Das
  reine Rust-Template-Matching ist eine naive Schleife und bei großen Vorlagen
  langsamer als OpenCV. Die Live-Klassen der Vision-Feeder (LoosePart,
  AdvancedLoosePart, Heap, PushPull, Blinds und weitere) sind noch nicht
  entfernt; `ImageCapture` nutzt im Rust-Executor das gelieferte Bild statt
  einer Live-Kamera, und Live-Kamera-/Pick-Planung für diese Feeder fehlt.
- Nächster offener Schritt: `SimpleOcr` und `DetectCircularSymmetry` sowie die
  restlichen Stufen der Strip-, Blinds- und FeederVisionHelper-Pipelines
  portieren, danach die Live-Vision-Feeder samt Kamera- und Pick-Planung
  anbinden und die ersetzten Java-Klassen entfernen; anschließend die übrigen
  Referenz-Feeder, Maschinen-, GUI-, Test- und Skript-Java-Klassen weiter
  abbauen.

### Bisheriger Funktionsstand

| Bereich | Gewicht | Ausgangsstand | Aktuell | Geprüfter Stand und nächste Abnahme |
| --- | ---: | ---: | ---: | --- |
| Desktop | 15 | 4 | 7 | Offline-Planung und Kamera waren vorhanden. Live-Job und Safe-Z-Einrichtung sind angebunden. Ein vollständiger Bedienablauf mit Einrichtung, Kalibrierung und maschineller Fehlerbehebung fehlt noch. |
| CLI und Dateikompatibilität | 10 | 5 | 8 | Lesen, Import und Simulation waren vorhanden. Rust nutzt bestehende Konfigurationsordner, bearbeitet Jobs und führt sie aus. Weitere reale Maschinenkonfigurationen und gespeicherte Jobvarianten prüfen. |
| Maschinensteuerung | 15 | 3 | 8 | Aus einer Positionsabfrage wurde eine persistente Steuerung mit Bewegungsbestätigung, Sensoren und Safe-Z-XY-Jog. Früherer Controller-Test bestätigte Homing und XY. Erweiterte Fehlerfälle, Rückmeldungen und weitere Treiberkonfigurationen prüfen. |
| Jobausführung | 20 | 3 | 10 | Aus Vorschau und Simulation wurde ein Live-Pick-and-Place-Ablauf mit Vakuumprüfungen, Feedern, Rotationsmodi und Wiederherstellung bestätigter Platzierungen. Photon-Feeder sind mit Slot-Erkennung und Bus-Feed im Loopback-Test angebunden, Drag- und Lever-Feeder mit Aktuatorbewegungen, Peel-off und 2-mm-Takt; passive Düsenwechsel sind im Live-Lauf mit Windows-Loopback-Tests geprüft. Hardwareabnahme, weitere Feeder und ein produktiver Maschinenlauf fehlen. |
| Kamera und Vision | 15 | 4 | 7 | Auf die Einzelbildaufnahme, Kalibrierungsdaten und Inferenz folgten Live-Korrekturen für Sprossenlöcher und Bottom-Vision, erweiterte Kamerakalibrierung im Live-Pfad und die ausführbaren Pipeline-Stufen für Loose-Part- und Heap-Feeder (Template-Matching, Affine-Stufen, Modell-Stufen). Reale Abnahme, Beleuchtungssteuerung, Kalibrierabläufe, `SimpleOcr`/`DetectCircularSymmetry` und Live-Vision-Feeder bleiben offen. |
| Maschineneinrichtung | 10 | 1 | 5 | Rust kann roh homen, die Referenzmarke auf Safe Z anfahren, optisch messen und das XY-System korrigieren. Die kombinierte Sequenz ist mit Testdoppeln geprüft. Abnahme an der Maschine und die vollständige Einrichtung fehlen. |
| Installer, CI und Release | 15 | 0 | 9 | Windows x64 GNU wurde installiert, gestartet, aktualisiert und deinstalliert. Die reguläre MSVC-Auslieferung und ein signierter Release stehen aus. |
| **Gesamt** | **100** | **20** | **54** | **+34 Prozentpunkte seit dem Ausgangsstand** |

### Vorhandene Rust-Basis

- `src/lib.rs`, `src/main.rs`: Bibliothek und CLI.
- `src/configuration.rs`, `src/machine.rs`, `src/model/`, `src/spi/`,
  `src/job.rs`, `src/feeder.rs`, `src/import.rs`, `src/geometry.rs`,
  `src/xml.rs`: Konfiguration, Modelle, SPI-Verträge, Job- und Maschinendaten.
- `src/controller.rs`, `src/gcode.rs`, `src/motion.rs`, `src/routes.rs`:
  Steuerung und Bewegung.
- `src/camera.rs`, `src/camera_image.rs`, `src/camera/`, `src/capture.rs`,
  `src/capture/`, `src/vision.rs`, `src/nozzle.rs`, `src/tape_vision.rs`:
  Kamera und Vision.
- `src/runtime/`, `src/simulation.rs`, `src/alignment.rs`: Jobausführung und
  Einrichtung.
- `src/desktop/`: Desktop-Anwendung mit MainFrame-Shell (`shell.rs`),
  Jobansicht (`job.rs`), Kamera-, Einrichtungs- und Live-Job-Ansichten.
- `vision-service/`: Python-Vision-Dienst mit synthetischen Testmodellen unter
  `vision-service/models/synthetic`.

### Historischer Hinweis

Die früheren Arbeitspakete konzentrierten sich stark auf die Abnahme eines
einzelnen Blade10-Jobs. Diese Prüfungen bleiben als Kompatibilitätsnachweise
in den Commits und Tests erhalten, sind aber nicht mehr die Arbeitspriorität.
Der Port wird jetzt allgemein und strukturorientiert fortgeführt.
