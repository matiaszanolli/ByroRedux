#[test]
fn every_rule_row_installer_documents_its_own_model() {
    let src = concat!(
            include_str!("common.rs"),
            include_str!("damage.rs"),
            include_str!("death.rs"),
            include_str!("defense.rs"),
            include_str!("experience.rs"),
            include_str!("input.rs"),
        );
    let lines: Vec<&str> = src.lines().collect();
    let mut seen = 0;
    for (at, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix("pub(crate) fn install_") else { continue };
        let Some(row) = rest.split('(').next().and_then(|name| name.strip_suffix("_model")) else { continue };
        seen += 1;
        let model: String = row
            .split('_')
            .map(|word| word[..1].to_uppercase() + &word[1..])
            .chain(std::iter::once("Model".to_owned()))
            .collect();
        let doc: Vec<&str> = lines[..at].iter().rev().take_while(|line| line.starts_with("///")).copied().collect();
        let doc = doc.into_iter().rev().collect::<Vec<_>>().join(" ");
        assert!(doc.contains(&model), "install_{row}_model's doc must name {model}: {doc:?}");
        let others = ["BlockModel", "FallModel", "ArmorRatingModel"].into_iter().filter(|other| *other != model);
        for other in others {
            assert!(!doc.contains(&format!("[`{other}`]")), "install_{row}_model's doc names {other}: {doc:?}");
        }
    }
    assert!(seen >= 3, "the armor-rating, block and fall installers are scanned");
}
