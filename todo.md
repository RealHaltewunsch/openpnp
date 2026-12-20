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
2. **Produktiven Blade10-Bestückungsablauf in Rust abnehmen.** Der Vorabcheck
   für U1 mit unveränderter Maschinenkonfiguration besteht für `9c7bd63f`
   mit synthetischen Modellen. DirectShow mit den gespeicherten Kamera-IDs und
   den Vision-Dienst mit produktiven Modellen prüfen. Die Compact-Abfragen `M3427 T1` und `M3427 T2` am
   Controller bestätigen. Danach bei freigegebenem Testaufbau den Ablauf
   vom Homing bis zur bestätigten Ablage samt Fehlerabbruch prüfen.
   `ReferencePnpJobProcessor.java` und die verwendeten Java-Feeder dürfen
   erst entfallen, wenn auch ihre übrigen unterstützten Abläufe ersetzt
   und ihre Aufrufer umgestellt sind. Die Abnahme eines Jobs allein reicht
   dafür nicht.
3. **Java nach Funktionsbereichen abbauen.** Für Controller, Feeder,
   Kamera/Vision, Maschineneinrichtung und Desktop jeweils die konkreten
   Java-Dateien mit Rust-Ersatz, verbleibenden Aufrufern und Prüfnachweis
   hier festhalten (**Inventar vom 20. Dezember 2026 unten erstellt**; noch
   keine Java-Datei entfernt). Erste Kandidaten sind `GcodeDriver.java`,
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

### Java-Abbau nach Funktionsbereichen (Stand 20. Dezember 2026)

`git ls-files '*.java' | wc -l` ergibt **791** Java-Dateien (722 unter
`src/main/java`, 62 unter `src/test/java`, 6 Skript-Beispiele unter
`src/test/resources/config/ScriptingTest`, 1
`vision-service/scripts/nozzle/NozzleReplay.java`). In diesem Paket wurde
keine Java-Datei entfernt. Eine statische Namenssuche fand 76 Klassen ohne
direkte Erwähnung außerhalb der eigenen Datei; das sind überwiegend
JUnit-Testklassen und GUI-, Util- oder Pipeline-Klassen, die auch per
Reflection, Bean-Konvention oder XML geladen werden können. Keine davon ist
heute nachweislich sicher entfernbar. Alle sieben Erstkandidaten haben aktive
Java-Aufrufer.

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
  `ReferenceTrayFeeder.java`, `ReferenceRotatedTrayFeeder.java`,
  `ReferenceStripFeeder.java`, `ReferenceDragFeeder.java`,
  `ReferenceLeverFeeder.java`, `ReferencePushPullFeeder.java`,
  `ReferenceHeapFeeder.java`, `BlindsFeeder.java`,
  `ReferenceLoosePartFeeder.java`, `AdvancedLoosePartFeeder.java`,
  `StripTapeHoleDetector.java` und die zugehörigen Wizards; Tests
  `BlindsFeederTest.java`, `StripTapeAutoSetupTest.java`,
  `StripTapeHoleDetectorTest.java`.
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
  unter x64 GNU; der Blade10-Preflight mit unveränderter Produktionskonfiguration
  (2x `advanced-calibration enabled/overriding/valid="true"`, synthetische
  Modelle) endete mit Exit 0, ohne Controller-Verbindung und ohne neue Job-,
  Journal- oder Sperrdatei; Original- und Kopier-Hashes blieben unverändert.
  Produktive Vision-Modelle und reale Bottom-Vision-Abnahme stehen offen.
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
  Kameraauswahl und Vorabprüfung im Windows-Desktop steht laut To-do offen.
- **Blocker:** Der vollständige Bedienablauf mit Einrichtung, Kalibrierung und
  maschineller Fehlerbehebung fehlt; mehrere Java-Panels und Wizards haben
  keinen Rust-Ersatz. Java-Einstiege `Main.java` und `MainFrame.java` können
  erst entfernt werden, wenn diese Abläufe abgedeckt und geprüft sind.

**Nächster offener Schritt zum Java-Abbau:** Zuerst die verbleibenden Funktionen
der genannten Kandidaten und ihrer Aufrufer ersetzen und unter Windows prüfen;
erst danach Klassendatei, Registrierung, Wizards und ersetzte Tests gemeinsam
entfernen. Dieses Arbeitspaket ist reines Inventar und Vorbereitung, kein
Java-Abbau.

**Arbeitspaket 20. Dezember 2026:** Java-Dateien entfernt: 0; verbleibend:
**791** (`git ls-files '*.java'`). Rust-Commit: `920500200` (passive
Düsenwechsel im Live-Job), 164 Windows-Tests unter x64 GNU und Clippy bestanden;
inventar siehe oben. Kein Java-Abbau, nur Portierung und Vorbereitung.
Nächster offener Schritt: MSVC-Linker auf dem Windows-PC bereitstellen oder
MSVC-MSI im Workflow abnehmen.

**Arbeitspaket 20. Dezember 2026 (erweiterte Kamerakalibrierung):** Java-Dateien
entfernt: 0; verbleibend: **791** (`git ls-files '*.java'`). Rust-Commit:
`9c7bd63f` (erweiterte Linskalibrierung im Live-Kamerapfad mit virtueller
Kameramatrix, Remap, Maßstab und Kalibrierversatz). Lokal alle Tests, Clippy
und fmt bestanden; 167 Windows-Tests unter x64 GNU bestanden; Blade10-Preflight
mit unveränderter Produktionskonfiguration (2x
`advanced-calibration enabled/overriding/valid="true"`) und synthetischen
Modellen bestand mit Exit 0 (`Live preflight passed for 1 pending placements.
Controller was not opened.`), ohne neue Job-, Journal- oder Sperrdatei und mit
unveränderten Original- und Kopier-Hashes. Kein Java-Abbau, nur Portierung und
Vorbereitung. Nächster offener Schritt: Desktop-Prüfung „Check job before
connecting“ mit unveränderter Konfiguration, reale DirectShow-, Licht- und
Bottom-Vision-Abnahme sowie Compact-Vakuumabfrage am Controller; parallel
MSVC-Linker bereitstellen oder MSVC-MSI im Workflow abnehmen.

### Bisheriger Funktionsstand

| Bereich | Gewicht | Ausgangsstand | Aktuell | Geprüfter Stand und nächste Abnahme |
| --- | ---: | ---: | ---: | --- |
| Desktop | 15 | 4 | 7 | Offline-Planung und Kamera waren vorhanden. Live-Job und Safe-Z-Einrichtung sind angebunden. Ein vollständiger Bedienablauf mit Einrichtung, Kalibrierung und maschineller Fehlerbehebung fehlt noch. |
| CLI und Dateikompatibilität | 10 | 5 | 8 | Lesen, Import und Simulation waren vorhanden. Rust nutzt bestehende Konfigurationsordner, bearbeitet Jobs und führt sie aus. Weitere reale Maschinenkonfigurationen und gespeicherte Jobvarianten prüfen. |
| Maschinensteuerung | 15 | 3 | 8 | Aus einer Positionsabfrage wurde eine persistente Steuerung mit Bewegungsbestätigung, Sensoren und Safe-Z-XY-Jog. Früherer Controller-Test bestätigte Homing und XY. Erweiterte Fehlerfälle, Rückmeldungen und weitere Treiberkonfigurationen prüfen. |
| Jobausführung | 20 | 3 | 10 | Aus Vorschau und Simulation wurde ein Live-Pick-and-Place-Ablauf mit Vakuumprüfungen, Feedern, Rotationsmodi und Wiederherstellung bestätigter Platzierungen. Passive Düsenwechsel sind im Live-Lauf angebunden und mit Windows-Loopback-Tests geprüft. Hardwareabnahme, weitere Feeder und ein produktiver Maschinenlauf fehlen. |
| Kamera und Vision | 15 | 4 | 7 | Auf die Einzelbildaufnahme, Kalibrierungsdaten und Inferenz folgten Live-Korrekturen für Sprossenlöcher und Bottom-Vision sowie erweiterte Kamerakalibrierung im Live-Pfad. Reale Abnahme, Beleuchtungssteuerung, Kalibrierabläufe und lose Teile bleiben offen. |
| Maschineneinrichtung | 10 | 1 | 5 | Rust kann roh homen, die Referenzmarke auf Safe Z anfahren, optisch messen und das XY-System korrigieren. Die kombinierte Sequenz ist mit Testdoppeln geprüft. Abnahme an der Maschine und die vollständige Einrichtung fehlen. |
| Installer, CI und Release | 15 | 0 | 9 | Windows x64 GNU wurde installiert, gestartet, aktualisiert und deinstalliert. Die reguläre MSVC-Auslieferung und ein signierter Release stehen aus. |
| **Gesamt** | **100** | **20** | **54** | **+34 Prozentpunkte seit dem Ausgangsstand** |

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
- [x] **Unter Windows prüfen, dass ein nach der Planung geänderter Job vor dem Controller-Zugriff abgewiesen wird.** Für `920500200` bestanden 164 Rust-Tests unter Windows x64 GNU. `rejects_an_edited_source_before_live_preflight` lehnt die geänderte Jobdatei vor dem Controller ab; der Live-Lauf verwendet die ursprüngliche Jobdatei für Ergebnis und Journal. `recover-run` weist eine geänderte Boarddatei mit `job dependency changed` ab und schreibt kein Ergebnis.
- [x] **Unter Windows prüfen, dass aktivierte Bottom-Vision bei fehlender Teilehöhe vor der Controller-Verbindung mit Teilenummer abbricht.** Auf dem Windows-PC mit kopierter Blade10-Konfiguration ohne `height` für GX2431D bestätigt: Exit 1, `part "DFN-6_L4.0-W4.0-P1.0-TL-EP2.7-GX2431D" has no calibrated height` vor dem Controllerzugriff, keine Ausgabe- oder Journaldatei. Der Abbruch erfolgt bereits im Bewegungs-Preview.
- [x] **Unter Windows prüfen, dass ein fehlender oder nicht bereiter Bottom-Vision-Dienst den Job vor der Controller-Verbindung stoppt.** Auf dem Windows-PC bestätigt: fehlender Dienst auf Port 8010 endet mit `Verbindung verweigert (os error 10061)`; ein HTTP-Stub mit `bottom-vision="error"` und `missing weights` endet mit `bottom vision service is not ready` jeweils vor dem Controllerzugriff.
- [ ] Im Windows-Desktop die Wiederherstellung bestätigter Platzierungen aus einem unterbrochenen Job abnehmen. Der neue Eintrag im Job-Menü verwendet denselben Journal-Export wie die CLI und lässt die Maschinenreservierung bestehen. Quelle geprüft; die CLI-Wiederherstellung ist unter Windows getestet, die Desktop-Klickprüfung steht aus.
- [ ] Im Windows-Desktop prüfen, dass der Jobfortschritt erst nach bestätigten und protokollierten Platzierungen steigt und bei einem Abbruch sichtbar bleibt. Die Desktop-Prüfung per GUI steht aus.
- [ ] Unter Windows prüfen, dass der Live-Lauf fehlende oder mehrdeutige DirectShow-Kameras vor dem Öffnen des Controllers meldet. Fehlende Geräte sind auf dem Windows-PC bestätigt (`was not found in DirectShow` für Bottom-Vision und Streifenkamera). Mehrdeutige Anzeigenamen waren mit den zwei real angeschlossenen Kameras nicht auslösbar; nur der Mock-Test `capture_windows` deckt doppelte Namen ab.
- [ ] Unter Windows prüfen, dass ein über das Machine-Menü gewählter COM-Port für Einrichtung und Live-Job gilt und beim Wechsel der Maschinenkonfiguration zurückgesetzt wird. Die Quellcodeprüfung bestätigt die Weitergabe und das Zurücksetzen bei Verzeichniswechsel; eine Windows-GUI-Prüfung steht aus.
- [ ] `run --preflight-only` und „Check job before connecting“ im Desktop unter Windows mit der produktiven Konfiguration prüfen. Die Vorprüfung umfasst auch den Controller-Verbindungstyp und die gespeicherte Fiducial-Kamerakalibrierung ohne Controller-Verbindung und ohne Job- oder Journaldateien zu schreiben. CLI mit unveränderter Blade10-Produktionskonfiguration (2x `advanced-calibration enabled="true" overriding-old-transforms-and-distortion-correction-settings="true" valid="true"`, synthetische Modelle) bestätigt für `9c7bd63f`: Exit 0 (`Live preflight passed for 1 pending placements. Controller was not opened.`), keine Job-, Journal- oder Sperrdatei, Hashes von Original und Kopie unverändert; ungültiger Verbindungstyp endet weiterhin mit `missing configured controller connection`. Die Desktop-Prüfung steht aus.
- [x] **Realen Blade10-Job mit der vorhandenen Windows-Maschinenkonfiguration laden und simulieren.** Für `04bbf2a48` las Rust die Konfiguration und plante auf einer isolierten Kopie für U1 drei Operationen ohne Düsenwechsel. Originaldaten blieben unangetastet und der Controller wurde nicht geöffnet.
- [x] **Explizites `PartOff=None` unter Windows prüfen.** Für `627b38e9b` bestanden 45 Bibliothekstests und 13 Live-Job-Tests auf Windows x64 GNU. Das Controller-Testdoppel bestätigte bei zwei Platzierungen genau zwei Ventilöffnungen und zwei Abschaltungen sowie vier PartOn-Abfragen.
- [x] **Vakuumeinstellungen des produktiven Blade10-Profils portieren.** Für `25abacde9` bestanden 45 Bibliothekstests und 14 Live-Job-Tests unter Windows x64 GNU. Das Testdoppel bestätigte die Messung vor dem Rückzug von der Pickhöhe sowie die konfigurierbare PartOn-Messung vor der Ablage. Der reale Blade10-Vorabcheck passiert die Vakuumprüfung.
- [x] **DirectShow-Geräte auf dem Windows-PC mit portablem FFmpeg erkennen.** Der Windows-Test für `616bbc318` bestätigte die explizite Wahl des FFmpeg-Pfads, die simulierte Aufnahme und PNG-Ausgabe. Mit einer portablen, von WinGet hashgeprüften FFmpeg-Kopie erkannte Rust zwei reale DirectShow-Kameras.
- [x] **Kamerarollen und vorhandene Windows-Laufzeit ermitteln.** Die registrierten Kamera-IDs ordnen XC-CAMERA der Top-Kamera und Innomaker-U20CAM-1080p-WDR der Bottom-Kamera zu. Die vorhandene eingebettete Python-Laufzeit startete einen JVM-freien Dienst auf einem lokalen Testport. Die mitgelieferten synthetischen Testmodelle meldeten beide Köpfe als bereit. Der Prozess wurde nach dem Vorabcheck beendet.
- [ ] **Blade10-Vorabcheck und physische Prüfung mit produktiven Modellen fortsetzen.** Der Vorabcheck mit realer Konfiguration und den zugeordneten Kameras erreichte die Compact-Vakuumabfrage `M3427 T1`. Rust erkennt die in der Konfiguration als VAC1/VAC2-Lesebefehle hinterlegten Selektoren `T1` und `T2` jetzt separat. Native Windows- und Controller-Prüfung stehen aus. `camera-devices --machine machine.xml` ordnet auf dem Windows-PC `CAM1607555396816` → `XC-CAMERA` (Top) und `CAM1614803235898` → `Innomaker-U20CAM-1080p-WDR` (Bottom) zu. **Stand 20. Dezember 2026:** Mit unveränderter Produktionskonfiguration (2x `advanced-calibration enabled="true" overriding-old-transforms-and-distortion-correction-settings="true" valid="true"`) und synthetischen Modellen besteht `run --preflight-only` für `9c7bd63f` mit Exit 0 (`Live preflight passed for 1 pending placements. Controller was not opened.`). Der frühere Blocker `advanced-calibration` ist gelöst; die Compact-Vakuumabfrage am Controller und die Abnahme mit produktiven Vision-Modellen stehen aus.
- [ ] Einen Bestückungsjob an einer autorisierten Maschine vollständig in Rust abnehmen. Referenzfahrt, Einrichtung, Feeder, Kamera, Aufnahme, Korrektur, Ablage und sichere Fehlerbehandlung prüfen.
- [ ] Unter Windows die neuen Live-Pfade für `ReferenceSlotAutoFeeder` und `SlotSchultzFeeder` mit gespeicherten Bankzuweisungen im Modus `Normal` prüfen. Teilezuordnung, rotierte Pick-Offsets, Anfahrt und Aktorfolge prüfen. Für `ReferenceSlotAutoFeeder` zusätzlich `Disable` und einmaliges `SkipNext` einschließlich Abbruch vor bestätigtem Pick prüfen. Stand 20. Dezember 2026: Die 164 Windows-Tests enthalten Slot-Auto-`SkipNext` samt Fehlpick; für `SlotSchultzFeeder` gibt es noch keinen eigenen Live-Test und keine Bankprüfung.
- [x] **Passiven Düsenwechsel in den Live-Job integrieren.** Für `920500200` bestanden 164 Rust-Tests unter Windows x64 GNU, darunter 17 Live-Job-Tests und die drei neuen Düsenwechsel-Tests (`live_tip_change_unloads_then_loads_tip_and_persists_confirmed_state`, `live_tip_change_stops_on_mismatched_position_and_keeps_reservation_and_journal`, `live_tip_change_rejects_unsupported_changer_configuration_before_connecting`); Clippy mit `-D warnings` bestand. Der Live-Lauf nutzt dieselbe passive Vorschau wie `tip-change-preview`, prüft jeden gemeldeten Wegpunkt, entlädt vor dem Laden, speichert die Düse erst nach Bestätigung in `machine.xml` und nutzt Vakuumwerte sowie Pick-Toleranzen je Düse. Ein Fehler behält Reservierung und Journal. Aktoren, automatische Kalibrierung und gespeicherte Vision-Versätze stoppen die Vorprüfung; mehrere Düsen sind im Live-Pfad nicht unterstützt.
- [ ] Automatischen Düsenwechsel an der Maschine ausführen und physisch bestätigen. Die Windows-Abnahme der Vorschau ist mit den GNU-Tests abgedeckt; Hardwareabnahme und physische Positionsbestätigung stehen aus.
- [ ] Fehlende Feeder-, Düsenwechsel-, Kalibrierungs- und Desktop-Abläufe portieren. Bestehende Maschinen-XMLs und Jobs anhand realer Konfigurationen weiter prüfen. Siehe Inventar unter „Java-Abbau nach Funktionsbereichen“.
- [x] **Gebündelte Rust-Tests auf dem Windows-PC ausführen.** Für `04bbf2a48` bestanden mit dem x64-GNU-Ziel 158 Rust-Tests und zusätzlich der simulierte DirectShow-/PNG-Test. Dazu gehörten die Ablehnung einer geänderten Jobdatei, die Journal-Wiederherstellung mit geänderter Boarddatei und einmaliges Slot-Feeder-`SkipNext` einschließlich Fehlpick.
- [x] **Windows-GNU-MSI auf dem Windows-PC prüfen.** Für `04bbf2a48` bestanden Installation, sichtbarer Start über das Startmenü nach Installation und Upgrade, Upgrade von 2.6.10 auf 2.6.11 und Deinstallation. Die installierte CLI simulierte den vorhandenen Job. Konfiguration und Jobs behielten ihre Hashes. Beide MSI-Versionen wurden aus demselben Quellstand gebaut. Ein früherer Lauf für `21bc57f22` hatte denselben Lebenszyklus bestanden.
- [ ] Aktuelles Windows-x64-MSI mit MSVC abnehmen. Der manuelle Workflow verwendet das tatsächliche MSI aus `VERSION.txt` für Upgrade, Datenerhalt und Deinstallation. Desktop-Start und Upgrade von einem früher ausgelieferten MSI separat im interaktiven Windows-Konto prüfen. Stand 20. Dezember 2026: Auf dem Windows-PC fehlt der MSVC-Linker (`cargo check --target x86_64-pc-windows-msvc` scheitert mit `linker link.exe not found`, VS 2022 BuildTools ohne VC-Compiler/Linker). Ein MSVC-MSI-Build ist dort blockiert.
- [ ] JVM-freie Build-, Test-, Start- und Release-Wege durchgängig belegen. Java-Komponenten erst nach Prüfung ihrer Ersatzfunktionen entfernen. Auf dem Branch liegen noch **791 `.java`-Dateien**; das konkrete Abbau-Inventar steht unten.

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
