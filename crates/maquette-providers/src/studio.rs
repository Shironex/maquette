//! Tripo Studio, driven by an agent. Maquette cannot sign in to the Tripo
//! Studio MCP itself (its OAuth server takes no new clients), so a
//! connected agent that has the Studio MCP makes the calls: it claims a
//! send through Maquette's own MCP, uploads the refs, runs the Studio
//! tasks with the arguments and idempotency keys worked out here, reports
//! each task, and delivers the GLB it downloaded. Maquette keeps the
//! queue, the settings, the ledger, the inbox and its checks.
//!
//! - [`settings`]: what a send asks for, in the Studio MCP's own values;
//! - [`args`]: the exact calls, by Tripo's rules;
//! - [`keys`]: one idempotency key per step, the same on every retry;
//! - [`credits`]: the reference estimate, shared with By hand on Tripo;
//! - [`run`]: the tasks an agent reported, saved with the job.
//!
//! The job side (claim, report, deliver, fail) is in `jobs::agent`.

pub mod args;
pub mod credits;
pub mod keys;
pub mod run;
pub mod settings;

pub use run::{AgentRun, StudioStep, StudioStepKind, StudioTaskStatus};
pub use settings::{
    StudioModel, StudioRigSpec, StudioRigging, StudioTopology, TripoStudioSettings, studio_problem,
};
