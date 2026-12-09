package org.openpnp.vision.alternative;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.geom.Ellipse2D;
import java.awt.geom.Line2D;
import java.awt.geom.Point2D;
import java.awt.image.BufferedImage;
import java.io.IOException;

import org.openpnp.machine.reference.camera.OpenPnpCaptureCamera;
import org.openpnp.spi.Camera;

import ai.onnxruntime.OrtException;

/** Optical FID1 observations for the Datum PCB camera setup. */
public final class DatumCalibrationFiducial implements AutoCloseable {
    public static final double NOMINAL_DIAMETER_MM = 1.0;
    private final OnnxFiducialDetector detector;

    public DatumCalibrationFiducial() throws IOException, OrtException {
        detector = new OnnxFiducialDetector();
    }

    public static boolean isEnabled(Camera camera) {
        String option = System.getProperty("openpnp.vision.datumCalibration");
        return option == null ? camera instanceof OpenPnpCaptureCamera : Boolean.parseBoolean(option);
    }

    public Point2D.Double locate(BufferedImage frame, double expectedX, double expectedY) throws Exception {
        return locate(frame, expectedX, expectedY, false);
    }

    public Point2D.Double locate(BufferedImage frame, double expectedX, double expectedY,
            boolean secondary) throws Exception {
        return locate(frame, expectedX, expectedY, secondary, false);
    }

    /** Track FID1 in the raw frames from advanced camera calibration. */
    public Point2D.Double locateForSweep(BufferedImage frame, double expectedX, double expectedY,
            boolean secondary) throws Exception {
        return locate(frame, expectedX, expectedY, secondary, true);
    }

    private Point2D.Double locate(BufferedImage frame, double expectedX, double expectedY,
            boolean secondary, boolean sweep) throws Exception {
        var result = inspect(frame, expectedX, expectedY, secondary, sweep);
        if (!result.accepted) {
            throw new IOException("Datum FID1 was not detected near the expected position. "
                    + "Center the camera on the small copper dot in the middle of the Datum PCB.");
        }
        return new Point2D.Double(result.x, result.y);
    }

    OnnxFiducialDetector.Prediction inspect(BufferedImage frame, double expectedX, double expectedY,
            boolean secondary) throws Exception {
        return inspect(frame, expectedX, expectedY, secondary, false);
    }

    private OnnxFiducialDetector.Prediction inspect(BufferedImage frame, double expectedX, double expectedY,
            boolean secondary, boolean sweep) throws Exception {
        if (frame == null) {
            throw new IOException("Top camera returned no image for Datum FID1.");
        }
        if (!(expectedX >= 0 && expectedY >= 0 && expectedX < frame.getWidth()
                && expectedY < frame.getHeight())) {
            throw new IOException("Expected Datum FID1 is outside the Top camera image.");
        }
        if (frame.getWidth() < 2600) {
            // The Compact Top camera's Full HD mode shows the same board at half
            // the training scale. Upsample the search crop, not the whole frame.
            int size = OnnxFiducialDetector.CROP_SIZE / 2;
            int left = (int) Math.rint(expectedX) - size / 2;
            int top = (int) Math.rint(expectedY) - size / 2;
            BufferedImage crop = new BufferedImage(size * 2, size * 2, BufferedImage.TYPE_INT_RGB);
            Graphics2D graphics = crop.createGraphics();
            try {
                graphics.setRenderingHint(java.awt.RenderingHints.KEY_INTERPOLATION,
                        java.awt.RenderingHints.VALUE_INTERPOLATION_BICUBIC);
                graphics.scale(2, 2);
                graphics.drawImage(frame, -left, -top, null);
            }
            finally {
                graphics.dispose();
            }
            var hit = locateAtTrainingScale(crop, size, size, secondary, sweep);
            double x = left + (hit.x + .5) / 2 - .5;
            double y = top + (hit.y + .5) / 2 - .5;
            return new OnnxFiducialDetector.Prediction(x, y, hit.peak, hit.accepted
                    && x >= 0 && y >= 0 && x < frame.getWidth() && y < frame.getHeight());
        }
        return locateAtTrainingScale(frame, expectedX, expectedY, secondary, sweep);
    }

    private OnnxFiducialDetector.Prediction locateAtTrainingScale(BufferedImage frame, double expectedX, double expectedY,
            boolean secondary, boolean sweep) throws Exception {
        // The lower Datum PCB is mounted upside down. Raw camera frames can
        // invert either board, so try the other orientation if necessary.
        var result = detector.analyze(frame, expectedX, expectedY, secondary, false);
        if (!result.accepted) {
            result = detector.analyze(frame, expectedX, expectedY, !secondary, false);
        }
        if (!result.accepted && secondary) {
            // Intense blue reflections can hide the copper edge in RGB.
            result = detector.analyze(frame, expectedX, expectedY, true, true);
            if (!result.accepted) {
                result = detector.analyze(frame, expectedX, expectedY, false, true);
            }
        }
        if (!result.accepted && sweep) {
            // Moving the ring light off-center changes the balance between reflections and copper edges.
            result = detector.analyze(frame, expectedX, expectedY, secondary, false, true);
            if (!result.accepted) {
                result = detector.analyze(frame, expectedX, expectedY, !secondary, false, true);
            }
        }
        return result;
    }

    public static BufferedImage preview(BufferedImage frame, Point2D hit) {
        BufferedImage marked = new BufferedImage(frame.getWidth(), frame.getHeight(), BufferedImage.TYPE_INT_RGB);
        Graphics2D graphics = marked.createGraphics();
        try {
            graphics.drawImage(frame, 0, 0, null);
            if (hit != null) {
                graphics.setColor(Color.GREEN);
                double x = hit.getX();
                double y = hit.getY();
                graphics.draw(new Ellipse2D.Double(x - 20, y - 20, 40, 40));
                graphics.draw(new Line2D.Double(x - 27, y, x + 27, y));
                graphics.draw(new Line2D.Double(x, y - 27, x, y + 27));
            }
        }
        finally {
            graphics.dispose();
        }
        return marked;
    }

    @Override
    public void close() throws OrtException {
        detector.close();
    }
}
