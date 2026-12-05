# #7730: Movie menus register their canvas without a key, so every open takes a new bindless texture slot

State: OPEN
Labels: bug, renderer, medium, memory, ui

Found by reading the code at `33521fddf` during the 2026-12-05 audit-skill sync. Not reproduced in a running engine.

**Problem.** `open_movie_menu` (`byroredux/src/menu_stack.rs`) creates the layer's canvas with `TextureRegistry::register_rgba`, which has no key. `drop_movie_layer` releases it, but `claim_rgba_slot` only hands a released slot back to a keyed registration, so every open takes a new bindless slot.

This affects every caller of `open_movie_menu`, including the Skyrim loading movie on each load (`byroredux/src/scaleform_loading.rs`) and the item, rest, console and container menus.

**Context.** Same class as #7724, whose fix keyed menu documents (`register_rgba_keyed`) but not movie layers. This leaks far more slowly than #7724 did.

**Suggested fix.** Register the canvas with `register_rgba_keyed`, keyed by the movie. Other unkeyed `register_rgba` callers that re-register over a session may be worth a look.


