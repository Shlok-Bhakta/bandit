# Renders the band for Bandit's Live Activity (BanditWidgets/Assets.xcassets/Band.imageset): our
# own model of a strap and its pod, not Meta's artwork. Needs Blender's Python module and Pillow:
#   python3.13 -m venv bpyenv && bpyenv/bin/pip install bpy pillow
#   bpyenv/bin/python -I tools/render_band.py /tmp/band.png 900 256 -1.5
# then crops it square and writes band@2x.png and band@3x.png (60 pt) next to OUT.
import math
import sys

import bpy
import bmesh

OUT, SIZE = sys.argv[1], int(sys.argv[2])
SAMPLES = int(sys.argv[3]) if len(sys.argv) > 3 else 128
EXPOSURE = float(sys.argv[4]) if len(sys.argv) > 4 else -2.0
MM = 0.001

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


def loft(name, ring, profile, steps, closed, scale=lambda i: 1.0):
    """A mesh swept round the wrist: ring(i) -> (centre, outward normal) in the XZ plane,
    profile -> [(across, out)] in mm. UV x runs along the band (for the weave)."""
    mesh = bpy.data.meshes.new(name)
    bm = bmesh.new()
    uv = bm.loops.layers.uv.new()
    rows = []
    for i in range(steps):
        (cx, cz), (nx, nz), along = ring(i)
        k = scale(i)
        rows.append([bm.verts.new(((cx + nx * out * k) * MM, across * k * MM, (cz + nz * out * k) * MM))
                     for across, out in profile])
    n = len(profile)
    count = steps if closed else steps - 1
    for i in range(count):
        a, b = rows[i], rows[(i + 1) % steps]
        for j in range(n):
            f = bm.faces.new((a[j], a[(j + 1) % n], b[(j + 1) % n], b[j]))
            for loop, (s, t) in zip(f.loops, ((i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j))):
                loop[uv].uv = (s / steps * 40.0, t / n)
    if not closed:
        bm.faces.new(rows[0][::-1])
        bm.faces.new(rows[-1])
    bm.normal_update()
    bm.to_mesh(mesh)
    bm.free()
    obj = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(obj)
    for poly in mesh.polygons:
        poly.use_smooth = True
    return obj


def rounded_rect(w, h, r, per_corner=8, inset=0.0):
    pts = []
    for cx, cy, a0 in ((w / 2 - r, h / 2 - r, 0), (-w / 2 + r, h / 2 - r, 90), (-w / 2 + r, -h / 2 + r, 180), (w / 2 - r, -h / 2 + r, 270)):
        for k in range(per_corner + 1):
            a = math.radians(a0 + 90 * k / per_corner)
            pts.append((cx + r * math.cos(a), cy + r * math.sin(a) + inset))
    return pts


# The wrist: an ellipse 62 x 52 mm (outer surface of the strap's centre line), in XZ.
A, B = 31.0, 26.0


def ellipse(t):
    x, z = A * math.cos(t), B * math.sin(t)
    nx, nz = math.cos(t) / A, math.sin(t) / B
    l = math.hypot(nx, nz)
    return (x, z), (nx / l, nz / l)


STEPS = 240
strap = loft("strap", lambda i: (*ellipse(2 * math.pi * i / STEPS), i),
             rounded_rect(21.0, 3.2, 1.5, 6), STEPS, True)

# The pod on top (+Z): 34 mm along the wrist, 24 wide, 7 high, its ends rounded off.
SPAN = 34.0 / ((A + B) / 2)
POD_STEPS = 64


def pod_ring(i):
    t = math.pi / 2 + SPAN * (i / (POD_STEPS - 1) - 0.5)
    (x, z), n = ellipse(t)
    return (x + n[0] * 1.2, z + n[1] * 1.2), n, i


def pod_scale(i):
    s = abs(i / (POD_STEPS - 1) - 0.5) * 2  # 0 middle, 1 at the ends
    return math.sqrt(max(0.0, 1 - max(0.0, (s - 0.62) / 0.38) ** 2)) * 0.98 + 0.02


pod_profile = [(u, v + 3.4) for u, v in rounded_rect(24.0, 6.8, 2.8, 10)]
pod = loft("pod", pod_ring, pod_profile, POD_STEPS, False, pod_scale)


# Materials.
def principled(name, color, rough, **extra):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*color, 1)
    bsdf.inputs["Roughness"].default_value = rough
    for key, value in extra.items():
        bsdf.inputs[key].default_value = value
    return mat, bsdf


fabric, fabric_bsdf = principled("fabric", (0.03, 0.031, 0.034), 0.95,
                                 **{"Specular IOR Level": 0.15, "Sheen Weight": 0.25, "Sheen Roughness": 0.35})
nodes, links = fabric.node_tree.nodes, fabric.node_tree.links
tex = nodes.new("ShaderNodeTexCoord")
wave = nodes.new("ShaderNodeTexWave")
wave.wave_profile = "SIN"
wave.inputs["Scale"].default_value = 18.0
wave.inputs["Distortion"].default_value = 0.6
bump = nodes.new("ShaderNodeBump")
bump.inputs["Strength"].default_value = 0.35
links.new(tex.outputs["UV"], wave.inputs["Vector"])
links.new(wave.outputs["Fac"], bump.inputs["Height"])
links.new(bump.outputs["Normal"], fabric_bsdf.inputs["Normal"])
strap.data.materials.append(fabric)

shell, _ = principled("shell", (0.012, 0.012, 0.014), 0.32, **{"Coat Weight": 0.4, "Coat Roughness": 0.15})
pod.data.materials.append(shell)

# A small status light on the pod's top face.
led = bpy.data.objects.new("led", bpy.data.meshes.new("led"))
scene.collection.objects.link(led)
bm = bmesh.new()
bmesh.ops.create_uvsphere(bm, u_segments=24, v_segments=12, radius=0.7 * MM)
bm.to_mesh(led.data)
bm.free()
led.location = (6.0 * MM, 0.0, (B + 1.2 + 6.8) * MM + 0.05 * MM)
led.scale = (1.0, 1.0, 0.35)
glow = bpy.data.materials.new("glow")
glow.use_nodes = True
g = glow.node_tree.nodes["Principled BSDF"]
g.inputs["Emission Color"].default_value = (0.36, 0.86, 0.62, 1)
g.inputs["Emission Strength"].default_value = 6.0
led.data.materials.append(glow)


# Lights: the Live Activity's background is near black, so the shape comes from rim light.
def area(name, loc, size, energy, color=(1, 1, 1)):
    data = bpy.data.lights.new(name, "AREA")
    data.size, data.energy, data.color = size, energy, color
    obj = bpy.data.objects.new(name, data)
    obj.location = loc
    scene.collection.objects.link(obj)
    direction = -obj.location.normalized()
    obj.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    return obj


area("key", (0.12, -0.16, 0.20), 0.12, 1.6)
area("rim", (-0.10, 0.18, 0.10), 0.10, 3.5, (0.75, 0.82, 1.0))
area("rim2", (0.16, 0.14, -0.02), 0.08, 1.8, (0.70, 0.78, 1.0))
area("fill", (-0.18, -0.12, 0.02), 0.20, 0.25)

world = bpy.data.worlds.new("world")
world.use_nodes = True
world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.02, 0.022, 0.03, 1)
world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.12
scene.world = world

# Camera: three-quarters, a little above.
cam = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
scene.collection.objects.link(cam)
cam.data.lens = 85
az, el, dist = math.radians(-38), math.radians(24), 0.34
cam.location = (dist * math.cos(el) * math.sin(-az), -dist * math.cos(el) * math.cos(az), dist * math.sin(el))
target = (0.0, 0.0, 0.004)
from mathutils import Vector
cam.rotation_euler = (Vector(target) - cam.location).to_track_quat("-Z", "Y").to_euler()
scene.camera = cam

scene.render.engine = "CYCLES"
scene.cycles.device = "CPU"
scene.cycles.samples = SAMPLES
scene.cycles.use_denoising = True
scene.render.film_transparent = True
scene.render.resolution_x = scene.render.resolution_y = SIZE
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGBA"
scene.view_settings.view_transform = "AgX"
scene.view_settings.look = "AgX - Medium High Contrast"
scene.view_settings.exposure = EXPOSURE
scene.render.filepath = OUT
bpy.ops.render.render(write_still=True)

from PIL import Image  # noqa: E402

im = Image.open(OUT).convert("RGBA")
x0, y0, x1, y1 = im.getbbox()
side = int(max(x1 - x0, y1 - y0) * 1.06)
left, top = (x0 + x1 - side) // 2, (y0 + y1 - side) // 2
square = im.crop((left, top, left + side, top + side))
for scale in (2, 3):
    path = OUT.rsplit("/", 1)[0] + f"/band@{scale}x.png" if "/" in OUT else f"band@{scale}x.png"
    square.resize((60 * scale, 60 * scale), Image.LANCZOS).save(path, optimize=True)
    print("wrote", path)
