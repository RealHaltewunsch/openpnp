// OpenPnP: N1 und N2 mit gleichen, manuell montierten Tips fotografieren. Kein Werkzeugwechsel.
(function () {
    'use strict';
    var NOZZLES = ['N1', 'N2'], REPEATS = 3;
    var SCRIPT = 'Collect_Focus_Series.js';
    var Z = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]; // absolute Werkzeughoehen, mm
    var File = Java.type('java.io.File'), Files = Java.type('java.nio.file.Files');
    var UTF8 = Java.type('java.nio.charset.StandardCharsets').UTF_8;
    var ImageIO = Java.type('javax.imageio.ImageIO');
    var MM = Java.type('org.openpnp.model.LengthUnit').Millimeters;
    var Completion = Java.type('org.openpnp.spi.MotionPlanner$CompletionType').WaitForStillstand;
    var Settle = Java.type('org.openpnp.spi.Camera$SettleOption').Settle;
    var Movable = Java.type('org.openpnp.util.MovableUtils');
    var Swing = Java.type('javax.swing.SwingUtilities'), Dialog = Java.type('javax.swing.JOptionPane');
    function requireThat(ok, text) { if (!ok) throw new Error(text); }
    function ui(fn) { if (Swing.isEventDispatchThread()) fn(); else Swing.invokeAndWait(fn); }
    function list(items) { var a = [], it = items.iterator(); while (it.hasNext()) a.push(it.next()); return a; }
    function xyz(loc) {
        var p = loc.convertToUnits(MM);
        return { x: p.getX(), y: p.getY(), z: p.getZ(), rotation: p.getRotation() };
    }
    function reportedTip(n) {
        var t = n.getNozzleTip();
        return t === null || t.isUnloadedNozzleTipStandin() ? null : String(t.getId());
    }
    var camera = Java.type('org.openpnp.util.VisionUtils').getBottomVisionCamera();
    var allNozzles = [];
    list(machine.getHeads()).forEach(function (h) { allNozzles = allNozzles.concat(list(h.getNozzles())); });
    var targets = NOZZLES.map(function (name) {
        var found = allNozzles.filter(function (n) { return String(n.getName()) === name; });
        requireThat(found.length === 1, 'Duese nicht eindeutig gefunden: ' + name);
        return found[0];
    });
    function ready() {
        requireThat(machine.isEnabled() && machine.isHomed() && !java.lang.Thread.currentThread().isInterrupted(),
            'Maschine muss aktiviert und gehomt sein.');
        allNozzles.forEach(function (n) { requireThat(n.getPart() === null, 'Bauteil auf ' + n.getName() + ': zuerst ablegen.'); });
    }
    requireThat(!machine.isBusy() || machine.isTask(java.lang.Thread.currentThread()), 'Maschine ist beschaeftigt.');
    ready();
    var input = null;
    if (gui === null && typeof captureTestMode !== 'undefined') {
        input = typeof focusCaptureTestInput === 'undefined' ? 'N045' : focusCaptureTestInput;
    }
    else ui(function () {
        input = Dialog.showInputDialog(gui,
            'Gleichen Tip auf N1 und N2 von Hand montieren. Beide Duesen ohne Bauteil.\n'
            + 'Grob: N045 (Z 1–10 mm). Fein: N045;5;7 (von 5 bis 7 mm in 0,25-mm-Schritten).\n'
            + 'Fuer zwei nackte Werkzeugaufnahmen: bare. Z-Achsen sind gekoppelt.\n'
            + 'Je Duese 3 Bilder pro Z-Hoehe bei festem XY und C.', '');
    });
    if (input === null || String(input).trim() === '') return;
    var fields = String(input).split(';');
    var tipLabel = fields[0].trim();
    requireThat(tipLabel !== '' && (fields.length === 1 || fields.length === 3),
        'Tip oder Tip;Start-Z;End-Z eingeben.');
    if (fields.length === 3) {
        var low = Number(fields[1].trim().replace(',', '.'));
        var high = Number(fields[2].trim().replace(',', '.'));
        requireThat(low >= 1 && high <= 10 && high > low && high - low <= 3.75
            && low * 4 === Math.floor(low * 4) && high * 4 === Math.floor(high * 4),
            'Feinbereich innerhalb 1–10 mm, auf dem 0,25-mm-Raster und hoechstens 3,75 mm breit waehlen.');
        Z = [];
        for (var height = low; height <= high; height += 0.25) Z.push(height);
    }
    if (gui !== null) {
        var accepted = false;
        ui(function () {
            accepted = Dialog.showConfirmDialog(gui, tipLabel + ' auf beiden Duesen, jeweils ohne Bauteil.\n'
                + 'Z ' + Z[0] + ' bis ' + Z[Z.length - 1] + ' mm. Bereich beider gekoppelten Duesen frei?\n'
                + 'Jetzt ' + (2 * REPEATS * Z.length) + ' Bilder aufnehmen?', SCRIPT, Dialog.YES_NO_OPTION)
                === Dialog.YES_OPTION;
        });
        if (!accepted) return;
    }
    var bare = tipLabel.toLowerCase() === 'bare';
    function run() {
        ready();
        var plans = targets.map(function (nozzle) {
            var base = camera.getLocation(nozzle).convertToUnits(MM)
                .derive(null, null, null, nozzle.getLocation().getRotation());
            return Z.map(function (z) {
                var target = base.derive(null, null, z, null);
                requireThat(nozzle.isReachable(target), 'Nicht erreichbare Position fuer ' + nozzle.getName() + ': ' + target);
                return target;
            });
        });
        var folder = new File(config.getConfigurationDirectory(), 'vision-data/focus-' + tipLabel.replace(/[^A-Za-z0-9_-]/g, '_').slice(0, 32) + '-' + java.util.UUID.randomUUID());
        requireThat(folder.mkdirs(), 'Datenordner konnte nicht erstellt werden.');
        var writer = Files.newBufferedWriter(new File(folder, 'frames.jsonl').toPath(), UTF8);
        var speed = Math.min(machine.getSpeed(), 0.15), count = 0, status = 'running', errorText = null;
        function session() {
            Files.write(new File(folder, 'session.json').toPath(), new java.lang.String(JSON.stringify({
                script: SCRIPT, nozzles: NOZZLES, state: bare ? 'bare_nozzle' : 'empty_tip', tip_label: tipLabel,
                status: status, frames_per_plane: REPEATS, frames_written: count, z_positions_mm: Z, camera_id: String(camera.getId()), error: errorText,
                label_source: 'operator', machine_tip_state_is_only_metadata: true
            }, null, 2)).getBytes(UTF8));
        }
        try {
            session();
            targets.forEach(function (n, index) {
                plans[index].forEach(function (target, plane) {
                    ready();
                    if (plane === 0) Movable.moveToLocationAtSafeZ(n, target, speed);
                    else n.moveTo(target, speed);
                    n.waitForCompletion(Completion);
                    for (var repeat = 1; repeat <= REPEATS; repeat++) {
                        ready();
                        var image;
                        try {
                            camera.actuateLightBeforeCapture(null);
                            image = camera.settleAndCapture(Settle);
                        }
                        finally { camera.actuateLightAfterCapture(); }
                        var name = ('000000' + (count + 1)).slice(-6) + '.png';
                        requireThat(image !== null && ImageIO.write(image, 'png', new File(folder, name)), 'Bild konnte nicht gespeichert werden.');
                        writer.write(JSON.stringify({ image: name, time_utc: String(java.time.Instant.now()),
                            state: bare ? 'bare_nozzle' : 'empty_tip', part_present: false, tip_label: tipLabel,
                            nozzle_id: String(n.getId()), nozzle_name: String(n.getName()), reported_tip_id: reportedTip(n),
                            requested_z_mm: target.getZ(), focus_repeat: repeat, z_mm: n.getLocation().convertToUnits(MM).getZ(),
                            commanded_mm_deg: xyz(target), reported_mm_deg: xyz(n.getLocation()),
                            all_nozzles: allNozzles.map(function (other) { return { id: String(other.getId()), reported_tip_id: reportedTip(other), pose: xyz(other.getLocation()) }; }),
                            size_px: [image.getWidth(), image.getHeight()], pose_annotation: null, requires_visual_review: true
                        }));
                        writer.newLine(); writer.flush(); count++;
                    }
                });
                n.getHead().moveToSafeZ(speed);
                n.waitForCompletion(Completion);
            });
            status = 'completed';
        }
        catch (error) {
            status = 'failed'; errorText = String(error);
            throw new Error('Aufnahme gestoppt. ' + count + ' Bilder in ' + folder + '\n' + errorText);
        }
        finally { try { session(); } finally { writer.close(); } }
        if (gui !== null) ui(function () { Dialog.showMessageDialog(gui, count + ' Bilder gespeichert:\n' + folder); });
    }
    if (gui === null) run();
    else Java.type('org.openpnp.util.UiUtils')['submitUiMachineTask(Thrunnable)'](run);
}());
