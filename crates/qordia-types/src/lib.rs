//! Types generated from the JSON Schemas in `schemas/`, the single source of truth.
//!
//! Nothing here is written by hand except this file's re-exports. Regenerate with
//! `cargo xtask codegen`; `cargo xtask check codegen` fails when the output is stale.
#![forbid(unsafe_code)]

pub mod generated;

pub use generated::audit_event_v1;
pub use generated::error_v1::{ErrorCode, PlatformError};
pub use generated::fdc3;
pub use generated::ipc_qordia_choice_cancelled_v1 as choice_cancelled_v1;
pub use generated::ipc_qordia_choice_requested_v1 as choice_requested_v1;
pub use generated::ipc_qordia_command_info_v1::CommandInfo;
pub use generated::ipc_qordia_command_run_v1 as command_run_v1;
pub use generated::ipc_qordia_desk_snapshot_v1 as desk_snapshot_v1;
pub use generated::ipc_qordia_dock_item_info_v1::DockItemInfo;
pub use generated::ipc_qordia_interception_requested_v1 as interception_requested_v1;
pub use generated::ipc_qordia_module_info_v1::ModuleInfo;
pub use generated::ipc_qordia_monitor_v1 as monitor_v1;
pub use generated::ipc_qordia_monitors_changed_v1 as monitors_changed_v1;
pub use generated::ipc_qordia_notification_created_v1 as notification_created_v1;
pub use generated::ipc_qordia_notification_request_v1::NotificationRequest;
pub use generated::ipc_qordia_reserved_edge_v1 as reserved_edge_v1;
pub use generated::ipc_qordia_session_v1 as session_v1;
pub use generated::ipc_qordia_setting_changed_v1 as setting_changed_v1;
pub use generated::ipc_qordia_state_event_v1 as state_event_v1;
pub use generated::ipc_qordia_user_v1::User;
pub use generated::ipc_qordia_windows_v1 as windows_v1;
pub use generated::ipc_qordia_workspace_event_v1 as workspace_event_v1;
pub use generated::ipc_qordia_workspace_info_v1::WorkspaceInfo;
pub use generated::module_manifest_v1;
pub use generated::platform_manifest_v1 as manifest_v1;
pub use generated::policy_settings;
pub use generated::policy_v1;
pub use generated::state_v1;
pub use generated::workspace_v1;
