use super::*;

fn variant(game: &str, editor_id: &str, seed: u32, hash: u64) -> VariantHash {
    VariantHash {
        game: game.into(),
        editor_id: editor_id.into(),
        seed: Some(seed),
        hash: Some(hash),
    }
}

#[test]
fn fnv_matches_the_published_vectors_and_fields_do_not_run_together() {
    assert_eq!(Fnv1a::default().finish(), 0xcbf2_9ce4_8422_2325);
    assert_eq!(Fnv1a::default().bytes(b"a").finish(), 0xaf63_dc4c_8601_ec8c);
    let split = |a: &str, b: &str| {
        Fnv1a::default()
            .field(a.as_bytes())
            .field(b.as_bytes())
            .finish()
    };
    assert_ne!(split("ab", "c"), split("a", "bc"));
    assert_ne!(
        Fnv1a::default().optional(None).finish(),
        Fnv1a::default().optional(Some(b"")).finish()
    );
}

fn grown(seed: u32) -> (crate::generate::Tree, crate::generate::TreeTextures) {
    let bytes = crate::generate::tests::Synth::tree().bytes();
    let prepared = crate::generate::Prepared::new(&bytes, Some("leaf.dds"), None, &|_| true)
        .expect("the synthetic definition reads");
    (prepared.grow(seed).expect("it grows"), prepared.textures)
}

#[test]
fn a_variant_hash_is_stable_and_moves_with_the_judged_output() {
    let (tree, textures) = grown(7);
    assert_eq!(
        variant_hash(&tree, &textures),
        variant_hash(&grown(7).0, &textures)
    );
    assert_ne!(
        variant_hash(&tree, &textures),
        variant_hash(&grown(8).0, &textures)
    );

    // One vertex, one texture coordinate, one index, one texture path: each moves it.
    let base = variant_hash(&tree, &textures);
    let mut t = tree.clone();
    t.bark.positions[0][1] += 0.5;
    assert_ne!(variant_hash(&t, &textures), base);
    let mut t = tree.clone();
    t.leaves.uvs[0][0] += 0.25;
    assert_ne!(variant_hash(&t, &textures), base);
    let mut t = tree.clone();
    t.bark.indices.swap(0, 3);
    assert_ne!(variant_hash(&t, &textures), base);
    let mut other = textures.clone();
    other.bark.found = Some("trees\\branches\\other.dds".into());
    assert_ne!(variant_hash(&tree, &other), base);
    // Paths compare without case.
    let mut upper = textures.clone();
    upper.foliage.found = upper.foliage.found.map(|p| p.to_ascii_uppercase());
    assert_eq!(variant_hash(&tree, &upper), base);
}

#[test]
fn a_normal_is_not_part_of_the_judged_output() {
    let (tree, textures) = grown(7);
    let mut t = tree.clone();
    t.bark.normals[0][0] += 0.5;
    assert_eq!(variant_hash(&t, &textures), variant_hash(&tree, &textures));
}

#[test]
fn a_model_hash_ignores_order_and_moves_with_any_variant() {
    let a = variant("Fallout 3", "OakA", 1, 10);
    let b = variant("Fallout 3", "OakA", 2, 20);
    let c = variant("Fallout: New Vegas", "OakA", 1, 10);
    let all = model_hash(&[a.clone(), b.clone(), c.clone()]);
    assert_eq!(all, model_hash(&[c.clone(), a.clone(), b.clone()]));
    assert_ne!(all, model_hash(&[a.clone(), b.clone()]));
    assert_ne!(
        all,
        model_hash(&[a.clone(), variant("Fallout 3", "OakA", 2, 21), c.clone()])
    );
    // A variant that lost its geometry is a change, not an omission.
    let lost = VariantHash { hash: None, ..b };
    assert_ne!(all, model_hash(&[a, lost, c]));
}

#[test]
fn the_ledger_round_trips_and_applies_only_while_the_hash_matches() {
    let mut ledger = Ledger::default();
    ledger
        .record("whiteoak01", Verdict::Approved, "", 0xabc)
        .unwrap();
    ledger
        .record(
            "treekvatchburnt",
            Verdict::Rejected,
            "crown too thin",
            0xdef,
        )
        .unwrap();
    let text = ledger.render();
    assert_eq!(Ledger::parse(&text).unwrap(), ledger);

    assert_eq!(ledger.status("whiteoak01", 0xabc), Status::Approved);
    assert!(ledger.status("whiteoak01", 0xabc).is_approved());
    // Output changed: back to unreviewed, and never approved.
    let stale = ledger.status("whiteoak01", 0xabd);
    assert_eq!(stale, Status::Stale(Verdict::Approved));
    assert!(!stale.is_approved());
    assert_eq!(
        ledger.status("treekvatchburnt", 0xdef),
        Status::Rejected("crown too thin".into())
    );
    assert_eq!(
        ledger.status("treekvatchburnt", 1),
        Status::Stale(Verdict::Rejected)
    );
    assert_eq!(ledger.status("unknown", 0xabc), Status::Unreviewed);
}

#[test]
fn a_verdict_replaces_the_one_before_and_a_bad_one_is_refused() {
    let mut ledger = Ledger::default();
    ledger.record("oak", Verdict::Rejected, "bare", 1).unwrap();
    ledger.record("oak", Verdict::Approved, "", 2).unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger.status("oak", 2), Status::Approved);
    assert!(ledger.record("oak", Verdict::Rejected, "  ", 3).is_err());
    assert!(ledger.record("oak", Verdict::Approved, "why", 3).is_err());
    assert!(ledger.record("Oak", Verdict::Approved, "", 3).is_err());
    assert!(ledger.record("oak", Verdict::Rejected, "a\tb", 3).is_err());
    assert_eq!(
        ledger.status("oak", 2),
        Status::Approved,
        "a refusal changes nothing"
    );
}

#[test]
fn a_ledger_that_cannot_be_trusted_does_not_read() {
    let ok = "oak\tapproved\t0000000000000abc\t";
    assert!(Ledger::parse(ok).is_ok());
    for (bad, line) in [
        ("oak\tapproved\t0000000000000abc", 1),
        ("oak\tmaybe\t0000000000000abc\t", 1),
        ("oak\tapproved\tabc\t", 1),
        ("oak\tapproved\t000000000000000g\t", 1),
        ("oak\trejected\t0000000000000abc\t", 1),
        ("oak\tapproved\t0000000000000abc\tbecause", 1),
        ("Oak\tapproved\t0000000000000abc\t", 1),
        ("# c\n\n".to_owned().as_str(), 0),
    ] {
        match Ledger::parse(bad) {
            Err(e) => assert_eq!(e.line, line, "{bad:?}"),
            Ok(l) => assert_eq!(line, 0, "{bad:?} read as {} entries", l.len()),
        }
    }
    let twice = format!("{ok}\n{ok}");
    assert_eq!(Ledger::parse(&twice).unwrap_err().line, 2);
}

fn record() -> RecordFields {
    RecordFields {
        model: "Trees\\WhiteOak01.spt".into(),
        icon: "WhiteOak01.dds".into(),
        seeds: vec![5, 9],
        cnam: Some([1, 2, 3, 4, 5, 6, 7, 8]),
        obnd: Some([-1, -2, 0, 1, 2, 1567]),
        bnam: Some((900.0, 1400.0)),
        modb: 600.0,
    }
}

#[test]
fn a_fingerprint_moves_with_each_input_and_not_with_a_path_s_case() {
    let def = b"definition bytes";
    let base = fingerprint(def, &record());
    assert_eq!(base, fingerprint(def, &record()));
    assert_ne!(base, fingerprint(b"definition byteZ", &record()));
    let mut r = record();
    r.model = r.model.to_ascii_uppercase();
    r.icon = r.icon.to_ascii_uppercase();
    assert_eq!(fingerprint(def, &r), base, "paths compare without case");

    let edits: [fn(&mut RecordFields); 9] = [
        |r| r.model.push('x'),
        |r| r.icon.push('x'),
        |r| r.seeds.push(1),
        |r| r.seeds.reverse(),
        |r| r.cnam = None,
        |r| r.obnd = None,
        |r| r.obnd.as_mut().unwrap()[5] += 1,
        |r| r.bnam = None,
        |r| r.modb += 1.0,
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut r = record();
        edit(&mut r);
        assert_ne!(fingerprint(def, &r), base, "edit {i}");
    }
}

#[test]
fn the_manifest_round_trips_in_a_fixed_order() {
    let o = |game: &str, id: &str, form: u32, f: u64| Original {
        game: game.into(),
        editor_id: id.into(),
        form_id: form,
        fingerprint: f,
    };
    let forward = Manifest::new(vec![o("Fallout 3", "B", 2, 20), o("Fallout 3", "A", 1, 10)]);
    let backward = Manifest::new(vec![o("Fallout 3", "A", 1, 10), o("Fallout 3", "B", 2, 20)]);
    assert_eq!(forward, backward);
    assert_eq!(forward.render(), backward.render());
    assert_eq!(Manifest::parse(&forward.render()).unwrap(), forward);
    assert!(forward.contains(10) && forward.contains(20) && !forward.contains(11));
    assert_eq!(
        Manifest::parse("Fallout 3\tA\tzz\t0000000000000001")
            .unwrap_err()
            .line,
        1
    );
    assert_eq!(Manifest::parse("a\tb\tc").unwrap_err().line, 1);
}

#[test]
fn the_checked_in_files_read() {
    // Missing files are not an error: they are written by `spt_review`.
    if let Ok(text) = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/review-ledger.tsv"
    )) {
        Ledger::parse(&text).expect("review-ledger.tsv reads");
    }
    if let Ok(text) = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/original-manifest.tsv"
    )) {
        Manifest::parse(&text).expect("original-manifest.tsv reads");
    }
}

#[test]
fn the_generator_version_moves_with_any_model_and_not_with_order() {
    let a = ("oak".to_owned(), 1);
    let b = ("pine".to_owned(), 2);
    let v = generator_version(&[a.clone(), b.clone()]);
    assert_eq!(v, generator_version(&[b.clone(), a.clone()]));
    assert_ne!(v, generator_version(&[a.clone(), ("pine".to_owned(), 3)]));
    assert_ne!(v, generator_version(&[a]));
}

#[test]
fn a_tally_counts_each_status_and_rates_only_current_approvals() {
    let mut tally = Tally::default();
    assert_eq!(tally.approval_rate(), None);
    assert_eq!(
        tally.to_string(),
        "0 of 0 approved, 0 rejected, 0 stale, 0 unreviewed"
    );
    for status in [
        Status::Approved,
        Status::Approved,
        Status::Rejected("too sparse".to_owned()),
        Status::Stale(Verdict::Approved),
        Status::Unreviewed,
    ] {
        tally.add(&status);
    }
    assert_eq!(tally.models(), 5);
    // A stale approval is not an approval (TREE-VER-018).
    assert_eq!(tally.approval_rate(), Some(0.4));
    assert_eq!(
        tally.to_string(),
        "2 of 5 approved (40.0 %), 1 rejected, 1 stale, 1 unreviewed"
    );
}
