// Measure the bottom camera's 2D pixel scale with a manually mounted, empty N045 on N1.
(function () {
    'use strict';
    var Swing = Java.type('javax.swing.SwingUtilities');
    var Dialog = Java.type('javax.swing.JOptionPane');
    var Thread = Java.type('java.lang.Thread');
    var JavaMath = Java.type('java.lang.Math');
    var UiUtils = Java.type('org.openpnp.util.UiUtils');
    var MM = Java.type('org.openpnp.model.LengthUnit').Millimeters;
    var Axis = Java.type('org.openpnp.spi.Axis$Type');
    var Suppress = Java.type('org.openpnp.spi.Locatable$LocationOption').SuppressDynamicCompensation;
    var Still = Java.type('org.openpnp.spi.MotionPlanner$CompletionType').WaitForStillstand;
    var Focus = Java.type('org.openpnp.vision.NozzleBoreFocus');
    var Logger = Java.type('org.pmw.tinylog.Logger');
    var ReferenceCamera = Java.type('org.openpnp.machine.reference.camera.ReferenceCamera');
    var camera = Java.type('org.openpnp.util.VisionUtils').getBottomVisionCamera();
    var head = machine.getDefaultHead();
    var planner = machine.getMotionPlanner();
    var xyStep = 0.5, fineStep = 0.25;
    var title = 'Bottom-Kamera: Maßstab prüfen';
    var nozzle = null;
    var tools = head.getNozzles().iterator();
    while (tools.hasNext()) {
        var tool = tools.next();
        if (String(tool.getName()) === 'N1') {
            requireThat(nozzle === null, 'N1 wurde mehrfach gefunden.');
            nozzle = tool;
        }
    }
    requireThat(nozzle !== null, 'N1 wurde nicht gefunden.');

    function requireThat(ok, message) { if (!ok) throw new Error(message); }
    function onUi(fn) { if (Swing.isEventDispatchThread()) fn(); else Swing.invokeAndWait(fn); }
    function ready() {
        requireThat(machine.isEnabled() && machine.isHomed() && !Thread.currentThread().isInterrupted(),
            'Maschine muss aktiviert und gehomt sein.');
        var nozzles = head.getNozzles().iterator();
        while (nozzles.hasNext()) requireThat(nozzles.next().getPart() === null, 'Beide Düsen müssen ohne Bauteil sein.');
    }

    function raw(location) {
        return nozzle.toRaw(nozzle.toHeadLocation(location, Suppress));
    }

    function move(target, speed) {
        ready();
        planner.moveTo(nozzle, target, speed);
        nozzle.waitForCompletion(Still);
        ready();
        requireThat(target.matches(nozzle.getMappedAxes(machine)), 'Gemeldete Achsposition stimmt nicht mit dem Ziel überein.');
    }

    function retract(speed) {
        head.moveToSafeZ(speed);
        nozzle.waitForCompletion(Still);
        var nozzles = head.getNozzles().iterator();
        while (nozzles.hasNext()) {
            var n = nozzles.next();
            requireThat(n.isInSafeZZone(n.getLocation().getLengthZ()), n.getName() + ' hat Safe Z nicht erreicht.');
        }
    }

    function capture(target) {
        ready();
        var image;
        try {
            camera.actuateLightBeforeCapture(null);
            image = camera.settleAndCapture();
        }
        finally { camera.actuateLightAfterCapture(); }
        ready();
        requireThat(target.matches(nozzle.getMappedAxes(machine)), 'Achsposition hat sich während der Aufnahme geändert.');
        requireThat(image !== null, 'Die Bottom-Kamera lieferte kein Bild.');
        return image;
    }

    function measure(target, speed, z) {
        move(target, speed);
        var image = capture(target);
        var bore = Focus.measure(image, 'N045');
        requireThat(bore !== null, 'N045-Bohrung bei Z ' + z + ' mm nicht eindeutig erkannt.');
        var actual = nozzle.getMappedAxes(machine);
        return { x: bore.x, y: bore.y, width: image.getWidth(), height: image.getHeight(),
            position: nozzle.toHeadMountableLocation(nozzle.toTransformed(actual), Suppress).convertToUnits(MM) };
    }

    // The runout autofocus uses the same bore score, coarse/fine spacing and peak checks.
    function findFocus(planes, speed) {
        var last = planes.length - 1;
        var scores = [], best = -1, lowest = Infinity, valid = 0;
        function probe(i) {
            var target = planes[i].targets[0];
            move(target, speed);
            var score = (Focus.score(capture(target), 'N045') + Focus.score(capture(target), 'N045')) / 2;
            scores[i] = score;
            if (!isFinite(score)) return;
            valid++;
            lowest = Math.min(lowest, score);
            if (best < 0 || score > scores[best]) best = i;
        }
        var coarseStride = 4;
        for (var i = 0; i <= last; i += coarseStride) probe(i);
        if (last % coarseStride !== 0) probe(last);
        requireThat(best >= 0, 'Im sicheren Z-Bereich ist keine Saugbohrung messbar.');
        var coarse = best;
        for (var j = Math.max(0, coarse - coarseStride); j <= Math.min(last, coarse + coarseStride); j++) {
            if (scores[j] === undefined) probe(j);
        }
        requireThat(valid >= 3 && scores[best] >= 0.08 && scores[best] - lowest >= scores[best] * 0.05
            && best !== 0 && best !== last,
            'Kein eindeutiger Fokus innerhalb des Z-Bereichs. Bei schwacher Kurve oder Maximum am Rand wird kein Maßstab gemessen.');
        return planes[best];
    }

    function run(low, high) {
        ready();
        requireThat(camera instanceof ReferenceCamera
            && !camera.getAdvancedCalibration().isOverridingOldTransformsAndDistortionCorrectionSettings()
            && !camera.isEnableUnitsPerPixel3D(), 'Dieses Skript benötigt klassische Bildtransformationen und den 2D-Maßstab.');
        var initial = nozzle.getMappedAxes(machine);
        requireThat(initial.getAxis(Axis.X) !== null && initial.getAxis(Axis.Y) !== null
            && initial.getAxis(Axis.Z) !== null && initial.getAxis(Axis.Rotation) !== null,
            'N1 benötigt zugeordnete X-, Y-, Z- und C-Achsen.');
        var rotation = nozzle.toHeadMountableLocation(nozzle.toTransformed(initial), Suppress).getRotation();
        var base = camera.getLocation().convertToUnits(MM).derive(null, null, low, rotation);
        var safeZ = nozzle.getEffectiveSafeZ();
        requireThat(safeZ !== null, 'N1 benötigt eine konfigurierte Safe-Z-Position.');
        var safe = raw(base.deriveLengths(null, null, safeZ, null));
        var center = raw(base);
        requireThat(center.byType(Axis.X, Axis.Y, Axis.Rotation).matches(safe.byType(Axis.X, Axis.Y, Axis.Rotation))
            && initial.byType(Axis.Rotation).matches(safe.byType(Axis.Rotation)),
            'Die Anfahrt und die Messfahrt müssen C konstant halten.');
        var nozzles = head.getNozzles().iterator();
        while (nozzles.hasNext()) {
            var n = nozzles.next();
            var safeAxes = n.getMappedAxes(machine).put(safe);
            var position = n.toHeadMountableLocation(n.toTransformed(safeAxes), Suppress);
            requireThat(n.getEffectiveSafeZ() !== null && n.isInSafeZZone(position.getLengthZ()),
                'Kameraanfahrt liegt für ' + n.getName() + ' außerhalb von Safe Z.');
        }
        var offsets = [[0, 0], [-xyStep, 0], [xyStep, 0], [0, -xyStep], [0, xyStep], [0, 0]];
        var planes = [];
        var count = Math.ceil((high - low) / fineStep);
        requireThat(planner.isValidLocation(nozzle, safe), 'Safe-Z-Anfahrt ist nicht erreichbar.');
        for (var i = 0; i <= count; i++) {
            var height = i === count ? high : low + i * fineStep;
            var plane = base.derive(null, null, height, null);
            var centerAxes = raw(plane);
            requireThat(centerAxes.byType(Axis.X, Axis.Y, Axis.Rotation)
                .matches(safe.byType(Axis.X, Axis.Y, Axis.Rotation)), 'Die Z-Fokussuche würde XY oder C ändern.');
            var targets = offsets.map(function (offset) {
                var target = raw(plane.derive(plane.getX() + offset[0], plane.getY() + offset[1], null, null));
                requireThat(centerAxes.byType(Axis.Z, Axis.Rotation).matches(target.byType(Axis.Z, Axis.Rotation)),
                    'Die XY-Messfahrt würde Z oder C ändern.');
                requireThat(planner.isValidLocation(nozzle, target), 'Messposition ist nicht erreichbar.');
                return target;
            });
            planes.push({ z: height, targets: targets });
        }
        var speed = Math.min(0.15, machine.getSpeed());
        var plannedSpeed = speed * head.getMaxPartSpeed();
        requireThat(plannedSpeed > 0, 'Die Maschine braucht eine positive Fahrgeschwindigkeit.');

        var readings, z;
        retract(speed);
        try {
            move(safe, plannedSpeed);
            var focus = findFocus(planes, plannedSpeed);
            z = focus.z;
            readings = focus.targets.map(function (target) { return measure(target, plannedSpeed, z); });
        }
        finally {
            if (machine.isEnabled() && machine.isHomed() && !Thread.currentThread().isInterrupted()) retract(speed);
        }
        var first = readings[0], xm = readings[1], xp = readings[2], ym = readings[3], yp = readings[4], last = readings[5];
        requireThat(readings.every(function (r) { return r.width === first.width && r.height === first.height; }),
            'Bildgröße hat sich während der Maßstabsmessung geändert.');
        var dx = xp.x - xm.x, dy = ym.y - yp.y;
        requireThat(dx >= 10 && dy >= 10 && Math.abs(xp.y - xm.y) <= dx * 0.05
            && Math.abs(yp.x - ym.x) <= dy * 0.05,
            'Bildachsen stimmen nicht mit der Maschine überein. +X muss rechts, +Y nach oben zeigen.');
        requireThat(JavaMath.hypot(last.x - first.x, last.y - first.y) <= 2,
            'Die Bohrung ist am Startpunkt nicht reproduzierbar. Maßstab verworfen.');
        var x = (xp.position.getX() - xm.position.getX()) / dx;
        var y = (yp.position.getY() - ym.position.getY()) / dy;
        requireThat(isFinite(x) && isFinite(y) && x > 0 && y > 0, 'Ungültiger Maßstab.');
        if (gui !== null) {
            var apply;
            onUi(function () {
                apply = Dialog.showConfirmDialog(gui, 'Z ' + z + ' mm. Bildachsen geprüft.\nX: ' + x.toFixed(6)
                    + ' mm/px\nY: ' + y.toFixed(6) + ' mm/px\n\nAls 2D-Kameramaßstab übernehmen und Konfiguration speichern?',
                    title, Dialog.YES_NO_OPTION) === Dialog.YES_OPTION;
            });
            if (apply) {
                var old = camera.getUnitsPerPixelPrimary();
                var updated = old.convertToUnits(MM).derive(x, y, null, null).convertToUnits(old.getUnits());
                camera.setUnitsPerPixelPrimary(updated);
                try { config.save(); }
                catch (error) {
                    camera.setUnitsPerPixelPrimary(old);
                    throw error;
                }
                Logger.info('Bottom-Kamera vermessen bei Z ' + z + ' mm: X ' + x + ' mm/px, Y ' + y + ' mm/px.');
            }
        }
        return [x, y];
    }

    requireThat(!machine.isBusy() || machine.isTask(Thread.currentThread()), 'Die Maschine ist beschäftigt.');
    ready();
    var input = '5;7';
    if (gui === null) {
        if (typeof scaleTestRange !== 'undefined') input = String(scaleTestRange);
    }
    else onUi(function () {
        input = Dialog.showInputDialog(gui, 'Sicheren absoluten Z-Bereich in mm eingeben, z. B. 5;7.', input);
    });
    if (input === null) return;
    var limits = String(input).split(';');
    function parseZ(value) {
        var number = String(value).trim().replace(',', '.');
        return /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)$/.test(number) ? Number(number) : NaN;
    }
    var low = parseZ(limits[0]), high = parseZ(limits[1]);
    requireThat(limits.length === 2 && isFinite(low) && isFinite(high) && high - low >= 0.5 && high - low <= 10,
        'Absoluten Z-Bereich als Untergrenze;Obergrenze in mm eingeben. Abstand 0,5 bis 10 mm.');
    if (gui === null) return run(low, high);

    var accepted;
    onUi(function () {
        accepted = Dialog.showConfirmDialog(gui, 'N045 ist von Hand auf N1 montiert. Beide Düsen sind ohne Bauteil.\n'
            + 'N1 sucht den Fokus bei festem XY/C zwischen Z ' + low + ' und ' + high + ' mm.\n'
            + 'Auf der gefundenen Höhe fährt N1 ±0,5 mm in X und Y. Ist der gesamte Weg für beide Düsen frei?',
            title, Dialog.YES_NO_OPTION) === Dialog.YES_OPTION;
    });
    if (accepted) UiUtils['submitUiMachineTask(Thrunnable)'](function () { run(low, high); });
}());
