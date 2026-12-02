// Find the bottom camera working plane and 2D pixel scale with manually mounted N045 tips.
(function () {
    'use strict';
    var Swing = Java.type('javax.swing.SwingUtilities');
    var Dialog = Java.type('javax.swing.JOptionPane');
    var Thread = Java.type('java.lang.Thread');
    var JavaMath = Java.type('java.lang.Math');
    var UiUtils = Java.type('org.openpnp.util.UiUtils');
    var Length = Java.type('org.openpnp.model.Length');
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
    var title = 'Bottom-Kamera: Arbeitshöhe und Maßstab';
    var nozzles = ['N1', 'N2'].map(function (name) {
        var found = null;
        var tools = head.getNozzles().iterator();
        while (tools.hasNext()) {
            var tool = tools.next();
            if (String(tool.getName()) === name) {
                requireThat(found === null, name + ' wurde mehrfach gefunden.');
                found = tool;
            }
        }
        requireThat(found !== null, name + ' wurde nicht gefunden.');
        return found;
    });

    function requireThat(ok, message) { if (!ok) throw new Error(message); }
    function onUi(fn) { if (Swing.isEventDispatchThread()) fn(); else Swing.invokeAndWait(fn); }
    function ready() {
        requireThat(machine.isEnabled() && machine.isHomed() && !Thread.currentThread().isInterrupted(),
            'Maschine muss aktiviert und gehomt sein.');
        var nozzles = head.getNozzles().iterator();
        while (nozzles.hasNext()) requireThat(nozzles.next().getPart() === null, 'Beide Düsen müssen ohne Bauteil sein.');
    }

    function raw(nozzle, location) {
        return nozzle.toRaw(nozzle.toHeadLocation(location, Suppress));
    }

    function move(nozzle, target, speed) {
        ready();
        planner.moveTo(nozzle, target, speed);
        nozzle.waitForCompletion(Still);
        ready();
        requireThat(target.matches(nozzle.getMappedAxes(machine)), 'Gemeldete Achsposition stimmt nicht mit dem Ziel überein.');
    }

    function retract(speed) {
        head.moveToSafeZ(speed);
        nozzles[0].waitForCompletion(Still);
        var tools = head.getNozzles().iterator();
        while (tools.hasNext()) {
            var n = tools.next();
            requireThat(n.isInSafeZZone(n.getLocation().getLengthZ()), n.getName() + ' hat Safe Z nicht erreicht.');
        }
    }

    function capture(nozzle, target) {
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

    function measure(nozzle, target, speed, z) {
        move(nozzle, target, speed);
        var image = capture(nozzle, target);
        var bore = Focus.measure(image, 'N045');
        requireThat(bore !== null, 'N045-Bohrung bei Z ' + z + ' mm nicht eindeutig erkannt.');
        var actual = nozzle.getMappedAxes(machine);
        return { x: bore.x, y: bore.y, width: image.getWidth(), height: image.getHeight(),
            position: nozzle.toHeadMountableLocation(nozzle.toTransformed(actual), Suppress).convertToUnits(MM) };
    }

    // Use the runout detector's bore score at matching heights for both nozzles.
    function scanFocus(plan, speed) {
        var nozzle = plan.nozzle;
        var name = nozzle.getName();
        var scores = [], best = -1, lowest = Infinity, valid = 0;
        plan.planes.forEach(function (plane, i) {
            var target = plane.targets[0];
            move(nozzle, target, speed);
            var score = (Focus.score(capture(nozzle, target), 'N045')
                + Focus.score(capture(nozzle, target), 'N045')) / 2;
            scores[i] = score;
            if (!isFinite(score)) return;
            valid++;
            lowest = Math.min(lowest, score);
            if (best < 0 || score > scores[best]) best = i;
        });
        requireThat(valid >= 3 && scores[best] >= 0.08 && scores[best] - lowest >= scores[best] * 0.05
            && best !== 0 && best !== scores.length - 1,
            name + ': Kein eindeutiger Fokus innerhalb des Z-Bereichs.');
        return { scores: scores, best: best };
    }

    function commonPlane(first, second) {
        var best = -1, bestScore = 0;
        for (var i = 1; i < first.scores.length - 1; i++) {
            var score = Math.min(first.scores[i] / first.scores[first.best],
                second.scores[i] / second.scores[second.best]);
            if (score > bestScore) {
                best = i;
                bestScore = score;
            }
        }
        requireThat(bestScore >= 0.95, 'Keine gemeinsame Arbeitshöhe: Beide Düsen müssen dort mindestens '
            + '95 % ihres jeweiligen maximalen Schärfewerts erreichen.');
        return best;
    }

    function planSweep(nozzle, low, high) {
        var initial = nozzle.getMappedAxes(machine);
        requireThat(initial.getAxis(Axis.X) !== null && initial.getAxis(Axis.Y) !== null
            && initial.getAxis(Axis.Z) !== null && initial.getAxis(Axis.Rotation) !== null,
            nozzle.getName() + ' benötigt zugeordnete X-, Y-, Z- und C-Achsen.');
        var rotation = nozzle.toHeadMountableLocation(nozzle.toTransformed(initial), Suppress).getRotation();
        var base = camera.getLocation().convertToUnits(MM).derive(null, null, low, rotation);
        var safeZ = nozzle.getEffectiveSafeZ();
        requireThat(safeZ !== null, nozzle.getName() + ' benötigt eine konfigurierte Safe-Z-Position.');
        var safe = raw(nozzle, base.deriveLengths(null, null, safeZ, null));
        var center = raw(nozzle, base);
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
            var centerAxes = raw(nozzle, plane);
            requireThat(centerAxes.byType(Axis.X, Axis.Y, Axis.Rotation)
                .matches(safe.byType(Axis.X, Axis.Y, Axis.Rotation)), 'Die Z-Fokussuche würde XY oder C ändern.');
            var targets = offsets.map(function (offset) {
                var target = raw(nozzle, plane.derive(plane.getX() + offset[0], plane.getY() + offset[1], null, null));
                requireThat(centerAxes.byType(Axis.Z, Axis.Rotation).matches(target.byType(Axis.Z, Axis.Rotation)),
                    'Die XY-Messfahrt würde Z oder C ändern.');
                requireThat(planner.isValidLocation(nozzle, target), 'Messposition ist nicht erreichbar.');
                return target;
            });
            planes.push({ z: height, targets: targets });
        }
        return { nozzle: nozzle, safe: safe, planes: planes };
    }

    function visit(plan, speed, plannedSpeed, work) {
        retract(speed);
        try {
            move(plan.nozzle, plan.safe, plannedSpeed);
            return work();
        }
        finally {
            if (machine.isEnabled() && machine.isHomed() && !Thread.currentThread().isInterrupted()) retract(speed);
        }
    }

    function measureScale(plan, index, speed, plannedSpeed) {
        var plane = plan.planes[index];
        var readings = visit(plan, speed, plannedSpeed, function () {
            return plane.targets.map(function (target) { return measure(plan.nozzle, target, plannedSpeed, plane.z); });
        });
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
        return [x, y];
    }

    function run(low, high) {
        ready();
        requireThat(camera instanceof ReferenceCamera
            && !camera.getAdvancedCalibration().isOverridingOldTransformsAndDistortionCorrectionSettings()
            && !camera.isEnableUnitsPerPixel3D(), 'Dieses Skript benötigt klassische Bildtransformationen und den 2D-Maßstab.');
        var plans = nozzles.map(function (nozzle) { return planSweep(nozzle, low, high); });
        var speed = Math.min(0.15, machine.getSpeed());
        var plannedSpeed = speed * head.getMaxPartSpeed();
        requireThat(plannedSpeed > 0, 'Die Maschine braucht eine positive Fahrgeschwindigkeit.');

        var scans = plans.map(function (plan) {
            return visit(plan, speed, plannedSpeed, function () { return scanFocus(plan, plannedSpeed); });
        });
        var focusText = 'Fokus N1: ' + plans[0].planes[scans[0].best].z + ' mm. Fokus N2: '
            + plans[1].planes[scans[1].best].z + ' mm.';
        Logger.info('Bottom-Kamera: ' + focusText);
        var index = commonPlane(scans[0], scans[1]);
        var z = plans[0].planes[index].z;
        var scales = plans.map(function (plan) { return measureScale(plan, index, speed, plannedSpeed); });
        var x = (scales[0][0] + scales[1][0]) / 2;
        var y = (scales[0][1] + scales[1][1]) / 2;
        requireThat(Math.abs(scales[0][0] - scales[1][0]) <= x * 0.05
            && Math.abs(scales[0][1] - scales[1][1]) <= y * 0.05,
            'Die beiden Maßstabsmessungen weichen um mehr als 5 % voneinander ab.');
        var apply = gui === null && typeof scaleTestApply !== 'undefined' && scaleTestApply === true;
        if (gui !== null) {
            onUi(function () {
                apply = Dialog.showConfirmDialog(gui, focusText + '\nGemeinsame Arbeitshöhe: Z ' + z
                    + ' mm.\nX: ' + x.toFixed(6) + ' mm/px\nY: ' + y.toFixed(6)
                    + ' mm/px\n\nArbeitshöhe und 2D-Kameramaßstab übernehmen?',
                    title, Dialog.YES_NO_OPTION) === Dialog.YES_OPTION;
            });
        }
        if (apply) {
            var oldScale = camera.getUnitsPerPixelPrimary();
            var oldZ = camera.getDefaultZ();
            var updated = oldScale.convertToUnits(MM).derive(x, y, null, null).convertToUnits(oldScale.getUnits());
            try {
                camera.setUnitsPerPixelPrimary(updated);
                camera.setDefaultZ(new Length(z, MM));
                config.save();
            }
            catch (error) {
                camera.setUnitsPerPixelPrimary(oldScale);
                camera.setDefaultZ(oldZ);
                throw error;
            }
            Logger.info('Bottom-Kamera vermessen bei Z ' + z + ' mm: X ' + x + ' mm/px, Y ' + y + ' mm/px. ' + focusText);
        }
        return [x, y, z];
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
        accepted = Dialog.showConfirmDialog(gui, 'N045 ist von Hand auf N1 und N2 montiert. Beide Düsen sind ohne Bauteil.\n'
            + 'Beide Düsen suchen nacheinander den Fokus bei festem XY/C zwischen Z ' + low + ' und ' + high + ' mm.\n'
            + 'Auf der gemeinsamen Höhe fahren sie jeweils ±0,5 mm in X und Y. Ist der gesamte Weg für beide Düsen frei?',
            title, Dialog.YES_NO_OPTION) === Dialog.YES_OPTION;
    });
    if (accepted) UiUtils['submitUiMachineTask(Thrunnable)'](function () { run(low, high); });
}());
