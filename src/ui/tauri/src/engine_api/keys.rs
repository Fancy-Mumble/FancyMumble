//! Who holds the key of a channel whose history is sealed, and taking that
//! key over: what the web client's `query_key_holders`, `get_key_holders`
//! and `key_takeover` commands do, for a view that is not the web page.

use mumble_protocol::proto::mumble_tcp::pchat_key_holder_report::KeyTakeoverMode;

use super::EngineHandle;

/// Somebody who holds the key of a channel whose history is sealed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyHolderInfo {
    /// Their certificate's hash: who they are, wherever they are.
    pub hash: String,
    /// Their name, as last known.
    pub name: String,
    /// Whether they are connected now.
    pub online: bool,
}

/// How a key takeover goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takeover {
    /// Delete everything the server keeps of the channel, and take the key.
    FullWipe,
    /// Take the key, and keep what was said.
    KeyOnly,
}

impl EngineHandle {
    /// Who holds the key of `channel`, as the server last said.
    #[must_use]
    pub fn key_holders(&self, channel: u32) -> Vec<KeyHolderInfo> {
        self.state
            .inner
            .snapshot()
            .lock()
            .map(|shared| {
                shared
                    .pchat_ctx
                    .key_holders
                    .get(&channel)
                    .map(|holders| {
                        holders
                            .iter()
                            .map(|holder| KeyHolderInfo {
                                hash: holder.cert_hash.clone(),
                                name: holder.name.clone(),
                                online: holder.is_online,
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    }

    /// Ask the server who holds the key of `channel`. The answer arrives as
    /// [`super::EngineEvent::KeyHolders`].
    ///
    /// # Errors
    ///
    /// When not connected, or the question could not be sent.
    pub async fn query_key_holders(&self, channel: u32) -> Result<(), String> {
        let handle = {
            let session = self.state.inner.snapshot();
            let shared = session.lock().map_err(|error| error.to_string())?;
            shared
                .conn
                .client_handle
                .clone()
                .ok_or("not connected")?
        };
        let query = mumble_protocol::proto::mumble_tcp::PchatKeyHoldersQuery {
            channel_id: Some(channel),
        };
        handle
            .send(mumble_protocol::command::SendPchatKeyHoldersQuery { query })
            .await
            .map_err(|error| format!("send failed: {error}"))
    }

    /// Take the key of `channel` over, as `how` says. The server lets only
    /// somebody it grants the key-owner right do this. Call it on the
    /// engine's runtime: what it sends goes out from there.
    pub fn take_key_over(&self, channel: u32, how: Takeover) {
        let mode = match how {
            Takeover::FullWipe => KeyTakeoverMode::FullWipe,
            Takeover::KeyOnly => KeyTakeoverMode::KeyOnly,
        };
        crate::state::pchat::send_key_takeover(&self.state.inner.snapshot(), channel, mode);
    }

    /// Say about `channel` exactly `html`, as written: what a view that
    /// edits a description as formatted text, and keeps the channel's look
    /// at its head, sends. Plain text goes through
    /// [`EngineHandle::change_channel`], which writes it out as HTML.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn describe_channel_html(
        &self,
        channel: u32,
        name: Option<String>,
        html: Option<String>,
    ) -> Result<(), String> {
        self.state
            .update_channel(
                channel,
                None,
                name,
                html,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Vec::new(),
                Vec::new(),
            )
            .await
    }
}
