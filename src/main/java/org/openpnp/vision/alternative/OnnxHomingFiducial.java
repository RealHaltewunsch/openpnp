package org.openpnp.vision.alternative;

import java.awt.image.BufferedImage;
import java.io.IOException;
import java.util.ArrayList;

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

    public static CvPipeline captureOnly(CvPipeline configured, Camera camera)
            throws IOException, CloneNotSupportedException {
        CvPipeline capture = configured.clone();
        ImageCapture imageCapture = null;
        for (var stage : new ArrayList<>(capture.getStages())) {
            if (stage instanceof ImageCapture && stage.isEnabled() && imageCapture == null) {
                imageCapture = (ImageCapture) stage;
            }
            else {
                capture.remove(stage);
            }
        }
        if (imageCapture == null) {
            capture.close();
            throw new IOException("Visual homing requires an enabled ImageCapture stage.");
        }
        imageCapture.setCount(1);
        capture.setProperty("camera", camera);
        return capture;
    }

    public Location locate(Camera camera, Location nominal, CvPipeline capture) throws Exception {
        capture.setLastCapturedImage(null);
        capture.process();
        BufferedImage frame = capture.getLastCapturedImage();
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
