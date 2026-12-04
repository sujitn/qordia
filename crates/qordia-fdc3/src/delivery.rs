//! A context on its way from the app that sent it to the apps that get it.

use std::io;

use qordia_core::{InstanceId, Limit};
use qordia_types::fdc3::{AppProvidableContextMetadata, ChannelError, Context, ContextMetadata};
use serde_json::Value;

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

impl Agent {
    /// A context `from` sent, with what it `said` about it. The metadata names `from` as the
    /// window registry knows it, whatever the app said.
    ///
    /// # Errors
    ///
    /// `MalformedContext` when [`context_type`] refuses the context, or the two are too large
    /// together.
    pub(crate) fn delivery(
        &self,
        turn: &Turn<'_>,
        from: &InstanceId,
        context: Context,
        said: Option<AppProvidableContextMetadata>,
    ) -> Result<Delivery, ChannelError> {
        let source = self.identify(from).ok_or(ChannelError::AccessDenied)?;
        let context_type = context_type(&context)?.to_owned();
        let said_bytes = said.as_ref().map_or(0, |said| length(&said.0));
        let bytes = length(&context.0).saturating_add(said_bytes);
        Limit::ContextPayloadBytes
            .check(bytes)
            .map_err(|_| ChannelError::MalformedContext)?;
        Ok(Delivery {
            context_type,
            context,
            metadata: codec::context_metadata(turn, source, said),
            bytes,
        })
    }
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

/// The length of `value` as JSON, counted without building the text.
fn length(value: &Value) -> usize {
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    // Writing a JSON value into a counter cannot fail; a failure counts as too large.
    serde_json::to_writer(&mut count, value).map_or(usize::MAX, |()| count.0)
}
