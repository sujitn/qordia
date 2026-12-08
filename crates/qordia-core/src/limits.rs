//! Hard caps on sizes and counts (Power of 10, rule 3). Every limit lives here, once.

use core::fmt;

use crate::error::CoreError;

/// A hard cap. Code that accepts external input checks the matching limit and returns
/// [`CoreError::LimitExceeded`] instead of growing without bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Limit {
    /// Largest serialized FDC3 context payload, in bytes (1 MiB).
    ContextPayloadBytes,
    /// Most context listeners registered on one channel.
    ListenersPerChannel,
    /// Most windows open at once for one app.
    WindowsPerApp,
    /// Most modules one desk loads.
    Modules,
    /// Longest module id, in bytes: short enough for its key, prefixed with `module-`, to fit a
    /// 63-byte DNS label.
    ModuleIdLength,
    /// Most entries in each list one module contributes, such as its commands or its settings.
    ContributionsPerModule,
    /// Longest name of a module's setting, in bytes: short enough to name the user's value.
    SettingNameLength,
    /// Most interceptors that see one message, across the desk's modules.
    InterceptorsPerChain,
    /// Largest capacity of any bounded queue.
    QueueDepth,
    /// Longest typed id, in bytes.
    IdLength,
    /// Longest app key, in bytes: short enough for a prefixed 63-byte DNS label.
    AppKeyLength,
    /// Largest platform or module manifest, in bytes (1 MiB).
    ManifestBytes,
    /// Most apps in one manifest.
    Apps,
    /// Most workspaces in one manifest.
    Workspaces,
    /// Most app windows open at once, across all apps.
    Windows,
    /// Longest request path into a static app bundle, in bytes.
    BundlePathBytes,
    /// Most problems one report on a platform or module manifest lists.
    ManifestIssues,
    /// Most redirects one fetch follows.
    Redirects,
    /// Longest desk id (`platform.id`, plus the origin of a manifest from the network).
    DeskIdLength,
    /// Largest file a static app bundle serves, in bytes (32 MiB).
    BundleFileBytes,
    /// Largest desk icon, in bytes (1 MiB).
    IconBytes,
    /// Largest icon of a module's dock item, in bytes.
    DockIconBytes,
    /// Longest error message that crosses a boundary, in characters.
    ErrorMessageChars,
    /// Largest FDC3 message from an app, in bytes: a full context plus room for the envelope.
    MessageBytes,
    /// Most listeners (context, intent and event) one app instance registers.
    ListenersPerInstance,
    /// Most icons, and most screenshots, one app lists.
    ImagesPerApp,
    /// Most app channels on the desk. App channels last as long as the desk.
    AppChannels,
    /// Most private channels open at once, across the desk.
    PrivateChannels,
    /// Most context types one channel keeps (its latest context of each).
    ContextTypesPerChannel,
    /// Most bytes of context one channel keeps (its latest context of each type), so one
    /// full-size context always fits.
    ChannelContextBytes,
    /// Most intents one app handles.
    IntentsPerApp,
    /// Most context types one app accepts for one intent it handles.
    ContextTypesPerIntent,
    /// Most context types one listener lists.
    ContextTypesPerListener,
    /// Most answers the agent owes at once while an app starts or begins to listen, such as
    /// for `open`.
    PendingDeliveries,
    /// Most intent results the agent waits on at once, for apps that raised intents.
    PendingResults,
    /// Most calls that wait at once for the same window to open.
    CallsPerOpeningWindow,
    /// Most messages from one app instance that wait behind its broadcast while the desk's
    /// interceptors look at it.
    MessagesBehindBroadcast,
    /// Most workspaces being saved at once.
    PendingSaves,
    /// Most scopes one app, or the desk, lists.
    Scopes,
    /// Largest answer from a sign-in provider, in bytes (256 KiB).
    ProviderBytes,
    /// Most access tokens kept for reuse, each for its own set of scopes.
    CachedTokens,
    /// Most calls that wait at once for an access token.
    PendingTokens,
    /// Longest key of a saved document, in bytes.
    DocumentKeyBytes,
    /// Largest saved document, in bytes (4 MiB), such as a workspace.
    DocumentBytes,
    /// Largest value an app keeps, under a state key or for one window, in bytes (64 KiB).
    StateBytes,
    /// Most levels of arrays and objects in such a value.
    StateDepth,
    /// Most state keys an app has of its own for one user.
    KeysPerApp,
    /// Most levels of arrays and objects in what a document holds, such as the values of apps in a
    /// workspace. JSON parsers stop at 127.
    DocumentDepth,
    /// Most documents of one kind a user keeps.
    DocumentsPerPlace,
    /// Most documents in one answer of a document store.
    DocumentsPerPage,
    /// Most documents of one kind that wait to reach the state service.
    UnsyncedDocuments,
    /// Most streams of changes that one user has open on a state service.
    LiveStreamsPerUser,
    /// Largest notification an app or module creates, its context included, in bytes (64 KiB).
    NotificationBytes,
    /// Most buttons one notification asks for.
    NotificationButtons,
    /// Most notifications that wait for the notification center's page to listen.
    PendingNotifications,
    /// Most notifications the operating system shows in ten seconds.
    SystemNotifications,
    /// Most bytes of contexts in one snapshot of a desk started with `--dev` (1 MiB). Contexts
    /// past it are left out.
    InspectedContextBytes,
    /// Most entries of what happened lately that a desk started with `--dev` keeps.
    Activity,
}

impl Limit {
    /// Every limit, so tests can hit each one.
    pub const ALL: [Self; 58] = [
        Self::ContextPayloadBytes,
        Self::ListenersPerChannel,
        Self::WindowsPerApp,
        Self::Modules,
        Self::ModuleIdLength,
        Self::ContributionsPerModule,
        Self::SettingNameLength,
        Self::InterceptorsPerChain,
        Self::QueueDepth,
        Self::IdLength,
        Self::AppKeyLength,
        Self::ManifestBytes,
        Self::Apps,
        Self::Workspaces,
        Self::Windows,
        Self::BundlePathBytes,
        Self::ManifestIssues,
        Self::Redirects,
        Self::DeskIdLength,
        Self::BundleFileBytes,
        Self::IconBytes,
        Self::DockIconBytes,
        Self::ErrorMessageChars,
        Self::MessageBytes,
        Self::ListenersPerInstance,
        Self::ImagesPerApp,
        Self::AppChannels,
        Self::PrivateChannels,
        Self::ContextTypesPerChannel,
        Self::ChannelContextBytes,
        Self::IntentsPerApp,
        Self::ContextTypesPerIntent,
        Self::ContextTypesPerListener,
        Self::PendingDeliveries,
        Self::PendingResults,
        Self::CallsPerOpeningWindow,
        Self::MessagesBehindBroadcast,
        Self::PendingSaves,
        Self::Scopes,
        Self::ProviderBytes,
        Self::CachedTokens,
        Self::PendingTokens,
        Self::DocumentKeyBytes,
        Self::DocumentBytes,
        Self::StateBytes,
        Self::KeysPerApp,
        Self::StateDepth,
        Self::DocumentDepth,
        Self::DocumentsPerPlace,
        Self::DocumentsPerPage,
        Self::UnsyncedDocuments,
        Self::LiveStreamsPerUser,
        Self::NotificationBytes,
        Self::NotificationButtons,
        Self::PendingNotifications,
        Self::SystemNotifications,
        Self::InspectedContextBytes,
        Self::Activity,
    ];

    /// The largest allowed value.
    #[must_use]
    pub const fn max(self) -> usize {
        match self {
            Self::ContextPayloadBytes
            | Self::ChannelContextBytes
            | Self::InspectedContextBytes
            | Self::ManifestBytes
            | Self::IconBytes => 1024 * 1024,
            Self::BundleFileBytes => 32 * 1024 * 1024,
            Self::DocumentBytes => 4 * 1024 * 1024,
            Self::StateBytes | Self::NotificationBytes | Self::DockIconBytes => 64 * 1024,
            Self::MessageBytes => 1024 * 1024 + 64 * 1024,
            Self::ListenersPerChannel
            | Self::ListenersPerInstance
            | Self::IdLength
            | Self::Apps
            | Self::Windows
            | Self::PendingResults
            | Self::DocumentKeyBytes
            | Self::DocumentsPerPage
            | Self::UnsyncedDocuments => 256,
            Self::Workspaces
            | Self::AppChannels
            | Self::PrivateChannels
            | Self::Activity
            | Self::ContextTypesPerChannel
            | Self::IntentsPerApp
            | Self::PendingDeliveries
            | Self::Scopes
            | Self::KeysPerApp
            | Self::CachedTokens
            | Self::PendingTokens
            | Self::SettingNameLength => 64,
            Self::ProviderBytes => 256 * 1024,
            Self::WindowsPerApp
            | Self::ContextTypesPerIntent
            | Self::ContextTypesPerListener
            | Self::ContributionsPerModule => 32,
            Self::InterceptorsPerChain => 8,
            Self::ModuleIdLength => 56,
            Self::ImagesPerApp
            | Self::Modules
            | Self::CallsPerOpeningWindow
            | Self::MessagesBehindBroadcast
            | Self::PendingSaves
            | Self::LiveStreamsPerUser
            | Self::PendingNotifications => 16,
            Self::QueueDepth
            | Self::BundlePathBytes
            | Self::ErrorMessageChars
            | Self::DocumentsPerPlace => 1024,
            Self::AppKeyLength => 59,
            Self::ManifestIssues => 20,
            Self::Redirects | Self::SystemNotifications => 5,
            Self::NotificationButtons => 4,
            Self::DeskIdLength | Self::StateDepth => 100,
            Self::DocumentDepth => 120,
        }
    }

    /// A stable snake-case name for messages and logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ContextPayloadBytes => "context_payload_bytes",
            Self::ListenersPerChannel => "listeners_per_channel",
            Self::WindowsPerApp => "windows_per_app",
            Self::Modules => "modules",
            Self::ModuleIdLength => "module_id_length",
            Self::ContributionsPerModule => "contributions_per_module",
            Self::SettingNameLength => "setting_name_length",
            Self::InterceptorsPerChain => "interceptors_per_chain",
            Self::QueueDepth => "queue_depth",
            Self::IdLength => "id_length",
            Self::AppKeyLength => "app_key_length",
            Self::ManifestBytes => "manifest_bytes",
            Self::Apps => "apps",
            Self::Workspaces => "workspaces",
            Self::Windows => "windows",
            Self::BundlePathBytes => "bundle_path_bytes",
            Self::ManifestIssues => "manifest_issues",
            Self::Redirects => "redirects",
            Self::DeskIdLength => "desk_id_length",
            Self::BundleFileBytes => "bundle_file_bytes",
            Self::IconBytes => "icon_bytes",
            Self::DockIconBytes => "dock_icon_bytes",
            Self::ErrorMessageChars => "error_message_chars",
            Self::MessageBytes => "message_bytes",
            Self::ImagesPerApp => "images_per_app",
            Self::AppChannels => "app_channels",
            Self::PrivateChannels => "private_channels",
            Self::ContextTypesPerChannel => "context_types_per_channel",
            Self::ChannelContextBytes => "channel_context_bytes",
            Self::ListenersPerInstance => "listeners_per_instance",
            Self::IntentsPerApp => "intents_per_app",
            Self::ContextTypesPerIntent => "context_types_per_intent",
            Self::ContextTypesPerListener => "context_types_per_listener",
            Self::PendingDeliveries => "pending_deliveries",
            Self::PendingResults => "pending_results",
            Self::CallsPerOpeningWindow => "calls_per_opening_window",
            Self::MessagesBehindBroadcast => "messages_behind_broadcast",
            Self::PendingSaves => "pending_saves",
            Self::Scopes => "scopes",
            Self::ProviderBytes => "provider_bytes",
            Self::CachedTokens => "cached_tokens",
            Self::PendingTokens => "pending_tokens",
            Self::DocumentKeyBytes => "document_key_bytes",
            Self::DocumentBytes => "document_bytes",
            Self::StateBytes => "state_bytes",
            Self::KeysPerApp => "keys_per_app",
            Self::StateDepth => "state_depth",
            Self::DocumentDepth => "document_depth",
            Self::DocumentsPerPlace => "documents_per_place",
            Self::DocumentsPerPage => "documents_per_page",
            Self::UnsyncedDocuments => "unsynced_documents",
            Self::LiveStreamsPerUser => "live_streams_per_user",
            Self::NotificationBytes => "notification_bytes",
            Self::NotificationButtons => "notification_buttons",
            Self::PendingNotifications => "pending_notifications",
            Self::SystemNotifications => "system_notifications",
            Self::InspectedContextBytes => "inspected_context_bytes",
            Self::Activity => "activity",
        }
    }

    /// `text` cut to the cap, in characters.
    #[must_use]
    pub fn cut(self, text: &str) -> String {
        text.chars().take(self.max()).collect()
    }

    /// Checks `actual` against the cap. Reaching the cap exactly is allowed.
    ///
    /// # Errors
    ///
    /// [`CoreError::LimitExceeded`] when `actual` is above [`Limit::max`].
    pub const fn check(self, actual: usize) -> Result<(), CoreError> {
        let max = self.max();
        if actual > max {
            return Err(CoreError::LimitExceeded {
                limit: self,
                max,
                actual,
            });
        }
        Ok(())
    }
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_limit_allows_its_max_and_rejects_one_more() {
        for limit in Limit::ALL {
            let max = limit.max();
            assert_eq!(limit.check(max), Ok(()), "{limit} at max");
            assert_eq!(
                limit.check(max + 1),
                Err(CoreError::LimitExceeded {
                    limit,
                    max,
                    actual: max + 1
                }),
                "{limit} above max"
            );
        }
    }

    #[test]
    fn context_payload_is_one_mebibyte() {
        assert_eq!(Limit::ContextPayloadBytes.max(), 1_048_576);
    }

    #[test]
    fn a_module_key_fits_a_dns_label_after_its_prefix() {
        assert_eq!("module-".len() + Limit::ModuleIdLength.max(), 63);
    }

    #[test]
    fn a_message_fits_a_full_context() {
        assert!(Limit::MessageBytes.max() > Limit::ContextPayloadBytes.max());
    }

    #[test]
    fn names_are_unique_and_displayed() {
        let mut names: Vec<&str> = Limit::ALL.iter().map(|l| l.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Limit::ALL.len());
        assert_eq!(Limit::QueueDepth.to_string(), "queue_depth");
    }
}
