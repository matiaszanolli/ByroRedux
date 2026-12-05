# #7736 — pack.ambient reports 'installs' for a Skyrim Sandbox leaf that forbids sitting and installs nothing

URL: https://github.com/matiaszanolli/ByroRedux/issues/7736
Labels: bug,low,ai,game:skyrim

Found by reading the code at `33521fddf` during the 2026-12-05 audit-skill sync. Not reproduced in a running engine.

**Problem.** For a Skyrim Sandbox leaf with sitting forbidden, `AmbientBehavior::from_package` returns `Sandbox { allow_sitting: false }`, and `install` (`byroredux/src/npc_spawn/ai_package.rs`) then adds no `SandboxBehavior` and no anchor override. `install_result`, which backs `pack.ambient`, reports any `Some` as `installs`.

So the command says a package installed when nothing did, where other unsupported cases decline with a named reason.

