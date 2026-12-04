# ByroRedux SDK

`byroredux-sdk` is the renderer- and UI-independent foundation for tools built
on ByroRedux. It deliberately contains contracts and algorithms, not Vulkan,
egui, archive IO, or the game executable.

The current public surface includes:

- `ObjectId` is a stable document-local identity that never exposes the host's
  ECS entity IDs.
- `EntityRef` is a non-zero `(world_generation, object)` runtime handle that
  lets hosts reject stale references without exposing ECS slots.
- `FormRef` is the load-order-independent, save-safe identity used to rebind
  authored entities after a world replacement.
- `ContentCatalog` is a bounded snapshot of loaded regular/light plugins,
  their declared master edges, and portable record-existence/type metadata.
- `EntityProjection` and `WorldTransform` are finite, bounded, renderer-neutral
  snapshots of callback-visible entities; they expose no ECS slot or pointer.
  Actor-value projections use the canonical base/permanent/temporary/damage
  layers and portable AVIF identities.
- `ActorValueCommand` is the validated deferred mutation contract for setting
  or modifying canonical actor-value layers without exposing native storage or
  numeric global FormIDs.
- `InventorySnapshot` exposes a bounded, sorted summary by portable base form,
  with 64-bit counts, biped-slot occupancy, weapon equip state, and an explicit
  truncation bit. Optional validated metadata carries the resolved item name,
  semantic category, value, and non-negative finite weight. The contract
  deliberately does not invent stable per-instance handles.
- `FactionSnapshot` exposes deterministic callback-local FACT memberships and
  signed ranks through portable identities, with explicit truncation. It does
  not conflate membership with REPU fame/infamy or faction relationships.
- `FactionRelationshipCatalog` exposes the resolved load order's directional
  FACT `XNAM` edges through portable source/target identities. It preserves
  signed modifiers and unknown raw combat-reaction values, and explicitly
  reports omitted invalid, unresolved, duplicate, or over-budget edges.
- `ReputationSnapshot` keeps Fallout-style fame and infamy separate from FACT
  membership and keys each bounded entry by portable REPU identity. Deferred
  add-fame, add-infamy, and reset commands use the canonical capped actor
  component and commit atomically after guest execution.
- `PerkSnapshot` exposes bounded, deterministic owned perk ranks through
  portable identities, with explicit truncation for invalid or unresolved
  live entries. Perk mutation remains closed pending rank-limit and progression
  semantics.
- `PackageSnapshot` preserves ordered ambient and active scene package stacks,
  their current winners, scene/action provenance, and template identities.
  `EvaluatePackageCommand` requests semantic reevaluation through the shared
  engine marker instead of manipulating AI state directly.
- `AnimationSnapshot` exposes the latest portable authored IDLE request and
  behavior-event generations. `PlayIdleCommand` defers playback through the
  same cinematic actor state consumed by native script effects; guests never
  choose archive paths, clip handles, or animation-player internals.
- `SpatialSnapshot` provides bounded, deterministic radius queries over live
  authored references. Results carry portable `FormRef` identities and finite
  world positions, never ECS IDs; truncation remains explicit.
- Validated extension, principal, capability, service, event, and schema IDs
  are stable namespaced values shared by package loaders and sandbox hosts.
- `ExtensionManifest` declares SDK/dependency ranges, executable components,
  requested capabilities, subscriptions, and state schema versions without
  granting authority or performing IO.
- `ServiceCatalog` provides pre-compilation SDK/capability compatibility checks
  and validates that effective grants are supported and were actually
  requested.
- `script_function` defines bounded manifest-published function signatures and
  typed boolean/integer/float/string/form/entity values. An optional validated
  `Provider.Function` alias gives Papyrus source and PEX a legal cross-game
  static-call spelling without weakening principal-qualified routing. The Wasm
  host exposes callback-local typed arguments and results. Source ObScript can
  call granted providers as `ext.<extension-id>.<function>`, while the first
  Papyrus runtime slice lowers manifest aliases from source and decompiled PEX
  for `OnLoad`, `OnActivate`, `OnTriggerEnter`, and `OnUpdate` handlers.
  Bounded `Utility.Wait` continuations preserve locals and ordered branch/
  handler tails and survive save/load. Restored routes are reconciled against
  the live catalog before dispatch. Trigger handlers preserve one dispatch per
  entering actor. All
  routes execute through the same authenticated host without an extender DLL.
  Conditions support bounded negation, short-circuit conjunction/disjunction,
  and same-type boolean/integer/float comparisons over locals, literals, and
  provider results. Quest and scene PEX fragments also lower top-level provider
  calls as sequencing barriers, persist them across existing latent waits, and
  dispatch only after fragment ECS guards are released. Each successful call
  resumes the remaining native effects in that fragment; a failed call aborts
  its fragment tail. Calls inside supported conditional branches preserve both
  their branch and enclosing tails. Quest events, scene invocations, and ready
  latent continuations flush each fragment before starting the next one.
  Recognized extender calls that do not yet
  have an executable route reject their complete handler
  with an attributed translation error rather than disappearing silently. The
  first exact engine-owned compatibility pack is ten SKSE `Game`
  content-discovery calls covering regular/light counts, lookup in both
  directions, active-plugin checks, regular/light dependency counts, and
  light-plugin master lookup. The immutable catalog adapter preserves
  SKSE's `255`, `0x100 + lightIndex`, and `0xffff` index conventions; packages
  cannot shadow these routes.
- `compatibility` classifies recognized SKSE/F4SE, PapyrusUtil,
  JContainers, input, event, and UI calls as engine-native, mapped to a
  semantic service, or explicitly unsupported with migration guidance. It
  never treats a recognized provider as proof that an unknown function works.
  The scripting crate exposes the same catalog over decoded PEX and parsed
  Papyrus source, plus an `extender_preflight` example for mixed loose inputs.
- `ExtensionComponentStore` registers typed schemas under authenticated
  principals and applies bounded command batches atomically. Identical schema
  IDs owned by different principals cannot observe or mutate one another.
- `PrincipalStorageStore` provides bounded, schema-versioned key/value state
  for data that is not attached to an entity. Reads are principal-private and
  deferred writes can commit atomically with component edits.
- `ExtensionStateSnapshot` and `PersistedComponentRow` define the versioned,
  schema-tagged entity and principal-storage payload embedded by the engine in
  its normal save container.
- `ActivationEvent`, `CellLoadEvent`, `EquipmentEvent`, `HitEvent`,
  `InputActionEvent`, `SessionEvent`, `UpdateEvent`, and `ExtensionCommand` form
  the first canonical event-to-deferred-mutation contracts used by sandboxed components. Equipment
  events identify the wearer with an opaque `EntityRef` and the inventory item
  with a stable `FormRef`. Input events expose rebinding-independent gameplay
  actions and press/release edges, never physical key codes. Recurring update
  subscriptions carry a validated 16 ms–1 hour interval and the engine owns
  their cadence. Session events report new-game, committed-save, and
  completed-load transitions with an optional numeric slot, never a host path.
- `AssetBounds`, `BoundSphere`, and `CornellFit` provide deterministic,
  testable scene fitting. `CornellFit` grounds the floor at the envelope's
  lowest point, and `gallery_offset` stands each additional asset on that
  floor beside the ones already placed.
- `StudioSnapshot` and `ObjectSnapshot` are immutable projections for any UI;
  `CatalogView` / `PlacedAssetSnapshot` project the material gallery (installed
  games, a filtered asset page from `filter_catalog`, and the placed assets).
- `StudioCommand` is the mutation protocol shared by GUI, CLI automation, and
  other trusted tool clients, including the gallery's `BrowseCatalog`,
  `AddAsset`, `RemoveAsset`, and `ClearAssets`.
- `pick_spheres` is a host-neutral center-ray selector.

The `byroredux` binary is the first host adapter. It imports NIF/SPT assets from
loose files or the existing BSA/BA2 and game-profile providers, constructs the
room, turns ECS state into snapshots, and applies commands after UI rendering.
It privately owns the `ObjectId` to ECS entity mapping; the egui crate never
sees that mapping or mutates the world directly.

The binary also owns the first executable-extension adapter. It resolves an
explicit manifest set, applies explicit capability grants, initializes
sandboxed components, snapshots activation, cell-load, combat-hit, ordered
equipment-change, normalized-input, and committed session-lifecycle events
outside ECS guards, advances manifest-declared recurring callbacks in the
late-stage scheduler, commits deferred state atomically, invalidates transient
handles on world replacement,
persists form-backed extension rows in normal ByroRedux saves, retains rows for
missing packages/forms, persists private principal storage, and performs
orderly shutdown. It also snapshots names, stable form identities, world
transforms, and bounded actor values before guest delivery, with separate
read/write grants. It also projects capability-gated inventory and worn
equipment summaries by portable base form, faction memberships, and the latest
bounded spatial snapshot of live authored references. Ranked actor perks are
also projected read-only from the canonical live character component.
REPU-backed fame and infamy are projected and mutated through their own
capability-gated service. A callback's world commands apply together or not at
all, after its state has committed; an unresolved form rejects that callback's.
Ambient and scene package state is projected together, while capability-gated
reevaluation is deferred to the existing selectors used by native scripting.
Authored animation state is projected separately, and capability-gated IDLE
requests resolve portable forms before entering the same playback path used by
translated Papyrus `PlayIdle` calls.
Actor-value mutations resolve transient entity handles and portable AVIF
identities, then stage and validate one callback's batch before touching ECS
state.
Inventory and perk mutation wait for their stable validation contracts. Schema
migrators and the broader service surface are still planned work.

Run the current tool with:

```bash
cargo run --release -- --studio path/to/asset.nif
cargo run --release -- --game skyrim_se --studio \
  --mesh 'meshes\\clutter\\ingredients\\sweetroll01.nif'
# Empty gallery room; add objects from any installed game in the Studio tab.
cargo run --release -- --studio
```

This is intentionally an initial SDK surface, not a stability promise for the
entire engine. New inspectors, gizmos, asset browsers, undo/redo, serialization,
and engine-native extension services should extend the typed SDK boundary
instead of coupling to the executable, egui callbacks, ECS IDs, or process
memory.

The proposed path from this prototype to a supported SDK and a capability-gated
replacement for script-extender facilities is tracked in the
[SDK and extension platform development plan](../../docs/engine/sdk-v0.1-development-plan.md).
