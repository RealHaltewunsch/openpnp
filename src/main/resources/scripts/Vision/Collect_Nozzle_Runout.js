// Fixed XY/Z nozzle inspection sweep. Uses the OpenPnP machine task and motion planner.
(function () {
    'use strict';
    var File = Java.type('java.io.File');
    var Files = Java.type('java.nio.file.Files');
    var UTF8 = Java.type('java.nio.charset.StandardCharsets').UTF_8;
    var ImageIO = Java.type('javax.imageio.ImageIO');
    var UUID = Java.type('java.util.UUID');
    var Instant = Java.type('java.time.Instant');
    var Thread = Java.type('java.lang.Thread');
    var MM = Java.type('org.openpnp.model.LengthUnit').Millimeters;
    var AxesLocation = Java.type('org.openpnp.model.AxesLocation');
    var Axis = Java.type('org.openpnp.spi.Axis$Type');
    var ReferenceAxis = Java.type('org.openpnp.machine.reference.axis.ReferenceControllerAxis');
    var Suppress = Java.type('org.openpnp.spi.Locatable$LocationOption').SuppressDynamicCompensation;
    var Still = Java.type('org.openpnp.spi.MotionPlanner$CompletionType').WaitForStillstand;
    var Settle = Java.type('org.openpnp.spi.Camera$SettleOption').Settle;
    var Swing = Java.type('javax.swing.SwingUtilities');
    var Dialog = Java.type('javax.swing.JOptionPane');
    var ReferenceCamera = Java.type('org.openpnp.machine.reference.camera.ReferenceCamera');
    var SettlingCamera = Java.type('org.openpnp.machine.reference.camera.AbstractSettlingCamera');

    function requireThat(ok, message) { if (!ok) throw new Error(message); }
    function onUi(fn) { if (Swing.isEventDispatchThread()) fn(); else Swing.invokeAndWait(fn); }

    var offline = gui === null && typeof runoutTestInput !== 'undefined';
    requireThat(gui !== null || offline, 'Run this script from the OpenPnP Scripts menu.');
    var head = machine.getDefaultHead();
    var nozzles = ['N1', 'N2'].map(function (name) {
        var found = null;
        var tools = head.getNozzles().iterator();
        while (tools.hasNext()) {
            var tool = tools.next();
            if (String(tool.getName()) === name) {
                requireThat(found === null, 'Nozzle name is ambiguous: ' + name);
                found = tool;
            }
        }
        requireThat(found !== null, 'Nozzle not found on the default head: ' + name);
        return found;
    });
    var camera = Java.type('org.openpnp.util.VisionUtils').getBottomVisionCamera();
    var planner = machine.getMotionPlanner();

    function ready() {
        requireThat(machine.isEnabled() && machine.isHomed() && !Thread.currentThread().isInterrupted(),
            'Machine must be enabled and homed. Runout capture stopped.');
        var heads = machine.getHeads().iterator();
        while (heads.hasNext()) {
            var nozzles = heads.next().getNozzles().iterator();
            while (nozzles.hasNext()) requireThat(nozzles.next().getPart() === null, 'A nozzle holds a part.');
        }
    }

    requireThat(!machine.isBusy() || machine.isTask(Thread.currentThread()), 'Machine is busy.');
    ready();

    var input = offline ? String(runoutTestInput) : null;
    if (!offline) onUi(function () {
        input = Dialog.showInputDialog(gui, 'Runout capture: N1, then N2.\n'
            + 'Enter the tip label shared by both nozzles (e.g. N24 or bare).\n'
            + 'Focus is measured separately for each nozzle within Z = 1 to 10 mm.');
    });
    if (input === null) return;
    var tipLabel = String(input).trim();
    requireThat(tipLabel !== '', 'Enter the tip label.');
    var minZ = 1, maxZ = 10, fineStep = 0.25;

    function pose(location) {
        var p = location.convertToUnits(MM);
        return { x: p.getX(), y: p.getY(), z: p.getZ(), rotation: p.getRotation() };
    }
    function fromRaw(nozzle, raw, suppress) {
        var transformed = nozzle.toTransformed(raw);
        return suppress ? nozzle.toHeadMountableLocation(transformed, Suppress)
            : nozzle.toHeadMountableLocation(transformed);
    }
    function toRaw(nozzle, location) { return nozzle.toRaw(nozzle.toHeadLocation(location, Suppress)); }
    function axisValues(raw) {
        var values = {};
        var axes = raw.getAxes().iterator();
        while (axes.hasNext()) {
            var axis = axes.next();
            values[String(axis.getId())] = { name: String(axis.getName()), value: raw.getCoordinate(axis) };
        }
        return values;
    }
    function validate(nozzle, raw, description) {
        requireThat(planner.isValidLocation(nozzle, raw), 'Unreachable position: ' + description);
    }
    function move(nozzle, raw, speed) {
        ready();
        planner.moveTo(nozzle, raw, speed);
        nozzle.waitForCompletion(Still);
        ready();
        var actual = nozzle.getMappedAxes(machine);
        requireThat(raw.matches(actual), 'OpenPnP reports a different axis target. Capture stopped.');
        return actual;
    }

    function planSweep(nozzle) {
        var initial = nozzle.getMappedAxes(machine);
        var cAxis = initial.getAxis(Axis.Rotation);
        requireThat(cAxis instanceof ReferenceAxis && !cAxis.isWrapAroundRotation(),
            'A mapped controller C axis without wrap-around is required for a traceable full turn.');
        requireThat(initial.getAxis(Axis.X) !== null && initial.getAxis(Axis.Y) !== null
            && initial.getAxis(Axis.Z) !== null, 'Mapped X, Y and Z controller axes are required.');
        // Match OpenPnP calibration's [-180,180] fallback for a controller without articulation limits.
        // For limited controllers, derive the limits in the same uncompensated coordinate system as the sweep.
        var lo = -180, hi = 180;
        if (cAxis.isLimitRotation()) {
            var rawLo = cAxis.isSoftLimitLowEnabled() ? cAxis.getSoftLimitLow().convertToUnits(AxesLocation.getUnits()).getValue() : -180;
            var rawHi = cAxis.isSoftLimitHighEnabled() ? cAxis.getSoftLimitHigh().convertToUnits(AxesLocation.getUnits()).getValue() : 180;
            var angleLo = fromRaw(nozzle, initial.put(new AxesLocation(cAxis, rawLo)), true).getRotation();
            var angleHi = fromRaw(nozzle, initial.put(new AxesLocation(cAxis, rawHi)), true).getRotation();
            lo = Math.min(angleLo, angleHi);
            hi = Math.max(angleLo, angleHi);
        }
        requireThat(isFinite(lo) && isFinite(hi) && hi - lo >= 360,
            'Configured C range is shorter than 360 degrees. No motion started.');
        var start = (lo + hi) / 2 - 180;
        // Match nozzle calibration: use the common camera center, without a tool-specific camera offset.
        var base = camera.getLocation().convertToUnits(MM).derive(null, null, minZ, start);
        var planes = {};
        // Validate every possible final sweep as well as the focus probes before either nozzle moves.
        for (var z = minZ; z <= maxZ; z += fineStep) {
            var samples = [];
            var translation = null;
            for (var index = 0; index <= 12; index++) {
                var location = base.derive(null, null, z, start + 30 * index);
                var raw = toRaw(nozzle, location);
                validate(nozzle, raw, location);
                var xyz = raw.byType(Axis.X, Axis.Y, Axis.Z);
                if (translation === null) translation = xyz;
                requireThat(translation.matches(xyz),
                    'C changes the mapped X/Y/Z coordinates. A fixed-position sweep is unavailable.');
                samples.push({ location: location, raw: raw });
            }
            planes[z] = samples;
        }
        var safeZ = nozzle.getEffectiveSafeZ();
        requireThat(safeZ !== null, 'Selected nozzle has no configured Safe Z.');
        var safeLocation = base.derive(null, null, safeZ.convertToUnits(MM).getValue(), null);
        var safeRaw = toRaw(nozzle, safeLocation);
        validate(nozzle, safeRaw, 'camera approach and final retraction');
        var safeTools = head.getNozzles().iterator();
        while (safeTools.hasNext()) {
            var tool = safeTools.next();
            var safeAxes = tool.getMappedAxes(machine).put(safeRaw);
            var toolSafe = tool.toHeadMountableLocation(tool.toTransformed(safeAxes), Suppress);
            requireThat(tool.getEffectiveSafeZ() !== null && tool.isInSafeZZone(toolSafe.getLengthZ()),
                'Camera approach does not put ' + tool.getName() + ' in its Safe Z zone.');
        }

        return { nozzle: nozzle, start: start, planes: planes, safeRaw: safeRaw,
            rotationAxis: cAxis };
    }

    // Like OpenPnP autofocus, rank strong local edges near the image center.
    // Use the green channel and a fixed crop so changing Z does not change the sampled area.
    function focusScore(image) {
        var diameter = Math.floor(Math.min(image.getWidth(), image.getHeight()) * 0.44);
        requireThat(diameter >= 16, 'Camera image is too small for autofocus.');
        var side = diameter + 1;
        var pixels = image.getRGB(Math.floor((image.getWidth() - side) / 2),
            Math.floor((image.getHeight() - side) / 2), side, side, null, 0, side);
        var histogram = [];
        for (var bin = 0; bin <= 361; bin++) histogram.push(0);
        var radius = diameter / 2;
        for (var y = 0; y < diameter; y++) {
            for (var x = 0; x < diameter; x++) {
                if ((x - radius) * (x - radius) + (y - radius) * (y - radius) > radius * radius) continue;
                var i = y * side + x;
                var green = (pixels[i] >>> 8) & 255;
                var dx = green - ((pixels[i + 1] >>> 8) & 255);
                var dy = green - ((pixels[i + side] >>> 8) & 255);
                histogram[Math.round(Math.sqrt(dx * dx + dy * dy))]++;
            }
        }
        var rank = Math.max(12, Math.floor(Math.pow(diameter, 1.3) / 10));
        for (var edge = histogram.length - 1; edge >= 0; edge--) {
            rank -= histogram[edge];
            if (rank <= 0) return edge;
        }
        return 0;
    }

    function capture() {
        var image;
        try {
            camera.actuateLightBeforeCapture(null);
            image = camera.settleAndCapture(Settle);
        }
        finally { camera.actuateLightAfterCapture(); }
        ready();
        requireThat(image !== null, 'Bottom camera returned no image.');
        return image;
    }

    function findFocus(sweep, summary, speed) {
        var nozzle = sweep.nozzle;
        var scores = summary.focus_scores;
        var best = null, lowest = Infinity;
        function probe(z) {
            var target = sweep.planes[z][0].raw;
            move(nozzle, target, speed);
            var first = focusScore(capture());
            var second = focusScore(capture());
            requireThat(target.matches(nozzle.getMappedAxes(machine)), 'Axis position changed during autofocus.');
            var sample = { z_mm: z, score: (first + second) / 2, frame_scores: [first, second] };
            scores.push(sample);
            lowest = Math.min(lowest, sample.score);
            if (best === null || sample.score > best.score) best = sample;
        }
        for (var z = minZ; z <= maxZ; z++) probe(z);
        requireThat(best.score >= 8 && best.score - lowest >= best.score * 0.05,
            'No distinct focus peak for ' + nozzle.getName() + '. Check the camera image and lighting.');
        var coarseZ = best.z_mm;
        for (var fineZ = Math.max(minZ, coarseZ - 1); fineZ <= Math.min(maxZ, coarseZ + 1); fineZ += fineStep) {
            if (fineZ % 1 !== 0) probe(fineZ);
        }
        requireThat(!scores.some(function (sample) {
            return (sample.z_mm === minZ || sample.z_mm === maxZ) && sample.score >= best.score;
        }), 'Best focus for ' + nozzle.getName() + ' is at the search boundary. Verify the safe Z range before retrying.');
        return best.z_mm;
    }

    function run() {
        ready();
        var speed = Math.min(0.15, machine.getSpeed()) * head.getMaxPartSpeed();
        requireThat(speed > 0, 'Machine speed must be positive.');
        var sweeps = nozzles.map(planSweep);
        requireThat(!sweeps[0].rotationAxis.equals(sweeps[1].rotationAxis),
            'N1 and N2 must have separate mapped C axes.');
        var label = 'Confirm physical tip: ' + tipLabel + ' on both N1 and N2.\n'
            + 'Both nozzles must be free of parts. Check both tools and cables throughout the linked Z travel,\n'
            + 'the approach to the bottom camera, and the full forward and reverse C sweep.\n'
            + 'Autofocus scans absolute Z = 1 to 10 mm per nozzle. Confirm the full range is clear.\n' + sweeps.map(function (sweep) {
                return sweep.nozzle.getName() + ': C = ' + sweep.start + ' to ' + (sweep.start + 360) + ' degrees';
            }).join('; ') + '. Start 52 captures?';
        if (!offline) {
            var accepted = false;
            onUi(function () {
                accepted = Dialog.showConfirmDialog(gui, label, 'Nozzle runout capture',
                    Dialog.YES_NO_OPTION, Dialog.WARNING_MESSAGE) === Dialog.YES_OPTION;
            });
            if (!accepted) return;
        }
        ready();
        var id = String(UUID.randomUUID());
        var folder = new File(config.getConfigurationDirectory(), 'vision-data/runout-' + id);
        requireThat(folder.mkdirs(), 'Cannot create ' + folder);
        var cameraId = String(camera.getId());
        var parameters = { settle_option: 'Settle', light: 'configured camera default',
            motion_speed: speed, capture: 'full OpenPnP camera image, lossless PNG',
            dynamic_nozzle_compensation: 'suppressed', static_machine_transforms: 'applied',
            axis_linear_units: String(AxesLocation.getUnits()), step_deg: 30, repeats: 2,
            autofocus: { metric: 'central green-channel edge-strength quantile', min_z_mm: minZ,
                max_z_mm: maxZ, coarse_step_mm: 1, fine_step_mm: fineStep, frames_per_plane: 2 } };
        if (camera instanceof ReferenceCamera) {
            parameters.camera_rotation_deg = camera.getRotation();
            parameters.camera_flip_x = camera.isFlipX();
            parameters.camera_flip_y = camera.isFlipY();
        }
        if (camera instanceof SettlingCamera) {
            parameters.camera_settle_method = String(camera.getSettleMethod());
            parameters.camera_settle_ms = camera.getSettleTimeMs();
            parameters.camera_settle_timeout_ms = camera.getSettleTimeoutMs();
        }
        var session = { schema: 3, session_id: id, status: 'running', frames_written: 0,
            started_at_utc: String(Instant.now()), camera_id: cameraId, camera_name: String(camera.getName()),
            tip_label: tipLabel, state: tipLabel.toLowerCase() === 'bare' ? 'bare_nozzle' : 'empty_tip',
            label_source: 'operator', part_present: false, capture_parameters: parameters,
            nozzles: sweeps.map(function (sweep) {
                return { nozzle_id: String(sweep.nozzle.getId()), nozzle_name: String(sweep.nozzle.getName()),
                    focus_scores: [], start_deg: sweep.start, end_deg: sweep.start + 360,
                    frames_written: 0 };
            }) };
        var writer = Files.newBufferedWriter(new File(folder, 'frames.jsonl').toPath(), UTF8);
        function saveSession() {
            Files.writeString(new File(folder, 'session.json').toPath(), JSON.stringify(session, null, 2), UTF8);
        }
        try {
            saveSession();
            sweeps.forEach(function (sweep, index) {
                var nozzle = sweep.nozzle;
                var summary = session.nozzles[index];
                ready();
                head.moveToSafeZ(Math.min(0.15, machine.getSpeed()));
                nozzle.waitForCompletion(Still);
                var currentTools = head.getNozzles().iterator();
                while (currentTools.hasNext()) {
                    var currentTool = currentTools.next();
                    requireThat(currentTool.isInSafeZZone(currentTool.getLocation().getLengthZ()),
                        'Head did not reach Safe Z for ' + currentTool.getName());
                }
                move(nozzle, sweep.safeRaw, speed);
                var focusZ = findFocus(sweep, summary, speed);
                var samples = sweep.planes[focusZ];
                summary.focus_z_mm = focusZ;
                summary.fixed_pose_mm_deg = pose(samples[0].location);
                saveSession();
                for (var repetition = 1; repetition <= 2; repetition++) {
                    for (var step = 0; step < samples.length; step++) {
                        var sample = samples[repetition === 1 ? step : samples.length - 1 - step];
                        move(nozzle, sample.raw, speed);
                        var image = capture();
                        var actual = nozzle.getMappedAxes(machine);
                        requireThat(sample.raw.matches(actual), 'Axis position changed during capture.');
                        var size = [image.getWidth(), image.getHeight()];
                        if (!session.size_px) session.size_px = size;
                        requireThat(size[0] === session.size_px[0] && size[1] === session.size_px[1],
                            'Bottom camera resolution changed during capture.');
                        var name = ('0000' + (session.frames_written + 1)).slice(-4) + '.png';
                        requireThat(ImageIO.write(image, 'png', new File(folder, name)), 'Cannot write ' + name);
                        writer.write(JSON.stringify({
                            session_id: id, image: name, time_utc: String(Instant.now()), camera_id: cameraId,
                            nozzle_id: summary.nozzle_id, nozzle_name: summary.nozzle_name, tip_label: tipLabel,
                            state: session.state, part_present: false, repetition: repetition,
                            direction: repetition === 1 ? 'forward' : 'reverse', index_in_repetition: step,
                            returned_to_start: repetition === 2 && step === samples.length - 1,
                            size_px: size, focus_z_mm: focusZ,
                            commanded_mm_deg: pose(sample.location), reported_mm_deg: pose(fromRaw(nozzle, actual, true)),
                            reported_openpnp_tool_mm_deg: pose(fromRaw(nozzle, actual, false)),
                            commanded_axes: axisValues(sample.raw), reported_axes: axisValues(actual),
                            capture_parameters: parameters
                        }));
                        writer.newLine();
                        writer.flush();
                        session.frames_written++;
                        summary.frames_written++;
                    }
                }
                move(nozzle, sweep.safeRaw, speed);
                saveSession();
            });
            session.status = 'completed';
        }
        catch (error) {
            session.status = 'failed';
            session.error = String(error);
            throw new Error('Runout capture stopped after ' + session.frames_written + ' frames in ' + folder + '\n' + error);
        }
        finally {
            session.finished_at_utc = String(Instant.now());
            try { saveSession(); } finally { writer.close(); }
        }
        if (!offline) onUi(function () { Dialog.showMessageDialog(gui, '52 PNGs saved in:\n' + folder + '\n' + session.nozzles.map(function (nozzle) {
            return nozzle.nozzle_name + ': focus Z = ' + nozzle.focus_z_mm + ' mm';
        }).join('\n')); });
    }

    if (offline) run();
    else Java.type('org.openpnp.util.UiUtils')['submitUiMachineTask(Thrunnable)'](run);
}());
