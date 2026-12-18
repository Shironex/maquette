//! The clips row of the inbox checks: the model's clips, and any the send
//! asked for that it came without.

use super::{Check, CheckStatus, check, plural};
use crate::assets::AssetKind;
use crate::inbox::analyse::{GlbReport, RigKind};

/// The clips row: the model's clips, and any the send asked for (`asked`,
/// by name) that it came without.
pub(super) fn clips_check(report: &GlbReport, kind: AssetKind, asked: &[String]) -> Option<Check> {
    let missing: Vec<&str> = asked
        .iter()
        .filter(|c| !report.animations.iter().any(|a| a.eq_ignore_ascii_case(c)))
        .map(String::as_str)
        .collect();
    let without = || {
        format!(
            "The send asked for {} too. Add clips after Accept.",
            missing.join(", ")
        )
    };
    if report.animations.is_empty() {
        let rigged = kind == AssetKind::Character && report.rig != RigKind::None;
        if !rigged && missing.is_empty() {
            return None;
        }
        let detail = if missing.is_empty() {
            "The rig is ready. Add clips in Blender after Accept.".to_string()
        } else {
            format!(
                "The send asked for {}, and none came with the model. Add clips after Accept.",
                missing.join(", ")
            )
        };
        return Some(check(
            "animations",
            CheckStatus::Warning,
            "No animation clips yet",
            detail,
        ));
    }
    let count = plural(
        u32::try_from(report.animations.len()).unwrap_or(u32::MAX),
        "animation",
        "animations",
    );
    Some(if missing.is_empty() {
        check(
            "animations",
            CheckStatus::Pass,
            count,
            report.animations.join(", "),
        )
    } else {
        check(
            "animations",
            CheckStatus::Warning,
            format!("{count}, without {}", missing.join(", ")),
            format!("{}. {}", report.animations.join(", "), without()),
        )
    })
}
