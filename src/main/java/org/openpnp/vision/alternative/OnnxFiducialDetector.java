package org.openpnp.vision.alternative;

import java.awt.image.BufferedImage;
import java.nio.FloatBuffer;
import java.io.IOException;

import ai.onnxruntime.OnnxTensor;
import ai.onnxruntime.OrtEnvironment;
import ai.onnxruntime.OrtException;
import ai.onnxruntime.OrtSession;

/** Input and output coordinates follow the offline fiducial benchmark. */
final class OnnxFiducialDetector implements AutoCloseable {
    static final int SIZE = 256;
    private static final int AREA = SIZE * SIZE;
    private static final int STRIDE = 2;
    static final int HEATMAP_SIZE = SIZE / STRIDE;

    static final class Crop {
        final int left;
        final int top;
        final int frameWidth;
        final int frameHeight;
        final int x;
        final int y;
        final int width;
        final int height;
        final int[] rgb;

        Crop(BufferedImage frame, double expectedX, double expectedY) {
            left = (int) Math.rint(expectedX) - SIZE / 2;
            top = (int) Math.rint(expectedY) - SIZE / 2;
            frameWidth = frame.getWidth();
            frameHeight = frame.getHeight();
            x = Math.max(0, left);
            y = Math.max(0, top);
            width = Math.min(frameWidth, left + SIZE) - x;
            height = Math.min(frameHeight, top + SIZE) - y;
            rgb = width > 0 && height > 0 ? frame.getRGB(x, y, width, height, null, 0, width) : new int[0];
        }

        float[] tensor() {
            float[] values = new float[3 * AREA];
            for (int row = 0; row < height; row++) {
                int target = (y - top + row) * SIZE + x - left;
                for (int col = 0; col < width; col++) {
                    int color = rgb[row * width + col];
                    int index = target + col;
                    values[index] = ((color >>> 16) & 255) / 255f;
                    values[AREA + index] = ((color >>> 8) & 255) / 255f;
                    values[2 * AREA + index] = (color & 255) / 255f;
                }
            }
            return values;
        }


    }

    static final class Prediction {
        final int x;
        final int y;
        final float visibility;
        final float peak;
        final boolean accepted;
        final long tensorPrepNs;
        final long inferenceNs;

        Prediction(Crop crop, int x, int y, float visibility, float peak, long tensorPrepNs, long inferenceNs) {
            this.x = crop.left + STRIDE * x;
            this.y = crop.top + STRIDE * y;
            this.visibility = visibility;
            this.peak = peak;
            this.tensorPrepNs = tensorPrepNs;
            this.inferenceNs = inferenceNs;
            accepted = visibility >= 0 && peak >= 0
                    && this.x >= 0 && this.x < crop.frameWidth && this.y >= 0 && this.y < crop.frameHeight;
        }
    }

    private final OrtEnvironment environment;
    private final OrtSession session;

    OnnxFiducialDetector() throws OrtException, IOException {
        environment = OrtEnvironment.getEnvironment();
        try (var weights = getClass().getResourceAsStream("homing-fiducial.onnx");
                OrtSession.SessionOptions options = new OrtSession.SessionOptions()) {
            if (weights == null) {
                throw new IOException("Bundled visual homing model is missing.");
            }
            options.setIntraOpNumThreads(2);
            options.setInterOpNumThreads(1);
            session = environment.createSession(weights.readAllBytes(), options);
        }
    }

    Prediction analyze(Crop crop) throws OrtException {
        long tensorStart = System.nanoTime();
        try (OnnxTensor input = OnnxTensor.createTensor(environment, FloatBuffer.wrap(crop.tensor()),
                new long[] {1, 3, SIZE, SIZE})) {
            long inferenceStart = System.nanoTime();
            try (OrtSession.Result result = session.run(java.util.Map.of("image", input))) {
                long inferenceNs = System.nanoTime() - inferenceStart;
                return readPrediction(crop, result, inferenceStart - tensorStart, inferenceNs);
            }
        }
    }

    private Prediction readPrediction(Crop crop, OrtSession.Result result, long tensorPrepNs, long inferenceNs)
            throws OrtException {
        float[][] heatmap = ((float[][][][]) result.get("center_logits").orElseThrow().getValue())[0][0];
        float visibility = ((float[]) result.get("visibility_logit").orElseThrow().getValue())[0];
        if (heatmap.length != HEATMAP_SIZE || !Float.isFinite(visibility)) {
            throw new IllegalStateException("Invalid fiducial model output");
        }
        float peak = Float.NEGATIVE_INFINITY;
        int bestX = 0;
        int bestY = 0;
        for (int y = 0; y < HEATMAP_SIZE; y++) {
            if (heatmap[y].length != HEATMAP_SIZE) {
                throw new IllegalStateException("Invalid fiducial heatmap width");
            }
            for (int x = 0; x < HEATMAP_SIZE; x++) {
                float value = heatmap[y][x];
                if (!Float.isFinite(value)) {
                    throw new IllegalStateException("Nonfinite fiducial heatmap value");
                }
                if (value > peak) {
                    peak = value;
                    bestX = x;
                    bestY = y;
                }
            }
        }
        return new Prediction(crop, bestX, bestY, visibility, peak, tensorPrepNs, inferenceNs);
    }

    @Override
    public void close() throws OrtException {
        session.close();
    }
}
