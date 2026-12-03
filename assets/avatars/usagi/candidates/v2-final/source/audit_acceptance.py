"""V2-final acceptance audit: cross-verify the Blender source and the GLB.

Read-only. NEVER calls save_as_mainfile. Writes validation/acceptance/audit.json.
"""
import bpy, json, hashlib, struct
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
AUD = ROOT / "validation" / "acceptance"
AUD.mkdir(parents=True, exist_ok=True)
report = {"blend": {}, "glb": {}, "cross": {}}

# ============================ BLEND SIDE ============================
bpy.ops.wm.open_mainfile(filepath=str(ROOT / "usagi-v2-final.blend"))
rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
report["blend"]["bone_count"] = len(rig.data.bones)
report["blend"]["bones"] = sorted(b.name for b in rig.data.bones)

meshes = {}
for o in bpy.data.objects:
    if o.type == "MESH":
        e = {"verts": len(o.data.vertices),
             "materials": [m.name if m else None for m in o.data.materials]}
        if o.data.shape_keys:
            e["shape_keys"] = [k.name for k in o.data.shape_keys.key_blocks[1:]]
        meshes[o.name] = e
report["blend"]["meshes"] = meshes
report["blend"]["mesh_count"] = len(meshes)
report["blend"]["mesh_names"] = sorted(meshes.keys())

report["blend"]["actions"] = sorted(a.name for a in bpy.data.actions)

nla = []
ad = rig.animation_data
if ad and ad.nla_tracks:
    for t in ad.nla_tracks:
        nla.append({"track": t.name, "mute": t.mute,
                    "strips": [{"name": s.name, "action": s.action.name if s.action else None,
                                "start": s.frame_start, "end": s.frame_end} for s in t.strips]})
report["blend"]["nla_tracks"] = nla

mats = {}
for m in bpy.data.materials:
    info = {}
    if m.use_nodes:
        for n in m.node_tree.nodes:
            if n.type == "BSDF_PRINCIPLED" and "Base Color" in n.inputs:
                info["base_color"] = [round(x, 4) for x in n.inputs["Base Color"].default_value]
                info["roughness"] = round(n.inputs["Roughness"].default_value, 4)
            if n.type == "NORMAL_MAP" and "Strength" in n.inputs:
                info["normal_strength"] = round(n.inputs["Strength"].default_value, 4)
            if n.type == "TEX_IMAGE" and n.image:
                info.setdefault("images", []).append({"image": n.image.name,
                                                      "size": list(n.image.size)})
    info["fake_user"] = m.use_fake_user
    mats[m.name] = info
report["blend"]["materials"] = mats

report["blend"]["images"] = [{"name": i.name, "size": list(i.size),
                              "packed": bool(i.packed_file)} for i in bpy.data.images]

probe = ["UsagiBody", "Ear_L", "Ear_R", "InnerEar_L", "InnerEar_R", "Tail",
         "Eye_L", "Eye_R", "Mouth", "Blush_L", "Blush_R", "Brow_L", "Brow_R", "Cheek_L_1"]
report["blend"]["assigned"] = {n: [m.name if m else None for m in bpy.data.objects[n].data.materials]
                               for n in probe if n in bpy.data.objects}

bad = 0
for o in bpy.data.objects:
    if o.type == "MESH":
        for v in o.data.vertices:
            if sum(g.weight for g in v.groups) < 0.5:
                bad += 1
report["blend"]["bad_weight_vertices"] = bad

zs = [v.co.z for o in bpy.data.objects if o.type == "MESH" for v in o.data.vertices]
# v2-final joins arms/legs/feet/shoulder/ankle fillets into the single UsagiBody
# mesh (24k verts), so the ground belt is the body mesh's lowest region, not
# separate Foot_* objects.
body_low = [v.co for v in bpy.data.objects["UsagiBody"].data.vertices if v.co.z < 0.06]
feet = [c.z for c in body_low]
report["blend"]["rest_min_z_all"] = round(min(zs), 5)
report["blend"]["rest_min_z_feet"] = round(min(feet), 5)
report["blend"]["total_height"] = round(max(zs) - min(zs), 5)
report["blend"]["foot_halfwidth"] = round(max(abs(c.x) for c in body_low), 5)
low_l = [abs(c.x) for c in body_low if c.x > 0.05]
low_r = [abs(c.x) for c in body_low if c.x < -0.05]
report["blend"]["foot_symmetry_error"] = round(abs(max(low_l) - max(low_r)) if low_l and low_r else -1, 6)

props = {}
for k in rig.keys():
    if not k.startswith("_"):
        try:
            props[k] = str(rig[k])
        except Exception:
            pass
report["blend"]["rig_props"] = props
report["blend"]["scene_lights"] = sorted(o.name for o in bpy.data.objects if o.type == "LIGHT")

# ============================= GLB SIDE =============================
glb = ROOT / "usagi-v2-final.glb"
data = glb.read_bytes()
magic, ver, total = struct.unpack("<III", data[:12])
assert magic == 0x46525C7E or magic == 0x46546C67, "not a GLB"
js, off, bin_data_start = None, 12, None
while off < total:
    ln, ty = struct.unpack("<II", data[off:off + 8]); off += 8
    if ty == 0x4E4F534A:
        js = json.loads(data[off:off + ln].decode("utf-8"))
    elif ty == 0x004E4942:
        bin_data_start = off
    off += ln
report["glb"]["size_bytes"] = len(data)
report["glb"]["sha256"] = hashlib.sha256(data).hexdigest()
report["glb"]["generator"] = js.get("asset", {}).get("generator")

report["glb"]["extensionsUsed"] = js.get("extensionsUsed")
report["glb"]["extensionsRequired"] = js.get("extensionsRequired")
report["glb"]["animations"] = [{"name": a.get("name"), "channels": len(a["channels"]),
                                "samplers": len(a["samplers"])} for a in js.get("animations", [])]
skins = []
for s in js.get("skins", []):
    skins.append({"joints": len(s["joints"]),
                  "joint_names": [js["nodes"][j].get("name") for j in s["joints"]]})
report["glb"]["skins"] = skins

prims_by_mesh = {}
morph_meshes = {}
mesh_node_of = {}
for idx, m in enumerate(js.get("meshes", [])):
    entries = []
    for pr in m.get("primitives", []):
        e = {"material": (js["materials"][pr["material"]].get("name") if "material" in pr else None)}
        if "targets" in pr:
            e["targets"] = len(pr["targets"])
            e["targetNames"] = m.get("extras", {}).get("targetNames")
        entries.append(e)
    prims_by_mesh[m.get("name")] = entries
for n in js.get("nodes", []):
    if "mesh" in n:
        mesh_node_of[n.get("name")] = js["meshes"][n["mesh"]].get("name")
        tnames = js["meshes"][n["mesh"]].get("extras", {}).get("targetNames")
        if tnames:
            # key by NODE name: glTF mesh "name" is the mesh-data name (e.g.
            # Sphere.010), which does not match the Blender object names.
            morph_meshes[n.get("name")] = tnames
report["glb"]["mesh_primitives"] = prims_by_mesh
report["glb"]["morph_meshes"] = morph_meshes
report["glb"]["mesh_node_count"] = len(mesh_node_of)

glmats = {}
for m in js.get("materials", []):
    info = {"pbr": {k: v for k, v in m.get("pbrMetallicRoughness", {}).items()}}
    if "normalTexture" in m:
        info["normalTexture_scale"] = m["normalTexture"].get("scale", 1.0)
        tex = js["textures"][m["normalTexture"]["index"]]
        info["normalTexture_source"] = js["images"][tex.get("source", 0)].get("name")
    glmats[m.get("name")] = info
report["glb"]["materials"] = glmats

imgs = []
for i in js.get("images", []):
    bv = js["bufferViews"][i["bufferView"]]
    base = (bin_data_start or 0) + bv.get("byteOffset", 0)
    png_w = png_h = None
    if data[base:base+8] == b"\x89PNG\r\n\x1a\n":
        png_w, png_h = struct.unpack(">II", data[base+16:base+24])
    imgs.append({"name": i.get("name"), "mime": i.get("mimeType"),
                 "bytes": bv["byteLength"], "dims": [png_w, png_h]})
report["glb"]["images"] = imgs

# ============================ CROSS CHECKS ============================
cross = report["cross"]
glb_joints = sorted(set(skins[0]["joint_names"])) if skins else []
cross["bones_23"] = report["blend"]["bone_count"] == 23 == (skins[0]["joints"] if skins else 0)
cross["bone_names_identical"] = sorted(report["blend"]["bones"]) == glb_joints

blend_morphs = {n: meshes[n].get("shape_keys", []) for n in ("Eye_L", "Mouth") if n in meshes}
cross["morph_mesh_names_identical"] = sorted(morph_meshes.keys()) == sorted(
    [n for n in meshes if meshes[n].get("shape_keys")])
cross["morph_target_names_identical"] = all(
    sorted(morph_meshes.get(n, [])) == sorted(meshes[n].get("shape_keys", []))
    for n in morph_meshes)

body_mat_blend = report["blend"]["assigned"].get("UsagiBody", [None])[0]
body_glb = None
for node_name, mesh_name in mesh_node_of.items():
    if node_name == "UsagiBody":
        body_glb = prims_by_mesh[mesh_name][0]["material"]
cross["body_material_blend"] = body_mat_blend
cross["body_material_glb"] = body_glb
cross["body_material_corresponds"] = body_mat_blend == body_glb

strength = None
for info in mats.get(body_mat_blend, {}).values():
    pass
strength = mats.get(body_mat_blend, {}).get("normal_strength")
glb_scale = glmats.get(body_glb, {}).get("normalTexture_scale")
cross["normal_strength_blend"] = strength
cross["normal_scale_glb"] = glb_scale
cross["csoft_strength_051"] = (strength is not None and abs(strength - 0.51) < 1e-6
                               and glb_scale is not None and abs(glb_scale - 0.51) < 1e-6)

blend_img_names = sorted(i["name"] for i in report["blend"]["images"]
                         if not i["name"].startswith("Render Result") and not i["name"].startswith("Viewer"))
glb_img_names = sorted(i["name"] or f"image{i}" for i in imgs)
cross["blend_images"] = blend_img_names
cross["glb_images"] = glb_img_names
fuzz_blend = sorted([n for n in blend_img_names if "fuzz" in n.lower()])
fuzz_glb = [i for i in imgs if i["name"] and "fuzz" in i["name"].lower()]
cross["microfuzz_embedded"] = len(fuzz_glb) == 2 and all(
    i["dims"] == [512, 512] for i in fuzz_glb)

cross["mesh_count_identical"] = len(mesh_node_of) == len(meshes)
cross["action_clip_names"] = sorted(a["name"] for a in report["glb"]["animations"])
cross["bad_weight_vertices"] = bad
cross["ground_contact"] = report["blend"]["rest_min_z_feet"]

out = AUD / "audit.json"
out.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")

print("AUDIT_JSON_WRITTEN", out.name)
for key in ["bones_23", "bone_names_identical", "morph_mesh_names_identical",
            "morph_target_names_identical", "body_material_corresponds", "csoft_strength_051",
            "microfuzz_embedded", "mesh_count_identical", "bad_weight_vertices",
            "ground_contact", "rest_min_z_all", "total_height"]:
    print(f"  {key}: {cross.get(key)}")
print("  glb_sha256:", report["glb"]["sha256"][:16])
print("  glb images:", [(i["name"], i["dims"], i["bytes"]) for i in imgs])
print("  actions:", report["blend"]["actions"])
print("  glb clips:", cross["action_clip_names"])
print("  nla tracks:", [(t["track"], len(t["strips"])) for t in nla])
print("  morph_meshes:", {k: len(v) for k, v in morph_meshes.items()})
print("  glb materials:", list(glmats.keys()))
