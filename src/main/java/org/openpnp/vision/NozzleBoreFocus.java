package org.openpnp.vision;

import java.awt.image.BufferedImage;
import java.util.Arrays;

import org.opencv.core.Point;
import org.openpnp.util.OpenCvUtils;

/** Contrast-normalized sharpness of the detected suction bore in a bottom-camera image. */
public final class NozzleBoreFocus {
    private static final int RAYS = 96;

    private NozzleBoreFocus() {
    }

    /** Returns NaN if the bore or a sufficient number of dark-to-light transitions cannot be measured. */
    public static double score(BufferedImage image, String tipLabel) {
        String tip = tipLabel.trim().toUpperCase(java.util.Locale.ROOT);
        // Broad search windows from the nozzle replay, in original pixels at the machine's capture resolution.
        int min = tip.equals("N045") ? 8 : tip.equals("N08") ? 20 : 42;
        int max = tip.equals("N045") ? 35 : tip.equals("N08") ? 67 : tip.equals("N24") ? 178 : 130;
        var mat = OpenCvUtils.toMat(image);
        NozzleGeometry.Edge bore;
        try {
            var center = new Point(image.getWidth() / 2.0, image.getHeight() / 2.0);
            bore = NozzleGeometry.measure(mat, center, 60, min, max, 0, 0).bore;
        }
        finally {
            mat.release();
        }
        if (bore == null) {
            return Double.NaN;
        }
        var ellipse = bore.ellipse;
        double a = ellipse.size.width / 2;
        double b = ellipse.size.height / 2;
        double span = Math.min(10, Math.min(a, b) * 0.6);
        if (span < 3) {
            return Double.NaN;
        }
        int radius = (int) Math.ceil(Math.max(a, b) + span + 2);
        int x0 = (int) Math.floor(ellipse.center.x) - radius;
        int y0 = (int) Math.floor(ellipse.center.y) - radius;
        int size = 2 * radius + 1;
        if (x0 < 0 || y0 < 0 || x0 + size > image.getWidth() || y0 + size > image.getHeight()) {
            return Double.NaN;
        }
        int[] pixels = image.getRGB(x0, y0, size, size, null, 0, size);
        double cx = ellipse.center.x - x0;
        double cy = ellipse.center.y - y0;
        double theta = Math.toRadians(ellipse.angle);
        double cos = Math.cos(theta);
        double sin = Math.sin(theta);
        double[] scores = new double[RAYS];
        int count = 0;
        for (int ray = 0; ray < RAYS; ray++) {
            double phi = ray * 2 * Math.PI / RAYS;
            double u = Math.cos(phi);
            double v = Math.sin(phi);
            double x = cx + cos * a * u - sin * b * v;
            double y = cy + sin * a * u + cos * b * v;
            double dx = cos * u - sin * v;
            double dy = sin * u + cos * v;
            double wide = 0;
            for (int i = 0; i < 3; i++) {
                double d = span - i * 0.5;
                wide += contrast(pixels, size, x, y, dx, dy, 0, d) / 3;
            }
            if (wide < 15) {
                continue;
            }
            double narrow = 0;
            double search = Math.min(4, span - 2);
            for (double offset = -search; offset <= search; offset += 0.5) {
                narrow = Math.max(narrow, contrast(pixels, size, x, y, dx, dy, offset, 1));
            }
            scores[count++] = Math.min(1.5, narrow / wide);
        }
        if (count < 65) {
            return Double.NaN;
        }
        Arrays.sort(scores, 0, count);
        return (scores[(count - 1) / 2] + scores[count / 2]) / 2;
    }

    private static double contrast(int[] pixels, int width, double x, double y, double dx, double dy,
            double offset, double step) {
        return sample(pixels, width, x + dx * (offset + step), y + dy * (offset + step))
                - sample(pixels, width, x + dx * (offset - step), y + dy * (offset - step));
    }

    private static double sample(int[] pixels, int width, double x, double y) {
        int ix = (int) x;
        int iy = (int) y;
        int i = iy * width + ix;
        double fx = x - ix;
        double fy = y - iy;
        return (1 - fy) * ((1 - fx) * green(pixels[i]) + fx * green(pixels[i + 1]))
                + fy * ((1 - fx) * green(pixels[i + width]) + fx * green(pixels[i + width + 1]));
    }

    private static int green(int rgb) {
        return (rgb >>> 8) & 255;
    }
}
