package org.openpnp.vision.alternative;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.awt.image.BufferedImage;
import java.util.Arrays;

import org.junit.jupiter.api.Test;

public class OnnxFiducialDetectorTest {
    private float[][] negativeHeatmap() {
        int size = OnnxFiducialDetector.HEATMAP_SIZE;
        float[][] field = new float[size][size];
        for (float[] row : field) {
            Arrays.fill(row, -5);
        }
        return field;
    }

    @Test
    public void ignoresDistractorOutsideHomingWindowAndMapsSubpixelPeak() {
        float[][] field = negativeHeatmap();
        field[20][20] = 9;
        field[112][112] = 4;
        field[112][111] = 1;
        field[112][113] = 3;
        var found = OnnxFiducialDetector.decode(field, 200, 300, 2048, 2048);
        assertTrue(found.accepted);
        assertEquals(4, found.peak, 0);
        assertEquals(713.785714, found.x, .000001);
        assertEquals(812.642857, found.y, .000001);
    }

    @Test
    public void rejectsWhenOnlyOutOfWindowPeakIsPositive() {
        float[][] field = negativeHeatmap();
        field[20][20] = 9;
        assertFalse(OnnxFiducialDetector.decode(field, 0, 0, 2048, 2048).accepted);
    }

    @Test
    public void loadsBundledModelAndRejectsAnEmptyBlackFrame() throws Exception {
        BufferedImage empty = new BufferedImage(600, 500, BufferedImage.TYPE_INT_RGB);
        try (var detector = new OnnxFiducialDetector()) {
            assertFalse(detector.analyze(empty, 300, 250).accepted);
        }
    }
}
