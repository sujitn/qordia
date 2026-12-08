//! A context on its way from the app that sent it to the apps that get it.

use qordia_core::{InstanceId, Limit, json_length};
use qordia_types::fdc3::{AppProvidableContextMetadata, ChannelError, Context, ContextMetadata};
use serde_json::{Map, Value};

use crate::agent::Agent;
use crate::codec;
use crate::turn::Turn;

/// A context and its metadata. They stay together, so no app gets one without the other.
#[derive(Debug)]
pub(crate) struct Delivery {
    pub(crate) context_type: String,
    pub(crate) context: Context,
    pub(crate) metadata: ContextMetadata,
    /// What the app sent, as JSON: the context and what it said about it.
    pub(crate) bytes: usize,
}

impl Delivery {
    /// `context` with its `metadata`, of which `about` bytes count towards its size.
    ///
    /// # Errors
    ///
    /// `MalformedContext` when [`context_type`] refuses the context, or it is too large.
    pub(crate) fn new(
        context: Context,
        metadata: ContextMetadata,
        about: usize,
    ) -> Result<Self, ChannelError> {
        let context_type = context_type(&context)?.to_owned();
        let bytes = json_length(&context.0).saturating_add(about);
        Limit::ContextPayloadBytes
            .check(bytes)
            .map_err(|_| ChannelError::MalformedContext)?;
        Ok(Self {
            context_type,
            context,
            metadata,
            bytes,
        })
    }
}

impl Agent {
    /// A context `from` sent, with what it `said` about it. The metadata names `from` as the
    /// window registry knows it, whatever the app said.
    ///
    /// # Errors
    ///
    /// As [`Delivery::new`], and `AccessDenied` for an instance nobody knows.
    pub(crate) fn delivery(
        &self,
        turn: &Turn<'_>,
        from: &InstanceId,
        context: Context,
        said: Option<AppProvidableContextMetadata>,
    ) -> Result<Delivery, ChannelError> {
        let source = self.identify(from).ok_or(ChannelError::AccessDenied)?;
        let about = said.as_ref().map_or(0, |said| json_length(&said.0));
        let metadata = codec::context_metadata(turn, source, said);
        Delivery::new(context, metadata, about)
    }
}

/// `value` as a JSON object, or `None` when it is not one.
pub(crate) fn object(value: Value) -> Option<Map<String, Value>> {
    match value {
        Value::Object(fields) => Some(fields),
        _ => None,
    }
}

/// `context` and its `metadata` as JSON objects, as pages hear of them and workspaces keep them.
/// `None` for a context that is not an object.
pub(crate) fn objects(
    context: &Context,
    metadata: &ContextMetadata,
) -> Option<(Map<String, Value>, Map<String, Value>)> {
    let context = object(context.0.clone())?;
    let metadata = object(serde_json::to_value(metadata).ok()?)?;
    Some((context, metadata))
}

/// The type of a context an app sent.
///
/// # Errors
///
/// `MalformedContext` when its `type` is not a non-empty string.
pub(crate) fn context_type(context: &Context) -> Result<&str, ChannelError> {
    let context_type = context.0.get("type").and_then(Value::as_str);
    let context_type = context_type.filter(|t| !t.is_empty());
    context_type.ok_or(ChannelError::MalformedContext)
}
