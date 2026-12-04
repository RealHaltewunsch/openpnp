package org.openpnp.vision.alternative;

import java.awt.image.BufferedImage;
import java.io.IOException;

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
            throw new IOException(String.format(java.util.Locale.US,
                    "ONNX visual homing rejected the fiducial (visibility %.2f, peak %.2f).",
                    prediction.visibility, prediction.peak));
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

    @Override
    public void close() throws OrtException {
        detector.close();
    }
}
