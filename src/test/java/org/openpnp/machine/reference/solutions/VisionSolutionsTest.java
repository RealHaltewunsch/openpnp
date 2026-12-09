package org.openpnp.machine.reference.solutions;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.vision.pipeline.CvStage.Result.Circle;

class VisionSolutionsTest {
    @Test
    void calculatesScaleForBothAxesRegardlessOfImageDirection() throws Exception {
        var scale = VisionSolutions.calibrationUnitsPerPixel(1, -40, 50);
        assertEquals(.025, scale.getX(), 1e-12);
        assertEquals(.020, scale.getY(), 1e-12);
    }

    @Test
    void rejectsUnresolvedDisplacementBeforeCalculatingScale() {
        for (double invalid : new double[] { 0, .5, Double.NaN, Double.POSITIVE_INFINITY }) {
            var failure = assertThrows(Exception.class,
                    () -> VisionSolutions.calibrationUnitsPerPixel(1, 40, invalid));
            assertTrue(failure.getMessage().contains("could not measure XY motion"));
            assertThrows(Exception.class, () -> VisionSolutions.calibrationUnitsPerPixel(1, invalid, 40));
        }
    }

    @Test
    void projectsFid1WithExistingScaleAndPreservesPose() throws Exception {
        var current = new Location(LengthUnit.Millimeters, 100, 200, 5.6, 12);
        var scale = new Location(LengthUnit.Millimeters, .025, .030, 0, 0);
        var measured = VisionSolutions.datumLocation(current, scale, 640, 480, new Circle(340, 230, 0));
        assertEquals(100.5, measured.getX(), 1e-12);
        assertEquals(200.3, measured.getY(), 1e-12);
        assertEquals(5.6, measured.getZ(), 1e-12);
        assertEquals(12, measured.getRotation(), 1e-12);
        assertThrows(Exception.class, () -> VisionSolutions.datumLocation(current,
                new Location(LengthUnit.Millimeters), 640, 480, new Circle(340, 230, 0)));
    }
}
