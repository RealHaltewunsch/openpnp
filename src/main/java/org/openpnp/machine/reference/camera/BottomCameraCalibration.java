package org.openpnp.machine.reference.camera;

import java.awt.image.BufferedImage;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

import org.openpnp.machine.reference.ReferenceNozzle;
import org.openpnp.machine.reference.axis.ReferenceControllerAxis;
import org.openpnp.model.AxesLocation;
import org.openpnp.model.Configuration;
import org.openpnp.model.Length;
import org.openpnp.model.LengthUnit;
import org.openpnp.model.Location;
import org.openpnp.spi.Axis;
import org.openpnp.spi.Camera;
import org.openpnp.spi.Head;
import org.openpnp.spi.Locatable.LocationOption;
import org.openpnp.spi.Machine;
import org.openpnp.spi.MotionPlanner.CompletionType;
import org.openpnp.util.VisionUtils;
import org.openpnp.vision.NozzleBoreFocus;
import org.pmw.tinylog.Logger;

/** Measures the shared working plane and the optical XY center of individual nozzles. */
public final class BottomCameraCalibration {
    private static final LengthUnit MM = LengthUnit.Millimeters;
    private static final double Z_STEP = 0.25;
    private static final double XY_STEP = 0.5;
    private static final double MATCH = 0.05;
    private static final String TIP = "N045";

    private final Machine machine = Configuration.get().getMachine();
    private final ReferenceCamera camera;

    public BottomCameraCalibration(ReferenceCamera camera) {
        this.camera = camera;
    }

    public static final class WorkingPlane {
        public final double z;
        public final double x;
        public final double y;
        public final String focusSummary;

        private WorkingPlane(double z, double x, double y, String focusSummary) {
            this.z = z;
            this.x = x;
            this.y = y;
            this.focusSummary = focusSummary;
        }
    }

    private static final class Sample {
        final NozzleBoreFocus.Measurement bore;
        final Location position;
        final int width;
        final int height;

        Sample(NozzleBoreFocus.Measurement bore, Location position, BufferedImage image) {
            this.bore = bore;
            this.position = position;
            this.width = image.getWidth();
            this.height = image.getHeight();
        }
    }

    private static final class Plan {
        final ReferenceNozzle nozzle;
        final AxesLocation safe;
        final List<List<AxesLocation>> targets;

        Plan(ReferenceNozzle nozzle, AxesLocation safe, List<List<AxesLocation>> targets) {
            this.nozzle = nozzle;
            this.safe = safe;
            this.targets = targets;
        }
    }

    public static void validateRange(double low, double high) {
        double range = high - low;
        if (!(range >= 0.5 && range <= 10)) {
            throw new IllegalArgumentException("The absolute Z range must be 0.5 to 10 mm wide.");
        }
    }

    public WorkingPlane measureWorkingPlane(double low, double high) throws Exception {
        validateRange(low, high);
        Head head = machine.getDefaultHead();
        checkCamera(head);
        int count = (int) Math.ceil((high - low) / Z_STEP);
        double[] heights = new double[count + 1];
        for (int i = 0; i <= count; i++) {
            heights[i] = i == count ? high : low + i * Z_STEP;
        }

        List<Plan> plans = new ArrayList<>();
        for (var tool : head.getNozzles()) {
            if (!(tool instanceof ReferenceNozzle)) {
                throw new Exception("Working-plane calibration requires reference nozzles.");
            }
            var nozzle = (ReferenceNozzle) tool;
            var base = base(nozzle);
            var targets = new ArrayList<List<AxesLocation>>();
            var safe = safeAt(nozzle, base);
            for (double z : heights) {
                Location plane = base.derive(null, null, z, null);
                AxesLocation center = raw(nozzle, plane);
                ensure(center.byType(Axis.Type.X, Axis.Type.Y, Axis.Type.Rotation)
                        .matches(safe.byType(Axis.Type.X, Axis.Type.Y, Axis.Type.Rotation)),
                        "Changing focus Z would change XY or C.");
                var points = List.of(center, raw(nozzle, plane.derive(plane.getX() - XY_STEP, null, null, null)),
                        raw(nozzle, plane.derive(plane.getX() + XY_STEP, null, null, null)),
                        raw(nozzle, plane.derive(null, plane.getY() - XY_STEP, null, null)),
                        raw(nozzle, plane.derive(null, plane.getY() + XY_STEP, null, null)), center);
                for (AxesLocation point : points) {
                    ensure(center.byType(Axis.Type.Z, Axis.Type.Rotation).matches(
                            point.byType(Axis.Type.Z, Axis.Type.Rotation)), "Changing XY would change Z or C.");
                    validateTarget(nozzle, point);
                }
                targets.add(points);
            }
            plans.add(new Plan(nozzle, safe, targets));
        }
        ensure(!plans.isEmpty(), "No nozzle on the default head.");

        var scans = new ArrayList<double[]>();
        var peaks = new ArrayList<Double>();
        var focus = new ArrayList<String>();
        for (Plan plan : plans) {
            double[] scores = visit(plan.nozzle, plan.safe, speed -> scan(plan, speed));
            int best = bestFocus(scores, plan.nozzle.getName());
            scans.add(scores);
            peaks.add(scores[best]);
            focus.add(String.format(Locale.US, "%s Z %.2f mm", plan.nozzle.getName(), heights[best]));
        }
        int index = commonPlane(scans, peaks, heights.length);
        var scales = new ArrayList<Location>();
        for (Plan plan : plans) {
            scales.add(visit(plan.nozzle, plan.safe,
                    speed -> measureScale(plan.nozzle, plan.targets.get(index), speed)));
        }
        double x = scales.stream().mapToDouble(Location::getX).average().orElseThrow();
        double y = scales.stream().mapToDouble(Location::getY).average().orElseThrow();
        ensure(scales.stream().allMatch(scale -> Math.abs(scale.getX() - x) <= x * MATCH / 2
                && Math.abs(scale.getY() - y) <= y * MATCH / 2), "The nozzle scale measurements disagree.");
        return new WorkingPlane(heights[index], x, y, String.join(", ", focus));
    }

    /** At the saved working Z, average six angles to isolate the nozzle's stationary XY axis. */
    public Location measureNozzleOffset(ReferenceNozzle nozzle) throws Exception {
        checkCamera(nozzle.getHead());
        Length workingZ = camera.getDefaultZ();
        Location scale = camera.getUnitsPerPixel(workingZ).convertToUnits(MM);
        ensure(scale.getX() > 0 && scale.getY() > 0 && Double.isFinite(scale.getX())
                && Double.isFinite(scale.getY()), "Measure the bottom camera's working plane and scale first.");
        var base = base(nozzle).deriveLengths(null, null, workingZ, null);
        var safe = safeAt(nozzle, base);
        var initial = nozzle.getMappedAxes(machine);
        var axis = initial.getAxis(Axis.Type.Rotation);
        ensure(axis instanceof ReferenceControllerAxis && !((ReferenceControllerAxis) axis).isWrapAroundRotation(),
                "The nozzle needs a mapped C axis without wrap-around.");
        double[] limits = nozzle.getRotationModeLimits();
        Double mode = nozzle.getRotationModeOffset();
        double correction = ((ReferenceControllerAxis) axis).isLimitRotation() && mode != null ? mode : 0;
        ensure(limits[1] - limits[0] >= 360, "Nozzle centering requires one reachable full C turn.");
        double start = (limits[0] + limits[1] - 360) / 2 - correction;

        AxesLocation firstAngleAtSafeZ = raw(nozzle,
                base.deriveLengths(null, null, nozzle.getEffectiveSafeZ(), start));
        ensure(safe.byType(Axis.Type.X, Axis.Type.Y, Axis.Type.Z)
                .matches(firstAngleAtSafeZ.byType(Axis.Type.X, Axis.Type.Y, Axis.Type.Z)),
                "Preparing the first angle would move the nozzle in XYZ.");
        validateTarget(nozzle, firstAngleAtSafeZ);
        List<AxesLocation> angles = new ArrayList<>();
        AxesLocation xyz = raw(nozzle, base).byType(Axis.Type.X, Axis.Type.Y, Axis.Type.Z);
        for (int i = 0; i < 6; i++) {
            AxesLocation target = raw(nozzle, base.derive(null, null, null, start + i * 60));
            ensure(xyz.matches(target.byType(Axis.Type.X, Axis.Type.Y, Axis.Type.Z)),
                    "Rotation would move the nozzle in XYZ.");
            validateTarget(nozzle, target);
            angles.add(target);
        }
        return visit(nozzle, safe, speed -> {
            move(nozzle, firstAngleAtSafeZ, speed);
            List<Sample> samples = sampleAll(nozzle, angles, speed);
            double x = samples.stream().mapToDouble(s -> s.bore.x - s.width / 2.0).average().orElseThrow();
            double y = samples.stream().mapToDouble(s -> s.height / 2.0 - s.bore.y).average().orElseThrow();
            return new Location(MM, x * scale.getX(), y * scale.getY(), 0, 0);
        });
    }

    public void saveWorkingPlane(WorkingPlane result) throws Exception {
        checkCamera(machine.getDefaultHead());
        Location oldScale = camera.getUnitsPerPixelPrimary();
        Length oldZ = camera.getDefaultZ();
        try {
            camera.setUnitsPerPixelPrimary(oldScale.convertToUnits(MM)
                    .derive(result.x, result.y, result.z, null).convertToUnits(oldScale.getUnits()));
            camera.setDefaultZ(new Length(result.z, MM));
            Configuration.get().save();
        }
        catch (Exception e) {
            camera.setUnitsPerPixelPrimary(oldScale);
            camera.setDefaultZ(oldZ);
            throw e;
        }
        Logger.info("Bottom camera working plane Z {} mm, X {} mm/px, Y {} mm/px. {}",
                result.z, result.x, result.y, result.focusSummary);
    }

    public void saveNozzleOffset(ReferenceNozzle nozzle, Location offset) throws Exception {
        checkCamera(nozzle.getHead());
        Location old = nozzle.getBottomCameraOffset(camera);
        nozzle.setBottomCameraOffset(camera, offset);
        try {
            Configuration.get().save();
        }
        catch (Exception e) {
            nozzle.setBottomCameraOffset(camera, old);
            throw e;
        }
        Logger.info("Bottom camera centering for {}: {}", nozzle.getName(), offset);
    }

    private double[] scan(Plan plan, double speed) throws Exception {
        double[] scores = new double[plan.targets.size()];
        for (int i = 0; i < scores.length; i++) {
            AxesLocation target = plan.targets.get(i).get(0);
            move(plan.nozzle, target, speed);
            scores[i] = (NozzleBoreFocus.score(capture(plan.nozzle, target), TIP)
                    + NozzleBoreFocus.score(capture(plan.nozzle, target), TIP)) / 2;
        }
        return scores;
    }

    private static int bestFocus(double[] scores, String nozzle) throws Exception {
        int best = -1;
        double lowest = Double.POSITIVE_INFINITY;
        int valid = 0;
        for (int i = 0; i < scores.length; i++) {
            if (Double.isFinite(scores[i])) {
                lowest = Math.min(lowest, scores[i]);
                valid++;
                if (best < 0 || scores[i] > scores[best]) {
                    best = i;
                }
            }
        }
        ensure(valid >= 3 && best > 0 && best < scores.length - 1 && scores[best] >= 0.08
                && scores[best] - lowest >= scores[best] * MATCH, nozzle + ": no clear focus inside the Z range.");
        return best;
    }

    private static int commonPlane(List<double[]> scans, List<Double> peaks, int size) throws Exception {
        int best = -1;
        double bestScore = 0;
        for (int i = 1; i < size - 1; i++) {
            double score = 1;
            for (int n = 0; n < scans.size(); n++) {
                score = Math.min(score, scans.get(n)[i] / peaks.get(n));
            }
            if (score > bestScore) {
                best = i;
                bestScore = score;
            }
        }
        ensure(bestScore >= 1 - MATCH, "No common working plane reaches 95% of every nozzle's peak sharpness.");
        return best;
    }

    private Location measureScale(ReferenceNozzle nozzle, List<AxesLocation> targets, double speed) throws Exception {
        List<Sample> samples = sampleAll(nozzle, targets, speed);
        Sample origin = samples.get(0), xm = samples.get(1), xp = samples.get(2);
        Sample ym = samples.get(3), yp = samples.get(4), end = samples.get(5);
        double dx = xp.bore.x - xm.bore.x, dy = ym.bore.y - yp.bore.y;
        ensure(dx >= 10 && dy >= 10 && Math.abs(xp.bore.y - xm.bore.y) <= dx * MATCH
                && Math.abs(yp.bore.x - ym.bore.x) <= dy * MATCH,
                "Camera axes must show +X to the right and +Y upwards.");
        ensure(Math.hypot(end.bore.x - origin.bore.x, end.bore.y - origin.bore.y) <= 2,
                "The bore position did not repeat at the origin.");
        double x = (xp.position.getX() - xm.position.getX()) / dx;
        double y = (yp.position.getY() - ym.position.getY()) / dy;
        ensure(x > 0 && y > 0 && Double.isFinite(x) && Double.isFinite(y), "Invalid camera scale.");
        return new Location(MM, x, y, 0, 0);
    }

    private List<Sample> sampleAll(ReferenceNozzle nozzle, List<AxesLocation> targets, double speed) throws Exception {
        List<Sample> samples = new ArrayList<>();
        for (AxesLocation target : targets) {
            move(nozzle, target, speed);
            BufferedImage image = capture(nozzle, target);
            var bore = NozzleBoreFocus.measure(image, TIP);
            ensure(bore != null && bore.sharpness >= 0.08,
                    "N045 bore could not be measured on " + nozzle.getName() + ".");
            if (!samples.isEmpty()) {
                Sample first = samples.get(0);
                ensure(first.width == image.getWidth() && first.height == image.getHeight(),
                        "Camera image size changed during measurement.");
                ensure(Math.abs(bore.diameter - first.bore.diameter) <= first.bore.diameter * 0.2,
                        "Bore diameter changed unexpectedly during measurement.");
            }
            samples.add(new Sample(bore, pose(nozzle, nozzle.getMappedAxes(machine)), image));
        }
        return samples;
    }

    private Location base(ReferenceNozzle nozzle) throws Exception {
        AxesLocation axes = nozzle.getMappedAxes(machine);
        for (Axis.Type type : List.of(Axis.Type.X, Axis.Type.Y, Axis.Type.Z, Axis.Type.Rotation)) {
            ensure(axes.getAxis(type) != null, nozzle.getName() + " needs X, Y, Z and C axes.");
        }
        return camera.getLocation().convertToUnits(MM).derive(null, null, null, pose(nozzle, axes).getRotation());
    }

    private AxesLocation safeAt(ReferenceNozzle nozzle, Location base) throws Exception {
        Length safeZ = nozzle.getEffectiveSafeZ();
        ensure(safeZ != null, "No Safe Z configured for " + nozzle.getName() + ".");
        AxesLocation safe = raw(nozzle, base.deriveLengths(null, null, safeZ, null));
        ensure(safe.byType(Axis.Type.X, Axis.Type.Y, Axis.Type.Rotation).matches(raw(nozzle, base)
                .byType(Axis.Type.X, Axis.Type.Y, Axis.Type.Rotation))
                && nozzle.getMappedAxes(machine).byType(Axis.Type.Rotation).matches(safe.byType(Axis.Type.Rotation)),
                "The approach must keep C and the descent must keep XY fixed.");
        validateTarget(nozzle, safe);
        for (var other : nozzle.getHead().getNozzles()) {
            AxesLocation axes = other.getMappedAxes(machine).put(safe);
            Location position = other.toHeadMountableLocation(other.toTransformed(axes),
                    LocationOption.SuppressDynamicCompensation);
            ensure(other.getEffectiveSafeZ() != null && other.isInSafeZZone(position.getLengthZ()),
                    "Camera approach is outside Safe Z for " + other.getName() + ".");
        }
        return safe;
    }

    private static AxesLocation raw(ReferenceNozzle nozzle, Location target) throws Exception {
        return nozzle.toRaw(nozzle.toHeadLocation(target, LocationOption.SuppressDynamicCompensation));
    }

    private static Location pose(ReferenceNozzle nozzle, AxesLocation axes) throws Exception {
        return nozzle.toHeadMountableLocation(nozzle.toTransformed(axes), LocationOption.SuppressDynamicCompensation)
                .convertToUnits(MM);
    }

    private void validateTarget(ReferenceNozzle nozzle, AxesLocation axes) throws Exception {
        ensure(machine.getMotionPlanner().isValidLocation(nozzle, axes), "Unreachable camera calibration position.");
    }

    private void checkCamera(Head head) throws Exception {
        ready(head);
        ensure(camera == VisionUtils.getBottomVisionCamera() && camera.getLooking() == Camera.Looking.Up
                && camera.getHead() == null && !camera.getAdvancedCalibration().isOverridingOldTransformsAndDistortionCorrectionSettings()
                && !camera.isEnableUnitsPerPixel3D(), "This calibration requires the fixed bottom camera with classic transforms and 2D scale.");
    }

    private void ready(Head head) throws Exception {
        ensure(machine.isEnabled() && machine.isHomed() && !Thread.currentThread().isInterrupted(),
                "An enabled and homed machine is required.");
        for (var nozzle : head.getNozzles()) {
            ensure(nozzle.getPart() == null, "Remove the part from " + nozzle.getName() + ".");
        }
    }

    private void move(ReferenceNozzle nozzle, AxesLocation target, double speed) throws Exception {
        ready(nozzle.getHead());
        machine.getMotionPlanner().moveTo(nozzle, target, speed);
        nozzle.waitForCompletion(CompletionType.WaitForStillstand);
        checkPosition(nozzle, target);
    }

    private BufferedImage capture(ReferenceNozzle nozzle, AxesLocation target) throws Exception {
        BufferedImage image;
        try {
            camera.actuateLightBeforeCapture(null);
            image = camera.settleAndCapture();
        }
        finally {
            camera.actuateLightAfterCapture();
        }
        checkPosition(nozzle, target);
        ensure(image != null, "The bottom camera did not return an image.");
        return image;
    }

    private void checkPosition(ReferenceNozzle nozzle, AxesLocation target) throws Exception {
        ready(nozzle.getHead());
        ensure(target.matches(nozzle.getMappedAxes(machine)), "Machine did not stay at the commanded position.");
    }

    @FunctionalInterface
    private interface Measurement<T> {
        T run(double speed) throws Exception;
    }

    private <T> T visit(ReferenceNozzle nozzle, AxesLocation safe, Measurement<T> measurement) throws Exception {
        double speed = Math.min(machine.getSpeed(), 0.15);
        double planned = speed * nozzle.getHead().getMaxPartSpeed();
        ensure(planned > 0, "A positive motion speed is required.");
        retract(nozzle, speed);
        Exception failure = null;
        try {
            move(nozzle, safe, planned);
            return measurement.run(planned);
        }
        catch (Exception e) {
            failure = e;
            throw e;
        }
        finally {
            if (machine.isEnabled() && machine.isHomed() && !Thread.currentThread().isInterrupted()) {
                try {
                    retract(nozzle, speed);
                }
                catch (Exception e) {
                    if (failure == null) {
                        throw e;
                    }
                    failure.addSuppressed(e);
                }
            }
        }
    }

    private void retract(ReferenceNozzle nozzle, double speed) throws Exception {
        var head = nozzle.getHead();
        head.moveToSafeZ(speed);
        nozzle.waitForCompletion(CompletionType.WaitForStillstand);
        for (var other : head.getNozzles()) {
            ensure(other.isInSafeZZone(other.getLocation().getLengthZ()), other.getName() + " did not reach Safe Z.");
        }
    }

    private static void ensure(boolean condition, String message) throws Exception {
        if (!condition) {
            throw new Exception(message);
        }
    }
}
