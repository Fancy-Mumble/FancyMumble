//! The settings an operator may change while the server runs, for a view
//! that is not the web page: what the web client's `get_server_settings`,
//! `request_server_settings` and `save_server_settings` commands do.
//!
//! The server says them as [`super::EngineEvent::ServerSettings`]: an
//! epoch-0 server after connecting and whenever they change, an epoch-1
//! server when asked. A server that will not say them (no such feature, or
//! a user without the right to write the root's rules) says nothing.

use super::EngineHandle;

pub use crate::state::types::{ServerSetting, ServerSettingsSnapshot};

impl EngineHandle {
    /// The settings as the server on show last said them; `None` before it
    /// has.
    #[must_use]
    pub fn server_settings(&self) -> Option<ServerSettingsSnapshot> {
        self.state.get_server_settings()
    }

    /// Ask the server for its settings; they arrive as
    /// [`super::EngineEvent::ServerSettings`], or never.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn request_server_settings(&self) -> Result<(), String> {
        self.state.request_server_settings().await
    }

    /// Change the settings in `changed` (their keys and values; the rest
    /// is the server's). The server says the settings again once it has
    /// taken them.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn save_server_settings(&self, changed: Vec<ServerSetting>) -> Result<(), String> {
        self.state.save_server_settings(changed).await
    }
}
