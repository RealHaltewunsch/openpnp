import java.io.BufferedReader;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import org.opencv.core.Mat;
import org.opencv.core.MatOfByte;
import org.opencv.core.Point;
import org.opencv.core.Scalar;
import org.opencv.core.Size;
import org.opencv.imgcodecs.Imgcodecs;
import org.opencv.imgproc.Imgproc;
import org.openpnp.vision.NozzleGeometry;

public class NozzleReplay {
    private static final Gson JSON = new GsonBuilder().serializeNulls().create();

    public static void main(String[] args) throws IOException, NoSuchAlgorithmException {
        if (args.length != 3) {
            throw new IllegalArgumentException("Usage: NozzleReplay <photos> <catalog.jsonl> <new output folder>");
        }
        Path root = Paths.get(args[0]).toRealPath();
        Path catalog = Paths.get(args[1]);
        Path out = Paths.get(args[2]).toAbsolutePath().normalize();
        if (out.startsWith(root) || Files.exists(out)) {
            throw new IllegalArgumentException("Output must be a new directory outside the photo tree");
        }
        Path overlays = out.resolve("overlays");
        Files.createDirectories(overlays);
        nu.pattern.OpenCV.loadLocally();
        int photos = 0;
        int bore = 0;
        int outer = 0;
        JsonParser parser = new JsonParser();
        MessageDigest sha256 = MessageDigest.getInstance("SHA-256");
        try (BufferedReader input = Files.newBufferedReader(catalog);
                BufferedWriter output = Files.newBufferedWriter(out.resolve("measurements.jsonl"))) {
            String line;
            while ((line = input.readLine()) != null) {
                JsonObject row = parser.parse(line).getAsJsonObject();
                JsonObject labels = row.getAsJsonObject("operator_label");
                JsonObject frame = row.getAsJsonObject("frame_meta");
                String relative = row.get("image").getAsString();
                Path path = root.resolve(relative).toRealPath();
                if (!path.startsWith(root)) {
                    throw new IOException("Image outside the photo tree: " + relative);
                }
                boolean bare = labels.get("tip_label").isJsonNull();
                String tip = bare ? "bare" : labels.get("tip_label").getAsString();
                String nozzle = frame.get("nozzle_name").getAsString();
                double z = frame.get("z_mm").getAsDouble();
                int requestedZ = frame.get("requested_z_mm").getAsInt();
                int[] limits = searchLimits(tip, z);
                byte[] data = Files.readAllBytes(path);
                if (!hex(sha256.digest(data)).equals(row.get("sha256").getAsString())) {
                    throw new IOException("Image hash differs from catalog: " + relative);
                }
                Mat image;
                MatOfByte encoded = new MatOfByte(data);
                try {
                    image = Imgcodecs.imdecode(encoded, Imgcodecs.IMREAD_COLOR);
                }
                finally {
                    encoded.release();
                }
                try {
                    if (image.empty() || image.cols() != row.getAsJsonArray("size_px").get(0).getAsInt()
                            || image.rows() != row.getAsJsonArray("size_px").get(1).getAsInt()) {
                        throw new IOException("Image missing or at a different resolution: " + relative);
                    }
                    long start = System.nanoTime();
                    NozzleGeometry.Measurement measured = NozzleGeometry.measure(image,
                            new Point(image.cols() / 2.0, image.rows() / 2.0), 110,
                            limits[0], limits[1], limits[2], limits[3]);
                    double milliseconds = (System.nanoTime() - start) / 1e6;
                    JsonObject entry = new JsonObject();
                    for (String field : new String[] {"image", "sha256", "size_px", "session_id"}) {
                        entry.add(field, row.get(field));
                    }
                    entry.addProperty("profile", tip);
                    entry.addProperty("nozzle", nozzle);
                    entry.addProperty("requested_z_mm", requestedZ);
                    entry.addProperty("z_mm", z);
                    entry.add("commanded_mm_deg", frame.get("commanded_mm_deg"));
                    entry.add("reported_mm_deg", frame.get("reported_mm_deg"));
                    entry.add("search_limits_px", parser.parse(JSON.toJson(limits)));
                    entry.addProperty("elapsed_ms", milliseconds);
                    addEdge(entry, "bore", measured.bore);
                    addEdge(entry, "outer", measured.outer);
                    boolean central = relative.endsWith("/000041.png") || relative.endsWith("/000046.png")
                            || relative.endsWith("/000050.png") || relative.endsWith("/000131.png")
                            || relative.endsWith("/000136.png") || relative.endsWith("/000140.png");
                    if (central && image.cols() >= 760 && image.rows() >= 760) {
                        String overlay = tip + "-" + nozzle + "-z" + requestedZ + ".jpg";
                        Mat annotated = image.submat(image.rows()/2 - 380, image.rows()/2 + 380,
                                image.cols()/2 - 380, image.cols()/2 + 380);
                        try {
                            if (measured.outer != null) {
                                measured.outer.ellipse.center.x -= image.cols()/2 - 380;
                                measured.outer.ellipse.center.y -= image.rows()/2 - 380;
                                Imgproc.ellipse(annotated, measured.outer.ellipse, new Scalar(255, 0, 255), 2);
                            }
                            if (measured.bore != null) {
                                measured.bore.ellipse.center.x -= image.cols()/2 - 380;
                                measured.bore.ellipse.center.y -= image.rows()/2 - 380;
                                Imgproc.ellipse(annotated, measured.bore.ellipse, new Scalar(30, 230, 30), 2);
                            }
                            Mat thumbnail = new Mat();
                            try {
                                Imgproc.resize(annotated, thumbnail, new Size(460, 460), 0, 0, Imgproc.INTER_AREA);
                                if (!Imgcodecs.imwrite(overlays.resolve(overlay).toString(), thumbnail)) {
                                    throw new IOException("Could not save overlay " + overlay);
                                }
                            }
                            finally {
                                thumbnail.release();
                            }
                            entry.addProperty("overlay", "overlays/" + overlay);
                        }
                        finally {
                            annotated.release();
                        }
                    }
                    output.write(JSON.toJson(entry));
                    output.newLine();
                    photos++;
                    bore += measured.bore == null ? 0 : 1;
                    outer += measured.outer == null ? 0 : 1;
                    if (photos % 180 == 0) {
                        System.out.printf("%d photos, %d bore, %d outer%n", photos, bore, outer);
                        output.flush();
                    }
                }
                finally {
                    image.release();
                }
            }
        }
        System.out.printf("%d photos, %d bore, %d outer%n", photos, bore, outer);
    }

    private static String hex(byte[] bytes) {
        StringBuilder text = new StringBuilder(bytes.length * 2);
        for (byte b : bytes) {
            text.append(Character.forDigit((b & 255) >>> 4, 16));
            text.append(Character.forDigit(b & 15, 16));
        }
        return text.toString();
    }

    private static void addEdge(JsonObject entry, String name, NozzleGeometry.Edge edge) {
        if (edge == null) {
            entry.add(name, JsonNull.INSTANCE);
            return;
        }
        JsonObject geometry = new JsonObject();
        geometry.addProperty("x_px", edge.ellipse.center.x);
        geometry.addProperty("y_px", edge.ellipse.center.y);
        geometry.addProperty("diameter_px", edge.diameterPx());
        geometry.addProperty("axis_a_px", edge.ellipse.size.width);
        geometry.addProperty("axis_b_px", edge.ellipse.size.height);
        geometry.addProperty("angle_deg", edge.ellipse.angle);
        geometry.addProperty("arc_coverage", edge.coverage);
        geometry.addProperty("median_residual_px", edge.medianResidualPx);
        entry.add(name, geometry);
    }

    // Broad projected contours seen at the ends of the sample sweeps.
    // These are search windows, not reference diameters or measured results.
    private static int[] searchLimits(String tip, double z) {
        double outer = tip.equals("bare") ? 286 - 8.3 * z
                : tip.equals("N75") ? 644 - 22.0 * z : 460 - 10.4 * z;
        int minBore = tip.equals("N045") ? 8 : tip.equals("N08") ? 20 : 42;
        int maxBore = tip.equals("N045") ? 35 : tip.equals("N08") ? 67
                : tip.equals("N24") ? 178 : 130;
        return new int[] {minBore, maxBore, (int) Math.round(outer * 0.88), (int) Math.round(outer * 1.14)};
    }
}
