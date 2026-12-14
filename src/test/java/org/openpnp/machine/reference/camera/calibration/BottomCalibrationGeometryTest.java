package org.openpnp.machine.reference.camera.calibration;

import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertThrows;

import org.junit.jupiter.api.Test;
import org.opencv.core.CvType;
import org.opencv.core.Mat;
import org.opencv.core.Size;

class BottomCalibrationGeometryTest {
    @Test
    void rejectsRecordedFoldAndAcceptsSimplerFitsAcrossTheFrame() {
        nu.pattern.OpenCV.loadLocally();
        Mat intrinsics = Mat.eye(3, 3, CvType.CV_64FC1);
        Mat distortion = Mat.zeros(5, 1, CvType.CV_64FC1);
        Mat rectification = Mat.eye(3, 3, CvType.CV_64FC1);
        Mat principalPoint = Mat.zeros(3, 1, CvType.CV_64FC1);
        Size image = new Size(1920, 1080);
        try {
            intrinsics.put(0, 0, 1282.71, 0, 959.5, 0, 1282.56, 539.5, 0, 0, 1);
            // The archived rectification contains a small tilt and a mirror.
            rectification.put(0, 0,
                    0.9999930292549285, -0.0007230876335744774, -0.003667538457153849,
                    -0.0007889453539192408, -0.9998377986426046, -0.01799397196169412,
                    0.003653661166406762, -0.01799921598920978, 1);
            principalPoint.put(2, 0, 1.0);

            distortion.put(0, 0, -0.431115612, 0.413376200, 0, 0, -0.809597521);
            assertThrows(IllegalArgumentException.class,
                    () -> BottomCalibrationGeometry.verify(intrinsics, distortion, rectification, image, principalPoint));

            distortion.put(0, 0, -0.406152632, 0.142539659, 0, 0, 0);
            assertDoesNotThrow(
                    () -> BottomCalibrationGeometry.verify(intrinsics, distortion, rectification, image, principalPoint));

            distortion.put(0, 0, 0.0, 0, 0, 0, 0);
            assertDoesNotThrow(
                    () -> BottomCalibrationGeometry.verify(intrinsics, distortion, rectification, image, principalPoint));
        }
        finally {
            intrinsics.release();
            distortion.release();
            rectification.release();
            principalPoint.release();
        }
    }
}
