package org.openpnp.vision.pipeline.stages;

import java.util.Collections;
import java.util.List;

import org.opencv.core.Mat;
import org.opencv.core.Point;
import org.openpnp.vision.NozzleGeometry;
import org.openpnp.vision.pipeline.CvPipeline;
import org.openpnp.vision.pipeline.CvStage;
import org.openpnp.vision.pipeline.Property;
import org.openpnp.vision.pipeline.Stage;
import org.simpleframework.xml.Attribute;

@Stage(description = "Measures the bore or outer edge of an empty nozzle near the image center. "
        + "Returns one calibration-compatible Circle in original pixels, or an empty list.")
public class DetectNozzleEdge extends CvStage {
    public enum Edge {
        Bore, Outer
    }

    @Attribute(required = false)
    @Property(description = "Edge returned by this stage. Outer uses the bore to locate the nozzle.")
    private Edge edge = Edge.Bore;
    @Attribute(required = false)
    @Property(description = "Maximum displacement of the bore from the image center in pixels.")
    private int centerSearchPx = 100;
    @Attribute(required = false)
    @Property(description = "Minimum expected bore diameter at the current inspection height, in pixels.")
    private int minBorePx = 10;
    @Attribute(required = false)
    @Property(description = "Maximum expected bore diameter at the current inspection height, in pixels.")
    private int maxBorePx = 120;
    @Attribute(required = false)
    @Property(description = "Minimum expected outer diameter at the current inspection height, in pixels.")
    private int minOuterPx = 320;
    @Attribute(required = false)
    @Property(description = "Maximum expected outer diameter at the current inspection height, in pixels.")
    private int maxOuterPx = 470;

    @Override
    public Result process(CvPipeline pipeline) {
        Mat image = pipeline.getWorkingImage();
        Object calibrationCenter = pipeline.getProperty("MaskCircle.center");
        Point center = calibrationCenter instanceof Point ? (Point) calibrationCenter
                : new Point(image.cols() / 2.0, image.rows() / 2.0);
        NozzleGeometry.Measurement result = NozzleGeometry.measure(image, center, centerSearchPx,
                minBorePx, maxBorePx, minOuterPx, edge == Edge.Outer ? maxOuterPx : 0);
        NozzleGeometry.Edge selected = edge == Edge.Outer ? result.outer : result.bore;
        List<Result.Circle> circles = Collections.emptyList();
        if (selected != null) {
            Point point = selected.ellipse.center;
            circles = Collections.singletonList(new Result.Circle(point.x, point.y, selected.diameterPx()));
        }
        return new Result(null, circles);
    }

    public Edge getEdge() {
        return edge;
    }

    public void setEdge(Edge edge) {
        this.edge = edge;
    }

    public int getCenterSearchPx() {
        return centerSearchPx;
    }

    public void setCenterSearchPx(int centerSearchPx) {
        this.centerSearchPx = centerSearchPx;
    }

    public int getMinBorePx() {
        return minBorePx;
    }

    public void setMinBorePx(int minBorePx) {
        this.minBorePx = minBorePx;
    }

    public int getMaxBorePx() {
        return maxBorePx;
    }

    public void setMaxBorePx(int maxBorePx) {
        this.maxBorePx = maxBorePx;
    }

    public int getMinOuterPx() {
        return minOuterPx;
    }

    public void setMinOuterPx(int minOuterPx) {
        this.minOuterPx = minOuterPx;
    }

    public int getMaxOuterPx() {
        return maxOuterPx;
    }

    public void setMaxOuterPx(int maxOuterPx) {
        this.maxOuterPx = maxOuterPx;
    }
}
