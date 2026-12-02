package org.openpnp.vision;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

import org.opencv.core.Core;
import org.opencv.core.CvType;
import org.opencv.core.Mat;
import org.opencv.core.MatOfPoint;
import org.opencv.core.MatOfPoint2f;
import org.opencv.core.Point;
import org.opencv.core.Rect;
import org.opencv.core.RotatedRect;
import org.opencv.core.Size;
import org.opencv.imgproc.Imgproc;

/** Measures an empty nozzle in original image pixels. Search bounds refer to the inspection plane. */
public final class NozzleGeometry {
    private static final int RAYS = 96;
    private static final int MIN_RAYS = 60;
    private static final double[] DX = new double[RAYS];
    private static final double[] DY = new double[RAYS];

    static {
        for (int ray = 0; ray < RAYS; ray++) {
            double angle = 2 * Math.PI * ray / RAYS;
            DX[ray] = Math.cos(angle);
            DY[ray] = Math.sin(angle);
        }
    }

    private NozzleGeometry() {
    }

    public static final class Edge {
        public final RotatedRect ellipse;
        public final double coverage;
        public final double medianResidualPx;

        private Edge(RotatedRect ellipse, double coverage, double medianResidualPx) {
            this.ellipse = ellipse;
            this.coverage = coverage;
            this.medianResidualPx = medianResidualPx;
        }

        public double diameterPx() {
            return (ellipse.size.width + ellipse.size.height) / 2;
        }
    }

    public static final class Measurement {
        public final Edge bore;
        public final Edge outer;

        private Measurement(Edge bore, Edge outer) {
            this.bore = bore;
            this.outer = outer;
        }
    }

    /**
     * Finds the bore and, when requested, the outer edge near the given nominal image center.
     * Each edge can be absent independently. OpenCV BGR or 8-bit grayscale input is supported.
     */
    public static Measurement measure(Mat image, Point nominal, int centerSearchPx,
            int minBorePx, int maxBorePx, int minOuterPx, int maxOuterPx) {
        if (minBorePx < 4 || maxBorePx < minBorePx || centerSearchPx < 1
                || (maxOuterPx != 0 && (minOuterPx <= minBorePx || maxOuterPx < minOuterPx))) {
            throw new IllegalArgumentException("Invalid nozzle search ranges");
        }
        if (image.empty() || image.depth() != CvType.CV_8U
                || (image.channels() != 1 && image.channels() != 3)
                || nominal.x < 0 || nominal.y < 0 || nominal.x >= image.cols() || nominal.y >= image.rows()) {
            return new Measurement(null, null);
        }

        int half = centerSearchPx + Math.max(maxBorePx, maxOuterPx) / 2 + 24;
        int left = Math.max(0, (int) nominal.x - half);
        int top = Math.max(0, (int) nominal.y - half);
        int right = Math.min(image.cols(), (int) nominal.x + half + 1);
        int bottom = Math.min(image.rows(), (int) nominal.y + half + 1);
        if (right <= left || bottom <= top) {
            return new Measurement(null, null);
        }
        Mat crop = image.submat(top, bottom, left, right);
        Mat green = new Mat();
        Mat outerChannel = new Mat();
        try {
            if (crop.channels() == 3) {
                Core.extractChannel(crop, green, 1);
            }
            else {
                crop.copyTo(green);
            }
            Point local = new Point(nominal.x - left, nominal.y - top);
            Edge bore = findBore(new Pixels(green), green, local, centerSearchPx, minBorePx, maxBorePx);
            Edge outer = null;
            if (bore != null && maxOuterPx > 0) {
                if (crop.channels() == 3) {
                    Core.extractChannel(crop, outerChannel, 2);
                    Core.addWeighted(green, 0.7, outerChannel, 0.3, 0, outerChannel);
                }
                else {
                    green.copyTo(outerChannel);
                }
                outer = findOuter(new Pixels(outerChannel), bore.ellipse.center, minOuterPx, maxOuterPx);
            }
            translate(bore, left, top);
            translate(outer, left, top);
            return new Measurement(bore, outer);
        }
        finally {
            crop.release();
            green.release();
            outerChannel.release();
        }
    }

    private static void translate(Edge edge, int left, int top) {
        if (edge != null) {
            edge.ellipse.center.x += left;
            edge.ellipse.center.y += top;
        }
    }

    private static Edge findBore(Pixels pixels, Mat green, Point nominal, int search,
            int minimum, int maximum) {
        int half = search + maximum / 2 + 2;
        int left = Math.max(0, (int) nominal.x - half);
        int top = Math.max(0, (int) nominal.y - half);
        int right = Math.min(green.cols(), (int) nominal.x + half + 1);
        int bottom = Math.min(green.rows(), (int) nominal.y + half + 1);
        Mat roi = green.submat(top, bottom, left, right);
        Mat smooth = new Mat();
        Mat mask = new Mat();
        Mat hierarchy = new Mat();
        Edge best = null;
        double bestScore = Double.NEGATIVE_INFINITY;
        try {
            Imgproc.GaussianBlur(roi, smooth, new Size(5, 5), 0.9);
            for (int threshold = 85; threshold <= 205; threshold += 15) {
                Imgproc.threshold(smooth, mask, threshold, 255, Imgproc.THRESH_BINARY_INV);
                List<MatOfPoint> contours = new ArrayList<>();
                try {
                    Imgproc.findContours(mask, contours, hierarchy, Imgproc.RETR_EXTERNAL,
                            Imgproc.CHAIN_APPROX_NONE, new Point(left, top));
                    for (MatOfPoint contour : contours) {
                        Rect bounds = Imgproc.boundingRect(contour);
                        if (contour.rows() < 12 || Math.min(bounds.width, bounds.height) < minimum * 0.78
                                || Math.max(bounds.width, bounds.height) > maximum * 1.24) {
                            continue;
                        }
                        RotatedRect seed = ellipse(Arrays.asList(contour.toArray()));
                        double d = diameter(seed);
                        double distance = distance(seed.center, nominal);
                        double ellipseArea = Math.PI * seed.size.area() / 4;
                        if (d < minimum || d > maximum || aspect(seed) < 0.78 || distance > search
                                || Math.abs(Imgproc.contourArea(contour) - ellipseArea) > 0.22 * ellipseArea) {
                            continue;
                        }
                        double r = d / 2;
                        double[] delta = contrasts(pixels, seed.center, r, Math.max(2, Math.min(5, r * 0.18)));
                        double strength = median(delta);
                        long supported = Arrays.stream(delta).filter(v -> v > 4).count();
                        if (strength < 8 || supported < 66) {
                            continue;
                        }
                        // Cap the contrast contribution so a strong bevel cannot win on brightness alone.
                        double score = Math.min(strength, 42) - distance * 0.25 - d * 0.17;
                        if (score > bestScore) {
                            Edge edge = refine(pixels, seed.center, r, Math.max(2, r * 0.12),
                                    Math.max(2, Math.min(4, r * 0.12)), 0.82);
                            if (edge != null && edge.diameterPx() >= minimum && edge.diameterPx() <= maximum) {
                                best = edge;
                                bestScore = score;
                            }
                        }
                    }
                }
                finally {
                    contours.forEach(Mat::release);
                }
            }
        }
        finally {
            roi.release();
            smooth.release();
            mask.release();
            hierarchy.release();
        }
        return best;
    }

    private static Edge findOuter(Pixels pixels, Point center, int minimum, int maximum) {
        double bestRadius = 0;
        double bestScore = 7;
        for (int radius = (minimum + 1) / 2; radius <= maximum / 2; radius += 2) {
            double[] values = contrasts(pixels, center, radius, 10);
            long supported = Arrays.stream(values).filter(v -> v > 10).count();
            if (supported < 48) {
                continue;
            }
            double score = Arrays.stream(values).map(v -> Math.min(48, v)).average().orElse(0);
            if (score > bestScore) {
                bestRadius = radius;
                bestScore = score;
            }
        }
        if (bestRadius == 0) {
            return null;
        }
        Edge result = refine(pixels, center, bestRadius, 20, 6, 0.87);
        if (result == null || result.diameterPx() < minimum || result.diameterPx() > maximum) {
            return null;
        }
        return result;
    }

    private static Edge refine(Pixels pixels, Point center, double radius, double window,
            double span, double minimumAspect) {
        double[] radial = new double[RAYS];
        double[] scores = new double[RAYS];
        Arrays.fill(scores, Double.NEGATIVE_INFINITY);
        double start = Math.max(2, radius - window);
        double end = radius + window;
        for (double r = start; r <= end; r += 1) {
            for (int ray = 0; ray < RAYS; ray++) {
                double score = pixels.contrast(center, ray, r, span);
                if (score > scores[ray]) {
                    scores[ray] = score;
                    radial[ray] = r;
                }
            }
        }
        double cutoff = Math.max(7, median(scores) * 0.35);
        double[] supportedRadii = new double[RAYS];
        int supported = 0;
        for (int ray = 0; ray < RAYS; ray++) {
            if (scores[ray] >= cutoff) {
                // A step edge gives a plateau when the two samples straddle it.
                // Its midpoint avoids a diameter bias toward the first maximum.
                double low = radial[ray];
                double high = radial[ray];
                double plateau = 0.88 * scores[ray];
                while (low - 1 >= start && pixels.contrast(center, ray, low - 1, span) >= plateau) {
                    low--;
                }
                while (high + 1 <= end && pixels.contrast(center, ray, high + 1, span) >= plateau) {
                    high++;
                }
                radial[ray] = (low + high) / 2;
                supportedRadii[supported++] = radial[ray];
            }
        }
        if (supported < MIN_RAYS) {
            return null;
        }
        double middleRadius = median(Arrays.copyOf(supportedRadii, supported));
        List<Point> points = new ArrayList<>();
        for (int ray = 0; ray < RAYS; ray++) {
            double r = radial[ray];
            if (scores[ray] >= cutoff && Math.abs(r - middleRadius) <= Math.max(4, radius * 0.1)) {
                points.add(new Point(center.x + r * DX[ray], center.y + r * DY[ray]));
            }
        }
        if (points.size() < MIN_RAYS) {
            return null;
        }
        RotatedRect first = ellipse(points);
        if (!valid(first)) {
            return null;
        }
        double residualLimit = Math.min(Math.max(2.5, diameter(first) * 0.025),
                Math.max(1.7, median(residuals(points, first)) * 2.5));
        points.removeIf(point -> residual(point, first) > residualLimit);
        if (points.size() < MIN_RAYS) {
            return null;
        }
        RotatedRect fitted = ellipse(points);
        if (!valid(fitted) || aspect(fitted) < minimumAspect
                || distance(fitted.center, center) > Math.max(5, radius * 0.14)) {
            return null;
        }
        return new Edge(fitted, (double) points.size() / RAYS, median(residuals(points, fitted)));
    }

    private static double[] contrasts(Pixels pixels, Point center, double radius, double span) {
        double[] values = new double[RAYS];
        for (int ray = 0; ray < RAYS; ray++) {
            values[ray] = pixels.contrast(center, ray, radius, span);
        }
        return values;
    }

    private static double[] residuals(List<Point> points, RotatedRect e) {
        return points.stream().mapToDouble(point -> residual(point, e)).toArray();
    }

    private static double residual(Point point, RotatedRect e) {
        double x = point.x - e.center.x;
        double y = point.y - e.center.y;
        double theta = Math.toRadians(e.angle);
        double u = (x * Math.cos(theta) + y * Math.sin(theta)) * 2 / e.size.width;
        double v = (-x * Math.sin(theta) + y * Math.cos(theta)) * 2 / e.size.height;
        return Math.abs(Math.hypot(u, v) - 1) * diameter(e) / 2;
    }

    private static RotatedRect ellipse(List<Point> points) {
        MatOfPoint2f coordinates = new MatOfPoint2f(points.toArray(new Point[0]));
        try {
            return Imgproc.fitEllipse(coordinates);
        }
        finally {
            coordinates.release();
        }
    }

    private static boolean valid(RotatedRect e) {
        return Double.isFinite(e.center.x) && Double.isFinite(e.center.y)
                && Double.isFinite(diameter(e)) && Math.min(e.size.width, e.size.height) > 0;
    }

    private static double diameter(RotatedRect e) {
        return (e.size.width + e.size.height) / 2;
    }

    private static double aspect(RotatedRect e) {
        return Math.min(e.size.width, e.size.height) / Math.max(e.size.width, e.size.height);
    }

    private static double distance(Point a, Point b) {
        return Math.hypot(a.x - b.x, a.y - b.y);
    }

    private static double median(double[] a) {
        Arrays.sort(a);
        return (a[(a.length - 1) / 2] + a[a.length / 2]) / 2;
    }

    private static final class Pixels {
        private final int width;
        private final int height;
        private final byte[] samples;

        private Pixels(Mat source) {
            width = source.cols();
            height = source.rows();
            samples = new byte[width * height];
            source.get(0, 0, samples);
        }

        private double contrast(Point center, int ray, double radius, double span) {
            double inner = radius - span;
            double outer = radius + span;
            double a = at(center.x + inner * DX[ray], center.y + inner * DY[ray]);
            double b = at(center.x + outer * DX[ray], center.y + outer * DY[ray]);
            return Double.isNaN(a) || Double.isNaN(b) ? -55 : b - a;
        }

        private double at(double x, double y) {
            if (x < 0 || y < 0 || x >= width - 1 || y >= height - 1) {
                return Double.NaN;
            }
            int ix = (int) x;
            int iy = (int) y;
            double dx = x - ix;
            double dy = y - iy;
            int index = iy * width + ix;
            double top = (samples[index] & 255) * (1 - dx) + (samples[index + 1] & 255) * dx;
            int lower = index + width;
            double bottom = (samples[lower] & 255) * (1 - dx) + (samples[lower + 1] & 255) * dx;
            return top * (1 - dy) + bottom * dy;
        }
    }
}
