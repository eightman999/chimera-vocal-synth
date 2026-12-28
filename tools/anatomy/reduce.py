"""Reduce the public atlas to sagittal rigid links and compliant moving loads.

See docs/whole-body.md for inputs, attribution, registration and limitations.
This is an offline *measurement* tool. No source meshes are redistributed.
"""
import argparse
import csv
import hashlib
import math
import zipfile
from collections import defaultdict
from pathlib import Path
from xml.etree import ElementTree
import numpy as np

HERE = Path(__file__).resolve().parent
ZIP = "ac7d9ab0b3d75b4c75445f0f39e3782f309bbb321d2191f449773107ae504793"
GAIT = "9c28e8043cde59bb1354342d6f3ce0ca6a0ea416f08695c0db5387e46a8d464c"
LINKS = "foot toes shank thigh pelvis lumbar thorax neck head upper_arm forearm hand".split()
# Mass budgets in kg (two adult reference columns). Selected ICRP 110 Table 5.2
# totals include contents. Positions come from geometry, never from a mass ratio.
# Paired or segmented organs share one total. Never add a blood volume again.
BUDGETS = {
    "brain": (1.45, 1.30),
    "heart": (.84, .62),
    "left_lung right_lung": (1.20, .95),
    "esophagus": (.04, .035),
    "thymus": (.025, .020),
    "thyroid": (.020, .017),
    "liver left_liver": (1.80, 1.40),
    "stomach": (.40, .37),
    "duodenum jejunum ileum ileocecal_junction": (1., .88),
    "appendix ascending_colon transverse_colon descending_colon colonic_bands": (.525, .530),
    "rectum": (.145, .150),
    "gallbladder": (.068, .056),
    "adrenals": (.014, .013),
    "left_kidney right_kidney": (.310, .275),
    "pancreas": (.140, .120),
    "spleen": (.150, .130),
    "urinary_bladder": (.250, .240),
    "prostate": (.017, 0.),
    "uterus": (0., .080),
    "ovaries": (0., .011),
    "breast": (.025, .500),
}

def check(path, expected):
    with path.open("rb") as file:
        if hashlib.file_digest(file, "sha256").hexdigest() != expected:
            raise ValueError(f"Unexpected input version: {path}")

def partition():
    groups = {}
    for line in (HERE / "partition.txt").read_text().splitlines():
        if line.startswith("#"):
            continue
        link, kind, unit, *items = line.split()
        assert link in LINKS + ["surface", "-"] and items
        for item in items:
            assert item not in groups
            groups[item] = (link, kind, unit)
    assert len(groups) == 2234
    assert sum(kind == "bone" for _, kind, _ in groups.values()) == 205
    assert sum(kind == "viscera" for _, kind, _ in groups.values()) == 433
    for link, kind, key in groups.values():
        if kind == "exclude":
            assert groups[key[2:]][0] != "-"
    return groups

def shape(raw):
    a, b, c = (raw.index(tag) for tag in (b"\nv ", b"\nvn ", b"\nf "))
    xyz = np.fromstring(raw[a:b].replace(b"v ", b""), sep=" ").reshape(-1, 3)
    faces = np.fromstring(raw[c:].replace(b"f ", b"").replace(b"//", b" "),
                          sep=" ", dtype=int).reshape(-1, 3, 2)[:, :, 0] - 1
    # x left, y posterior, z superior. Work locally to avoid cancellation.
    lo, hi = xyz.min(axis=0), xyz.max(axis=0)
    origin = (lo + hi) * .5
    p, q, r = (xyz[faces[:, i]] - origin for i in range(3))
    v = np.einsum("ij,ij->i", p, np.cross(q, r)) / 6
    volume = v.sum()
    assert volume > 0 and np.isfinite(volume)
    centre = (v @ (p + q + r)) / (4 * volume)
    sq = (p + q + r)**2 + p*p + q*q + r*r
    variance = (v @ sq) / (20 * volume) - centre**2
    # Polar second moment per unit mass round the left-right axis.
    moment = variance[1] + variance[2]
    assert moment > 0
    return xyz, faces, (volume, origin + centre, moment, lo, hi)

def skin(xyz, faces):
    # The one-piece shell has inner and outer faces. Divide its contribution
    # by relative triangle area. A nearest-link partition would put hands
    # into the pelvis where the arms hang beside the body.
    x, _, z = xyz[faces].mean(axis=1).T
    x = abs(x)
    a, b, c = (xyz[faces[:, i]] for i in range(3))
    weight = np.linalg.norm(np.cross(b - a, c - a), axis=1)
    region = np.select([z > 1450, z > 1350, (x > 160) & (z > 1040),
                        (x > 155) & (z > 815), (x > 155) & (z > 650), z > 1070,
                        z > 940, z > 760, z > 370, z > 0, -xyz[faces, 1].mean(axis=1) > 132],
                       ["head", "neck", "upper_arm", "forearm", "hand", "thorax",
                        "lumbar", "pelvis", "thigh", "shank", "toes"], default="foot")
    for name in LINKS:
        w = weight * (region == name)
        points = xyz[faces].mean(axis=1)
        centre = np.average(points, weights=w, axis=0)
        iz = np.average(((points - centre)[:, 1:]**2).sum(axis=1), weights=w)
        yield name, w.sum() / weight.sum(), centre, iz

def diaphragm_area(vertices):
    # Convex footprint of the diaphragm gives a piston approximation.
    # Do not sum both faces of a folded muscle as independent pistons.
    points = sorted(set(map(tuple, vertices[:, :2])))
    def chain(coords):
        stack = []
        for x, y in coords:
            while len(stack) > 1:
                (a, b), (c, d) = stack[-2:]
                if (c-a)*(y-b) > (d-b)*(x-a):
                    break
                stack.pop()
            stack.append((x, y))
        return stack[:-1]
    hull = chain(points) + chain(reversed(points))
    x, y = np.array(hull).T
    return .5e-6 * (x @ np.roll(y, -1) - y @ np.roll(x, -1))

def measurements(path, groups):
    info, area, names = {}, {}, {}
    with zipfile.ZipFile(path) as meshes:
        files = {Path(p).stem[2:]: p for p in meshes.namelist() if p.endswith(".obj")}
        assert groups.keys() == files.keys()
        for fj in sorted(groups):
            if groups[fj][0] == "-":
                continue
            raw = meshes.read(files[fj])
            name = next(line for line in raw[:1024].splitlines() if line.startswith(b"# English name :"))
            names["FJ" + fj] = " ".join(name.split(b":", 1)[1].decode().split())
            xyz, faces, info[fj] = shape(raw)
            if fj == "3131":
                area["dome"] = diaphragm_area(xyz)
            if fj == "2810":
                area["skin"] = list(skin(xyz, faces))
    return info, area, names

# Compact supplemental *measurements*. See docs/whole-body.md. Z-Anatomy
# volumes (mm³), y,z registered to the atlas, sagittal variance (mm²).
# Reassign part of the parent bone. Temporal bones have filled-in recesses
# and the lower sacrum extends almost to the tip of the coccyx here.
SUBDIVISIONS = {
    "3393": [("coccyx", 4388.52, -9.08, 795.05, 71.49)],
    "3281": [("malleus_l", 15.33, -83.51, 1511.08, 2.99),
             ("incus_l", 18.76, -81.04, 1510.97, 2.28),
             ("stapes_l", 2.44, -83.08, 1508.44, .96)],
    "3386": [("malleus_r", 15.33, -83.56, 1511.16, 2.99),
             ("incus_r", 18.76, -81.10, 1511.05, 2.28),
             ("stapes_r", 2.44, -83.13, 1508.52, .96)],
}
# HRA, measured ml, offset (anterior, cranial mm) from the two lungs'
# volume centre, and sagittal variance in mm². Use one common shoulder
# registration rather than treating two differently-sized bodies as one.
LUNGS = (
    [(1804.45, -.17, 2.41, 4138.98), (1760.13, .18, -2.47, 4112.24)],
    [(1161.23, -6.10, 8.02, 3503.12), (1523.58, 4.65, -6.11, 3240.39)],
)
PELVIS = [
    ("uterus", 24.66, 30.57, -453.85, 348.77),
    ("ovaries", 1., 40.57, -426.99, 37.23), ("ovaries", 1.02, 40.58, -426.98, 37.47),
    ("tubes", .37, 44.23, -423.19, 245.25), ("tubes", .18, 39.04, -421.08, 282.09),
    ("vagina", 8.70, 17.64, -504.61, 251.8),
]

def body_records(info, area, groups, column):
    # Relative weights within each budget. The meshes overlap and omit
    # subcutaneous tissue. Do not use their sum for segment or organ mass.
    weights = {"bone": 1.7, "tooth": 1.9, "hair": .03, "muscle": 1.05}
    rows = []
    def add(key, link, unit, kg, y, z, inertia):
        assert kg > 0 and inertia > 0
        rows.append([key, link, unit, kg, -y * .001, z * .001, inertia * 1.e-6])
    for fj, (vol, ctr, moment, _, _) in info.items():
        link, kind, unit = groups[fj]
        if fj == "2810":
            for segment, share, c, i in area["skin"]:
                add("skin_" + segment, segment, "-", share * vol * 1e-6, c[1], c[2], i)
            continue
        if unit in ("left_lung", "right_lung", "cord"):
            # Branching bronchi are landmarks for the lobes. The cord lumen
            # is not a second cord. Keep their locations in the audit.
            continue
        if unit in ("pelvic_M", "prostate") and column == 1:
            continue
        for key, size, y, z, inertia in SUBDIVISIONS.get(fj, []):
            vol -= size
            add(key, link, "-", size * 1.7e-6, y, z, inertia)
        add("FJ" + fj, link, unit, vol * weights.get(kind, 1.) * 1e-6, ctr[1], ctr[2], moment)

    # Thoracic registration from the airway tree. Retain the centroids of
    # the distinct lobar envelopes, not the combined bronchial volume.
    def landmark(name):
        ids = [k for k in info if groups[k][2] == name]
        return np.average([info[k][1] for k in ids], axis=0, weights=[info[k][0] for k in ids])
    lungs = (landmark("left_lung") + landmark("right_lung")) * .5
    def supplement(key, link, unit, ml, forward, up, i):
        add(key, link, unit, ml * .001, lungs[1] - forward, lungs[2] + up, i)
    for i, name in enumerate(("left_lung", "right_lung")):
        supplement(name, "thorax", name, *LUNGS[column][i])
    cord = [(25.45, -30.68, 59.87, 18562.38), (23.39, -29.23, 24.57, 14173.30)][column]
    # Anchor the cord to the atlas canal, avoiding the filled central canal.
    centre = info["1737"][1]
    add("cord", "thorax", "cord", cord[0]*.001, centre[1], lungs[2]+cord[2], cord[3])
    for i, (ml, p, z, j) in enumerate([(714.84, 120.54, -70.09, 1812.27), (726.89, 119.06, -68.76, 1786.53)]):
        supplement(f"breast_{i}", "thorax", "breast", ml, p, z, j)
    if column:
        for i, (name, ml, p, z, j) in enumerate(PELVIS):
            supplement(f"{name}_{i}", "pelvis", name, ml, p, z, j)
    # No separate thyroid solid: use the cricoid and superior trachea as a landmark.
    centre = info["2440"][1]
    add("thyroid", "neck", "thyroid", .020, centre[1]-10., centre[2]-12., 180.)
    return rows

def allocate(rows, budgets, segment):
    fixed = set()
    for names, target in budgets.items():
        ids = [i for i, row in enumerate(rows) if row[2] in names.split()]
        assert not fixed.intersection(ids)
        if target == 0:
            assert not ids
            continue
        fixed.update(ids)
        factor = target / sum(rows[i][3] for i in ids)
        for i in ids:
            rows[i][3] *= factor
    for links, target in segment.items():
        indices = {i for i, row in enumerate(rows) if row[1] in links.split()}
        remainder = target - sum(rows[i][3] for i in sorted(indices & fixed))
        assert remainder > 0
        factor = remainder / sum(rows[i][3] for i in sorted(indices - fixed))
        for i in indices - fixed:
            rows[i][3] *= factor
    assert abs(sum(row[3] for row in rows) - sum(segment.values())) < 1e-8

def combine(records):
    vals = np.array([row[3:] for row in records])
    mass = vals[:, 0]
    (p, z) = np.average(vals[:, 1:3], weights=mass, axis=0)
    variance = np.average((vals[:, 1]-p)**2 + (vals[:, 2]-z)**2 + vals[:, 3], weights=mass)
    return [float(mass.sum()), float(p), float(z), float(variance)]

def gait_constants(path):
    gait = ElementTree.parse(path)
    mass = {x.get("name"): float(x.findtext("mass")) for x in gait.findall(".//Body")}
    bilateral = lambda name: mass[name + "_r"] + mass[name + "_l"]
    muscle = {x.get("name"): float(x.findtext("max_isometric_force"))
              for x in gait.findall(".//Millard2012EquilibriumMuscle")}
    def strength(*names):
        return sum(muscle[n + "_" + side] for n in names for side in ("r", "l"))
    segment = {"pelvis": mass["pelvis"], "thigh": bilateral("femur"), "shank": bilateral("tibia"),
               "foot": bilateral("calcn") + bilateral("talus"), "toes": bilateral("toes"),
               " ".join(LINKS[5:]): mass["torso"]}
    forces = {"HALLUX": strength("flex_hal"), "SOLEUS": strength("soleus"),
              "TIBIALIS": strength("tib_ant"), "ERECTOR": strength("ercspn"),
              "GLUTEUS": strength("glut_max1", "glut_max2", "glut_max3"),
              "OBLIQUES": strength("intobl", "extobl")}
    return segment, forces

# Connective regions are reduced to a common vertical displacement.
# Skull, face, neural tissue and eyes stay on their rigid links.
RIGID = {"-", "brain", "cord", "orbit", "face"}
THROAT = {"hyoid", "larynx", "thyroid", "tongue", "salivary"}
MEDIASTINUM = {"esophagus", "trachea", "heart", "thymus", "left_lung", "right_lung", "breast"}

def editable_parts(bodies, units, names):
    """One row per independent mass. Keep this out of the audio module."""
    rows = {}
    for col, body in enumerate(bodies):
        for key, link, unit, *values in body:
            row = rows.setdefault(key, [link, unit, None, None])
            assert row[:2] == [link, unit] and row[2+col] is None
            row[2+col] = values
    labels = "id name link group link_index group_index kg0 x0 z0 j0 kg1 x1 z1 j1"
    lines = ["\t".join(labels.split())]
    for key, (link, unit, a, b) in sorted(rows.items()):
        # A few original OBJ headers leave the name empty. The reflected
        # partner has the common (unsided) label. Retain the original ID.
        label = names.get(key, key.replace("_", " ")) or names[key + "M"]
        assert label and "\t" not in label
        group = units.index(unit) if unit in units else -1
        fields = [key, label, link, unit, str(LINKS.index(link)), str(group)]
        for column in (a, b):
            fields.extend(format(x, ".12g") for x in (column or [0.] * 4))
        lines.append("\t".join(fields))
    return "\n".join(lines) + "\n"


def generate(info, area, names, groups, gait, audit=None):
    segment, forces = gait_constants(gait)
    bodies = [body_records(info, area, groups, i) for i in range(2)]
    for i, rows in enumerate(bodies):
        allocate(rows, {k: v[i] for k, v in BUDGETS.items()}, segment)
    if audit:
        with audit.open("w", newline="") as file:
            w = csv.writer(file)
            w.writerow("reference id link unit mass_kg anterior_m superior_m sagittal_variance_m2".split())
            for index, rows in enumerate(bodies):
                for r in rows:
                    w.writerow([index, *r[:3], *[f"{x:.12g}" for x in r[3:]]])
    units = sorted(set(row[2] for rows in bodies for row in rows) - RIGID)
    lines = ["// Generated by tools/anatomy/reduce.py. See docs/whole-body.md for credits and units.",
             "use super::{Load, Site};", ""]
    def number(x):
        v = format(float(x), ".10f").rstrip("0")
        return v + "0" if v.endswith(".") else v
    def vector(v):
        return "[" + ", ".join(map(number, v)) + "]"
    def constant(name, x):
        if isinstance(x, (list, tuple, np.ndarray)):
            lines.append(f"pub(super) const {name}: [f64; {len(x)}] = {vector(x)};")
        else:
            lines.append(f"pub(super) const {name}: f64 = {number(x)};")
    def landmark(*ids):
        y, z = np.mean([info[str(k)][1][1:] for k in ids], axis=0)
        return [-y*.001, z*.001]
    def end(*ids, high=True):
        # Transverse joint axis at the end of each long bone.
        p = landmark(*ids)[0]
        return [p, np.mean([info[str(k)][4 if high else 3][2] for k in ids])*.001]
    for name, load in forces.items():
        constant(name, load)
    constant("MASS", sum(segment.values()))
    constant("ANKLE", landmark(3280, 3385))
    constant("KNEE", end(3282, 3387))
    constant("HIP", end(3259, 3365))
    constant("LUMBAR", landmark(3168))
    constant("CERVICAL", landmark(3172))
    constant("ATLAS", landmark(3176))
    constant("HYOID", landmark(2772))
    constant("SHOULDER", end(3262, 3368))
    constant("HEEL", landmark(3256, 3360)[0])
    constant("BALL", landmark(3266, 3270, 3372, 3376)[0])
    constant("TOE", landmark(3182, 3192)[0])
    constant("DOME_AREA", area["dome"])
    constant("DOME", landmark(3131))
    constant("DOME_DEPTH", .001 * (info["3131"][4][1] - info["3131"][3][1]))
    # Circular-equivalent radial excursion. Elliptical circumferences for
    # the 12 rib pairs times the mean vertical pitch of a pair.
    ribs = [f for f, (link, kind, _) in groups.items() if link == "thorax"
            and kind == "bone" and (3225 <= int(f) <= 3236 or 3330 <= int(f) <= 3348)]
    assert len(ribs) == 24
    low = min(info[k][3][2] for k in ribs)
    high = max(info[k][4][2] for k in ribs)
    circum = []
    for f in ribs:
        lo, hi = info[f][3:5]
        a = max(abs(lo[0]), abs(hi[0]))
        b = (hi[1] - lo[1]) * .5
        circum.append(math.pi * (3*(a+b) - math.sqrt((3*a+b)*(a+3*b))))
    constant("RIB_AREA", np.mean(circum) * (high-low) * 1.e-6)
    lines += ["", "// Two mass distributions per link: kg, anterior m, superior m, radius of gyration squared (m²).",
              "pub(super) const LINKS: [[[f64; 4]; 2]; 12] = ["]
    for link in LINKS:
        records = [vector(combine([r for r in rr if r[1] == link])) for rr in bodies]
        lines.append(f"    [{records[0]}, {records[1]}], // {link}")
    lines += ["];", "", f"pub(super) const LOADS: [Load; {len(units)}] = ["]
    for name in units:
        selections = [[r for r in rr if r[2] == name] for rr in bodies]
        stats = [combine(records) if records else [0., 0., 0., 0.] for records in selections]
        present = [x for x in stats if x[0] > 0.]
        p, z = np.mean([x[1:3] for x in present], axis=0)
        region = (selections[0] or selections[1])[0][1]
        if name in THROAT:
            site = "Throat"
        elif name in MEDIASTINUM:
            site = {"trachea": "Trachea", "breast": "ChestWall"}.get(name, "Chest")
        elif name == "diaphragm":
            site = "Dome"
        else:
            site = "Pelvis" if region == "pelvis" else "Abdomen"
        kg = vector([x[0] for x in stats])
        lines.append(f'    Load {{ name: "{name}", site: Site::{site}, kg: {kg}, front: {number(p)}, up: {number(z)} }},')
    return "\n".join(lines + ["];", ""]), editable_parts(bodies, units, names)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("parts", type=Path)
    parser.add_argument("gait", type=Path)
    parser.add_argument("--audit", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    check(args.parts, ZIP)
    check(args.gait, GAIT)
    groups = partition()
    info, area, names = measurements(args.parts, groups)
    output, parts = generate(info, area, names, groups, args.gait, args.audit)
    table = HERE / "parts.tsv"
    target = HERE.parents[1] / "crates/chimera/src/voice/body/atlas.rs"
    if args.check:
        if output != target.read_text() or parts != table.read_text():
            raise SystemExit("Body constants are out of date")
    else:
        target.write_text(output)
        table.write_text(parts)
