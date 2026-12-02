// OpenPnP: N1 und N2 mit gleichen, manuell montierten Tips fotografieren. Kein Werkzeugwechsel.
(function () {
    'use strict';
    var NOZZLES = ['N1', 'N2'], BARE = false;
    var SCRIPT = 'Collect_Manual_Tips.js';
    var X = [-0.5, 0, 0.5], Y = [-0.5, 0, 0.5];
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
    var tipLabel = null, accepted = false;
    if (gui === null && typeof captureTestMode !== 'undefined') { accepted = true; tipLabel = BARE ? null : 'test-tip'; }
    else ui(function () {
        if (BARE) {
            accepted = Dialog.showConfirmDialog(gui,
                'N1 und N2 muessen physisch ohne Tip und ohne Bauteil sein.\n'
                + 'Aufnahme: je 9 XY-Positionen mit Z = 1 bis 10 mm.\n'
                + 'Z-Achsen sind gekoppelt. Bereich beider Duesen muss frei sein.\n'
                + 'Es wird kein Tip geladen oder entladen. Jetzt aufnehmen?', SCRIPT, Dialog.YES_NO_OPTION) === Dialog.YES_OPTION;
        }
        else {
            var label = Dialog.showInputDialog(gui, 'Welche gleiche Tip-Bauform ist auf N1 und N2 von Hand montiert?\n'
                + 'Bezeichnung einmal eingeben (z.B. N24). Beide Duesen ohne Bauteil.\n'
                + 'Danach werden N1 und N2 nacheinander aufgenommen (180 Bilder).\n'
                + 'Das Skript wechselt keine Tips.', '');
            if (label !== null && String(label).trim().length > 0) { tipLabel = String(label).trim(); accepted = true; }
        }
    });
    if (!accepted) return;
    function run() {
        ready();
        var folder = new File(config.getConfigurationDirectory(), 'vision-data/empty-' + java.util.UUID.randomUUID());
        requireThat(folder.mkdirs(), 'Datenordner konnte nicht erstellt werden.');
        var writer = Files.newBufferedWriter(new File(folder, 'frames.jsonl').toPath(), UTF8);
        var speed = Math.min(machine.getSpeed(), 0.15), count = 0, status = 'running', errorText = null;
        function session() {
            Files.write(new File(folder, 'session.json').toPath(), new java.lang.String(JSON.stringify({
                script: SCRIPT, nozzles: NOZZLES, state: BARE ? 'bare_nozzle' : 'empty_tip', tip_label: tipLabel,
                status: status, frames_written: count, z_positions_mm: Z, camera_id: String(camera.getId()), error: errorText,
                label_source: 'operator', machine_tip_state_is_only_metadata: true
            }, null, 2)).getBytes(UTF8));
        }
        try {
            session();
            targets.forEach(function (n) {
                var base = camera.getLocation(n).convertToUnits(MM).derive(null, null, null, n.getLocation().getRotation());
                X.forEach(function (x) { Y.forEach(function (y) {
                    var firstZ = true;
                    Z.forEach(function (z) {
                        ready();
                        var target = base.derive(base.getX() + x, base.getY() + y, z, null);
                        requireThat(n.isReachable(target), 'Position ausserhalb der Achsgrenzen: ' + target);
                        if (firstZ) { Movable.moveToLocationAtSafeZ(n, target, speed); firstZ = false; }
                        else n.moveTo(target, speed); // Same XY/C, direct Z step without Safe Z.
                        n.waitForCompletion(Completion);
                        ready();
                        var image;
                        camera.actuateLightBeforeCapture(null);
                        try { image = camera.settleAndCapture(Settle); }
                        finally { camera.actuateLightAfterCapture(); }
                        var name = ('000000' + (count + 1)).slice(-6) + '.png';
                        requireThat(image !== null && ImageIO.write(image, 'png', new File(folder, name)), 'Bild konnte nicht gespeichert werden.');
                        writer.write(JSON.stringify({ image: name, time_utc: String(java.time.Instant.now()),
                            state: BARE ? 'bare_nozzle' : 'empty_tip', part_present: false, tip_label: tipLabel,
                            nozzle_id: String(n.getId()), nozzle_name: String(n.getName()), reported_tip_id: reportedTip(n),
                            requested_z_mm: z, z_mm: n.getLocation().convertToUnits(MM).getZ(),
                            commanded_mm_deg: xyz(target), reported_mm_deg: xyz(n.getLocation()),
                            all_nozzles: allNozzles.map(function (other) { return { id: String(other.getId()), reported_tip_id: reportedTip(other), pose: xyz(other.getLocation()) }; }),
                            size_px: [image.getWidth(), image.getHeight()], pose_annotation: null, requires_visual_review: true
                        }));
                        writer.newLine(); writer.flush(); count++;
                    });
                }); });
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
