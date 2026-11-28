//! The idempotency key of each step of a Tripo Studio send. The Studio MCP
//! answers a key it has seen with the task it made the first time and
//! never charges twice, so a key must name one send for good and no other.
//!
//! A job id alone does not: ids are reused once a finished send is cleared
//! or pruned, two projects can join into the same text with `-`, and two
//! workspaces can share one Tripo account. So every send carries a random
//! nonce, made when the send is created and saved with the job. The key is
//! `maq-<project>-<job>-<hash>-<step>`: short readable prefixes, a hash of
//! the project, the job id and the nonce, then `model`, `rig` or
//! `retarget-<motion>`, in lower case letters, digits and `-`, at most 128
//! characters (the MCP's limit).
//!
//! The nonce is saved, so a restart, a claim again and a takeover keep the
//! keys and recover the tasks already made. A retry or a redo is a new send
//! with a new nonce and so new keys, which is right: replaying the key of a
//! failed task returns that failed task. A send that has failed is never
//! claimed again, so its nonce is never used after its failure.

use sha2::{Digest, Sha256};

use crate::naming::part;

/// The longest key the Studio MCP takes.
pub const MAX_KEY: usize = 128;
const PROJECT_MAX: usize = 14;
const JOB_MAX: usize = 22;
const MOTION_MAX: usize = 16;
/// Hex characters of the hash (64 bits).
const HASH_LEN: usize = 16;
/// Random bytes in a nonce (128 bits).
const NONCE_BYTES: usize = 16;

/// One step of a Tripo Studio send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step<'a> {
    Model,
    Rig,
    /// Retargeting the motion with this short name (`walk`).
    Retarget(&'a str),
}

/// A fresh random nonce for a send: 32 hex characters.
pub fn new_nonce() -> String {
    let mut bytes = [0u8; NONCE_BYTES];
    if getrandom::fill(&mut bytes).is_err() {
        // No system randomness: time and a counter still tell two sends of
        // this run apart, and the key is hashed with the project and job.
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let seed = format!(
            "{}-{}-{:?}",
            maquette_base::history::now_ms().to_bits(),
            COUNT.fetch_add(1, Ordering::Relaxed),
            std::thread::current().id()
        );
        bytes.copy_from_slice(&Sha256::digest(seed.as_bytes())[..NONCE_BYTES]);
    }
    hex::encode(bytes)
}

/// The key of `step` of the send `job` of `project`, made with `nonce`.
pub fn idempotency_key(project: &str, job: &str, nonce: &str, step: Step<'_>) -> String {
    let mut hasher = Sha256::new();
    // Each part is length prefixed, so no two sets of parts join alike.
    for field in [project, job, nonce] {
        hasher.update((field.len() as u64).to_le_bytes());
        hasher.update(field.as_bytes());
    }
    let hash = hex::encode(hasher.finalize());
    let base = format!(
        "maq-{}-{}-{}",
        part(project, PROJECT_MAX, "project"),
        part(job, JOB_MAX, "job"),
        &hash[..HASH_LEN]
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

    const NONCE: &str = "00112233445566778899aabbccddeeff";

    fn key(project: &str, job: &str, nonce: &str) -> String {
        idempotency_key(project, job, nonce, Step::Model)
    }

    #[test]
    fn keys_name_the_project_job_and_step() {
        let model = key("moon-island", "lantern-2", NONCE);
        assert!(model.starts_with("maq-moon-island-lantern-2-"), "{model}");
        assert!(model.ends_with("-model"), "{model}");
        let rig = idempotency_key("moon-island", "lantern-2", NONCE, Step::Rig);
        assert!(rig.ends_with("-rig"), "{rig}");
        let walk = idempotency_key("moon-island", "hero-1", NONCE, Step::Retarget("walk"));
        assert!(walk.ends_with("-retarget-walk"), "{walk}");
        assert_ne!(model, rig);
    }

    #[test]
    fn keys_stay_the_same_and_tell_sends_apart() {
        let one = key("p", "crate-1", NONCE);
        assert_eq!(one, key("p", "crate-1", NONCE));
        assert_ne!(one, key("p", "crate-2", NONCE));
        assert_ne!(one, key("q", "crate-1", NONCE));
    }

    #[test]
    fn a_reused_job_id_with_a_new_nonce_gets_a_new_key() {
        let first = key("p", "crate-1", &new_nonce());
        let again = key("p", "crate-1", &new_nonce());
        assert_ne!(first, again);
    }

    #[test]
    fn parts_that_join_alike_still_differ() {
        // project moon + job island-lantern-1 against project moon-island
        // + job lantern-1: both read `moon-island-lantern-1`.
        let a = key("moon", "island-lantern-1", NONCE);
        let b = key("moon-island", "lantern-1", NONCE);
        assert_ne!(a, b);
    }

    #[test]
    fn nonces_are_random_and_hex() {
        let one = new_nonce();
        assert_eq!(one.len(), 2 * NONCE_BYTES);
        assert!(one.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(one, new_nonce());
    }

    #[test]
    fn long_or_odd_ids_are_cut_to_a_safe_key() {
        let project = "A Project Folder Named By Hand With Spaces And Capitals".repeat(3);
        let job = format!("{}-12", "very-long-asset-name".repeat(8));
        let motion = "Some Motion With A Long Name";
        let key = idempotency_key(&project, &job, NONCE, Step::Retarget(motion));
        assert!(key.len() <= MAX_KEY, "{} characters", key.len());
        assert!(
            key.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "{key}"
        );
        assert!(key.starts_with("maq-"));
        assert_eq!(
            key,
            idempotency_key(&project, &job, NONCE, Step::Retarget(motion))
        );
        let other = idempotency_key(&project, &format!("{job}3"), NONCE, Step::Retarget(motion));
        assert_ne!(key, other, "a cut part still keeps its hash");
    }
}
