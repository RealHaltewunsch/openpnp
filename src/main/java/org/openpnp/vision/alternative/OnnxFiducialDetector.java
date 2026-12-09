package org.openpnp.vision.alternative;

import java.awt.image.BufferedImage;
import java.io.IOException;
import java.nio.FloatBuffer;
import java.util.Map;

import ai.onnxruntime.OnnxTensor;
import ai.onnxruntime.OrtEnvironment;
import ai.onnxruntime.OrtException;
import ai.onnxruntime.OrtSession;

/** Runs the Datum PCB feedback model using the same FID1 window as the offline replay. */
final class OnnxFiducialDetector implements AutoCloseable {
    static final String MODEL = "datum-feedback-20261204-144342";
    static final int CROP_SIZE = 1024;
    static final int INPUT_SIZE = 448;
    private static final int AREA = INPUT_SIZE * INPUT_SIZE;
    static final int HEATMAP_SIZE = INPUT_SIZE / 2;
    private static final double SCALE = (double) CROP_SIZE / INPUT_SIZE;
    private static final double RADIUS = 88;
    private static final Resample[] FILTERS = filters();
    private static final int[] DARKEN = darkeningTable();

    static final class Prediction {
        final double x;
        final double y;
        final float peak;
        final boolean accepted;

        Prediction(double x, double y, float peak, boolean accepted) {
            this.x = x;
            this.y = y;
            this.peak = peak;
            this.accepted = accepted;
        }
    }

    private static final class Resample {
        final int first;
        final double[] weights;

        Resample(int first, double[] weights) {
            this.first = first;
            this.weights = weights;
        }
    }

    private final OrtEnvironment environment;
    private final OrtSession session;

    OnnxFiducialDetector() throws OrtException, IOException {
        environment = OrtEnvironment.getEnvironment();
        try (var weights = getClass().getResourceAsStream("datum-homing.onnx");
                var options = new OrtSession.SessionOptions()) {
            if (weights == null) {
                throw new IOException("Bundled Datum PCB homing model is missing.");
            }
            options.setIntraOpNumThreads(2);
            options.setInterOpNumThreads(1);
            session = environment.createSession(weights.readAllBytes(), options);
        }
    }

    Prediction analyze(BufferedImage image, double expectedX, double expectedY) throws OrtException {
        return analyze(image, expectedX, expectedY, false, false);
    }

    Prediction analyze(BufferedImage image, double expectedX, double expectedY, boolean rotate180,
            boolean grayscale) throws OrtException {
        return analyze(image, expectedX, expectedY, rotate180, grayscale, false);
    }

    Prediction analyze(BufferedImage image, double expectedX, double expectedY, boolean rotate180,
            boolean grayscale, boolean darken) throws OrtException {
        int left = (int) Math.rint(expectedX) - CROP_SIZE / 2;
        int top = (int) Math.rint(expectedY) - CROP_SIZE / 2;
        try (var input = OnnxTensor.createTensor(environment, FloatBuffer.wrap(tensor(image, left, top, rotate180, grayscale, darken)),
                new long[] {1, 3, INPUT_SIZE, INPUT_SIZE});
                var result = session.run(Map.of("image", input))) {
            var logits = (float[][][][]) result.get("landmark_logits").orElseThrow().getValue();
            if (logits.length != 1 || logits[0].length != 5) {
                throw new IllegalStateException("Unexpected Datum PCB model output.");
            }
            if (!rotate180) {
                return decode(logits[0][0], left, top, image.getWidth(), image.getHeight());
            }
            Prediction rotated = decode(logits[0][0], 0, 0, CROP_SIZE, CROP_SIZE);
            double x = left + CROP_SIZE - 1 - rotated.x;
            double y = top + CROP_SIZE - 1 - rotated.y;
            return new Prediction(x, y, rotated.peak, rotated.accepted
                    && x >= 0 && x < image.getWidth() && y >= 0 && y < image.getHeight());
        }
    }

    static Prediction decode(float[][] field, int left, int top, int width, int height) {
        if (field.length != HEATMAP_SIZE) {
            throw new IllegalStateException("Unexpected FID1 heatmap height.");
        }
        float peak = Float.NEGATIVE_INFINITY;
        int bestX = 0;
        int bestY = 0;
        for (int y = 0; y < HEATMAP_SIZE; y++) {
            if (field[y].length != HEATMAP_SIZE) {
                throw new IllegalStateException("Unexpected FID1 heatmap width.");
            }
            for (int x = 0; x < HEATMAP_SIZE; x++) {
                float value = field[y][x];
                if (!Float.isFinite(value)) {
                    throw new IllegalStateException("Nonfinite FID1 heatmap value.");
                }
                if (inWindow(x, y) && value > peak) {
                    peak = value;
                    bestX = x;
                    bestY = y;
                }
            }
        }
        double x = left + (2 * (bestX + refinement(field, bestX, bestY, 1, 0)) + .5) * SCALE - .5;
        double y = top + (2 * (bestY + refinement(field, bestX, bestY, 0, 1)) + .5) * SCALE - .5;
        return new Prediction(x, y, peak, peak >= 0 && x >= 0 && x < width && y >= 0 && y < height);
    }

    private static boolean inWindow(int x, int y) {
        double dx = (x + .5 - HEATMAP_SIZE / 2.0) * 2 * SCALE;
        double dy = (y + .5 - HEATMAP_SIZE / 2.0) * 2 * SCALE;
        return dx * dx + dy * dy <= RADIUS * RADIUS;
    }

    private static double refinement(float[][] field, int x, int y, int dx, int dy) {
        if (!inWindow(x - dx, y - dy) || !inWindow(x + dx, y + dy)) {
            return 0;
        }
        double before = field[y - dy][x - dx];
        double after = field[y + dy][x + dx];
        double curvature = before + after - 2 * (double) field[y][x];
        return curvature < 0 ? Math.max(-.5, Math.min(.5, .5 * (before - after) / curvature)) : 0;
    }

    /** Black-padded RGB crop and separable Lanczos-3, as in the training preprocessing. */
    private static float[] tensor(BufferedImage image, int left, int top, boolean rotate180,
            boolean grayscale, boolean darken) {
        int[] pixels = new int[CROP_SIZE * CROP_SIZE];
        int x = Math.max(left, 0);
        int y = Math.max(top, 0);
        int width = Math.min(image.getWidth(), left + CROP_SIZE) - x;
        int height = Math.min(image.getHeight(), top + CROP_SIZE) - y;
        if (width > 0 && height > 0) {
            image.getRGB(x, y, width, height, pixels, (y - top) * CROP_SIZE + x - left, CROP_SIZE);
        }
        if (grayscale) {
            for (int i = 0; i < pixels.length; i++) {
                int rgb = pixels[i];
                int levels = (299 * ((rgb >>> 16) & 255) + 587 * ((rgb >>> 8) & 255)
                        + 114 * (rgb & 255) + 500) / 1000;
                pixels[i] = levels * 0x010101;
            }
        }
        if (darken) {
            for (int i = 0; i < pixels.length; i++) {
                int rgb = pixels[i];
                pixels[i] = DARKEN[(rgb >>> 16) & 255] << 16
                        | DARKEN[(rgb >>> 8) & 255] << 8 | DARKEN[rgb & 255];
            }
        }
        if (rotate180) {
            for (int i = 0, j = pixels.length - 1; i < j; i++, j--) {
                int pixel = pixels[i];
                pixels[i] = pixels[j];
                pixels[j] = pixel;
            }
        }
        float[] tensor = new float[3 * AREA];
        int[] horizontal = new int[CROP_SIZE * INPUT_SIZE];
        for (int channel = 0; channel < 3; channel++) {
            int shift = 16 - 8 * channel;
            for (int row = 0; row < CROP_SIZE; row++) {
                for (int col = 0; col < INPUT_SIZE; col++) {
                    Resample filter = FILTERS[col];
                    int start = row * CROP_SIZE + filter.first;
                    double value = 0;
                    for (int tap = 0; tap < filter.weights.length; tap++) {
                        value += ((pixels[start + tap] >> shift) & 255) * filter.weights[tap];
                    }
                    horizontal[row * INPUT_SIZE + col] = roundChannel(value);
                }
            }
            for (int row = 0; row < INPUT_SIZE; row++) {
                Resample filter = FILTERS[row];
                for (int col = 0; col < INPUT_SIZE; col++) {
                    double value = 0;
                    for (int tap = 0; tap < filter.weights.length; tap++) {
                        value += horizontal[(filter.first + tap) * INPUT_SIZE + col] * filter.weights[tap];
                    }
                    tensor[channel * AREA + row * INPUT_SIZE + col] = roundChannel(value) / 255f;
                }
            }
        }
        return tensor;
    }

    private static int[] darkeningTable() {
        int[] levels = new int[256];
        for (int i = 0; i < levels.length; i++) {
            levels[i] = roundChannel(255 * Math.pow(i / 255.0, 1.3));
        }
        return levels;
    }

    private static int roundChannel(double value) {
        return (int) Math.max(0, Math.min(255, Math.round(value)));
    }

    private static Resample[] filters() {
        Resample[] filters = new Resample[INPUT_SIZE];
        for (int index = 0; index < INPUT_SIZE; index++) {
            double center = (index + .5) * SCALE;
            int first = Math.max(0, (int) (center - 3 * SCALE + .5));
            int end = Math.min(CROP_SIZE, (int) (center + 3 * SCALE + .5));
            double[] weights = new double[end - first];
            double sum = 0;
            for (int tap = 0; tap < weights.length; tap++) {
                double position = (first + tap + .5 - center) / SCALE;
                weights[tap] = Math.abs(position) < 3 ? sinc(position) * sinc(position / 3) : 0;
                sum += weights[tap];
            }
            for (int tap = 0; tap < weights.length; tap++) {
                weights[tap] /= sum;
            }
            filters[index] = new Resample(first, weights);
        }
        return filters;
    }

    private static double sinc(double x) {
        return x == 0 ? 1 : Math.sin(Math.PI * x) / (Math.PI * x);
    }

    @Override
    public void close() throws OrtException {
        session.close();
    }
}
