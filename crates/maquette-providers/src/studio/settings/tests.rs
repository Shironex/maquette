use super::*;

fn prop(model: StudioModel) -> TripoStudioSettings {
    let mut s = TripoStudioSettings::from_preset(&TripoPreset::prop(), PresetVariant::Prop);
    s.model = model;
    s
}

#[test]
fn the_preset_maps_to_studio_terms() {
    let character =
        TripoStudioSettings::from_preset(&TripoPreset::character(), PresetVariant::Character);
    assert_eq!(character.model, StudioModel::HdV31);
    assert_eq!(character.face_limit, 50_000);
    assert!(character.delight && character.texture && character.pbr);
    assert!(!character.quad && !character.symmetry);
    let rig = character.rig.expect("a character rigs");
    assert_eq!(rig.topology, StudioTopology::Biped);
    assert_eq!(rig.spec, StudioRigSpec::Mixamo);
    assert_eq!(rig.animations, vec!["preset:idle", "preset:walk"]);
    // The same preset sent as a prop makes no rig.
    let as_prop = TripoStudioSettings::from_preset(&TripoPreset::character(), PresetVariant::Prop);
    assert_eq!(as_prop.rig, None);
}

#[test]
fn api_models_map_to_the_nearest_studio_model() {
    assert_eq!(
        StudioModel::from_api("P1-20260311"),
        StudioModel::SmartMeshP1
    );
    assert_eq!(
        StudioModel::from_api("P2-20260801"),
        StudioModel::SmartMeshP2
    );
    assert_eq!(StudioModel::from_api("v2.5-20250123"), StudioModel::HdV25);
    assert_eq!(StudioModel::from_api("v3.0-20250812"), StudioModel::HdV30);
    assert_eq!(StudioModel::from_api("v3.1-20260211"), StudioModel::HdV31);
    let mut preset = TripoPreset::prop();
    preset.model = "P1-20260311".into();
    preset.face_limit = 40_000;
    preset.geometry_quality = TripoGeometryQuality::Detailed;
    let s = TripoStudioSettings::from_preset(&preset, PresetVariant::Prop);
    assert_eq!(s.face_limit, 0, "over P1's range, so adaptive");
    assert_eq!(s.geometry_quality, TripoGeometryQuality::Standard);
    assert_eq!(studio_problem(&s), None);
}

#[test]
fn the_values_are_the_studio_mcp_ids() {
    let s = prop(StudioModel::SmartMeshP2);
    let value = serde_json::to_value(&s).expect("serialize");
    assert_eq!(value["model"], "Nexus-v2.0-20260801");
    assert_eq!(value["textureQuality"], "standard");
    for model in StudioModel::ALL {
        let text = serde_json::to_value(model).expect("serialize");
        assert_eq!(text, model.id());
    }
    let spec = serde_json::to_value(StudioRigSpec::ActorCore).expect("serialize");
    assert_eq!(spec, "actorcore");
}

#[test]
fn face_limits_follow_each_model_and_topology() {
    let cases = [
        (
            StudioModel::SmartMeshP1,
            false,
            TripoGeometryQuality::Standard,
            20_000,
        ),
        (
            StudioModel::SmartMeshP2,
            true,
            TripoGeometryQuality::Standard,
            25_000,
        ),
        (
            StudioModel::SmartMeshP2,
            false,
            TripoGeometryQuality::Standard,
            50_000,
        ),
        (
            StudioModel::HdV30,
            true,
            TripoGeometryQuality::Standard,
            50_000,
        ),
        (
            StudioModel::HdV30,
            false,
            TripoGeometryQuality::Standard,
            1_000_000,
        ),
        (
            StudioModel::HdV31,
            false,
            TripoGeometryQuality::Standard,
            1_000_000,
        ),
        (
            StudioModel::HdV31,
            false,
            TripoGeometryQuality::Detailed,
            2_000_000,
        ),
        (
            StudioModel::HdV31,
            true,
            TripoGeometryQuality::Detailed,
            50_000,
        ),
    ];
    for (model, quad, geometry, high) in cases {
        let mut s = prop(model);
        s.quad = quad;
        s.geometry_quality = geometry;
        s.face_limit = high;
        assert_eq!(studio_problem(&s), None, "{model:?} quad {quad} at {high}");
        s.face_limit = high + 1;
        assert!(studio_problem(&s).is_some(), "{model:?} quad {quad} over");
        s.face_limit = STUDIO_MIN_FACES - 1;
        assert!(studio_problem(&s).is_some(), "{model:?} under 500");
    }
}

#[test]
fn settings_a_model_does_not_take_are_refused() {
    let mut p1 = prop(StudioModel::SmartMeshP1);
    p1.quad = true;
    assert!(studio_problem(&p1).expect("refused").contains("triangles"));
    let mut hd = prop(StudioModel::HdV31);
    hd.symmetry = true;
    assert!(studio_problem(&hd).expect("refused").contains("symmetry"));
    let mut v30 = prop(StudioModel::HdV30);
    v30.geometry_quality = TripoGeometryQuality::Detailed;
    assert!(studio_problem(&v30).expect("refused").contains("v3.1"));
    let mut p2 = prop(StudioModel::SmartMeshP2);
    p2.symmetry = true;
    p2.quad = true;
    assert_eq!(studio_problem(&p2), None);
}

#[test]
fn clips_are_checked() {
    let mut s =
        TripoStudioSettings::from_preset(&TripoPreset::character(), PresetVariant::Character);
    let rig = s.rig.as_mut().expect("rig");
    rig.animations = vec!["preset:walk".into(), "preset:biped:walk".into()];
    assert!(studio_problem(&s).expect("refused").contains("twice"));
    let rig = s.rig.as_mut().expect("rig");
    rig.animations = (0..6).map(|n| format!("preset:clip{n}")).collect();
    assert!(studio_problem(&s).expect("refused").contains("at most 5"));
    let rig = s.rig.as_mut().expect("rig");
    rig.animations = vec![" preset:walk".into()];
    assert!(studio_problem(&s).is_some());
}

#[test]
fn motion_names_and_studio_ids() {
    assert_eq!(motion_name("preset:walk"), "walk");
    assert_eq!(motion_name("preset:biped:walk"), "walk");
    assert!(is_studio_motion("preset:biped:walk"));
    assert!(!is_studio_motion("preset:walk"));
}

#[test]
fn an_adaptive_face_limit_asks_for_the_budget_within_the_models_range() {
    let cases = [
        // model, quad, budget, faces asked for
        (StudioModel::HdV31, false, 60_000, 60_000),
        (StudioModel::HdV31, true, 60_000, 30_000),
        (StudioModel::HdV31, true, 200_000, 50_000),
        (StudioModel::HdV31, false, 5_000_000, 1_000_000),
        (StudioModel::SmartMeshP1, false, 60_000, 20_000),
        (StudioModel::SmartMeshP2, false, 60_000, 50_000),
        (StudioModel::SmartMeshP2, true, 60_000, 25_000),
        (StudioModel::SmartMeshP2, false, 300, 500),
        // No budget set: the workspace default.
        (StudioModel::HdV30, false, 0, 60_000),
    ];
    for (model, quad, budget, faces) in cases {
        let mut s = prop(model);
        s.quad = quad;
        s.face_limit = 0;
        let filled = s.clone().with_budget(budget);
        assert_eq!(
            filled.face_limit, faces,
            "{model:?} quad {quad} budget {budget}"
        );
        assert_eq!(studio_problem(&filled), None);
    }
    // A face limit already set stays.
    let mut s = prop(StudioModel::HdV31);
    s.face_limit = 8_000;
    assert_eq!(s.with_budget(60_000).face_limit, 8_000);
}
