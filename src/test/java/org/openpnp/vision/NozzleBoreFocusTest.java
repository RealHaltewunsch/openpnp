package org.openpnp.vision;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.image.BufferedImage;

import org.junit.jupiter.api.Test;

class NozzleBoreFocusTest {
    @Test
    void tracksBoreInOriginalPixelsNearImageEdge() {
        BufferedImage frame = new BufferedImage(480, 320, BufferedImage.TYPE_INT_RGB);
        Graphics2D graphics = frame.createGraphics();
        try {
            graphics.setColor(Color.WHITE);
            graphics.fillRect(0, 0, frame.getWidth(), frame.getHeight());
            graphics.setColor(Color.BLACK);
            graphics.fillOval(230, 150, 20, 20);
            graphics.fillOval(23, 24, 20, 20);
        }
        finally {
            graphics.dispose();
        }

        var preview = NozzleBoreFocus.measure(frame, "N045 links");
        assertNotNull(preview);
        assertEquals(240, preview.x, 1);
        assertEquals(160, preview.y, 1);

        var shot = NozzleBoreFocus.measure(frame, "N045 links", 22, 38, 22, preview.diameter);
        assertNotNull(shot);
        assertEquals(33, shot.x, 1);
        assertEquals(34, shot.y, 1);
        assertEquals(preview.diameter, shot.diameter, 0.1);
        assertNull(NozzleBoreFocus.measure(frame, "N045 links", 85, 34, 20, preview.diameter));
        assertNull(NozzleBoreFocus.measure(frame, "N045 links", 33, 34, 20, 33));
    }
}
