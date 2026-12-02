// Shortcut to the built-in Bottom Camera working-plane calibration.
(function () {
    'use strict';
    var Dialog = Java.type('org.openpnp.gui.support.BottomCameraCalibrationDialog');
    var ReferenceCamera = Java.type('org.openpnp.machine.reference.camera.ReferenceCamera');
    var Swing = Java.type('javax.swing.SwingUtilities');
    var camera = Java.type('org.openpnp.util.VisionUtils').getBottomVisionCamera();
    if (!(camera instanceof ReferenceCamera)) throw new Error(Dialog.text('ReferenceCameraRequired'));
    var open = function () { Dialog.workingPlane(gui, camera); };
    if (Swing.isEventDispatchThread()) open();
    else Swing.invokeAndWait(open);
}());
