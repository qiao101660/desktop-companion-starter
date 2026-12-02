"""Blender preview controls for the existing rig; no geometry is created.

Run this file in Blender's Text Editor (Alt-P) to show Sidebar > Usagi.
The same code is embedded as `Usagi Animation Controls.py` in the .blend.
CLI: blender --background usagi_rigged.blend --python animation_controls.py -- --save
"""
import bpy

CLIP_SECONDS = {"Idle": 4.0, "Blink": 0.2, "EarWiggle": 1.2, "Happy": 1.4, "Sleep": 4.0}

def activate_clip(name):
    scene = bpy.context.scene
    rig = next(o for o in scene.objects if o.type == "ARMATURE" and o.name == "UsagiRig")
    keys = [o.data.shape_keys for o in scene.objects if o.type == "MESH" and o.data.shape_keys]
    owners = [rig, *keys]
    selections = []
    for owner in owners:
        ad = owner.animation_data
        if ad:
            match = next((tr.strips[0] for tr in ad.nla_tracks if tr.name == name and tr.strips), None)
            selections.append((owner, match.action if match else None, match.action_slot if match else None))
            ad.action = None
            ad.use_nla = False
            for track in ad.nla_tracks:
                track.mute = True
    for bone in rig.pose.bones:
        bone.location = (0, 0, 0)
        bone.rotation_mode = "XYZ"
        bone.rotation_euler = (0, 0, 0)
        bone.scale = (1, 1, 1)
    for key in keys:
        for block in key.key_blocks:
            block.value = 0
    # Explicit active actions avoid a Blender 5.3 NLA Key-track evaluation issue.
    # Each owning Key gets its matching action slot, so face and body stay in sync.
    for owner, action, slot in selections:
        if action:
            owner.animation_data.action = action
            owner.animation_data.action_slot = slot
        owner.update_tag()
    scene.frame_start = 1
    scene.frame_end = round(CLIP_SECONDS[name] * scene.render.fps) + 1
    scene.frame_set(1)
    bpy.context.view_layer.update()
    scene["preview_clip"] = name
    return rig

def update_clip(scene, context):
    activate_clip(scene.usagi_clip)

class USAGI_PT_animation_controls(bpy.types.Panel):
    bl_label = "Usagi Actions"
    bl_idname = "USAGI_PT_animation_controls"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Usagi"

    def draw(self, context):
        layout = self.layout
        layout.prop(context.scene, "usagi_clip", expand=True)
        layout.operator("screen.animation_play", text="Play / Pause", icon="PLAY")
        layout.label(text="Existing rig / 30 FPS")
        layout.label(text="Body + face stay synchronized")

def register():
    prior = getattr(bpy.types, "USAGI_PT_animation_controls", None)
    if prior:
        bpy.utils.unregister_class(prior)
    bpy.utils.register_class(USAGI_PT_animation_controls)
    bpy.types.Scene.usagi_clip = bpy.props.EnumProperty(
        name="Action", items=[(n, n, f"{d:g} seconds") for n, d in CLIP_SECONDS.items()],
        default="Idle", update=update_clip)
    activate_clip("Idle")
    for window in bpy.context.window_manager.windows:
        for area in window.screen.areas:
            if area.type == "VIEW_3D":
                area.spaces.active.show_region_ui = True

if __name__ == "__main__":
    register()
    import sys
    args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    if "--save" in args:
        from pathlib import Path
        source = Path(__file__).resolve().parent
        text = bpy.data.texts.get("Usagi Animation Controls.py") or bpy.data.texts.new("Usagi Animation Controls.py")
        text.clear()
        text.write(Path(__file__).read_text(encoding="utf-8"))
        text.use_module = False  # Never require enabling automatic execution of embedded Python.
        bpy.context.scene["animation_instructions"] = "Space plays Idle. For all five previews: Text Editor > Usagi Animation Controls.py > Run Script (Alt-P); then View3D Sidebar (N) > Usagi. No auto-execute required."
        for name in ["usagi_rigged.blend", "usagi.blend"]:
            bpy.ops.wm.save_as_mainfile(filepath=str(source / name))
    print("USAGI_ANIMATION_CONTROLS_READY", flush=True)
