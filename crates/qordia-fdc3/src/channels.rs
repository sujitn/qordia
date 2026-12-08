//! Every channel: the eight user channels, app channels and private channels, in one
//! namespace of ids.

use std::collections::{BTreeMap, BTreeSet};
use std::mem;

use qordia_core::{InstanceId, Limit};
use qordia_types::fdc3::{self, ChannelError, ChannelType, DisplayMetadata};

use crate::channel::{Channel, Kind};

/// The FDC3 recommended user channels: id, name, colour and glyph.
const USER_CHANNELS: [(&str, &str, &str, &str); 8] = [
    ("fdc3.channel.1", "Channel 1", "red", "1"),
    ("fdc3.channel.2", "Channel 2", "orange", "2"),
    ("fdc3.channel.3", "Channel 3", "yellow", "3"),
    ("fdc3.channel.4", "Channel 4", "green", "4"),
    ("fdc3.channel.5", "Channel 5", "cyan", "5"),
    ("fdc3.channel.6", "Channel 6", "blue", "6"),
    ("fdc3.channel.7", "Channel 7", "magenta", "7"),
    ("fdc3.channel.8", "Channel 8", "purple", "8"),
];

#[derive(Debug)]
pub(crate) struct Channels {
    channels: BTreeMap<String, Channel>,
}

impl Channels {
    /// The user channels, and no others.
    pub(crate) fn new() -> Self {
        let user = USER_CHANNELS.map(|(id, ..)| (id.to_owned(), Channel::new(Kind::User)));
        Self {
            channels: user.into_iter().collect(),
        }
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Channel> {
        self.channels.get(id)
    }

    pub(crate) fn get_mut(&mut self, id: &str) -> Option<&mut Channel> {
        self.channels.get_mut(id)
    }

    /// Whether `id` is a user channel.
    pub(crate) fn is_user(&self, id: &str) -> bool {
        self.get(id)
            .is_some_and(|channel| matches!(channel.kind, Kind::User))
    }

    /// Every channel, by id.
    pub(crate) fn all(&self) -> impl Iterator<Item = (&str, &Channel)> {
        let channels = self.channels.iter();
        channels.map(|(id, channel)| (id.as_str(), channel))
    }

    /// The user and app channels, which every instance may use.
    pub(crate) fn shared(&self) -> impl Iterator<Item = (&str, &Channel)> {
        self.all().filter(|(_, channel)| channel.is_shared())
    }

    /// The channel `id` when it exists and `instance` may use it.
    ///
    /// # Errors
    ///
    /// `NoChannelFound` when there is no such channel, and `AccessDenied` when it is another
    /// instance's private channel.
    pub(crate) fn usable(&self, id: &str, instance: &InstanceId) -> Result<&Channel, ChannelError> {
        let channel = self.get(id).ok_or(ChannelError::NoChannelFound)?;
        if channel.admits(instance) {
            Ok(channel)
        } else {
            Err(ChannelError::AccessDenied)
        }
    }

    /// Forgets every context on a user or app channel.
    pub(crate) fn clear(&mut self) {
        let channels = self.channels.values_mut();
        for channel in channels.filter(|channel| channel.is_shared()) {
            channel.clear(None);
        }
    }

    /// The user channels, in order.
    pub(crate) fn user_channels() -> Vec<fdc3::Channel> {
        USER_CHANNELS
            .iter()
            .map(|(id, ..)| describe(id, &Kind::User))
            .collect()
    }

    /// The app channel `id`, created when it does not exist. A user channel id gives the user
    /// channel.
    ///
    /// # Errors
    ///
    /// `AccessDenied` for a private channel's id, and `CreationFailed` for an empty or overlong
    /// id or when the desk holds [`Limit::AppChannels`] app channels.
    pub(crate) fn get_or_create(&mut self, id: &str) -> Result<fdc3::Channel, ChannelError> {
        if let Some(channel) = self.get(id) {
            return match channel.kind {
                Kind::Private(_) => Err(ChannelError::AccessDenied),
                ref kind => Ok(describe(id, kind)),
            };
        }
        if id.is_empty() || Limit::IdLength.check(id.len()).is_err() {
            return Err(ChannelError::CreationFailed);
        }
        self.add(id.to_owned(), Kind::App)?;
        Ok(describe(id, &Kind::App))
    }

    /// A new private channel `id`, with `creator` its only member.
    ///
    /// # Errors
    ///
    /// `CreationFailed` when a channel `id` exists, or the desk holds
    /// [`Limit::PrivateChannels`] private channels.
    pub(crate) fn create_private(
        &mut self,
        id: String,
        creator: InstanceId,
    ) -> Result<fdc3::Channel, ChannelError> {
        let kind = Kind::Private(BTreeSet::from([creator]));
        let channel = describe(&id, &kind);
        self.add(id, kind)?;
        Ok(channel)
    }

    /// Adds an app or private channel under the cap for its kind.
    fn add(&mut self, id: String, kind: Kind) -> Result<(), ChannelError> {
        let limit = match kind {
            Kind::Private(_) => Limit::PrivateChannels,
            Kind::User | Kind::App => Limit::AppChannels,
        };
        let same_kind = |c: &&Channel| mem::discriminant(&c.kind) == mem::discriminant(&kind);
        let held = self.channels.values().filter(same_kind).count();
        limit
            .check(held + 1)
            .map_err(|_| ChannelError::CreationFailed)?;
        if self.channels.contains_key(&id) {
            return Err(ChannelError::CreationFailed);
        }
        self.channels.insert(id, Channel::new(kind));
        Ok(())
    }

    /// The private channels `instance` is a member of.
    pub(crate) fn memberships(&self, instance: &InstanceId) -> Vec<String> {
        let channels = self.channels.iter();
        let member = channels.filter(|(_, channel)| channel.is_member(instance));
        member.map(|(id, _)| id.clone()).collect()
    }

    /// Makes `instance` a member of the private channel `id`, as an intent result that hands
    /// the channel over does.
    pub(crate) fn admit(&mut self, id: &str, instance: InstanceId) {
        if let Some(Kind::Private(members)) = self.channels.get_mut(id).map(|c| &mut c.kind) {
            members.insert(instance);
        }
    }

    /// Takes `instance` out of the private channel `id`, and removes the channel once it has
    /// no members left.
    pub(crate) fn leave(&mut self, id: &str, instance: &InstanceId) {
        let Some(Kind::Private(members)) = self.channels.get_mut(id).map(|c| &mut c.kind) else {
            return;
        };
        members.remove(instance);
        if members.is_empty() {
            self.channels.remove(id);
        }
    }
}

/// How FDC3 describes channel `id`.
pub(crate) fn describe(id: &str, kind: &Kind) -> fdc3::Channel {
    let (type_, display_metadata) = match kind {
        Kind::User => (ChannelType::User, user_display(id)),
        Kind::App => (ChannelType::App, None),
        Kind::Private(_) => (ChannelType::Private, None),
    };
    fdc3::Channel {
        id: id.to_owned(),
        type_,
        display_metadata,
    }
}

fn user_display(id: &str) -> Option<DisplayMetadata> {
    let (_, name, color, glyph) = USER_CHANNELS.iter().find(|(user, ..)| *user == id)?;
    Some(DisplayMetadata {
        name: Some((*name).to_owned()),
        color: Some((*color).to_owned()),
        glyph: Some((*glyph).to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_and_private_channels_have_caps_of_their_own() {
        let mut channels = Channels::new();
        let creator = InstanceId::parse("i1").unwrap();
        let private = |channels: &mut Channels, n: usize| {
            channels.create_private(format!("p{n}"), creator.clone())
        };
        for n in 0..Limit::AppChannels.max() {
            channels.get_or_create(&format!("app{n}")).unwrap();
        }
        let full = channels.get_or_create("one-more").unwrap_err();
        assert_eq!(full, ChannelError::CreationFailed);
        // An existing channel is still found.
        assert!(channels.get_or_create("app0").is_ok());
        for n in 0..Limit::PrivateChannels.max() {
            private(&mut channels, n).unwrap();
        }
        let full = private(&mut channels, Limit::PrivateChannels.max());
        assert_eq!(full.unwrap_err(), ChannelError::CreationFailed);
        channels.leave("p0", &creator);
        assert!(private(&mut channels, 0).is_ok());
    }

    #[test]
    fn a_private_channel_never_takes_an_existing_id() {
        let mut channels = Channels::new();
        let creator = InstanceId::parse("i1").unwrap();
        channels.get_or_create("trades").unwrap();
        for id in ["trades", "fdc3.channel.1"] {
            let taken = channels.create_private(id.to_owned(), creator.clone());
            assert_eq!(taken.unwrap_err(), ChannelError::CreationFailed);
        }
        assert!(matches!(channels.get("trades").unwrap().kind, Kind::App));
    }

    #[test]
    fn private_channels_admit_members_only_and_go_with_the_last() {
        let mut channels = Channels::new();
        let (a, b) = (
            InstanceId::parse("a").unwrap(),
            InstanceId::parse("b").unwrap(),
        );
        channels.create_private("p".to_owned(), a.clone()).unwrap();
        assert!(channels.usable("p", &a).is_ok());
        assert_eq!(
            channels.usable("p", &b).unwrap_err(),
            ChannelError::AccessDenied
        );
        assert_eq!(
            channels.get_or_create("p").unwrap_err(),
            ChannelError::AccessDenied
        );
        assert_eq!(channels.memberships(&a), ["p"]);
        channels.leave("p", &a);
        assert_eq!(
            channels.usable("p", &a).unwrap_err(),
            ChannelError::NoChannelFound
        );
    }

    #[test]
    fn a_user_channel_id_gives_the_user_channel_and_bad_ids_fail() {
        let mut channels = Channels::new();
        let user = channels.get_or_create("fdc3.channel.1").unwrap();
        assert_eq!(user.type_, ChannelType::User);
        assert_eq!(
            channels.get_or_create("").unwrap_err(),
            ChannelError::CreationFailed
        );
        let long = "c".repeat(Limit::IdLength.max() + 1);
        assert_eq!(
            channels.get_or_create(&long).unwrap_err(),
            ChannelError::CreationFailed
        );
        assert!(channels.get_or_create(&long[1..]).is_ok());
    }
}
