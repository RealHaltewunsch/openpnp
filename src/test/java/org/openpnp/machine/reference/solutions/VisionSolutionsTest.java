package org.openpnp.machine.reference.solutions;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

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
}
