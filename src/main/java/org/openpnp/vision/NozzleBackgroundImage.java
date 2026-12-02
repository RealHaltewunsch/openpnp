package org.openpnp.vision;

import java.awt.Color;
import java.awt.image.BufferedImage;

/** Pixel preparation for nozzle background brightness and color-key calibration. */
public final class NozzleBackgroundImage {
    private NozzleBackgroundImage() {
    }

    /**
     * Mask the tip and apply a separable Gaussian with the reflected borders used by
     * the previous background preparation. The input image is left intact.
     */
    public static BufferedImage maskAndBlur(BufferedImage image, int centerX, int centerY, int radius,
            int kernelSize) {
        int width = image.getWidth();
        int height = image.getHeight();
        int[] pixels = image.getRGB(0, 0, width, height, null, 0, width);
        long radiusSquared = (long) radius * radius;
        for (int y = Math.max(0, centerY - radius); y < Math.min(height, centerY + radius + 1); y++) {
            for (int x = Math.max(0, centerX - radius); x < Math.min(width, centerX + radius + 1); x++) {
                long dx = x - centerX;
                long dy = y - centerY;
                if (dx * dx + dy * dy <= radiusSquared) {
                    pixels[y * width + x] = 0xff000000;
                }
            }
        }
        if (kernelSize > 1) {
            blur(pixels, width, height, gaussianKernel(kernelSize));
        }
        BufferedImage result = new BufferedImage(width, height, BufferedImage.TYPE_INT_RGB);
        result.setRGB(0, 0, width, height, pixels, 0, width);
        return result;
    }

    /** Encode interleaved unsigned H, S, V values in the 0–255 range. */
    public static byte[] toFullHsv(BufferedImage image) {
        int width = image.getWidth();
        int height = image.getHeight();
        int[] pixels = image.getRGB(0, 0, width, height, null, 0, width);
        byte[] hsv = new byte[pixels.length * 3];
        float[] hsb = new float[3];
        for (int i = 0; i < pixels.length; i++) {
            int rgb = pixels[i];
            Color.RGBtoHSB((rgb >>> 16) & 255, (rgb >>> 8) & 255, rgb & 255, hsb);
            hsv[i * 3] = (byte) Math.round(hsb[0] * 256);
            hsv[i * 3 + 1] = (byte) Math.round(hsb[1] * 255);
            hsv[i * 3 + 2] = (byte) Math.round(hsb[2] * 255);
        }
        return hsv;
    }

    private static void blur(int[] pixels, int width, int height, float[] kernel) {
        int[][] horizontal = reflectedIndices(width, kernel.length);
        int[][] vertical = reflectedIndices(height, kernel.length);
        float[] channels = new float[pixels.length * 3];
        for (int y = 0; y < height; y++) {
            int row = y * width;
            for (int x = 0; x < width; x++) {
                float red = 0, green = 0, blue = 0;
                for (int k = 0; k < kernel.length; k++) {
                    int rgb = pixels[row + horizontal[x][k]];
                    red += kernel[k] * ((rgb >>> 16) & 255);
                    green += kernel[k] * ((rgb >>> 8) & 255);
                    blue += kernel[k] * (rgb & 255);
                }
                int index = (row + x) * 3;
                channels[index] = red;
                channels[index + 1] = green;
                channels[index + 2] = blue;
            }
        }
        for (int y = 0; y < height; y++) {
            for (int x = 0; x < width; x++) {
                float red = 0, green = 0, blue = 0;
                for (int k = 0; k < kernel.length; k++) {
                    int index = (vertical[y][k] * width + x) * 3;
                    red += kernel[k] * channels[index];
                    green += kernel[k] * channels[index + 1];
                    blue += kernel[k] * channels[index + 2];
                }
                pixels[y * width + x] = (Math.round(red) << 16) | (Math.round(green) << 8) | Math.round(blue);
            }
        }
    }

    private static int[][] reflectedIndices(int size, int kernelSize) {
        int[][] indices = new int[size][kernelSize];
        if (size == 1) {
            return indices;
        }
        int period = 2 * (size - 1);
        for (int i = 0; i < size; i++) {
            for (int k = 0; k < kernelSize; k++) {
                int wrapped = Math.floorMod(i + k - kernelSize / 2, period);
                indices[i][k] = Math.min(wrapped, period - wrapped);
            }
        }
        return indices;
    }

    private static float[] gaussianKernel(int size) {
        // Match the exact default coefficients for the short Gaussian kernels.
        switch (size) {
            case 3: return new float[] {1/4f, 2/4f, 1/4f};
            case 5: return new float[] {1/16f, 4/16f, 6/16f, 4/16f, 1/16f};
            case 7: return new float[] {2/64f, 7/64f, 14/64f, 18/64f, 14/64f, 7/64f, 2/64f};
            case 9: return new float[] {4/256f, 13/256f, 30/256f, 51/256f, 60/256f,
                    51/256f, 30/256f, 13/256f, 4/256f};
            default:
                float[] kernel = new float[size];
                double sigma = 0.15 * size + 0.35;
                double sum = 0;
                for (int k = 0; k < size; k++) {
                    double distance = (k - size / 2) / sigma;
                    kernel[k] = (float) Math.exp(-0.5 * distance * distance);
                    sum += kernel[k];
                }
                for (int k = 0; k < size; k++) {
                    kernel[k] /= sum;
                }
                return kernel;
        }
    }
}
