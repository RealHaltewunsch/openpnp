package org.openpnp.gui.support;

import java.awt.Component;
import java.text.MessageFormat;
import java.util.Locale;

import javax.swing.JOptionPane;

import org.openpnp.Translations;
import org.openpnp.machine.reference.ReferenceNozzle;
import org.openpnp.machine.reference.camera.BottomCameraCalibration;
import org.openpnp.machine.reference.camera.ReferenceCamera;
import org.openpnp.model.LengthUnit;
import org.openpnp.util.UiUtils;
import org.openpnp.util.VisionUtils;

/** Opens the same bottom-camera calibration from native wizards and the script shortcut. */
public final class BottomCameraCalibrationDialog {
    private BottomCameraCalibrationDialog() {
    }

    public static void workingPlane(Component parent, ReferenceCamera camera) {
        String title = text("WorkingPlane");
        double nominal = camera.getDefaultZ().convertToUnits(LengthUnit.Millimeters).getValue();
        String proposal = String.format(Locale.US, "%.2f;%.2f", nominal - 1, nominal + 1);
        String input = JOptionPane.showInputDialog(parent, text("Range"), proposal);
        if (input == null) {
            return;
        }
        double low, high;
        try {
            String[] limits = input.split(";", -1);
            if (limits.length != 2) {
                throw new IllegalArgumentException();
            }
            low = Double.parseDouble(limits[0].trim().replace(',', '.'));
            high = Double.parseDouble(limits[1].trim().replace(',', '.'));
            BottomCameraCalibration.validateRange(low, high);
        }
        catch (IllegalArgumentException e) {
            JOptionPane.showMessageDialog(parent, text("InvalidRange"), title, JOptionPane.ERROR_MESSAGE);
            return;
        }
        if (!confirm(parent, title, MessageFormat.format(text("WorkingSafety"), low, high))) {
            return;
        }
        var calibration = new BottomCameraCalibration(camera);
        UiUtils.submitUiMachineTask(() -> calibration.measureWorkingPlane(low, high), result -> {
            String values = MessageFormat.format(text("WorkingResult"), result.focusSummary, result.z, result.x, result.y);
            if (confirm(parent, title, values)) {
                UiUtils.submitUiMachineTask(() -> calibration.saveWorkingPlane(result));
            }
        }, UiUtils::showError);
    }

    public static void nozzleOffset(Component parent, ReferenceNozzle nozzle) {
        UiUtils.messageBoxOnException(() -> {
            var camera = VisionUtils.getBottomVisionCamera();
            String title = text("NozzleOffset");
            if (!(camera instanceof ReferenceCamera)) {
                throw new Exception(text("ReferenceCameraRequired"));
            }
            double z = ((ReferenceCamera) camera).getDefaultZ().convertToUnits(LengthUnit.Millimeters).getValue();
            if (!confirm(parent, title, MessageFormat.format(text("OffsetSafety"), nozzle.getName(), z))) {
                return;
            }
            var calibration = new BottomCameraCalibration((ReferenceCamera) camera);
            UiUtils.submitUiMachineTask(() -> calibration.measureNozzleOffset(nozzle), offset -> {
                if (confirm(parent, title,
                        MessageFormat.format(text("OffsetResult"), nozzle.getName(), offset.getX(), offset.getY()))) {
                    UiUtils.submitUiMachineTask(() -> calibration.saveNozzleOffset(nozzle, offset));
                }
            }, UiUtils::showError);
        });
    }

    private static boolean confirm(Component parent, String title, String message) {
        return JOptionPane.showConfirmDialog(parent, message, title, JOptionPane.YES_NO_OPTION)
                == JOptionPane.YES_OPTION;
    }

    public static String text(String key) {
        return Translations.getString("BottomCameraCalibrationDialog." + key);
    }
}
