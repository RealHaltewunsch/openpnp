package org.openpnp.machine.reference.feeder;

import java.awt.image.BufferedImage;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.NavigableMap;
import java.util.TreeMap;

import org.opencv.core.Core;
import org.opencv.core.CvType;
import org.opencv.core.Mat;
import org.opencv.core.MatOfPoint;
import org.opencv.core.Point;
import org.opencv.core.Rect;
import org.opencv.core.Size;
import org.opencv.core.Scalar;
import org.opencv.imgproc.Imgproc;
import org.openpnp.util.OpenCvUtils;

/** Detects a sprocket row in a metric image, using both dark and bright hole interiors. */
final class StripTapeHoleDetector {
    private static final double PIXELS_PER_MM = 16;
    private static final double GRID_TOLERANCE_MM = 0.28;
    private static final int MIN_HOLES = 3;

    static final class Row {
        final Point first;
        final Point step;
        final int lastIndex;
        final List<Point> holes;

        Row(Point first, Point step, int lastIndex, List<Point> holes) {
            this.first = first;
            this.step = step;
            this.lastIndex = lastIndex;
            this.holes = holes;
        }

        Point at(double index) {
            return new Point(first.x + index * step.x, first.y + index * step.y);
        }
    }

    private static final class Candidate {
        final Point point;
        final double circularity;

        Candidate(Point point, double circularity) {
            this.point = point;
            this.circularity = circularity;
        }
    }

    /** Returns row coordinates in millimeters from the image's top left. */
    static Row detect(BufferedImage image, double mmPerPixelX, double mmPerPixelY, double diameter,
            double pitch, Point expected, double lateralDistance, double lateralTolerance) {
        return detect(image, mmPerPixelX, mmPerPixelY, diameter, pitch, expected,
                lateralDistance, lateralTolerance, false);
    }

    /** At tape start the camera may be aimed at a pocket or directly at a sprocket hole. */
    static Row detectTapeStart(BufferedImage image, double mmPerPixelX, double mmPerPixelY,
            double diameter, double pitch, Point expected, double lateralDistance, double lateralTolerance) {
        return detect(image, mmPerPixelX, mmPerPixelY, diameter, pitch, expected,
                lateralDistance, lateralTolerance, true);
    }

    private static Row detect(BufferedImage image, double mmPerPixelX, double mmPerPixelY, double diameter,
            double pitch, Point expected, double lateralDistance, double lateralTolerance, boolean allowCenterOnRow) {
        if (!Double.isFinite(mmPerPixelX) || !Double.isFinite(mmPerPixelY)
                || mmPerPixelX <= 0 || mmPerPixelY <= 0) {
            throw new IllegalArgumentException("Invalid camera units per pixel for tape vision.");
        }

        double millimeterWidth = image.getWidth() * mmPerPixelX;
        double millimeterHeight = image.getHeight() * mmPerPixelY;
        double scale = Math.min(PIXELS_PER_MM, 2000 / Math.max(millimeterWidth, millimeterHeight));
        if (diameter * scale < 8) {
            throw new IllegalArgumentException("Tape sprocket holes are too small in the camera image.");
        }
        Point target = new Point(expected.x * mmPerPixelX, expected.y * mmPerPixelY);
        List<Candidate> candidates = findCandidates(image, millimeterWidth, millimeterHeight, diameter, scale);
        return fit(candidates, pitch, target, lateralDistance, lateralTolerance, allowCenterOnRow);
    }

    private static List<Candidate> findCandidates(BufferedImage image, double millimeterWidth,
            double millimeterHeight, double diameter, double scale) {
        Mat source = OpenCvUtils.toMat(image);
        Mat gray = new Mat();
        Mat metric = new Mat();
        Mat smoothed = new Mat();
        Mat background = new Mat();
        Mat contrast = new Mat();
        Mat mask = new Mat();
        Mat hierarchy = new Mat();
        List<Candidate> candidates = new ArrayList<>();
        double diameterPx = diameter * scale;
        try {
            if (source.channels() == 1) {
                source.copyTo(gray);
            }
            else {
                Imgproc.cvtColor(source, gray, source.channels() == 4 ? Imgproc.COLOR_BGRA2GRAY : Imgproc.COLOR_BGR2GRAY);
            }
            Imgproc.resize(gray, metric, new Size(millimeterWidth * scale, millimeterHeight * scale),
                    0, 0, Imgproc.INTER_AREA);
            metric.convertTo(metric, CvType.CV_32F);
            Imgproc.GaussianBlur(metric, smoothed, new Size(0, 0), diameterPx * 0.08);
            Imgproc.GaussianBlur(metric, background, new Size(0, 0), diameterPx * 0.55);
            for (boolean bright : new boolean[] {false, true}) {
                Core.subtract(bright ? smoothed : background, bright ? background : smoothed, contrast);
                for (int threshold : new int[] {4, 8, 15, 26}) {
                    Core.compare(contrast, new Scalar(threshold), mask, Core.CMP_GT);
                    collectContours(mask, hierarchy, candidates, diameterPx, scale);
                }
            }
            // In glossy tape, the local background estimate can include a reflection beside the hole.
            for (int threshold : new int[] {32, 35, 38, 43, 50, 64, 96, 128, 160, 192, 224}) {
                Core.compare(smoothed, new Scalar(threshold), mask, Core.CMP_LT);
                collectContours(mask, hierarchy, candidates, diameterPx, scale);
                if (threshold >= 96) {
                    Core.compare(smoothed, new Scalar(threshold), mask, Core.CMP_GT);
                    collectContours(mask, hierarchy, candidates, diameterPx, scale);
                }
            }
            if (source.channels() >= 3) {
                // Dark holes can reveal a strongly colored tape holder. The green channel
                // retains the dark interior when red illumination lifts it in grayscale.
                Core.extractChannel(source, gray, 1);
                Imgproc.resize(gray, metric, new Size(millimeterWidth * scale, millimeterHeight * scale),
                        0, 0, Imgproc.INTER_AREA);
                Imgproc.GaussianBlur(metric, smoothed, new Size(0, 0), diameterPx * 0.08);
                for (int threshold : new int[] {27, 32, 35, 38, 43}) {
                    Core.compare(smoothed, new Scalar(threshold), mask, Core.CMP_LT);
                    collectContours(mask, hierarchy, candidates, diameterPx, scale);
                }
            }
        }
        finally {
            source.release();
            gray.release();
            metric.release();
            smoothed.release();
            background.release();
            contrast.release();
            mask.release();
            hierarchy.release();
        }
        List<Candidate> unique = new ArrayList<>();
        candidates.sort(Comparator.comparingDouble((Candidate candidate) -> candidate.circularity).reversed());
        for (Candidate candidate : candidates) {
            if (unique.stream().noneMatch(previous -> distance(previous.point, candidate.point) < 0.45)) {
                unique.add(candidate);
            }
        }
        return unique;
    }

    private static void collectContours(Mat mask, Mat hierarchy, List<Candidate> candidates,
            double diameterPx, double scale) {
        List<MatOfPoint> contours = new ArrayList<>();
        try {
            Imgproc.findContours(mask, contours, hierarchy, Imgproc.RETR_EXTERNAL, Imgproc.CHAIN_APPROX_SIMPLE);
            for (MatOfPoint contour : contours) {
                Rect bounds = Imgproc.boundingRect(contour);
                double width = bounds.width / diameterPx;
                double height = bounds.height / diameterPx;
                if (width < 0.53 || width > 1.28 || height < 0.53 || height > 1.28
                        || Math.abs(width - height) > 0.46) {
                    continue;
                }
                double fill = Imgproc.contourArea(contour) / (bounds.width * bounds.height);
                if (fill < 0.47 || fill > 0.89) {
                    continue;
                }
                var moments = Imgproc.moments(contour);
                Point point = new Point(moments.m10 / moments.m00 / scale, moments.m01 / moments.m00 / scale);
                double quality = 1 - Math.abs(width - 1) - Math.abs(height - 1) - Math.abs(fill - Math.PI / 4);
                candidates.add(new Candidate(point, quality));
            }
        }
        finally {
            contours.forEach(Mat::release);
        }
    }

    private static Row fit(List<Candidate> candidates, double pitch, Point expected,
            double lateralDistance, double lateralTolerance, boolean allowCenterOnRow) {
        Row best = null;
        double bestScore = Double.NEGATIVE_INFINITY;
        for (int i = 0; i < candidates.size(); i++) {
            Point a = candidates.get(i).point;
            for (int j = i + 1; j < candidates.size(); j++) {
                Point b = candidates.get(j).point;
                double length = distance(a, b);
                int intervals = (int) Math.round(length / pitch);
                if (intervals < 1 || intervals > 4 || Math.abs(length - intervals * pitch) > GRID_TOLERANCE_MM) {
                    continue;
                }
                double dx = (b.x - a.x) / length;
                double dy = (b.y - a.y) / length;
                double distanceToRow = Math.abs((expected.x - a.x) * dy - (expected.y - a.y) * dx);
                double lateralError = Math.abs(distanceToRow - lateralDistance);
                if (allowCenterOnRow && distanceToRow <= lateralTolerance) {
                    lateralError = Math.min(lateralError, distanceToRow);
                }
                if (lateralError > lateralTolerance) {
                    continue;
                }
                NavigableMap<Integer, Point> inliers = new TreeMap<>();
                double quality = 0;
                for (Candidate candidate : candidates) {
                    Point p = candidate.point;
                    double along = (p.x - a.x) * dx + (p.y - a.y) * dy;
                    int index = (int) Math.round(along / pitch);
                    if (Math.abs(along - index * pitch) <= GRID_TOLERANCE_MM
                            && Math.abs((p.x - a.x) * dy - (p.y - a.y) * dx) <= GRID_TOLERANCE_MM
                            && inliers.putIfAbsent(index, p) == null) {
                        quality += candidate.circularity;
                    }
                }
                if (inliers.size() < MIN_HOLES) {
                    continue;
                }
                // Follow a continuous run near the optical center. A missing hole is allowed.
                int target = (int) Math.round(((expected.x - a.x) * dx + (expected.y - a.y) * dy) / pitch);
                int nearest = inliers.keySet().stream().min(Comparator.comparingInt(k -> Math.abs(k - target))).get();
                if (Math.abs(nearest - target) > 1) {
                    continue;
                }
                NavigableMap<Integer, Point> run = new TreeMap<>();
                int previous = nearest;
                for (int k : inliers.keySet()) {
                    if (k >= nearest && k - previous <= 2) {
                        run.put(k, inliers.get(k));
                        previous = k;
                    }
                }
                previous = nearest;
                for (int k : inliers.descendingKeySet()) {
                    if (k <= nearest && previous - k <= 2) {
                        run.put(k, inliers.get(k));
                        previous = k;
                    }
                }
                if (run.size() < MIN_HOLES) {
                    continue;
                }
                // Pocket drain holes can lie on the same integer grid at 8 mm intervals.
                // Require observed neighbors, rather than inferring the entire 4 mm pitch.
                if (allowCenterOnRow && run.keySet().stream().filter(k -> run.containsKey(k + 1)).count() < 2) {
                    continue;
                }
                double score = run.size() - lateralError * 2 - Math.abs(nearest - target) + quality / inliers.size();
                if (score > bestScore) {
                    best = regress(run);
                    bestScore = score;
                }
            }
        }
        return best;
    }

    private static Row regress(NavigableMap<Integer, Point> points) {
        double meanIndex = points.keySet().stream().mapToInt(Integer::intValue).average().getAsDouble();
        double meanX = points.values().stream().mapToDouble(p -> p.x).average().getAsDouble();
        double meanY = points.values().stream().mapToDouble(p -> p.y).average().getAsDouble();
        double variance = 0;
        double slopeX = 0;
        double slopeY = 0;
        for (var entry : points.entrySet()) {
            double index = entry.getKey() - meanIndex;
            variance += index * index;
            slopeX += index * (entry.getValue().x - meanX);
            slopeY += index * (entry.getValue().y - meanY);
        }
        Point step = new Point(slopeX / variance, slopeY / variance);
        int first = points.firstKey();
        int last = points.lastKey();
        return new Row(new Point(meanX + (first - meanIndex) * step.x, meanY + (first - meanIndex) * step.y),
                step, last - first, new ArrayList<>(points.values()));
    }

    private static double distance(Point a, Point b) {
        return Math.hypot(a.x - b.x, a.y - b.y);
    }
}
