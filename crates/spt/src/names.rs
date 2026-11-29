//! Name leads: what some source calls a tag. A lead is not a fact. The
//! census tests them against the corpus (`recon::census`), and the
//! generator's parameter table says how far each one it reads is established
//! ([`crate::generate::PARAMS`]).
//!
//! ## Provenance
//!
//! The short names started from the format notes of the third-party
//! [spttools](https://github.com/anahuj/spttools) project (`FORMAT`, read
//! 2026-11-28). Its README declares the code GPL, so no spttools code or
//! text is copied here (TREE-DEC-007): the table records leads, in our words,
//! and treats each one as unproven.

use crate::tag::{SptTagKind, dispatch_tag};

/// `(tag, name lead)` for the tags some source offers a name for.
#[rustfmt::skip]
pub(crate) const NAMES: &[(u32, &str)] = &[
    (1000, "file version string"),
    (1006, "number of leaf texture maps"),
    (1014, "number of levels"),
    (2000, "trunk and branch texture"),
    (2001, "LOD far distance"),
    (2003, "LOD near distance"),
    (2005, "main seed"),
    (2006, "size"),
    (2007, "size variance"),
    (3000, "blossom distance"),
    (3001, "blossom depth"),
    (3002, "blossom weight"),
    (3007, "leaf placement tolerance"),
    (3008, "leaf collision mode"),
    (3009, "leaf dimming on"),
    (3010, "leaf dimming amount"),
    (4000, "make blossom"),
    (4001, "leaf colour"),
    (4002, "leaf orientation variance"),
    (4003, "leaf texture of one leaf map"),
    (4004, "leaf texture origin"),
    (4005, "leaf card size / 100"),
    (6000, "disturbance curve"),
    (6001, "gravity curve"),
    (6002, "flexibility curve"),
    (6003, "flexibility profile curve"),
    (6004, "length curve (leaf block: placement distance)"),
    (6005, "radius curve"),
    (6006, "radius profile curve"),
    (6007, "start angle curve"),
    (6008, "cross-section segments"),
    (6009, "length segments"),
    (6010, "next level: first generation point"),
    (6011, "next level: last generation point"),
    (6012, "next level: frequency"),
    (6013, "bark U tiling"),
    (6014, "bark V tiling"),
    (6015, "bark U absolute"),
    (6016, "bark V absolute"),
    (6017, "gravity profile curve"),
    (8002, "branch lighting style"),
    (8003, "branch material"),
    (8004, "leaf lighting style"),
    (8005, "leaf material"),
    (8006, "leaf lighting adjust"),
    (8007, "static lighting and shadow mode"),
    (8008, "frond lighting style"),
    (8009, "frond material"),
    (9002, "leaf LOD transition method"),
    (9003, "leaf LOD radius"),
    (9004, "leaf LOD exponent"),
    (9007, "branch LOD count"),
    (9008, "branch LOD minimum volume"),
    (9009, "leaf LOD size"),
    (9010, "leaf LOD reduction"),
    (9011, "leaf LOD count"),
    (9012, "branch LOD maximum volume"),
    (9013, "branch LOD fuzziness"),
    (9014, "branch LOD retention"),
    (10002, "leaf texture quads"),
    (10003, "360-degree billboard texture quads"),
    (10004, "frond texture quads"),
    (11002, "first level the wind moves"),
    (12002, "collision sphere"),
    (12003, "collision capsule"),
    (13002, "frond level"),
    (13003, "frond blades or extruded profile"),
    (13004, "blades per frond"),
    (13005, "frond profile curve"),
    (13006, "frond profile segments + 1"),
    (13007, "fronds enabled"),
    (13008, "number of frond texture maps"),
    (13009, "frond LOD count"),
    (13010, "frond LOD maximum area"),
    (13011, "frond LOD minimum area"),
    (13012, "frond LOD fuzziness"),
    (13013, "frond LOD retention"),
    (14002, "frond texture of one frond map"),
    (14004, "frond size factor"),
    (14005, "frond minimum offset angle"),
    (14006, "frond maximum offset angle"),
    (14007, "frond minimum length segments"),
    (14008, "frond minimum profile segments"),
    (15002, "random bark V offset"),
    (15003, "bark twist"),
    (16002, "segment packing exponent"),
    (16003, "flare count"),
    (16004, "flare balance"),
    (16005, "flare radial influence"),
    (16006, "flare radial influence variance"),
    (16007, "flare radial exponent"),
    (16008, "flare radial distance"),
    (16009, "flare radial distance variance"),
    (16010, "flare length distance"),
    (16011, "flare length distance variance"),
    (16012, "flare length exponent"),
    (16013, "flare seed"),
    (16014, "leaf LOD transition / 2"),
    (18005, "self-shadow texture"),
    (20002, "composite texture"),
    (20005, "texture quad"),
    (21000, "wind leaf rock angle"),
    (21001, "wind leaf rustle angle"),
    (22000, "propagate flexibility upward"),
];

/// The unproven name for `tag`; empty when no source offers one.
pub fn lead_name(tag: u32) -> &'static str {
    if dispatch_tag(tag) == SptTagKind::Bare {
        return "section marker";
    }
    NAMES.iter().find(|n| n.0 == tag).map_or("", |n| n.1)
}
