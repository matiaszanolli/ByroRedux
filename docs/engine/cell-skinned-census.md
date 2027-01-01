# Cell-placed skinned content — census

**Status**: MEASURED (2026-12-05; physics class corrected 2026-12-14). Phase 0 of the
[Cell-Placed Skinned Statics PRD](../prd/cell-skinned-statics.md) (CSS-CEN-001…005, #7536).
Regenerate with:

```bash
cargo test --release -p byroredux --bin byroredux cell_loader::skinned_census_tests -- --ignored --nocapture --test-threads=1
```

The harness is [`skinned_census_tests.rs`](../../byroredux/src/cell_loader/skinned_census_tests.rs).
It walks every cell's placed references through the PKIN / SCOL expansion the cell spawn uses, leaves out
`NPC_` / `CREA` bases, and parses each placed model that names a skin instance. A reference counts once;
each PKIN / SCOL child counts once per placement of its parent.

## 1. Result

**Q5 is met.** In-scope (graph- or sequence-driven) models are placed in Oblivion, Fallout 3,
Fallout: New Vegas, Skyrim SE and Fallout 4, so Phase 1 follows. Starfield has none and is out of scope.

Each cell is *models / placements*. A model's class is the first PRD §9 rule it matches.

| Game | Graph | Sequence | Physics | Undriven | In scope |
|---|---|---|---|---|---|
| Oblivion | 0 / 0 | 7 / 243 | 167 / 2 598 | 12 / 26 | 7 / 243 |
| Fallout 3 | 0 / 0 | 24 / 334 | 31 / 477 | 0 / 0 | 24 / 334 |
| Fallout New Vegas | 0 / 0 | 11 / 56 | 32 / 381 | 3 / 7 | 11 / 56 |
| Skyrim SE | 53 / 1 082 | 79 / 3 725 | 114 / 49 152 | 0 / 0 | 132 / 4 807 |
| Fallout 4 | 95 / 1 831 | 129 / 15 016 | 29 / 4 494 | 0 / 0 | 224 / 16 847 |
| Starfield | 0 / 0 | 0 / 0 | 63 / 967 | 9 / 217 | 0 / 0 |

Fallout 76 is not measured: it has no cell loads. Every plugin listed below was installed.

**Corrected 2026-12-14 (#7739).** A Havok body on a bone node is now read off the parsed blocks. The first run took
it from the imported node, which carries no collision for the `bhkNPCollisionObject` of Fallout 4 and Starfield, and
so counted 29 Fallout 4 models (4 494 placements) and 20 Starfield models (294) as undriven. The in-scope counts and
Q5 are unchanged.

The harness reads every mesh archive in each `Data` folder, mods included, and the last one listed wins. Six row
models resolve to a mod archive: five in-scope Fallout 4 meshes (Unofficial Patch) and, in New Vegas,
`nv_slavebackpack.nif` (*New Vegas Redesigned 3*, 18.40 BU). The five Fallout 4 rows hold the patched meshes'
figures; the New Vegas row keeps the vanilla mesh's 17.36.

| Game | Run | Plugins read |
|---|---|---|
| Oblivion | 7532 placed models, 5 in no archive, 0 unparsed, 186 skinned | Oblivion.esm, DLCShiveringIsles.esp, Knights.esp, DLCBattlehornCastle.esp, DLCFrostcrag.esp, DLCHorseArmor.esp, DLCMehrunesRazor.esp, DLCOrrery.esp, DLCSpellTomes.esp, DLCThievesDen.esp, DLCVileLair.esp |
| Fallout 3 | 9408 placed models, 4 in no archive, 0 unparsed, 55 skinned | Fallout3.esm, Anchorage.esm, ThePitt.esm, BrokenSteel.esm, PointLookout.esm, Zeta.esm |
| Fallout New Vegas | 9577 placed models, 2 in no archive, 0 unparsed, 46 skinned | FalloutNV.esm, DeadMoney.esm, HonestHearts.esm, OldWorldBlues.esm, LonesomeRoad.esm, GunRunnersArsenal.esm, CaravanPack.esm, ClassicPack.esm, MercenaryPack.esm, TribalPack.esm |
| Skyrim SE | 10186 placed models, 9 in no archive, 0 unparsed, 246 skinned | Skyrim.esm, Update.esm, Dawnguard.esm, HearthFires.esm, Dragonborn.esm |
| Fallout 4 | 21081 placed models, 7 in no archive, 0 unparsed, 253 skinned | Fallout4.esm, DLCRobot.esm, DLCworkshop01.esm, DLCCoast.esm, DLCworkshop02.esm, DLCworkshop03.esm, DLCNukaWorld.esm |
| Starfield | 20395 placed models, 47 in no archive, 0 unparsed, 72 skinned | Starfield.esm |

## 2. What Phase 1 meets

In-scope models only.

| Game | Node tree accepted | Declined | Plays from spawn | Only on `PlayGroup` | Graph only | Rest differs from bind by ≥ 1e-3 BU | Over the bone ceiling |
|---|---|---|---|---|---|---|---|
| Oblivion | 6 | 1 root-transform | 3 | 4 | 0 | 5 | 0 |
| Fallout 3 | 24 | 0 | 14 | 10 | 0 | 13 | 0 |
| Fallout New Vegas | 11 | 0 | 11 | 0 | 0 | 7 | 0 |
| Skyrim SE | 132 | 0 | 88 | 33 | 11 | 81 | 0 |
| Fallout 4 | 224 | 0 | 34 | 174 | 16 | 87 (+1 with an unresolved bone) | 0 |

The rest-vs-bind column is large for much of the flag and banner content, and it is real file data, not a
measurement error. On `clutter\banners\genericbannerred01.nif` every bone gives the same matrix: the mesh's
rigid placement turned 23.6° about the engine's Z, a horizontal axis, so the cloth tilts in its vertical
plane. That is the rotation `Banner1_Root` carries and the flat spawn never applies to the mesh. On
`clutter\flags\nv_ncr_flag.nif` the bones differ from each other: the authored node pose is mid-wave. Under
Q6 these models change at rest when bound.

### 2.1 Phase 1 binding sweep

The same run puts every in-scope model through the spawn's own decision (`skinned_placement`), spawns
its node tree into a scratch world and binds every skin through `attach_nif_skin_binding` (PRD §7.2
item 8). "Rest checked" counts the bound models whose §2 rest-vs-bind is below 1e-3 BU; each of them
draws within 1e-3 BU of its rigid spawn off the spawned node entities (CSS-REST-001).

| Game | In scope | Bound | Rest checked | Rigid fallbacks |
|---|---|---|---|---|
| Oblivion | 7 | 6 | 1 | `clawstandcontainer.nif` node-tree-declined root-transform |
| Fallout 3 | 24 | 24 | 11 | none |
| Fallout New Vegas | 11 | 11 | 4 | none |
| Skyrim SE | 132 | 132 | 51 | none |
| Fallout 4 | 224 | 223 | 136 | `animatronicnukaspacewoman.nif` unresolved-bone `Belly_skin` |

### 2.2 Phase 2 channel and motion results (#7742)

**Channels (CSS-ANIM-001).** Over all 396 bound models, no channel of any clip in the model targets a
bone, or a bone's ancestor, without an entity. Channels do target other nodes the node tree does not
spawn, because no skin depends on them (on the Oblivion spectators the finger and toe nodes; particle
emitter nodes elsewhere). Those have no entity and do not play:

| Game | Oblivion | Fallout 3 | Fallout NV | Skyrim SE | Fallout 4 | Starfield |
|---|---|---|---|---|---|---|
| Non-bone targets without an entity | 70 | 23 | 0 | 310 | 1 230 | 0 |
| Models that have one | 3 | 3 | 0 | 15 | 33 | 0 |

`skin.coverage` counts the same for the resident placements (`cell_channel_targets`), and `skin.dump`
for one placement.

**Motion (CSS-ANIM-002).** The `*_sequence_reference_moves` real-data tests run each §3 sequence
reference through the spawn's binding and clip choice and the engine's animation system. A skinned
vertex moves on all five. `docs/smoke-tests/cell-skinned-statics.sh` checks the same live from the
bone palette. Two things a live check has to allow for:

- The Fallout 4 duffel bag plays one 1.07 s clamped clip that ends on its rest pose, so it is over
  before a held frame can be queried. The gate rewinds that placement's own player and slows it.
- In `dlc05bridge`, some telepad placements hold the last frame of their one-shot `Left` / `Right`
  sequence (1.63 s) instead of the looping `SpecialIdle` they start with. The others keep looping.

**Graph references (CSS-ANIM-003).** Both rest in their start state. `Trigger01` moves the Skyrim SE
tentacle trap, and `furnitureIdleFlavor1Slave` moves the Fallout 4 armour workbench.

## 3. Reference models (CSS-CEN-005)

| Game | Class | Model | Cell | Plays from spawn |
|---|---|---|---|---|
| Oblivion | sequence | `architecture\arena\arenaspectatorm01.nif` | arenamatchcell | yes |
| Fallout 3 | sequence | `dlc05\dungeons\mz\misc\dlc05mztelepad01.nif` | dlc05bridge | yes |
| Fallout New Vegas | sequence | `clutter\flags\nv_ncr_flag_s.nif` | thestripworldnew 0,-2 | yes |
| Skyrim SE | sequence | `clutter\banners\genericbannerred01.nif` | abandonedprison01 | yes |
| Skyrim SE | graph | `dlc02\traps\apotentacletrap\apotentacletrap01.nif` | dlc2apocryphaworld 10,4 | yes |
| Fallout 4 | sequence | `setdressing\dufflebag\dufflebag.nif` | arcjetsystems01 | yes |
| Fallout 4 | graph | `furniture\workstations\workbencharmor\workstationarmorb01.nif` | arcjetsystems01 | yes |

With Fallout 4 bodies counted (§1), the harness's own sequence pick there is now
`dlc03\effects\fxambwaterfish01.nif`, because it prefers a model without a physics body and the duffel bag has one.
The duffel bag stays the reference that the tests and the smoke gate use.

## 4. Findings against the PRD's premises

- **Which content is affected.** Not only banners and hanging statics. Skyrim SE's in-scope placements are
  mostly `MSTT`, `FLOR` and `ACTI`; Fallout 4's are mostly containers (desks, ammo boxes, toolboxes) whose
  open animation moves a bone; the older games add flags, arena spectators and a few ground items.
- **`BSClothExtraData` is not only Fallout 4 / 76.** nif.xml lists those versions, but 43 of the 63 Starfield
  physics-class models carry the block. No placed skinned Fallout 4 model carries it.
- **Skyrim's physics-class content is Havok bodies on bone nodes**, not cloth data: 114 models, 49 152 placements.
- **Fallout 4 and Starfield have such bodies too** (#7737): 29 Fallout 4 models (skeletons, hanging chains, swings and
  the like) and 20 Starfield models are physics-driven by them, and 48 of Fallout 4's graph- and sequence-driven models
  carry bodies beside their driver.
- **Starfield caveat.** The sequence rule matches channels to bone nodes by name. Starfield models with
  absent bone names (#3549) or animation outside the NIF would not show as sequence-driven.

## 5. How the source engine moves the bones

| Question | Answer |
|---|---|
| Sequence-driven | NIF sequences are played by name on the reference: `PlayGroup` (TES4 CS / GECK wiki, *PlayGroup*) and `PlayGamebryoAnimation`, "a legacy nif file based animation" (CK wiki, *PlayGamebryoAnimation - ObjectReference*). Some movable statics play one continuous animation (GECK wiki, *Movable Static*) |
| Graph-driven | `PlayAnimation` sends a named event to the object's animation graph (CK wiki, *PlayAnimation - ObjectReference*) |
| Physics-driven, Havok bodies | Movable statics are subject to Havok physics (GECK wiki, *Movable Static*). A placed model's dynamic bodies drive its bone nodes through the collision objects' world-data update: `bhkCollisionObject::UpdateWorldData` copies a non-keyframed body's transform into its node, and a keyframed body's node transform into its body ([§5.2](#52-what-the-sources-do-say-7737-7738), #7737) |
| Physics-driven, `BSClothExtraData` | The payload is a Havok Cloth packfile ([§5.2](#52-what-the-sources-do-say-7737-7738), #7738). A community tool's documentation describes a particle simulation whose result poses the cloth bones ([§5.3](#53-public-documentation-on-havok-cloth-7738)). **Gap declared** (#7738 closed): how the solver steps it, and the payload's member layout |
| Undriven skin (§6 row 1) | **Open** (#7739): no source read here says whether the source engine skins it. On the few models whose rest differs from bind, the two answers draw differently: [§5.4](#54-undriven-skins-7739) |
| Rest differs from bind (§6 row 4) | The node pose (#7740), inferred from the files, not observed in the original game: see below |

### 5.1 Rest pose against bind pose (#7740)

Three facts about the Skyrim reference banner, from the game files:

- Its looping `SpecialIdle` waves the cloth by keying six bone nodes, so whatever draws the wave reads the
  node transforms. `Banner1_Root`, above them, is keyed by nothing and keeps its 23.6°.
- Through the node pose the cloth hangs: 4–6° off vertical over the whole sequence. At the bind pose it
  sticks out at more than 20°, with no wind to hold it there.
- No placement compensates: 329 of the 348 in `Skyrim.esm` carry no pitch or roll.

The inference is that the source engine draws the node pose, which is what Q6 chose. The pin is
`skyrim_se_red_banner_hangs_only_through_its_node_pose` in the harness above.

For a model whose sequence waits for `PlayGroup` (or a graph event), the same answer is an extrapolation:
it assumes a skinned mesh is drawn from its node transforms before anything has animated them too. No
original-game capture of such a model has been taken.

### 5.2 What the sources do say (#7737, #7738)

**`BSClothExtraData` (#7738).** nif.xml leaves the payload one byte array. Two things say what is in it:

- nifly reads and writes it as a Havok file: `BSClothExtraData::ToHKX` / `FromHKX` (`reference/nifly/src/ExtraData.cpp`)
  save the bytes to, and load them from, an `.hkx`.
- Measured on every NIF that lists the block, in `Fallout4 - Meshes.ba2` (309), Starfield `Meshes01` (298) and
  `MeshesPatch` (191): the payload names Havok Cloth classes, and all of them carry `hclClothData`,
  `hclSimClothData`, `hclSimClothPose`, `hclSimulateOperator`, `hclMoveParticlesOperator` and
  `hclSimpleMeshBoneDeformOperator`. Fallout 4's payload is a Havok 2014.1.0 packfile (`hk_2014.1.0-r1`).
  Beside them, by file: `hclObjectSpaceSkinPNOperator` (all Fallout 4; 154 of 298 and 127 of 191 in Starfield),
  `hclBoneSpaceSkinOperator` and `hclBoneSpaceSkinPNOperator` (Starfield only, 144 of 298 and 64 of 191),
  `hclCopyVerticesOperator` (219 of 309 in Fallout 4), `hclGatherAllVerticesOperator` and
  `hclGatherSomeVerticesOperator`.

So the solver the source engine runs is Havok Cloth. Nothing in `reference/` describes it: `havok-2013` has only the
version patches of the `hcl` classes (`Common/Compat/Patches/*/hclPatches_*.cxx`), no cloth source, and the local wiki
dumps have no page on it. The class names say a simulate operator moves particles and a bone-deform operator is part of
every payload, which is a reading of the names, not a description of what it writes. [§5.3](#53-public-documentation-on-havok-cloth-7738)
has what public documentation adds.

**Havok bodies on bone nodes (#7737).** [nv-rs](https://github.com/slaterain/nv-rs) (GPL-3.0; read 2026-12-31 on
`main` at `f03e427`) is a typed translation of `FalloutNV.exe` 1.4.0.525 that keeps the Xbox PDB function names and
addresses. Its collision-object and scene-update units document the body-to-bone drive:

- `NiAVObject::UpdateWorldData` (`00a68c60`, `crates/engine-typed/src/culling/update.rs`) hands each node's
  world-data update to the node's collision object (slot +0x90).
- `bhkCollisionObject::UpdateWorldData` (`00c65890`) continues in `bhkNiCollisionObject::UpdateWorldData`
  (`00c6b670`, `crates/engine-typed/src/havok/objects.rs`). For an active collision object (flags bit 0) the base
  asks `bhkCollisionObject::QKeyframe` (`00c659a0`): true when the body has no Havok object or its motion type is 4
  (keyframed) or 5 (fixed).
- Keyframed body: `NitohkTransform` (`00c65b00`, `crates/engine-havok/src/units/bshavok/bhkcollisionobject.rs`)
  moves the Havok body to the node's world transform (fixed bodies are left in place when the world holds them).
- Any other motion type: `hktoNiTransform` (`00c65a80`, same file) reads the Havok body's rotation (`00560c20`) and
  translation (`00560bc0`), builds an `NiTransform`, and passes it to `SetTransform` (virtual +0xb8 =
  `bhkNiCollisionObject::SetTransform`, `00c6bbb0`). That writes the node's world rotation (+0x68) and translation
  (+0x8c), and its local rotation (+0x34) and translation (+0x58) when the collision-object flags carry `SET_LOCAL`
  (bit 3, 0x8). The node tree's update reads the result, and the skin deforms from those node transforms.
- Actor ragdoll bones use `bhkBlendCollisionObject` (`00c817d0`, `crates/engine-typed/src/collision/blend.rs`),
  which blends node and body by the amounts at +0x18 / +0x1c and motion mode +0x20; `bhkBlendController`
  (`crates/engine-havok/src/units/bshavok/bhkblendcontroller.rs`) blends its hierarchy and velocity gains over time.

The constraints do not write nodes directly: they hold the bodies in the Havok simulation, whose solved body
transforms the `hktoNiTransform` readback copies to the bone nodes. The shipped NIFs carry exactly these blocks on
bone nodes: Skyrim SE's skinned `clutter\books\basicbook05.nif` has `bhkCollisionObject` (flags 0x81,
ACTIVE | SYNC_ON_UPDATE) with `bhkRigidBody` and a `bhkLimitedHingeConstraint` on `Bone01` and `Bone03`; Fallout New
Vegas's `clutter\skeleton\westfathercorpse.nif` has dynamic bodies with `bhkRagdollConstraint` on `Bip01` and its
children. The engine's import already extracts these as `ImportedRagdoll`
(`crates/nif/src/import/collision/ragdoll.rs`). This agrees with nif.xml's flag names (`SYNC_ON_UPDATE`, `SET_LOCAL`)
and Gamebryo's `NiCollisionObject::UpdateWorldData` hook. The translation is of Fallout New Vegas only; Skyrim's
`bhkNPCollisionObject` and Fallout 4's shared `bhkPhysicsSystem` fill the same role by structure, but those
executables were not read here. No original-game capture was taken; this closes #7737 on the source, not on a capture.

### 5.3 Public documentation on Havok Cloth (#7738)

Read on 2026-12-14.

- **Havok's own material**: the [product page](https://www.havok.com/havok-cloth/), the
  [product sheet](https://www.havok.com/wp-content/uploads/2025/03/havokcloth-productsheet.pdf) and a
  [Preview Tool walkthrough](https://www.havok.com/blog/introduction-havok-cloth-preview-tool/) (Havok 2025.1). The
  walkthrough names constraint stiffnesses, damping, drag and lift, and transitions between simulation and skinning.
  None of the three says how the solver steps or what an operator does.
- **Starfield Geometry Bridge** ([node reference](https://starfieldgeometrybridge.github.io/docs/user-manual/4-cloth-physics-nodes/),
  [guide](https://starfieldgeometrybridge.github.io/docs/user-manual/4.1-cloth-physics-guide/)), a community Blender
  add-on that writes Starfield cloth. Its authoring model:
  - a particle at each vertex of a simulation mesh, with mass, radius and friction;
  - fixed particles "copy movements from" a bone;
  - constraints: standard link (holds a link at its default length), stretch link, bone plane and local range (keeps a
    particle near its initial position);
  - capsule and tapered-capsule colliders, each following a bone, plus gravity and a per-second damping;
  - cloth bones driven by "the closest triangle from simulation".
- **[DexesTTP's notes](https://github.com/Dexesttp/physics-project/blob/master/doc/cloth_data_notes.md)** (2016) on one
  Fallout 4 clothing payload, unpacked to XML with hkxpack: gravity, damping and substeps; particle mass, radius,
  friction and a fixed list; links as two particles, a rest length and a stiffness; bend and local-range sets; substeps,
  solve iterations and constraint order on the simulate operator; vertex-particle pairs on the move-particles operator;
  triangle-bone pairs and local bone transforms on the bone-deform operator. The author marks many members as guesses or
  unknown.
- **Reimplementations, nothing taken from them.** [havok-cloth](https://github.com/Kalmarv/havok-cloth) (GPL-3.0) reads
  Sekiro and Elden Ring tagfiles, not Bethesda's data. It says its arithmetic follows the order "the games' code
  performs it" and is checked against memory captures from the running games.
  [HkxSimSharp](https://github.com/BladesawStudios/HkxSimSharp) (AGPL-3.0) does not say how its behaviour was obtained
  or which Havok versions it matches. Both licences keep their code out of this MIT repository.

**What this answers.** The add-on's account says what moves what: particles on a simplified mesh are simulated under
constraints and collisions, fixed particles follow bones, and the cloth bones are posed from that mesh. DexesTTP's
member list holds matching data. Both are about clothing or hair, not a placed static like the 43 Starfield models.

**Still undescribed:** how the solver integrates, iterates and applies each constraint type in the Fallout 4 and
Starfield versions, and the payload's member layout as a whole. The owner closed #7738 on 2026-12-15 with this gap declared,
and these models stay rigid (CSS-NG-001).

### 5.4 Undriven skins (#7739)

**No source read here says whether the source engine skins a placed model that nothing drives.** On 2026-12-14: the
local wiki dumps (UESP, CS, GECK, geckwiki, CK, FO4 CK) have nothing on skinned placed objects; nif.xml describes the
skin blocks' fields, not what a renderer does with them; public searches turned up NIF-authoring notes and modding
threads, none about an undriven placement. #7739 stays open.

**What is left to compare.** A comparison needs an undriven model whose rest differs from its bind pose by enough to
see (§7 rows with 1e-3 BU or more):

| Game | Model | Placed as | Rest vs bind, BU | Use |
|---|---|---|---|---|
| Fallout New Vegas | `armor\nv_slavebackpack\nv_slavebackpack.nif` | `ARMO`, 2 | 17.36 | **The candidate** |
| Fallout New Vegas | `weapons\hand2hand\boxinggoldlt.nif` | `WEAP`, 1 | 0.40 | Too small; the record also names a world model (`MOD4`) |
| Oblivion | `armor\iron\{f,m}\cuirass.nif` | `STAT`, 1 each, test cell `TestToddCrazy` | 0.74, 0.25 | Too small (1 cm at most) |
| Starfield | gas extractor, boring machine, elevator platform, driller | `MSTT`, `STAT`, `CONT` | 91.96, 12.93, 0.93, 0.08 | The game ships animation clips for each, so something outside the NIF may drive them (inference) |

Oblivion's `rat.nif` and `scamp.nif` rows read `unresolved-bone` only because their bone nodes are flagged hidden,
which the import drops; with those nodes read, both match their bind pose.

**The comparison (for the owner).** The backpack's one bone, `Bip01 Spine2`, puts the mesh 17.36 BU (about 25 cm)
toward the model's -X from where the shape's own transform puts it, with no rotation. The two vanilla references
(`0013732D`, `0013732C`; The Fort, `WastelandNV` 22,11) are `ARMO` with no world model, and no source read here says
what the game draws for such a reference. `NVDLC02BackpackStatic` (`HonestHearts.esm`, FormID `xx010151`) is a `STAT`
of the same NIF, which removes that doubt (`xx` is Honest Hearts' load index). No cell places it, so spawn one; the
GECK wiki says a static may not respond to `SetPos` / `SetAngle` unless `PlaceAtMe` spawned it (*SetPos*,
*SetAngle*). Use the unmodded mesh.

1. On flat ground: `player.setangle z 0`, then `player.placeatme xx010151 1`. Select the pack in the console and note
   `getpos x` and `getpos y`; `getangle z` must read 0 (`setangle z 0` if not).
2. `player.setpos x <pack x>`, `player.setpos y <pack y - 150>`, `player.setangle z 0`. Look level in first person.

The crosshair is then on the reference's X, and the pack is 68 BU wide:

| Answer | What is seen |
|---|---|
| The game skins it (node pose) | The pack sits nearly centred: the crosshair is 55 % of its width from its left edge |
| The game does not skin it (drawn where the shape's transform puts it) | The pack sits 25 cm further right: the crosshair is 29 % from its left edge |

Anything else (nothing drawn, or the pack elsewhere) settles neither and is worth recording.

## 6. Sites the feature touches

Moved from PRD §3, at HEAD on 2026-12-05 **before Phase 1**; what Phase 1 changed is in §2.1.

| # | Site | Role | Today |
|---|---|---|---|
| 1 | `ImportedMesh.skin` | The skin as imported | Filled by the shared mesh extractors on both load paths ([NIFAL § Skinning](nifal.md)) |
| 2 | `attach_nif_skin_binding` (`byroredux/src/scene/nif_loader.rs`) | `ImportedSkin` → `SkinnedMesh` | The only production construction of a `SkinnedMesh`; private to the loose-NIF loader |
| 3 | Cell spawn shape (`cell_loader/graph_nodes.rs` module doc) | One entity per mesh under the placement root | Node entities only through `graph_nodes::spawn_nodes` |
| 4 | `graph_nodes::try_build` / `spawn_nodes` | Keeps the NiNode tree for a placement | Built only for behavior-graph NIFs; declines with `mesh-mismatch`, `no-root` or `root-transform`; spawns mesh and collision hosts only |
| 5 | Placement players (`cell_loader/spawn.rs`) | Play `embedded_clip` and the idle sequence | One player per clip source, scoped to the placement root |
| 6 | `try_spawn_morph_slot` (`cell_loader/spawn/mesh_instance.rs`) | GPU morph-target slot | Called only where a `SkinnedMesh` is attached, which the cell path never does |
| 7 | Placement proxy bounds (`cell_loader/spawn.rs`) | Bounds of the placement | Skinned submeshes contribute their bind-pose spheres |
| 8 | Cross-path geometry sharing (`mesh_instance.rs`) | Shares immutable vertex data | Skinned meshes are excluded |
| 9 | Unload (`cell_loader/unload.rs`) | Releases skin and morph slots | Already releases both for any entity holding one |

## 7. Rows

Driver lists every rule the model matches. Bones is the largest count on any of its meshes. Rest vs bind is
in BU; `unresolved-bone` means a weighted bone has no node.

### Oblivion

| Model | Base types | Placements | Driver | Bound bones | Node tree | Plays from spawn | Rest vs bind |
|---|---|---|---|---|---|---|---|
| `architecture\arena\arenaspectatorf01.nif` | STAT | 55 | sequence | 20 | accepted | yes | 48.9901 |
| `architecture\arena\arenaspectatorm01.nif` | STAT | 92 | sequence | 16 | accepted | yes | 39.9195 |
| `architecture\ships\shipwrecksail01.nif` | ACTI | 3 | physics (body) | 4 | accepted | — | 0.0000 |
| `architecture\ships\shipwrecksail02.nif` | ACTI | 2 | physics (body) | 4 | accepted | — | 0.0000 |
| `architecture\ships\shipwrecksail03.nif` | ACTI | 1 | physics (body) | 4 | accepted | — | 0.0000 |
| `armor\arenaheavyblue\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\arenaheavyyellow\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\arenalightblue\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\arenalightyellow\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\blackwatercuirass\m\blackwatercuirassm_gnd.nif` | ARMO | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\blades\m\greaves_gnd.nif` | ARMO | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\chainmail\m\cuirass_gnd.nif` | ARMO | 5 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\chainmail\m\greaves_gnd.nif` | ARMO | 6 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\champion\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\championlight\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\darkbrotherhood\hoodm_gnd.nif` | ARMO | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\darkbrotherhood\m\darkbrotherhoodm_gnd.nif` | ARMO | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\fur\m\boots_gnd.nif` | ARMO | 5 | physics (body) | 2 | accepted | — | 0.1837 |
| `armor\fur\m\cuirass_gnd.nif` | ARMO | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\fur\m\gauntlets_gnd.nif` | ARMO | 6 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\fur\m\greaves_gnd.nif` | ARMO | 4 | physics (body) | 3 | accepted | — | 0.4538 |
| `armor\fur\m\helmet_gnd.nif` | ARMO | 13 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\iron\f\cuirass.nif` | STAT | 1 | undriven | 13 | accepted | — | 0.7434 |
| `armor\iron\m\cuirass.nif` | STAT | 1 | undriven | 13 | accepted | — | 0.2530 |
| `armor\mithril\m\boots_gnd.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\mithril\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\mithril\m\greaves_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\ndknights\m\ndcuirass_gnd.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\ndpelinal\m\ndcuirass_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\saviorshide\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `armor\thief\m\boots_gnd.nif` | ARMO | 15 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\thief\m\cuirass_gnd.nif` | ARMO | 15 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\thief\m\gauntlets_gnd.nif` | ARMO | 14 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\thief\m\greaves_gnd.nif` | ARMO | 11 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\townguardan\m\cuirass_gnd.nif` | ARMO | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\townguardbra\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\townguardbru\m\cuirass_gnd.nif` | ARMO | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\townguardche\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\townguardcho\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\townguardkv\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\townguardle\m\cuirass_gnd.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\townguardsk\m\cuirass_gnd.nif` | ARMO | 5 | physics (body) | 2 | accepted | — | 0.0000 |
| `characters\_male\femalefoot.nif` | STAT | 3 | undriven | 6 | accepted | — | 0.0000 |
| `characters\_male\femalelowerbody.nif` | STAT | 3 | undriven | 8 | accepted | — | 0.0000 |
| `characters\_male\femaleupperbody.nif` | STAT | 3 | undriven | 13 | accepted | — | 0.0000 |
| `characters\_male\foot.nif` | STAT | 3 | undriven | 6 | accepted | — | 0.0000 |
| `characters\_male\lowerbody.nif` | STAT | 3 | undriven | 6 | accepted | — | 0.0000 |
| `characters\_male\upperbody.nif` | STAT | 3 | undriven | 13 | accepted | — | 0.0000 |
| `characters\argonian\tail.nif` | STAT | 2 | undriven | 9 | accepted | — | 0.0000 |
| `characters\khajiit\khajiittail.nif` | STAT | 2 | undriven | 9 | accepted | — | 0.0000 |
| `clothes\amulet\adventurersamulet_gnd.nif` | CLOT | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletarnoras_gnd.nif` | CLOT | 3 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletarnorasfake_gnd.nif` | CLOT | 3 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletbronze_gnd.nif` | CLOT | 12 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletbronzejeweled_gnd.nif` | CLOT | 9 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletcopper_gnd.nif` | CLOT | 7 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletcopperjeweled_gnd.nif` | CLOT | 7 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletgold_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletgoldjeweled_gnd.nif` | CLOT | 5 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amulethenantierdreamworld_gnd.nif` | CLOT | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletjade_gnd.nif` | CLOT | 8 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletjadejeweled_gnd.nif` | CLOT | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletjeweled_gnd.nif` | CLOT | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletjewelednojewel_gnd.nif` | CLOT | 8 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletnecromancer_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletofkings_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletsilver_gnd.nif` | CLOT | 8 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletsilverjeweled_gnd.nif` | CLOT | 6 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\amuletspelldrinker_gnd.nif` | CLOT | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\madstoneamulet_gnd.nif` | CLOT | 5 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\amulet\thornblademedallion_gnd.nif` | CLOT | 3 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\apostle\apostlerobe_gnd.nif` | CLOT | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\apronrythes\m\apronrythes_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\01\m\pants_gnd.nif` | CLOT | 14 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\01\m\shirt_gnd.nif` | CLOT | 12 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\02\m\pants_gnd.nif` | CLOT | 10 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\02\m\shirt_gnd.nif` | CLOT | 8 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\03\m\pants_gnd.nif` | CLOT | 13 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\03\m\shirt_gnd.nif` | CLOT | 13 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\04\m\pants_gnd.nif` | CLOT | 9 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\04\m\shirt_gnd.nif` | CLOT | 9 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\05\m\pants_gnd.nif` | CLOT | 10 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\05\m\shirt_gnd.nif` | CLOT | 10 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\06\m\pants_gnd.nif` | CLOT | 9 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\06\m\shirt_gnd.nif` | CLOT | 9 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\07\m\pants_gnd.nif` | CLOT | 9 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\07\m\shirt_gnd.nif` | CLOT | 24 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\08\m\pants_gnd.nif` | CLOT | 10 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\08\m\shirt_gnd.nif` | CLOT | 10 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\09\m\shirt_gnd.nif` | CLOT | 9 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\10\m\shirt_gnd.nif` | CLOT | 8 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\11\m\shirt_gnd.nif` | CLOT | 10 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\12\m\shirt_gnd.nif` | CLOT | 9 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\13\m\shirt_gnd.nif` | CLOT | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\14\m\shirt_gnd.nif` | CLOT | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\15\m\shirt_gnd.nif` | CLOT | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\lcbeggar\m\shirt_gnd.nif` | CLOT | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\lowerclass\sedementia\m\pants_gnd.nif` | CLOT | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\sedementia\m\pantsdark_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\sedementia\m\shirt_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\sedementia\m\shirtdark_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\semanialc\m\pants_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\semanialc\m\pantsorange_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\semanialc\m\shirt_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\lowerclass\semanialc\m\shirtorange_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\middleclass\01\m\pants_gnd.nif` | CLOT | 12 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\01\m\shirt_gnd.nif` | CLOT | 13 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\02\m\pants_gnd.nif` | CLOT | 16 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\02\m\shirt_gnd.nif` | CLOT | 13 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\03\m\shirt_gnd.nif` | CLOT | 11 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\04\m\pants_gnd.nif` | CLOT | 15 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\middleclass\04\m\shirt_gnd.nif` | CLOT | 10 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\05\m\shirt_gnd.nif` | CLOT | 7 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\mcpantsadventurer\m\pants_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\mcpantshobbitbritch\m\pants_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\mcpantskungfublk\m\pants_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\mcshirtforester\m\shirt_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\mcshirthobbit\m\shirt_gnd.nif` | CLOT | 3 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\mcshirtshopkeeper\m\shirt_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\middleclass\mcshirtsneaky\m\shirt_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\middleclass\mcshirtsuspenders\m\shirt_gnd.nif` | CLOT | 5 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\monk\m\shirt_gnd.nif` | CLOT | 7 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\monkwhite\m\shirt_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\mythicdawnrobe\hood_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\mythicdawnrobe\m\mythicdawnrobem_gnd.nif` | CLOT | 6 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robekingworm\hood_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robekingworm\m\robekingwormm_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robelc01\hood_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robelc01\m\robelc01m_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robelc02\hood_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robelc02\m\robelc02m_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robelc03\hood_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robelc03\m\robelc03m_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robelcgrey\hood_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robelcgrey\m\robelcgreym_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robemage\hood_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robemage\m\robemage_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robemagearch\hood_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robemagearch\m\robemagearch_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robemcblack\hood_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robemcblack\m\robemcblack_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robenecromancer\hood_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robenecromancer\m\robenecromancerm_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robeuc01\hood_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robeuc01\m\robeuc01m_gnd.nif` | CLOT | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robeuc02\hood_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\robeuc02\m\robeuc02m_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\seorder\robe_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\sezealot\hood_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\sezealot\robe_gnd.nif` | CLOT | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\sheogorath\regalia_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\upperclass\01\m\pants_gnd.nif` | CLOT | 22 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\01\m\shirt_gnd.nif` | CLOT | 8 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\02\m\shirt_gnd.nif` | CLOT | 6 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\03\m\shirt_gnd.nif` | CLOT | 16 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\04\m\pants_gnd.nif` | CLOT | 8 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\04\m\shirt_gnd.nif` | CLOT | 6 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\05\m\shirt_gnd.nif` | CLOT | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\emperor\shirt_gnd.nif` | CLOT | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\sedementia\m\finery_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\upperclass\sedementia\m\finerypurple_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\upperclass\sedementia\m\fineryred_gnd.nif` | CLOT | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\upperclass\semania\m\finery_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\upperclass\semania\m\finerygreen_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\upperclass\semania\m\finerypurple_gnd.nif` | CLOT | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clothes\upperclass\uccountcountess\m\pants_gnd.nif` | CLOT | 2 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\uccountcountess\m\shirt_gnd.nif` | CLOT | 3 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\upperclass\ucshirthighway\m\shirt_gnd.nif` | CLOT | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\wizard\shirt_gnd.nif` | CLOT | 3 | physics (body) | 3 | accepted | — | 0.0000 |
| `creatures\endgame\battle.nif` | ACTI | 1 | sequence+physics (body) | 98 | accepted | PlayGroup | 4477.3037 |
| `creatures\endgame\entry.nif` | ACTI | 1 | sequence | 98 | accepted | PlayGroup | 770.6658 |
| `creatures\rat\rat.nif` | STAT | 1 | undriven | 67 | accepted | — | unresolved-bone |
| `creatures\scamp\scamp.nif` | STAT | 1 | undriven | 57 | accepted | — | unresolved-bone |
| `dungeons\caves\roperock01.nif` | ACTI | 15 | sequence+physics (body) | 8 | accepted | PlayGroup | 0.0000 |
| `dungeons\chargen\ropebucket01.nif` | ACTI | 16 | physics (body) | 8 | accepted | — | 0.0000 |
| `dungeons\misc\mdtapestryskinned01.nif` | STAT | 32 | physics (body) | 13 | accepted | — | 0.0000 |
| `dungeons\misc\necrotapestryskinned01.nif` | STAT | 91 | physics (body) | 13 | accepted | — | 0.0000 |
| `dungeons\misc\roothavok01.nif` | STAT | 405 | physics (body) | 20 | accepted | — | 0.0000 |
| `dungeons\misc\roothavok02.nif` | STAT | 250 | physics (body) | 17 | accepted | — | 0.0000 |
| `dungeons\misc\roothavok04.nif` | STAT | 59 | physics (body) | 6 | accepted | — | 0.0000 |
| `dungeons\misc\roothavok05.nif` | STAT | 414 | physics (body) | 6 | accepted | — | 0.0000 |
| `dungeons\misc\roothavok06.nif` | STAT | 314 | physics (body) | 4 | accepted | — | 0.0000 |
| `dungeons\misc\roothavok07.nif` | STAT | 180 | physics (body) | 5 | accepted | — | 0.0000 |
| `dungeons\misc\ropeskull01.nif` | ACTI | 66 | physics (body) | 9 | accepted | — | 0.0000 |
| `oblivion\clutter\containers\clawstandcontainer.nif` | CONT | 77 | sequence | 5 | root-transform | yes | 0.0000 |
| `oblivion\clutter\traps\oblivionclawtrap01.nif` | ACTI | 2 | sequence | 4 | accepted | PlayGroup | 351.7749 |

### Fallout 3

| Model | Base types | Placements | Driver | Bound bones | Node tree | Plays from spawn | Rest vs bind |
|---|---|---|---|---|---|---|---|
| `architecture\pentagon\crane_libertyprime01.nif` | MSTT | 1 | sequence | 2 | accepted | PlayGroup | 0.0007 |
| `armor\1950stylecasual01\m\go.nif` | ARMO | 25 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\1950stylecasual02\go.nif` | ARMO | 30 | physics (body) | 2 | accepted | — | 5.3289 |
| `armor\1950stylesuit\m\go.nif` | ARMO | 8 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\bosscribe\go.nif` | ARMO | 1 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\bosunderarmor\m\go.nif` | ARMO | 4 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\chinesecommando\go.nif` | ARMO | 3 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\colonelautumn\go.nif` | ARMO | 1 | sequence+physics (body) | 2 | accepted | yes | 5.3352 |
| `armor\combatarmor\m\go.nif` | ARMO | 12 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\enclavescientist\go.nif` | ARMO | 13 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\headgear\bosunderarmorhelmet\bosunderarmorhelmet_go.nif` | ARMO | 2 | sequence+physics (body) | 2 | accepted | yes | 0.0871 |
| `armor\leatherarmor\m\go.nif` | ARMO | 5 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\lingerie\go.nif` | ARMO,MISC,STAT | 15 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\metalarmor\m\go.nif` | ARMO | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\raiderarmor01\m\go.nif` | ARMO | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\raiderarmor02\go.nif` | ARMO | 1 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\raiderarmor04\go.nif` | ARMO | 2 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\robcojumpsuit\go.nif` | ARMO | 9 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\vaultsuit\m\go.nif` | ARMO | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\wastelandclothing01\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\wastelandclothing02\go.nif` | ARMO | 1 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\wastelandclothing03\go.nif` | ARMO | 2 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\wastelanddoctor01\gom.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\wastelandmerchant01\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\wastelandsettler01\m\go.nif` | ARMO | 2 | physics (body) | 2 | accepted | — | 0.0030 |
| `armor\wastelandsettler02\m\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\wastelandsettler03\m\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\maintenance\flatmop01.nif` | MSTT | 94 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\questitems\radscorpiongland.nif` | MISC | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\questitems\severeddeathclawclaw.nif` | MISC | 2 | physics (body) | 2 | accepted | — | 0.0001 |
| `clutter\skeleton\gorycorpseparts.nif` | MSTT | 15 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\skeleton\gorycorpseparts02.nif` | MSTT | 13 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\skeleton\westfathercorpse.nif` | ACTI | 1 | physics (body) | 25 | accepted | — | 48.2448 |
| `clutter\skeleton\westmothercorpse.nif` | ACTI,CONT | 3 | physics (body) | 25 | accepted | — | 47.2214 |
| `clutter\teddybear\teddybear01.nif` | ACTI,MISC | 182 | physics (body) | 6 | accepted | — | 0.0000 |
| `creatures\alien\alien.nif` | MSTT | 1 | physics (body) | 9 | accepted | — | 0.0000 |
| `creatures\harold\haroldanimated.nif` | TACT | 1 | sequence | 7 | accepted | PlayGroup | 113.2572 |
| `dlc03\creatures\libertyprime\dlc03libertyprimehulktorso01.nif` | MSTT | 1 | sequence | 19 | accepted | PlayGroup | 104.3637 |
| `dlc04\effects\dlc04muckbubblehole01.nif` | ACTI | 42 | sequence | 2 | accepted | PlayGroup | 6.1262 |
| `dlc04\effects\dlc04muckbubbleholelauncher01.nif` | ACTI | 23 | sequence | 2 | accepted | PlayGroup | 6.1262 |
| `dlc04\effects\dlc04slimebubble03.nif` | ACTI | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `dlc05\clutter\torturedevice\dlc05mztorturedeviceanimated.nif` | ACTI | 1 | sequence | 16 | accepted | PlayGroup | 615.3819 |
| `dlc05\dungeons\mz\misc\dlc05healarch01.nif` | ACTI | 36 | sequence | 2 | accepted | yes | 2.5058 |
| `dlc05\dungeons\mz\misc\dlc05mztelepad01.nif` | ACTI,DOOR | 76 | sequence | 2 | accepted | yes | 90.1309 |
| `dlc05\effects\dlc05alienhologramhead.nif` | MSTT,TACT | 2 | sequence | 9 | accepted | PlayGroup | 0.2264 |
| `dlcanch\armor\chinesestealtharmor\go.nif` | ARMO | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `dlcpitt\armor\pittraider1\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `dlcpitt\armor\pittraider2\go.nif` | ARMO | 1 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `dlcpitt\armor\pittraider3\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `dlcpitt\armor\pittraider4\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `dlcpitt\clutter\babycrib\dlcpittbabycribwithbabyinside.nif` | ACTI | 2 | sequence | 6 | accepted | PlayGroup | 66.8851 |
| `dlcpitt\clutter\babycrib\dlcpittdirtybabycribwithbabyinside.nif` | ACTI | 2 | sequence | 6 | accepted | PlayGroup | 66.8851 |
| `effects\fxharoldheart01.nif` | ACTI | 1 | sequence | 8 | accepted | PlayGroup | 1.9192 |
| `gore\goreintestine01.nif` | MSTT,STAT | 29 | physics (body) | 5 | accepted | — | 0.0000 |
| `weapons\hand2hand\deathclawbeltgo.nif` | MISC | 119 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |

### Fallout New Vegas

| Model | Base types | Placements | Driver | Bound bones | Node tree | Plays from spawn | Rest vs bind |
|---|---|---|---|---|---|---|---|
| `armor\1950stylecasual01\m\go.nif` | ARMO | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\1950stylecasual02\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 5.3289 |
| `armor\1950stylesuit\m\go.nif` | ARMO | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\1950stylesuit\m\nv_outfit_benny_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\bosunderarmor\m\go.nif` | ARMO | 3 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\centurion\centuriongo.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\chargen\surgicalmask.nif` | ARMO | 4 | undriven | 1 | accepted | — | 0.0000 |
| `armor\combatarmor\m\go.nif` | ARMO | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\combatranger\combatranger_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\enclavescientist\go.nif` | ARMO | 4 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\headgear\bosunderarmorhelmet\bosunderarmorhelmet_go.nif` | ARMO | 1 | sequence+physics (body) | 2 | accepted | yes | 0.0871 |
| `armor\jailhouserocker\jailrocker_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\kings\kings_outfit_go.nif` | ARMO | 32 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\leatherarmor\m\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\legion\legiongo.nif` | ARMO | 5 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\lingerie\go.nif` | ARMO | 12 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\lucassimms\m\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\metalarmor\m\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\nv_slavebackpack\nv_slavebackpack.nif` | ARMO | 2 | undriven | 1 | accepted | — | 17.3619 |
| `armor\rangerarmor\m\nv_ranger_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\robcojumpsuit\go.nif` | ARMO | 1 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\spacesuit\spacesuit_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\troupers\armornvncrtrooper_go.nif` | ARMO | 2 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\vaultsuit\m\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `armor\wastelandclothing03\go.nif` | ARMO | 1 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `armor\wastelandsettler01\m\go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0030 |
| `clutter\flags\nv_foa_flag.nif` | STAT | 3 | sequence | 10 | accepted | yes | 235.5833 |
| `clutter\flags\nv_ncr_flag.nif` | STAT | 9 | sequence | 10 | accepted | yes | 235.5833 |
| `clutter\flags\nv_ncr_flag_s.nif` | STAT | 9 | sequence | 10 | accepted | yes | 198.9861 |
| `clutter\flags\nv_ncr_flag_s_flipped.nif` | STAT | 1 | sequence | 10 | accepted | yes | 198.9861 |
| `clutter\flags\nv_nevadaflag.nif` | STAT | 1 | sequence | 10 | accepted | yes | 231.7276 |
| `clutter\maintenance\flatmop01.nif` | MSTT | 96 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\skeleton\gorycorpseparts.nif` | MSTT | 11 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\skeleton\gorycorpseparts02.nif` | MSTT | 14 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\teddybear\teddybear01.nif` | MISC | 122 | physics (body) | 6 | accepted | — | 0.0000 |
| `gore\goreintestine01.nif` | MSTT,STAT | 46 | physics (body) | 5 | accepted | — | 0.0000 |
| `nvdlc01\armor\sierramadresecurity\nvdlc01sierramadrearmorgo.nif` | ARMO | 3 | physics (body) | 2 | accepted | — | 0.0000 |
| `nvdlc01\armor\stealthsuit\nvdlc01stealthsuit_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `nvdlc02\armor\desertrangerarmor\nvdlc02rangeroutfit_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `nvdlc03\armor\nvdlc03lobotmites\nvdlc03lobojumpsuit_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `nvdlc03\armor\nvdlc03patientgown\nvdlc03patientgown_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `nvdlc03\armor\nvdlc03scientistscrubs\nvdlc02scientistscrubs_go.nif` | ARMO | 6 | physics (body) | 2 | accepted | — | 0.0000 |
| `nvdlc03\armor\nvdlc03underarmor\nvdlc03underarmor_go.nif` | ARMO | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `nvdlc04\dungeons\utemple\nvdlc04udomeflag.nif` | STAT | 1 | sequence | 12 | accepted | yes | 88.9095 |
| `weapons\hand2hand\boxinggoldlt.nif` | WEAP | 1 | undriven | 3 | accepted | — | 0.4017 |
| `weapons\hand2hand\deathclawbeltgo.nif` | MISC | 26 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |

### Skyrim SE

| Model | Base types | Placements | Driver | Bound bones | Node tree | Plays from spawn | Rest vs bind |
|---|---|---|---|---|---|---|---|
| `_byoh\clutter\food\floursack01.nif` | ALCH | 15 | physics (body) | 2 | accepted | — | 0.0000 |
| `_byoh\clutter\house crafting\soil01.nif` | ACTI | 87 | graph+sequence | 2 | accepted | PlayGroup | 14.0000 |
| `actors\dlc02\spider_poison\characterassets\expspiderfiredead.nif` | ACTI | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `actors\dlc02\spider_poison\characterassets\expspiderfrostdead.nif` | ACTI | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `actors\dlc02\spider_poison\characterassets\expspiderpoisondead.nif` | ACTI | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `actors\dlc02\spider_poison\characterassets\expspidersackfire.nif` | ACTI | 26 | sequence | 2 | accepted | yes | 1.7336 |
| `actors\dlc02\spider_poison\characterassets\expspidersackfrost.nif` | ACTI | 6 | sequence | 2 | accepted | yes | 1.1862 |
| `actors\dlc02\spider_poison\characterassets\expspidersackpoison.nif` | ACTI | 2 | sequence | 2 | accepted | yes | 1.1055 |
| `actors\dlc02\spider_poison\characterassets\expspidersackshock.nif` | ACTI | 2 | sequence | 2 | accepted | yes | 0.7881 |
| `actors\dlc02\spider_poison\characterassets\expspidershockdead.nif` | ACTI | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `actors\horse\horsehide.nif` | MISC | 12 | physics (body) | 3 | accepted | — | 0.0008 |
| `architecture\sovengarde\sovngardeinterior\sovdrapery01.nif` | STAT | 4 | sequence | 2 | accepted | yes | 0.0000 |
| `architecture\whiterun\wrclutter\citybannerwhiterun01inside.nif` | MSTT | 24 | sequence | 7 | accepted | yes | 99.2002 |
| `architecture\whiterun\wrclutter\citybannerwhiterun01insidetall.nif` | MSTT | 33 | sequence | 5 | accepted | yes | 220.8312 |
| `architecture\whiterun\wrclutter\citybannerwhiterun02inside.nif` | MSTT | 2 | sequence | 7 | accepted | yes | 99.2002 |
| `architecture\whiterun\wrclutter\wrjovaskrbanner02.nif` | STAT | 6 | graph+sequence | 3 | accepted | PlayGroup | 0.0000 |
| `architecture\whiterun\wrdrawbridge01.nif` | ACTI | 2 | sequence | 4 | accepted | PlayGroup | 37.4823 |
| `architecture\windhelm\wholdflag01blue.nif` | MSTT | 13 | sequence | 7 | accepted | yes | 99.2002 |
| `architecture\windhelm\wholdflag02orange.nif` | MSTT | 10 | sequence | 7 | accepted | yes | 99.2002 |
| `architecture\windhelm\wholdflag03green.nif` | MSTT | 10 | sequence | 7 | accepted | yes | 96.4973 |
| `architecture\windhelm\wholdflag04yellow.nif` | MSTT | 8 | sequence | 7 | accepted | yes | 99.2002 |
| `architecture\windhelm\wholdflag05red.nif` | MSTT | 12 | sequence | 7 | accepted | yes | 96.4973 |
| `architecture\windhelm\whstormcloaksfancybanner01.nif` | MSTT | 30 | sequence | 7 | accepted | yes | 99.2002 |
| `architecture\windhelm\whstormcloaksfancybannertrim01.nif` | MSTT | 36 | sequence | 7 | accepted | yes | 99.2002 |
| `armor\amuletsandrings\ancientnord\ancientnordamuletgo.nif` | ARMO | 3 | physics (body) | 3 | accepted | — | 0.0005 |
| `armor\amuletsandrings\arkay\arkayamuletgo.nif` | ARMO | 2 | physics (body) | 3 | accepted | — | 0.0005 |
| `armor\amuletsandrings\julianos\julianosamuletgo.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0005 |
| `armor\amuletsandrings\kynareth\kynarethamuletgo.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0004 |
| `armor\amuletsandrings\mara\maraamuletgo.nif` | ARMO | 2 | physics (body) | 3 | accepted | — | 0.0005 |
| `armor\amuletsandrings\necromancer\necromancergo.nif` | ARMO | 1 | physics (body) | 3 | accepted | — | 0.0005 |
| `armor\amuletsandrings\talos\talosamuletgo.nif` | ARMO | 3 | physics (body) | 3 | accepted | — | 0.0005 |
| `armor\amuletsandrings\zenithar\zenitharamulet_go.nif` | ARMO | 3 | physics (body) | 3 | accepted | — | 0.0000 |
| `clothes\jester\jester_go.nif` | ARMO | 2 | physics (body) | 3 | accepted | — | 0.3503 |
| `clutter\banners\genericbannerred01.nif` | MSTT | 513 | sequence | 7 | accepted | yes | 83.5069 |
| `clutter\banners\genericbannerred02.nif` | MSTT | 63 | sequence | 7 | accepted | yes | 80.3043 |
| `clutter\banners\genericbannerred03.nif` | MSTT | 56 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\banners\genericbannerred04.nif` | MSTT | 26 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\banners\tgtq04bannerburnfx.nif` | ACTI | 2 | sequence | 7 | accepted | yes | 0.0000 |
| `clutter\blackpool\blackpoolsecretdoor\nocturnalssecretdoor01.nif` | ACTI | 1 | graph+sequence | 2 | accepted | PlayGroup | 63.9205 |
| `clutter\blackreach\blackreachgiantmushanim01.nif` | MSTT | 42 | sequence+physics (body) | 2 | accepted | yes | 0.0001 |
| `clutter\blackreach\blackreachgiantmushanim02.nif` | MSTT | 51 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `clutter\blackreach\blackreachgiantmushanim03.nif` | MSTT | 53 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `clutter\blackreach\blackreachgiantmushanim04.nif` | MSTT | 66 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `clutter\blackreach\blackreachgiantmushanim05.nif` | MSTT | 57 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `clutter\blackreach\blackreachlargedripanim01.nif` | MSTT | 44 | sequence | 3 | accepted | yes | 0.0001 |
| `clutter\blackreach\blackreachlargedripanim02.nif` | MSTT | 48 | sequence | 3 | accepted | yes | 0.0001 |
| `clutter\blackreach\blackreachlargedripanim03.nif` | MSTT | 35 | sequence | 3 | accepted | yes | 0.0001 |
| `clutter\blacksmith\blacksmithforge01\blacksmithforge01.nif` | ACTI | 12 | graph+sequence | 4 | accepted | PlayGroup | 25.6181 |
| `clutter\blacksmith\blacksmithnovicebellows01.nif` | MISC | 40 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook01.nif` | BOOK | 348 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook03.nif` | BOOK | 526 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook03a.nif` | BOOK | 186 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook04.nif` | BOOK | 104 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook04a.nif` | BOOK | 201 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook05.nif` | BOOK | 224 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook05a.nif` | BOOK | 188 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook06.nif` | BOOK | 369 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook06a.nif` | BOOK | 111 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook07.nif` | BOOK | 213 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\basicbook07a.nif` | BOOK | 50 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\book02\character assets\book02ohgmainfinium.nif` | STAT | 1 | graph+sequence | 10 | accepted | yes | 0.3332 |
| `clutter\books\book02\character assets\dlc01dwemerbook_highpoly.nif` | STAT | 1 | graph+sequence | 10 | accepted | yes | 0.3332 |
| `clutter\books\book02\character assets\dlc01falmerbook.nif` | STAT | 1 | graph+sequence | 10 | accepted | yes | 0.3332 |
| `clutter\books\book02da01lowpoly.nif` | BOOK | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\book02da07lowpoly.nif` | BOOK | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\book02lowpoly.nif` | BOOK | 709 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\book02lowpoly02.nif` | BOOK | 631 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\book02mg03lowpoly.nif` | ACTI,BOOK | 11 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\book02ohgmalowpoly.nif` | BOOK | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\bookda02.nif` | BOOK | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\bookda16lowpoly.nif` | BOOK | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\bookskyrim.nif` | BOOK | 4 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\spelltomealterationlowpoly.nif` | BOOK | 31 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\spelltomeconjurationlowpoly.nif` | BOOK | 32 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\spelltomedestructionlowpoly.nif` | BOOK | 36 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\spelltomeillusionlowpoly.nif` | BOOK | 25 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\books\spelltomerestorationlowpoly.nif` | BOOK | 30 | physics (body) | 3 | accepted | — | 0.0000 |
| `clutter\civilwar\civilwarbannerimp01.nif` | MSTT | 145 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\civilwar\civilwarbannerimp02.nif` | MSTT | 9 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\civilwar\civilwarbannerimp03.nif` | MSTT | 17 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\civilwar\civilwarbannerimp04.nif` | MSTT | 12 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\civilwar\civilwarbannerstorm01.nif` | MSTT | 102 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\civilwar\civilwarbannerstorm02.nif` | MSTT | 3 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\civilwar\civilwarbannerstorm03.nif` | MSTT | 10 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\civilwar\civilwarbannerstorm04.nif` | MSTT | 8 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\dbhood\dbbanneranim01.nif` | MSTT | 37 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\dbhood\dbbanneranim02.nif` | MSTT | 2 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\deadanimals\deadsalmon01.nif` | FLOR | 203 | physics (body) | 4 | accepted | — | 0.0000 |
| `clutter\deadanimals\deadsalmon01nonail.nif` | FLOR | 39 | physics (body) | 4 | accepted | — | 0.0000 |
| `clutter\deadanimals\deadsalmon02.nif` | FLOR | 192 | physics (body) | 4 | accepted | — | 0.0000 |
| `clutter\deadanimals\deadsalmon02nonail.nif` | FLOR | 25 | physics (body) | 4 | accepted | — | 0.0000 |
| `clutter\deadanimals\hangingpheasant01.nif` | FLOR | 151 | sequence+physics (body) | 3 | accepted | yes | 0.0001 |
| `clutter\deadanimals\hangingpheasant02.nif` | FLOR | 185 | sequence+physics (body) | 3 | accepted | yes | 0.0000 |
| `clutter\deadanimals\hangingrabbit01.nif` | FLOR | 347 | sequence+physics (body) | 3 | accepted | yes | 0.0000 |
| `clutter\deadanimals\hangingrabbit02.nif` | FLOR | 220 | sequence+physics (body) | 3 | accepted | yes | 0.0000 |
| `clutter\deadanimals\pheasantmeat01.nif` | ALCH | 64 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\deadanimals\pheasantmeatcooked01.nif` | ALCH | 15 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\deadanimals\rabbitmeat01.nif` | ALCH | 72 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\deadanimals\rabbitmeatcooked01.nif` | ALCH | 26 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\deadsoldiers\desecratedimperial.nif` | CONT | 22 | physics (body) | 11 | accepted | — | 0.0001 |
| `clutter\deadsoldiers\desecratedstormcloak.nif` | CONT | 31 | physics (body) | 11 | accepted | — | 0.0001 |
| `clutter\dwemer\dwebanner01.nif` | MSTT | 272 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\dwemer\dwebanner02.nif` | MSTT | 49 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\dwemer\dwebanner03.nif` | MSTT | 24 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\dwemer\dwebanner04.nif` | MSTT | 9 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\mythicdawn\mythicdawnbanner01.nif` | MSTT | 6 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\mythicdawn\mythicdawnbanner02.nif` | MSTT | 4 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\mythicdawn\mythicdawnbanner03.nif` | MSTT | 3 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\nightingale\nightingalebanneranim01.nif` | STAT | 16 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\nightingale\nightingalebanneranim02.nif` | STAT | 2 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\nightingale\nightingalebanneranim03.nif` | STAT | 1 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\silvermold01.nif` | MISC | 1 | physics (body) | 2 | accepted | — | 0.0000 |
| `clutter\skuldafn\skuldafnbanneranim01.nif` | MSTT | 11 | sequence | 7 | accepted | yes | 99.2002 |
| `clutter\skuldafn\skuldafnbanneranim03.nif` | MSTT | 6 | sequence | 7 | accepted | yes | 0.0001 |
| `clutter\skuldafn\skuldafnbanneranim04.nif` | MSTT | 4 | sequence | 7 | accepted | yes | 0.0001 |
| `critters\birds\smallbird01.nif` | MSTT | 1 | graph+sequence | 5 | accepted | PlayGroup | 0.0000 |
| `critters\fish\pond fish\pondfish04.nif` | ACTI | 1 | graph+sequence | 2 | accepted | yes | 0.0000 |
| `critters\fish\pond fish\pondfish05.nif` | ACTI | 1 | graph+sequence | 2 | accepted | yes | 0.0000 |
| `dlc01\architecture\snowelfruins\dlc01sebf_column01.nif` | ACTI | 4 | graph+sequence | 13 | accepted | PlayGroup | 0.0002 |
| `dlc01\architecture\snowelfruins\dlc01sebf_columnaway.nif` | ACTI | 4 | graph+sequence | 28 | accepted | PlayGroup | 2.0894 |
| `dlc01\armor\dlc1hawkamuletgo.nif` | ARMO | 3 | physics (body) | 3 | accepted | — | 0.0000 |
| `dlc01\clutter\books\dlc01dwemerbooklowpoly.nif` | BOOK | 25 | physics (body) | 3 | accepted | — | 0.0000 |
| `dlc01\clutter\books\dlc01falmerbooklowpolyhavok.nif` | BOOK | 1 | physics (body) | 3 | accepted | — | 0.0000 |
| `dlc01\clutter\quest\vq07scaffoldbridge01-s0.nif` | ACTI | 1 | graph+sequence | 47 | accepted | PlayGroup | 1.0362 |
| `dlc01\critters\ancestormothstaticcloud.nif` | ACTI | 22 | graph+sequence | 2 | accepted | PlayGroup | 139.1429 |
| `dlc01\dungeons\castle\animated\scportal\casscportalexit01.nif` | STAT | 1 | sequence | 2 | accepted | yes | 0.0004 |
| `dlc01\effects\ambient\dlc1fxambbeamgladespot.nif` | MSTT | 1 | sequence | 2 | accepted | yes | 4746.4629 |
| `dlc01\effects\dlc1shellbug01.nif` | ACTI | 3 | sequence | 6 | accepted | yes | 16.9672 |
| `dlc01\landscape\trees\winteraspen01.nif` | TREE | 18 | physics (body) | 12 | accepted | — | 1002.3682 |
| `dlc01\landscape\trees\winteraspen02.nif` | TREE | 32 | physics (body) | 13 | accepted | — | 982.6967 |
| `dlc01\landscape\trees\winteraspen03.nif` | TREE | 44 | physics (body) | 13 | accepted | — | 0.0002 |
| `dlc01\landscape\trees\winteraspen05.nif` | TREE | 31 | physics (body) | 4 | accepted | — | 0.0001 |
| `dlc01\landscape\trees\winteraspen06.nif` | TREE | 17 | physics (body) | 4 | accepted | — | 0.0001 |
| `dlc01\plants\caveworm\cavewormlarge.nif` | ACTI | 26 | graph+sequence | 12 | accepted | yes | 1.7832 |
| `dlc01\prototype\dlc1protoswingingbridge.nif` | ACTI | 3 | graph+sequence+physics (body) | 7 | accepted | PlayGroup | 4023.5442 |
| `dlc01\traps\crossbowtraps\plaincrossbow\plaincrossbowtrap01.nif` | ACTI | 11 | graph+sequence | 10 | accepted | yes | 13.2249 |
| `dlc01\traps\planttrap\poisonplant01.nif` | ACTI | 19 | graph+sequence | 5 | accepted | PlayGroup | 268.0668 |
| `dlc01\weapons\crossbow\crossbow.nif` | WEAP | 14 | graph+sequence+physics (body) | 10 | accepted | yes | 0.0000 |
| `dlc02\architecture\ravenrock\dlc2blacksmithforge01rr.nif` | FURN | 1 | graph+sequence | 4 | accepted | PlayGroup | 0.0000 |
| `dlc02\architecture\riekling\dlc2rieklingtent01.nif` | CONT | 31 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `dlc02\clutter\dlc2blackbook01.nif` | BOOK | 15 | physics (body) | 3 | accepted | — | 0.0000 |
| `dlc02\clutter\misc\siltstrider01.nif` | MSTT | 1 | sequence | 27 | accepted | yes | 502.8180 |
| `dlc02\dungeons\apocrypha\animated\apobendingbridge01\apobendingbridge01.nif` | ACTI | 73 | graph+sequence | 8 | accepted | yes | 1067.2214 |
| `dlc02\dungeons\apocrypha\animated\apobendinghallway\apobendinghallway01.nif` | ACTI | 9 | graph+sequence | 9 | accepted | yes | 0.0009 |
| `dlc02\dungeons\apocrypha\animated\apoextendinghallway\apoextendinghallway01.nif` | ACTI | 6 | graph+sequence | 2 | accepted | yes | 1535.9999 |
| `dlc02\dungeons\apocrypha\animated\aposcryetrigger01\aposcryetrigger01.nif` | ACTI | 36 | graph+sequence | 5 | accepted | PlayGroup | 82.4322 |
| `dlc02\dungeons\apocrypha\animated\apourn\apourn01.nif` | CONT | 38 | sequence | 3 | accepted | PlayGroup | 24.2219 |
| `dlc02\dungeons\apocrypha\animated\apourn\apourn02.nif` | CONT | 10 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `dlc02\dungeons\apocrypha\animated\banners\apobanner01.nif` | MSTT | 36 | sequence | 7 | accepted | yes | 83.5069 |
| `dlc02\dungeons\apocrypha\animated\banners\apobanner02.nif` | MSTT | 40 | sequence | 7 | accepted | yes | 80.3043 |
| `dlc02\dungeons\apocrypha\animated\banners\apobanner03.nif` | MSTT | 23 | sequence | 7 | accepted | yes | 0.0001 |
| `dlc02\dungeons\apocrypha\animated\banners\apobanner04.nif` | MSTT | 2 | sequence | 7 | accepted | yes | 0.0001 |
| `dlc02\dungeons\apocrypha\animated\darkwatereye\apodarkwatereye01.nif` | MSTT | 38 | sequence | 3 | accepted | yes | 49.5085 |
| `dlc02\dungeons\apocrypha\animated\forbiddenbook02\apoforbiddenbook02.nif` | ACTI | 1 | graph+sequence | 14 | accepted | PlayGroup | 120.3419 |
| `dlc02\dungeons\apocrypha\animated\forbiddenbook\apoforbiddenbook01.nif` | ACTI | 6 | graph+sequence | 14 | accepted | PlayGroup | 120.3419 |
| `dlc02\dungeons\apocrypha\animated\hermaeusmorasface01.nif` | ACTI | 21 | graph+sequence | 3 | accepted | PlayGroup | 161.8519 |
| `dlc02\dungeons\apocrypha\animated\hermaeusmorasface02.nif` | ACTI | 28 | graph+sequence | 4 | accepted | PlayGroup | 266.3147 |
| `dlc02\dungeons\apocrypha\animated\twistingstacks\apostackstwisting01.nif` | MSTT | 87 | sequence | 3 | accepted | yes | 0.0001 |
| `dlc02\dungeons\apocrypha\clutter\dlc2apocenvtenticle01.nif` | MSTT,STAT | 62 | sequence | 6 | accepted | yes | 385.6425 |
| `dlc02\dungeons\apocrypha\clutter\dlc2apocenvtenticlesky01.nif` | MSTT | 31 | sequence | 6 | accepted | yes | 1452.4592 |
| `dlc02\effects\wordburnedintochestskin.nif` | STAT | 1 | graph | 8 | accepted | — | 68.8200 |
| `dlc02\furniture\tentacledeath\tentacledeath01.nif` | FURN | 1 | graph+sequence | 10 | accepted | yes | 378.3868 |
| `dlc02\landscape\trees\treepineforestash01.nif` | TREE | 17 | physics (body) | 19 | accepted | — | 0.0002 |
| `dlc02\landscape\trees\treepineforestash02.nif` | TREE | 37 | physics (body) | 17 | accepted | — | 601.2221 |
| `dlc02\landscape\trees\treepineforestash03.nif` | TREE | 59 | physics (body) | 11 | accepted | — | 161.0604 |
| `dlc02\landscape\trees\treepineforestash04.nif` | TREE | 52 | physics (body) | 9 | accepted | — | 1273.0320 |
| `dlc02\landscape\trees\treepineforestash05.nif` | TREE | 38 | physics (body) | 9 | accepted | — | 0.0005 |
| `dlc02\landscape\trees\treepineforestashl01.nif` | TREE | 25 | physics (body) | 19 | accepted | — | 0.0002 |
| `dlc02\landscape\trees\treepineforestashl02.nif` | TREE | 46 | physics (body) | 17 | accepted | — | 601.2221 |
| `dlc02\landscape\trees\treepineforestashl03.nif` | TREE | 59 | physics (body) | 11 | accepted | — | 161.0604 |
| `dlc02\landscape\trees\treepineforestashl04.nif` | TREE | 46 | physics (body) | 9 | accepted | — | 1273.0320 |
| `dlc02\landscape\trees\treepineforestashl05.nif` | TREE | 66 | physics (body) | 9 | accepted | — | 0.0005 |
| `dlc02\landscape\trees\treepineforestdeadashl01.nif` | TREE | 38 | physics (body) | 9 | accepted | — | 0.0002 |
| `dlc02\landscape\trees\treepineforestdeadashl02.nif` | TREE | 86 | physics (body) | 17 | accepted | — | 601.2221 |
| `dlc02\landscape\trees\treepineforestdeadashl03.nif` | TREE | 105 | physics (body) | 11 | accepted | — | 161.0604 |
| `dlc02\landscape\trees\treepineforestdeadashl04.nif` | TREE | 83 | physics (body) | 9 | accepted | — | 1273.0320 |
| `dlc02\landscape\trees\treepineforestdeadashl05.nif` | TREE | 142 | physics (body) | 9 | accepted | — | 0.0005 |
| `dlc02\plants\dlc2horker01.nif` | FLOR | 1 | physics (body) | 3 | accepted | — | 0.0001 |
| `dlc02\plants\dlc2horkermeat01.nif` | FLOR | 7 | physics (body) | 4 | accepted | — | 0.0000 |
| `dlc02\traps\apotentacletrap\apotentacletrap01.nif` | ACTI | 98 | graph+sequence | 10 | accepted | yes | 396.9381 |
| `dlc02\traps\apotentacletrap\apotentacletrap02.nif` | ACTI | 59 | graph+sequence | 10 | accepted | yes | 396.9381 |
| `dlc02\weapons\dwarven\dwarvenbowkarztev01.nif` | WEAP | 1 | graph+physics (body) | 7 | accepted | — | 0.0290 |
| `dlc02\weapons\nordic\nordicbow.nif` | WEAP | 1 | graph+physics (body) | 7 | accepted | — | 0.0358 |
| `dungeons\imperial\customfx\cg01destroyedbridge.nif` | ACTI | 1 | graph+sequence | 43 | accepted | PlayGroup | 2.2818 |
| `dungeons\imperial\customfx\impforthallcollapsefx01.nif` | MSTT | 2 | graph+sequence | 25 | accepted | PlayGroup | 3.0581 |
| `effects\deadfxsalmon01.nif` | FLOR | 2 | sequence+physics (body) | 4 | accepted | yes | 0.0000 |
| `effects\fxalduinexplosion.nif` | STAT | 1 | sequence | 19 | accepted | PlayGroup | 547.8542 |
| `effects\fxambwaterfallsalmon01.nif` | ACTI | 51 | graph+sequence | 4 | accepted | PlayGroup | 263.4087 |
| `effects\fxambwaterfallsalmon02.nif` | ACTI | 38 | graph+sequence | 4 | accepted | PlayGroup | 263.4087 |
| `effects\fxambwatersalmon01a.nif` | FLOR | 90 | sequence | 4 | accepted | yes | 102.8577 |
| `effects\fxambwatersalmon01b.nif` | FLOR | 58 | sequence | 4 | accepted | yes | 27.3166 |
| `effects\fxambwatersalmon02a.nif` | FLOR | 49 | sequence | 4 | accepted | yes | 102.8576 |
| `effects\fxambwatersalmon02b.nif` | FLOR | 41 | sequence | 4 | accepted | yes | 27.3166 |
| `effects\fxcobwebroundwall01.nif` | ACTI | 107 | graph+sequence | 2 | accepted | PlayGroup | 0.0000 |
| `effects\fxspiderwebkitdinnerhumangnd.nif` | CONT,MSTT | 96 | physics (body) | 3 | accepted | — | 0.0000 |
| `furniture\blacksmithforgemarker.nif` | FURN | 41 | graph+sequence | 4 | accepted | PlayGroup | 0.0000 |
| `furniture\blacksmithforgemarkerwr.nif` | FURN | 1 | graph+sequence | 4 | accepted | PlayGroup | 0.0000 |
| `furniture\fxspiderwebkitdoorspecial.nif` | ACTI,MSTT | 71 | graph+sequence | 2 | accepted | PlayGroup | 1.9521 |
| `landscape\rocks\cairns\rockcairnbanner01.nif` | MSTT | 112 | sequence | 7 | accepted | yes | 0.0001 |
| `landscape\rocks\cairns\rockcairnbanner02.nif` | MSTT | 37 | sequence | 7 | accepted | yes | 0.0001 |
| `landscape\trees\treeaspen01.nif` | TREE | 1114 | physics (body) | 12 | accepted | — | 1002.3682 |
| `landscape\trees\treeaspen02.nif` | TREE | 1419 | physics (body) | 13 | accepted | — | 982.6967 |
| `landscape\trees\treeaspen03.nif` | TREE | 1432 | physics (body) | 13 | accepted | — | 0.0002 |
| `landscape\trees\treeaspen05.nif` | TREE | 1874 | physics (body) | 4 | accepted | — | 0.0001 |
| `landscape\trees\treeaspen06.nif` | TREE | 1608 | physics (body) | 4 | accepted | — | 0.0001 |
| `landscape\trees\treepineforest01.nif` | TREE | 548 | physics (body) | 19 | accepted | — | 0.0002 |
| `landscape\trees\treepineforest02.nif` | TREE | 2877 | physics (body) | 17 | accepted | — | 601.2221 |
| `landscape\trees\treepineforest03.nif` | TREE | 4343 | physics (body) | 11 | accepted | — | 161.0604 |
| `landscape\trees\treepineforest04.nif` | TREE | 2385 | physics (body) | 9 | accepted | — | 1273.0320 |
| `landscape\trees\treepineforest05.nif` | TREE | 4654 | physics (body) | 9 | accepted | — | 0.0005 |
| `landscape\trees\treepineforestdead01.nif` | TREE | 4 | physics (body) | 19 | accepted | — | 0.0002 |
| `landscape\trees\treepineforestdead02.nif` | TREE | 203 | physics (body) | 17 | accepted | — | 601.2221 |
| `landscape\trees\treepineforestdead03.nif` | TREE | 158 | physics (body) | 11 | accepted | — | 161.0604 |
| `landscape\trees\treepineforestdead04.nif` | TREE | 217 | physics (body) | 9 | accepted | — | 1273.0320 |
| `landscape\trees\treepineforestdead05.nif` | TREE | 309 | physics (body) | 9 | accepted | — | 0.0005 |
| `landscape\trees\treepineforestdeadsnow01.nif` | TREE | 4 | physics (body) | 19 | accepted | — | 0.0002 |
| `landscape\trees\treepineforestdeadsnow02.nif` | TREE | 23 | physics (body) | 17 | accepted | — | 601.2221 |
| `landscape\trees\treepineforestdeadsnow03.nif` | TREE | 126 | physics (body) | 11 | accepted | — | 161.0604 |
| `landscape\trees\treepineforestdeadsnow04.nif` | TREE | 19 | physics (body) | 9 | accepted | — | 1273.0320 |
| `landscape\trees\treepineforestdeadsnow05.nif` | TREE | 121 | physics (body) | 9 | accepted | — | 0.0005 |
| `landscape\trees\treepineforestdeadsnowl01.nif` | TREE | 1 | physics (body) | 19 | accepted | — | 0.0002 |
| `landscape\trees\treepineforestdeadsnowl02.nif` | TREE | 21 | physics (body) | 17 | accepted | — | 601.2221 |
| `landscape\trees\treepineforestdeadsnowl03.nif` | TREE | 30 | physics (body) | 11 | accepted | — | 161.0604 |
| `landscape\trees\treepineforestdeadsnowl04.nif` | TREE | 9 | physics (body) | 9 | accepted | — | 1273.0320 |
| `landscape\trees\treepineforestdeadsnowl05.nif` | TREE | 21 | physics (body) | 9 | accepted | — | 0.0005 |
| `landscape\trees\treepineforestsnow01.nif` | TREE | 228 | physics (body) | 19 | accepted | — | 0.0002 |
| `landscape\trees\treepineforestsnow02.nif` | TREE | 2824 | physics (body) | 17 | accepted | — | 601.2221 |
| `landscape\trees\treepineforestsnow03.nif` | TREE | 3482 | physics (body) | 11 | accepted | — | 161.0604 |
| `landscape\trees\treepineforestsnow04.nif` | TREE | 3000 | physics (body) | 9 | accepted | — | 1273.0320 |
| `landscape\trees\treepineforestsnow05.nif` | TREE | 3685 | physics (body) | 9 | accepted | — | 0.0005 |
| `landscape\trees\treepineforestsnowl01.nif` | TREE | 106 | physics (body) | 19 | accepted | — | 0.0002 |
| `landscape\trees\treepineforestsnowl02.nif` | TREE | 1436 | physics (body) | 17 | accepted | — | 601.2221 |
| `landscape\trees\treepineforestsnowl03.nif` | TREE | 1656 | physics (body) | 11 | accepted | — | 161.0604 |
| `landscape\trees\treepineforestsnowl04.nif` | TREE | 1304 | physics (body) | 9 | accepted | — | 1273.0320 |
| `landscape\trees\treepineforestsnowl05.nif` | TREE | 1903 | physics (body) | 9 | accepted | — | 0.0005 |
| `landscape\trees\wrtempletree02root\wrtempletree02root.nif` | ACTI | 7 | graph+sequence | 17 | accepted | PlayGroup | 0.0004 |
| `water\dlc2oceanwavecurveouter.nif` | MSTT | 9 | graph+sequence | 6 | accepted | PlayGroup | 5.8118 |
| `water\dlc2oceanwavesstraight.nif` | MSTT | 9 | graph+sequence | 6 | accepted | PlayGroup | 4.4835 |
| `weapons\draugr\draugrbowskinned.nif` | WEAP | 13 | graph+physics (body) | 7 | accepted | — | 0.1768 |
| `weapons\dwarven\dwarvenbowskinned.nif` | WEAP | 5 | graph+physics (body) | 7 | accepted | — | 0.0292 |
| `weapons\elven\elvenbowskinned.nif` | WEAP | 3 | graph+physics (body) | 7 | accepted | — | 0.0000 |
| `weapons\falmer\falmerbow.nif` | WEAP | 22 | graph+physics (body) | 7 | accepted | — | 0.0000 |
| `weapons\forsworn\forswornbow.nif` | WEAP | 3 | graph+physics (body) | 7 | accepted | — | 0.0681 |
| `weapons\iron\ironbow.nif` | WEAP | 42 | graph+physics (body) | 7 | accepted | — | 0.0000 |
| `weapons\steel\steelbow.nif` | WEAP | 42 | graph+physics (body) | 7 | accepted | — | 0.0358 |
| `weapons\wooden\woodenbow.nif` | WEAP | 57 | graph+physics (body) | 7 | accepted | — | 0.0000 |

### Fallout 4

| Model | Base types | Placements | Driver | Bound bones | Node tree | Plays from spawn | Rest vs bind |
|---|---|---|---|---|---|---|---|
| `actors\dlc04\animatronic\animatronicbradburton.nif` | ACTI | 2 | graph+sequence | 92 | accepted | PlayGroup | 130.4227 |
| `actors\dlc04\animatronic\animatronicnormalman.nif` | ACTI | 5 | graph+sequence | 92 | accepted | PlayGroup | 122.1290 |
| `actors\dlc04\animatronic\animatronicnormalmanjacket.nif` | ACTI | 4 | graph+sequence | 92 | accepted | PlayGroup | 129.1078 |
| `actors\dlc04\animatronic\animatronicnormalwoman.nif` | ACTI | 1 | graph+sequence | 86 | accepted | PlayGroup | 176.4572 |
| `actors\dlc04\animatronic\animatronicnukaspacewoman.nif` | ACTI | 1 | graph+sequence | 64 | accepted | PlayGroup | unresolved-bone |
| `actors\dlc04\animatronic\animatronicoperatortrainer.nif` | ACTI | 19 | graph+sequence | 92 | accepted | PlayGroup | 33.8557 |
| `actors\dlc04\animatronic\animatronicspaceman.nif` | ACTI | 5 | graph+sequence | 92 | accepted | PlayGroup | 136.2965 |
| `actors\dlc04\animatronic\animatronicspacewoman.nif` | ACTI | 2 | graph+sequence | 86 | accepted | PlayGroup | 67.0227 |
| `actors\dlc04\animatronic\animatronicwesternwoman.nif` | ACTI | 3 | graph+sequence | 86 | accepted | PlayGroup | 172.8615 |
| `actors\dlc04\animatronic\animatronicwesternwomanhat2.nif` | ACTI | 2 | graph+sequence | 86 | accepted | PlayGroup | 172.8332 |
| `actors\dlc04\bloodworm\bloatedbrahmiluffcorpse01.nif` | MSTT | 2 | sequence | 5 | accepted | yes | 0.3919 |
| `actors\dlc04\bloodworm\bloatedbrahmiluffcorpse02.nif` | MSTT | 2 | sequence | 5 | accepted | yes | 3.0888 |
| `actors\dlc04\bloodworm\bloatedbrahmincorpse01.nif` | MSTT | 2 | sequence | 5 | accepted | yes | 0.2126 |
| `actors\dlc04\bloodworm\bloatedbrahmincorpse02.nif` | MSTT | 2 | sequence | 5 | accepted | yes | 0.4684 |
| `actors\dlc04\bloodworm\bloatedbrahmincorpse03.nif` | MSTT | 2 | sequence | 5 | accepted | yes | 3.0888 |
| `actors\libertyprime\libertyprimeheadshoot01.nif` | ACTI | 1 | graph+sequence | 2 | accepted | PlayGroup | 36.2240 |
| `animobjects\baby.nif` | ACTI,TACT | 2 | graph | 52 | accepted | — | 34.8307 |
| `architecture\airport\gantryexit01\libertyprimegantryexit01.nif` | FURN | 1 | graph+sequence | 12 | accepted | PlayGroup | 1227.4210 |
| `architecture\buildings\doors\doorgaragedeco01.nif` | DOOR | 6 | sequence | 6 | accepted | PlayGroup | 118.6667 |
| `architecture\buildings\doors\doorgaragedecoactivator01.nif` | ACTI | 14 | graph+sequence | 6 | accepted | PlayGroup | 118.6667 |
| `architecture\buildings\smalltown\bldcurtain01.nif` | STAT | 8 | sequence | 5 | accepted | yes | 14.5011 |
| `architecture\diamondcity\shackrv_ext\diamondpowercloth01.nif` | MSTT | 1 | sequence | 38 | accepted | PlayGroup | 15.8640 |
| `architecture\diamondcity\shackrv_ext\diamondpowercloth02.nif` | MSTT | 1 | sequence | 36 | accepted | PlayGroup | 0.0001 |
| `architecture\diamondcity\shackrv_ext\diamondpowercloth03.nif` | MSTT,STAT | 3 | sequence | 37 | accepted | PlayGroup | 0.0001 |
| `architecture\diamondcity\shackrv_ext\diamondpowercloth04.nif` | MSTT | 1 | sequence | 38 | accepted | PlayGroup | 0.0001 |
| `architecture\diamondcity\shackrv_ext\diamondpowercloth05.nif` | MSTT | 1 | sequence | 35 | accepted | PlayGroup | 0.0001 |
| `architecture\diamondcity\shackrv_ext\diamondpowercloth06.nif` | MSTT | 3 | sequence | 36 | accepted | PlayGroup | 0.0001 |
| `architecture\diamondcity\shackrv_ext\diamondpowercloth07.nif` | MSTT | 6 | sequence | 37 | accepted | PlayGroup | 0.0001 |
| `architecture\diamondcity\shackrv_ext\diamondredtarp01.nif` | MSTT | 9 | sequence | 59 | accepted | PlayGroup | 396.8969 |
| `architecture\diamondcity\shackrv_ext\diamondredtarp02.nif` | MSTT | 18 | sequence | 60 | accepted | PlayGroup | 225.5646 |
| `architecture\diamondcity\shackrv_ext\diamondredtarp03.nif` | MSTT | 20 | sequence | 40 | accepted | PlayGroup | 336.3031 |
| `architecture\diamondcity\shackrv_ext\diamondshackcloth01.nif` | MSTT,STAT | 4 | sequence | 52 | accepted | PlayGroup | 490.5815 |
| `architecture\diamondcity\shackrv_ext\diamondshackcloth02.nif` | MSTT,STAT | 2 | sequence | 34 | accepted | PlayGroup | 1021.8784 |
| `architecture\shacks\shackdoor01.nif` | DOOR,STAT | 74 | sequence | 2 | accepted | PlayGroup | 47.5031 |
| `architecture\ussconstitution\constitutionlifeboatplatform01\constitutionlifeboatplatform01.nif` | ACTI | 1 | graph+sequence | 4 | accepted | PlayGroup | 0.0005 |
| `critters\roach\roachfakeactor.nif` | CONT | 1 | graph+physics (body) | 34 | accepted | — | 50.6262 |
| `dlc01\setdressing\machinekit\robobrainactivator\robobrainactivator01.nif` | TACT | 1 | sequence | 3 | accepted | yes | 8.1834 |
| `dlc01\setdressing\machinekit\robobraininchair.nif` | MSTT | 21 | graph+sequence | 14 | accepted | PlayGroup | 92.0509 |
| `dlc03\effects\fxambwaterfish01.nif` | MSTT | 224 | sequence | 4 | accepted | yes | 104.7912 |
| `dlc03\effects\fxambwaterfish02.nif` | MSTT | 120 | sequence | 4 | accepted | yes | 26.6771 |
| `dlc03\setdressing\boatlift01\boatlift01.nif` | ACTI | 2 | graph+sequence | 4 | accepted | PlayGroup | 0.0005 |
| `dlc03\setdressing\mirelurkboilvat\dlc03mirelurkboilmeat01.nif` | STAT | 1 | sequence | 11 | accepted | yes | 127.0210 |
| `dlc03\setdressing\quest\fogcondensor\fogcondensor01.nif` | ACTI,FURN | 43 | graph+sequence | 3 | accepted | PlayGroup | 0.0000 |
| `dlc04\architecture\nukaworld\raiderliftcart01\raiderliftcart01.nif` | ACTI | 1 | graph+sequence | 2 | accepted | yes | 327.2569 |
| `dlc04\architecture\uforide01\uforideconsole\dlc04uforideconsole01.nif` | FURN | 2 | graph | 2 | accepted | — | 0.0000 |
| `dlc04\effects\frozenhead.nif` | TACT | 1 | sequence | 2 | accepted | yes | 15.2247 |
| `dlc04\setdressing\games\dlc04_nukacade_commie01\dlc04_nukacade_commie01.nif` | ACTI | 1 | graph+sequence+physics (body) | 1 | accepted | yes | 26.3250 |
| `dlc04\setdressing\packstuff\packmoderndomesticloungechair01.nif` | FURN | 4 | sequence | 10 | accepted | yes | 0.0000 |
| `dlc04\setdressing\raiderraiderbeacon\workshop_dlc04raiderradiobeacon01.nif` | ACTI | 1 | graph+sequence | 2 | accepted | PlayGroup | 0.0000 |
| `dlc06\interiors\vault\workshop\vltworkshopgeardoor88\vltworkshopgeardoor88.nif` | ACTI | 1 | graph+sequence | 17 | accepted | PlayGroup | 600.8815 |
| `dlc06\setdressing\vaultradiotransmitter\dlc06vaultradiotransmitter01.nif` | ACTI | 1 | graph+sequence | 3 | accepted | PlayGroup | 0.0000 |
| `effects\quest\charactergen\cg_prewartreespropwash01.nif` | STAT | 1 | sequence | 3 | accepted | yes | 2220.2588 |
| `effects\quest\charactergen\cg_prewartreespropwash02.nif` | STAT | 1 | sequence | 3 | accepted | yes | 1626.2644 |
| `effects\quest\charactergen\cgnukeshockwave.nif` | ACTI | 1 | graph+sequence | 96 | accepted | PlayGroup | 0.0006 |
| `effects\quest\charactergen\cgnuketreegroupfront01.nif` | STAT | 1 | graph+sequence | 3 | accepted | PlayGroup | 3108.4512 |
| `effects\quest\charactergen\cgnuketreegroupmain.nif` | STAT | 1 | graph+sequence | 3 | accepted | PlayGroup | 1348.3444 |
| `effects\quest\charactergen\cgnuketreegroupside01.nif` | STAT | 1 | graph+sequence | 3 | accepted | PlayGroup | 2618.0259 |
| `effects\quest\ms11\constitutionlaunch01.nif` | MSTT | 1 | graph+sequence | 3 | accepted | PlayGroup | 1700.8756 |
| `effects\tvanchor\tvanchor.nif` | MSTT | 1 | graph+sequence | 36 | accepted | PlayGroup | 96.6470 |
| `furniture\powerarmor\characterassets\powerarmorfurniture.nif` | FURN | 74 | graph+sequence | 63 | accepted | yes | 20.0644 |
| `furniture\workstations\workbencharmor\workstationarmorb01.nif` | FURN | 126 | graph+sequence | 5 | accepted | yes | 0.0000 |
| `furniture\workstations\workbenchcookingc\workbenchcookingc.nif` | FURN | 24 | graph+sequence | 9 | accepted | PlayGroup | 0.0000 |
| `furniture\workstations\workbenchweapons\workbenchweaponsa.nif` | FURN | 67 | graph+sequence | 11 | accepted | yes | 0.0000 |
| `furniture\workstations\workbenchweapons\workbenchweaponsb.nif` | FURN | 108 | graph+sequence | 10 | accepted | yes | 0.0000 |
| `interiors\brain\neuronbridgerampdown01.nif` | ACTI | 5 | graph+sequence | 35 | accepted | PlayGroup | 300.0807 |
| `interiors\brain\neuronbridgerampup01.nif` | ACTI | 17 | graph+sequence | 35 | accepted | PlayGroup | 324.3051 |
| `interiors\brain\neuronbridgestraight01.nif` | ACTI | 8 | graph+sequence | 35 | accepted | PlayGroup | 287.4428 |
| `interiors\brain\neuronbridgeturnleft01.nif` | ACTI | 14 | graph+sequence | 34 | accepted | PlayGroup | 318.5885 |
| `interiors\brain\neuronbridgeturnright01.nif` | ACTI | 11 | graph+sequence | 34 | accepted | PlayGroup | 290.2659 |
| `interiors\hightech\animated\powerlift\powerliftcart\powerliftcart01.nif` | ACTI | 3 | graph+sequence | 2 | accepted | yes | 244.7530 |
| `interiors\hightech\animated\powerliftmini\powerliftminicart\powerliftminicart01.nif` | ACTI | 21 | graph+sequence | 2 | accepted | yes | 244.7530 |
| `interiors\industrial\catwalks\animated\indcat1wayextendable01.nif` | ACTI | 12 | graph+sequence | 3 | accepted | PlayGroup | 214.0000 |
| `interiors\institute\main\synthlab\inssynthproduction\inssynthproduction.nif` | ACTI | 1 | graph+sequence | 17 | accepted | yes | 571.8610 |
| `interiors\redrocket\doors\redrgaragedoor\redrgaragedoor.nif` | ACTI | 3 | graph+sequence | 2 | accepted | PlayGroup | 4.2871 |
| `interiors\redrocket\doors\redrpeddoor.nif` | DOOR | 10 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `interiors\redrocket\redr_buttonbox.nif` | ACTI | 93 | graph+sequence | 2 | accepted | PlayGroup | 0.0000 |
| `interiors\redrocket\redr_buttonboxnopost.nif` | ACTI | 18 | graph+sequence | 2 | accepted | PlayGroup | 0.0000 |
| `interiors\vault\doors\vltgeardoor\vltgeardoor01.nif` | ACTI | 2 | graph+sequence | 18 | accepted | PlayGroup | 711.2349 |
| `interiors\vault\doors\vltgeardoor\vltgeardoor02.nif` | ACTI | 3 | graph+sequence | 18 | accepted | PlayGroup | 610.6823 |
| `interiors\vault\rooms\vltelevator\vltelevator.nif` | ACTI | 2 | graph+sequence | 5 | accepted | PlayGroup | 6658.6948 |
| `interiors\vault\rooms\vltelevator\vltelevatorexterior.nif` | ACTI | 2 | graph+sequence | 5 | accepted | PlayGroup | 6658.6948 |
| `interiors\vault\vault111\setdressing\v111generator02on.nif` | MSTT | 4 | graph+sequence | 6 | accepted | PlayGroup | 333.8669 |
| `landscape\animated\primegroundattack01\primegroundattack01.nif` | FURN | 1 | graph+sequence | 6 | accepted | PlayGroup | 346.5988 |
| `landscape\glowingseamuckpools\gsmuckpool_waterplanel01.nif` | STAT | 1 | sequence | 3 | accepted | yes | 12.0000 |
| `landscape\glowingseamuckpools\gsmuckpool_waterplanes01.nif` | STAT | 3 | sequence | 3 | accepted | yes | 0.0001 |
| `landscape\glowingseamuckpools\gsmuckpool_waterplanes02.nif` | STAT | 2 | sequence | 3 | accepted | yes | 0.0000 |
| `landscape\plants\hollyshrubsmall01trimmed.nif` | ACTI,STAT | 105 | graph+sequence | 2 | accepted | PlayGroup | 6.4971 |
| `props\footlocker01.nif` | CONT | 219 | sequence | 3 | accepted | PlayGroup | 0.0000 |
| `props\footlockerbosstrunk.nif` | CONT | 67 | sequence | 3 | accepted | PlayGroup | 0.0000 |
| `props\smithingtools\smithingtooltongs01.nif` | MISC | 29 | physics (body) | 2 | accepted | — | 0.0000 |
| `props\stuffedanimals\jangles01.nif` | MISC | 88 | physics (body) | 13 | accepted | — | 0.0000 |
| `setdressing\ammo\ammobox01.nif` | CONT | 901 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\boats\bell_01.nif` | ACTI,STAT | 92 | graph+sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\boats\bell_wall_01.nif` | ACTI | 20 | graph+sequence | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\building\refrigeratorbroken01.nif` | CONT | 73 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\concmuseum\bannermuseummural01.nif` | MSTT | 1 | graph | 9 | accepted | — | 0.0000 |
| `setdressing\concmuseum\bannermuseummural02.nif` | MSTT | 1 | graph | 9 | accepted | — | 4.9526 |
| `setdressing\concmuseum\bannermuseummural03.nif` | MSTT | 1 | graph | 9 | accepted | — | 0.0000 |
| `setdressing\concmuseum\bannermuseummural04.nif` | MSTT | 1 | graph | 9 | accepted | — | 4.9329 |
| `setdressing\concmuseum\bannermuseummural05.nif` | MSTT | 1 | graph | 9 | accepted | — | 0.0000 |
| `setdressing\containers\locker01.nif` | CONT | 376 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\containers\prewar_locker_wall01.nif` | CONT | 161 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\containers\prewar_locker_wall02.nif` | CONT | 124 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\cooler\cooler01.nif` | CONT | 601 | sequence+physics (body) | 4 | accepted | PlayGroup | 0.0000 |
| `setdressing\corpses\corpsesuckedbrahmin01.nif` | CONT | 2 | physics (body) | 13 | accepted | — | 25.0820 |
| `setdressing\cranebridge\cranebridge01.nif` | ACTI | 1 | graph+sequence | 3 | accepted | PlayGroup | 217.1375 |
| `setdressing\dmndclutter\baseballbanner01.nif` | MSTT,STAT | 6 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner02.nif` | STAT | 2 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner03.nif` | MSTT,STAT | 3 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner04.nif` | MSTT,STAT | 3 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner05.nif` | MSTT,STAT | 5 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner06.nif` | MSTT,STAT | 5 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner07.nif` | STAT | 7 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner08.nif` | STAT | 2 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner09.nif` | STAT | 2 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner10.nif` | STAT | 1 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dmndclutter\baseballbanner11.nif` | STAT | 2 | sequence | 32 | accepted | PlayGroup | 0.0001 |
| `setdressing\dufflebag\dufflebag.nif` | CONT,MISC | 414 | sequence+physics (body) | 2 | accepted | yes | 0.0000 |
| `setdressing\federalistfurniture\federalistdresser01.nif` | CONT | 15 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\federalistfurniture\federalistdressershort01.nif` | CONT | 34 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\federalistfurniture\federalistfilingcabinet01.nif` | CONT | 211 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\federalistfurniture\federalisttableoffice01.nif` | CONT | 213 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\fencesgrates\picketfence\picketfenceb_gate01.nif` | DOOR | 38 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\fencesgrates\workshop_deerfence_gate.nif` | DOOR | 1 | sequence | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\firstaidhanging\firstaidkithanging_pharm.nif` | CONT | 19 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\firstaidhanging\firstaidkithanging_pharm_dirty.nif` | CONT | 16 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\firstaidhanging\firstaidkithanging_vandalized.nif` | CONT | 20 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\firstaidhanging\firstaidkithangingwhite.nif` | CONT,STAT | 313 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\firstaidkit\firstaidkitpharm.nif` | CONT | 60 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\firstaidkit\firstaidkitvandalized.nif` | CONT | 165 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\firstaidkit\firstaidkitwhite.nif` | CONT | 358 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\foodvendingmachines\eatotronic01.nif` | ACTI | 54 | sequence | 4 | accepted | PlayGroup | 0.0000 |
| `setdressing\foodvendingmachines\portadiner\portadiner01.nif` | ACTI | 21 | graph+sequence | 16 | accepted | PlayGroup | 0.0000 |
| `setdressing\foodvendingmachines\workshopeatotronic01.nif` | ACTI | 2 | sequence | 4 | accepted | PlayGroup | 0.0000 |
| `setdressing\garage\cabinetgarage01.nif` | CONT | 337 | sequence | 4 | accepted | PlayGroup | 0.0000 |
| `setdressing\garage\cabinetgarage02.nif` | CONT | 278 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\garage\cabinetgarage03.nif` | CONT | 170 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\garage\cabinetgarage04.nif` | CONT | 109 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\garage\cabinetgarage05.nif` | CONT | 255 | sequence | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\generators\generatormedium01.nif` | ACTI | 5 | graph+sequence | 6 | accepted | PlayGroup | 0.0000 |
| `setdressing\generators\generatorsmall01.nif` | ACTI | 5 | graph+sequence | 7 | accepted | PlayGroup | 0.0000 |
| `setdressing\hightech\hightechcubicle01.nif` | CONT | 8 | sequence+physics (body) | 1 | accepted | PlayGroup | 0.0000 |
| `setdressing\hightech\hightechtable01_main.nif` | CONT,STAT | 127 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\hospital\gurney01.nif` | MSTT | 68 | physics (body) | 11 | accepted | — | 0.0001 |
| `setdressing\hospital\gurney01cushion.nif` | MSTT | 55 | physics (body) | 2 | accepted | — | 0.0001 |
| `setdressing\icemachine\icemachine01.nif` | CONT | 105 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\jukebox\jukebox01.nif` | ACTI,STAT | 22 | graph+sequence | 9 | accepted | PlayGroup | 0.0000 |
| `setdressing\lightfixtures\flourescentlightthinhanging01.nif` | MSTT | 38 | physics (body) | 3 | accepted | — | 0.0000 |
| `setdressing\lunchbox\lunchbox.nif` | CONT | 243 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\mailbox\mailbox01.nif` | ACTI,CONT | 112 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\mailbox\mailbox02.nif` | CONT | 102 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\metalbox\metalbox.nif` | CONT | 326 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\milkvendingmachine\milkvendingmachine.nif` | ACTI,CONT | 64 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\minutemen\flagwavingminutemen01.nif` | MSTT | 24 | graph+sequence | 30 | accepted | PlayGroup | 129.8349 |
| `setdressing\minutemen\flagwavingminutemen02.nif` | MSTT | 32 | graph+sequence | 30 | accepted | PlayGroup | 538.0489 |
| `setdressing\newsstand\newsstand01.nif` | CONT | 212 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\office\officedesk01.nif` | CONT,STAT | 1285 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\office\officefilecabinet01.nif` | CONT | 427 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\office\officefilecabinet02.nif` | CONT | 474 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\office\officefilecabinet03.nif` | CONT | 378 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\park\chainhanging01.nif` | MSTT | 104 | physics (body) | 3 | accepted | — | 0.0000 |
| `setdressing\park\chainhanging02.nif` | MSTT,STAT | 310 | physics (body) | 4 | accepted | — | 0.0000 |
| `setdressing\park\chainhanging03.nif` | MSTT | 66 | physics (body) | 5 | accepted | — | 0.0000 |
| `setdressing\park\playgroundspringrider01.nif` | MSTT | 36 | physics (body) | 2 | accepted | — | 0.0000 |
| `setdressing\park\seesaw01.nif` | MSTT | 32 | physics (body) | 2 | accepted | — | 0.0000 |
| `setdressing\park\swingset01.nif` | MSTT | 22 | physics (body) | 3 | accepted | — | 0.0000 |
| `setdressing\park\swingset02.nif` | MSTT | 9 | physics (body) | 2 | accepted | — | 0.0000 |
| `setdressing\playerhouse\playerhouse_bathroommirror02.nif` | CONT | 25 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse\playerhouse_bathroommirrornocol.nif` | CONT | 1 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse\playerhouse_changingtable01.nif` | CONT | 1 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse\playerhouse_dresser01.nif` | CONT | 4 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse\playerhouse_dresser02.nif` | CONT | 2 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse\playerhouse_dryer01.nif` | CONT | 5 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse\playerhouse_kitchenrefrigerator01.nif` | CONT | 3 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse\playerhouse_sink01.nif` | ACTI | 5 | graph+sequence | 3 | accepted | PlayGroup | 104.5027 |
| `setdressing\playerhouse\playerhouse_washer01.nif` | CONT | 5 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse\playerhouse_wetbar01.nif` | CONT | 4 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse_ruin\playerhouse_ruin_bathroommirror02.nif` | CONT | 192 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse_ruin\playerhouse_ruin_changingtable01.nif` | CONT | 19 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse_ruin\playerhouse_ruin_dresser01.nif` | CONT | 148 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse_ruin\playerhouse_ruin_dresser02.nif` | CONT | 133 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse_ruin\playerhouse_ruin_dryer01.nif` | CONT | 146 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse_ruin\playerhouse_ruin_kitchenrefrigerator01.nif` | CONT | 66 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse_ruin\playerhouse_ruin_washer01.nif` | CONT | 144 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\playerhouse_ruin\playerhouse_ruin_wetbar01.nif` | CONT | 56 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\power\powerswitchbox01.nif` | ACTI | 2 | graph+sequence | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\power\workshoppowerlever01.nif` | ACTI | 1 | graph+sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\power\workshopsiren01.nif` | ACTI | 1 | graph+sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\quest\teleporterjammer01.nif` | MSTT | 6 | graph+sequence | 4 | accepted | PlayGroup | 23.4120 |
| `setdressing\safe\safe01container.nif` | CONT | 301 | sequence | 4 | accepted | PlayGroup | 0.0000 |
| `setdressing\safefloor\safefloor01.nif` | CONT | 67 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\safewall\safewall01.nif` | CONT | 130 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\signage\bannerstreetconcord01.nif` | STAT | 1 | sequence | 34 | accepted | yes | 46.5112 |
| `setdressing\signage\bannertownconcord03.nif` | STAT | 1 | sequence | 3 | accepted | yes | 321.8380 |
| `setdressing\signage\bannertriangles01.nif` | STAT | 35 | sequence | 9 | accepted | yes | 20.2581 |
| `setdressing\skeletons\skeletonbarebody01.nif` | MSTT | 947 | physics (body) | 18 | accepted | — | 43.5865 |
| `setdressing\skeletons\skeletonbarebodyheadless.nif` | MSTT | 206 | physics (body) | 15 | accepted | — | 64.4459 |
| `setdressing\skeletons\skeletonclothed01.nif` | MSTT | 1181 | physics (body) | 17 | accepted | — | 64.4459 |
| `setdressing\skeletons\skeletonclothed02.nif` | MSTT | 683 | physics (body) | 17 | accepted | — | 64.4459 |
| `setdressing\skeletons\skeletonclothedarmy01.nif` | MSTT | 110 | physics (body) | 17 | accepted | — | 123.2888 |
| `setdressing\skeletons\skeletonclothedarmy02.nif` | MSTT | 106 | physics (body) | 17 | accepted | — | 43.5865 |
| `setdressing\skeletons\skeletonclothedscientist.nif` | ACTI,MSTT | 53 | physics (body) | 16 | accepted | — | 64.4459 |
| `setdressing\skeletons\skeletonclothedscientist02.nif` | ACTI,MSTT | 17 | physics (body) | 17 | accepted | — | 64.4459 |
| `setdressing\skeletons\skeletonclothedvaultsuit.nif` | ACTI,MSTT | 30 | physics (body) | 16 | accepted | — | 143.1792 |
| `setdressing\skeletons\skeletonwithmeat.nif` | MSTT | 17 | physics (body) | 17 | accepted | — | 84.0830 |
| `setdressing\steamertrunk\steamertrunk.nif` | CONT | 152 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\steamertrunk\steamertrunk2.nif` | CONT | 125 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\streetlamps\streetlampbanner01.nif` | STAT | 2 | sequence | 11 | accepted | yes | 12.3790 |
| `setdressing\streetlamps\streetlampbanner02.nif` | STAT | 4 | sequence | 3 | accepted | yes | 1.8790 |
| `setdressing\suitcase\suitcase01.nif` | ACTI,CONT | 518 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\toolbox\toolbox.nif` | CONT | 732 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\toolbox\toolbox_large.nif` | CONT | 158 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\toolbox\toolchest.nif` | CONT | 126 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\toolcase\toolcase.nif` | CONT | 248 | sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\trashbin\trashbin01.nif` | CONT | 210 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\trashcan\trashcan01.nif` | CONT | 436 | sequence+physics (body) | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\treenoose01_hangingmannequin.nif` | MSTT | 9 | physics (body) | 2 | accepted | — | 0.0000 |
| `setdressing\treeswing01.nif` | MSTT | 15 | physics (body) | 2 | accepted | — | 0.0000 |
| `setdressing\treeswing02.nif` | MSTT | 5 | physics (body) | 2 | accepted | — | 0.0000 |
| `setdressing\tricycle\tricycle01.nif` | MSTT | 73 | physics (body) | 2 | accepted | — | 286.9735 |
| `setdressing\vault\vault_desk_01.nif` | CONT | 68 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\vault\vault_dresser_01.nif` | CONT | 80 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\vault\vault_fountain01.nif` | ACTI | 111 | graph+sequence | 3 | accepted | PlayGroup | 91.1959 |
| `setdressing\vault\vault_locker_01.nif` | CONT | 136 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\vault\vault_oxygentank_01.nif` | MSTT | 109 | graph+sequence+physics (body) | 5 | accepted | PlayGroup | 0.0623 |
| `setdressing\vault\vault_sink_01.nif` | ACTI,STAT | 68 | graph+sequence | 3 | accepted | PlayGroup | 86.7663 |
| `setdressing\waterpumps\waterpumplarge01.nif` | ACTI,STAT | 6 | graph+sequence | 4 | accepted | PlayGroup | 0.0000 |
| `setdressing\waterpumps\waterpumpmedium01.nif` | ACTI | 1 | graph+sequence | 5 | accepted | PlayGroup | 0.0000 |
| `setdressing\woodfurniturefancy\fancybureau01.nif` | CONT | 46 | sequence | 3 | accepted | PlayGroup | 0.0000 |
| `setdressing\woodfurniturefancy\fancycurio01.nif` | CONT,STAT | 59 | sequence | 2 | accepted | PlayGroup | 0.4486 |
| `setdressing\woodfurniturefancy\fancydresser01.nif` | CONT | 35 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\woodfurniturefancy\fancytableconsole01.nif` | CONT,STAT | 111 | sequence | 2 | accepted | PlayGroup | 0.0000 |
| `setdressing\workshop\workshopbell01.nif` | ACTI | 3 | graph+sequence+physics (body) | 3 | accepted | PlayGroup | 0.0000 |
| `traps\barnacletrap01.nif` | ACTI | 157 | graph+sequence | 5 | accepted | PlayGroup | 0.0000 |
| `traps\grenadebouquet\grenadebouquet_extralongsingle.nif` | ACTI | 9 | graph+physics (body) | 38 | accepted | — | 248.4882 |
| `traps\grenadebouquet\grenadebouquet_extralongtriple.nif` | ACTI | 4 | graph+physics (body) | 38 | accepted | — | 248.4882 |
| `traps\grenadebouquet\grenadebouquet_longsingle.nif` | ACTI | 7 | graph+physics (body) | 38 | accepted | — | 59.0670 |
| `traps\grenadebouquet\grenadebouquet_longtriple.nif` | ACTI | 9 | graph+physics (body) | 38 | accepted | — | 59.0670 |
| `traps\grenadebouquet\grenadebouquet_midsingle.nif` | ACTI | 31 | graph+physics (body) | 24 | accepted | — | 0.0349 |
| `traps\grenadebouquet\grenadebouquet_midtriple.nif` | ACTI | 17 | graph+physics (body) | 24 | accepted | — | 0.0349 |
| `traps\grenadebouquet\grenadebouquet_shortsingle.nif` | ACTI | 57 | graph+physics (body) | 25 | accepted | — | 0.0000 |
| `traps\grenadebouquet\grenadebouquet_shorttriple.nif` | ACTI | 19 | graph+physics (body) | 25 | accepted | — | 0.0000 |
| `traps\springtrap\springtrap.nif` | ACTI | 25 | graph+sequence | 5 | accepted | PlayGroup | 0.0000 |
| `traps\springtrap\springtrapextended.nif` | ACTI | 8 | graph+sequence | 5 | accepted | PlayGroup | 0.0000 |
| `traps\springtrap\springtrapextended02.nif` | ACTI | 7 | graph+sequence | 5 | accepted | PlayGroup | 0.0000 |
| `traps\springtrap\springtraphooked.nif` | ACTI | 4 | graph+sequence | 5 | accepted | PlayGroup | 0.0000 |
| `traps\trapcanchimes01.nif` | ACTI | 114 | physics (body) | 5 | accepted | — | 0.0000 |
| `traps\trapcymbalmonkey.nif` | ACTI | 51 | graph+sequence | 6 | accepted | PlayGroup | 0.0000 |
| `traps\trapcymbalmonkey02.nif` | ACTI | 19 | graph+sequence | 6 | accepted | PlayGroup | 0.0000 |
| `vehicles\automotive\truckdoor01.nif` | DOOR | 25 | sequence | 32 | accepted | PlayGroup | 16.3476 |
| `vehicles\automotive\vaulttecvan01.nif` | MSTT | 69 | physics (body) | 4 | accepted | — | 0.0002 |
| `water\waterfxcoastwavecurve01.nif` | MSTT | 84 | sequence | 6 | accepted | yes | 92.2918 |
| `water\waterfxcoastwavestr01.nif` | MSTT | 131 | sequence | 6 | accepted | yes | 0.0001 |

### Starfield

| Model | Base types | Placements | Driver | Bound bones | Node tree | Plays from spawn | Rest vs bind |
|---|---|---|---|---|---|---|---|
| `architecture\city\akila\bridge\ak_bridge_diag_banners_01_cloth.nif` | STAT | 1 | physics (cloth) | 17 | mesh-mismatch | — | 0.0002 |
| `architecture\city\akila\bridge\ak_bridge_top_banners_01_cloth.nif` | STAT | 1 | physics (cloth) | 9 | mesh-mismatch | — | 0.0002 |
| `architecture\city\akila\unique\therock\ak_banner_01_cloth.nif` | STAT | 70 | physics (cloth) | 7 | mesh-mismatch | — | 0.0000 |
| `architecture\city\akila\unique\therock\ak_banner_02_cloth.nif` | STAT | 27 | physics (cloth) | 4 | mesh-mismatch | — | 0.0000 |
| `architecture\city\akila\unique\therock\ak_banner_03_cloth.nif` | STAT | 10 | physics (cloth) | 4 | mesh-mismatch | — | 0.0000 |
| `architecture\city\akila\unique\therock\ak_banner_04_cloth.nif` | STAT | 15 | physics (cloth) | 4 | mesh-mismatch | — | 0.0000 |
| `architecture\city\akila\unique\therock\ak_banner_05_cloth.nif` | STAT | 13 | physics (cloth) | 4 | mesh-mismatch | — | 0.0000 |
| `architecture\city\akila\unique\therock\ak_banner_fancy_01_cloth.nif` | STAT | 12 | physics (cloth) | 4 | mesh-mismatch | — | 0.0000 |
| `architecture\city\akila\unique\therock\ak_rock_ext_tarp_02_cloth.nif` | STAT | 1 | physics (cloth) | 7 | mesh-mismatch | — | 0.0026 |
| `architecture\city\newatlantis\hardscape\na_hard_unique_commerical_awning_01_cloth.nif` | STAT | 1 | physics (cloth) | 7 | mesh-mismatch | — | 0.0002 |
| `architecture\city\newatlantis\signage\na_signage_flag_planetearth_01_cloth.nif` | STAT | 2 | physics (cloth) | 5 | mesh-mismatch | — | 0.0002 |
| `architecture\city\newatlantis\signage\na_signage_flag_planetearth_02_cloth.nif` | STAT | 1 | physics (cloth) | 5 | mesh-mismatch | — | 0.0002 |
| `architecture\city\newatlantis\signage\na_signage_flag_planetmars_01_cloth.nif` | STAT | 5 | physics (cloth) | 5 | mesh-mismatch | — | 0.0002 |
| `architecture\city\newatlantis\signage\na_signage_flag_uc_admin_01_cloth.nif` | STAT | 15 | physics (cloth) | 5 | mesh-mismatch | — | 0.0001 |
| `architecture\city\newatlantis\signage\na_signage_flag_uc_marines_01_cloth.nif` | STAT | 6 | physics (cloth) | 5 | mesh-mismatch | — | 0.0001 |
| `architecture\city\newatlantis\signage\na_signage_flag_uc_navy_01_cloth.nif` | STAT | 7 | physics (cloth) | 5 | mesh-mismatch | — | 0.0001 |
| `architecture\city\newatlantis\signage\na_signage_flag_uc_science_01_cloth.nif` | STAT | 5 | physics (cloth) | 5 | mesh-mismatch | — | 0.0001 |
| `architecture\city\newatlantis\signage\na_signage_flag_uc_sysdef_01_cloth.nif` | STAT | 13 | physics (cloth) | 5 | mesh-mismatch | — | 0.0001 |
| `architecture\city\newatlantis\signage\na_signage_flag_uc_vanguard_01_cloth.nif` | STAT | 10 | physics (cloth) | 5 | mesh-mismatch | — | 0.0001 |
| `architecture\generic\animated\doors\genintrmsmwallmid_doora_curtain01\genintrmsmwallmid_doora_curtain01_cloth.nif` | STAT | 1 | physics (cloth) | 82 | mesh-mismatch | — | 0.0000 |
| `architecture\generic\animated\doors\genintrmsmwallmid_doora_curtain01\genintrmsmwallmid_doorb_curtain01_cloth.nif` | STAT | 1 | physics (cloth) | 128 | mesh-mismatch | — | 0.0000 |
| `architecture\industrialkit\interiors\addon\indintaddonframingclothsegsmmidceiling01_cloth.nif` | STAT | 94 | physics (cloth) | 5 | mesh-mismatch | — | 0.0000 |
| `architecture\industrialkit\interiors\addon\indintaddonframingclothsegsmmidceiling01_nobackface_cloth.nif` | STAT | 37 | physics (cloth) | 5 | mesh-mismatch | — | 0.0000 |
| `architecture\industrialkit\interiors\addon\indintaddonframingclothsegsmmidceiling02_cloth.nif` | STAT | 36 | physics (cloth) | 5 | mesh-mismatch | — | 0.0000 |
| `architecture\industrialkit\interiors\addon\indintaddonframingclothsegsmmidceiling03_cloth.nif` | STAT | 17 | physics (cloth) | 5 | mesh-mismatch | — | 0.0000 |
| `architecture\outpost\mine\clutter\opmineboringmachine.nif` | MSTT,STAT | 13 | undriven | 36 | mesh-mismatch | — | 12.9330 |
| `architecture\outpost\mine\elevator\opmineelevhandlehk01.nif` | MSTT | 11 | physics (body) | 4 | mesh-mismatch | — | 0.0000 |
| `architecture\outpost\mine\elevator\opmineelevhandlehk02.nif` | MSTT | 18 | physics (body) | 4 | mesh-mismatch | — | 0.0000 |
| `architecture\outpost\mine\elevator\opmineelevhandlehk03.nif` | MSTT | 12 | physics (body) | 4 | mesh-mismatch | — | 0.0000 |
| `architecture\outpost\mine\elevator\opmineelevplatforma01.nif` | STAT | 26 | undriven | 16 | mesh-mismatch | — | 0.9270 |
| `architecture\outpost\outpostindustrial\interiors\addon\opiintpodaddondecon01_cloth.nif` | STAT | 15 | physics (cloth) | 128 | mesh-mismatch | — | 0.0000 |
| `architecture\outpost\outpostindustrial\interiors\addon\opiintpodaddondecon01_clothsep01.nif` | STAT | 15 | physics (cloth) | 128 | mesh-mismatch | — | unresolved-bone |
| `architecture\outpost\outpostindustrial\interiors\addon\opiintpodaddondecongate01_clothsep01.nif` | STAT | 2 | physics (cloth) | 68 | mesh-mismatch | — | 0.0000 |
| `effects\questfx\minebreakawaywall\minebreakawaywall.nif` | MSTT | 3 | undriven | 2 | mesh-mismatch | — | 0.0009 |
| `furniture\armorworkbench\characterassets\armorworkbench.nif` | FURN | 88 | undriven | 17 | mesh-mismatch | — | 0.0000 |
| `furniture\shinyavosschair\characterassets\shinyavosschair.nif` | FURN | 1 | undriven | 4 | mesh-mismatch | — | 0.0000 |
| `setdressing\clothesline\clothespin_hangingcloth01_cloth.nif` | STAT | 1 | physics (cloth) | 5 | mesh-mismatch | — | 0.0000 |
| `setdressing\clothesline\clothespin_hangingcloth03_cloth.nif` | STAT | 1 | physics (cloth) | 5 | mesh-mismatch | — | 0.0000 |
| `setdressing\driller\driller01.nif` | MSTT | 26 | undriven | 4 | mesh-mismatch | — | 0.0751 |
| `setdressing\exotics\toyplushies\toyplushie_cat01.nif` | MISC | 52 | physics (body) | 21 | mesh-mismatch | — | 0.0000 |
| `setdressing\gasextractor\gasextractor.nif` | CONT,MSTT | 21 | undriven | 12 | mesh-mismatch | — | 91.9637 |
| `setdressing\harvesters\atmospheric\outpostharvesteratmosphericlarge01.nif` | MSTT,STAT | 5 | undriven | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\humanbones\skeleton_body.nif` | MSTT | 22 | physics (body) | 55 | mesh-mismatch | — | 0.0006 |
| `setdressing\interactivehavok\ih_crane_pulley01.nif` | MSTT | 2 | physics (body) | 2 | mesh-mismatch | — | 0.0001 |
| `setdressing\interactivehavok\ih_crane_pulley02.nif` | MSTT | 7 | physics (body) | 2 | mesh-mismatch | — | 0.0001 |
| `setdressing\interactivehavok\ih_fishcorpselarge4_hook01.nif` | MSTT | 2 | physics (body) | 6 | mesh-mismatch | — | 0.4828 |
| `setdressing\interactivehavok\ih_fishcorpselarge5_hook01.nif` | MSTT | 1 | physics (body) | 4 | mesh-mismatch | — | 0.0005 |
| `setdressing\interactivehavok\ih_ind_ceilingchaina_01.nif` | MSTT | 11 | physics (body) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\interactivehavok\ih_ind_ceilingchaina_02.nif` | MSTT | 39 | physics (body) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\interactivehavok\ih_ind_ceilingchaina_03.nif` | MSTT | 25 | physics (body) | 7 | mesh-mismatch | — | 0.0002 |
| `setdressing\interactivehavok\ih_ind_ceilingchaina_03b.nif` | MSTT | 12 | physics (body) | 9 | mesh-mismatch | — | 0.0002 |
| `setdressing\interactivehavok\ih_ind_ceilingchainb_02.nif` | MSTT | 2 | physics (body) | 3 | mesh-mismatch | — | 0.0000 |
| `setdressing\interactivehavok\ih_ind_ceilingchainb_03.nif` | MSTT | 1 | physics (body) | 5 | mesh-mismatch | — | 0.0002 |
| `setdressing\interactivehavok\ih_ind_ceilinggirdercrane_hook01.nif` | MSTT | 30 | physics (body) | 2 | mesh-mismatch | — | 0.0003 |
| `setdressing\interactivehavok\ih_ind_ceilinggirdercrane_hook02.nif` | MSTT | 12 | physics (body) | 3 | mesh-mismatch | — | 0.0005 |
| `setdressing\interactivehavok\ih_ind_ceilinggirdercrane_hook03.nif` | MSTT | 13 | physics (body) | 4 | mesh-mismatch | — | 0.0002 |
| `setdressing\interactivehavok\ih_ind_ceilinggirdercrane_hook04.nif` | MSTT | 7 | physics (body) | 3 | mesh-mismatch | — | 0.0001 |
| `setdressing\interactivehavok\ih_sciintcrane01.nif` | MSTT | 15 | physics (body) | 2 | mesh-mismatch | — | 24.4641 |
| `setdressing\nasa\props\americanflag\nasa_americanflag01_cloth.nif` | STAT | 1 | physics (cloth) | 5 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging01_cloth.nif` | STAT | 15 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging02_cloth.nif` | STAT | 23 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging03_cloth.nif` | STAT | 4 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging04_cloth.nif` | STAT | 7 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging05_cloth.nif` | STAT | 16 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging06_cloth.nif` | STAT | 48 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging07_cloth.nif` | STAT | 20 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging07_cloth_neon.nif` | STAT | 27 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging08_cloth.nif` | STAT | 14 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging09_cloth.nif` | STAT | 22 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\neon\nethanging10_cloth.nif` | STAT | 32 | physics (cloth) | 2 | mesh-mismatch | — | 0.0000 |
| `setdressing\tornbanner\tornbanner_crimson_01_cloth.nif` | STAT | 9 | physics (cloth) | 9 | mesh-mismatch | — | 0.0000 |
| `ships\modules\animated\turret\shinigami\smod_turret_shinigami_800.nif` | MSTT | 34 | undriven | 2 | mesh-mismatch | — | 0.0000 |
