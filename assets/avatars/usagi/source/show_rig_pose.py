"""Show the audited existing rig in the real Blender UI and capture Pose Mode."""
import bpy
import math
from pathlib import Path
from mathutils import Quaternion, Vector
OUT = Path(__file__).resolve().parents[1] / "validation" / "rigging"
rig = next(o for o in bpy.context.scene.objects if o.type == "ARMATURE")
rig.show_in_front = True
rig.data.show_names = True
for area in bpy.context.screen.areas:
    if area.type == "VIEW_3D":
        space = area.spaces.active
        space.shading.type = "SOLID"
        space.shading.color_type = "MATERIAL"
        space.overlay.show_extras = False
        space.overlay.show_floor = False
        space.overlay.show_axis_x = False
        space.overlay.show_axis_y = False
        space.region_3d.view_rotation = Quaternion((1, 0, 0), math.pi / 2)
        space.region_3d.view_location = Vector((0, 0, 1.6))
        space.region_3d.view_distance = 5.0
        space.region_3d.view_perspective = "ORTHO"
    elif area.type == "OUTLINER":
        area.spaces.active.display_mode = "VIEW_LAYER"
        try:
            with bpy.context.temp_override(window=bpy.context.window, area=area,
                                           region=next(r for r in area.regions if r.type == "WINDOW")):
                bpy.ops.outliner.show_hierarchy()
        except RuntimeError:
            pass
# Record exporter options from the installed Blender, not guesses about its API.
props = bpy.ops.export_scene.gltf.get_rna_type().properties
options = {}
for prop in props:
    if "anim" in prop.identifier or "nla" in prop.identifier or "frame" in prop.identifier:
        options[prop.identifier] = {"type": prop.type, "default": str(getattr(prop, "default", ""))}
        if prop.type == "ENUM":
            options[prop.identifier]["items"] = [item.identifier for item in prop.enum_items]
import json
(OUT / "exporter-options.json").write_text(json.dumps(options, indent=2), encoding="utf-8")
def capture():
    # Do context-sensitive UI operators after the window has completed loading.
    for window in bpy.context.window_manager.windows:
        for area in window.screen.areas:
            if area.type == "PROPERTIES":
                area.type = "OUTLINER"
        side = next((a for a in window.screen.areas if a.type == "OUTLINER" and a.height > 400), None)
        if side:
            with bpy.context.temp_override(window=window, area=side,
                                           region=next(r for r in side.regions if r.type == "WINDOW")):
                bpy.ops.screen.area_move(x=side.x - 2, y=side.y + side.height // 2, delta=-200)
        for area in window.screen.areas:
            area.tag_redraw()
    # Newly converted editors must build their trees before expansion operators.
    bpy.app.timers.register(expand_hierarchy, first_interval=2.0)
    return None

def expand_hierarchy():
    for window in bpy.context.window_manager.windows:
        for area in window.screen.areas:
            if area.type == "OUTLINER":
                space = area.spaces.active
                space.display_mode = "VIEW_LAYER"
                space.use_filter_object_mesh = False
                space.use_filter_object_light = False
                space.use_filter_object_camera = False
                with bpy.context.temp_override(window=window, area=area,
                                               region=next(r for r in area.regions if r.type == "WINDOW")):
                    bpy.ops.outliner.show_hierarchy()
                    for _ in range(12):
                        bpy.ops.outliner.show_one_level(open=True)
                    for _ in range(8):
                        bpy.ops.outliner.scroll_page(up=True)
    # A screenshot taken in this callback still sees the previous framebuffer.
    # Let Blender really draw the expanded hierarchy before capturing pixels.
    bpy.app.timers.register(save_screenshot, first_interval=2.0)
    return None

def save_screenshot():
    bpy.context.scene.render.image_settings.file_format = "PNG"
    bpy.ops.screen.screenshot(filepath=str(OUT / "pose-mode-screenshot.png"))
    print("POSE_MODE_SCREENSHOT_SAVED", flush=True)
    return None
bpy.app.timers.register(capture, first_interval=4.0)
