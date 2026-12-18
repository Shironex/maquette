use super::*;
use crate::presets::{PresetVariant, TripoGeometryQuality, TripoPreset, TripoTextureQuality};
use crate::studio::settings::{StudioRigSpec, StudioRigging};

const NONCE: &str = "00112233445566778899aabbccddeeff";

fn prop(model: StudioModel) -> TripoStudioSettings {
    let mut s = TripoStudioSettings::from_preset(&TripoPreset::prop(), PresetVariant::Prop);
    s.model = model;
    s
}

fn keys(args: &Map<String, Value>) -> Vec<&str> {
    let mut keys: Vec<&str> = args.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|n| PathBuf::from(format!("/work/p/refs/{n}.png")))
        .collect()
}

fn views(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_string()).collect()
}

#[test]
fn hd_v3_1_sends_texture_geometry_and_quad() {
    let mut s = prop(StudioModel::HdV31);
    s.geometry_quality = TripoGeometryQuality::Detailed;
    s.texture_quality = TripoTextureQuality::Detailed;
    s.face_limit = 1_500_000;
    let args = model_args(&s, "k");
    assert_eq!(
        Value::Object(args),
        json!({
            "idempotency_key": "k",
            "family": "hd",
            "model_version": "v3.1-20260211",
            "texture": true,
            "texture_quality": "detailed",
            "pbr": true,
            "delight": true,
            "geometry_quality": "detailed",
            "quad": false,
            "face_limit": 1_500_000,
        })
    );
}

#[test]
fn older_hd_models_get_no_geometry_quality() {
    for model in [StudioModel::HdV30, StudioModel::HdV25] {
        let args = model_args(&prop(model), "k");
        assert!(!args.contains_key("geometry_quality"), "{model:?}");
        assert!(!args.contains_key("symmetry"), "{model:?}");
        assert_eq!(args["family"], json!("hd"));
        assert_eq!(args["model_version"], json!(model.id()));
    }
}

#[test]
fn no_texture_leaves_out_pbr_quality_and_delight() {
    let mut s = prop(StudioModel::HdV31);
    s.texture = false;
    let args = model_args(&s, "k");
    assert_eq!(args["texture"], json!(false));
    for gone in ["pbr", "texture_quality", "delight"] {
        assert!(!args.contains_key(gone), "{gone} goes only with a texture");
    }
}

#[test]
fn parts_are_never_asked_for() {
    for model in StudioModel::ALL {
        let mut s = prop(model);
        s.texture = false;
        let args = model_args(&s, "k");
        assert!(!args.contains_key("generate_parts"));
        assert!(!args.contains_key("segmentation_granularity"));
    }
}

#[test]
fn smart_mesh_p1_is_triangles_without_symmetry() {
    let mut s = prop(StudioModel::SmartMeshP1);
    s.face_limit = 20_000;
    let args = model_args(&s, "k");
    assert_eq!(
        keys(&args),
        vec![
            "delight",
            "face_limit",
            "family",
            "idempotency_key",
            "model_version",
            "pbr",
            "texture",
            "texture_quality"
        ]
    );
    assert_eq!(args["family"], json!("smart_mesh"));
    assert_eq!(args["model_version"], json!("Nexus-v1.0-20260214"));
}

#[test]
fn smart_mesh_p2_takes_quad_and_symmetry() {
    let mut s = prop(StudioModel::SmartMeshP2);
    s.quad = true;
    s.symmetry = true;
    let args = model_args(&s, "k");
    assert_eq!(args["quad"], json!(true));
    assert_eq!(args["symmetry"], json!(true));
    assert!(!args.contains_key("geometry_quality"));
    assert!(!args.contains_key("face_limit"), "0 is left out");
}

#[test]
fn front_and_another_view_go_as_multiview() {
    let s = prop(StudioModel::HdV31);
    let plan = plan(
        "p",
        "hero-1",
        NONCE,
        &s,
        &paths(&["front", "left", "back"]),
        &views(&["front", "left", "back"]),
    );
    assert_eq!(plan.model.tool, MULTIVIEW_TO_MODEL);
    assert_eq!(plan.model.fill, vec!["front", "left", "back"]);
    assert_eq!(plan.views.len(), 3);
    assert_eq!(plan.views[1].path, PathBuf::from("/work/p/refs/left.png"));
    assert_eq!(plan.views[1].content_type, "image/png");
    let key = idempotency_key("p", "hero-1", NONCE, Step::Model);
    assert_eq!(plan.model.idempotency_key, key);
    assert_eq!(plan.model.args["idempotency_key"], json!(key));
}

#[test]
fn one_image_or_no_front_goes_as_image_to_model() {
    let s = prop(StudioModel::HdV31);
    let single = plan(
        "p",
        "a-1",
        NONCE,
        &s,
        &paths(&["front"]),
        &views(&["front"]),
    );
    assert_eq!(single.model.tool, IMAGE_TO_MODEL);
    assert_eq!(single.model.fill, vec!["image_key"]);
    // Multiview needs the front: without one, the first image goes alone.
    let no_front = plan(
        "p",
        "a-1",
        NONCE,
        &s,
        &paths(&["left", "back"]),
        &views(&["left", "back"]),
    );
    assert_eq!(no_front.model.tool, IMAGE_TO_MODEL);
    assert_eq!(no_front.views.len(), 1);
    assert_eq!(no_front.views[0].view, "left");
    // A front with only "other" views is one image too.
    let other = plan(
        "p",
        "a-1",
        NONCE,
        &s,
        &paths(&["front", "detail"]),
        &views(&["front", "other"]),
    );
    assert_eq!(other.model.tool, IMAGE_TO_MODEL);
}

#[test]
fn the_rig_and_each_clip_get_their_own_call_and_key() {
    let mut s =
        TripoStudioSettings::from_preset(&TripoPreset::character(), PresetVariant::Character);
    s.rig = Some(StudioRigging {
        topology: StudioTopology::Biped,
        spec: StudioRigSpec::ActorCore,
        animations: vec!["preset:idle".into(), "preset:biped:walk".into()],
    });
    let plan = plan(
        "p",
        "hero-1",
        NONCE,
        &s,
        &paths(&["front"]),
        &views(&["front"]),
    );
    let rig = plan.rig.expect("a rig call");
    assert_eq!(rig.tool, RIG_MODEL);
    assert_eq!(
        Value::Object(rig.args),
        json!({ "idempotency_key": idempotency_key("p", "hero-1", NONCE, Step::Rig), "topology": "biped", "spec": "actorcore" })
    );
    assert_eq!(rig.fill, vec!["source_model_id"]);
    assert_eq!(plan.retarget.len(), 2);
    let idle = &plan.retarget[0];
    assert_eq!(
        idle.call.idempotency_key,
        idempotency_key("p", "hero-1", NONCE, Step::Retarget("idle"))
    );
    assert_eq!(idle.call.fill, vec!["source_model_id", "motion_id"]);
    assert_eq!(
        idle.lookup,
        Some(MotionLookup {
            topology: StudioTopology::Biped,
            name: "idle".into()
        })
    );
    let walk = &plan.retarget[1];
    assert_eq!(walk.call.args["motion_id"], json!("preset:biped:walk"));
    assert_eq!(walk.call.args["motion_source"], json!("preset"));
    assert_eq!(walk.lookup, None);
    // Each clip says where its file comes from for the delivery.
    assert!(walk.clip_from.contains("retarget_result.download_url"));
    assert!(walk.clip_from.contains("deliver_studio_model"));
}

#[test]
fn a_prop_has_no_rig_calls() {
    let plan = plan(
        "p",
        "crate-1",
        NONCE,
        &prop(StudioModel::HdV31),
        &paths(&["front"]),
        &views(&["front"]),
    );
    assert!(plan.rig.is_none());
    assert!(plan.retarget.is_empty());
}
