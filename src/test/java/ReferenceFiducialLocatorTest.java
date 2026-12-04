import java.awt.image.BufferedImage;
import java.lang.reflect.Proxy;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;

import org.junit.jupiter.api.Test;
import org.opencv.core.KeyPoint;
import org.openpnp.model.AxesLocation;
import org.openpnp.model.Configuration;
import org.openpnp.model.FiducialVisionSettings;
import org.openpnp.model.Length;
import org.openpnp.model.Part;
import org.openpnp.model.PartSettingsHolder;
import org.openpnp.spi.Camera;
import org.openpnp.spi.Head;
import org.openpnp.spi.Machine;
import org.openpnp.vision.pipeline.CvPipeline;
import org.openpnp.vision.pipeline.CvStage;
import org.openpnp.vision.pipeline.stages.ImageCapture;
import org.openpnp.machine.reference.vision.ReferenceFiducialLocator;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.model.Placement;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

public class ReferenceFiducialLocatorTest {
    static Placement createPlacement(double x, double y) {
        Location l = new Location(LengthUnit.Millimeters, x, y, 0, 0);
        Placement p = new Placement(Math.random() + "");
        p.setLocation(l);
        return p;
    }
    
    @Test
    public void testJust1() {
        List<Placement> points = new ArrayList<>();
        points.add(createPlacement(0, 0));
        long t = System.currentTimeMillis();
        List<Placement> results = ReferenceFiducialLocator.getBestFiducials(points);
        assertEquals(results.size(), 1);
        System.out.println("testJust1 " + results + " in " + (System.currentTimeMillis() - t));
    }
    
    @Test
    public void testJust2() {
        List<Placement> points = new ArrayList<>();
        points.add(createPlacement(0, 0));
        points.add(createPlacement(0, 50));
        long t = System.currentTimeMillis();
        List<Placement> results = ReferenceFiducialLocator.getBestFiducials(points);
        assertEquals(results.size(), 2);
        System.out.println("testJust2 " + results + " in " + (System.currentTimeMillis() - t));
    }
    
    @Test
    public void testNominal() {
        List<Placement> points = new ArrayList<>();
        points.add(createPlacement(0, 0));
        points.add(createPlacement(0, 50));
        points.add(createPlacement(10, 40));
        points.add(createPlacement(80, 10));
        points.add(createPlacement(100, 50));
        points.add(createPlacement(100, 0));
        points.add(createPlacement(110, 40));
        for (int i = 0; i < 100; i++) {
            points.add(createPlacement(Math.random() * 109, Math.random() * 49));
        }
        long t = System.currentTimeMillis();
        List<Placement> results = ReferenceFiducialLocator.getBestFiducials(points);
        assertEquals(results.size(), 3);
        System.out.println("testNominal " + results + " in " + (System.currentTimeMillis() - t));
    }
    
    @Test
    public void testCollinear() {
        List<Placement> points = new ArrayList<>();
        points.add(createPlacement(0, 0));
        points.add(createPlacement(100, 100));
        points.add(createPlacement(200, 200));
        long t = System.currentTimeMillis();
        List<Placement> results = ReferenceFiducialLocator.getBestFiducials(points);
        assertEquals(results.size(), 2);
        System.out.println("testCollinear " + results + " in " + (System.currentTimeMillis() - t));
    }
    
    @Test
    public void testSameX() {
        List<Placement> points = new ArrayList<>();
        points.add(createPlacement(10, 0));
        points.add(createPlacement(10, 100));
        points.add(createPlacement(10, 200));
        long t = System.currentTimeMillis();
        List<Placement> results = ReferenceFiducialLocator.getBestFiducials(points);
        assertEquals(results.size(), 2);
        System.out.println("testSameX " + results + " in " + (System.currentTimeMillis() - t));
    }
    
    @Test
    public void testSameY() {
        List<Placement> points = new ArrayList<>();
        points.add(createPlacement(0, 10));
        points.add(createPlacement(100, 10));
        points.add(createPlacement(200, 10));
        long t = System.currentTimeMillis();
        List<Placement> results = ReferenceFiducialLocator.getBestFiducials(points);
        assertEquals(results.size(), 2);
        System.out.println("testSameY " + results + " in " + (System.currentTimeMillis() - t));
    }

    @Test
    public void homingRejectsOnnxThenChecksTheLegacyResultAgainstTheSearchRadius() throws Exception {
        var configDir = Files.createTempDirectory("visual-homing-fallback-");
        Configuration.initialize(configDir.toFile());
        var units = LengthUnit.Millimeters;
        var origin = new Location(units);
        var scale = new Location(units, 0.02, 0.02, 0, 0);
        var blank = new BufferedImage(256, 256, BufferedImage.TYPE_INT_RGB);
        var machine = (Machine) Proxy.newProxyInstance(Machine.class.getClassLoader(), new Class<?>[] { Machine.class },
                (proxy, method, args) -> 1.0);
        var head = (Head) Proxy.newProxyInstance(Head.class.getClassLoader(), new Class<?>[] { Head.class },
                (proxy, method, args) -> machine);
        var camera = (Camera) Proxy.newProxyInstance(Camera.class.getClassLoader(), new Class<?>[] { Camera.class },
                (proxy, method, args) -> {
                    switch (method.getName()) {
                        case "getHead": return head;
                        case "getLocation": return origin;
                        case "getDefaultZ": return origin.getLengthZ();
                        case "getUnitsPerPixelAtZ": return scale;
                        case "getHeight": case "getWidth": return 256;
                        case "toHeadLocation": return args[0];
                        case "toRaw": return new AxesLocation();
                        case "settleAndCapture": return blank;
                        case "moveTo": case "actuateLightBeforeCapture": case "actuateLightAfterCapture": return null;
                        default: throw new AssertionError(method.getName());
                    }
                });
        int[] locationX = {129};
        int[] legacyRuns = {0};
        var settings = new FiducialVisionSettings();
        settings.setEnabled(true);
        var capture = new CvPipeline();
        capture.add("image", new ImageCapture());
        settings.setPipeline(capture);
        var locator = new ReferenceFiducialLocator() {
            @Override
            public Camera getVisionCamera() {
                return camera;
            }

            @Override
            public FiducialVisionSettings getInheritedVisionSettings(PartSettingsHolder part) {
                return settings;
            }

            @Override
            public CvPipeline getFiducialPipeline(Camera camera, PartSettingsHolder part, Location nominal) {
                var pipeline = new CvPipeline();
                pipeline.add("results", new CvStage() {
                    @Override
                    public Result process(CvPipeline value) {
                        legacyRuns[0]++;
                        return new Result(null, List.of(new KeyPoint(locationX[0], 128, 5)));
                    }
                });
                return pipeline;
            }
        };
        locator.setMaxDistance(new Length(0.5, units));
        var part = new Part("FIDUCIAL-HOME");
        String property = "openpnp.vision.onnxHomingFallback";
        String originalSetting = System.getProperty(property);
        try {
            System.clearProperty(property);
            var rejected = assertThrows(Exception.class, () -> locator.getHomeFiducialLocation(origin, part));
            assertTrue(rejected.getMessage().contains("rejected FID1"));
            assertEquals(0, legacyRuns[0]);
            try (var diagnostics = Files.list(configDir.resolve("homing-diagnostics"))) {
                assertEquals(1, diagnostics.filter(file -> file.toString().endsWith(".png")).count());
            }

            System.setProperty(property, "true");
            assertEquals(0.02, locator.getHomeFiducialLocation(origin, part).getX(), 1e-8);
            assertEquals(1, legacyRuns[0]);
            locationX[0] = 196;
            var failure = assertThrows(Exception.class, () -> locator.getHomeFiducialLocation(origin, part));
            assertTrue(failure.getMessage().contains("outside the configured fiducial search distance"));
            assertEquals(2, legacyRuns[0]);
        }
        finally {
            if (originalSetting == null) {
                System.clearProperty(property);
            }
            else {
                System.setProperty(property, originalSetting);
            }
        }
    }
}
