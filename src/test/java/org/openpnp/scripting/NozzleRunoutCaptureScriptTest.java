package org.openpnp.scripting;

import static org.junit.jupiter.api.Assertions.*;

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
import org.openpnp.machine.reference.camera.SimulatedUpCamera;
import org.openpnp.machine.reference.driver.NullDriver;
import org.openpnp.model.Configuration;
import org.openpnp.model.Length;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.spi.Axis;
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
        ((SimulatedUpCamera) VisionUtils.getBottomVisionCamera()).setSettleTimeMs(0);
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
            c.setSoftLimitLow(mm(-90));
            c.setSoftLimitHigh(mm(90));
            var engine = new NashornScriptEngineFactory().getScriptEngine();
            engine.put("config", Configuration.get());
            engine.put("machine", machine);
            engine.put("gui", null);
            engine.put("runoutTestInput", "N24;8,0");
            var before = nozzle.getMappedAxes(machine);
            assertThrows(ScriptException.class, () -> machine.execute(() -> {
                eval(engine);
                return null;
            }));
            assertTrue(before.matches(nozzle.getMappedAxes(machine)));
            assertFalse(Files.exists(home.resolve("vision-data")));

            c.setSoftLimitLow(mm(-200));
            c.setSoftLimitHigh(mm(200));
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
            assertEquals(26, session.get("frames_written").getAsInt());
            List<String> frames = Files.readAllLines(output.resolve("frames.jsonl"));
            assertEquals(26, frames.size());
            JsonObject first = json(frames.get(0));
            JsonObject origin = first.getAsJsonObject("reported_mm_deg");
            double firstX = origin.get("x").getAsDouble();
            double firstY = origin.get("y").getAsDouble();
            for (int i = 0; i < frames.size(); i++) {
                JsonObject frame = json(frames.get(i));
                JsonObject pose = frame.getAsJsonObject("reported_mm_deg");
                assertEquals(i < 13 ? -180 + 30 * i : 180 - 30 * (i - 13), pose.get("rotation").getAsDouble(), 0.001);
                assertEquals(firstX, pose.get("x").getAsDouble(), 0.001);
                assertEquals(firstY, pose.get("y").getAsDouble(), 0.001);
                assertEquals(8, pose.get("z").getAsDouble(), 0.001);
                assertEquals("N24", frame.get("tip_label").getAsString());
                assertEquals(i < 13 ? 1 : 2, frame.get("repetition").getAsInt());
            }
            assertNotEquals(firstX, first.getAsJsonObject("reported_openpnp_tool_mm_deg").get("x").getAsDouble());
            JsonObject last = json(frames.get(25));
            assertTrue(last.get("returned_to_start").getAsBoolean());
            assertEquals(first.get("reported_axes"), last.get("reported_axes"));
            assertNotNull(ImageIO.read(output.resolve("0001.png").toFile()));
            assertTrue(nozzle.isInSafeZZone(nozzle.getLocation().getLengthZ()));
            assertTrue(other.isInSafeZZone(other.getLocation().getLengthZ()));
        }
        finally {
            machine.setEnabled(false);
            machine.close();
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
