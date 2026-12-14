package org.openpnp.machine.reference.camera.calibration;

import org.opencv.core.Mat;
import org.opencv.core.Size;

/** Checks that a fitted Bottom lens map is invertible over the sensor and its rectified view. */
final class BottomCalibrationGeometry {
    // Stay clear of a singular inverse, where a very small detection error gets magnified.
    private static final double MIN_SLOPE = 0.05;

    private BottomCalibrationGeometry() {
    }

    static void verify(Mat physical, Mat distortion, Mat rectification, Size size, Mat principalPoint) {
        double fx = physical.get(0, 0)[0];
        double fy = physical.get(1, 1)[0];
        double cx = physical.get(0, 2)[0];
        double cy = physical.get(1, 2)[0];
        if (!(fx > 0 && fy > 0 && cx >= 0 && cx < size.width && cy >= 0 && cy < size.height)) {
            throw new IllegalArgumentException("Invalid physical camera intrinsics.");
        }
        double sensorRadius = Math.hypot(Math.max(cx, size.width - 1 - cx) / fx,
                Math.max(cy, size.height - 1 - cy) / fy);
        double[] d = new double[5];
        distortion.get(0, 0, d);
        double tangent = Math.hypot(d[2], d[3]);

        // Find an invertible disk whose distorted boundary encloses every sensor pixel.
        // The tangential displacement and Jacobian have norms bounded by 3*p*r² and 6*p*r.
        double low = 0;
        double high = Math.max(1, 2 * sensorRadius);
        if (!wellConditioned(high, d, tangent)) {
            for (int i = 0; i < 32; i++) {
                double mid = (low + high) / 2;
                if (wellConditioned(mid, d, tangent)) {
                    low = mid;
                }
                else {
                    high = mid;
                }
            }
            high = low;
        }
        double t = high * high;
        double enclosed = high * polynomial(t, d[0], d[1], d[4]) - 3 * tangent * t;
        if (!(enclosed >= sensorRadius)) {
            throw new IllegalArgumentException("Lens correction folds or becomes singular before covering the sensor corners.");
        }

        // Check the largest preview area, including rays beyond the measured sensor rectangle.
        Size output = new Size();
        Mat virtual = CameraCalibrationUtils.computeVirtualCameraMatrix(physical, distortion, rectification,
                size, output, 1.0, principalPoint);
        try {
            double vfx = virtual.get(0, 0)[0];
            double vfy = virtual.get(1, 1)[0];
            double vcx = virtual.get(0, 2)[0];
            double vcy = virtual.get(1, 2)[0];
            if (!(vfx > 0 && vfy > 0 && output.width > 0 && output.height > 0)) {
                throw new IllegalArgumentException("Invalid rectified preview intrinsics.");
            }
            double radius = 0;
            double[] r = new double[9];
            rectification.get(0, 0, r);
            for (double pixelX : new double[] {0, output.width - 1}) {
                for (double pixelY : new double[] {0, output.height - 1}) {
                    double x = (pixelX - vcx) / vfx;
                    double y = (pixelY - vcy) / vfy;
                    // Inverse of the orthogonal rectification (including a possible mirror).
                    double z = r[2] * x + r[5] * y + r[8];
                    if (!(z > 0)) {
                        throw new IllegalArgumentException("The rectified preview crosses the camera horizon.");
                    }
                    radius = Math.max(radius,
                            Math.hypot(r[0] * x + r[3] * y + r[6], r[1] * x + r[4] * y + r[7]) / z);
                }
            }
            if (!wellConditioned(radius, d, tangent)) {
                throw new IllegalArgumentException("Lens correction folds or becomes singular in the rectified preview.");
            }
        }
        finally {
            virtual.release();
        }
    }

    private static boolean wellConditioned(double radius, double[] d, double tangent) {
        double t = radius * radius;
        // The radial Jacobian eigenvalues are scale(r) and d(r * scale(r))/dr.
        double min = Math.min(minimum(t, d[0], d[1], d[4]),
                minimum(t, 3 * d[0], 5 * d[1], 7 * d[4]));
        return Double.isFinite(min) && min - 6 * tangent * radius > MIN_SLOPE;
    }

    private static double minimum(double end, double a, double b, double c) {
        double min = Math.min(1, polynomial(end, a, b, c));
        if (c == 0) {
            return b == 0 ? min : includeCriticalPoint(min, -a / (2 * b), end, a, b, c);
        }
        double discriminant = b * b - 3 * c * a;
        if (discriminant >= 0) {
            double root = Math.sqrt(discriminant);
            min = includeCriticalPoint(min, (-b + root) / (3 * c), end, a, b, c);
            min = includeCriticalPoint(min, (-b - root) / (3 * c), end, a, b, c);
        }
        return min;
    }

    private static double includeCriticalPoint(double min, double t, double end, double a, double b, double c) {
        return t > 0 && t < end ? Math.min(min, polynomial(t, a, b, c)) : min;
    }

    private static double polynomial(double t, double a, double b, double c) {
        return 1 + t * (a + t * (b + t * c));
    }
}
