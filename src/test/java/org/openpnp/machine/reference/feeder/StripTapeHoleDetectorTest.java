package org.openpnp.machine.reference.feeder;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.image.BufferedImage;
import java.io.File;
import javax.imageio.ImageIO;

import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;
import org.opencv.core.Point;

public class StripTapeHoleDetectorTest {
    @BeforeAll
    public static void loadOpenCv() {
        nu.pattern.OpenCV.loadLocally();
    }

    @Test
    public void detectsDarkAndBrightRowsWithMissingHoleAndOffGridDistractor() {
        for (boolean bright : new boolean[] {false, true}) {
            BufferedImage image = new BufferedImage(600, 450, BufferedImage.TYPE_3BYTE_BGR);
            draw(image, bright, true);
            StripTapeHoleDetector.Row row = StripTapeHoleDetector.detect(image, 0.05, 0.0625, 1.5, 4,
                    new Point(290, 223), 5.5, 1.0);
            assertNotNull(row);
            assertEquals(5, row.holes.size());
            assertEquals(5, row.lastIndex);
            assertEquals(4, Math.hypot(row.step.x, row.step.y), 0.06);
            assertEquals(9, row.first.x, 0.1);
        }
    }

    @Test
    public void rejectsCirclesWithoutAConsistentSprocketPitch() {
        BufferedImage image = new BufferedImage(600, 450, BufferedImage.TYPE_3BYTE_BGR);
        draw(image, false, false);
        assertNull(StripTapeHoleDetector.detect(image, 0.05, 0.0625, 1.5, 4,
                new Point(290, 223), 5.5, 1.0));
    }

    @Test
    public void replaysTapeScreenshotWhenProvided() throws Exception {
        String screenshot = System.getProperty("stripTapeScreenshot");
        org.junit.jupiter.api.Assumptions.assumeTrue(screenshot != null);
        BufferedImage image = ImageIO.read(new File(screenshot)).getSubimage(288, 62, 1626, 943);
        StripTapeHoleDetector.Row row = StripTapeHoleDetector.detect(image, 4.0 / 74, 4.0 / 74, 1.5, 4,
                new Point(811, 471), 5.5, 1.75);
        assertNotNull(row);
        System.out.printf("Tape screenshot: %d holes, pitch %.3f mm%n",
                row.holes.size(), Math.hypot(row.step.x, row.step.y));
        assertTrue(row.holes.size() >= 5);
        for (Point hole : row.holes) {
            assertEquals((1018 - 288) * 4.0 / 74, hole.x, 0.55);
        }
    }

    @Test
    public void replaysTapeStartAimedAtSprocketHoleWhenProvided() throws Exception {
        String screenshot = System.getProperty("stripTapeStartScreenshot");
        org.junit.jupiter.api.Assumptions.assumeTrue(screenshot != null);
        BufferedImage image = ImageIO.read(new File(screenshot)).getSubimage(0, 0, 1277, 738);
        double scale = 4.0 / 88;
        Point anchor = new Point(310, 272);
        assertNull(StripTapeHoleDetector.detect(image, scale, scale, 1.5, 4, anchor, 5.5, 1.75));
        StripTapeHoleDetector.Row row = StripTapeHoleDetector.detectTapeStart(image, scale, scale,
                1.5, 4, anchor, 5.5, 1.75);
        assertNotNull(row);
        assertTrue(row.holes.size() >= 5);
        for (Point hole : row.holes) {
            assertEquals(312 * scale, hole.x, 0.3);
        }
        System.out.printf("Tape start screenshot: %d holes%n", row.holes.size());
    }

    private static void draw(BufferedImage image, boolean bright, boolean onGrid) {
        Graphics2D graphics = image.createGraphics();
        try {
            graphics.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON);
            for (int x = 0; x < image.getWidth(); x++) {
                int shade = 88 + x / 10;
                graphics.setColor(new Color(shade, shade, shade));
                graphics.drawLine(x, 0, x, image.getHeight());
            }
            graphics.setColor(bright ? new Color(176, 176, 176) : new Color(57, 57, 57));
            for (int i = 0; i < 6; i++) {
                if (i != 2) {
                    int y = onGrid ? 62 + i * 64 : 53 + i * 51;
                    graphics.fillOval(165, y - 12, 30, 24);
                }
            }
            graphics.fillOval(187, 200, 30, 24);
            graphics.fillOval(396, 192, 30, 24);
        }
        finally {
            graphics.dispose();
        }
    }
}
