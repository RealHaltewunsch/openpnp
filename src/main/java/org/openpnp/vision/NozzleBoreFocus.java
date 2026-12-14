package org.openpnp.vision;

import java.awt.BasicStroke;
import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.geom.Ellipse2D;
import java.awt.geom.Line2D;
import java.awt.image.BufferedImage;
import java.util.Arrays;

/** Contrast-normalized sharpness of the detected suction bore in a bottom-camera image. */
public final class NozzleBoreFocus {
    private static final int RAYS = 96;

    private NozzleBoreFocus() {
    }

    /** Returns NaN if the bore or a sufficient number of dark-to-light transitions cannot be measured. */
    public static double score(BufferedImage image, String tipLabel) {
        Measurement measurement = measure(image, tipLabel);
        return measurement == null ? Double.NaN : measurement.sharpness;
    }

    /** Bore geometry in original camera pixels, with a contrast-normalized edge score. */
    public static final class Measurement {
        public final double x;
        public final double y;
        public final double diameter;
        public final double sharpness;

        private Measurement(Bore bore, double sharpness) {
            x = bore.x;
            y = bore.y;
            diameter = bore.majorRadius + bore.minorRadius;
            this.sharpness = sharpness;
        }
    }

    /** Returns null when there is too little contrast or the geometry cannot be measured. */
    public static Measurement measure(BufferedImage image, String tipLabel) {
        return image == null ? null : measure(image, tipLabel, image.getWidth() / 2.0,
                image.getHeight() / 2.0, 60, 0);
    }

    /**
     * Search around a predicted center in original image pixels. A positive expected diameter
     * constrains later measurements to the bore size already observed at this height.
     */
    public static Measurement measure(BufferedImage image, String tipLabel, double expectedX,
            double expectedY, double search, double expectedDiameter) {
        return measure(image, tipLabel, expectedX, expectedY, search, expectedDiameter, null);
    }

    /** Detector outcome and stage at which a rejected image failed. */
    public static final class Inspection {
        public Measurement measurement;
        public String result;
        public Integer minDiameter, maxDiameter, contrastRays;
        public Integer clippedOrArea, outsideSearch, geometryRejected, edgeRejected, candidates;
        public Double candidateX, candidateY, candidateDiameter;

        private Measurement reject(String reason) {
            result = reason;
            return null;
        }
    }

    public static Inspection inspect(BufferedImage image, String tipLabel, double expectedX,
            double expectedY, double search, double expectedDiameter) {
        Inspection inspection = new Inspection();
        inspection.measurement = measure(image, tipLabel, expectedX, expectedY, search, expectedDiameter, inspection);
        return inspection;
    }

    private static Measurement measure(BufferedImage image, String tipLabel, double expectedX,
            double expectedY, double search, double expectedDiameter, Inspection inspection) {
        if (image == null) {
            return inspection == null ? null : inspection.reject("no-frame");
        }
        if (!Double.isFinite(expectedX) || !Double.isFinite(expectedY)
                || expectedX < 0 || expectedY < 0 || expectedX >= image.getWidth()
                || expectedY >= image.getHeight() || !Double.isFinite(search) || search < 0) {
            return inspection == null ? null : inspection.reject("invalid-search-center");
        }
        String tip = tipLabel.trim().toUpperCase(java.util.Locale.ROOT).split("[\\s_-]+", 2)[0];
        // Broad search windows from the nozzle replay, in original pixels at the machine's capture resolution.
        int min = tip.equals("N045") ? 8 : tip.equals("N08") ? 20 : 42;
        int max = tip.equals("N045") ? 35 : tip.equals("N08") ? 67 : tip.equals("N24") ? 178 : 130;
        if (Double.isFinite(expectedDiameter) && expectedDiameter > 0) {
            min = Math.max(min, (int) Math.floor(expectedDiameter * 0.7));
            max = Math.min(max, (int) Math.ceil(expectedDiameter * 1.3));
        }
        if (inspection != null) {
            inspection.minDiameter = min;
            inspection.maxDiameter = max;
        }
        if (min > max) {
            return inspection == null ? null : inspection.reject("empty-diameter-range");
        }
        Bore bore = locateBore(image, min, max, expectedX, expectedY, search, inspection);
        if (bore == null) {
            return inspection == null ? null : inspection.reject("no-supported-bore-candidate");
        }
        if (inspection != null) {
            inspection.candidateX = bore.x;
            inspection.candidateY = bore.y;
            inspection.candidateDiameter = bore.majorRadius + bore.minorRadius;
        }
        double a = bore.majorRadius;
        double b = bore.minorRadius;
        double span = Math.min(10, Math.min(a, b) * 0.6);
        if (span < 3) {
            return inspection == null ? null : inspection.reject("edge-sampling-span-too-small");
        }
        int radius = (int) Math.ceil(Math.max(a, b) + span + 2);
        int x0 = (int) Math.floor(bore.x) - radius;
        int y0 = (int) Math.floor(bore.y) - radius;
        int size = 2 * radius + 1;
        if (x0 < 0 || y0 < 0 || x0 + size > image.getWidth() || y0 + size > image.getHeight()) {
            return inspection == null ? null : inspection.reject("edge-window-clipped-by-image");
        }
        int[] pixels = image.getRGB(x0, y0, size, size, null, 0, size);
        double cx = bore.x - x0;
        double cy = bore.y - y0;
        double theta = bore.angle;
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
            double edgeSearch = Math.min(4, span - 2);
            for (double offset = -edgeSearch; offset <= edgeSearch; offset += 0.5) {
                narrow = Math.max(narrow, contrast(pixels, size, x, y, dx, dy, offset, 1));
            }
            scores[count++] = Math.min(1.5, narrow / wide);
        }
        if (inspection != null) {
            inspection.contrastRays = count;
        }
        if (count < 65) {
            return inspection == null ? null : inspection.reject("insufficient-contrast-rays");
        }
        if (inspection != null) {
            inspection.result = "accepted";
        }
        Arrays.sort(scores, 0, count);
        return new Measurement(bore, (scores[(count - 1) / 2] + scores[count / 2]) / 2);
    }

    /** Draw the measured bore on a copy of the captured image. */
    public static BufferedImage preview(BufferedImage frame, Measurement bore) {
        BufferedImage marked = new BufferedImage(frame.getWidth(), frame.getHeight(), BufferedImage.TYPE_INT_RGB);
        Graphics2D graphics = marked.createGraphics();
        try {
            graphics.drawImage(frame, 0, 0, null);
            graphics.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON);
            graphics.setColor(Color.GREEN);
            graphics.setStroke(new BasicStroke(2));
            double r = bore.diameter / 2;
            graphics.draw(new Ellipse2D.Double(bore.x - r, bore.y - r, bore.diameter, bore.diameter));
            graphics.draw(new Line2D.Double(bore.x - 4, bore.y, bore.x + 4, bore.y));
            graphics.draw(new Line2D.Double(bore.x, bore.y - 4, bore.x, bore.y + 4));
            return marked;
        }
        finally {
            graphics.dispose();
        }
    }

    private static Bore locateBore(BufferedImage image, int min, int max,
            double expectedX, double expectedY, double search, Inspection inspection) {
        int half = (int) Math.ceil(search) + max / 2 + 8;
        int left = Math.max(0, (int) expectedX - half);
        int top = Math.max(0, (int) expectedY - half);
        int width = Math.min(image.getWidth(), (int) expectedX + half + 1) - left;
        int height = Math.min(image.getHeight(), (int) expectedY + half + 1) - top;
        double nominalX = expectedX - left;
        double nominalY = expectedY - top;
        int[] pixels = image.getRGB(left, top, width, height, null, 0, width);
        int[] queue = new int[pixels.length];
        Bore best = null;
        double bestScore = Double.NEGATIVE_INFINITY;
        int clippedOrArea = 0, outsideSearch = 0, geometryRejected = 0, edgeRejected = 0, candidates = 0;
        for (int threshold = 85; threshold <= 205; threshold += 15) {
            boolean[] dark = new boolean[pixels.length];
            for (int i = 0; i < pixels.length; i++) {
                dark[i] = green(pixels[i]) <= threshold;
            }
            for (int seed = 0; seed < dark.length; seed++) {
                if (!dark[seed]) {
                    continue;
                }
                int count = enqueue(seed, dark, queue, 0);
                double sx = 0, sy = 0, xx = 0, yy = 0, xy = 0;
                boolean clipped = false;
                for (int i = 0; i < count; i++) {
                    int position = queue[i];
                    int x = position % width;
                    int y = position / width;
                    sx += x;
                    sy += y;
                    xx += x * x;
                    yy += y * y;
                    xy += x * y;
                    if (x == 0 || y == 0 || x == width - 1 || y == height - 1) {
                        clipped = true;
                    }
                    if (x > 0) {
                        count = enqueue(position - 1, dark, queue, count);
                    }
                    if (x + 1 < width) {
                        count = enqueue(position + 1, dark, queue, count);
                    }
                    if (y > 0) {
                        count = enqueue(position - width, dark, queue, count);
                    }
                    if (y + 1 < height) {
                        count = enqueue(position + width, dark, queue, count);
                    }
                }
                if (clipped || count < Math.PI * min * min / 8 || count > Math.PI * max * max / 3) {
                    clippedOrArea++;
                    continue;
                }
                double cx = sx / count;
                double cy = sy / count;
                double distance = Math.hypot(cx - nominalX, cy - nominalY);
                if (distance > search) {
                    outsideSearch++;
                    continue;
                }
                double vx = xx / count - cx * cx;
                double vy = yy / count - cy * cy;
                double cross = xy / count - cx * cy;
                double spread = Math.hypot(vx - vy, 2 * cross);
                // A filled ellipse has second moments equal to one quarter of the squared radii.
                double major = Math.sqrt(2 * (vx + vy + spread));
                double minor = Math.sqrt(2 * (vx + vy - spread));
                double diameter = major + minor;
                if (diameter < min || diameter > max || minor < major * 0.78
                        || Math.abs(count - Math.PI * major * minor) > count * 0.22) {
                    geometryRejected++;
                    continue;
                }
                double angle = 0.5 * Math.atan2(2 * cross, vx - vy);
                double cos = Math.cos(angle), sin = Math.sin(angle);
                double strength = 0;
                int supported = 0;
                double step = Math.max(2, Math.min(5, minor * 0.36));
                for (int ray = 0; ray < 32; ray++) {
                    double phi = ray * 2 * Math.PI / 32;
                    double u = Math.cos(phi), v = Math.sin(phi);
                    double dx = cos * u - sin * v, dy = sin * u + cos * v;
                    double x = cx + cos * major * u - sin * minor * v;
                    double y = cy + sin * major * u + cos * minor * v;
                    if (x < step || y < step || x >= width - step - 1 || y >= height - step - 1) {
                        continue;
                    }
                    double delta = contrast(pixels, width, x, y, dx, dy, 0, step);
                    if (delta > 4) {
                        supported++;
                    }
                    strength += Math.max(0, Math.min(42, delta));
                }
                double score = strength / 32 - distance * 0.25 - diameter * 0.17;
                if (supported < 23) {
                    edgeRejected++;
                    continue;
                }
                candidates++;
                if (score > bestScore) {
                    best = new Bore(cx + left, cy + top, major, minor, angle);
                    bestScore = score;
                }
            }
        }
        if (inspection != null) {
            inspection.clippedOrArea = clippedOrArea;
            inspection.outsideSearch = outsideSearch;
            inspection.geometryRejected = geometryRejected;
            inspection.edgeRejected = edgeRejected;
            inspection.candidates = candidates;
        }
        return best;
    }

    private static int enqueue(int position, boolean[] dark, int[] queue, int count) {
        if (dark[position]) {
            dark[position] = false;
            queue[count++] = position;
        }
        return count;
    }

    private static final class Bore {
        final double x;
        final double y;
        final double majorRadius;
        final double minorRadius;
        final double angle;

        Bore(double x, double y, double majorRadius, double minorRadius, double angle) {
            this.x = x;
            this.y = y;
            this.majorRadius = majorRadius;
            this.minorRadius = minorRadius;
            this.angle = angle;
        }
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
