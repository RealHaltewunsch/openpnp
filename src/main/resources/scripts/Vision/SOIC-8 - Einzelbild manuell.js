// Take one operator-labeled bottom-camera sample at the current, manually positioned nozzle.
(function () {
    'use strict';
    var Swing = Java.type('javax.swing.SwingUtilities');
    var Dialog = Java.type('javax.swing.JOptionPane');
    var JTextField = Java.type('javax.swing.JTextField');
    var JPanel = Java.type('javax.swing.JPanel');
    var JLabel = Java.type('javax.swing.JLabel');
    var GridLayout = Java.type('java.awt.GridLayout');
    var Files = Java.type('java.nio.file.Files');
    var File = Java.type('java.io.File');
    var UTF8 = Java.type('java.nio.charset.StandardCharsets').UTF_8;
    var ImageIO = Java.type('javax.imageio.ImageIO');
    var MM = Java.type('org.openpnp.model.LengthUnit').Millimeters;
    var Still = Java.type('org.openpnp.spi.MotionPlanner$CompletionType').WaitForStillstand;
    var ReferenceCamera = Java.type('org.openpnp.machine.reference.camera.ReferenceCamera');
    var CaptureCamera = Java.type('org.openpnp.machine.reference.camera.OpenPnpCaptureCamera');
    var camera = Java.type('org.openpnp.util.VisionUtils').getBottomVisionCamera();
    var title = 'Bottom Vision – SOIC-8-Aufnahme';
    var nozzle, series, tip, specimen;
    var present;

    function requireThat(ok, message) { if (!ok) throw new Error(message); }
    function onUi(fn) { if (Swing.isEventDispatchThread()) fn(); else Swing.invokeAndWait(fn); }

    if (gui === null) {
        nozzle = machine.getDefaultHead().getDefaultNozzle();
        series = String(pilotSeries);
        tip = String(pilotTip);
        specimen = pilotSpecimen === null ? '' : String(pilotSpecimen);
    }
    else {
        requireThat(!machine.isBusy(), 'Die Maschine ist beschäftigt.');
        var accepted;
        onUi(function () {
            nozzle = gui.getMachineControls().getSelectedNozzle();
            requireThat(nozzle !== null, 'Wähle die Düse im Maschinenpanel aus.');
            var seriesField = new JTextField();
            var reported = nozzle.getNozzleTip();
            var tipField = new JTextField(reported === null ? '' : String(reported.getName()));
            var specimenField = new JTextField();
            var fields = new JPanel(new GridLayout(0, 1, 0, 3));
            fields.add(new JLabel('Düse ' + nozzle.getName() + ' steht über der Bottom-Kamera. Aktuelles Bild prüfen.'));
            fields.add(new JLabel('Serien-ID (für leere Tips und SOIC-8 derselben Serie gleich)'));
            fields.add(seriesField);
            fields.add(new JLabel('Tatsächlich montierter Tip'));
            fields.add(tipField);
            fields.add(new JLabel('SOIC-8-Exemplar-ID (leer lassen, falls der Tip leer ist)'));
            fields.add(specimenField);
            accepted = Dialog.showConfirmDialog(gui, fields, title, Dialog.OK_CANCEL_OPTION) === Dialog.OK_OPTION;
            if (accepted) {
                series = String(seriesField.getText()).trim();
                tip = String(tipField.getText()).trim();
                specimen = String(specimenField.getText()).trim();
            }
        });
        if (!accepted) return;
    }
    requireThat(/^[A-Za-z0-9][A-Za-z0-9_.-]{0,47}$/.test(series), 'Serien-ID eingeben (z. B. pilot-01).');
    requireThat(tip.length > 0 && tip.length <= 64, 'Tatsächlich montierten Tip eingeben.');
    requireThat(specimen === '' || /^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$/.test(specimen),
        'Exemplar-ID eingeben (z. B. SOIC8-001), bei leerem Tip freilassen.');
    present = specimen !== '';
    var state = present ? 'held_part' : 'empty_tip';

    function pose(location) {
        var p = location.convertToUnits(MM);
        return { x: p.getX(), y: p.getY(), z: p.getZ(), rotation: p.getRotation() };
    }

    function cameraSetup(image) {
        var workingZ = camera.getDefaultZ();
        var settings = { camera_id: String(camera.getId()), camera_name: String(camera.getName()),
            size_px: [image.getWidth(), image.getHeight()], position_mm_deg: pose(camera.getLocation()),
            working_z_mm: workingZ === null ? null : workingZ.convertToUnits(MM).getValue(),
            units_per_pixel_mm: pose(camera.getUnitsPerPixel()) };
        if (camera instanceof ReferenceCamera) {
            settings.rotation = camera.getRotation();
            settings.flip_x = camera.isFlipX();
            settings.flip_y = camera.isFlipY();
            settings.crop = [camera.getCropWidth(), camera.getCropHeight()];
            settings.scale = [camera.getScaleWidth(), camera.getScaleHeight()];
            settings.advanced_override = camera.getAdvancedCalibration().isOverridingOldTransformsAndDistortionCorrectionSettings();
            settings.advanced_enabled = camera.getAdvancedCalibration().isEnabled();
        }
        if (camera instanceof CaptureCamera) {
            var exposure = camera.getExposure();
            var gain = camera.getGain();
            settings.exposure = exposure.isAuto() ? 'auto' : exposure.getValue();
            settings.gain = gain.isAuto() ? 'auto' : gain.getValue();
        }
        return settings;
    }

    function write(file, value) {
        Files.writeString(file.toPath(), JSON.stringify(value) + '\n', UTF8);
    }

    function run() {
        requireThat(machine.isEnabled() && machine.isHomed(), 'Maschine muss aktiviert und gehomt sein.');
        requireThat(present || nozzle.getPart() === null, 'OpenPnP meldet ein aufgenommenes Bauteil. Leeraufnahme abgebrochen.');
        var together = nozzle.getMappedAxes(machine);
        nozzle.waitForCompletion(Still);
        requireThat(together.matches(nozzle.getMappedAxes(machine)), 'Düse hat ihre Position geändert. Aufnahme erneut starten.');
        var image;
        try {
            camera.actuateLightBeforeCapture(null);
            image = camera.settleAndCapture();
        }
        finally { camera.actuateLightAfterCapture(); }
        requireThat(image !== null && together.matches(nozzle.getMappedAxes(machine)),
            'Kameraaufnahme fehlt oder die Düse hat sich bewegt.');

        var settings = cameraSetup(image);
        var parent = new File(config.getConfigurationDirectory(), 'vision-data/soic8-' + series);
        requireThat(parent.isDirectory() || parent.mkdirs(), 'Serienordner konnte nicht erstellt werden.');
        var seriesSetup = new File(parent, 'camera-setup.json');
        if (seriesSetup.isFile()) {
            requireThat(Files.readString(seriesSetup.toPath(), UTF8).trim() === JSON.stringify(settings),
                'Das Kamera-Setup weicht von dieser Serie ab. Einstellungen prüfen oder neue Serien-ID verwenden.');
        }
        else write(seriesSetup, settings);
        var pick = String(java.util.UUID.randomUUID());
        var folder = new File(parent, (present ? 'held-' : 'empty-') + pick);
        requireThat(folder.mkdir(), 'Aufnahmeordner konnte nicht erstellt werden.');
        var time = String(java.time.Instant.now());
        var actualTip = nozzle.getNozzleTip();
        var session = { schema: 1, session_id: 'soic8-' + series, pick_id: pick, status: 'completed',
            state: state, part_present: present, tip_label: tip, specimen_id: present ? specimen : null,
            part_family: present ? 'SOIC-8' : null, label_source: 'operator', camera_setup: settings, frames_written: 1 };
        var frame = { image: '000001.png', session_id: session.session_id, pick_id: pick, time_utc: time,
            state: state, part_present: present, tip_label: tip, specimen_id: session.specimen_id,
            part_family: session.part_family, camera_id: settings.camera_id, size_px: settings.size_px,
            nozzle_id: String(nozzle.getId()), nozzle_name: String(nozzle.getName()),
            reported_tip_id: actualTip === null ? null : String(actualTip.getId()),
            reported_mm_deg: pose(nozzle.getLocation()), pose_annotation: null, requires_visual_review: true };
        write(new File(folder, 'session.json'), session);
        write(new File(folder, 'frames.jsonl'), frame);
        var pendingImage = new File(folder, 'frame.tmp');
        try {
            requireThat(ImageIO.write(image, 'png', pendingImage), 'PNG konnte nicht gespeichert werden.');
            Files.move(pendingImage.toPath(), new File(folder, frame.image).toPath());
        }
        finally { Files.deleteIfExists(pendingImage.toPath()); }
        if (gui !== null) onUi(function () {
            Dialog.showMessageDialog(gui, (present ? 'SOIC-8 ' + specimen : 'Leerer Tip') + ' gespeichert.\n' + folder, title,
                Dialog.INFORMATION_MESSAGE);
        });
    }

    if (gui === null) run();
    else Java.type('org.openpnp.util.UiUtils')['submitUiMachineTask(Thrunnable)'](run);
}());
