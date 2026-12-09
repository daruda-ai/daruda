//! Workspace-side flow hosting: the Flows page's data, run requests and
//! events, flow files on disk, and the modals that start or answer a run.

pub(in crate::workspace) mod ask_delivery;
pub(in crate::workspace) mod ask_modal;
pub(in crate::workspace) mod browser;
pub(in crate::workspace) mod cache;
pub(in crate::workspace) mod context;
pub(in crate::workspace) mod declared;
pub(in crate::workspace) mod events;
pub(in crate::workspace) mod file_ops;
pub(in crate::workspace) mod history;
pub(in crate::workspace) mod include;
pub(in crate::workspace) mod inputs_modal;
pub(in crate::workspace) mod move_ops;
pub(in crate::workspace) mod navigation;
pub(in crate::workspace) mod ops;
pub(in crate::workspace) mod paths;
pub(in crate::workspace) mod pins;
pub(in crate::workspace) mod request;
pub(in crate::workspace) mod rows;
pub(in crate::workspace) mod runs;
