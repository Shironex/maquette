//! The idempotency key of each step of a Tripo Studio send. The Studio MCP
//! answers a key it has seen with the task it made the first time and
//! never charges twice, so the keys are worked out from the send alone:
//! a restart, or another agent that claims the send after a crash, gets
//! the same keys and recovers the tasks instead of paying again.
//!
//! `maq-<project>-<job>-model`, `-rig` and `-retarget-<motion>`, in lower
//! case letters, digits and `-`, at most 128 characters (the MCP's limit).

use crate::naming::part;

/// The longest key the Studio MCP takes.
pub const MAX_KEY: usize = 128;
const PROJECT_MAX: usize = 40;
const JOB_MAX: usize = 56;
const MOTION_MAX: usize = 16;

/// One step of a Tripo Studio send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step<'a> {
    Model,
    Rig,
    /// Retargeting the motion with this short name (`walk`).
    Retarget(&'a str),
}

/// The key of `step` of the job `job` in `project`.
pub fn idempotency_key(project: &str, job: &str, step: Step<'_>) -> String {
    let base = format!(
        "maq-{}-{}",
        part(project, PROJECT_MAX, "project"),
        part(job, JOB_MAX, "job")
    );
    let key = match step {
        Step::Model => format!("{base}-model"),
        Step::Rig => format!("{base}-rig"),
        Step::Retarget(motion) => {
            format!("{base}-retarget-{}", part(motion, MOTION_MAX, "motion"))
        }
    };
    // The parts are capped so this never cuts; kept as a guard.
    key.chars().take(MAX_KEY).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_name_the_project_job_and_step() {
        assert_eq!(
            idempotency_key("moon-island", "lantern-2", Step::Model),
            "maq-moon-island-lantern-2-model"
        );
        assert_eq!(
            idempotency_key("moon-island", "lantern-2", Step::Rig),
            "maq-moon-island-lantern-2-rig"
        );
        assert_eq!(
            idempotency_key("moon-island", "hero-1", Step::Retarget("walk")),
            "maq-moon-island-hero-1-retarget-walk"
        );
    }

    #[test]
    fn keys_stay_the_same_and_tell_sends_apart() {
        let one = idempotency_key("p", "crate-1", Step::Model);
        assert_eq!(one, idempotency_key("p", "crate-1", Step::Model));
        assert_ne!(one, idempotency_key("p", "crate-2", Step::Model));
        assert_ne!(one, idempotency_key("q", "crate-1", Step::Model));
    }

    #[test]
    fn long_or_odd_ids_are_cut_to_a_safe_key() {
        let project = "A Project Folder Named By Hand With Spaces And Capitals".repeat(3);
        let job = format!("{}-12", "very-long-asset-name".repeat(8));
        let motion = "Some Motion With A Long Name";
        let key = idempotency_key(&project, &job, Step::Retarget(motion));
        assert!(key.len() <= MAX_KEY, "{} characters", key.len());
        assert!(
            key.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "{key}"
        );
        assert!(key.starts_with("maq-"));
        assert_eq!(key, idempotency_key(&project, &job, Step::Retarget(motion)));
        let other = idempotency_key(&project, &format!("{job}3"), Step::Retarget(motion));
        assert_ne!(key, other, "a cut part still keeps its hash");
    }
}
