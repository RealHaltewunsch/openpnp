package org.openpnp.vision;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.file.Path;
import java.util.List;

import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;
import org.opencv.core.CvType;
import org.opencv.core.Mat;
import org.opencv.core.Point;
import org.opencv.core.Scalar;
import org.opencv.imgcodecs.Imgcodecs;
import org.opencv.imgproc.Imgproc;
import org.openpnp.vision.pipeline.CvPipeline;
import org.openpnp.vision.pipeline.CvStage.Result.Circle;
import org.openpnp.vision.pipeline.stages.DetectNozzleEdge;
import org.openpnp.vision.pipeline.stages.ImageRead;

class NozzleGeometryTest {
    @BeforeAll
    static void loadOpenCv() {
        nu.pattern.OpenCV.loadLocally();
    }

    @Test
    void returnsOriginalPixelCirclesThroughThePipeline(@TempDir Path temp) throws Exception {
        Mat image = new Mat(680, 960, CvType.CV_8UC3, new Scalar(255, 252, 235));
        Path path = temp.resolve("empty-tip.png");
        Point outerCenter = new Point(502, 317);
        Point boreCenter = new Point(506, 322);
        try {
            Imgproc.circle(image, outerCenter, 135, new Scalar(230, 160, 70), -1);
            Imgproc.circle(image, outerCenter, 85, new Scalar(145, 110, 30), 7);
            Imgproc.circle(image, boreCenter, 29, new Scalar(65, 50, 23), -1);
            assertTrue(Imgcodecs.imwrite(path.toString(), image));
            NozzleGeometry.Measurement measured = NozzleGeometry.measure(image,
                    new Point(480, 340), 100, 40, 75, 235, 305);
            assertNotNull(measured.bore);
            assertNotNull(measured.outer);
            assertEquals(58, measured.bore.diameterPx(), 2);
            assertEquals(270, measured.outer.diameterPx(), 2);
        }
        finally {
            image.release();
        }

        try (CvPipeline template = new CvPipeline()) {
            ImageRead reader = new ImageRead();
            reader.setFile(path.toFile());
            template.add("image", reader);
            DetectNozzleEdge outer = new DetectNozzleEdge();
            outer.setEdge(DetectNozzleEdge.Edge.Outer);
            outer.setMinOuterPx(235);
            outer.setMaxOuterPx(305);
            template.add("outer", outer);
            DetectNozzleEdge bore = new DetectNozzleEdge();
            bore.setMinBorePx(40);
            bore.setMaxBorePx(75);
            template.add("results", bore);
            try (CvPipeline pipeline = new CvPipeline(template.toXmlString())) {
                pipeline.process();
                List<Circle> outerResult = pipeline.getExpectedResult("outer").getExpectedListModel(Circle.class, null);
                List<Circle> boreResult = pipeline.getExpectedResult("results").getExpectedListModel(Circle.class, null);
                assertEquals(1, outerResult.size());
                assertEquals(1, boreResult.size());
                assertEquals(outerCenter.x, outerResult.get(0).x, 1);
                assertEquals(outerCenter.y, outerResult.get(0).y, 1);
                assertEquals(boreCenter.x, boreResult.get(0).x, 1);
                assertEquals(boreCenter.y, boreResult.get(0).y, 1);
            }
        }
    }

    @Test
    void leavesAFeaturelessImageWithoutMeasurements() {
        Mat image = new Mat(600, 800, CvType.CV_8UC1, new Scalar(185));
        try {
            NozzleGeometry.Measurement result = NozzleGeometry.measure(image,
                    new Point(400, 300), 100, 10, 125, 280, 520);
            assertNull(result.bore);
            assertNull(result.outer);
        }
        finally {
            image.release();
        }
    }
}
