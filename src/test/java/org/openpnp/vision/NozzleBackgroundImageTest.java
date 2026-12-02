package org.openpnp.vision;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.awt.image.BufferedImage;
import java.util.Random;

import org.junit.jupiter.api.Test;
import org.opencv.core.Mat;
import org.opencv.core.Point;
import org.opencv.core.Scalar;
import org.opencv.core.Size;
import org.opencv.imgproc.Imgproc;
import org.openpnp.util.OpenCvUtils;

class NozzleBackgroundImageTest {
    @Test
    void matchesPreviousPreparationOnColorImageIncludingMaskAndBorders() {
        nu.pattern.OpenCV.loadLocally();
        int width = 64;
        int height = 49;
        var source = new BufferedImage(width, height, BufferedImage.TYPE_INT_RGB);
        var random = new Random(11);
        for (int y = 0; y < height; y++) {
            for (int x = 0; x < width; x++) {
                source.setRGB(x, y, random.nextInt());
            }
        }
        int originalCenter = source.getRGB(4, 25);
        for (int kernel : new int[] {1, 3, 5, 7, 9, 15, 23}) {
            Mat reference = OpenCvUtils.toMat(source);
            Mat referenceHsv = new Mat();
            Mat preparedRgb = null;
            try {
                Imgproc.circle(reference, new Point(4, 25), 8, Scalar.all(0), Imgproc.FILLED);
                Imgproc.GaussianBlur(reference, reference, new Size(kernel, kernel), 0);
                var actualRgb = NozzleBackgroundImage.maskAndBlur(source, 4, 25, 8, kernel);
                // Compare both HSV conversions on the same RGB pixels. Near black, one
                // step of RGB rounding can change the relative saturation by 255.
                preparedRgb = OpenCvUtils.toMat(actualRgb);
                Imgproc.cvtColor(preparedRgb, referenceHsv, Imgproc.COLOR_BGR2HSV_FULL);
                byte[] expected = new byte[width * height * 3];
                referenceHsv.get(0, 0, expected);
                byte[] actual = NozzleBackgroundImage.toFullHsv(actualRgb);
                int maxRgbError = 0;
                int maxSaturationError = 0;
                int maxHueError = 0;
                int maxValueError = 0;
                byte[] expectedRgb = new byte[width * height * 3];
                reference.get(0, 0, expectedRgb);
                for (int i = 0; i < width * height; i++) {
                    int rgb = actualRgb.getRGB(i % width, i / width);
                    for (int channel = 0; channel < 3; channel++) {
                        int difference = ((rgb >>> (8 * channel)) & 255) - (expectedRgb[3 * i + channel] & 255);
                        maxRgbError = Math.max(maxRgbError, Math.abs(difference));
                    }
                    maxValueError = Math.max(maxValueError,
                            Math.abs((expected[3 * i + 2] & 255) - (actual[3 * i + 2] & 255)));
                    int saturation = expected[3 * i + 1] & 255;
                    maxSaturationError = Math.max(maxSaturationError,
                            Math.abs(saturation - (actual[3 * i + 1] & 255)));
                    // Hue is only meaningful for well-saturated colors.
                    if (saturation >= 80) {
                        int distance = Math.abs((expected[3 * i] & 255) - (actual[3 * i] & 255));
                        maxHueError = Math.max(maxHueError, Math.min(distance, 256 - distance));
                    }
                }
                assertTrue(maxRgbError <= 2, "RGB kernel " + kernel + ": " + maxRgbError);
                assertEquals(0, maxValueError, "value kernel " + kernel);
                assertTrue(maxSaturationError <= 1, "saturation kernel " + kernel + ": " + maxSaturationError);
                assertTrue(maxHueError <= 1, "hue kernel " + kernel + ": " + maxHueError);
                assertEquals(originalCenter, source.getRGB(4, 25));
            }
            finally {
                reference.release();
                referenceHsv.release();
                if (preparedRgb != null) {
                    preparedRgb.release();
                }
            }
        }
    }

    @Test
    void handlesSinglePixelAndFullHueRange() {
        var image = new BufferedImage(1, 1, BufferedImage.TYPE_INT_RGB);
        image.setRGB(0, 0, 0x00ff0001);
        var filtered = NozzleBackgroundImage.maskAndBlur(image, 0, 0, -1, 9);
        byte[] hsv = NozzleBackgroundImage.toFullHsv(filtered);
        assertEquals(0xff0001, filtered.getRGB(0, 0) & 0x00ffffff);
        assertEquals(0, hsv[0] & 255);
        assertEquals(255, hsv[1] & 255);
        assertEquals(255, hsv[2] & 255);
    }
}
