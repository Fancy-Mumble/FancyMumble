//! The real engine's side of the pages of the administration that are not
//! lists of people: what goes to the server, and what is said when it does
//! not go.

use std::sync::Arc;

use super::RealEngine;
use crate::engine::{AdminNews, EngineEvent};

impl RealEngine {
    /// Run `command` on the engine's runtime; when it fails, tell the page
    /// that asked, as `refused` words it.
    pub(super) fn admin_spawn(
        &self,
        command: impl Future<Output = Result<(), String>> + Send + 'static,
        refused: fn(gpui::SharedString) -> AdminNews,
    ) {
        let shared = Arc::clone(&self.shared);
        drop(self.runtime.spawn(async move {
            if let Err(reason) = command.await {
                shared.tell(EngineEvent::ServerAdmin(refused(reason.into())));
            }
        }));
    }
}
