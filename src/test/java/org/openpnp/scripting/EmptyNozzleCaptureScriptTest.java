package org.openpnp.scripting;

import static org.junit.jupiter.api.Assertions.*;

import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;

import org.junit.jupiter.api.Test;
import org.openjdk.nashorn.api.scripting.NashornScriptEngineFactory;
import org.openpnp.machine.reference.camera.SimulatedUpCamera;
import org.openpnp.model.Configuration;
import org.openpnp.spi.Machine;
import org.openpnp.util.VisionUtils;

import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

class EmptyNozzleCaptureScriptTest {
    @Test
    void zStackPerXyPositionUsingOpenPnpTestMachine() throws Exception {
        verifyCapture("Collect_Manual_Tips.js", 9, 1, "test-tip", null, 1, 1, 10);
    }

    @Test
    void focusSeriesRecordsThreeImagesAtEachZForBothNozzles() throws Exception {
        verifyCapture("Collect_Focus_Series.js", 1, 3, "N045", "N045;5;7", 5, 0.25, 9);
        var compiler = (javax.script.Compilable) new NashornScriptEngineFactory().getScriptEngine();
        try (var reader = new InputStreamReader(getClass().getResourceAsStream(
                "/scripts/Vision/Review_Focus_Series.js"), StandardCharsets.UTF_8)) {
            assertNotNull(compiler.compile(reader));
        }
    }

    @Test
    void datumPairDryRunUsesBothTaughtPlanesAndDoesNotMove() throws Exception {
        Path home = Files.createTempDirectory("soic8-datum-pair-");
        Configuration.initialize(home.toFile());
        Configuration.get().load();
        var machine = Configuration.get().getMachine();
        var head = machine.getDefaultHead();
        var nozzle = (org.openpnp.machine.reference.ReferenceNozzle) head.getDefaultNozzle();
        nozzle.setName("N1");
        var second = new org.openpnp.machine.reference.ReferenceNozzle();
        second.setName("N2");
        second.setAxisX(nozzle.getAxisX());
        second.setAxisY(nozzle.getAxisY());

        second.setAxisRotation(nozzle.getAxisRotation());
        head.addNozzle(second);
        var mm = org.openpnp.model.LengthUnit.Millimeters;
        var z = (org.openpnp.machine.reference.axis.ReferenceControllerAxis) nozzle.getAxisZ();
        z.setSafeZoneLowEnabled(true);
        z.setSafeZoneHighEnabled(true);
        z.setSafeZoneLow(new org.openpnp.model.Length(28, mm));
        z.setSafeZoneHigh(new org.openpnp.model.Length(32, mm));
        var reverseZ = new org.openpnp.machine.reference.axis.ReferenceMappedAxis();
        reverseZ.setType(org.openpnp.spi.Axis.Type.Z);
        reverseZ.setInputAxis(z);
        reverseZ.setMapInput0(new org.openpnp.model.Length(0, mm));
        reverseZ.setMapOutput0(new org.openpnp.model.Length(63, mm));
        reverseZ.setMapInput1(new org.openpnp.model.Length(63, mm));
        reverseZ.setMapOutput1(new org.openpnp.model.Length(0, mm));
        machine.addAxis(reverseZ);
        second.setAxisZ(reverseZ);
        var referenceHead = (org.openpnp.machine.reference.ReferenceHead) head;
        referenceHead.setCalibrationPrimaryFiducialLocation(new org.openpnp.model.Location(mm, 100, 150, 5.6, 0));
        referenceHead.setCalibrationSecondaryFiducialLocation(new org.openpnp.model.Location(mm, 100, 60, 1.6, 0));
        var camera = (SimulatedUpCamera) VisionUtils.getBottomVisionCamera();
        camera.setDefaultZ(new org.openpnp.model.Length(6, mm));
        camera.setUnitsPerPixel(new org.openpnp.model.Location(mm, 0.04, 0.04, 0, 0));
        var engine = new NashornScriptEngineFactory().getScriptEngine();
        engine.put("config", Configuration.get());
        engine.put("machine", machine);
        engine.put("gui", null);
        engine.eval("var datumPairTestInput = {variant:'SOIC-8-EP',height:'1,5',size:'10',planOnly:true};");
        var before = nozzle.getMappedAxes(machine);
        try (var source = getClass().getResourceAsStream("/scripts/Vision/Bauteile - N1 und N2 Bildserie.js")) {
            String script = new String(source.readAllBytes(), StandardCharsets.UTF_8);
            String result = engine.eval(script).toString();
            assertTrue(result.contains("Primär / N1 · X 100.000 · Y 150.000 · Kontakt-Z 7.100"));
            assertTrue(result.contains("Sekundär / N2 · X 100.000 · Y 60.000 · Kontakt-Z 3.100"));
            assertTrue(result.contains("Bottom / N2 · Fokusstart Z 7.500"));
            assertTrue(result.contains("250 Serienbilder"));
            engine.eval("datumPairTestInput = {variant:'Freies Muster',height:'2,1',size:'7',planOnly:true};");
            var blocked = org.junit.jupiter.api.Assertions.assertThrows(javax.script.ScriptException.class,
                    () -> engine.eval(script));
            assertTrue(blocked.getMessage().contains("keine gemeinsame Safe-Z-Position"));
        }
        assertTrue(before.matches(nozzle.getMappedAxes(machine)));
        assertFalse(Files.exists(home.resolve("vision-data")));
    }

    @Test
    void soicPilotCapturesManualEmptyAndHeldStatesInOneCameraSetup() throws Exception {
        Path home = Files.createTempDirectory("soic8-pilot-smoke-");
        Configuration.initialize(home.toFile());
        Configuration.get().load();
        var machine = Configuration.get().getMachine();
        var nozzle = machine.getDefaultHead().getDefaultNozzle();
        var camera = (SimulatedUpCamera) VisionUtils.getBottomVisionCamera();
        camera.setSettleTimeMs(0);
        var engine = new NashornScriptEngineFactory().getScriptEngine();
        engine.put("config", Configuration.get());
        engine.put("machine", machine);
        engine.put("gui", null);
        engine.put("pilotSeries", "smoke-01");
        engine.put("pilotTip", "N045");
        String script;
        try (var source = getClass().getResourceAsStream("/scripts/Vision/SOIC-8 - Einzelbild manuell.js")) {
            script = new String(source.readAllBytes(), StandardCharsets.UTF_8);
        }
        try {
            machine.setEnabled(true);
            machine.home();
            var before = nozzle.getMappedAxes(machine);
            for (String specimen : new String[] {null, "SOIC8-001"}) {
                engine.put("pilotSpecimen", specimen);
                machine.execute(() -> {
                    engine.eval(script);
                    return null;
                });
            }
            assertTrue(before.matches(nozzle.getMappedAxes(machine)));
            Path series = home.resolve("vision-data/soic8-smoke-01");
            try (var folders = Files.list(series)) {
                var picks = folders.filter(Files::isDirectory).sorted().toArray(Path[]::new);
                assertEquals(2, picks.length);
                for (int i = 0; i < picks.length; i++) {
                    JsonObject session = new JsonParser().parse(Files.readString(picks[i].resolve("session.json")))
                            .getAsJsonObject();
                    JsonObject frame = new JsonParser().parse(Files.readString(picks[i].resolve("frames.jsonl")))
                            .getAsJsonObject();
                    assertEquals("soic8-smoke-01", session.get("session_id").getAsString());
                    assertEquals(session.get("pick_id"), frame.get("pick_id"));
                    assertEquals(i > 0, frame.get("part_present").getAsBoolean());
                    assertEquals(i > 0 ? "held_part" : "empty_tip", frame.get("state").getAsString());
                    assertTrue(frame.get("requires_visual_review").getAsBoolean());
                    assertTrue(frame.get("pose_annotation").isJsonNull());
                    if (i > 0) {
                        assertEquals("SOIC8-001", frame.get("specimen_id").getAsString());
                        assertEquals("SOIC-8", frame.get("part_family").getAsString());
                    }
                    assertNotNull(javax.imageio.ImageIO.read(picks[i].resolve("000001.png").toFile()));
                }
            }
            camera.setFlipX(!camera.isFlipX());
            var mismatch = assertThrows(Exception.class, () -> machine.execute(() -> {
                engine.eval(script);
                return null;
            }));
            assertTrue(mismatch.toString().contains("Kamera-Setup weicht"), mismatch.toString());
        }
        finally {
            machine.setEnabled(false);
            machine.close();
        }
    }

    private void verifyCapture(String script, int xyPositions, int repeats, String label, String focusInput,
            double firstZ, double zStep, int planes) throws Exception {
        int framesPerNozzle = xyPositions * planes * repeats;
        Path home = Files.createTempDirectory("empty-nozzle-smoke-");
        Configuration.initialize(home.toFile());
        Configuration.get().load();
        Machine machine = Configuration.get().getMachine(); // Built-in NullDriver, never user hardware.
        var head = machine.getDefaultHead();
        var first = (org.openpnp.machine.reference.ReferenceNozzle) head.getDefaultNozzle();
        var second = new org.openpnp.machine.reference.ReferenceNozzle();
        second.setName("N2");
        second.setAxisX(first.getAxisX());
        second.setAxisY(first.getAxisY());
        second.setAxisZ(first.getAxisZ());
        second.setAxisRotation(first.getAxisRotation());
        head.addNozzle(second);
        ((SimulatedUpCamera) VisionUtils.getBottomVisionCamera()).setSettleTimeMs(0);
        ((org.openpnp.machine.reference.driver.NullDriver) ((org.openpnp.machine.reference.ReferenceMachine) machine).getDefaultDriver()).setFeedRateMmPerMinute(0);
        for (var axis : machine.getAxes()) {
            if (axis instanceof org.openpnp.machine.reference.axis.ReferenceControllerAxis) {
                var controller = (org.openpnp.machine.reference.axis.ReferenceControllerAxis) axis;
                controller.setFeedratePerSecond(new org.openpnp.model.Length(1000000, org.openpnp.model.LengthUnit.Millimeters));
                controller.setAccelerationPerSecond2(new org.openpnp.model.Length(2000000, org.openpnp.model.LengthUnit.Millimeters));
                controller.setJerkPerSecond3(new org.openpnp.model.Length(0, org.openpnp.model.LengthUnit.Millimeters));
            }
        }
        try {
            machine.setEnabled(true);
            machine.home();
            double originalSpeed = machine.getSpeed();
            machine.execute(() -> {
                var nozzle = machine.getDefaultHead().getDefaultNozzle();
                org.openpnp.util.MovableUtils.moveToLocationAtSafeZ(nozzle,
                        VisionUtils.getBottomVisionCamera().getLocation(nozzle));
                var engine = new NashornScriptEngineFactory().getScriptEngine();
                engine.put("config", Configuration.get());
                engine.put("machine", machine);
                engine.put("gui", null);
                engine.put("captureTestMode", true);
                if (focusInput != null) {
                    engine.put("focusCaptureTestInput", focusInput);
                }
                try (var reader = new InputStreamReader(getClass().getResourceAsStream(
                        "/scripts/Vision/" + script), StandardCharsets.UTF_8)) {
                    engine.eval(reader);
                }
                return null;
            });
            assertEquals(originalSpeed, machine.getSpeed());
            Path output;
            try (var sessions = Files.list(home.resolve("vision-data"))) {
                output = sessions.findFirst().orElseThrow();
            }
            JsonObject session = new JsonParser().parse(Files.readString(output.resolve("session.json"))).getAsJsonObject();
            assertEquals("completed", session.get("status").getAsString());
            assertEquals(2 * framesPerNozzle, session.get("frames_written").getAsInt());
            var frames = Files.readAllLines(output.resolve("frames.jsonl"));
            assertEquals(2 * framesPerNozzle, frames.size());
            for (int i = 0; i < frames.size(); i++) {
                JsonObject frame = new JsonParser().parse(frames.get(i)).getAsJsonObject();
                assertEquals(i < framesPerNozzle ? "N1" : "N2", frame.get("nozzle_name").getAsString());
                assertEquals(label, frame.get("tip_label").getAsString());
                double expectedZ = firstZ + (i / repeats % planes) * zStep;
                assertEquals(expectedZ, frame.get("requested_z_mm").getAsDouble(), 0.001);
                assertEquals(expectedZ, frame.get("z_mm").getAsDouble(), 0.001);
                if (repeats > 1) {
                    assertEquals(i % repeats + 1, frame.get("focus_repeat").getAsInt());
                }
                if (i % (planes * repeats) != 0) {
                    JsonObject previous = new JsonParser().parse(frames.get(i - 1)).getAsJsonObject();
                    assertEquals(previous.getAsJsonObject("commanded_mm_deg").get("x"),
                            frame.getAsJsonObject("commanded_mm_deg").get("x"));
                    assertEquals(previous.getAsJsonObject("commanded_mm_deg").get("y"),
                            frame.getAsJsonObject("commanded_mm_deg").get("y"));
                }
            }
            assertNotNull(javax.imageio.ImageIO.read(output.resolve("000001.png").toFile()));
        }
        finally {
            machine.setEnabled(false);
            machine.close();
        }
    }
}
