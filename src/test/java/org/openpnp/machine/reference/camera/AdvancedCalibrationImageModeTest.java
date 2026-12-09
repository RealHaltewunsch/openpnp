package org.openpnp.machine.reference.camera;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;

import java.awt.Color;
import java.awt.image.BufferedImage;
import java.io.StringWriter;
import java.nio.file.Path;

import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;
import org.openpnp.machine.reference.camera.calibration.AdvancedCalibration;
import org.openpnp.model.Configuration;

class AdvancedCalibrationImageModeTest {
    @Test
    void keepsLegacyOrientationOutsideRawCollectionEvenWithSavedOverride(@TempDir Path temp) throws Exception {
        Configuration.initialize(temp.toFile());
        nu.pattern.OpenCV.loadLocally();
        var camera = new ImageCamera();
        camera.setFlipX(true);
        camera.setFlipY(true);
        var settings = camera.getAdvancedCalibration();
        settings.setOverridingOldTransformsAndDistortionCorrectionSettings(true);
        settings.setValid(false);
        settings.setEnabled(false);

        var image = new BufferedImage(10, 10, BufferedImage.TYPE_INT_RGB);
        image.setRGB(1, 2, Color.RED.getRGB());
        assertEquals(Color.RED.getRGB(), camera.transformImage(image).getRGB(8, 7));

        settings.setCollectingRawImages(true);
        assertEquals(Color.RED.getRGB(), camera.transformImage(image).getRGB(1, 2));

        var serializer = Configuration.createSerializer();
        var xml = new StringWriter();
        serializer.write(settings, xml);
        var restored = serializer.read(AdvancedCalibration.class, xml.toString());
        assertFalse(restored.isCollectingRawImages());
        assertFalse(restored.isApplied());

        settings.setCollectingRawImages(false);
        assertEquals(Color.RED.getRGB(), camera.transformImage(image).getRGB(8, 7));
    }
}
