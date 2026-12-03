"""Read-only diagnostic: does soloing each NLA track actually pose the rig?

Prints per-track metadata (mute / strip action / action_slot / range) and the
head-bone world matrix at several frames per track so we can tell a genuinely
static clip from a track that evaluates nothing.
"""
import bpy
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))
scene = bpy.context.scene
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
ad = rig.animation_data

print("RIG:", rig.name, "bones:", len(rig.data.bones))
print("active action:", ad.action.name if ad and ad.action else None)
print("blender:", bpy.app.version_string)
print("--- actions in file ---")
for a in bpy.data.actions:
    print("  action:", a.name, "range", tuple(a.frame_range), "slots",
          [s.identifier for s in a.slots] if hasattr(a, "slots") else "n/a")

print("--- NLA tracks ---")
for t in ad.nla_tracks:
    print(f"  track '{t.name}' mute={t.mute} solo={t.is_solo} strips={len(t.strips)}")
    for s in t.strips:
        slot = getattr(s, "action_slot", None)
        print(f"     strip '{s.name}' action={s.action.name if s.action else None} "
              f"slot={slot.identifier if slot else None} "
              f"range=({s.frame_start},{s.frame_end}) mute={s.mute} "
              f"blend={s.blend_type} extrap={s.extrapolation}")

# Pick a bone that must move in Idle (breathing) and EarWiggle (ears).
probe = [b.name for b in rig.data.bones if "Ear" in b.name or "Head" in b.name]
print("probe bones:", probe)


def pose_signature():
    """World-space head of a few bones - changes iff the pose evaluated."""
    dg = bpy.context.evaluated_depsgraph_get()
    ob = rig.evaluated_get(dg)
    out = {}
    for n in probe[:4]:
        pb = ob.pose.bones.get(n)
        if pb:
            m = ob.matrix_world @ pb.matrix
            out[n] = tuple(round(v, 5) for v in m.translation)
    return out


print("--- solo evaluation test ---")
for t in ad.nla_tracks:
    for other in ad.nla_tracks:
        other.mute = other.name != t.name
    strips = list(t.strips)
    f0 = int(min(s.frame_start for s in strips))
    f1 = int(max(s.frame_end for s in strips))
    samples = {}
    for f in (f0, (f0 + f1) // 2, f1):
        scene.frame_set(f)
        samples[f] = pose_signature()
    uniq = len({tuple(sorted(s.items())) for s in samples.values()})
    print(f"  [{t.name}] frames {f0}-{f1} distinct_pose_samples={uniq}")
    for f, sig in samples.items():
        print(f"      f{f}: {sig}")
    print(f"      -> pose_changes_within_clip={uniq > 1}")

print("NLA_DIAG_DONE")
