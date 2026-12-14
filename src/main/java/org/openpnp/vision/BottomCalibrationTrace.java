package org.openpnp.vision;

import java.awt.image.BufferedImage;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.time.Instant;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;

import javax.imageio.ImageIO;

import org.openpnp.machine.reference.camera.ReferenceCamera;
import org.openpnp.model.Configuration;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.spi.Nozzle;
import org.pmw.tinylog.Logger;

import com.google.gson.Gson;

/** Lossless detector inputs and calibration decisions for a Bottom calibration run. */
public final class BottomCalibrationTrace {
    private static final Gson JSON = new Gson();
    private final Path directory;
    private int frames;
    private boolean failed;

    private BottomCalibrationTrace(Path directory) {
        this.directory = directory;
    }

    public static BottomCalibrationTrace open(String mode, ReferenceCamera camera) {
        String enabled = System.getProperty("openpnp.bottomCalibrationTrace");
        if (!(enabled == null ? BottomCalibrationTrace.class.getResource("/bottom-calibration-debug.enabled") != null
                : Boolean.parseBoolean(enabled))) {
            return null;
        }
        try {
            Path root = Configuration.get().getConfigurationDirectory().toPath()
                    .resolve("diagnostics").resolve("bottom-calibration");
            Files.createDirectories(root);
            var trace = new BottomCalibrationTrace(Files.createTempDirectory(root,
                    mode + "-" + Instant.now().toString().replace(':', '-') + "-"));
            trace.event("start", "mode", mode, "cameraId", camera.getId(), "cameraName", camera.getName(),
                    "rotationDeg", camera.getRotation(), "flipX", camera.isFlipX(), "flipY", camera.isFlipY(),
                    "cropWidth", camera.getCropWidth(), "cropHeight", camera.getCropHeight());
            Logger.info("Bottom calibration diagnostics: {}", trace.directory);
            return trace;
        }
        catch (IOException | RuntimeException e) {
            Logger.warn(e, "Could not start Bottom calibration diagnostics");
            return null;
        }
    }

    public synchronized int nextFrame() {
        return frames + 1;
    }

    public synchronized NozzleBoreFocus.Measurement measure(String phase, ReferenceCamera camera, Nozzle nozzle,
            BufferedImage image, double expectedX, double expectedY, double search, double diameter, Integer plane) {
        String tip = nozzle.getNozzleTip().getName();
        var result = NozzleBoreFocus.inspect(image, tip, expectedX, expectedY, search, diameter);
        int frame = ++frames;
        String filename = image == null ? null : String.format(Locale.ROOT, "%06d.png", frame);
        if (image != null && !failed) {
            try {
                if (!ImageIO.write(image, "png", directory.resolve(filename).toFile())) {
                    throw new IOException("PNG writer not available");
                }
            }
            catch (IOException | RuntimeException e) {
                disable(e);
            }
        }
        event("frame", "frame", frame, "image", filename, "phase", phase, "plane", plane,
                "timeUtc", Instant.now().toString(), "tip", tip, "nozzle", nozzle.getName(),
                "poseMmDeg", pose(nozzle.getLocation()), "width", image == null ? null : image.getWidth(),
                "height", image == null ? null : image.getHeight(), "rotationDeg", camera.getRotation(),
                "flipX", camera.isFlipX(), "flipY", camera.isFlipY(),
                "rawCalibrationCapture", camera.getAdvancedCalibration().isCollectingRawImages(),
                "expectedX", finite(expectedX), "expectedY", finite(expectedY), "searchRadiusPx", finite(search),
                "expectedDiameterPx", finite(diameter), "detection", result);
        return result.measurement;
    }

    public synchronized void event(String event, Object... attributes) {
        if (failed) {
            return;
        }
        try {
            Map<String, Object> row = new LinkedHashMap<>();
            row.put("event", event);
            for (int i = 0; i < attributes.length; i += 2) {
                row.put((String) attributes[i], attributes[i + 1]);
            }
            Files.writeString(directory.resolve("trace.jsonl"), JSON.toJson(row) + "\n",
                    StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        }
        catch (IOException | RuntimeException e) {
            disable(e);
        }
    }

    public static Double finite(double value) {
        return Double.isFinite(value) ? value : null;
    }

    public static Double[] pose(Location location) {
        Location mm = location.convertToUnits(LengthUnit.Millimeters);
        return new Double[] {finite(mm.getX()), finite(mm.getY()), finite(mm.getZ()), finite(mm.getRotation())};
    }

    private void disable(Exception error) {
        failed = true;
        Logger.warn(error, "Stopped writing Bottom calibration diagnostics to {}", directory);
    }
}
