import com.google.gson.Gson;
import com.mojang.blaze3d.vertex.PoseStack;
import net.minecraft.client.model.geom.LayerDefinitions;
import net.minecraft.client.model.geom.ModelLayerLocation;
import net.minecraft.client.model.geom.ModelPart;
import net.minecraft.client.model.geom.builders.LayerDefinition;
import org.joml.Matrix4f;
import org.joml.Vector3f;
import java.nio.file.*;
import java.util.*;

// Invoked by bake_entities.py with 26.4-client.jar and server libraries on the class path.
class DumpEntities {
    static final Set<String> ZOMBIE_ARM_LAYERS = Set.of(
        "zombie#main", "husk#main", "drowned#main", "drowned#outer",
        "frostbite#main", "frostbite#outer",
        "zombified_piglin#main", "giant#main"
    );

    static final Set<String> SPREAD_WING_LAYERS = Set.of(
        "allay#main", "vex#main"
    );

    static boolean isHeadPart(String name) {
        return name.equals("head") || name.equals("real_head") || name.startsWith("head_");
    }

    static void collect(
        ModelPart part,
        String name,
        PoseStack ps,
        boolean inHead,
        float[] headPivot,
        List<Map<String, Object>> parts,
        Map<String, Integer> partIndex,
        boolean raiseArms,
        boolean spreadWings
    ) {
        if (!part.visible) {
            return;
        }
        ps.pushPose();
        part.translateAndRotate(ps);
        if (raiseArms && (name.equals("left_arm") || name.equals("right_arm"))) {
            ps.mulPose(new Matrix4f().rotationX((float) (-Math.PI / 2.0)));
        }
        if (spreadWings && (name.equals("left_wing") || name.equals("right_wing"))) {
            float yaw = name.equals("right_wing") ? -0.7853982f : 0.7853982f;
            ps.mulPose(new Matrix4f().rotationY(yaw).rotateX(0.43633232f));
        }
        boolean nowHead = inHead;
        float[] pivot = headPivot;
        if (!inHead && isHeadPart(name)) {
            nowHead = true;
            Vector3f origin = ps.last().pose().transformPosition(0f, 0f, 0f, new Vector3f());
            pivot = new float[]{origin.x, origin.y, origin.z};
        }

        if (!part.skipDraw) {
            // Reflect private `cubes` via ModelPart.visit on a leaf or inspect directly.
            List<ModelPart.Cube> cubes = getCubes(part);
            if (!cubes.isEmpty()) {
                Matrix4f mat = ps.last().pose();
                for (ModelPart.Cube cube : cubes) {
                    final boolean thin = cube.minX == cube.maxX || cube.minY == cube.maxY || cube.minZ == cube.maxZ;
                    String key = (nowHead
                        ? String.format(Locale.ROOT, "H:%.4f,%.4f,%.4f", pivot[0], pivot[1], pivot[2])
                        : "B") + (thin ? ":T" : "");
                    final boolean headFlag = nowHead;
                    final float[] headPiv = pivot;
                    int slot = partIndex.computeIfAbsent(key, k -> {
                        int idx = parts.size();
                        Map<String, Object> entry = new LinkedHashMap<>();
                        entry.put("head", headFlag);
                        entry.put("thin", thin);
                        entry.put("pivot", headFlag ? List.of(headPiv[0], headPiv[1], headPiv[2]) : List.of(0f, 0f, 0f));
                        entry.put("quads", new ArrayList<Object>());
                        parts.add(entry);
                        return idx;
                    });
                    @SuppressWarnings("unchecked")
                    List<Object> quads = (List<Object>) parts.get(slot).get("quads");
                    for (ModelPart.Polygon poly : cube.polygons) {
                        Vector3f[] v = new Vector3f[4];
                        float[][] uv = new float[4][2];
                        boolean finite = true;
                        for (int i = 0; i < 4; i++) {
                            ModelPart.Vertex mv = poly.vertices()[i];
                            v[i] = mat.transformPosition(mv.worldX(), mv.worldY(), mv.worldZ(), new Vector3f());
                            uv[i][0] = mv.u();
                            uv[i][1] = mv.v();
                            if (!Float.isFinite(v[i].x) || !Float.isFinite(v[i].y) || !Float.isFinite(v[i].z)
                                || !Float.isFinite(uv[i][0]) || !Float.isFinite(uv[i][1])) {
                                finite = false;
                            }
                        }
                        if (!finite) {
                            continue;
                        }
                        Vector3f e1 = new Vector3f(v[1]).sub(v[0]);
                        Vector3f e2 = new Vector3f(v[3]).sub(v[0]);
                        Vector3f cross = e1.cross(e2, new Vector3f());
                        if (cross.lengthSquared() < 1e-10f) {
                            continue;
                        }
                        Vector3f expected = ps.last().transformNormal(poly.normal(), new Vector3f());
                        int[] order = cross.dot(expected) < 0f ? new int[]{0, 3, 2, 1} : new int[]{0, 1, 2, 3};
                        List<List<Float>> pts = new ArrayList<>(4);
                        List<List<Float>> uvs = new ArrayList<>(4);
                        for (int idx : order) {
                            pts.add(List.of(v[idx].x, v[idx].y, v[idx].z));
                            uvs.add(List.of(uv[idx][0], uv[idx][1]));
                        }
                        quads.add(List.of(pts, uvs));
                    }
                }
            }
        }

        for (var entry : getChildren(part).entrySet()) {
            collect(entry.getValue(), entry.getKey(), ps, nowHead, pivot, parts, partIndex, raiseArms, spreadWings);
        }
        ps.popPose();
    }

    @SuppressWarnings("unchecked")
    static List<ModelPart.Cube> getCubes(ModelPart part) {
        try {
            var f = ModelPart.class.getDeclaredField("cubes");
            f.setAccessible(true);
            return (List<ModelPart.Cube>) f.get(part);
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    @SuppressWarnings("unchecked")
    static Map<String, ModelPart> getChildren(ModelPart part) {
        try {
            var f = ModelPart.class.getDeclaredField("children");
            f.setAccessible(true);
            return (Map<String, ModelPart>) f.get(part);
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    public static void main(String[] args) throws Exception {
        Map<ModelLayerLocation, LayerDefinition> roots = LayerDefinitions.createRoots();
        Map<String, Object> out = new TreeMap<>();
        for (var entry : roots.entrySet()) {
            String key = entry.getKey().model().getPath() + "#" + entry.getKey().layer();
            ModelPart root = entry.getValue().bakeRoot();
            PoseStack ps = new PoseStack();
            List<Map<String, Object>> parts = new ArrayList<>();
            Map<String, Integer> partIndex = new HashMap<>();
            collect(
                root, "root", ps, false, new float[]{0f, 0f, 0f}, parts, partIndex,
                ZOMBIE_ARM_LAYERS.contains(key),
                SPREAD_WING_LAYERS.contains(key)
            );
            if (!parts.isEmpty()) {
                out.put(key, parts);
            }
        }
        Files.writeString(Path.of(args[0]), new Gson().toJson(out));
    }
}
