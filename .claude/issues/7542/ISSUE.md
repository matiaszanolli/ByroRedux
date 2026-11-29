# #7542: FO4-2026-11-29-D2-01: the BGEM blend arm's comment still describes the disproved #1651 GL-to-Gamebryo translation

Labels: low,nifal,import-pipeline,legacy-compat,game:fo4,doc-rot,documentation

From the Fallout 4 audit of 2026-11-29 (`docs/audits/AUDIT_FO4_2026-11-29.md`, not committed yet). Audited at 042bdf374.

- **Severity**: LOW
- **Dimension**: 2 (BGSM / BGEM merge, doc rot)
- **Location**: `byroredux/src/asset_provider/material/merge.rs:1832-1837`
- **Status**: NEW (not in the open-issue list; closed searches return only the #1651 / #1823 history and #6845-#6848, none of which covers this comment)
- **Description**: the comment above the BGEM alpha-blend writes says this is the "same GL→Gamebryo translation as the BGSM branch above" and that authored `(One, One) = (1, 1)`, "forwarded raw, the renderer reads as `(ZERO, ZERO)` and renders invisible". #1823 disproved both claims. The BGSM branch performs no translation, the values are already Gamebryo-native, and forwarding them raw is what the code directly below does. The same file's BGSM site (about line 1195) and the rustdoc on `bgsm_blend_to_gamebryo` (`material/mod.rs:313-339`) say the opposite.
- **Evidence**:
  ```rust
  // BGEM alpha-blend — same GL→Gamebryo translation as the BGSM
  // branch above, applied to the BSEffectShaderProperty path.
  // This is the path that hit #1651: additive glow/effect cards
  // author `(One, One)` = `(1, 1)` which, forwarded raw, the
  // renderer reads as `(ZERO, ZERO)` and renders invisible.
  ```
  `git log -S'same GL→Gamebryo translation'` traces it to ada75ee35 (the #1651 fix); it was carried through two file splits (b0a3fa029, 42f0ead40).
- **Impact**: comment only; the code is correct. It tells a reader that a translation belongs here, which is the change #1823 reverted. Since #6846 the production-path tests would fail such a change, so the exposure is a misleading read.
- **Related**: #1651, #1823, #6846.
- **Suggested Fix**: replace it with a one-line note that BGEM factors are Gamebryo-native and pass through (`bgsm_blend_to_gamebryo` only narrows; see its rustdoc).

**Checked before filing (042bdf374):** The comment is still present above the unchanged pass-through code.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
