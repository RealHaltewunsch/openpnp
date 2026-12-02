package org.openpnp.scripting;

import static org.junit.jupiter.api.Assertions.*;

import java.awt.image.BufferedImage;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import javax.imageio.ImageIO;
import javax.script.ScriptException;

import org.junit.jupiter.api.Test;
import org.openjdk.nashorn.api.scripting.NashornScriptEngineFactory;
import org.openpnp.machine.reference.ReferenceMachine;
import org.openpnp.machine.reference.ReferenceNozzle;
import org.openpnp.machine.reference.ReferenceNozzleTipCalibration;
import org.openpnp.machine.reference.axis.ReferenceControllerAxis;
import org.openpnp.machine.reference.axis.ReferenceMappedAxis;
import org.openpnp.machine.reference.camera.BottomCameraCalibration;
import org.openpnp.machine.reference.camera.SimulatedUpCamera;
import org.openpnp.machine.reference.driver.NullDriver;
import org.openpnp.model.Configuration;
import org.openpnp.model.Length;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.spi.Axis;
import org.openpnp.spi.Camera;
import org.openpnp.spi.Locatable.LocationOption;
import org.openpnp.util.VisionUtils;

import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

class NozzleRunoutCaptureScriptTest {
    @Test
    void preflightsLimitsAndCapturesUncompensatedSweepAndReturn() throws Exception {
        Path home = Files.createTempDirectory("nozzle-runout-test-");
        Configuration.initialize(home.toFile());
        Configuration.get().load();
        var machine = (ReferenceMachine) Configuration.get().getMachine();
        var nozzle = (ReferenceNozzle) machine.getDefaultHead().getDefaultNozzle();

        ((NullDriver) machine.getDefaultDriver()).setFeedRateMmPerMinute(0);
        for (var axis : machine.getAxes()) {
            if (axis instanceof ReferenceControllerAxis) {
                var controller = (ReferenceControllerAxis) axis;
                controller.setFeedratePerSecond(mm(1000000));
                controller.setAccelerationPerSecond2(mm(2000000));
                controller.setJerkPerSecond3(mm(0));
            }
        }
        try {
            machine.setEnabled(true);
            machine.home();
            var z = (ReferenceControllerAxis) nozzle.getMappedAxes(machine).getAxis(Axis.Type.Z);
            var focusCamera = new FocusTestCamera(z);
            focusCamera.setLooking(Camera.Looking.Up);
            machine.removeCamera(VisionUtils.getBottomVisionCamera());
            machine.addCamera(focusCamera);
            z.setSafeZoneLowEnabled(true);
            z.setSafeZoneHighEnabled(true);
            z.setSafeZoneLow(mm(28));
            z.setSafeZoneHigh(mm(32));
            var mirroredZ = new ReferenceMappedAxis();
            mirroredZ.setType(Axis.Type.Z);
            mirroredZ.setInputAxis(z);
            mirroredZ.setMapOutput0(mm(60));
            mirroredZ.setMapOutput1(mm(59));
            machine.addAxis(mirroredZ);
            var other = new ReferenceNozzle();
            other.setName("N2");
            other.setAxisX(nozzle.getAxisX());
            other.setAxisY(nozzle.getAxisY());
            other.setAxisZ(mirroredZ);
            nozzle.getHead().addNozzle(other);
            var c = (ReferenceControllerAxis) nozzle.getMappedAxes(machine).getAxis(Axis.Type.Rotation);
            c.setLimitRotation(true);
            c.setSoftLimitLowEnabled(true);
            c.setSoftLimitHighEnabled(true);
            c.setSoftLimitLow(mm(-200));
            c.setSoftLimitHigh(mm(200));
            var otherC = new ReferenceControllerAxis();
            otherC.setName("C2");
            otherC.setType(Axis.Type.Rotation);
            otherC.setDriver(machine.getDefaultDriver());
            otherC.setLetter("B");
            otherC.setFeedratePerSecond(mm(1000000));
            otherC.setAccelerationPerSecond2(mm(2000000));
            otherC.setJerkPerSecond3(mm(0));
            otherC.setLimitRotation(true);
            otherC.setSoftLimitLowEnabled(true);
            otherC.setSoftLimitHighEnabled(true);
            otherC.setSoftLimitLow(mm(-90));
            otherC.setSoftLimitHigh(mm(90));
            machine.addAxis(otherC);
            other.setAxisRotation(otherC);
            var engine = new NashornScriptEngineFactory().getScriptEngine();
            engine.put("config", Configuration.get());
            engine.put("machine", machine);
            engine.put("gui", null);
            engine.put("runoutTestInput", "N24");
            var before = nozzle.getMappedAxes(machine);
            assertThrows(ScriptException.class, () -> machine.execute(() -> {
                eval(engine);
                return null;
            }));
            assertTrue(before.matches(nozzle.getMappedAxes(machine)));
            assertFalse(Files.exists(home.resolve("vision-data")));

            otherC.setSoftLimitLow(mm(-200));
            otherC.setSoftLimitHigh(mm(200));
            installTestCompensation(nozzle);
            nozzle.setRotationModeOffset(12.0);
            machine.execute(() -> {
                eval(engine);
                return null;
            });
            assertEquals(12.0, nozzle.getRotationModeOffset().doubleValue());
            Path output;
            try (var sessions = Files.list(home.resolve("vision-data"))) {
                output = sessions.findFirst().orElseThrow();
            }
            JsonObject session = json(Files.readString(output.resolve("session.json")));
            assertEquals("completed", session.get("status").getAsString());
            assertEquals(52, session.get("frames_written").getAsInt());
            var summaries = session.getAsJsonArray("nozzles");
            assertEquals(2, summaries.size());
            assertEquals(26, summaries.get(0).getAsJsonObject().get("frames_written").getAsInt());
            assertEquals(26, summaries.get(1).getAsJsonObject().get("frames_written").getAsInt());
            List<String> frames = Files.readAllLines(output.resolve("frames.jsonl"));
            assertEquals(52, frames.size());
            for (int group = 0; group < 2; group++) {
                double expectedFocus = group == 0 ? 5.25 : 7.5;
                JsonObject summary = summaries.get(group).getAsJsonObject();
                assertEquals(expectedFocus, summary.get("focus_z_mm").getAsDouble(), 0.001);
                assertEquals(16, summary.getAsJsonArray("focus_scores").size());
                JsonObject first = json(frames.get(group * 26));
                JsonObject origin = first.getAsJsonObject("reported_mm_deg");
                double firstX = origin.get("x").getAsDouble();
                double firstY = origin.get("y").getAsDouble();
                for (int i = 0; i < 26; i++) {
                    JsonObject frame = json(frames.get(group * 26 + i));
                    JsonObject pose = frame.getAsJsonObject("reported_mm_deg");
                    assertEquals(i < 13 ? -180 + 30 * i : 180 - 30 * (i - 13), pose.get("rotation").getAsDouble(), 0.001);
                    assertEquals(firstX, pose.get("x").getAsDouble(), 0.001);
                    assertEquals(firstY, pose.get("y").getAsDouble(), 0.001);
                    assertEquals(expectedFocus, pose.get("z").getAsDouble(), 0.001);
                    assertEquals(group == 0 ? "N1" : "N2", frame.get("nozzle_name").getAsString());
                    assertEquals("N24", frame.get("tip_label").getAsString());
                    assertEquals(i < 13 ? 1 : 2, frame.get("repetition").getAsInt());
                }
                if (group == 0) {
                    assertNotEquals(firstX, first.getAsJsonObject("reported_openpnp_tool_mm_deg").get("x").getAsDouble());
                }
                JsonObject last = json(frames.get(group * 26 + 25));
                assertTrue(last.get("returned_to_start").getAsBoolean());
                assertEquals(first.get("reported_axes"), last.get("reported_axes"));
            }
            assertNotNull(ImageIO.read(output.resolve("0001.png").toFile()));
            assertTrue(nozzle.isInSafeZZone(nozzle.getLocation().getLengthZ()));
            assertTrue(other.isInSafeZZone(other.getLocation().getLengthZ()));

            // Exercise the same Java entry points used by the calibration wizard and normal tip calibration.
            var calibration = nozzle.getCalibrationNozzleTip().getCalibration();
            var oldOffset = calibration.getCalibratedOffset(nozzle, 0);
            calibration.setBoreCalibration(true);
            calibration.setBoreFocusStart(mm(4));
            calibration.setBoreFocusEnd(mm(7));
            calibration.setAngleSubdivisions(12);
            calibration.setRunoutCompensationAlgorithm(ReferenceNozzleTipCalibration.RunoutCompensationAlgorithm.Table);
            calibration.setBackgroundCalibrationMethod(ReferenceNozzleTipCalibration.BackgroundCalibrationMethod.None);
            calibration.setOffsetThresholdLength(mm(1));
            focusCamera.rotation = c;
            focusCamera.setUnitsPerPixel(new Location(LengthUnit.Millimeters, 0.01, 0.01, 0, 0));

            var advanced = focusCamera.getAdvancedCalibration();
            advanced.setOverridingOldTransformsAndDistortionCorrectionSettings(true);
            advanced.setValid(true);
            advanced.setEnabled(false);
            var positionBeforeCalibration = nozzle.getMappedAxes(machine);
            var cameraError = assertThrows(Exception.class, () -> machine.execute(() -> {
                calibration.calibrate(nozzle);
                return null;
            }));
            assertTrue(cameraError.toString().contains("Bottom-camera advanced correction"), cameraError.toString());
            assertTrue(positionBeforeCalibration.matches(nozzle.getMappedAxes(machine)));
            String result = machine.execute(() -> calibration.inspectBore(nozzle));
            assertTrue(result.contains("Z 5.25 mm"), result);
            assertEquals(oldOffset, calibration.getCalibratedOffset(nozzle, 0));
            assertTrue(other.isInSafeZZone(other.getLocation().getLengthZ()));

            advanced.setOverridingOldTransformsAndDistortionCorrectionSettings(false);
            machine.execute(() -> {
                calibration.calibrate(nozzle);
                return null;
            });
            assertTrue(calibration.isCalibrated(nozzle));
            var newOffset = calibration.getCalibratedOffset(nozzle, -20);
            assertEquals(0.06 * Math.cos(Math.toRadians(-20)), newOffset.getX(), 0.005);
            assertEquals(0.06 * Math.sin(Math.toRadians(-20)), newOffset.getY(), 0.005);
            assertEquals(12.0, nozzle.getRotationModeOffset().doubleValue());

            focusCamera.rejectRotation = true;
            Exception rejected = assertThrows(Exception.class, () -> machine.execute(() -> {
                calibration.calibrate(nozzle);
                return null;
            }));
            assertTrue(rejected.toString().contains("Unclear suction bore"), rejected.toString());
            assertEquals(newOffset, calibration.getCalibratedOffset(nozzle, -20));
            assertTrue(nozzle.isInSafeZZone(nozzle.getLocation().getLengthZ()));
            assertTrue(other.isInSafeZZone(other.getLocation().getLengthZ()));

            focusCamera.rejectRotation = false;
            calibration.setRunoutCompensationAlgorithm(
                    ReferenceNozzleTipCalibration.RunoutCompensationAlgorithm.ModelCameraOffsetAffine);
            calibration.setBackgroundCalibrationMethod(
                    ReferenceNozzleTipCalibration.BackgroundCalibrationMethod.BrightnessAndKeyColor);
            machine.execute(() -> {
                calibration.calibrate(nozzle);
                return null;
            });
            assertEquals(0.06, calibration.getCalibratedOffset(nozzle, 0).getX(), 0.005);

            focusCamera.scaleNozzle = nozzle;
            focusCamera.scaleNozzle2 = other;
            var bottom = new BottomCameraCalibration(focusCamera);
            var measured = machine.execute(() -> bottom.measureWorkingPlane(4, 7));
            assertEquals(0.02, measured.x, 0.0005);
            assertEquals(0.025, measured.y, 0.0005);
            assertEquals(5.5, measured.z, 0.001);
            assertEquals(measured.z, focusCamera.lastScaleCaptureZ, 0.001);
            machine.execute(() -> {
                bottom.saveWorkingPlane(measured);
                return null;
            });
            assertEquals(mm(measured.z), focusCamera.getDefaultZ());
            assertTrue(Files.readString(home.resolve("machine.xml")).contains("<default-z value=\"5.5\""));
            var oldPixelScale = focusCamera.getUnitsPerPixelPrimary();
            assertTrue(other.isInSafeZZone(other.getLocation().getLengthZ()));

            focusCamera.scaleFocusN2 = 7.5;
            Exception noOverlap = assertThrows(Exception.class,
                    () -> machine.execute(() -> bottom.measureWorkingPlane(4, 9)));
            assertTrue(noOverlap.toString().contains("No common working plane"), noOverlap.toString());
            assertEquals(mm(measured.z), focusCamera.getDefaultZ());
            assertEquals(oldPixelScale, focusCamera.getUnitsPerPixelPrimary());
            focusCamera.scaleFocusN2 = 5.75;

            Exception boundary = assertThrows(Exception.class,
                    () -> machine.execute(() -> bottom.measureWorkingPlane(5.25, 7)));
            assertTrue(boundary.toString().contains("no clear focus"), boundary.toString());
            focusCamera.reverseScaleX = true;
            Exception mirrored = assertThrows(Exception.class,
                    () -> machine.execute(() -> bottom.measureWorkingPlane(4, 7)));
            assertTrue(mirrored.toString().contains("Camera axes must show +X"), mirrored.toString());
            assertEquals(oldPixelScale, focusCamera.getUnitsPerPixelPrimary());
            assertTrue(nozzle.isInSafeZZone(nozzle.getLocation().getLengthZ()));
            assertTrue(other.isInSafeZZone(other.getLocation().getLengthZ()));

            focusCamera.reverseScaleX = false;
            focusCamera.centerTest = true;
            Location leftOffset = machine.execute(() -> bottom.measureNozzleOffset(nozzle));
            Location rightOffset = machine.execute(() -> bottom.measureNozzleOffset(other));
            assertEquals(0.16, leftOffset.getX(), 0.01);
            assertEquals(0.10, leftOffset.getY(), 0.01);
            assertEquals(-0.12, rightOffset.getX(), 0.01);
            assertEquals(0.175, rightOffset.getY(), 0.01);
            var oldHeadOffsets = nozzle.getHeadOffsets();
            machine.execute(() -> {
                bottom.saveNozzleOffset(nozzle, leftOffset);
                bottom.saveNozzleOffset(other, rightOffset);
                return null;
            });
            assertEquals(oldHeadOffsets, nozzle.getHeadOffsets());
            assertEquals(leftOffset, focusCamera.getLocation().subtract(focusCamera.getLocation(nozzle)));
            assertEquals(rightOffset, focusCamera.getLocation().subtract(focusCamera.getLocation(other)));
            assertEquals(0, nozzle.getCameraToolCalibratedOffset(machine.getDefaultHead().getDefaultCamera()).getX());
            assertTrue(Files.readString(home.resolve("machine.xml")).contains("<bottom-camera-offsets"));

        }
        finally {
            machine.setEnabled(false);
            machine.close();
        }
    }

    public static class FocusTestCamera extends SimulatedUpCamera {
        private final ReferenceControllerAxis z;
        private ReferenceControllerAxis rotation;
        private boolean rejectRotation;
        private ReferenceNozzle scaleNozzle;
        private ReferenceNozzle scaleNozzle2;
        private double scaleFocusN2 = 5.75;
        private boolean reverseScaleX;
        private boolean centerTest;
        private double lastScaleCaptureZ;

        FocusTestCamera(ReferenceControllerAxis z) {
            this.z = z;
        }

        @Override
        public BufferedImage settleAndCapture(Camera.SettleOption option) {
            double axisZ = z.getLengthCoordinate().convertToUnits(LengthUnit.Millimeters).getValue();
            double distance = axisZ < 30 ? Math.abs(axisZ - 5.25) : Math.abs(60 - axisZ - 7.5);
            if (scaleNozzle != null && axisZ >= 30) {
                distance = Math.abs(60 - axisZ - scaleFocusN2);
            }
            double edgeStrength = Math.max(5, 65 - 12 * distance);
            var image = new BufferedImage(192, 192, BufferedImage.TYPE_INT_RGB);
            double angle = rotation == null ? 0
                    : rotation.getLengthCoordinate().convertToUnits(LengthUnit.Millimeters).getValue();
            if (rejectRotation && Math.abs(angle) > 1) {
                return image;
            }
            double cx = rotation == null ? 96 : 96 + 6 * Math.cos(Math.toRadians(angle));
            double cy = rotation == null ? 96 : 96 - 6 * Math.sin(Math.toRadians(angle));
            double boreRadius = 29;
            if (scaleNozzle != null) {
                boolean left = axisZ < 30;
                lastScaleCaptureZ = left ? axisZ : 60 - axisZ;
                ReferenceNozzle active = left ? scaleNozzle : scaleNozzle2;
                Location pose = active.getLocation();
                if (centerTest) {
                    try {
                        var raw = active.getMappedAxes(Configuration.get().getMachine());
                        pose = active.toHeadMountableLocation(active.toTransformed(raw),
                                LocationOption.SuppressDynamicCompensation);
                    }
                    catch (Exception e) {
                        throw new IllegalStateException(e);
                    }
                }
                Location delta = pose.subtract(getLocation()).convertToUnits(LengthUnit.Millimeters);
                cx = 96 + (reverseScaleX ? -50 : 50) * delta.getX();
                cy = 96 - 40 * delta.getY();
                if (centerTest) {
                    double radians = Math.toRadians(pose.getRotation());
                    cx += (left ? 8 : -6) + 3 * Math.cos(radians);
                    cy -= (left ? 4 : 7) + 3 * Math.sin(radians);
                }
                boreRadius = 10;
            }
            for (int y = 0; y < image.getHeight(); y++) {
                for (int x = 0; x < image.getWidth(); x++) {
                    double radius = Math.hypot(x - cx, y - cy);
                    int value = (int) Math.max(28, Math.min(228, 128 + (radius - boreRadius) * edgeStrength));
                    // A sharper feature outside the bore must not govern focus.
                    if (x > 145) {
                        value = 5;
                    }
                    image.setRGB(x, y, value * 0x010101);
                }
            }
            return image;
        }
    }

    private void eval(javax.script.ScriptEngine engine) throws Exception {
        try (var reader = new InputStreamReader(getClass().getResourceAsStream(
                "/scripts/Vision/Collect_Nozzle_Runout.js"), StandardCharsets.UTF_8)) {
            engine.eval(reader);
        }
    }

    private static void installTestCompensation(ReferenceNozzle nozzle) throws Exception {
        var calibration = nozzle.getCalibrationNozzleTip().getCalibration();
        calibration.setEnabled(true);
        var compensation = new ReferenceNozzleTipCalibration.TableBasedRunoutCompensation(List.of(
                new Location(LengthUnit.Millimeters, 0.2, 0.1, 0, -180),
                new Location(LengthUnit.Millimeters, -0.2, -0.1, 0, 0),
                new Location(LengthUnit.Millimeters, 0.2, 0.1, 0, 180)));
        var method = ReferenceNozzleTipCalibration.class.getDeclaredMethod("setRunoutCompensation",
                ReferenceNozzle.class, ReferenceNozzleTipCalibration.RunoutCompensation.class);
        method.setAccessible(true);
        method.invoke(calibration, nozzle, compensation);
    }

    private static Length mm(double value) {
        return new Length(value, LengthUnit.Millimeters);
    }

    private static JsonObject json(String value) {
        return new JsonParser().parse(value).getAsJsonObject();
    }
}
