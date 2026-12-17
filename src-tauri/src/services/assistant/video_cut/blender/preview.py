"""Runs in a private empty scene. The host supplies a small validated JSON object."""
import json
import math
import shutil
from pathlib import Path

import bpy
from mathutils import Vector

work = Path.cwd()
if shutil.disk_usage(work).free < 128 * 1024 * 1024:
    raise RuntimeError("Insufficient temporary space")
spec = json.loads((work / "scene.json").read_text(encoding="utf-8"))
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.device = "CPU"
scene.cycles.samples = 4
scene.cycles.max_bounces = 2
scene.cycles.use_denoising = True
scene.render.threads_mode = "FIXED"
scene.render.threads = 2
scene.render.resolution_x = 324
scene.render.resolution_y = 432
scene.render.resolution_percentage = 100
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGB"
scene.render.use_persistent_data = True
scene.world = bpy.data.worlds.new("Studio")
scene.world.color = (0.24, 0.28, 0.31)


def material(name, color, metal=0.0, roughness=0.37):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    shader = mat.node_tree.nodes.get("Principled BSDF")
    shader.inputs["Base Color"].default_value = (*color, 1)
    shader.inputs["Roughness"].default_value = roughness
    shader.inputs["Metallic"].default_value = metal
    return mat


def aim(obj, target):
    obj.rotation_euler = (Vector(target) - obj.location).to_track_quat("-Z", "Y").to_euler()


def area(location, power, size, tint):
    bpy.ops.object.light_add(type="AREA", location=location)
    light = bpy.context.object
    light.data.energy = power
    light.data.size = size
    light.data.color = tint
    aim(light, (0, 0, 0.9))


def block(size, center, surface, edge=0.06, round_body=False):
    if round_body:
        bpy.ops.mesh.primitive_cylinder_add(vertices=72, radius=0.5, depth=1, location=center)
    else:
        bpy.ops.mesh.primitive_cube_add(size=1, location=center)
    obj = bpy.context.object
    obj.scale = size
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    obj.data.materials.append(surface)
    bevel = obj.modifiers.new("Edge", "BEVEL")
    bevel.width = edge
    bevel.segments = 5
    obj.modifiers.new("Normals", "WEIGHTED_NORMAL")


def proxy(shape):
    enamel = material("Stand-in", (0.015, 0.21, 0.22))
    brass = material("Accent", (0.77, 0.46, 0.14), 0.7)
    if shape == "bottle":
        block((1.2, 0.76, 1.51), (0, 0, 0.755), enamel, 0.16)
        block((0.46, 0.46, 0.12), (0, 0, 1.55), brass, 0.02, True)
        block((0.56, 0.56, 0.4), (0, 0, 1.81), brass, 0.04, True)
    elif shape == "can":
        block((1.1, 1.1, 1.98), (0, 0, 0.99), enamel, 0.1, True)
        block((1.0, 1.0, 0.08), (0, 0, 1.98), brass, 0.025, True)
        block((0.1, 0.22, 0.02), (0, -0.13, 2.03), brass, 0.01)
        return
    elif shape == "box":
        block((1.2, 0.76, 2.0), (0, 0, 1.0), enamel, 0.025)
    else:
        raise ValueError("Invalid shape")
    # A deliberately blank face marker, never an inferred brand or back label.
    block((0.63, 0.018, 0.61), (0, -0.38, 0.85), brass, 0.008)



def model_mesh(settings):
    points, faces = json.loads((work / "mesh.json").read_text(encoding="utf-8"))
    if settings["axis"] == "y":
        points = [(x, -z, y) for x, y, z in points]
    low = Vector(tuple(min(axis) for axis in zip(*points)))
    high = Vector(tuple(max(axis) for axis in zip(*points)))
    center = (low + high) * 0.5
    radius = max((Vector(p) - center).length for p in points)
    # Uniform scale preserves ratios. Keep the complete bounding sphere and
    # the highest point of a bounce inside the camera frustum at every pose.
    scale = (0.93 if settings["motion"] == "drop" else 1.03) / radius
    half = (high.z - low.z) * scale * 0.5
    vertices = [(Vector(p) - center) * scale for p in points]
    mesh = bpy.data.meshes.new("Product")
    mesh.from_pydata(vertices, [], faces)
    if mesh.validate() or len(mesh.vertices) != len(points) or len(mesh.polygons) != len(faces):
        raise ValueError("Invalid mesh")
    mesh.update()
    obj = bpy.data.objects.new("Product", mesh)
    scene.collection.objects.link(obj)
    if settings["material"] == "steel":
        finish = material("Steel", (0.56, 0.65, 0.72), 0.94, 0.25)
    elif settings["material"] == "ceramic":
        finish = material("Ceramic", (0.07, 0.31, 0.28), 0.05, 0.23)
    else:
        finish = material("Clay", (0.76, 0.67, 0.55), 0.0, 0.64)
    mesh.materials.append(finish)
    return obj, half


def bounce(seconds):
    # Gravity and restitution in normalized studio units. A shot longer
    # than two seconds plays the same trajectory in slow motion.
    gravity = 9.81
    height = 0.56
    impact = math.sqrt(2 * height / gravity)
    if seconds <= impact:
        return max(0, height - 0.5 * gravity * seconds**2)
    seconds -= impact
    speed = gravity * impact * 0.48
    while speed > 0.06:
        flight = 2 * speed / gravity
        if seconds < flight:
            return max(0, speed * seconds - 0.5 * gravity * seconds**2)
        seconds -= flight
        speed *= 0.48
    return 0


def cyclorama():
    # Wrap the studio around the orbit. A curved sweep avoids a moving
    # horizon cutting through the product as the camera rises.
    points = [(0, 0, 0)]
    faces = []
    steps = 128
    for j in range(19):
        arc = max(0, j - 1) * math.pi / 32
        radius = 4.0 if j == 0 else 6.0 + 4 * math.sin(arc)
        height = 4 * (1 - math.cos(arc))
        if j == 18:
            radius, height = 10, 32
        start = len(points)
        for k in range(steps):
            angle = k * 2 * math.pi / steps
            points.append((radius * math.cos(angle), radius * math.sin(angle), height))
            a = start + k
            b = start + (k + 1) % steps
            faces.append((0, a, b) if j == 0 else (a - steps, a, b, b - steps))
    mesh = bpy.data.meshes.new("Cove")
    mesh.from_pydata(points, [], faces)
    mesh.update()
    for face in mesh.polygons:
        face.use_smooth = True
    scene.collection.objects.link(bpy.data.objects.new("Cove", mesh))
    mesh.materials.append(material("Ground", (0.17, 0.20, 0.23), roughness=0.8))


model = spec.get("model")
if model:
    cyclorama()
else:
    bpy.ops.mesh.primitive_plane_add(size=160)
    bpy.context.object.data.materials.append(material("Ground", (0.4, 0.45, 0.49), roughness=0.8))
lighting = model["lighting"] if model else "studio"
if lighting == "warm":
    area((-3, -4, 5), 790, 3.0, (1.0, 0.73, 0.49))
    area((3, 1, 3), 580, 2.0, (1.0, 0.81, 0.42))
    area((3, -3, 1), 120, 2.0, (0.52, 0.73, 1.0))
elif lighting == "rim":
    area((-2, 2, 3), 780, 1.8, (0.55, 0.78, 1.0))
    area((2, 2, 2), 440, 1.1, (0.71, 0.91, 1.0))
    area((0, -3, 3), 95, 2.5, (1.0, 0.85, 0.72))
else:
    area((-3, -4, 5), 540, 3.0, (1.0, 0.9, 0.79))
    area((3, 1, 3), 400, 2.0, (0.77, 0.88, 1.0))

target = 1.0
if model:
    scene.render.resolution_x = 540
    scene.render.resolution_y = 720
    scene.cycles.samples = 4
    product, half_height = model_mesh(model)
    target = half_height + (0.28 if model["motion"] == "drop" else 0)
else:
    proxy(spec["shape"])
bpy.ops.object.camera_add()
camera = scene.camera = bpy.context.object
camera.data.lens = 55
for index in range(spec["poses"]):
    u = index / (spec["poses"] - 1)
    t = u * u * (3 - 2 * u)
    orbit = spec["camera"] == "orbit"
    angle = math.radians(-58 + 116 * t if orbit else 21)
    radius = 7 - 3.0 * t if spec["camera"] == "push" else 4.55
    height = 1.3 + 3.1 * t if spec["camera"] == "crane" else 2.25
    if model:
        radius = 7 - 2.25 * t if spec["camera"] == "push" else 4.75
        height = target + height - 1.0
        offset = bounce(u * min(spec["seconds"], 2)) if model["motion"] == "drop" else 0
        product.location = (0, 0, half_height + offset)
        if model["motion"] == "spin":
            product.rotation_euler[2] = 2 * math.pi * (2 * u - u * u)
    camera.location = (radius * math.sin(angle), -radius * math.cos(angle), height)
    aim(camera, (0, 0, target))
    scene.render.filepath = str(work / f"frame{index:04}.png")
    bpy.ops.render.render(write_still=True)
