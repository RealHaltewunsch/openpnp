package org.openpnp.vision.alternative;

import java.awt.image.BufferedImage;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Instant;

import javax.imageio.ImageIO;

import org.openpnp.model.Configuration;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.spi.Camera;
import org.openpnp.util.VisionUtils;
import org.openpnp.vision.pipeline.CvPipeline;
import org.openpnp.vision.pipeline.stages.ImageCapture;
import org.pmw.tinylog.Logger;

import ai.onnxruntime.OrtException;

/** Trained fiducial detector used only by the visual homing entry point. */
public final class OnnxHomingFiducial implements AutoCloseable {
    private final OnnxFiducialDetector detector;

    public static final class RejectedFiducialException extends IOException {
        RejectedFiducialException(String message) {
            super(message);
        }
    }

    public OnnxHomingFiducial() throws IOException, OrtException {
        detector = new OnnxFiducialDetector();
    }

    public static ImageCapture cameraSettings(CvPipeline configured) throws IOException {
        for (var stage : configured.getStages()) {
            if (stage instanceof ImageCapture && stage.isEnabled()) {
                return (ImageCapture) stage;
            }
        }
        throw new IOException("Visual homing requires an enabled ImageCapture stage.");
    }

    public Location locate(Camera camera, Location nominal, ImageCapture capture) throws Exception {
        BufferedImage frame;
        try {
            camera.actuateLightBeforeCapture(capture.isDefaultLight() ? null : capture.getLight());
            frame = camera.settleAndCapture(capture.getSettleOption());
        }
        finally {
            camera.actuateLightAfterCapture();
        }
        if (frame == null) {
            throw new IOException("Visual homing camera returned no image.");
        }
        var expected = VisionUtils.getLocationPixels(camera, nominal);
        if (!(expected.x >= 0 && expected.y >= 0 && expected.x < frame.getWidth() && expected.y < frame.getHeight())) {
            throw new IOException("Expected homing fiducial is outside the camera image.");
        }
        var crop = new OnnxFiducialDetector.Crop(frame, expected.x, expected.y);
        var prediction = detector.analyze(crop);
        if (!prediction.accepted) {
            String detail = String.format(java.util.Locale.US,
                    "ONNX visual homing rejected the fiducial (visibility %.2f, peak %.2f, frame %dx%d, expected %.1f/%.1f px).",
                    prediction.visibility, prediction.peak, frame.getWidth(), frame.getHeight(), expected.x, expected.y);
            saveRejection(frame, detail);
            throw new RejectedFiducialException(detail);
        }
        Location found = VisionUtils.getPixelLocation(camera, prediction.x, prediction.y)
                .convertToUnits(LengthUnit.Millimeters);
        if (!Double.isFinite(found.getX()) || !Double.isFinite(found.getY())) {
            throw new IOException("Invalid calibrated position for the homing fiducial.");
        }
        Logger.info("ONNX visual homing: trained fiducial-qwen-large at ({}, {}) pixels",
                prediction.x, prediction.y);
        return found;
    }

    private static void saveRejection(BufferedImage frame, String detail) {
        try {
            Path directory = Configuration.get().getConfigurationDirectory().toPath().resolve("homing-diagnostics");
            Files.createDirectories(directory);
            Path image = Files.createTempFile(directory, "rejected-" + Instant.now().toEpochMilli() + "-", ".png");
            if (!ImageIO.write(frame, "PNG", image.toFile())) {
                Files.deleteIfExists(image);
                throw new IOException("No PNG writer available.");
            }
            Logger.warn("{} Original image: {}", detail, image);
        }
        catch (IOException | RuntimeException e) {
            Logger.warn(e, "Could not save the rejected homing image.");
        }
    }

    @Override
    public void close() throws OrtException {
        detector.close();
    }
}
