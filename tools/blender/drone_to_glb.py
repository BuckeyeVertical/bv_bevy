"""Convert a drone GLB into one Bevy can load, and print its bounds.

Bevy reads neither Draco compression nor EXT_mesh_gpu_instancing. This expands
both and joins the parts into one mesh with a primitive per material. The four
propellers become separate nodes, `Prop_1` to `Prop_4`, each with its origin at
its hub so that `src/propellers.rs` can spin it.

    blender -b --factory-startup --python tools/blender/drone_to_glb.py -- <in.glb> <out.glb>

The bounds are in glTF axes (y up), for the placement in `src/vehicle.rs`.
"""

import sys

import bmesh
import bpy
from mathutils import Matrix, Vector

PROP_MATERIAL = "Prop Charcoal"

source, output = sys.argv[sys.argv.index("--") + 1 :]

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=source)

# Copy every evaluated mesh, instances included, with its world transform baked in.
parts = []
for instance in bpy.context.evaluated_depsgraph_get().object_instances:
    if instance.object.type != "MESH":
        continue
    mesh = bpy.data.meshes.new_from_object(instance.object)
    mesh.transform(instance.matrix_world)
    if instance.matrix_world.determinant() < 0.0:
        mesh.flip_normals()
    parts.append(mesh)

for original in list(bpy.data.objects):
    bpy.data.objects.remove(original)
objects = [bpy.data.objects.new("Drone", mesh) for mesh in parts]
for part in objects:
    bpy.context.scene.collection.objects.link(part)
    part.select_set(True)
bpy.context.view_layer.objects.active = objects[0]
bpy.ops.object.join()

drone = bpy.context.view_layer.objects.active
points = [(v.co.x, v.co.z, -v.co.y) for v in drone.data.vertices]
low = [min(axis) for axis in zip(*points)]
high = [max(axis) for axis in zip(*points)]
print(f"{len(parts)} parts, {len(points)} vertices")
print("min   ", [round(v, 6) for v in low])
print("max   ", [round(v, 6) for v in high])
print("center", [round((a + b) / 2, 6) for a, b in zip(low, high)])

# The joined mesh is centred closely enough on the airframe to tell the four
# propellers apart by quadrant. Blender axes: x right, y forward, z up.
middle = (Vector(drone.bound_box[0]) + Vector(drone.bound_box[6])) / 2
prop_slot = drone.data.materials.find(PROP_MATERIAL)


def quadrant(face):
    """(right, forward) of a propeller face, or None for the rest of the drone."""
    if face.material_index != prop_slot:
        return None
    center = face.calc_center_median()
    return center.x > middle.x, center.y > middle.y


def extract(name, wanted):
    """A new object with only the faces in the `wanted` quadrant."""
    mesh = drone.data.copy()
    mesh.name = name
    faces = bmesh.new()
    faces.from_mesh(mesh)
    unwanted = [face for face in faces.faces if quadrant(face) != wanted]
    bmesh.ops.delete(faces, geom=unwanted, context="FACES")
    faces.to_mesh(mesh)
    faces.free()
    result = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(result)
    result.select_set(True)
    return result


extract("Body", None)
for number, (right, forward) in enumerate([(True, True), (False, False), (False, True), (True, False)], 1):
    prop = extract(f"Prop_{number}", (right, forward))
    # A propeller looks the same after half a turn, so its bounds centre on the hub.
    hub = (Vector(prop.bound_box[0]) + Vector(prop.bound_box[6])) / 2
    prop.data.transform(Matrix.Translation(-hub))
    # The source has four counterclockwise propellers. PX4's motors 3 and 4
    # turn clockwise, so theirs are mirrored.
    if number > 2:
        prop.data.transform(Matrix.Scale(-1.0, 4, (1.0, 0.0, 0.0)))
        prop.data.flip_normals()
    prop.location = hub
    print(prop.name, "hub", [round(v, 4) for v in (hub.x, hub.z, -hub.y)])
bpy.data.objects.remove(drone)

bpy.ops.export_scene.gltf(filepath=output, export_format="GLB", use_selection=True)
