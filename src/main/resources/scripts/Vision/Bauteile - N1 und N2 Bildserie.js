// Capture two held specimens of the same part with the configured Bottom camera.
(function () {
    'use strict';
    var Dialog = Java.type('javax.swing.JOptionPane');
    var Swing = Java.type('javax.swing.SwingUtilities');
    var Panel = Java.type('javax.swing.JPanel');
    var Label = Java.type('javax.swing.JLabel');
    var Field = Java.type('javax.swing.JTextField');
    var Choice = Java.type('javax.swing.JComboBox');
    var Grid = Java.type('java.awt.GridLayout');
    var File = Java.type('java.io.File');
    var Files = Java.type('java.nio.file.Files');
    var UTF8 = Java.type('java.nio.charset.StandardCharsets').UTF_8;
    var ImageIO = Java.type('javax.imageio.ImageIO');
    var UUID = Java.type('java.util.UUID');
    var Thread = Java.type('java.lang.Thread');
    var Part = Java.type('org.openpnp.model.Part');
    var PackageModel = Java.type('org.openpnp.model.Package');
    var Length = Java.type('org.openpnp.model.Length');
    var MM = Java.type('org.openpnp.model.LengthUnit').Millimeters;
    var ZAxis = Java.type('org.openpnp.spi.Axis$Type').Z;
    var Still = Java.type('org.openpnp.spi.MotionPlanner$CompletionType').WaitForStillstand;
    var AfterPick = Java.type('org.openpnp.spi.Nozzle$PartOnStep').AfterPick;
    var ReferenceCamera = Java.type('org.openpnp.machine.reference.camera.ReferenceCamera');
    var CaptureCamera = Java.type('org.openpnp.machine.reference.camera.OpenPnpCaptureCamera');
    var VisionUtils = Java.type('org.openpnp.util.VisionUtils');
    var ringSweep = typeof bottomRingSweep !== 'undefined' && Boolean(bottomRingSweep);
    var rotationSeries = typeof bottomRotationSeries !== 'undefined' && Boolean(bottomRotationSeries);
    var title = ringSweep ? 'Bottom · Ringlicht-Test' : rotationSeries
        ? 'SOIC-8 · Z/XY- und Drehserie' : 'Bauteile · N1 und N2 Bildserie';
    var offline = gui === null && typeof datumPairTestInput !== 'undefined';
    var xyGrid = [-2, -1, 0, 1, 2];
    var zOffsets = [-0.4, -0.2, 0, 0.2, 0.4];
    var rotationOffsets = [0, -30, -60, -90, 30, 60, 90, 0];


    function requireThat(ok, message) { if (!ok) throw new Error(message); }
    function onUi(fn) { if (Swing.isEventDispatchThread()) fn(); else Swing.invokeAndWait(fn); }
    function pose(loc) {
        var p = loc.convertToUnits(MM);
        return {x:p.getX(), y:p.getY(), z:p.getZ(), rotation:p.getRotation()};
    }
    function positive(value, description) {
        var n = Number(String(value).replace(',', '.'));
        requireThat(isFinite(n) && n > 0, description + ' eingeben (positiver Wert in mm).');
        return n;
    }
    function write(file, value) { Files.writeString(file.toPath(), JSON.stringify(value) + '\n', UTF8); }

    requireThat(gui !== null || offline, 'Dieses Skript aus dem OpenPnP-Skriptmenü starten.');
    requireThat(!machine.isBusy(), 'Die Maschine ist beschäftigt.');
    var head = machine.getDefaultHead();
    var camera = VisionUtils.getBottomVisionCamera();
    var planner = machine.getMotionPlanner();
    var sites = [
        {name:'primary', label:'Primär', surface:head.getCalibrationPrimaryFiducialLocation().convertToUnits(MM)},
        {name:'secondary', label:'Sekundär', surface:head.getCalibrationSecondaryFiducialLocation().convertToUnits(MM)}
    ];
    var nozzles = [];
    head.getNozzles().forEach(function (tool) {
        if (String(tool.getName()) === 'N1') nozzles[0] = tool;
        if (String(tool.getName()) === 'N2') nozzles[1] = tool;
    });
    requireThat(nozzles[0] && nozzles[1], 'N1 und N2 am Standardkopf erforderlich.');
    var input = offline ? datumPairTestInput : null;
    if (!offline && (ringSweep || rotationSeries)) onUi(function () {
        var choices = Java.to(['SOIC-8', 'SOIC-8-EP'], 'java.lang.Object[]');
        var variant = Dialog.showInputDialog(gui, 'Welcher SOIC-8-Typ liegt auf beiden Fiduzialen?',
            title, Dialog.QUESTION_MESSAGE, null, choices, choices[0]);
        if (variant === null) return;
        var heightInput = Dialog.showInputDialog(gui, 'Gemessene Bauhöhe in mm', '1,8');
        if (heightInput !== null) input = {variant:String(variant), soic:true, height:heightInput, size:'10'};
    });
    if (!offline && !ringSweep && !rotationSeries) onUi(function () {
        var form = new Panel(new Grid(0, 2, 4, 4));
        function add(label, component) {
            form.add(new Label(label));
            form.add(component);
        }
        var entries = ['SOIC-8 ohne Exposed Pad', 'SOIC-8 mit Exposed Pad', 'Freies Muster'];
        var parts = [];
        config.getParts().forEach(function (p) {
            if (p.getPackage() !== null) {
                parts.push(p);
                entries.push(String(p.getId()) + ' · ' + p.getPackage().getId());
            }
        });
        var choice = new Choice(Java.to(entries, 'java.lang.String[]'));
        var custom = new Field(14);
        var height = new Field(8);
        var size = new Field(8);
        add('Zwei Exemplare desselben Bauteils', choice);
        add('Bezeichnung für freies Muster', custom);
        add('Bauhöhe von Auflage bis Gehäuseoberseite (mm)', height);
        add('Diagonalmaß einschließlich Anschlüssen (mm)', size);
        nozzles.forEach(function (tool, i) {
            var tip = tool.getNozzleTip();
            add(tool.getName() + ' · ' + sites[i].label, new Label(tip === null ? 'kein Tip geladen' : tip.getName()));
        });
        function usePartDimensions() {
            var index = choice.getSelectedIndex();
            custom.setEnabled(index === 2);
            height.setText('');
            size.setText(index < 2 ? '10' : '');
            if (index >= 3) {
                var p = parts[index - 3];
                if (p.getHeight() !== null && p.getHeight().convertToUnits(MM).getValue() > 0) {
                    height.setText(String(p.getHeight().convertToUnits(MM).getValue()));
                }
                var f = p.getPackage().getFootprint();
                if (f !== null && f.getUnits() !== null) {
                    var bounds = f.getShape().getBounds2D();
                    var x = Math.max(Math.abs(bounds.getMinX()), Math.abs(bounds.getMaxX()));
                    var y = Math.max(Math.abs(bounds.getMinY()), Math.abs(bounds.getMaxY()));
                    var estimate = 2 * Math.sqrt(x * x + y * y);
                    if (estimate > 0) size.setText(String(new Length(estimate, f.getUnits()).convertToUnits(MM).getValue()));
                }
            }
        }
        choice.addActionListener(usePartDimensions);
        usePartDimensions();
        var answer = Dialog.showOptionDialog(gui, form, title, Dialog.DEFAULT_OPTION, Dialog.PLAIN_MESSAGE, null,
            Java.to(['Nur planen', 'Aufnahme vorbereiten', 'Abbrechen'], 'java.lang.Object[]'), 'Nur planen');
        if (answer !== 0 && answer !== 1) return;
        var index = choice.getSelectedIndex();
        var p = index >= 3 ? parts[index - 3] : null;
        input = {variant:index === 0 ? 'SOIC-8' : index === 1 ? 'SOIC-8-EP'
                : p === null ? String(custom.getText()).trim() : String(p.getId()),
            part:p, soic:index < 2, height:String(height.getText()), size:String(size.getText()), planOnly:answer === 0};
    });
    if (input === null) return;

    requireThat(camera !== null && camera.getDefaultZ() !== null, 'Bottom-Arbeitshöhe fehlt.');
    requireThat(input.variant && input.variant.length <= 128, 'Bezeichnung des Bauteils eingeben.');
    var height = positive(input.height, 'Gemessene Bauhöhe');
    var size = positive(input.size, 'Diagonalmaß');
    var throughDepth = input.part ? input.part.getThroughBoardDepth() : new Length(0, MM);
    var carriedHeight = height + throughDepth.convertToUnits(MM).getValue();
    var pixelScale = camera.getUnitsPerPixel().convertToUnits(MM);
    var minScale = Math.min(Math.abs(pixelScale.getX()), Math.abs(pixelScale.getY()));
    requireThat(isFinite(minScale) && minScale > 0, 'Initialer Bottom-Maßstab fehlt.');
    var halfImageMm = (Math.min(camera.getWidth(), camera.getHeight()) / 2 - 16) * minScale;
    requireThat(size / 2 + 0.5 < halfImageMm, 'Bauteil ist für diese Bottom-Auflösung zu groß.');
    var xyScale = Math.min(1, (halfImageMm - size / 2 - 0.5) / Math.sqrt(8));

    function valid(tool, location) {
        var p = pose(location);
        requireThat(isFinite(p.x) && isFinite(p.y) && isFinite(p.z) && isFinite(p.rotation)
            && planner.isValidLocation(tool, tool.toRaw(tool.toHeadLocation(location))),
            tool.getName() + ': Ziel außerhalb der Maschinenlimits: ' + location);
    }
    function offset(base, x, y, z) {
        return base.derive(base.getX() + x, base.getY() + y, base.getZ() + z, null);
    }
    function targets() {
        var workingZ = camera.getDefaultZ().convertToUnits(MM).getValue();
        var primary = camera instanceof ReferenceCamera ? camera.getCameraPrimaryZ() : null;
        var primaryZ = primary === null ? workingZ : primary.convertToUnits(MM).getValue();
        // The extra clearance was reserved for the Compact500 Bottom fixture with an SOIC-8.
        // Other cameras and packages keep the standard search envelope.
        var bottomFixture = String(camera.getId()) === 'CAM1614803235898';
        var bottomMin = bottomFixture && input.soic && height <= 1.8
            ? Math.min(workingZ - 1.4, primaryZ - 2.2) : workingZ - 1.4;
        var lower = bottomMin + height;
        var upper = workingZ + height + 1.4;
        var seed = Math.max(lower + 0.2, Math.min(upper - 0.2, primaryZ + height));
        var picks = [];
        var views = [];
        requireThat(sites[0].surface.getLinearDistanceTo(sites[1].surface) > 1, 'Die Datum-Positionen sind nicht getrennt.');
        nozzles.forEach(function (tool, i) {
            var surface = sites[i].surface;
            requireThat(surface.isInitialized() && isFinite(surface.getZ()), 'Datum-Position fehlt: ' + sites[i].label);
            var theta = tool.getLocation().getRotation();
            picks[i] = surface.derive(null, null, surface.getZ() + height, theta);
            views[i] = camera.getLocation(tool).convertToUnits(MM).derive(null, null, seed, theta);
            valid(tool, picks[i]);
            // Check the entire acquisition envelope before picking either part.
            var grid = ringSweep ? [0] : xyGrid;
            grid.forEach(function (x) { grid.forEach(function (y) {
                [lower, upper].forEach(function (z) {
                    var endpoint = views[i].derive(null, null, z, null);
                    valid(tool, offset(endpoint, x * xyScale, y * xyScale, 0));
                });
            }); });
            if (rotationSeries) rotationOffsets.forEach(function (angle) {
                [lower, upper].forEach(function (z) {
                    valid(tool, views[i].derive(null, null, z, theta + angle));
                });
            });
        });
        return {picks:picks, views:views, lower:lower, upper:upper};
    }

    function headXY(i, location) {
        var p = pose(nozzles[i].toHeadLocation(location));
        return [p.x, p.y];
    }
    function distance(a, b) {
        var dx = a[0] - b[0];
        var dy = a[1] - b[1];
        return Math.sqrt(dx * dx + dy * dy);
    }

    // For each raster traversal, choose the minimum XY cost order of the adjacent nozzle pairs.
    // The two states at each pair are the two possible last nozzles.
    function schedule(start, plan, levels) {
        var best = null;
        var drops = plan.picks.map(function (p, i) { return headXY(i, p); });
        [false, true].forEach(function (swap) {
            [xyGrid, xyGrid.slice().reverse()].forEach(function (rows) {
                [xyGrid, xyGrid.slice().reverse()].forEach(function (columns) {
                    var path = [];
                    rows.forEach(function (row, r) {
                        var stripe = r % 2 === 0 ? columns : columns.slice().reverse();
                        stripe.forEach(function (column, c) {
                            var x = (swap ? row : column) * xyScale;
                            var y = (swap ? column : row) * xyScale;
                            var ordered = (r * stripe.length + c) % 2 === 0 ? levels : levels.slice().reverse();
                            var xy = plan.views.map(function (v, i) { return headXY(i, offset(v, x, y, 0)); });
                            ordered.forEach(function (z) { path.push({x:x, y:y, z:z, xy:xy}); });
                        });
                    });
                    var states = [{xy:start, cost:0, prev:null}];
                    path.forEach(function (p) {
                        states = [0, 1].map(function (first) {
                            var second = 1 - first;
                            var chosen = null;
                            states.forEach(function (prev) {
                                var cost = prev.cost + distance(prev.xy, p.xy[first]) + distance(p.xy[first], p.xy[second]);
                                if (chosen === null || cost < chosen.cost) {
                                    chosen = {cost:cost, xy:p.xy[second], point:p, first:first, prev:prev};
                                }
                            });
                            return chosen;
                        });
                    });
                    states.forEach(function (last) {
                        [0, 1].forEach(function (firstDrop) {
                            var cost = last.cost + distance(last.xy, drops[firstDrop]) + distance(drops[0], drops[1]);
                            if (best === null || cost < best.cost) best = {cost:cost, last:last, firstDrop:firstDrop};
                        });
                    });
                });
            });
        });
        var visits = [];
        for (var entry = best.last; entry.prev !== null; entry = entry.prev) visits.push(entry);
        return {visits:visits.reverse(), cost:best.cost, firstDrop:best.firstDrop};
    }

    function coordinates(plan) {
        return plan.picks.map(function (loc, i) {
            var p = pose(loc);
            return sites[i].label + ' / ' + nozzles[i].getName() + ' · X ' + p.x.toFixed(3)
                + ' · Y ' + p.y.toFixed(3) + ' · Kontakt-Z ' + p.z.toFixed(3) + ' mm';
        }).concat(plan.views.map(function (v, i) {
            return 'Bottom / ' + nozzles[i].getName() + ' · Fokusstart Z ' + v.getZ().toFixed(3) + ' mm';
        })).join('\n');
    }
    var planned = targets();
    checkSharedClearance();
    var plannedRoute = ringSweep || rotationSeries ? null : schedule(headXY(1, planned.views[1]), planned, zOffsets);
    var plannedCount = ringSweep ? 16 : rotationSeries
        ? 2 * (xyGrid.length * xyGrid.length * zOffsets.length + rotationOffsets.length) : plannedRoute.visits.length * 2;
    var summary = coordinates(planned) + '\n\n' + (ringSweep
        ? '16 PNGs · N1 und N2, jeweils leer und mit Bauteil bei 25, 50, 75 und 100 % Ringlicht.'
        : rotationSeries ? plannedCount + ' Serienbilder + Fokusbilder bei der eingestellten Bottom-Beleuchtung.'
            + '\nJe Düse 5 × 5 XY-Positionen auf 5 Z-Ebenen, danach C 0°, ±30°, ±60°, ±90° und zurück auf 0°.'
        : plannedCount + ' Serienbilder + Fokusbilder'
            + '\nXY je Achse ±' + (2 * xyScale).toFixed(2) + ' mm · Z um den Fokus bis ±0,40 mm'
            + '\nBerechneter XY-Weg der Fotos und Rückgabe: ' + plannedRoute.cost.toFixed(1) + ' mm');
    if (input.planOnly) {
        if (!offline) onUi(function () { Dialog.showMessageDialog(gui, summary, title, Dialog.INFORMATION_MESSAGE); });
        return summary;
    }
    requireThat(!offline, 'Für die Aufnahme das OpenPnP-Skriptmenü verwenden.');

    function checkSharedClearance() {
        var ranges = nozzles.map(function (tool) {
            requireThat(tool.getAxisZ() !== null, tool.getName() + ': Z-Achse fehlt.');
            var axis = tool.getAxisZ().getCoordinateAxes(machine).getAxis(ZAxis);
            var zone = tool.getSafeZZone();
            requireThat(axis !== null && zone[0] !== null, tool.getName() + ': Safe-Z-Untergrenze fehlt.');
            function rawZ(z) {
                var location = tool.getLocation().convertToUnits(MM).derive(null, null, z, null);
                return tool.toRaw(tool.toHeadLocation(location)).getCoordinate(axis, MM);
            }
            var lower = zone[0].convertToUnits(MM).getValue() + carriedHeight;
            var upper = zone[1] === null ? Infinity : zone[1].convertToUnits(MM).getValue();
            requireThat(lower <= upper, tool.getName() + ': Safe-Z-Bereich ist für dieses Bauteil zu klein.');
            var lo = rawZ(lower);
            var hi = isFinite(upper) ? rawZ(upper) : (rawZ(lower + 1) > lo ? Infinity : -Infinity);
            return {axis:axis, lo:Math.min(lo, hi), hi:Math.max(lo, hi)};
        });
        if (ranges[0].axis.equals(ranges[1].axis)) {
            requireThat(Math.max(ranges[0].lo, ranges[1].lo) <= Math.min(ranges[0].hi, ranges[1].hi),
                'Für zwei gehaltene Bauteile gibt es keine gemeinsame Safe-Z-Position auf der gekoppelten Achse.');
        }
    }

    function checkCaptureReady(approvedParts) {
        requireThat(machine.isEnabled() && machine.isHomed(), 'Maschine muss vor dem Auflegen der Teile gehomt sein.');
        requireThat(ringSweep || rotationSeries || !(camera instanceof ReferenceCamera) || !camera.getAdvancedCalibration().isApplied(),
            'Bottom-Kamera: Unter Advanced Calibration den Haken bei Apply Calibration entfernen.');
        checkSharedClearance();
        var tips = nozzles.map(function (tool) {
            var tip = tool.getNozzleTip();
            requireThat(tip !== null, tool.getName() + ': passenden Tip montieren und in OpenPnP laden.');
            if (input.soic) requireThat(/^N14(?:[ _-]|$)/i.test(String(tip.getName())), tool.getName() + ': N14 laden.');
            if (input.part && !input.part.getPackage().getCompatibleNozzleTips().isEmpty()) {
                requireThat(input.part.getPackage().getCompatibleNozzleTips().contains(tip),
                    tool.getName() + ': der montierte Tip ist für das Package nicht freigegeben.');
            }
            return tip;
        });
        head.getNozzles().forEach(function (tool) {
            var part = tool.getPart();
            requireThat(part === null || approvedParts.some(function (entry) {
                return tool.equals(entry.tool) && part.equals(entry.part);
            }), tool.getName() + ': OpenPnP führt ein gehaltenes Bauteil'
                + (part === null ? '.' : ' (' + part.getId() + '). Bitte zuerst ablegen.'));
            requireThat(tool.getSafeZ() !== null, tool.getName() + ': Safe-Z-Untergrenze fehlt.');
        });
        return tips;
    }

    function cameraSetup() {
        var workingZ = camera.getDefaultZ();
        var settings = { camera_id: String(camera.getId()), camera_name: String(camera.getName()),
            size_px: [camera.getWidth(), camera.getHeight()], position_mm_deg: pose(camera.getLocation()),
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

    var pending = [];
    nozzles.forEach(function (tool) {
        var part = tool.getPart();
        if (part !== null && tool.getPartsFeeder() === null
            && /^(SOIC-8(?:-EP)?-capture$|vision-capture:)/.test(String(part.getId()))) {
            pending.push({tool:tool, part:part});
        }
    });
    var approvedTips = checkCaptureReady(pending);
    if (pending.length > 0) {
        var reset = false;
        onUi(function () {
            var labels = pending.map(function (entry) { return entry.tool.getName() + ' (' + entry.part.getId() + ')'; });
            reset = Dialog.showOptionDialog(gui, 'OpenPnP meldet alte Aufnahme-Picks auf ' + labels.join(', ') + '.'
                + '\nTip(s) montiert lassen. Falls noch ein Teil daran hängt, erst manuell ablegen.'
                + '\nNur bei sichtbar leeren Tips bestätigen. Das Skript löst dann das Vakuum vor dem Lauf am aktuellen Ort.',
                title, Dialog.DEFAULT_OPTION, Dialog.WARNING_MESSAGE, null,
                Java.to(['Tips sind leer', 'Abbrechen'], 'java.lang.Object[]'), 'Abbrechen') === 0;
        });
        if (!reset) return;
    }
    var confirmed = false;
    onUi(function () {
        confirmed = Dialog.showConfirmDialog(gui, summary
            + '\n\nBeide Teile sind mittig und stehen stabil. Kontakt-Z und Freiraum für beide gekoppelten Düsen'
            + '\nmit gehaltenem Bauteil sind geprüft, auch neben der Bottom-Kamera.'
            + (ringSweep || rotationSeries ? '\nTop-Ringlicht ausschalten. Jedes Teil wird einzeln aufgenommen und an seinem Fiduzial zurückgelegt.'
                : '\nBeide Teile bleiben bis zur Rückgabe an ihren Fiduzialen an den Düsen.'),
            title, Dialog.OK_CANCEL_OPTION) === Dialog.OK_OPTION;
    });
    if (!confirmed) return;

    function bottomRing() {
        var light = camera.getLightActuator();
        requireThat(light !== null && String(light.getId()) === 'ACTCompact500BottomRing',
            'Der Compact500 Bottom-Ringlichtaktor fehlt.');
        var driver = light.getDriver();
        var Driver = Java.type('org.openpnp.machine.reference.driver.GcodeDriver');
        requireThat(driver instanceof Driver, 'Bottom-Ringlicht braucht den konfigurierten GcodeDriver.');
        var type = Java.type('org.openpnp.machine.reference.driver.GcodeDriver$CommandType').ACTUATE_BOOLEAN_COMMAND;
        var command = driver.getCommand(light, type);
        var original = command === null ? '' : String(command);
        var on = /\{True:(M150[ \t]+S0[ \t][^{}]+)\}/g;
        var match = on.exec(original);
        var power = /(^|[ \t])P(?:[1-9][0-9]?|1[0-9]{2}|2[0-4][0-9]|25[0-5])(?=[ \t]|$)/;
        requireThat(match && on.exec(original) === null && power.test(match[1]) && /\{False:M150[ \t]+S0[ \t]+P0\}/.test(original),
            'Bottom-Ringlicht: erwartet wird eine M150-S0-Ein/Aus-Konfiguration mit PWM-Wert und P0 zum Ausschalten.');
        return {light:light, driver:driver, type:type, original:original, state:light.isActuated(),
            profiles:[25, 50, 75, 100].map(function (percent) {
                var pwm = Math.round(255 * percent / 100);
                var gcode = match[1].replace(power, '$1P' + pwm);
                return {percent:percent, pwm:pwm, gcode:gcode,
                    command:original.replace(match[0], '{True:' + gcode + '}')};
            })};
    }

    function sharpness(frame) {
        // Score fine edges within the centered component, away from the head and the ring light.
        var cx = Math.floor(frame.getWidth() / 2);
        var cy = Math.floor(frame.getHeight() / 2);
        var radius = Math.max(12, Math.ceil(size / (2 * minScale)));
        radius = Math.min(radius, cx - 2, cy - 2);
        var width = radius * 2;
        var rgb = frame.getRGB(cx - radius, cy - radius, width, width, null, 0, width);
        function luminance(value) { return (value >> 16 & 255) * 0.299 + (value >> 8 & 255) * 0.587 + (value & 255) * 0.114; }
        var sum = 0;
        var count = 0;
        for (var y = 1; y < width - 1; y += 3) {
            for (var x = 1; x < width - 1; x += 3) {
                var i = y * width + x;
                var center = luminance(rgb[i]);
                var laplace = 4 * center - luminance(rgb[i - 1]) - luminance(rgb[i + 1])
                    - luminance(rgb[i - width]) - luminance(rgb[i + width]);
                sum += laplace * laplace;
                count++;
            }
        }
        return sum / count;
    }

    function selectFocus(seed, lower, upper, measure) {
        var low = Math.max(lower, seed - 0.4);
        var high = Math.min(upper, seed + 0.4);
        var step = 0.2;
        var epsilon = 0.0001;
        var best = measure(low);
        function sample(z) {
            var point = measure(z);
            if (point.score > best.score) best = point;
        }
        for (var z = low + step; z < high - epsilon; z += step) sample(z);
        sample(high);
        while (Math.abs(best.z - low) < epsilon && low > lower + epsilon) {
            low = Math.max(lower, low - step);
            sample(low);
        }
        while (Math.abs(best.z - high) < epsilon && high < upper - epsilon) {
            high = Math.min(upper, high + step);
            sample(high);
        }
        var accepted = best.score > 0 && best.z > low + epsilon && best.z < high - epsilon;
        if (accepted) {
            var coarse = best.z;
            if (coarse - 0.1 > low + epsilon) sample(coarse - 0.1);
            if (coarse + 0.1 < high - epsilon) sample(coarse + 0.1);
        }
        return {low:low, high:high, best:best, accepted:accepted};
    }

    function run() {
        var tips = checkCaptureReady(pending);
        requireThat(tips.every(function (t, i) { return t.equals(approvedTips[i]); }), 'Düsentip wurde seit der Bestätigung geändert.');
        var plan = targets();
        requireThat(coordinates(plan) === coordinates(planned), 'Maschinenkonfiguration wurde seit der Bestätigung verändert.');
        pending.forEach(function (entry) {
            var current = entry.tool.getPart();
            if (current !== null && current.equals(entry.part)) entry.tool.place();
        });
        checkCaptureReady([]);
        var part = new Part('vision-capture:' + input.variant);
        part.setHeight(new Length(height, MM));
        if (input.part) {
            part.setThroughBoardDepth(throughDepth);
            part.setPackage(input.part.getPackage());
        } else {
            var footprint = new PackageModel(input.variant);
            tips.forEach(function (tip) { footprint.addCompatibleNozzleTip(tip); });
            part.setPackage(footprint);
        }
        var ring = ringSweep || rotationSeries ? bottomRing() : null;
        var series = (ringSweep ? 'bottom-ring-light-' : rotationSeries ? input.variant.toLowerCase() + '-rotation-'
            : input.soic ? 'soic8-' : 'part-') + String(UUID.randomUUID());
        var root = new File(config.getConfigurationDirectory(), 'vision-data/' + series);
        requireThat(root.mkdirs(), 'Serienordner konnte nicht erstellt werden.');
        var speed = Math.min(0.15, machine.getSpeed());
        var settings = cameraSetup();
        if (rotationSeries) settings.bottom_ring_command = ring.original;
        if ((ringSweep || rotationSeries) && camera instanceof CaptureCamera) {
            ['WhiteBalance', 'Brightness', 'Contrast', 'Saturation', 'Gamma', 'BackLightCompensation'].forEach(function (name) {
                var holder = camera['get' + name]();
                settings[name] = {value:holder.getValue(), auto:holder.isAuto()};
            });
        }
        write(new File(root, 'camera-setup.json'), settings);
        var records = nozzles.map(function (tool, i) {
            var pickId = String(UUID.randomUUID());
            var folder = new File(root, 'held-' + pickId);
            requireThat(folder.mkdir(), 'Aufnahmeordner konnte nicht erstellt werden.');
            return {folder:folder, id:pickId, count:0};
        });
        var focus = [];
        var focusReports = [];
        var sequence = 0;
        var lastPosition = null;

        function lift() {
            head.moveToSafeZ(speed);
            nozzles[0].waitForCompletion(Still);
            nozzles.forEach(function (tool) {
                var minimum = tool.getSafeZ().convertToUnits(MM).getValue()
                    + (tool.getPart() === null ? 0 : carriedHeight);
                var current = tool.getLocation().convertToUnits(MM);
                if (current.getZ() < minimum - 0.0001) {
                    var safe = current.derive(null, null, minimum, null);
                    valid(tool, safe);
                    tool.moveTo(safe, speed);
                    tool.waitForCompletion(Still);
                }
            });
            head.getNozzles().forEach(function (tool) {
                var current = tool.getLocation().getLengthZ().convertToUnits(MM).getValue();
                var held = tool.getPart() === null ? 0 : carriedHeight;
                var underside = new Length(current - held, MM);
                requireThat(tool.isInSafeZZone(new Length(current, MM)) && tool.isInSafeZZone(underside),
                    tool.getName() + ': Düse und Bauteilunterseite müssen vor XY-Fahrten in Safe Z liegen.');
            });
            lastPosition = null;
        }
        function travel(i, location) {
            var tool = nozzles[i];
            valid(tool, location);
            var xy = headXY(i, location);
            if (lastPosition === null || lastPosition.nozzle !== i || distance(lastPosition.xy, xy) > 0.0001) {
                lift();
                var safeXY = location.derive(null, null, tool.getLocation().convertToUnits(MM).getZ(), null);
                valid(tool, safeXY);
                tool.moveTo(safeXY, speed);
                tool.waitForCompletion(Still);
            }
            tool.moveTo(location, speed);
            tool.waitForCompletion(Still);
            lastPosition = {nozzle:i, xy:xy};
        }
        function capture(manualLight) {
            var frame = manualLight ? camera.settleAndCapture() : camera.lightSettleAndCapture();
            requireThat(frame !== null && settings.size_px[0] === frame.getWidth()
                && settings.size_px[1] === frame.getHeight(), 'Bottom-Bild fehlt oder Bildgröße hat sich geändert.');
            return frame;
        }
        function checkVacuum(i) {
            var tool = nozzles[i];
            if (tool.isPartOnEnabled(AfterPick)) requireThat(tool.isPartOn(), tool.getName() + ': Bauteil fehlt laut Vakuumprüfung.');
        }
        function pickWithRetry(i) {
            var tool = nozzles[i];
            var target = plan.picks[i];
            var sensed = tool.isPartOnEnabled(AfterPick);
            for (var attempt = 1; attempt <= 2; attempt++) {
                travel(i, target);
                tool.pick(part, null);
                records[i].pickAttempts = attempt;
                var sealed = !sensed || tool.isPartOn();
                for (var sample = 0; !sealed && sample < 5; sample++) {
                    Thread.sleep(150);
                    sealed = tool.isPartOn();
                }
                if (sealed) {
                    lift();
                    if (!sensed || tool.isPartOn()) return true;
                    // This is still above the original pick. Re-seat at the same Z before releasing.
                    travel(i, target);
                }
                tool.place();
                lift();
            }
            return false;
        }
        function save(frame, i, location, stage, offsets, score, lighting, empty) {
            var tool = nozzles[i];
            var rec = records[i];
            var name = lighting ? (empty ? 'leer-' : 'soic8-') + lighting.percent + '.png'
                : ('00000' + (rec.count + 1)).slice(-6) + '.png';
            requireThat(ImageIO.write(frame, 'png', new File(rec.folder, name)), 'PNG konnte nicht gespeichert werden.');
            var row = {image:name, session_id:series, pick_id:rec.id, capture_index:++sequence,
                time_utc:String(java.time.Instant.now()), state:empty ? 'empty_tip' : 'held_part', part_present:!empty,
                part_id:empty ? null : input.variant, part_family:empty || !input.soic ? null : 'SOIC-8',
                part_variant:empty ? null : input.variant,
                package_id:input.part ? String(input.part.getPackage().getId()) : null,
                specimen_id:series + '-' + sites[i].name, tip_label:String(tips[i].getName()),
                datum_site:sites[i].name, datum_surface_mm:pose(sites[i].surface), commanded_pick_mm_deg:pose(plan.picks[i]),
                nozzle_id:String(tool.getId()), nozzle_name:String(tool.getName()), reported_tip_id:String(tips[i].getId()),
                commanded_mm_deg:pose(location), reported_mm_deg:pose(tool.getLocation()),
                stage:stage, offsets_mm:offsets, sharpness:score, camera_id:settings.camera_id,
                size_px:settings.size_px, pose_annotation:null, requires_visual_review:true};
            if (lighting) {
                row.ring_percent = lighting.percent;
                row.ring_pwm = lighting.pwm;
                row.ring_gcode = lighting.gcode;
            }
            Files.writeString(new File(rec.folder, 'frames.jsonl').toPath(), JSON.stringify(row) + '\n', UTF8,
                Java.type('java.nio.file.StandardOpenOption').CREATE, Java.type('java.nio.file.StandardOpenOption').APPEND);
            rec.count++;
        }
        function findFocus(i) {
            var base = plan.views[i];
            var result = selectFocus(base.getZ(), plan.lower, plan.upper, function (z) {
                var location = base.derive(null, null, z, null);
                travel(i, location);
                var frame = capture(ringSweep);
                var score = sharpness(frame);
                if (!ringSweep) save(frame, i, location, 'focus',
                    {x:0, y:0, z:z - base.getZ(), z_reference:'nominal'}, score);
                return {z:z, score:score, frame:frame};
            });
            focusReports[i] = {min_z_mm:result.low, max_z_mm:result.high,
                peak_z_mm:result.best.z, peak_score:result.best.score, accepted:result.accepted};
            if (!result.accepted) return null;
            focus[i] = result.best.z;
            return result.best.frame;
        }
        function returnParts(first) {
            [first, 1 - first].forEach(function (i) {
                travel(i, plan.picks[i]);
                nozzles[i].place();
                lift();
            });
        }
        function review(i, frame) {
            var ok = false;
            onUi(function () {
                if (frame === null) {
                    var report = focusReports[i];
                    Dialog.showMessageDialog(gui, nozzles[i].getName()
                        + ': kein Fokusmaximum innerhalb des geprüften Bereichs.\n'
                        + 'Geprüft Z ' + report.min_z_mm.toFixed(2) + ' bis ' + report.max_z_mm.toFixed(2)
                        + ' mm. Bester Messpunkt Z ' + report.peak_z_mm.toFixed(2)
                        + ' mm.\n' + (ringSweep || rotationSeries ? 'Das gehaltene Teil wird zurückgelegt.' : 'Beide Teile werden zurückgelegt.'),
                        title, Dialog.WARNING_MESSAGE);
                    return;
                }
                gui.getCameraViews().ensureCameraVisible(camera);
                gui.getCameraViews().getCameraView(camera).showFilteredImage(frame, nozzles[i].getName() + ' · Fokus', 60000);
                ok = Dialog.showConfirmDialog(gui, nozzles[i].getName() + ' · Fokus-Z ' + focus[i].toFixed(3)
                    + ' mm\nIst das gehaltene Teil scharf und vollständig sichtbar?',
                    title, Dialog.YES_NO_OPTION) === Dialog.YES_OPTION;
            });
            return ok;
        }
        function setRing(profile) {
            requireThat(machine.isEnabled() && machine.isHomed(), 'Maschine angehalten.');
            ring.driver.setCommand(ring.light, ring.type, profile.command);
            ring.light.actuate(true);
            Thread.sleep(500);
        }
        function returnOne(i) {
            if (part.equals(nozzles[i].getPart())) {
                travel(i, plan.picks[i]);
                nozzles[i].place();
                lift();
            }
        }
        function captureLighting(i, location, empty) {
            travel(i, location);
            ring.profiles.forEach(function (profile) {
                if (!empty) checkVacuum(i);
                setRing(profile);
                var image = capture(true);
                save(image, i, location, 'ring-light', {x:0, y:0, z:0, z_reference:'focus'},
                    sharpness(image), profile, empty);
            });
        }
        function sweepOne(i) {
            requireThat(pickWithRetry(i), nozzles[i].getName() + ': Vakuumprüfung nach zwei Pickversuchen fehlgeschlagen.');
            setRing(ring.profiles[3]);
            if (!review(i, findFocus(i))) return false;
            var location = plan.views[i].derive(null, null, focus[i], null);
            captureLighting(i, location, false);
            returnOne(i);
            captureLighting(i, location, true);
            return true;
        }
        function captureRotations(i) {
            requireThat(pickWithRetry(i), nozzles[i].getName() + ': Vakuumprüfung nach zwei Pickversuchen fehlgeschlagen.');
            if (!review(i, findFocus(i))) return false;
            var base = plan.views[i].derive(null, null, focus[i], null);
            var halfStack = Math.min(0.4, focus[i] - plan.lower, plan.upper - focus[i]);
            xyGrid.forEach(function (x, row) {
                var columns = row % 2 === 0 ? xyGrid : xyGrid.slice().reverse();
                columns.forEach(function (y, column) {
                    var heights = (row + column) % 2 === 0 ? zOffsets : zOffsets.slice().reverse();
                    heights.forEach(function (z) {
                        var deltaZ = z * halfStack / 0.4;
                        var location = offset(base, x * xyScale, y * xyScale, deltaZ);
                        travel(i, location);
                        var frame = capture();
                        save(frame, i, location, 'series', {x:x * xyScale, y:y * xyScale, z:deltaZ,
                            z_reference:'focus'}, sharpness(frame));
                    });
                    checkVacuum(i);
                });
            });
            rotationOffsets.forEach(function (angle) {
                // Lift before changing C even when the camera XY position does not change.
                lift();
                var location = base.derive(null, null, null, base.getRotation() + angle);
                travel(i, location);
                var reported = nozzles[i].getLocation().getRotation();
                var error = reported - location.getRotation();
                error -= 360 * Math.round(error / 360);
                requireThat(Math.abs(error) <= 1, nozzles[i].getName() + ': C-Ziel wurde nicht erreicht.');
                checkVacuum(i);
                var frame = capture();
                save(frame, i, location, 'rotation', {x:0, y:0, z:0, z_reference:'focus',
                    rotation_deg:angle}, sharpness(frame));
            });
            returnOne(i);
            return true;
        }
        function captureSeries() {
            requireThat(pickWithRetry(0), 'N1: Vakuumprüfung nach zwei Pickversuchen fehlgeschlagen.');
            if (!pickWithRetry(1)) {
                travel(0, plan.picks[0]);
                nozzles[0].place();
                lift();
                throw new Error('N2: Vakuumprüfung nach zwei Pickversuchen fehlgeschlagen. N1 wurde zurückgelegt.');
            }
            if (review(0, findFocus(0)) && review(1, findFocus(1))) {
                var halfStack = Math.min(0.4, focus[0] - plan.lower, focus[1] - plan.lower,
                    plan.upper - focus[0], plan.upper - focus[1]);
                var levels = zOffsets.map(function (z) { return z * halfStack / 0.4; });
                var route = schedule(headXY(1, nozzles[1].getLocation()), plan, levels);
                route.visits.forEach(function (visit) {
                    [visit.first, 1 - visit.first].forEach(function (i) {
                        var p = visit.point;
                        var base = plan.views[i].derive(null, null, focus[i], null);
                        var location = offset(base, p.x, p.y, p.z);
                        travel(i, location);
                        var frame = capture();
                        save(frame, i, location, 'series', {x:p.x, y:p.y, z:p.z, z_reference:'focus'}, sharpness(frame));
                    });
                });
                checkVacuum(0);
                checkVacuum(1);
                returnParts(route.firstDrop);
                return 'completed';
            } else {
                returnParts(1);
                return 'rejected';
            }
        }
        var status = 'interrupted';
        try {
            if (ringSweep || rotationSeries) {
                var captureOne = ringSweep ? sweepOne : captureRotations;
                status = captureOne(0) && captureOne(1) ? 'completed' : 'rejected';
            } else {
                status = captureSeries();
            }
        } finally {
            try {
                try {
                    if (ringSweep) {
                        ring.driver.setCommand(ring.light, ring.type, ring.original);
                        if (machine.isEnabled()) {
                            ring.light.actuate(java.lang.Boolean.TRUE.equals(ring.state));
                        }
                    }
                } finally {
                    if (machine.isEnabled() && machine.isHomed()) {
                        if (ringSweep || rotationSeries) {
                            returnOne(0);
                            returnOne(1);
                        }
                        lift();
                    }
                }
            } finally {
                records.forEach(function (rec, i) {
                    write(new File(rec.folder, 'session.json'), {schema:1, status:status, label_source:'operator',
                        session_id:series, pick_id:rec.id, frames_written:rec.count,
                        nozzle_id:String(nozzles[i].getId()), part_id:input.variant, pick_attempts:rec.pickAttempts || 0,
                        focus_z_mm:focus[i], focus_search:focusReports[i], camera_setup:settings});
                });
            }
        }
        if (status === 'completed') onUi(function () {
            Dialog.showMessageDialog(gui, plannedCount + (ringSweep ? ' Ringlichtbilder' : ' Serienbilder plus Fokusbilder')
                + ' gespeichert.\n' + root,
                title, Dialog.INFORMATION_MESSAGE);
        });
    }
    Java.type('org.openpnp.util.UiUtils')['submitUiMachineTask(Thrunnable)'](run);
}());
