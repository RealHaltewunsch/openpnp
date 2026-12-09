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
        if (frame == null) {
            throw new IOException("Top camera returned no image for Datum FID1.");
        }
        if (!(expectedX >= 0 && expectedY >= 0 && expectedX < frame.getWidth()
                && expectedY < frame.getHeight())) {
            throw new IOException("Expected Datum FID1 is outside the Top camera image.");
        }
        var result = detector.analyze(frame, expectedX, expectedY);
        if (!result.accepted) {
            // The uncorrected Top image can be upside down during camera calibration.
            result = detector.analyze(frame, expectedX, expectedY, true);
        }
        if (!result.accepted) {
            throw new IOException("Datum FID1 was not detected near the expected position. "
                    + "Center the camera on the small copper dot in the middle of the Datum PCB.");
        }
        return new Point2D.Double(result.x, result.y);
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
