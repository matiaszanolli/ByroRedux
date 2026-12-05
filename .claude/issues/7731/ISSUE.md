# #7731: FO4: a placement moved or deleted from another cell does not mark the old cell's precombine stale

State: OPEN
Labels: bug, medium, game:fo4, esm-plugin

Found by reading the code at `33521fddf` during the 2026-12-05 audit-skill sync. Not reproduced in a running engine.

**Problem.** `precombine_stale_after` (`crates/plugin/src/esm/cell/index.rs`) looks only at the references and deletions in the override of the same cell. `merge_from` separately removes a base reference from its old cell when a plugin deletes it (#3362) or re-authors it under another cell (#6084), in a `retain` that never sets `precombine_stale`.

So when a mod moves or deletes a placement the old cell's bake absorbed, and carries no override of that cell (or one that copies `XCRI` without listing the reference), the old bake would keep drawing the object. A moved object would also draw at its new position.

**Context.** Same class as #7615. How often real mods hit this has not been measured.

**Suggested check.** A merge test: a base cell with an absorbed reference, an override that moves it to another cell and does not touch the first.


