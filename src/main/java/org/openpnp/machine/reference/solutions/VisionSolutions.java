/*
 * Copyright (C) 2021 <mark@makr.zone>
 * inspired and based on work
 * Copyright (C) 2011 Jason von Nieda <jason@vonnieda.org>
 * 
 * This file is part of OpenPnP.
 * 
 * OpenPnP is free software: you can redistribute it and/or modify it under the terms of the GNU
 * General Public License as published by the Free Software Foundation, either version 3 of the
 * License, or (at your option) any later version.
 * 
 * OpenPnP is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even
 * the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General
 * Public License for more details.
 * 
 * You should have received a copy of the GNU General Public License along with OpenPnP. If not, see
 * <http://www.gnu.org/licenses/>.
 * 
 * For more information about OpenPnP visit http://openpnp.org
 */

package org.openpnp.machine.reference.solutions;

import java.awt.Toolkit;
import java.awt.event.ActionEvent;
import java.awt.image.BufferedImage;
import java.io.File;
import java.io.IOException;
import java.util.List;
import java.util.TreeMap;
import java.util.concurrent.ExecutionException;

import javax.swing.AbstractAction;
import javax.swing.Action;
import javax.swing.Icon;
import javax.swing.SwingUtilities;

import org.opencv.core.Mat;
import org.opencv.imgcodecs.Imgcodecs;
import org.openpnp.gui.MainFrame;
import org.openpnp.gui.support.Icons;
import org.openpnp.machine.reference.ReferenceHead;
import org.openpnp.machine.reference.ReferenceMachine;
import org.openpnp.machine.reference.ReferenceNozzle;
import org.openpnp.machine.reference.ReferenceNozzleTip;
import org.openpnp.machine.reference.camera.AbstractSettlingCamera.SettleMethod;
import org.openpnp.machine.reference.camera.AutoFocusProvider;
import org.openpnp.machine.reference.camera.ReferenceCamera;
import org.openpnp.machine.reference.camera.SimulatedUpCamera;
import org.openpnp.model.Configuration;
import org.openpnp.model.Configuration.TablesLinked;
import org.openpnp.model.Footprint;
import org.openpnp.model.Footprint.Pad;
import org.openpnp.model.Length;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.model.Solutions;
import org.openpnp.model.Solutions.Milestone;
import org.openpnp.model.Solutions.Severity;
import org.openpnp.model.Solutions.State;
import org.openpnp.model.Solutions.Subject;
import org.openpnp.spi.Camera;
import org.openpnp.spi.Camera.Looking;
import org.openpnp.spi.Head;
import org.openpnp.spi.HeadMountable;
import org.openpnp.spi.Nozzle;
import org.openpnp.spi.Nozzle.RotationMode;
import org.openpnp.spi.base.AbstractCamera;
import org.openpnp.spi.base.AbstractHead.VisualHomingMethod;
import org.openpnp.util.LogUtils;
import org.openpnp.util.MovableUtils;
import org.openpnp.util.OpenCvUtils;
import org.openpnp.util.UiUtils;
import org.openpnp.util.VisionUtils;
import org.openpnp.vision.NozzleBoreFocus;
import org.openpnp.vision.BottomCalibrationTrace;
import org.openpnp.vision.alternative.DatumCalibrationFiducial;
import org.openpnp.vision.pipeline.CvStage.Result.Circle;
import org.openpnp.vision.pipeline.stages.DetectCircularSymmetry;
import org.openpnp.vision.pipeline.stages.DetectCircularSymmetry.ScoreRange;
import org.openpnp.vision.pipeline.stages.DetectCircularSymmetry.SymmetryScore;
import org.pmw.tinylog.Logger;
import org.simpleframework.xml.Attribute;
import org.simpleframework.xml.Element;

/**
 * This helper class implements the Issues & Solutions for the Vision milestone. 
 *
 */
public class VisionSolutions implements Solutions.Subject {

    // These values can be changed in the machine.xml but they are not exposed in the UI.  

    // See org.openpnp.vision.pipeline.stages.DetectCircularSymmetry.findCircularSymmetry for what these mean.
    @Attribute(required = false)
    private double minSymmetry = 1.5;
    @Attribute(required = false)
    private int subSampling = 8;
    @Attribute(required = false)
    private int superSampling = 4;
    @Attribute(required = false)
    private DetectCircularSymmetry.SymmetryScore symmetryScore = SymmetryScore.OverallVarianceVsRingVarianceSum;

    @Attribute(required = false)
    protected long diagnosticsMilliseconds = 4000;

    /**
     * Maximum fiducial sensitive size, relative to the camera size (min of width and height)
     */
    @Attribute(required = false)
    private double maxCameraRelativeFiducialAreaDiameter = 0.2; 
    /**
     * Maximum subject size, relative to the camera size (min of width and height). Larger sizes are needed for the test object.
     */
    @Attribute(required = false)
    private double maxCameraRelativeSubjectDiameter = 0.7; 
    /**
     * The extra search range, relative to the camera size (min of width and height) when 
     * doing auto-calibration, not knowing anything about the camera.
     */
    @Attribute(required = false)
    private double zeroKnowledgeDisplacementRatio = 0.2;
    /**
     * How far the camera or camera subject should be moved to explore camera units per pixels, rotation 
     * and mirroring, before we know anything about the camera. The default value is thought to be 
     * universally covered by OpenPnP cameras, due to the nature of the application.
     */
    @Attribute(required = false)
    private double zeroKnowledgeDisplacementMm = 1;
    /**
     * The required minimum offset between primary and secondary calibration fiducial Z.
     */
    @Attribute(required = false)
    private double fiducialsMinimumZOffsetMm = 2;
    /**
     * How to perform one-sided backlash compensation, before we know anything about the machine. 
     * Note, due to this having evolved, these are no longer backlash offsets in the classic sense, instead they 
     * give a "final approach vector". Hence the negative sign, to be as compatible as possible with backlash 
     * compensation (more specifically with sneak-up offsets), once these are calibrated in turn.
     */
    @Element(required = false)
    private Location zeroKnowledgeBacklashOffsets = new Location(LengthUnit.Millimeters, -1, -1, 0.0, -5);
    /**
     * How many times we drill down on fiducials, before we know anything about the machine. 
     */
    @Attribute(required = false)
    private int zeroKnowledgeFiducialLocatorPasses = 3;

    @Attribute(required = false)
    private double fiducialMargin = 1.1;

    @Attribute(required = false)
    private int zeroKnowledgeRunoutCompensationShots = 2;

    @Attribute(required = false)
    private double zeroKnowledgeAutoFocusDepthMm = 2.0;

    @Attribute(required = false)
    private double zeroKnowledgeBacklashSpeed = 0.2;

    @Attribute(required = false)
    private long zeroKnowledgeSettleTimeMs = 600;

    @Attribute(required = false)
    private double settleWantedResolutionMm = 0.05;

    @Attribute(required = false)
    private double settleAcceptableComputeTime = 25;

    @Attribute(required = false)
    private double settleMaximumPixelDiff = 8;

    @Attribute(required = false)
    private double settleTestMoveMm = 1;

    public VisionSolutions setMachine(ReferenceMachine machine) {
        this.machine = machine;
        return this;
    }

    public int getSuperSampling() {
        return superSampling;
    }

    public long getDiagnosticsMilliseconds() {
        return diagnosticsMilliseconds;
    }

    public long getZeroKnowledgeSettleTimeMs() {
        return zeroKnowledgeSettleTimeMs;
    }

    public double getSettleWantedResolutionMm() {
        return settleWantedResolutionMm;
    }

    public double getSettleAcceptableComputeTime() {
        return settleAcceptableComputeTime;
    }

    public double getSettleMaximumPixelDiff() {
        return settleMaximumPixelDiff;
    }

    public double getSettleTestMoveMm() {
        return settleTestMoveMm;
    }

    private ReferenceMachine machine;
    private BufferedImage retainedImage;

    @Override
    public void findIssues(Solutions solutions) {
        if (solutions.isTargeting(Milestone.Production)) {
            if (Configuration.get().getTablesLinked() == TablesLinked.Unlinked) {
                solutions.add(new Solutions.Issue(
                        machine, 
                        "Link the Placements/Parts/Packages/Vision Settings/Feeders tables between tabs.", 
                        "When a table row is selected on one tab, automatically select the corresponding ones on the other tabs. "
                        + "For instance, if a placement is selected, the corresponding part will be selected on the Parts tab, "
                        + "the package on the Packages tab, the vision settings on the Vision tab, and the feeder on "
                        + "the Feeders tab, if one is present for the part.", 
                        Severity.Suggestion,
                        "https://github.com/openpnp/openpnp/wiki/User-Manual#the-tabs") {

                    @Override
                    public void setState(Solutions.State state) throws Exception {
                        Configuration.get().setTablesLinked(state == State.Solved ? TablesLinked.Linked : TablesLinked.Unlinked);
                        super.setState(state);
                    }
                });
            }
        }
        if (solutions.isTargeting(Milestone.Vision)) {
            for (Head h : machine.getHeads()) {
                if (h instanceof ReferenceHead) {
                    ReferenceHead head = (ReferenceHead) h;
                    ReferenceCamera defaultCamera = null;
                    try {
                        if (head.getDefaultCamera() instanceof ReferenceCamera) {
                            defaultCamera = (ReferenceCamera) head.getDefaultCamera();
                        }
                    }
                    catch (Exception e) {
                        // Ignore missing camera.
                    }
                    Nozzle defaultNozzle = null;
                    try {
                        defaultNozzle = head.getDefaultNozzle();
                    }
                    catch (Exception e1) {
                    }
                    if (defaultCamera != null) {
                        for (Camera camera : head.getCameras()) {
                            if (camera instanceof ReferenceCamera) {
                                perDownLookingCameraSolutions(solutions, head, defaultCamera, defaultNozzle, (ReferenceCamera) camera);
                            }
                        }
                        for (Nozzle nozzle : head.getNozzles()) {
                            if (nozzle instanceof ReferenceNozzle) {
                                perNozzleSolutions(solutions, head, defaultCamera, defaultNozzle, (ReferenceNozzle) nozzle);
                            }
                        }
                        perHeadSolutions(solutions, head, defaultCamera);
                    }
                }
            } 

            Camera defaultCamera = null;
            ReferenceNozzle defaultNozzle = null;
            ReferenceHead defaultHead = null;
            try {
                defaultCamera = VisionUtils.getBottomVisionCamera();
                Head head = machine.getDefaultHead();
                if (head instanceof ReferenceHead) {
                    defaultHead = (ReferenceHead) head;
                }
                if (head.getDefaultNozzle() instanceof ReferenceNozzle) {
                    defaultNozzle = (ReferenceNozzle) head.getDefaultNozzle();
                }
            }
            catch (Exception e1) {
            }
            if (defaultHead != null && defaultCamera != null && defaultNozzle  != null) {
                for (Camera camera : machine.getCameras()) {
                    if (camera instanceof ReferenceCamera) {
                        perUpLookingCameraSolutions(solutions, defaultHead, defaultCamera, defaultNozzle, (ReferenceCamera) camera);
                    }
                }
            }
        }
    }

    public class VisionFeatureIssue extends Solutions.Issue {

        public VisionFeatureIssue(Subject subject, ReferenceCamera camera, Length featureDiameterIfKnown, String issue, String solution, Severity severity, String uri) {
            super(subject, issue, solution, severity, uri);
            this.camera = camera;
            featureDiameter = 20;
            if (camera.getUnitsPerPixelPrimary().getX() != 0
                    && featureDiameterIfKnown != null
                    && featureDiameterIfKnown.getValue() != 0) {
                // Existing diameter setting.
                featureDiameter = (int) Math.round(featureDiameterIfKnown.divide(camera.getUnitsPerPixel().getLengthX()));
            }
        }

        private ReferenceCamera camera; 
        protected int featureDiameter;

        @Override 
        public void activate() throws Exception {
            camera.ensureCameraVisible();
        }

        @Override
        public Solutions.Issue.CustomProperty[] getProperties() {
            int maxDiameter = (int)(Math.min(camera.getWidth(), camera.getHeight())*maxCameraRelativeSubjectDiameter);
            return new Solutions.Issue.CustomProperty[] {
                    new Solutions.Issue.IntegerProperty(
                            "Feature diameter",
                            "Adjust the feature diameter that should be detected.",
                            3, maxDiameter) {
                        @Override
                        public int get() {
                            return featureDiameter;
                        }
                        @Override
                        public void set(int value) {
                            featureDiameter = value;
                            Logger.debug("Manual feature diameter set to "+featureDiameter+"px");
                            try {
                                UiUtils.submitUiMachineTask(() -> {
                                    try {
                                        // This show a diagnostic detection image in the camera view.
                                        getSubjectPixelLocation(camera, null, new Circle(0, 0, value), 0.05, 
                                                "Diameter "+(int)value+" px - Score {score} ", null, true);
                                    }
                                    catch (Exception e) {
                                        Toolkit.getDefaultToolkit().beep();
                                    }
                                }).get();
                            }
                            catch (InterruptedException | ExecutionException e) {
                                Logger.warn(e);
                            }
                        }
                    },
                    new Solutions.Issue.ActionProperty( 
                            "", "Cycle to the next auto-detected contour") {
                        @Override
                        public Action get() {
                            return new AbstractAction("Auto-Detect Next", Icons.rotateCounterclockwise) {
                                @Override
                                public void actionPerformed(ActionEvent e) {
                                    new Thread(() -> {
                                        UiUtils.messageBoxOnException(() -> {
                                            try {
                                                retainedImage = camera.lightSettleAndCapture();
                                                TreeMap<Integer, Double> results = new TreeMap<>();;
                                                for (double diameter = 10; diameter <= maxDiameter; diameter = diameter*Math.pow(fiducialMargin, 0.2) + 1) {
                                                    try {
                                                        ScoreRange scoreRange = new ScoreRange();
                                                        Circle result = getSubjectPixelLocation(camera, null, new Circle(0, 0, (int)diameter), 0.05,
                                                                "Diameter "+(int)diameter+" px - Score {score} ", scoreRange, true);
                                                        results.put((int) Math.round(diameter), scoreRange.finalScore);
                                                    }
                                                    catch (Exception e1) {
                                                        results.put((int) Math.round(diameter), 0.0);
                                                        continue;
                                                    }
                                                }
                                                Integer[] diameters = results.keySet().toArray(new Integer[]{});
                                                Double[] scores = results.values().toArray(new Double[]{});
                                                final int kernelSize = 9;
                                                for (int wrap = 0; wrap < 2; wrap++) {
                                                    for (int i = 0; i < diameters.length - kernelSize + 1; i++) {
                                                        if (wrap == 1 || diameters[i] > featureDiameter) {
                                                            double bestScore = 0.0;
                                                            int best = -1;
                                                            for (int k = 0; k < kernelSize; k++) {
                                                                double score = scores[i + k];
                                                                if (bestScore < score) {
                                                                    bestScore = score;
                                                                    best = i + k;
                                                                }
                                                            }
                                                            if (best == i + kernelSize/2 + 1) {
                                                                featureDiameter = diameters[best];
                                                                wrap = 2; // also break outer loop
                                                                break;
                                                            }
                                                        }
                                                    }
                                                }
                                                // Preview best diameter again.
                                                try {
                                                    Circle result = getSubjectPixelLocation(camera, null, new Circle(0, 0, (int)featureDiameter), 0.05, null, null, false);
                                                    featureDiameter = (int) Math.round(result.diameter);
                                                    getSubjectPixelLocation(camera, null, new Circle(0, 0, (int)featureDiameter), 0.05, "Best Diameter "+(int)featureDiameter+" px", null, false);
                                                    Logger.debug("Next best feature diameter auto-detected at "+featureDiameter+"px");
                                                }
                                                catch (Exception e1) {
                                                }
                                            }
                                            finally {
                                                retainedImage = null;
                                            }
                                        });
                                        MainFrame.get().getIssuesAndSolutionsTab().solutionChanged();
                                    }).start();
                                }
                            };
                        }
                    },
            };
        }

        @Override
        public Solutions.Issue.Choice[] getChoices() {
            if (camera.getLooking() == Looking.Up) {
                return new Solutions.Issue.Choice[]{
                    new Solutions.Issue.Choice(true,  
                                      "<html><h3>Use Auto-Focus</h3>" 
                                    + "<p>This is the recommended setting.</p>"
                                    + "</html>", 
                                    null), 
                    new Solutions.Issue.Choice(false,  
                                      "<html><h3>Use nozzle Z location</h3>" 
                                    + "<p><span style=\"color:red;\">CAUTION:</span> This will invalidate part height auto detection using auto focus.</p>" 
                                    + "</html>", 
                                    null), 
                };
            } else {
                return new Solutions.Issue.Choice[] {};
            }
        }
    }

    private void perDownLookingCameraSolutions(Solutions solutions, ReferenceHead head, Camera defaultCamera, Nozzle defaultNozzle, ReferenceCamera camera) {

        // Find the calibration fiducials.
        if (camera == defaultCamera) {
            final boolean useDatum = DatumCalibrationFiducial.isEnabled(camera);
            final Location oldPrimaryFiducialLocation = head.getCalibrationPrimaryFiducialLocation();
            final Length oldFiducialDiameter = head.getCalibrationPrimaryFiducialDiameter();
            final CameraCalibrationState cameraCalibrationState = new CameraCalibrationState(camera); 
            solutions.add(new VisionFeatureIssue(
                    camera, 
                    camera,
                    oldFiducialDiameter,
                    "Primary calibration fiducial position and initial camera calibration.", 
                    "Move the camera over the primary calibration fiducial and capture its position.", 
                    Solutions.Severity.Fundamental,
                    "https://github.com/openpnp/openpnp/wiki/Vision-Solutions#calibration-primary-fiducial") {

                @Override 
                public void activate() throws Exception {
                    super.activate();
                    MainFrame.get().getMachineControls().setSelectedTool(camera);
                }

                @Override
                public Solutions.Issue.CustomProperty[] getProperties() {
                    if (!useDatum) {
                        return super.getProperties();
                    }
                    return datumPreviewProperties(this, camera, "Preview Datum FID1", false);
                }

                @Override 
                public String getExtendedDescription() {
                    if (useDatum) {
                        return "<html><p>Jog the Top camera over the small copper dot at the center of the Datum PCB. "
                                + "Preview Datum FID1 shows the detected center without moving the camera.</p>"
                                + "<p>Accept uses FID1 for the camera calibration measurements. If advanced calibration "
                                + "is active and valid, this step records the new position with that calibration.</p></html>";
                    }
                    return "<html>"
                            + "<p>Camera calibration can be performed automatically by looking at fiducials while moving the "
                            + "camera around in a certain pattern. This solution determines the X, Y position of the primary "
                            + "fiducial and it performs preliminary camera calibration.</p><br/>"
                            + "<p>Instructions for how to create and position the primary fiducial must be obtained in the OpenPnP "
                            + "Wiki. <strong>There are very important rules that must be observed!</strong> Press the "
                            + "blue Info button (below) to open the Wiki.</p><br/>"
                            + "<p>Once you have prepared the calibration primary fiducial you can capture its position "
                            + "in X, Y.</p><br/>"
                            + "<p>Jog camera " + camera.getName()
                            + " over the privary fiducial. Target it roughly with the cross-hairs.</p><br/>"
                            + "<p>Adjust the <strong>Feature diameter</strong> up and down and see if it is detected right in the "
                            + "camera view. A green circle and cross-hairs should appear and hug the fiducial contour. "
                            + "Zoom the camera using the scroll-wheel.</p><br/>"
                            + "<p>Then press Accept to capture the position. The camera will perform a small calibration movement "
                            + "pattern</p>"
                            + "</html>";
                }

                @Override
                public boolean isForcedUnsolved() {
                    // Always show this as unsolved, if data is missing/invalid.
                    return !isSolvedPrimaryXY(head);
                }

                @Override
                public void setState(Solutions.State state) throws Exception {
                    if (state == State.Solved) {
                        final State oldState = getState();
                        UiUtils.submitUiMachineTask(
                                () -> {
                                    Length fiducialDiameter;
                                    Location fiducialLocation;
                                    if (useDatum) {
                                        fiducialLocation = calibrateDatumPosition(camera, oldPrimaryFiducialLocation,
                                                false, "Primary Datum FID1 calibration");
                                        fiducialDiameter = datumDiameter();
                                    }
                                    else {
                                        fiducialDiameter = autoCalibrateCamera(camera, camera, (double) featureDiameter,
                                                "Primary Fiducial & Camera Calibration", false, false);
                                        fiducialLocation = centerInOnSubjectLocation(camera, camera,
                                                fiducialDiameter, "Primary Fiducial & Camera Calibration", false);
                                    }
                                    head.setCalibrationPrimaryFiducialLocation(useDatum ? oldPrimaryFiducialLocation
                                            .derive(fiducialLocation, true, true, false, false) : fiducialLocation);
                                    head.setCalibrationPrimaryFiducialDiameter(fiducialDiameter);
                                    return true;
                                },
                                (result) -> {
                                    UiUtils.messageBoxOnException(() -> super.setState(state));
                                    // Persist this solved state.
                                    solutions.setSolutionsIssueSolved(this, true);
                                },
                                (t) -> {
                                    UiUtils.showError(t);
                                    // restore old state
                                    UiUtils.messageBoxOnException(() -> setState(oldState));
                                });
                    }
                    else {
                        head.setCalibrationPrimaryFiducialDiameter(oldFiducialDiameter);
                        head.setCalibrationPrimaryFiducialLocation(head.getCalibrationPrimaryFiducialLocation()
                                .derive(oldPrimaryFiducialLocation, true, true, false, false));
                        cameraCalibrationState.restoreTo(camera);
                        // Persist this unsolved state.
                        solutions.setSolutionsIssueSolved(this, false);
                        super.setState(state);
                    }
                }
            });

            final Location oldSecondaryFiducialLocation = head.getCalibrationSecondaryFiducialLocation();
            final Length oldSecondaryFiducialDiameter = head.getCalibrationSecondaryFiducialDiameter();
            final Location oldUnitsPerPixelSecondary = camera.getUnitsPerPixelSecondary();
            final Length oldCameraSecondaryZ = camera.getCameraSecondaryZ();
            solutions.add(new VisionFeatureIssue(
                    camera, 
                    camera,
                    oldSecondaryFiducialDiameter,
                    "Secondary calibration fiducial position.", 
                    "Move the camera over the secondary calibration fiducial and capture its position.", 
                    Solutions.Severity.Fundamental,
                    "https://github.com/openpnp/openpnp/wiki/Vision-Solutions#calibration-secondary-fiducial") {

                @Override 
                public void activate() throws Exception {
                    super.activate();
                    MainFrame.get().getMachineControls().setSelectedTool(camera);
                }

                @Override 
                public Solutions.Issue.CustomProperty[] getProperties() {
                    return useDatum ? datumPreviewProperties(this, camera, "Preview secondary Datum FID1", true)
                            : super.getProperties();
                }

                @Override
                public String getExtendedDescription() {
                    if (useDatum) {
                        return "<html><p>Jog the Top camera over the small copper dot in the center of the secondary "
                                + "Datum PCB at the lower Z plane. Preview secondary Datum FID1 verifies the intended mark.</p>"
                                + "<p>Accept uses the detected center for the secondary calibration measurements. "
                                + "An active valid advanced calibration is used to update XY without refitting it.</p></html>";
                    }
                    return "<html>"
                            + "<p>Camera calibration also requires looking at a secondary fiducial at different "
                            + "Z level. This will provide the calibration algorithm with the needed 3D/spacial information to "
                            + "determine the true focal length of the lens and the optical position of the camera in space.</p><br/>"
                            + "<p>Instructions for how to create and position the secondary fiducial must be obtained in the OpenPnP "
                            + "Wiki. There are very important rules that must be observed, so don't miss it! Press the "
                            + "blue Info button (below) to open the Wiki.</p><br/>"
                            + "<p>Once you have prepared the calibration secondary fiducial you can capture its position "
                            + "in X, Y.</p><br/>"
                            + "<p>Jog camera " + camera.getName()
                            + " over the secondary fiducial. Target it roughly with the cross-hairs.</p><br/>"
                            + "<p>Adjust the <strong>Feature diameter</strong> up and down and see if it is detected right in the "
                            + "camera view. A green circle and cross-hairs should appear and hug the fiducial contour. "
                            + "Zoom the camera using the scroll-wheel.</p><br/>"
                            + "<p>Then press Accept to capture the position.</p>"
                            + "</html>";
                }

                @Override
                public boolean isForcedUnsolved() {
                    // Always show this as unsolved, if data is missing/invalid.
                    return !isSolvedSecondaryXY(head);
                }

                @Override
                public void setState(Solutions.State state) throws Exception {
                    if (state == State.Solved) {
                        final State oldState = getState();
                        UiUtils.submitUiMachineTask(
                                () -> {
                                    Length fiducialDiameter;
                                    Location fiducialLocation;
                                    if (useDatum) {
                                        fiducialLocation = calibrateDatumPosition(camera, oldSecondaryFiducialLocation,
                                                true, "Secondary Datum FID1 calibration");
                                        fiducialDiameter = datumDiameter();
                                    }
                                    else {
                                        fiducialDiameter = autoCalibrateCamera(camera, camera, (double) featureDiameter,
                                                "Secondary Fiducial Calibration", true, false);
                                        fiducialLocation = centerInOnSubjectLocation(camera, camera, fiducialDiameter,
                                                "Secondary Fiducial Calibration", true);
                                    }
                                    head.setCalibrationSecondaryFiducialLocation(useDatum ? oldSecondaryFiducialLocation
                                            .derive(fiducialLocation, true, true, false, false) : fiducialLocation);
                                    head.setCalibrationSecondaryFiducialDiameter(fiducialDiameter);
                                    return true;
                                },
                                (result) -> {
                                    UiUtils.messageBoxOnException(() -> super.setState(state));
                                    // Persist this solved state.
                                    solutions.setSolutionsIssueSolved(this, true);
                                },
                                (t) -> {
                                    UiUtils.showError(t);
                                    // restore old state
                                    UiUtils.messageBoxOnException(() -> setState(oldState));
                                });
                    }
                    else {
                        head.setCalibrationSecondaryFiducialLocation(head.getCalibrationSecondaryFiducialLocation()
                                .derive(oldSecondaryFiducialLocation, true, true, false, false));
                        head.setCalibrationSecondaryFiducialDiameter(oldSecondaryFiducialDiameter);
                        camera.setCameraSecondaryZ(oldCameraSecondaryZ);
                        camera.setUnitsPerPixelSecondary(camera.getUnitsPerPixelSecondary()
                                .derive(oldUnitsPerPixelSecondary, true, true, false, false));
                        // Persist this unsolved state.
                        solutions.setSolutionsIssueSolved(this, false);
                        super.setState(state);
                    }
                }
            });
        }
        else if (isSolvedPrimaryXY(head)) {
            // Not the default camera.
            final boolean useDatum = DatumCalibrationFiducial.isEnabled(camera);
            final Location oldCameraOffsets = camera.getHeadOffsets();
            final CameraCalibrationState cameraCalibrationState = new CameraCalibrationState(camera); 
            solutions.add(new VisionFeatureIssue(
                    camera, 
                    camera,
                    head.getCalibrationPrimaryFiducialDiameter(),
                    "Determine the camera head offsets.", 
                    "Move the camera "+camera.getName()+" over the primary calibration fiducial and capture its offsets.",
                    Solutions.Severity.Fundamental,
                    "https://github.com/openpnp/openpnp/wiki/Vision-Solutions#down-looking-camera-offsets") {

                @Override 
                public void activate() throws Exception {
                    super.activate();
                    MainFrame.get().getMachineControls().setSelectedTool(camera);
                }

                @Override 
                public Solutions.Issue.CustomProperty[] getProperties() {
                    return useDatum ? datumPreviewProperties(this, camera, "Preview primary Datum FID1", false)
                            : super.getProperties();
                }

                @Override
                public String getExtendedDescription() {
                    if (useDatum) {
                        return "<html><p>Center the camera on the primary Datum PCB's small copper dot. "
                                + "Preview primary Datum FID1 checks the target. Accept measures the camera offsets "
                                + "using the same mark.</p></html>";
                    }
                    return "<html>"
                            + "<p>Once the calibration primary fiducial is captured you can use it to capture the camera head "
                            + "offsets (first approximation).</p><br/>"
                            + "<p>Jog camera " + camera.getName()
                            + " over the primary fiducial. Target it with the cross-hairs.</p><br/>"
                            + "<p>Adjust the <strong>Feature diameter</strong> up and down and see if it is detected right in the "
                            + "camera view. A green circle and cross-hairs should appear and hug the fiducial contour. "
                            + "Zoom the camera using the scroll-wheel.</p><br/>"
                            + "<p>Then press Accept to capture the offsets. The camera will perform a small calibration movement "
                            + "</html>";
                }

                @Override
                public boolean isForcedUnsolved() {
                    // When the camera is not at all calibrated. Always show this as unsolved.
                    return camera.getUnitsPerPixelPrimary().getX() <= 0.0 || camera.getUnitsPerPixelPrimary().getY() <= 0.0;
                }

                @Override
                public void setState(Solutions.State state) throws Exception {
                    if (state == State.Solved) {
                        if (! isSolvedPrimaryXY(head)) {
                            throw new Exception("The head "+head.getName()+" primary fiducial location X and Y must be set first.");
                        }

                        final State oldState = getState();
                        UiUtils.submitUiMachineTask(
                                () -> {
                                    Location fiducialLocation;
                                    if (useDatum) {
                                        fiducialLocation = calibrateDatumPosition(camera,
                                                head.getCalibrationPrimaryFiducialLocation(), false,
                                                "Camera offset Datum FID1 calibration");
                                    }
                                    else {
                                        autoCalibrateCamera(camera, camera, (double) featureDiameter,
                                                "Camera Positional Calibration", false, false);
                                        fiducialLocation = centerInOnSubjectLocation(camera, camera,
                                                head.getCalibrationPrimaryFiducialDiameter(),
                                                "Camera Positional Calibration", false);
                                    }
                                    // Determine the camera head offset (remember, we reset the head offset to zero above, so 
                                    // the camera now shows the true offset).
                                    Location headOffsets = camera.getHeadOffsets().add(head.getCalibrationPrimaryFiducialLocation().subtract(fiducialLocation));
                                    camera.setHeadOffsets(headOffsets);
                                    Logger.info("Set camera "+camera.getName()+" head offsets to "+headOffsets
                                            +" (previously "+oldCameraOffsets+")");
                                    return true;
                                },
                                (result) -> {
                                    UiUtils.messageBoxOnException(() -> super.setState(state));
                                    // Persist this solved state.
                                    solutions.setSolutionsIssueSolved(this, true);
                                },
                                (t) -> {
                                    UiUtils.showError(t);
                                    // restore old state
                                    UiUtils.messageBoxOnException(() -> setState(oldState));
                                });
                    }
                    else {
                        // Restore the camera offset
                        camera.setHeadOffsets(oldCameraOffsets);
                        cameraCalibrationState.restoreTo(camera);
                        // Persist this unsolved state.
                        solutions.setSolutionsIssueSolved(this, false);
                        super.setState(state);
                    }
                }
            });
        }
    }

    private final ThreadLocal<BottomCalibrationTrace> basicBottomTrace = new ThreadLocal<>();

    private void perUpLookingCameraSolutions(Solutions solutions, ReferenceHead head, 
            Camera defaultCamera, ReferenceNozzle defaultNozzle, ReferenceCamera camera) {
        if (isSolvedPrimaryXY(head) && isSolvedPrimaryZ(head)
                && (defaultNozzle.getHeadOffsets().isInitialized() || camera instanceof SimulatedUpCamera)) {
            final Location oldCameraOffsets = camera.getHeadOffsets();
            final CameraCalibrationState cameraCalibrationState = new CameraCalibrationState(camera); 
            solutions.add(new VisionFeatureIssue(
                    camera, camera, null,
                    "Determine the up-looking camera "+camera.getName()+" position and initial calibration.", 
                    "Move the nozzle "+defaultNozzle.getName()+" over the up-looking camera "+camera.getName()+" and capture the position.", 
                    Solutions.Severity.Fundamental,
                    "https://github.com/openpnp/openpnp/wiki/Vision-Solutions#up-looking-camera-offsets") {

                @Override 
                public void activate() throws Exception {
                    camera.ensureCameraVisible();
                    MainFrame.get().getMachineControls().setSelectedTool(defaultNozzle);
                }

                @Override
                public Solutions.Issue.CustomProperty[] getProperties() {
                    return new Solutions.Issue.CustomProperty[] {
                            new ActionProperty("", "Check the suction bore without moving the nozzle") {
                                @Override
                                public Action get() {
                                    return new AbstractAction("Preview nozzle bore") {
                                        @Override
                                        public void actionPerformed(ActionEvent event) {
                                            UiUtils.submitUiMachineTask(() -> {
                                                captureNozzleBore(camera, defaultNozzle, null, 60, "Nozzle bore", 1);
                                            });
                                        }
                                    };
                                }
                            }
                    };
                }

                @Override
                public String getExtendedDescription() {
                    return "<html><p>Load an empty nozzle tip on " + defaultNozzle.getName()
                            + " and jog it over the center of " + camera.getName() + " at its working height.</p>"
                            + "<p>Use Preview nozzle bore to verify the green marker is on the suction bore. "
                            + "Accept measures that bore at multiple positions and rotation angles to determine "
                            + "the camera position, orientation and scale.</p>"
                            + "<p>If enabled, autofocus will determine the precise Z location.</p></html>";
                }

                @Override
                public boolean isForcedUnsolved() {
                    // When the camera is not at all calibrated, always show this as unsolved.
                    return !camera.getLocation().isInitialized()
                            || camera.getUnitsPerPixelPrimary().getX() <= 0.0 || camera.getUnitsPerPixelPrimary().getY() <= 0.0;
                }

                private ReferenceNozzleTip referenceNozzleTip = null;
                private Length oldVisionDiameter = null;

                @Override
                public void setState(Solutions.State state) throws Exception {
                    if (state == State.Solved) {
                        if (! (defaultNozzle.getHeadOffsets().isInitialized() || camera instanceof SimulatedUpCamera)) {
                            throw new Exception("The nozzle "+defaultNozzle.getName()+" head offsets are not yet set. "
                                    + "You need to perform the \"Nozzle "+defaultNozzle.getName()+" offsets for the primary fiducial\" calibration first.");
                        }
                        // Re-evaluate the loaded nozzle tip, the user might have unloaded/loaded since the last findIssues().
                        // Note the referenceNozzleTip and oldVisionDiameter still need to be stored as members, to support undo.
                        referenceNozzleTip = (defaultNozzle.getNozzleTip() instanceof ReferenceNozzleTip) ?
                                (ReferenceNozzleTip)defaultNozzle.getNozzleTip() : null;
                        if (referenceNozzleTip == null) {
                            throw new Exception("The nozzle "+defaultNozzle.getName()+" has no nozzle tip loaded.");
                        }
                        oldVisionDiameter = referenceNozzleTip.getCalibration().getCalibrationTipDiameter();
                        final State oldState = getState();
                        final boolean autoFocus = (boolean)getChoice();
                        UiUtils.submitUiMachineTask(
                                () -> {
                                    var trace = BottomCalibrationTrace.open("basic", camera);
                                    basicBottomTrace.set(trace);
                                    try {
                                        // Perform preliminary camera calibration.
                                        Length visionDiameter = autoCalibrateCamera(camera, defaultNozzle, null, "Camera Positional Calibration", false, autoFocus);
                                        // Get the nozzle location.
                                        Location nozzleLocation = centerInOnSubjectLocation(camera, defaultNozzle, visionDiameter, "Camera Positional Calibration", false);
                                        // Determine the camera offsets, the nozzle now shows the true offset.
                                        Location headOffsets = nozzleLocation;
                                        camera.setHeadOffsets(nozzleLocation);
                                        Logger.info("Set camera "+camera.getName()+" offsets to "+headOffsets
                                                +" (previously "+oldCameraOffsets+")");
                                        referenceNozzleTip.getCalibration().setCalibrationTipDiameter(visionDiameter);
                                        Logger.info("Set nozzle tip "+referenceNozzleTip.getName()+" vision diameter to "+visionDiameter+" (previously "+oldVisionDiameter+")");
                                        if (trace != null) {
                                            trace.event("basic-result", "poseMmDeg", BottomCalibrationTrace.pose(nozzleLocation),
                                                    "unitsPerPixelMm", BottomCalibrationTrace.pose(camera.getUnitsPerPixelPrimary()),
                                                    "visionDiameterMm", visionDiameter.convertToUnits(LengthUnit.Millimeters).getValue(),
                                                    "rotationDeg", camera.getRotation(), "flipX", camera.isFlipX(), "flipY", camera.isFlipY());
                                        }
                                        return true;
                                    }
                                    catch (Exception e) {
                                        if (trace != null) {
                                            trace.event("basic-error", "message", e.toString());
                                        }
                                        throw e;
                                    }
                                    finally {
                                        basicBottomTrace.remove();
                                    }
                                },
                                (result) -> {
                                    UiUtils.messageBoxOnException(() -> super.setState(state));
                                    // Persist this solved state.
                                    solutions.setSolutionsIssueSolved(this, true);
                                },
                                (t) -> {
                                    UiUtils.showError(t);
                                    // restore old state
                                    UiUtils.messageBoxOnException(() -> setState(oldState));
                                });
                    }
                    else {
                        // Restore the camera offset
                        camera.setHeadOffsets(oldCameraOffsets);
                        cameraCalibrationState.restoreTo(camera);
                        if (referenceNozzleTip != null && oldVisionDiameter != null) {
                            // Restore the old vision diameter.
                            referenceNozzleTip.getCalibration().setCalibrationTipDiameter(oldVisionDiameter);
                        }
                        // Persist this unsolved state.
                        solutions.setSolutionsIssueSolved(this, false);
                        super.setState(state);
                    }
                }
            });
        }
    }

    private void perNozzleSolutions(Solutions solutions, ReferenceHead head, ReferenceCamera defaultCamera, Nozzle defaultNozzle, ReferenceNozzle nozzle) {
        if (isSolvedPrimaryXY(head) 
                && (isSolvedPrimaryZ(head) || defaultNozzle == nozzle)
                && nozzle.getSafeZ() != null) {
            final Location oldPrimaryFiducialLocation = head.getCalibrationPrimaryFiducialLocation();
            final Location oldSecondaryFiducialLocation = head.getCalibrationSecondaryFiducialLocation();
            final Location oldPrimaryUpp = defaultCamera.getUnitsPerPixelPrimary();
            final Location oldSecondaryUpp = defaultCamera.getUnitsPerPixelSecondary();

            final Location oldNozzleOffsets = nozzle.getHeadOffsets();
            final Length oldPrimaryZ = defaultCamera.getCameraPrimaryZ();
            final Length oldSecondaryZ = defaultCamera.getCameraSecondaryZ();
            final boolean oldEnabled3D = defaultCamera.isEnableUnitsPerPixel3D();

            if (defaultNozzle == nozzle
                    && oldPrimaryFiducialLocation.getLengthZ().isInitialized()
                    && oldSecondaryFiducialLocation.getLengthZ().isInitialized()
                    && Math.abs(oldPrimaryFiducialLocation.getLengthZ()
                            .subtract(oldSecondaryFiducialLocation.getLengthZ())
                            .convertToUnits(LengthUnit.Millimeters).getValue()) < fiducialsMinimumZOffsetMm) {
                solutions.add(new Solutions.PlainIssue(
                        head, 
                        "Primary/secondary calibration fiducial Z too close together.", 
                        "Head "+head.getName()+" primary and secondary calibration fiducial Z coordinates must be at least "
                                +fiducialsMinimumZOffsetMm+"\u00A0mm apart.", 
                                Solutions.Severity.Error,
                        "https://github.com/openpnp/openpnp/wiki/Vision-Solutions#nozzle-offsets"));
            }

            for (boolean primary : (nozzle == defaultNozzle && isSolvedSecondaryXY(head)) ? new boolean [] {true, false} : new boolean [] {true} ) {
                String qualifier = primary ? "primary" : "secondary";
                Location oldLocation = primary ? oldPrimaryFiducialLocation : oldSecondaryFiducialLocation;
                boolean isNonZeroReferenceZOffset = (primary 
                        && nozzle == defaultNozzle 
                        && Math.abs(nozzle.getHeadOffsets().getLengthZ()
                        .convertToUnits(LengthUnit.Millimeters).getValue()) > 0.1);
                if (defaultNozzle == nozzle
                        && oldLocation.getLengthZ().isInitialized()
                        && oldLocation.getLengthZ().compareTo(nozzle.getSafeZ()) >= 0) {
                    solutions.add(new Solutions.PlainIssue(
                            nozzle, 
                            "Safe Z of Nozzle "+nozzle.getName()+" lower than "+qualifier+" fiducial Z.", 
                            "Safe Z of Nozzle "+nozzle.getName()+" is lower than the calibration "+qualifier+" fiducial Z. "
                                    + "Please change the calibration rig "+qualifier+" height or adjust Safe Z.", 
                            Solutions.Severity.Error,
                            "https://github.com/openpnp/openpnp/wiki/Vision-Solutions#nozzle-offsets"));
                }
                solutions.add(new Solutions.Issue(
                        nozzle, 
                        "Nozzle "+nozzle.getName()+" offsets for the "+qualifier+" fiducial.", 
                        "Move the nozzle "+nozzle.getName()+" to the "+qualifier+" calibration fiducial and capture its offsets.", 
                        Solutions.Severity.Fundamental,
                        "https://github.com/openpnp/openpnp/wiki/Vision-Solutions#nozzle-offsets") {

                    @Override 
                    public void activate() throws Exception {
                        MainFrame.get().getMachineControls().setSelectedTool(nozzle);
                    }

                    @Override 
                    public String getExtendedDescription() {
                        return "<html>"
                                + "<p>Once the calibration "+qualifier+" fiducial is captured in X, Y you can use it to capture the nozzle head "
                                + "offsets (first approximation).</p><br/>"
                                + ((nozzle == defaultNozzle) ? 
                                        "<p>This will also capture the calibration "+qualifier+" fiducial Z coordinate.</p><br/>" : 
                                            "<p>This will also equalize Z of nozzle "+nozzle.getName()+" to Z of the default nozzle "+defaultNozzle.getName()+".</p><br/>")
                                + (isNonZeroReferenceZOffset ?
                                        "<p><strong color=\"red\">CAUTION:</strong> A non-zero head offsets Z has been detected on "
                                        + "default nozzle "+nozzle.getName()+". "
                                        + "Accepting this solution will reset it to zero, creating the new reference in Z. "
                                        + "This will change the meaning of Z coordinates that have already been captured. "
                                        + "Do not accept this solution, unless you are confident this is OK. "
                                        + "In the worst case, this may lead to machine collisions! "
                                        + "<strong color=\"red\">You have been warned!</strong></p><br/>" : 
                                        "")
                                + "<p>Jog nozzle " + nozzle.getName()
                                + " over the "+qualifier+" fiducial. Lower the nozzle tip down until it touches the fiducial.</p><br/>"
                                        + "<p><strong style=\"color:red;\">CAUTION:</strong> this is a very important Z coordinate, please capture it with care.</p><br/>"
                                        + "<p>Then press Accept to capture the nozzle head offsets.</p>"
                                + "</html>";
                    }

                    @Override
                    public boolean isForcedUnsolved() {
                        // Always show this as unsolved, if data is missing/invalid.
                        if (nozzle == defaultNozzle) {
                            if (primary) {
                                if (!defaultCamera.getDefaultZ().equals(head.getCalibrationPrimaryFiducialLocation().getLengthZ())) {
                                    return true;
                                }
                            }
                            return !(primary ? isSolvedPrimaryZ(head) : isSolvedSecondaryZ(head));
                        }
                        return false;
                    }

                    @Override
                    public void setState(Solutions.State state) throws Exception {
                        if (state == State.Solved) {
                            // Check pre-conditions.
                            if (nozzle.getSafeZ() == null) {
                                throw new Exception("The nozzle "+nozzle.getName()+" Z axis Safe Z Zone must be set first.");
                            }
                            if (! isSolvedPrimaryXY(head)) {
                                throw new Exception("The head "+head.getName()+" primary fiducial location X and Y must be set first.");
                            }
                            if (! (defaultNozzle == nozzle || isSolvedPrimaryZ(head))) {
                                throw new Exception("The head "+head.getName()+" primary fiducial location Z must be set first.");
                            }
                            if (!primary) {
                                if (! isSolvedSecondaryXY(head)) {
                                    throw new Exception("The head "+head.getName()+" secondary fiducial location X and Y must be set first.");
                                }
                            }
                            final State oldState = getState();
                            UiUtils.submitUiMachineTask(
                                    () -> {
                                        Location headOffsetsBefore = nozzle.getHeadOffsets();
                                        if (primary) {
                                            // Reset any former head offset to zero.
                                            nozzle.setHeadOffsets(Location.origin);
                                        }
                                        // Get the pure nozzle location.
                                        Location nozzleLocation = nozzle.getLocation();
                                        if (nozzle == defaultNozzle) {
                                            // This is the reference nozzle, set the Z of the fiducial.
                                            if (nozzle.getSafeZ().compareTo(nozzleLocation.getLengthZ()) <= 0) {
                                                throw new Exception("The calibration "+qualifier+" fidcuial Z must be lower than Safe Z.");
                                            }
                                            else if (!primary
                                                    && Math.abs(head.getCalibrationPrimaryFiducialLocation().getLengthZ()
                                                    .subtract(nozzleLocation.getLengthZ())
                                                    .convertToUnits(LengthUnit.Millimeters).getValue()) < fiducialsMinimumZOffsetMm) {
                                                throw new Exception("Primary and secondary calibration fidcuial Z must be more than "
                                                        +fiducialsMinimumZOffsetMm+"\u00A0mm apart.");
                                            }
                                            if (primary) {
                                                head.setCalibrationPrimaryFiducialLocation(head.getCalibrationPrimaryFiducialLocation()
                                                        .derive(nozzleLocation, false, false, true, false));
                                            }
                                            else {
                                                head.setCalibrationSecondaryFiducialLocation(head.getCalibrationSecondaryFiducialLocation()
                                                        .derive(nozzleLocation, false, false, true, false));
                                            }
                                            if (primary) {
                                                Location upp = defaultCamera.getUnitsPerPixelPrimary()
                                                        .derive(nozzleLocation, false, false, true, false);
                                                defaultCamera.setUnitsPerPixelPrimary(upp);
                                                defaultCamera.setDefaultZ(nozzleLocation.getLengthZ());
                                            }
                                            else {
                                                Location upp = defaultCamera.getUnitsPerPixelSecondary()
                                                        .derive(nozzleLocation, false, false, true, false);
                                                defaultCamera.setUnitsPerPixelSecondary(upp);
                                                defaultCamera.setEnableUnitsPerPixel3D(true);
                                            }
                                        }
                                        if (primary) {
                                            // Determine the nozzle head offset.
                                            // Note 1: Remember, we reset the head offsets to zero above, so the nozzle now shows the true offset.
                                            // Note 2: The Z fiducial location Z was set to the default nozzle location Z (see above), so the Z offset will
                                            // be 0 for the default nozzle, but equalize Z for any other nozzle.
                                            Location headOffsets = head.getCalibrationPrimaryFiducialLocation().subtract(nozzleLocation);
                                            if (headOffsetsBefore.getLinearLengthTo(headOffsets)
                                                    .compareTo(head.getCalibrationPrimaryFiducialDiameter().multiply(0.5)) < 0) {
                                                // Offsets that are too close (inside the fiducial) are not updated. They might already have been
                                                // auto-calibrated precisely, and we want to keep them over these "guestimated" offsets we get from looking at a
                                                // nozzle tip from the side here.
                                                Logger.info("Not setting nozzle "+nozzle.getName()+" head X, Y offsets to rough "+headOffsets+" as these are close to "
                                                        + "existing offsets "+headOffsetsBefore+" and existing offsets might already have been auto-calibrated. Only setting Z.");
                                                // Just use the Z.
                                                headOffsets = headOffsetsBefore.deriveLengths(null, null, headOffsets.getLengthZ(), null);
                                            }
                                            nozzle.setHeadOffsets(headOffsets);
                                            Logger.info("Set nozzle "+nozzle.getName()+" head offsets to "+headOffsets+" (previously "+headOffsetsBefore+")");
                                        }
                                        return true;
                                    },
                                    (result) -> {
                                        UiUtils.messageBoxOnException(() -> super.setState(state));
                                        // Persist this solved state.
                                        solutions.setSolutionsIssueSolved(this, true);
                                    },
                                    (t) -> {
                                        UiUtils.showError(t);
                                        // restore old state
                                        UiUtils.messageBoxOnException(() -> setState(oldState));
                                    });
                        }
                        else {
                            restore();
                            // Persist this unsolved state.
                            solutions.setSolutionsIssueSolved(this, false);
                            super.setState(state);
                        }
                    }

                    private void restore() {
                        if (primary) {
                            // Restore the nozzle offset
                            nozzle.setHeadOffsets(oldNozzleOffsets);
                        }
                        if (nozzle == defaultNozzle) {
                            // Restore the old fiducial Z.
                            if (primary) {
                                head.setCalibrationPrimaryFiducialLocation(head.getCalibrationPrimaryFiducialLocation()
                                        .derive(oldPrimaryFiducialLocation, false, false, true, false));
                            }
                            else {
                                head.setCalibrationSecondaryFiducialLocation(head.getCalibrationSecondaryFiducialLocation()
                                        .derive(oldSecondaryFiducialLocation, false, false, true, false));
                            }
                            if (primary) {
                                // Restore UPP Z stuff.
                                Location upp = defaultCamera.getUnitsPerPixelPrimary()
                                        .derive(oldPrimaryUpp, false, false, true, false);
                                defaultCamera.setUnitsPerPixelPrimary(upp);
                                defaultCamera.setCameraPrimaryZ(oldPrimaryZ);
                            }
                            else {
                                // Restore UPP Z stuff.
                                Location upp = defaultCamera.getUnitsPerPixelSecondary()
                                        .derive(oldSecondaryUpp, false, false, true, false);
                                defaultCamera.setUnitsPerPixelSecondary(upp);
                                defaultCamera.setCameraSecondaryZ(oldSecondaryZ);
                                defaultCamera.setEnableUnitsPerPixel3D(oldEnabled3D);
                            }
                        }
                    }
                });
            }
        }
    }

    private void perHeadSolutions(Solutions solutions, ReferenceHead head, ReferenceCamera defaultCamera) {
        // Visual Homing
        if (defaultCamera.getUnitsPerPixelPrimary().isInitialized()
                && head.getVisualHomingMethod() == VisualHomingMethod.None) {
            final boolean useDatum = DatumCalibrationFiducial.isEnabled(defaultCamera);
            final Location oldFiducialLocation = head.getHomingFiducialLocation();
            final Length oldFiducialDiameter = getHomingFiducialDiameter();
            solutions.add(new VisionFeatureIssue(
                    head, 
                    defaultCamera,
                    oldFiducialDiameter,
                    "Enable Visual Homing.", 
                    "Mount a permanent fiducial to your machine and use it for repeatable precision X/Y homing.", 
                    Solutions.Severity.Suggestion,
                    "https://github.com/openpnp/openpnp/wiki/Visual-Homing") {

                @Override 
                public void activate() throws Exception {
                    MainFrame.get().getMachineControls().setSelectedTool(defaultCamera);
                    defaultCamera.ensureCameraVisible();
                }

                @Override 
                public Solutions.Issue.CustomProperty[] getProperties() {
                    return useDatum ? datumPreviewProperties(this, defaultCamera, "Preview homing Datum FID1", false)
                            : super.getProperties();
                }

                @Override
                public String getExtendedDescription() {
                    if (useDatum) {
                        return "<html><p>After referencing the axes, jog the Top camera over the small copper dot "
                                + "in the center of the primary Datum PCB. Preview homing Datum FID1 shows the "
                                + "recognized point. Accept records it for visual homing.</p></html>";
                    }
                    return "<html>"
                            + "<p>Mount a permanent fiducial to your machine table. Choose a mounting point that is mechanically coupled to the "
                            + "most important parts of your machine table. Make sure it is very unlikely you will ever need to change this new "
                            + "frame of reference. The fiducial must be at the same Z level as the PCB surface. More information is avaible "
                            + "online, please press the blue Info button (below).</p><br/>"
                            + "<p>Home the machine by means of your controller/manually. The controller must presently work in the wanted "
                            + "coordinate system.</p><br/>"
                            + "<p>Jog camera "+defaultCamera.getName()+" over the fiducial. Target it roughly with the cross-hairs.</p><br/>"
                            + "<p>Adjust the <strong>Feature diameter</strong> up and down and see if it is detected right in the "
                            + "camera view. A green circle and cross-hairs should appear and hug the fiducial contour. "
                            + "Zoom the camera using the scroll-wheel.</p><br/>"
                            + "<p>Then press Accept to detect the precise position of the fiducial and set it up for visual homing.</p><br/>"
                            + "<p>Note: This will not change your present machine coordinate system, but rather pin it down to the fiducial. "
                            + "If the mechanics were to change slightly in the future (e.g. a homing end-switch slightly moved), the "
                            + "homing fiducial will still be able to precisely preserve the frame of reference in X and Y.</p>"
                            + "</html>";
                }

                @Override
                public Icon getExtendedIcon() {
                    return Icons.home;
                }

                @Override
                public void setState(Solutions.State state) throws Exception {
                    if (state == State.Solved) {
                        if (! defaultCamera.getUnitsPerPixelPrimary().isInitialized()) {
                            throw new Exception("The camera "+defaultCamera.getName()+" has no initial calibration. "
                                    + "Use the \"Primary calibration fiducial position and initial camera calibration\".");
                        }
                        final State oldState = getState();
                        UiUtils.submitUiMachineTask(
                                () -> {
                                    if (useDatum) {
                                        teachDatumHoming(head, defaultCamera);
                                    }
                                    else {
                                        Circle fiducial = getSubjectPixelLocation(defaultCamera, null,
                                                new Circle(0, 0, featureDiameter), 0, null, null, false);
                                        calibrateVisualHoming(head, defaultCamera,
                                                defaultCamera.getUnitsPerPixelPrimary().getLengthX()
                                                        .multiply(fiducial.getDiameter()));
                                    }
                                    return true;
                                },
                                (result) -> {
                                    UiUtils.messageBoxOnException(() -> super.setState(state));
                                },
                                (t) -> {
                                    UiUtils.showError(t);
                                    // restore old state
                                    UiUtils.messageBoxOnException(() -> setState(oldState));
                                });
                    }
                    else {
                        head.setHomingFiducialLocation(oldFiducialLocation);
                        head.setVisualHomingMethod(VisualHomingMethod.None);
                        VisionUtils.readyHomingFiducialWithDiameter(oldFiducialDiameter, true);
                        super.setState(state);
                    }
                }
            });

        }
    }

    private Solutions.Issue.CustomProperty[] datumPreviewProperties(Solutions.Issue issue, ReferenceCamera camera, String name,
            boolean secondary) {
        return new Solutions.Issue.CustomProperty[] {
                issue.new ActionProperty("", "Check the central Datum PCB mark without moving the camera") {
                    @Override
                    public Action get() {
                        return new AbstractAction(name) {
                            @Override
                            public void actionPerformed(ActionEvent event) {
                                UiUtils.submitUiMachineTask(() -> {
                                    try (var detector = new DatumCalibrationFiducial()) {
                                        captureDatumFiducial(camera, detector, null, name, secondary);
                                    }
                                });
                            }
                        };
                    }
                }
        };
    }

    private static Length datumDiameter() {
        return new Length(DatumCalibrationFiducial.NOMINAL_DIAMETER_MM, LengthUnit.Millimeters);
    }

    public void teachDatumHoming(ReferenceHead head, ReferenceCamera camera) throws Exception {
        Location found;
        try (var detector = new DatumCalibrationFiducial()) {
            Circle hit = captureDatumFiducial(camera, detector, null, "Visual homing Datum FID1", false);
            Location scale = camera.getUnitsPerPixel(head.getCalibrationPrimaryFiducialLocation().getLengthZ());
            found = datumLocation(camera.getLocation(), scale, camera.getWidth(), camera.getHeight(), hit);
        }
        VisionUtils.readyHomingFiducialWithDiameter(datumDiameter(), true);
        head.setHomingFiducialLocation(head.getHomingFiducialLocation().derive(found, true, true, false, false));
        head.setVisualHomingMethod(VisualHomingMethod.ResetToFiducialLocation);
    }

    private Location calibrateDatumPosition(ReferenceCamera camera, Location previous, boolean secondary,
            String diagnostics) throws Exception {
        try (var detector = new DatumCalibrationFiducial()) {
            var advanced = camera.getAdvancedCalibration();
            if (advanced.isApplied()) {
                Circle hit = captureDatumFiducial(camera, detector, null, diagnostics, secondary);
                Location scale = camera.getUnitsPerPixel(previous.getLengthZ());
                return datumLocation(camera.getLocation(), scale, camera.getWidth(), camera.getHeight(), hit);
            }
            autoCalibrateCamera(camera, camera, null, diagnostics, secondary, false, detector);
            return centerInOnSubjectLocation(camera, camera, datumDiameter(), diagnostics, secondary, detector);
        }
    }

    private static class CameraCalibrationState {
        boolean flipX;
        boolean flipY;
        double rotation;
        Location unitsPerPixel;
        Length primaryZ;

        CameraCalibrationState (ReferenceCamera camera) {
            flipX = camera.isFlipX();
            flipY = camera.isFlipY();
            rotation = camera.getRotation();
            unitsPerPixel = camera.getUnitsPerPixelPrimary();
            primaryZ = camera.getCameraPrimaryZ();
        }

        void restoreTo(ReferenceCamera camera) {
            camera.setFlipX(flipX);
            camera.setFlipY(flipY);
            camera.setRotation(rotation);
            camera.setCameraPrimaryZ(primaryZ);
            camera.setUnitsPerPixel(camera.getUnitsPerPixelPrimary()
                    .derive(unitsPerPixel, true, true, false, false));
        }
    }

    /**
     * As we don't know anything about the camera yet, the preliminary auto-calibration is somewhat of a chicken and egg
     * proposition. The current solution is very simple: we just stake out three points in the camera view that we assume 
     * will always fit in (see {@link #zeroKnowledgeDisplacementMm} The three points define the X and Y axis grid. 
     * 
     * @param camera
     * @param movable
     * @param expectedDiameter
     * @param diagnostics
     * @param secondary true if this should calibrate the secondary units per pixel
     * @return The diameter of the detected feature.
     * @throws Exception
     */
    public Length autoCalibrateCamera(ReferenceCamera camera, HeadMountable movable, Double expectedDiameter, String diagnostics, boolean secondary, boolean autoFocus) 
            throws Exception {
        return autoCalibrateCamera(camera, movable, expectedDiameter, diagnostics, secondary, autoFocus, null);
    }

    private Length autoCalibrateCamera(ReferenceCamera camera, HeadMountable movable, Double expectedDiameter,
            String diagnostics, boolean secondary, boolean autoFocus, DatumCalibrationFiducial detector)
            throws Exception {
        if (camera.getAdvancedCalibration().isApplied()) {
            throw new Exception("Preliminary camera "+camera.getName()+" calibration cannot be performed, "
                    + "because the Advanced Camera Calibration is already active.");
        }
        boolean nozzleBore = camera.getLooking() == Looking.Up && movable instanceof Nozzle;
        Location initialLocation = movable.getLocation();
        // Temporarily set very conservative settling (calibration can happen before or after Camera Settling has been configured).
        SettleMethod oldSettleMethod = camera.getSettleMethod();
        long oldSettleTime = camera.getSettleTimeMs();
        camera.setSettleMethod(SettleMethod.FixedTime);
        camera.setSettleTimeMs(Math.max(oldSettleTime, zeroKnowledgeSettleTimeMs));
        boolean moved = false;
        try {
            if (!secondary) {
                // Reset camera transforms.
                camera.setFlipX(false);
                camera.setFlipY(false);
                camera.setRotation(0);
            }

            if (nozzleBore) {
                moved = true;
            }
            Circle expectedOffsetsAndDiameter; 
            if (expectedDiameter == null) { 
                // Detect the diameter.
                expectedOffsetsAndDiameter = calibrationObservation(camera, movable, detector, null, zeroKnowledgeDisplacementRatio, diagnostics, secondary);
            }
            else {
                expectedOffsetsAndDiameter = new Circle(0,  0, expectedDiameter);
                // Detect the true diameter.
                expectedOffsetsAndDiameter = calibrationObservation(camera, movable, detector, expectedOffsetsAndDiameter, zeroKnowledgeDisplacementRatio, diagnostics, secondary);
            }
            // Center offset 0, 0 expected.
            expectedOffsetsAndDiameter.setX(0); 
            expectedOffsetsAndDiameter.setY(0); 

            // Perform zero knowledge calibration motion pattern.
            double displacementAbsMm = zeroKnowledgeDisplacementMm;
            Location unitsPerPixel = new Location();
            Length featureDiameter = null;
            for (int pass = 0; pass < 3; pass++) {
                double displacementMm = displacementAbsMm;
                if (movable == camera) {
                    // We're moving the camera, so the displacement of the subject in the camera view is seen reversed
                    // e.g. when we move the camera 1mm to the right, the subject as seen in the camera view goes 
                    // 1mm to the left.  
                    displacementMm = -displacementMm;
                }
                // else: we are moving the camera subject and displacement is seen as is.

                // X Axis 
                Location originLocationX = initialLocation.add(new Location(LengthUnit.Millimeters,
                        -displacementMm * 0.5, 0, 0, 0));
                moved = true;
                zeroKnowledgeMoveTo(movable, originLocationX, pass == 0);
                if (featureDiameter != null) {
                    expectedOffsetsAndDiameter = getExpectedOffsetsAndDiameter(camera, movable, initialLocation, featureDiameter, secondary);
                }
                Circle originX = calibrationObservation(camera, movable, detector, expectedOffsetsAndDiameter, zeroKnowledgeDisplacementRatio, diagnostics, secondary);
                Location displacedXLocation = originLocationX.add(
                        new Location(LengthUnit.Millimeters, displacementMm, 0, 0, 0));
                zeroKnowledgeMoveTo(movable, displacedXLocation, false);
                if (featureDiameter != null) {
                    expectedOffsetsAndDiameter = getExpectedOffsetsAndDiameter(camera, movable, initialLocation, featureDiameter, secondary);
                }
                Circle displacedX = calibrationObservation(camera, movable, detector, expectedOffsetsAndDiameter, zeroKnowledgeDisplacementRatio, diagnostics, secondary);
                // Note: pixel coordinate system has flipped Y.
                double dxX = displacedX.x - originX.x;
                double dyX = -(displacedX.y - originX.y);

                // Y Axis 
                Location originLocationY = initialLocation.add(new Location(LengthUnit.Millimeters,
                        0, -displacementMm * 0.5, 0, 0));
                zeroKnowledgeMoveTo(movable, originLocationY, false);
                if (featureDiameter != null) {
                    expectedOffsetsAndDiameter = getExpectedOffsetsAndDiameter(camera, movable, initialLocation, featureDiameter, secondary);
                }
                Circle originY = calibrationObservation(camera, movable, detector, expectedOffsetsAndDiameter, zeroKnowledgeDisplacementRatio, diagnostics, secondary);
                Location displacedYLocation = originLocationY.add(
                        new Location(LengthUnit.Millimeters, 0, displacementMm, 0, 0));
                zeroKnowledgeMoveTo(movable, displacedYLocation, false);
                if (featureDiameter != null) {
                    expectedOffsetsAndDiameter = getExpectedOffsetsAndDiameter(camera, movable, initialLocation, featureDiameter, secondary);
                }
                Circle displacedY = calibrationObservation(camera, movable, detector, expectedOffsetsAndDiameter, zeroKnowledgeDisplacementRatio, diagnostics, secondary);
                // Note: pixel coordinate system has flipped Y.
                double dxY = displacedY.x - originY.x;
                double dyY = -(displacedY.y - originY.y);

                var trace = basicBottomTrace.get();
                if (trace != null) {
                    trace.event("basic-motion", "pass", pass, "travelMm", displacementAbsMm,
                            "xMovePx", new double[] {dxX, dyX}, "yMovePx", new double[] {dxY, dyY},
                            "throughFrame", trace.nextFrame() - 1);
                }
                boolean landscape = Math.abs(dxX) > Math.abs(dyX);
                Location measuredUnitsPerPixel = calibrationUnitsPerPixel(displacementAbsMm,
                        landscape ? dxX : dyX, landscape ? dyY : dxY);

                if (detector != null && secondary && (!landscape || dxX <= 0 || dyY <= 0)) {
                    throw new Exception("Secondary Datum FID1 motion did not confirm the primary camera orientation.");
                }
                // Compute or confirm camera transform
                boolean confirmed = false;
                if (landscape) {
                    // Landscape orientation.
                    if (dxX > 0 && dyY > 0) {
                        // 0°
                        confirmed = true;
                    }
                    else if (dxX > 0 && dyY < 0) {
                        // Mirrored on X axis
                        camera.setFlipX(true);
                    }
                    else if (dxX < 0 && dyY < 0) {
                        // 180°
                        camera.setFlipX(true);
                        camera.setFlipY(true);
                    }
                    else if (dxX < 0 && dyY > 0) {
                        // Mirrored on Y axis
                        camera.setFlipY(true);
                    }
                }
                else {
                    // Portrait orientation.
                    if (dxX > 0 && dyY > 0) {
                        // 0°
                        confirmed = true;
                    }
                    else if (dxY > 0 && dyX < 0) {
                        // 90°
                        camera.setRotation(90);
                    }
                    else if (dxY > 0 && dyX > 0) {
                        // 90°, mirrored on Y axis
                        camera.setRotation(90);
                        camera.setFlipY(true);
                    }
                    else if (dxY < 0 && dyX > 0) {
                        // 270°
                        camera.setRotation(270);
                    }
                    else if (dxY < 0 && dyX < 0) {
                        // 90°, mirrored on X axis
                        camera.setRotation(90);
                        camera.setFlipX(true);
                    }
                }
                // Settings after this pass.
                unitsPerPixel = measuredUnitsPerPixel;
                double diameterPixels = nozzleBore
                        ? (originX.getDiameter() + displacedX.getDiameter() + originY.getDiameter() + displacedY.getDiameter()) / 4
                        : expectedOffsetsAndDiameter.getDiameter();
                featureDiameter = detector == null
                        ? new Length(diameterPixels * unitsPerPixel.getX(), unitsPerPixel.getUnits())
                        : datumDiameter();
                if (secondary) {
                    // Keep Z (for now).
                    if (camera.getUnitsPerPixelSecondary() != null) {
                        unitsPerPixel = unitsPerPixel.derive(camera.getUnitsPerPixelSecondary(), false, false, true, false);
                    }
                    camera.setUnitsPerPixelSecondary(unitsPerPixel);
                    camera.setCameraSecondaryZ(camera.getCameraPhysicalLocation().getLengthZ());
                }
                else {
                    // Keep Z (for now).
                    unitsPerPixel = unitsPerPixel.derive(camera.getUnitsPerPixelPrimary(), false, false, true, false);
                    camera.setUnitsPerPixelPrimary(unitsPerPixel);
                    camera.setCameraPrimaryZ(camera.getCameraPhysicalLocation().getLengthZ());
                }

                if (autoFocus == true && pass == 0 && movable != camera && zeroKnowledgeAutoFocusDepthMm != 0) {
                    // Auto-focus and set Z of camera.
                    Location location0 = initialLocation.add(new Location(LengthUnit.Millimeters, 0, 0, zeroKnowledgeAutoFocusDepthMm, 0));
                    Location location1 = initialLocation.add(new Location(LengthUnit.Millimeters, 0, 0, -zeroKnowledgeAutoFocusDepthMm, 0));
                    AutoFocusProvider focus = new AutoFocusProvider();
                    initialLocation = nozzleBore
                            ? focus.autoFocusNozzleBore(camera, movable, location0, location1,
                                    ((Nozzle) movable).getNozzleTip().getName(), basicBottomTrace.get())
                            : focus.autoFocus(camera, movable, featureDiameter.multiply(4), location0, location1);
                    Location cameraHeadOffsetsNew = camera.getHeadOffsets().derive(initialLocation, false, false, true, false);
                    Logger.info("Setting camera "+camera.getName()+" Z to "+cameraHeadOffsetsNew.getLengthZ()+" (previously "+camera.getHeadOffsets().getLengthZ());
                    camera.setHeadOffsets(cameraHeadOffsetsNew);
                }

                if (pass > 0) {
                    if (!confirmed) {
                        throw new Exception("The camera rotation/mirroring detected earlier was not confirmed.");
                    }
                    // Fine-adjust rotation
                    double angle = Math.toDegrees(Math.atan2(dyX, dxX));
                    if (camera.isFlipX() ^ camera.isFlipY()) {
                        angle = -angle;
                    }
                    if (detector == null || !secondary) {
                        camera.setRotation(camera.getRotation() - angle);
                    }
                }
                // make sure to record a new image at rotation to reset width and height on the camera. 
                camera.lightSettleAndCapture();

                // Next displacement nearer to edge on the smaller of camera width, height.
                displacementAbsMm = Math.min(camera.getWidth(), camera.getHeight())*(pass + 1)*0.25
                        *unitsPerPixel.convertToUnits(LengthUnit.Millimeters).getX(); 
            }
            return featureDiameter;
        }
        finally {
            try {
                if (moved) {
                    zeroKnowledgeMoveTo(movable, initialLocation, true);
                }
            }
            finally {
                camera.setSettleMethod(oldSettleMethod);
                camera.setSettleTimeMs(oldSettleTime);
            }
        }
    }

    static Location calibrationUnitsPerPixel(double travelMm, double xPixels, double yPixels)
            throws Exception {
        if (!Double.isFinite(travelMm) || travelMm <= 0
                || !Double.isFinite(xPixels) || !Double.isFinite(yPixels)
                || Math.abs(xPixels) < 1 || Math.abs(yPixels) < 1) {
            throw new Exception(String.format(java.util.Locale.ROOT,
                    "Camera calibration could not measure XY motion (X %.2f px, Y %.2f px). "
                    + "Center the camera on the calibration dot and verify it follows movement along both axes.",
                    Math.abs(xPixels), Math.abs(yPixels)));
        }
        return new Location(LengthUnit.Millimeters,
                travelMm / Math.abs(xPixels), travelMm / Math.abs(yPixels), 0, 0);
    }

    /**
     * A fiducial/nozzle tip locator using the same built-in subject detection as the auto-calibration. This supports vision calibration
     * early in the machine setup process, i.e. long before the user should be confronted with editing fiducial locator and 
     * nozzle tip calibration pipelines.
     * 
     * @param camera
     * @param movable
     * @param diagnostics
     * @param secondary 
     * @return
     * @throws Exception
     */
    public Location centerInOnSubjectLocation(ReferenceCamera camera, HeadMountable movable, Length subjectDiameter, String diagnostics, boolean secondary) 
            throws Exception {
        return centerInOnSubjectLocation(camera, movable, subjectDiameter, diagnostics, secondary, null);
    }

    Location centerInOnSubjectLocation(ReferenceCamera camera, HeadMountable movable,
            Length subjectDiameter, String diagnostics, boolean secondary, DatumCalibrationFiducial detector)
            throws Exception {
        Location location = movable.getLocation();
        Circle expectedOffsetsAndDiameter =
                getExpectedOffsetsAndDiameter(camera, movable, location, subjectDiameter, secondary);
        for (int pass = 0; pass < zeroKnowledgeFiducialLocatorPasses ; pass++) {
            // Note, we cannot use the VisionUtils functionality yet, need to do it ourselves. 
            Circle detected = calibrationObservation(camera, movable, detector, expectedOffsetsAndDiameter, 0, diagnostics, secondary);
            // Calculate the difference between the center of the image to the center of the match.
            double offsetX = detected.x - ((double) camera.getWidth() / 2);
            double offsetY = ((double) camera.getHeight() / 2) - detected.y;
            // And convert pixels to primary or secondary units 
            Location unitsPerPixel = secondary ?  camera.getUnitsPerPixelSecondary() : camera.getUnitsPerPixelPrimary();
            offsetX *= unitsPerPixel.getX();
            offsetY *= unitsPerPixel.getY();
            Location offset = new Location(unitsPerPixel.getUnits(), offsetX, offsetY, 0, 0);
            Location subjectLocation = camera.getLocation().add(offset);
            if (movable == camera) {
                // When the camera is the movable, we can simply move it to the detected location.
                location = subjectLocation;
            }
            else {
                // When the camera is not the movable, i.e. the movable is the subject, then we need to move
                // the subject to the camera.
                Location offsets = camera.getLocation().subtract(subjectLocation);
                location = location.add(offsets);
            }
            zeroKnowledgeMoveTo(movable, location, pass == 0);
        }
        return location;
    }

    private Circle calibrationObservation(ReferenceCamera camera, HeadMountable movable,
            DatumCalibrationFiducial detector, Circle expected, double search, String diagnostics,
            boolean secondary) throws Exception {
        if (camera.getLooking() == Looking.Up && movable instanceof Nozzle) {
            double searchPixels = Math.max(60, Math.min(camera.getWidth(), camera.getHeight()) * search / 2);
            return averageNozzleShots((Nozzle) movable, () ->
                    captureNozzleBore(camera, (Nozzle) movable, expected, searchPixels, diagnostics, 3));
        }
        return detector == null ? getSubjectPixelLocation(camera, movable, expected, search, diagnostics, null, false)
                : captureDatumFiducial(camera, detector, expected, diagnostics, secondary);
    }

    private Circle captureNozzleBore(ReferenceCamera camera, Nozzle nozzle, Circle expected,
            double search, String diagnostics, int attempts) throws Exception {
        if (nozzle.getNozzleTip() == null) {
            throw new Exception("Load an empty nozzle tip on " + nozzle.getName() + ".");
        }
        String tipName = nozzle.getNozzleTip().getName();
        var trace = basicBottomTrace.get();
        for (int attempt = 0; attempt < attempts; attempt++) {
            BufferedImage frame = camera.lightSettleAndCapture();
            if (frame == null && trace == null) {
                continue;
            }
            double x = (frame == null ? camera.getWidth() : frame.getWidth()) / 2.0
                    + (expected == null ? 0 : expected.getX());
            double y = (frame == null ? camera.getHeight() : frame.getHeight()) / 2.0
                    + (expected == null ? 0 : expected.getY());
            double diameter = expected == null ? 0 : expected.getDiameter();
            var bore = trace == null ? NozzleBoreFocus.measure(frame, tipName, x, y, search, diameter)
                    : trace.measure("basic-observation", camera, nozzle, frame, x, y, search, diameter, null);
            if (bore != null) {
                if (diagnostics != null) {
                    BufferedImage marked = NozzleBoreFocus.preview(frame, bore);
                    String title = String.format("%s · bore %.1f px", diagnostics, bore.diameter);
                    SwingUtilities.invokeLater(() -> MainFrame.get().getCameraViews()
                            .getCameraView(camera).showFilteredImage(marked, title, diagnosticsMilliseconds));
                }
                return new Circle(bore.x, bore.y, bore.diameter);
            }
        }
        throw new Exception("Could not locate the suction bore on " + nozzle.getName()
                + ". Check the empty tip, focus and position over the Bottom camera.");
    }

    private Circle captureDatumFiducial(ReferenceCamera camera, DatumCalibrationFiducial detector,
            Circle expected, String diagnostics, boolean secondary) throws Exception {
        BufferedImage frame = camera.lightSettleAndCapture();
        if (frame == null) {
            throw new IOException("Top camera returned no image for Datum FID1.");
        }
        double x = frame.getWidth() / 2.0 + (expected == null ? 0 : expected.getX());
        double y = frame.getHeight() / 2.0 + (expected == null ? 0 : expected.getY());
        var point = detector.locate(frame, x, y, secondary);
        BufferedImage marked = DatumCalibrationFiducial.preview(frame, point);
        SwingUtilities.invokeLater(() -> MainFrame.get().getCameraViews()
                .getCameraView(camera).showFilteredImage(marked, diagnostics, diagnosticsMilliseconds));
        return new Circle(point.x, point.y, 0);
    }

    static Location datumLocation(Location camera, Location unitsPerPixel,
            int width, int height, Circle hit) throws Exception {
        if (!(Double.isFinite(unitsPerPixel.getX()) && unitsPerPixel.getX() > 0
                && Double.isFinite(unitsPerPixel.getY()) && unitsPerPixel.getY() > 0)) {
            throw new Exception("Top camera has no valid scale at the Datum FID1 height.");
        }
        Location location = camera.add(new Location(unitsPerPixel.getUnits(),
                (hit.x - width / 2.0) * unitsPerPixel.getX(),
                (height / 2.0 - hit.y) * unitsPerPixel.getY(), 0, 0));
        if (!Double.isFinite(location.getX()) || !Double.isFinite(location.getY())) {
            throw new Exception("Top camera produced an invalid Datum FID1 position.");
        }
        return location;
    }

    public Circle getExpectedOffsetsAndDiameter(ReferenceCamera camera, HeadMountable movable,
            Location location, Length expectedDiameter, boolean secondary) {
        Circle expectedOffsetAndDiameter = null;
        if (expectedDiameter != null) {
            // Diameter given, try to calulcate by camera UPP. 
            Location l = (camera != movable ? 
                    movable.getLocation().subtract(location) 
                    : location.subtract(movable.getLocation()));
            // Get the right units per pixel.
            Location unitsPerPixel = secondary ? camera.getUnitsPerPixelSecondary() : camera.getUnitsPerPixelPrimary();
            expectedOffsetAndDiameter = new Circle(
                    l.getLengthX().divide(unitsPerPixel.getLengthX()), 
                    -l.getLengthY().divide(unitsPerPixel.getLengthY()), 
                    expectedDiameter.divide(unitsPerPixel.getLengthX()));
        }
        return expectedOffsetAndDiameter;
    }

    /**
     * Before we know anything about the camera, we cannot use pipelines, so we use the DetectCircularSymmetry stage 
     * directly. We can get a pixel locations for now.  
     * 
     * @param camera
     * @param movable
     * @param expectedOffsetAndDiameter
     * @param extraSearchRange   Specifies an extra search range, relative to the camera view size (minimum of width, height). 
     * @param diagnostics
     * @param scoreRange
     * @param rough TODO
     * @return The match as a Circle.
     * @throws Exception
     */
    public Circle getSubjectPixelLocation(ReferenceCamera camera, HeadMountable movable, Circle expectedOffsetAndDiameter, double extraSearchRange, 
            String diagnostics, ScoreRange scoreRange, boolean rough) throws Exception {
        if (scoreRange == null) {
            scoreRange = new ScoreRange();
        }
        BufferedImage bufferedImage = (retainedImage != null ?
                retainedImage : camera.lightSettleAndCapture());
        int subjectAreaDiameter = (int) (Math.min(bufferedImage.getWidth(), bufferedImage.getHeight())
                * maxCameraRelativeFiducialAreaDiameter);
        int expectedDiameter = expectedOffsetAndDiameter == null ? subjectAreaDiameter / 2
                : (int) expectedOffsetAndDiameter.getDiameter();
        int maxDiameter = (int) (expectedDiameter * fiducialMargin + 1);
        int minDiameter = expectedOffsetAndDiameter == null ? 7 : (int) (expectedDiameter / fiducialMargin - 1);
        int searchDiameter = (int) (Math.max(subjectAreaDiameter, maxDiameter * fiducialMargin * 2)
                + Math.min(bufferedImage.getWidth(), bufferedImage.getHeight()) * extraSearchRange * 2);
        int expectedX = bufferedImage.getWidth() / 2
                + (int) (expectedOffsetAndDiameter == null ? 0 : expectedOffsetAndDiameter.getX());
        int expectedY = bufferedImage.getHeight() / 2
                + (int) (expectedOffsetAndDiameter == null ? 0 : expectedOffsetAndDiameter.getY());

        final ScoreRange firstScore = scoreRange;
        if (movable instanceof Nozzle) {
            return averageNozzleShots((Nozzle) movable, new CalibrationShot() {
                private boolean first = true;

                @Override
                public Circle capture() throws Exception {
                    Mat image = OpenCvUtils.toMat(camera.lightSettleAndCapture());
                    try {
                        return getPixelLocationShot(camera, diagnostics, image, minDiameter, maxDiameter,
                                searchDiameter, expectedX, expectedY, first ? firstScore : new ScoreRange(), rough);
                    }
                    finally {
                        first = false;
                        image.release();
                    }
                }
            });
        }
        Mat image = OpenCvUtils.toMat(bufferedImage);
        try {
            return getPixelLocationShot(camera, diagnostics, image, minDiameter, maxDiameter,
                    searchDiameter, expectedX, expectedY, scoreRange, rough);
        }
        finally {
            image.release();
        }
    }

    @FunctionalInterface
    private interface CalibrationShot {
        Circle capture() throws Exception;
    }

    private Circle averageNozzleShots(Nozzle nozzle, CalibrationShot shot) throws Exception {
        Location location = nozzle.getLocation();
        boolean limited = nozzle.getRotationMode() == RotationMode.LimitedArticulation;
        int shots = Math.max(1, Math.min(zeroKnowledgeRunoutCompensationShots, limited ? 2 : 360));
        double step = 360.0 / shots;
        if (limited) {
            nozzle.prepareForPickAndPlaceArticulation(location.derive(null, null, null, 0.0),
                    location.derive(null, null, null, step * (shots - 1)));
        }
        double x = 0, y = 0;
        Circle result = null;
        for (int i = 0; i < shots; i++) {
            nozzle.moveTo(location.derive(null, null, null, step * i));
            result = shot.capture();
            x += result.getX();
            y += result.getY();
        }
        result.setX(x / shots);
        result.setY(y / shots);
        return result;
    }

    private Circle getPixelLocationShot(ReferenceCamera camera, String diagnostics, Mat image,
            int minDiameter, int maxDiameter, int searchDiameter, int expectedX, int expectedY, ScoreRange scoreRange, boolean rough) 
                    throws Exception, IOException {
        List<Circle> results = DetectCircularSymmetry.findCircularSymmetry(image, 
                expectedX, expectedY, 
                minDiameter, maxDiameter, searchDiameter, searchDiameter, searchDiameter, 1,
                minSymmetry, 0.0, subSampling, rough ? 1 : superSampling, symmetryScore, diagnostics != null, false, scoreRange);
        if (diagnostics != null) {
            if (LogUtils.isDebugEnabled()) {
                File file = Configuration.get().createResourceFile(getClass(), "loc_", ".png");
                Imgcodecs.imwrite(file.getAbsolutePath(), image);
            }                
            final BufferedImage diagnosticImage = OpenCvUtils.toBufferedImage(image);
            SwingUtilities.invokeLater(() -> {
                MainFrame.get()
                .getCameraViews()
                .getCameraView(camera)
                .showFilteredImage(diagnosticImage, 
                        diagnostics.replace("{score}", String.format("%.2f", scoreRange.finalScore)), 
                        diagnosticsMilliseconds);
            });
        }
        if (results.size() < 1) {
            throw new Exception("Subject not found.");
        }
        Circle result = results.get(0);
        return result;
    }

    /**
     * Get the detected Location of a subject. 
     * 
     * @param camera
     * @param movable
     * @param expectedLocation
     * @param expectedDiameter
     * @param diagnostics
     * @param secondary 
     * @return
     * @throws Exception
     */
    Location getDetectedLocation(ReferenceCamera camera, HeadMountable movable, Location expectedLocation, Length expectedDiameter, 
            String diagnostics, boolean secondary, DatumCalibrationFiducial detector) throws Exception {
        Circle expectedFeature = getExpectedOffsetsAndDiameter(camera, movable, expectedLocation, expectedDiameter, secondary);
        Circle detected = calibrationObservation(camera, movable, detector, expectedFeature, 0.0, diagnostics, secondary);
        Location subjectLocation = VisionUtils.getPixelLocation(camera, movable, detected.x, detected.y);
        // Make sure its in the expected units.
        return subjectLocation.convertToUnits(expectedLocation.getUnits());
    }

    /**
     * Moves the head-mountable to a location at safe Z using a conservative backlash-compensation scheme. Used to get precise
     * camera and camera subject positioning before proper backlash compensation can be configured and calibrated. 
     * 
     * @param hm
     * @param location
     * @param safeZ
     * @throws Exception
     */
    public void zeroKnowledgeMoveTo(HeadMountable hm, Location location, boolean safeZ) throws Exception {
        Location backlashCompensatedLocation = location.subtract(zeroKnowledgeBacklashOffsets);
        if (!Double.isFinite(location.getX()) || !Double.isFinite(location.getY())
                || !Double.isFinite(backlashCompensatedLocation.getX())
                || !Double.isFinite(backlashCompensatedLocation.getY())) {
            throw new Exception("Camera calibration produced an invalid XY target. Check the camera scale and fiducial.");
        }
        if (safeZ) {
            MovableUtils.moveToLocationAtSafeZ(hm, backlashCompensatedLocation);
        }
        else {
            hm.moveTo(backlashCompensatedLocation);
        }
        hm.moveTo(location, zeroKnowledgeBacklashSpeed);
    }

    public boolean isSolvedPrimaryXY(ReferenceHead head) {
        AbstractCamera camera;
        try {
            camera = (AbstractCamera) head.getDefaultCamera();
        }
        catch (Exception e) {
            return false;
        }
        if (camera.getUnitsPerPixelPrimary().getX() <= 0.0 || camera.getUnitsPerPixelPrimary().getY() <= 0.0) {
            return false;
        }
        Location fiducialLocation = head.getCalibrationPrimaryFiducialLocation();
        return fiducialLocation.getLengthX().isInitialized()
               && fiducialLocation.getLengthY().isInitialized()
               && head.getCalibrationPrimaryFiducialDiameter() != null
               && head.getCalibrationPrimaryFiducialDiameter().isInitialized();
    }

    public boolean isSolvedPrimaryZ(ReferenceHead head) {
        Nozzle nozzle;
        try {
            nozzle = head.getDefaultNozzle();
        }
        catch (Exception e) {
            return false;
        }
        Location fiducialLocation = head.getCalibrationPrimaryFiducialLocation();
        if (nozzle.getSafeZ() == null || nozzle.getSafeZ().compareTo(fiducialLocation.getLengthZ()) <= 0) {
            return false; // Cannot be lower than Safe Z.
        }
        return fiducialLocation.getLengthZ().isInitialized();
    }

    public boolean isSolvedSecondaryXY(ReferenceHead head) {
        Location fiducialLocation = head.getCalibrationSecondaryFiducialLocation();
        return fiducialLocation.getLengthX().isInitialized()
               && fiducialLocation.getLengthY().isInitialized()
               && head.getCalibrationSecondaryFiducialDiameter() != null
               && head.getCalibrationSecondaryFiducialDiameter().isInitialized();
    }

    public boolean isSolvedSecondaryZ(ReferenceHead head) {
        Nozzle nozzle;
        try {
            nozzle = head.getDefaultNozzle();
        }
        catch (Exception e) {
            return false;
        }
        Location fiducialLocation = head.getCalibrationSecondaryFiducialLocation();
        if (nozzle.getSafeZ() == null || nozzle.getSafeZ().compareTo(fiducialLocation.getLengthZ()) <= 0) {
            return false; // Cannot be lower than Safe Z.
        }
        else if (Math.abs(head.getCalibrationPrimaryFiducialLocation().getLengthZ()
                .subtract(fiducialLocation.getLengthZ())
                .convertToUnits(LengthUnit.Millimeters).getValue()) < fiducialsMinimumZOffsetMm) {
            return false; // Primary/secondary fiducial Z must be sufficiently different.
        }
        return fiducialLocation.getLengthZ().isInitialized();
    }

    /**
     * Calibrate the visual homing.
     * 
     * @param head
     * @param defaultCamera
     * @param fiducialDiameter
     * @throws Exception
     */
    public void calibrateVisualHoming(ReferenceHead head, ReferenceCamera defaultCamera, Length fiducialDiameter) throws Exception {
        // Make sure we got the homing fiducial set up properly.
        VisionUtils.readyHomingFiducialWithDiameter(fiducialDiameter, true);
        // Set rough location as homing fiducial location.
        Location homingFiducialLocation = defaultCamera.getLocation();
        head.setHomingFiducialLocation(homingFiducialLocation);
        head.setVisualHomingMethod(VisualHomingMethod.ResetToFiducialLocation);
        // Perform homing to it, but don't reset machine position. 
        // Note, we do not use the "official" head.visualHome(machine, false), as this is not yet a good thing to do with no backlash calibration.
        // Instead we use our own method with "built-in" worst case backlash compensation. 
        homingFiducialLocation = centerInOnSubjectLocation(defaultCamera, defaultCamera, fiducialDiameter, "Visual Homing", false);
        // With the precise location, set the homing fiducial again.
        head.setHomingFiducialLocation(homingFiducialLocation);
    }


    public Length getHomingFiducialDiameter() {
        Configuration configuration = Configuration.get();
        org.openpnp.model.Package pkg = configuration.getPackage("FIDUCIAL-HOME");
        if (pkg != null) {
            Footprint footprint = pkg.getFootprint();
            if (footprint != null) {
                for (Pad pad : footprint.getPads()) {
                    return new Length(pad.getWidth(), footprint.getUnits());
                }
            }
        }
        // default to 1mm.
        return new Length(1.0, LengthUnit.Millimeters);
    }
}
