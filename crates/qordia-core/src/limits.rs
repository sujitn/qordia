//! Hard caps on sizes and counts (Power of 10, rule 3). Every limit lives here, once.

use crate::error::CoreError;

mod name;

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
    /// Most roles a desk grants.
    Roles,
    /// Most values of the provider's claim that grant one role.
    ValuesPerRole,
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
    /// Most entries in one list of policy, such as `AllowedManifestUrls`.
    PolicyEntries,
    /// Largest entry in a list of policy, in bytes.
    PolicyEntryBytes,
    /// Largest signature of a desk's manifest (`qordia.json.jws`), in bytes: room for a header
    /// whose place is as long as an entry of policy, even escaped.
    SignatureBytes,
    /// Largest file of policy, JSON or a property list, in bytes (1 MiB).
    PolicyBytes,
    /// Largest module pinned by its integrity, in bytes: its `.tgz`, and what that unpacks to,
    /// the headers of its files included (32 MiB).
    ModuleBytes,
    /// Most files and folders in a module's `.tgz`.
    ModuleFiles,
    /// Most certificates from the user's store weighed when a server asks for a client
    /// certificate.
    ClientCertificates,
    /// Most connections through the desk's tunnel at once: well above what its clients keep open.
    Tunnels,
    /// Largest head of a request to the tunnel, or of a proxy's answer, in bytes.
    ProxyHeadBytes,
    /// Largest body of a proxy's refusal, which the tunnel reads past, in bytes.
    ProxyRefusalBytes,
    /// Most proxies tried in turn for one connection.
    ProxiesPerAnswer,
    /// Most requests sent to one proxy to open one tunnel: one, two to sign in with Negotiate,
    /// and two with NTLM when the proxy refuses that.
    ProxyRequests,
    /// Most entries of Windows' proxy bypass list weighed.
    ProxyBypassEntries,
    /// Most servers whose proxies the desk keeps, as Windows named them.
    CachedRoutes,
    /// Most connections waiting at once for Windows to name a server's proxies. Past them, a
    /// connection takes the fixed proxies.
    ProxyLookups,
    /// Most audit records of one type about one app or module in a minute. Past them, one record
    /// at the end of the minute counts the rest.
    AuditRepeats,
    /// Most apps and modules whose audit records are being counted at once. Past them, records
    /// about others are not held back.
    AuditSubjects,
    /// Largest audit file. Past it, a run's records go on in a new file.
    AuditFileBytes,
    /// Largest the audit folder grows. Past it, the oldest files go.
    AuditFolderBytes,
    /// Most files the audit folder holds. Past them, the oldest go.
    AuditFiles,
}

impl Limit {
    /// Every limit, so tests can hit each one.
    pub const ALL: [Self; 80] = [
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
        Self::Roles,
        Self::ValuesPerRole,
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
        Self::PolicyEntries,
        Self::PolicyEntryBytes,
        Self::SignatureBytes,
        Self::PolicyBytes,
        Self::ModuleBytes,
        Self::ModuleFiles,
        Self::ClientCertificates,
        Self::Tunnels,
        Self::ProxyHeadBytes,
        Self::ProxyRefusalBytes,
        Self::ProxiesPerAnswer,
        Self::ProxyRequests,
        Self::ProxyBypassEntries,
        Self::CachedRoutes,
        Self::ProxyLookups,
        Self::AuditRepeats,
        Self::AuditSubjects,
        Self::AuditFileBytes,
        Self::AuditFolderBytes,
        Self::AuditFiles,
    ];

    /// The largest allowed value.
    #[must_use]
    pub const fn max(self) -> usize {
        match self.size() {
            0 => self.count(),
            size => size,
        }
    }

    /// The cap of a limit on a size, in bytes or characters, or 0 for one on a count.
    const fn size(self) -> usize {
        match self {
            Self::ContextPayloadBytes
            | Self::ChannelContextBytes
            | Self::InspectedContextBytes
            | Self::ManifestBytes
            | Self::IconBytes
            | Self::PolicyBytes
            | Self::ProxyRefusalBytes => 1024 * 1024,
            Self::AuditFolderBytes => 64 * 1024 * 1024,
            Self::BundleFileBytes | Self::ModuleBytes => 32 * 1024 * 1024,
            Self::AuditFileBytes => 8 * 1024 * 1024,
            Self::DocumentBytes => 4 * 1024 * 1024,
            Self::StateBytes | Self::NotificationBytes | Self::DockIconBytes => 64 * 1024,
            Self::MessageBytes => 1024 * 1024 + 64 * 1024,
            Self::ProviderBytes => 256 * 1024,
            Self::SignatureBytes | Self::ProxyHeadBytes => 16 * 1024,
            Self::PolicyEntryBytes => 4096,
            Self::BundlePathBytes | Self::ErrorMessageChars => 1024,
            Self::IdLength | Self::DocumentKeyBytes => 256,
            Self::DeskIdLength => 100,
            Self::SettingNameLength => 64,
            Self::AppKeyLength => 59,
            Self::ModuleIdLength => 56,
            _ => 0,
        }
    }

    /// The cap of a limit on a count, or 0 for one on a size. Each limit is in one table, and a
    /// test checks that each has a cap.
    const fn count(self) -> usize {
        match self {
            Self::QueueDepth | Self::DocumentsPerPlace | Self::ProxyBypassEntries => 1024,
            Self::PolicyEntries | Self::ModuleFiles | Self::AuditFiles => 1000,
            Self::ListenersPerChannel
            | Self::ListenersPerInstance
            | Self::Apps
            | Self::Windows
            | Self::PendingResults
            | Self::DocumentsPerPage
            | Self::UnsyncedDocuments
            | Self::Tunnels
            | Self::CachedRoutes
            | Self::AuditSubjects => 256,
            Self::DocumentDepth => 120,
            Self::StateDepth | Self::ClientCertificates => 100,
            Self::Workspaces
            | Self::AppChannels
            | Self::PrivateChannels
            | Self::Activity
            | Self::ContextTypesPerChannel
            | Self::IntentsPerApp
            | Self::PendingDeliveries
            | Self::Scopes
            | Self::ValuesPerRole
            | Self::KeysPerApp
            | Self::CachedTokens
            | Self::PendingTokens => 64,
            Self::WindowsPerApp
            | Self::ContextTypesPerIntent
            | Self::ContextTypesPerListener
            | Self::ContributionsPerModule
            | Self::Roles => 32,
            Self::ManifestIssues => 20,
            Self::ImagesPerApp
            | Self::Modules
            | Self::CallsPerOpeningWindow
            | Self::MessagesBehindBroadcast
            | Self::PendingSaves
            | Self::LiveStreamsPerUser
            | Self::PendingNotifications
            | Self::ProxyLookups => 16,
            Self::InterceptorsPerChain | Self::ProxiesPerAnswer => 8,
            Self::AuditRepeats => 10,
            Self::Redirects | Self::SystemNotifications | Self::ProxyRequests => 5,
            Self::NotificationButtons => 4,
            _ => 0,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_limit_is_in_one_table() {
        for limit in Limit::ALL {
            assert!((limit.size() == 0) != (limit.count() == 0), "{limit}");
        }
    }
}
