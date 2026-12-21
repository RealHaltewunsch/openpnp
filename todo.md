# OpenPnP – Arbeitsplan

## Rust-Port

Ziel ist ein vollständiger Windows-x64-Port von OpenPnP in Rust mit
MSI-Auslieferung und **0 Java-Dateien im Branch**. Bestehende
Maschinenkonfigurationen, Jobs, Bauteil- und Paketdaten müssen weiter
funktionieren. Der Ausgangscommit hatte 795 Java-Dateien. Der aktuelle Stand
hat 585 nach 210 Löschungen ungenutzter oder ersetzter Klassen.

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
- **Nächster Schritt:** Verlustfreie Konfigurationsbearbeitung fortsetzen:
  Schreib-Backend und Dialoge für Vision-Settings sowie Feeder- und
  Maschinenkonfiguration ergänzen (gleiche Validierungs-/No-op-Regeln,
  temporäre Kopiertests); danach Phase 5 mit Kamera-/Vision-Zoom/Pan,
  Pipeline-Vorschau, Live-Bildanzeige und Hintergrund-Threads mit Fortschritt
  und Abbruch. Offen bleiben außerdem Pad-Bearbeitung, ID-Umbenennungen mit
  Referenzprüfung sowie das Hinzufügen/Entfernen von Platzierungen.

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

### Java-Abbau nach Funktionsbereichen (Stand 21. Dezember 2026)

`git ls-files '*.java' | wc -l` ergibt **585** Java-Dateien (538 unter
`src/main/java`, 40 unter `src/test/java`, 6 Skript-Beispiele unter
`src/test/resources/config/ScriptingTest`, 1
`vision-service/scripts/nozzle/NozzleReplay.java`). Insgesamt wurden
210 Java-Dateien entfernt; zuletzt 2 ersetzte Pipeline-Stufen-Klassen (siehe
Arbeitspakete unten). Die übrigen Klassen ohne direkte
Erwähnung sind überwiegend JUnit-Testklassen sowie Pipeline- oder
JAXB-Klassen, die per Reflection, Paket-Scan, JAXB oder XML-Klassenname geladen
werden.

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
- **Verbleibende Java-Aufrufer:** `ReferenceMachine.java:444,450`
  (Klassenregistrierung), `feeder/wizards/ReferenceSlotAutoFeederConfigurationWizard.java`,
  `feeder/wizards/SlotSchultzFeederConfigurationWizard.java`; für die
  Elternklassen zusätzlich `FeedersPanel.java` und die weiteren Feeder-Wizards.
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
- **Blocker:** Registrierung und Wizards in Java vorhanden; die übrigen
  Java-Feeder (Drag, Lever, PushPull, Heap, Blinds, LoosePart, Photon) sind
  nicht portiert. Die Slot-Pfade sind nur mit Loopback und auf Windows ohne
  reale Maschine geprüft; die Windows-Hardwareprüfung für
  `ReferenceSlotAutoFeeder` und `SlotSchultzFeeder` mit Bankzuweisungen,
  `Disable`/`SkipNext` steht offen.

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
