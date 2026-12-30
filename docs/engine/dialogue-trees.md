# Dialogue trees: the greeting, line-lifetime, and force-greet layers

**Status**: Phases G, L, F, the Skyrim force-greet dialect and V (voice —
FO3/FNV `.ogg`, Oblivion `.mp3`, Skyrim+ `.fuz`) are **all landed**
(#5367, #5912), live-gated by
[`dt1-dialogue-layers.sh`](../smoke-tests/dt1-dialogue-layers.sh) and
`dt2-skyrim-forcegreet.sh`. This document was the scoping pass
for the dialogue remainder of M43's open scope and the `Dialogue` item
on M42's blocked-procedure list. The activation-driven core is already
shipped; this doc scopes what the corpus proves is missing on top of
it. The Story Manager landed first (#5366 Phases 0–1) because SM events
are dialogue-adjacent producers; this is its natural follower. The Story
Manager's `ADIA` event — NPC-to-NPC random conversation scenes — is not a
dialogue-tree layer; it is the SM producer in `systems/random_conversation.rs`
([`story-manager.md`](story-manager.md) §6.4).

## 1. What already exists (do not re-scope)

The P4 activation route plus the 2026-10 dialogue cluster is more
complete than the roadmap's one-liner credit:

- **Branch model, blocking included** (#5037): `topic_entry` in
  `byroredux/src/systems/npc_dialogue.rs` resolves each owned topic as
  `TopLevel` / `Blocking` / `LinkOnly` from `DLBR` (+ FO3/FNV DIAL
  `DATA` top-level flag, #5224); a qualifying Blocking entry pre-empts
  the opening selection and its `TCLT` links become the list. **The
  blocking branch is modeled** — the old roadmap phrase "the force-greet
  blocking branch is unmodeled" conflated two things: the blocking
  branch (modeled) and force-greet (the package-driven opener — not
  modeled, §5 Phase F).
- **Menus + selection**: top-level lists, linked lists, one-live-
  selection (#5038), condition-evaluated INFO choice with per-INFO
  quest ownership and priority ordering (#5271,
  `select_info` in `crates/scripting/src/dialogue.rs`), UI re-selection
  door, refusals, the native dialogue page (debug-UI) with its
  open-once cue, and OnBegin/OnEnd `TIF_` fragment dispatch (#5152).
- **Oblivion's known-topics list** (#7844): Oblivion has no branches, no DIAL
  flags byte and no quest aliases. `open_conversation` opens on `GREETING` and
  the menu is the player's known topics (`ObScriptLedger::known_topics`, filled
  by `AddTopic` and by a spoken INFO's `NAME` "Add Topics" row), every running
  quest's topics candidates with the INFO conditions picking the speaker; a
  `TCLT`-only topic is link-only until it is learned.
- **Parse side is deep**: typed `InfoDataHeader` (Goodbye / Random /
  SayOnce bits, #4469/#5295), response segments with emotion +
  per-segment text (#3616), `ConversationTree` PNAM chains + TCLT
  topic links, `DialogueCategory` (Topic/Conversation/Combat/
  Persuasion/Detection/Service/Misc/Radio/Scene), voice-file naming
  (see §6 of `InfoRecord`'s docs), DLBR branches.

## 2. What the corpus says is missing (2026-10-07 census)

| Master | DIAL | INFO | greeting DIAL / INFO¹ | Dialogue `PACK`s² | greeting INFOs w/o conditions |
|---|---:|---:|---:|---:|---:|
| `Skyrim.esm` | 15 037 | 31 465 | 345 / 2 578 | ≥260 (EDID-named³) | 10 |
| `FalloutNV.esm` | 18 215 | 23 247 | 447 / 6 643 | 332 | 134 |
| `Fallout3.esm` | 6 381 | 22 327 | 374 / 5 612 | 386 | 118 |

¹ DIALs whose EDID/FULL matches greet/hello — the identification rule
is an alignment item (§5 Phase G), not settled by this heuristic.
² FO3/FNV `PKDT` procedure byte 15 (Dialogue) — the field the engine
already decodes (`PackRecord::procedure_type`).
³ Skyrim's `PKDT` byte 4 is **not** the procedure field (only values
18/19 appear across all 5 961 packs — a flags byte; measured, not
guessed); Skyrim force-greet scale is bounded below by the 260 packs
whose EDID names one, and the true count waits on the Skyrim PKDT
procedure decode that `misc/pack.rs` defers to the AI runtime.

Line-lifetime flags shipped with #5367. `select_info` evaluates Goodbye,
Random and ordinary Say Once flags; the per-speaker Say-Once ledger is
save-persistent, and Goodbye closes after the line finishes. FO3/FNV
`DATA.Flags2` is preserved but not consumed: bit 0 (Say Once a Day) does
not suppress a line after its first play. That behavior needs a
time-stamped per-speaker ledger using `fSayOncePerDayInfoTimer` (12 hours
in the shipped games). Bit 1 (Always Darken) is a prompt-shading hint;
the native dialogue page does not model it. The corpus census found bit 0
on 105 `FalloutNV.esm` and 89 FNV DLC INFOs, and on 1,108 FO3 INFOs;
Always Darken appears on 6 FNV and 46 FO3 INFOs.

**The player-visible hole**: `npc_dialogue.rs`'s own scope note — "a
patron bound to no running quest selects nothing." Activation on a
quest-less NPC finds no owned topics and produces no conversation,
because the greeting layer that vanilla leads every conversation with
is the missing subsystem.

## 3. Scope

In scope: the greeting pass, line-lifetime semantics (Random / SayOnce
/ Goodbye), force-greet (FO3/FNV procedure-15 packages first), and the
audio follow-on. Out of scope: persuasion/speech-challenge minigame,
services (barter/repair), the SCEN bark categories (already consumed by
scene playback), and any menu restyle — the native dialogue page is the
UI for all of this.

**The page's presentation (M43, 2026-10-30).** Beyond the speaker's name and the topic list, the native
page now shows: a **speaking cue** next to the speaker while the line is being presented — `(speaking)` with
real voice audio, `(speaking, no voice)` for a subtitle-only line — whose window is the voice duration when a
voice resolved, else the subtitle estimate (`DialogueSurfaceState::line_ends_at`, the figure the Goodbye
close already uses); the response as a **subtitle**, full strength while the line runs and dimmed after;
**replies**, when the selected INFO's own `TCLT` links make up the list (the CK's *choices*): headed
"Replies" and numbered, instead of "Topics"; and **topic state markers**: the line being spoken is arrowed
(`>`) and an entry whose line the NPC has already said (the spoken-set) is tagged `(said)`. The layout and
wording are this engine's own; the data behind each is the INFO's links, the spoken-set and the voice
timing. Unit-tested on both sides (`dialogue_page_marks_speaking_replies_and_said_topics`,
`the_snapshot_reports_the_speaking_window_and_said_topics`) and live-gated at the snapshot level by
`dt1-dialogue-layers.sh` Phase P (2026-10-31, FNV, Doc Mitchell: `dialogue.status` reports `page: speaker 'Doc
Mitchell' speaking=true voiced=true list=topics said=[GREETING]`, and the cue ends with the line). The drawn
pixels have not been looked at.

## 4. Design

### G — greeting layer

On activation, before the running-quest topic walk, scan the NPC's
owned **greeting set** — the Topic-category DIALs matching the
per-game greeting identification rule — and `select_info` over it with
the same evaluator discipline. Passing greeting becomes the opening
line; the following list is the top-level menu exactly as today. The
identification rule is Phase G's alignment item: candidate rules
(EDID/FULL convention per game, FO3/FNV's literal `GREETING` EDID
family, Skyrim's greeting topic set) get the same corpus verification
the SM mnemonics got — measured against every greeting DIAL the census
found, with the misses named.

### L — line lifetime

- **Random** (#5397): positional, over *passing* candidates in
  priority/file order. The first passing INFO wins; if it is Random it
  opens a stack of the immediately following passing Random INFOs,
  ended by the next passing non-Random INFO (excluded) or a Random End
  INFO (`Flags 1` bit 5, included), and the stack rolls uniformly (CS
  wiki *Editing Dialogue*; GECK *Category:Dialogue*).
- **SayOnce**: a per-save spoken-set keyed by INFO FormID joins the
  save alongside quest state; a spoken SayOnce INFO stops qualifying.
- **Goodbye**: when the *chosen* line carries the Goodbye bit, the
  conversation ends when its presentation finishes (OnEnd fragments
  run, selection clears, the page closes) instead of waiting for the
  player to close it.

### F — force-greet

FO3/FNV procedure-15 packages: resolve the package's dialogue target
(`PTDT`/topic decode — the piece `misc/pack.rs` defers), walk to the
player with the existing locomotion, then `open_conversation` with the
package's topic pre-selected, bypassing activation. Skyrim follows its
PKDT procedure decode (§2 footnote); its SM tie-in is the unmapped
`ADIA`-family event mnemonics (#5366 §3.1), the same dispatch this
would consume.

### V — voice

`InfoRecord` already carries voice-file naming; the audio runtime
(kira) has no dialogue consumer, and FNV's Voices BSA is deliberately
unopened (`profiles.toml`'s "no dialogue consumer exists yet"). Wire
per-line voice playback when a line is presented. Last: it is polish
for every phase above, a blocker for none. **Landed 2026-10-08** —
see §5 phase 5.

## 5. Phases

1. **G — greetings. Landed 2026-10-07.** `open_conversation` falls
   back to the master's generic greeting topic (`GREETING` on FO3/FNV,
   `DialogueGenericHello` on Skyrim) when no owned quest topic
   qualifies — the quest-less-patron hole. Live gate
   (`dt1-dialogue-layers.sh` leg 1): activating Doc Mitchell on a
   fresh FNV boot selects the authored `GREETING` line (info 0x107222)
   where pre-#5367 selected nothing.
2. **L — line lifetime. Landed 2026-10-07.** `select_info` collects
   every passing candidate: the first one wins, and a Random first
   candidate rolls within its positional Random stack through a seeded
   `DialogueRandomState` (#5397 corrected the original rule, under which
   any passing non-Random INFO outranked an earlier Random set and Random
   End was ignored);
   spoken Say-Once INFOs are disqualified through the saved
   `DialogueSpokenInfoForms` set (save format v33; per speaker since
   #5300 / v38 — `(speaker reference FormID, INFO)` pairs, because the CK's
   rule is "once by any given Actor"; Skyrim's flag arrives via the INFO
   `ENAM` response-flags word, decoded for Skyrim only); a spoken Goodbye
   line ends its conversation when the presentation estimate elapses
   (the Late close check + the app-layer page close). All three pinned
   by unit tests.
3. **F — force-greet (FO3/FNV). Landed 2026-10-07.** `PKDD`'s topic
   FormID decoded onto `PackRecord::dialogue_topic` (census floor: 263
   of 332 FNV packages carry one); a `ForceGreetDirective` bridge walks
   the NPC to the player and opens the package's topic without
   activation, through the same selection path. Vanilla installs these
   packages from quest scripts the engine does not run, so the
   `dialogue.forcegreet` console door is the drivable installer
   (quest/alias installers adopt the same bridge when they carry
   one). Live gate (`dt1-dialogue-layers.sh` leg 2): PACK 0x000613BB
   (`CitGunnyGreetPlayer`) walks Doc Mitchell to the player and opens
   topic 0xC8 with no activation.
4. **Skyrim force-greet. Landed 2026-10-08; template instances
   2026-10-11 (#5511).** Skyrim authors force-greet as a `ForceGreet`
   leaf in the `PKCU` type-19 procedure tree, its topic riding the
   `Topic` data input's first type-0 `PDTO` FormID — the same authored
   role `PKDD` plays on FO3/FNV. A concrete package keeps its tree on
   the `PKCU` *template* and carries only data-input values, so
   `PackRecord::force_greet` takes the caller-resolved template (the
   `from_package` convention): the leaf is sought on the package's own
   tree first, then the template's, and the topic reads the instance's
   own `PDTO` at the leaf's `PKC2` indexes first, then the template's
   (the FO3/FNV procedure-15 byte can't false-positive on a tree pack:
   those read 18/19 and the classic enum stops at 16). Census
   (#5511, re-measured over Skyrim.esm's 5,961 PACKs): 339 force-greet
   packs — 5 own-tree templates plus 334 template instances, 320 of
   which author their own `PDTO` topic (e.g.
   `VigilantofStendarrForcegreetDaedric` 0x000CD613 → 0x000B30FA); 2
   templates author a topic
   (`dunWhiteRiverWatch_WatchmanForcegreetTemplate` 0x00108E85 →
   0x000812F2, `OrcGuardOutsideForcegreetPackage` 0x000BBAA4 →
   0x000BBA8B); the topic-less remainder (3 templates + 14 instances)
   generic-greets — the same authored remainder as FNV. 41 of the
   instances sit on NPC_ `PKID` default lists (87 edges — the
   vigilants, the cart drivers, Paarthurnax, the housecarls), but
   ambient selection still does not install them: the instance's
   condition lists are not modeled, the same #5376 fail-open gate the
   FO3/FNV arm applies. `dialogue.forcegreet` installs either dialect;
   `dt2-skyrim-forcegreet.sh` gates the resolution arms (own-tree and
   instance) and the activation-less open (DialogueGenericHello). The
   SM's `ADIA` (Actor Dialogue Event) is NPC-to-NPC conversation scenes and
   ships as a Story Manager producer, not as part of this tree
   ([`story-manager.md`](story-manager.md) §6.4).
5. **V — voice. Landed 2026-10-08.** The authored FNV file-name
   convention is `sound\voice\<plugin>\<voice-type EDID>\<quest>_<topic>_<local
   id 8-hex>_<n>.ogg` — composed from the owning quest's and topic's
   EDIDs because INFO records routinely carry none of their own (the
   live-gated greeting 0x107222 has no EDID; its file is
   `vcg01_greeting_00107222_1.ogg`). #5395/#5521: the cut is a length test —
   only when quest + topic EDIDs exceed 25 characters is the quest cut to
   10 and the topic so the two total 25 (`vdoctors_doctormedical99ye`);
   at or under 25 both keep their full EDIDs
   (`dialoguerivetcity_greeting`), radio quests included — one candidate,
   no fallback probe; the id is plugin-local (top byte `00`, DLC archives
   included); `<n>` is each segment's authored response number. The
   voice type resolves NPC → `VTCK` → indexed `VTYP` EDID; the plugin
   segment is the INFO's owning plugin through `GlobalFormIdResolver`
   (#5393 — masters own the low slots). FNV DLC voice ships in
   `<DLC> - Main.bsa`, which no profile mounts; pass it with
   `--sounds-bsa`. `Fallout - Voices1.bsa`
   joined the FNV profile's sounds list (105,517 entries — its first
   consumer), and `apply_selection` resolves/decodes/schedules the
   segments sequentially (kira delayed start) at the NPC, with the
   total voice duration replacing the Phase-L subtitle estimate in the
   Goodbye close. A line with no resolvable voice keeps the estimate —
   missing audio is the common modded shape, not an error. `.fuz`
   (Skyrim+) wraps a RIFF **xWMA** stream in a `FUZE` header followed by
   optional `.lip` sync bytes (`skyrim_fuz_container_shape`, #5464). The voice
   cache decodes the WMA v2 payload (fmt tag `0x0161`) in process with the
   statically linked decoder (#7415). A decode failure, including audio that
   exceeds the 64 MiB static PCM limit, records the path and reason once
   and keeps the subtitle estimate. For FUZE games, the same stem with a
   `.wav` extension is a fallback when the packed voice cannot play.
   The authoring workflow supports an uncompressed WAV and LIP pair.
   [Beyond Skyrim voice-line implementation](https://wiki.beyondskyrim.org/wiki/Arcane_University:Voice_Line_Implementation).

   Each response may carry a same-stem `.lip` beside its audio. The last loose
   root wins, then the last archive. A nonempty sidecar from the same or a
   higher-priority source can override the lip payload inside a FUZE voice.
   When there is no embedded payload, the normal lookup can use any available
   sidecar. The voice cache counts these bytes toward its budget and accepts
   up to 1 MiB of lip data per response. `AudioWorld::dialogue_lip_clip`
   exposes the bytes and the current audio position for the active segment.
   Fallout 3, New Vegas and Skyrim LIP data use byte runs across the timing
   fields and sample rows. Skyrim adds a phoneme count before the rows. The
   reader interpolates the 16 authored phoneme values at 30 Hz from the
   clip's signed initial frame. The vertex count and indexed triangles must
   match the skinned head. Fallout requires the triangles in their original
   order. A baked Skyrim head gets the animation TRI from its authored `HDPT`
   and may store the same indexed faces in a different order. The skinning
   pass uses the sampled weights and the head returns to neutral when audio
   stops. Additional facial channels and other LIP dialects remain open.
   [FaceGen SDK TRI layout](https://facegen.com/dl/sdk/doc/manual/fileformats.html#tri)
   [GECK phoneme IDs](https://geckwiki.com/index.php/ModifyFaceGen).

   The [live gate](../smoke-tests/dt1-dialogue-layers.sh) checks Doc Mitchell's
   5.0-second greeting in New Vegas and Gob's 6.0-second greeting in Fallout 3.
   Gob's Ogg and LIP are in `Fallout - MenuVoices.bsa`. The Fallout 3 route
   verifies the neutral pose after playback and after closing the page early.
   The [Skyrim SE gate](../smoke-tests/dt2-skyrim-forcegreet.sh) plays Irileth's
   selected FUZE greeting and verifies the neutral pose after the greeting
   and after interrupting the longer Housecarl reply. The dialogue movie
   composites over the 3D scene so the speaker remains visible.
   For a session plugin in a separate mod root, the movie opens from the
   base master's interface archive and the profile's UI overrides still layer
   over it. A generated mod profile verified the same reply with a paired
   BSA replacement, then with a higher-priority loose FUZE and LIP sidecar.

   Oblivion (#5526) authors 0 `VTCK` on its 2,482 NPC_ and 0 `VTYP` records,
   so there is no voice type to key on; its voices (`Oblivion - Voices1/2.bsa`:
   38,898 `.mp3` + 38,882 `.lip`) are
   `sound\voice\oblivion.esm\<voice race full name, lowercased>\<m|f>\<quest
   EDID>_<topic EDID>_<formid 8-hex>_<n>.mp3` — **not** truncated (quests run
   to 22 characters, quest + topic to 46). The race folder is the speaker's
   race mapped through RACE `VNAM` `(male, female)` by sex to the voice race's
   FULL name (`RaceRecord::voice_forms`; `oblivion_voice_race`), so a race
   without its own folder borrows one. `dialogue_voice::
   oblivion_voice_path_candidates` composes the path, the Oblivion profile
   mounts both Voices archives, and an ignored real-data test
   (`an_installed_oblivion_voice_line_resolves_and_decodes`) pins a known line
   through the same provider and `.mp3` decoder playback uses. A speaker whose
   race has no `VNAM` or a nameless voice race keeps the Phase-L subtitle
   estimate rather than a guessed folder. Not yet gated live (the dt1 smoke
   covers FNV and FO3), and the DLC voice archives are untouched by this change.

## 6. What this document does NOT decide

- The per-game greeting identification rule (Phase G's alignment pass).
- Whether SayOnce state lives in the quest-state save family or a
  sibling resource — an implementation detail at Phase L.
- Combat/detection/service bark scheduling (bark systems are their own
  M42/M47 surface, not the activation conversation).
- Skyrim's INFO `DATA` minority layout (924 records) beyond the flags
  the runtime consumes.
