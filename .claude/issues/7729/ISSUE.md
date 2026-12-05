# #7729: PEX call-site scan does not charge the receiver type copy against its budget: a crafted .pex can exhaust memory

State: OPEN
Labels: bug, high, safety, scripting

Found by reading the code at `33521fddf` during the 2026-12-05 audit-skill sync. Not reproduced in a running engine.

**Problem.** `Pex::call_sites` (`crates/pex/src/call_sites.rs`) bounds its string copies with a `ScanBudget` (#4317). `scan_function` charges `record_bytes` from the source file name, object name, scope, target and called function, but not `receiver_type`, which it then fills by cloning a declared type name (`receiver_type()`).

A type name can be 65,535 bytes while everything that is charged stays around 20 bytes. The budget is `max(64 x string bytes, 16 MiB)`, so it allows far more records than a file can hold. By estimate, a file of about 1 MB with 65,000 `CallMethod` instructions on a variable with a long type name copies about 4 GB without exhausting the budget. An allocation abort cannot be caught with `catch_unwind`.

**Also.** `receiver_type()` searches params, locals and object variables linearly for every call.

**Reach.** `analyze_pex_compatibility` runs this on the script attach path (`crates/scripting/src/fragment/populate.rs`) and in preflight (`byroredux/src/preflight.rs`), so a mod's `.pex` reaches it.

**Suggested check.** A synthetic `.pex` with one long type name and many method calls on it; the scan must stop with the budget diagnostic.

