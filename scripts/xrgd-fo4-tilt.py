#!/usr/bin/env python3
"""#6677 — how a tilted FO4 corpse placement composes with its XRGD pose.

A third of the posed FO4 human / ghoul corpses carry a large X or Y rotation on
the reference itself. Composed like any other reference
(`REFR_ROTATION_MODE_SHIP`) they are not lying bodies. This ranks every way of
composing the placement rotation with the pose against the corpses that need no
composition at all.

Reference: the corpses with |X| and |Y| under 0.25 rad. Their pose is lying in
the skeleton's own frame, so two measures of "lying" can be read off them with
no placement rotation involved: the vertical extent of the posed bodies, and the
depth of the lowest body under the centre of mass. The tilted corpses are then
posed under each candidate (6 axis orders x intrinsic/extrinsic x either sign x
either inverse = 48) and each candidate scores the two-sample Kolmogorov-Smirnov
distance of both measures from the reference; lower is better. A yaw about the
vertical changes neither measure, so the ranking fixes where the heading sits and
how the tilt is ordered, and cannot check the heading itself.

Measured 2026-12-22 on the vanilla Fallout4.esm (see `corpse_placement_rotation`
in `byroredux/src/ragdoll_pose.rs`): the winner is `Rz(-rz) Rx(-rx) Ry(-ry)` in
Z-up on both rigs, found as four spellings of one matrix. The ghoul fit is exact;
the human one is looser (the cause is not known).

  FeralGhoulRace  303 corpses (148 untilted, 155 tilted)
    winner       KS sum 0.15   tilted median extent 18.0 (untilted 18.0)
    runner-up    KS sum 0.56
    shipped      KS sum 1.21   rank 30 of 48   no rotation at all: 1.39
  HumanRace       656 corpses (361 untilted, 295 tilted)
    winner       KS sum 0.27   tilted median extent 32.0 (untilted 25.4)
    runner-up    KS sum 0.52
    shipped      KS sum 1.12   rank 26 of 48   no rotation at all: 1.28

Inputs (all produced by tools in this repo; the same ones `xrgd-fo4-analysis.py` takes):
  poses.jsonl   cargo run -p byroredux-plugin --example xrgd_dump -- Fallout4.esm
  skel.jsonl    cargo run -p byroredux-nif --example skeleton_tree_dump -- skeleton.nif
  ragdoll.txt   cargo run -p byroredux-nif --example ragdoll_dump -- skeleton.nif
  (skeleton.nif: meshes\\actors\\feralghoul\\characterassets\\skeleton.nif, or
   meshes\\actors\\character\\characterassets\\skeleton.nif for the human)

Usage: xrgd-fo4-tilt.py <poses.jsonl> <skel.jsonl> <ragdoll.txt> <race>
"""
import collections
import itertools
import json
import re
import sys

import numpy as np
from scipy.spatial.transform import Rotation as R
from scipy.stats import ks_2samp

POSES, SKEL, RAGDOLL, RACE = sys.argv[1:5]
TILT_BOUND = 0.25  # rad: the envelope fo4-ragdoll.sh gated before #6677

bodies = []  # (bone_id, bone name) in body (blob) order
for line in open(RAGDOLL):
    m = re.match(r'#(\d+) "([^"]+)" bone_id=Some\((\d+)\)', line)
    if m:
        bodies.append((int(m.group(3)), m.group(2)))
tree, order = {}, []
for line in open(SKEL):
    d = json.loads(line)
    tree[d['name']] = d
    order.append(d['name'])

rows = [json.loads(l) for l in open(POSES)]
dead = [r for r in rows if r['dead'] and r['race'] == RACE and len(r['entries']) >= len(bodies)]


def mapping(ids):
    claimed, out = set(), []
    for i in ids:
        for b, (bid, _) in enumerate(bodies):
            if bid == i and b not in claimed:
                claimed.add(b)
                out.append(b)
                break
    return out


def ids_of(r):
    return tuple(int(e[0]) for e in r['entries'][:len(bodies)])


order_ids = collections.Counter(ids_of(r) for r in dead).most_common(1)[0][0]
dead = [r for r in dead if ids_of(r) == order_ids]
bone_of_entry = [bodies[b][1] for b in mapping(order_ids)]
ragdoll_bones = set(bone_of_entry)


def forward(entries):
    """Body positions and the COM's rotation in the skeleton's own frame (Z-up),
    entries as intrinsic XYZ with negated angles (the XRGD convention)."""
    rot, pos, override = {}, {}, {}
    for k, e in enumerate(entries[:len(bodies)]):
        override[bone_of_entry[k]] = R.from_euler('XYZ', -np.array(e[4:7])).as_matrix()
    for name in order:
        d = tree[name]
        t, r = np.array(d['t']), np.array(d['r'])
        if name in override:
            r = override[name]
        if name == bone_of_entry[0]:
            t = np.zeros(3)  # the COM sits at the placement
        p = d['parent']
        if p in rot:
            pos[name], rot[name] = pos[p] + rot[p] @ t, rot[p] @ r
        else:
            pos[name], rot[name] = t, r
    return np.array([pos[b] for b in ragdoll_bones])


corpses = [(max(abs(r['rot'][0]), abs(r['rot'][1])), r, forward(r['entries'])) for r in dead]
untilted = [c for c in corpses if c[0] < TILT_BOUND]
tilted = [c for c in corpses if c[0] >= TILT_BOUND]
print(f'{len(corpses)} {RACE} corpses: {len(untilted)} untilted, {len(tilted)} tilted')


def extent(points, m=np.eye(3)):
    z = (points @ m.T)[:, 2]
    return z.max() - z.min()


def lowest(points, m=np.eye(3)):
    return (points @ m.T)[:, 2].min()


ref_extent = [extent(c[2]) for c in untilted]
ref_lowest = [lowest(c[2]) for c in untilted]
print(f'untilted reference: extent median {np.median(ref_extent):.1f}, '
      f'lowest body under the COM median {np.median(ref_lowest):.1f}')


def compositions():
    for seq in map(''.join, itertools.permutations('xyz')):
        for intrinsic in (False, True):
            for sign in (1, -1):
                for inverse in (False, True):
                    def make(rot, seq=seq, intrinsic=intrinsic, sign=sign, inverse=inverse):
                        angles = [(sign * np.array(rot))['xyz'.index(a)] for a in seq]
                        m = R.from_euler(seq.upper() if intrinsic else seq, angles).as_matrix()
                        return m.T if inverse else m
                    yield (seq, intrinsic, sign, inverse), make


def score(make):
    ext = [extent(c[2], make(c[1]['rot'])) for c in tilted]
    low = [lowest(c[2], make(c[1]['rot'])) for c in tilted]
    ks_e = ks_2samp(ext, ref_extent).statistic
    ks_l = ks_2samp(low, ref_lowest).statistic
    return ks_e + ks_l, ks_e, ks_l, np.median(ext), np.median(low)


results = sorted((score(make), key) for key, make in compositions())
print('\nKS sum  extent  lowest   median extent / lowest   composition (seq, intrinsic, sign, inverse)')
for (total, ks_e, ks_l, med_e, med_l), key in results[:6]:
    print(f'  {total:.2f}   {ks_e:.2f}    {ks_l:.2f}    {med_e:6.1f} / {med_l:6.1f}      {key}')
# The shipped mode (`REFR_ROTATION_MODE_SHIP`): Z-up Rx(-rx) Ry(-ry) Rz(-rz) = intrinsic XYZ, negated.
ship = ('xyz', True, -1, False)
for rank, (value, key) in enumerate(results, 1):
    if key == ship:
        print(f'\nshipped composition: rank {rank} of {len(results)}, KS sum {value[0]:.2f}, '
              f'median extent {value[3]:.1f}')
none = ks_2samp([extent(c[2]) for c in tilted], ref_extent).statistic + \
    ks_2samp([lowest(c[2]) for c in tilted], ref_lowest).statistic
print(f'no placement rotation at all: KS sum {none:.2f}')
