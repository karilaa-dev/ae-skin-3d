import com.google.gson.Gson;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Property;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.shapes.CollisionContext;
import java.nio.file.*;
import java.util.*;

// Invoked by bake.py with the official server libraries on its class path.
class Dump {
    static <T extends Comparable<T>> String value(BlockState state, Property<T> property) {
        return property.getName(state.getValue(property));
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var shapes = new ArrayList<List<List<Double>>>();
        var ids = new LinkedHashMap<List<List<Double>>, Integer>();
        var blocks = new TreeMap<String, Object>();
        var modelDefaults = new TreeMap<String, Object>();
        for (Block block : BuiltInRegistries.BLOCK) {
            var states = block.getStateDefinition().getPossibleStates();
            var stateIds = new IdentityHashMap<BlockState, Integer>();
            for (BlockState state : states) {
                var boxes = new ArrayList<List<Double>>();
                for (AABB b : state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO, CollisionContext.empty()).toAabbs()) {
                    boxes.add(List.of(b.minX, b.minY, b.minZ, b.maxX, b.maxY, b.maxZ));
                }
                stateIds.put(state, ids.computeIfAbsent(boxes, key -> {
                    int id = shapes.size();
                    shapes.add(key);
                    return id;
                }));
            }
            // Ignore properties which never change a collision shape.
            var props = new TreeMap<String, Property<?>>();
            for (Property<?> property : block.getStateDefinition().getProperties()) {
                if (states.stream().anyMatch(s -> !stateIds.get(s).equals(stateIds.get(s.cycle(property))))) {
                    props.put(property.getName(), property);
                }
            }
            var defaults = new TreeMap<String, String>();
            props.forEach((k,p) -> defaults.put(k, value(block.defaultBlockState(), p)));
            var variants = new TreeMap<String, Integer>();
            if (!props.isEmpty()) {
                for (BlockState state : states) {
                    var key = String.join(",", props.values().stream().map(p -> value(state, p)).toList());
                    variants.put(key, stateIds.get(state));
                }
            }
            String name = BuiltInRegistries.BLOCK.getKey(block).getPath();
            blocks.put(name, List.of(block.getFriction(), stateIds.get(block.defaultBlockState()), defaults, variants));
            var registered = new TreeMap<String, String>();
            for (Property<?> property : block.getStateDefinition().getProperties()) {
                registered.put(property.getName(), value(block.defaultBlockState(), property));
            }
            if (!registered.isEmpty()) {
                modelDefaults.put(name, registered);
            }
        }
        Files.writeString(Path.of(args[0]), new Gson().toJson(List.of(shapes, blocks)));
        Files.writeString(Path.of(args[1]), new Gson().toJson(modelDefaults));
    }
}
