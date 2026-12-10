//! What is known of a channel without asking the server: the kind its
//! information sheet names beside its name.

use gpui::SharedString;

use crate::engine::Channel;
use crate::words::t;

/// Which of the room's kinds the sheet's chip names, as the web UI's
/// `channelKind` does: the first that holds, a plain room otherwise.
pub(super) fn kind(channel: &Channel) -> SharedString {
    if channel.category {
        t!("Category")
    } else if channel.private {
        t!("Private room")
    } else if channel.temporary {
        t!("Temporary")
    } else if channel.hidden {
        t!("Hidden")
    } else if channel.restricted {
        t!("Restricted")
    } else {
        t!("Text + voice")
    }
}
