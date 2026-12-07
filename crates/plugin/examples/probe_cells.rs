//! Validate cell EditorIDs against an ESM without launching the engine.
//! Used to fix `assets/debug_profiles.toml` sample_cells (F6 of the
//! 2026-05-26 Fallout symptom sweep).
//!
//! Usage:
//!   cargo run -p byroredux-plugin --example probe_cells -- <ESM> <CELL1> <CELL2>…
//!   cargo run -p byroredux-plugin --example probe_cells -- <ESM> --actors [RACE]…
//!
//! `--actors` ranks the interior cells by placed actors: references whose base is an NPC or a
//! leveled NPC list. It counts what the file places, not what spawns (disabled references and
//! dead actors are included). With race filters, only directly placed NPCs whose race editor ID
//! contains one of them are counted.

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let esm_path = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: probe_cells ESM CELL1 [CELL2 …]"))?;
    let candidates: Vec<String> = args.collect();
    if candidates.is_empty() {
        anyhow::bail!("supply at least one cell EditorID");
    }

    let bytes = std::fs::read(&esm_path)?;
    let index = byroredux_plugin::esm::parse_esm(&bytes)?;
    let total = index.cells.cells.len();
    eprintln!(
        "[probe_cells] {} interior cells in {} ({} candidates)",
        total,
        esm_path,
        candidates.len()
    );

    if candidates[0] == "--actors" {
        let races: Vec<String> = candidates[1..].iter().map(|r| r.to_ascii_lowercase()).collect();
        let counted = |base: &u32| {
            if races.is_empty() {
                return index.npcs.contains_key(base) || index.leveled_npcs.contains_key(base);
            }
            index
                .npcs
                .get(base)
                .and_then(|npc| index.races.get(&npc.race_form_id))
                .is_some_and(|race| {
                    let name = race.editor_id.to_ascii_lowercase();
                    races.iter().any(|wanted| name.contains(wanted))
                })
        };
        let mut crowded: Vec<(usize, &str)> = index
            .cells
            .cells
            .values()
            .map(|cell| {
                let actors = cell.references.iter().filter(|r| counted(&r.base_form_id)).count();
                (actors, cell.editor_id.as_str())
            })
            .collect();
        crowded.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        for (actors, editor_id) in crowded.iter().take(25) {
            println!("{actors:4}  {editor_id}");
        }
        return Ok(());
    }

    for cand in &candidates {
        let key = cand.to_ascii_lowercase();
        if let Some(cell) = index.cells.cells.get(&key) {
            println!(
                "OK   {} ({} REFRs, form {:08X})",
                cand,
                cell.references.len(),
                cell.form_id
            );
        } else {
            // Provide a 5-best-match substring suggestion to make it
            // obvious what the right EditorID is.
            let needle = key.as_str();
            let mut matches: Vec<&str> = index
                .cells
                .cells
                .values()
                .filter(|c| c.editor_id.to_ascii_lowercase().contains(needle))
                .map(|c| c.editor_id.as_str())
                .collect();
            matches.sort();
            matches.truncate(5);
            println!("MISS {}  (close: {:?})", cand, matches);
        }
    }
    Ok(())
}
