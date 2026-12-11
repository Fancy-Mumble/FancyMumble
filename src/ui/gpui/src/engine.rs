//! What this view asks of an engine, and what an engine tells it.
//!
//! The view never names a concrete engine: it holds an [`Engine`] and reads
//! from it when an [`EngineEvent`] says something changed. That mirrors how
//! the real engine talks to a view (its `CoreEvent`s are notifications, and
//! the view reads the state it mirrors again), so [`crate::real::RealEngine`],
//! which puts the real engine behind this trait, is a mapping and not a
//! translation layer. [`crate::demo::DemoEngine`] is a server that exists
//! only in memory, for tests and for looking at the view.

use gpui::SharedString;

mod account;
pub(crate) use account::*;
mod onboarding;
pub(crate) use onboarding::*;
mod plugins;
pub(crate) use plugins::*;
mod server_admin;
pub(crate) use server_admin::*;
mod server_upkeep;
pub(crate) use server_upkeep::*;

/// A channel's id on its server.
pub(crate) type ChannelId = u32;
/// A connected user's session id.
pub(crate) type Session = u32;

/// What a conversation is with: a channel, or one other user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Conversation {
    /// Everyone in a channel.
    Channel(ChannelId),
    /// One user, directly.
    Direct(Session),
}

/// Something there is more to read about: a user's comment, a channel's
/// description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Subject {
    User(Session),
    Channel(ChannelId),
    /// The server on screen: its welcome, and what it says of itself.
    Server,
}

/// Where the connection to the server stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Connection {
    /// Not connected.
    Disconnected,
    /// A connection attempt is under way.
    Connecting,
    /// Connected and synchronised.
    Connected,
}

/// One saved way onto a server: an address and who to arrive as.
///
/// Several may share an address; together they are that server's identities.
#[derive(Debug, Clone)]
pub(crate) struct SavedServer {
    /// Stable id of this record.
    pub id: SharedString,
    /// What the user calls the server; the host until they name it.
    pub label: SharedString,
    pub host: SharedString,
    pub port: u16,
    pub username: SharedString,
    /// The certificate this identity presents, if it has one.
    pub certificate: Option<SharedString>,
    /// Whether the server is pinned as a favourite.
    pub favorite: bool,
}

/// What a server answered when asked, without connecting, whether it is up.
#[derive(Debug, Clone)]
pub(crate) struct ServerPing {
    pub users: u32,
    pub max_users: u32,
    pub latency_ms: u32,
    /// The server's version, as it reports it.
    pub version: SharedString,
}

/// The local voice state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Voice {
    /// Voice is off: nothing is captured and nothing is heard.
    Off,
    /// Hearing and transmitting.
    On,
    /// Hearing, with the microphone muted.
    Muted,
}

/// A microphone or a speaker the system offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AudioDevice {
    pub name: SharedString,
    /// Whether it is the system's default.
    pub is_default: bool,
}

/// The audio devices the system offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AudioDevices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
}

/// The chosen microphone and speaker, by name; `None` is the system's
/// default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ChosenDevices {
    pub input: Option<SharedString>,
    pub output: Option<SharedString>,
}

/// How the microphone is used. Also how it is written to disk.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct VoiceSettings {
    /// Transmit only while the push-to-talk key is held.
    pub push_to_talk: bool,
    /// How loud the microphone must be to count as speech, 0.0 to 1.0.
    pub threshold: f32,
    pub noise_suppression: bool,
    pub automatic_gain: bool,
    /// How loud the microphone is sent: 1.0 as captured.
    #[serde(default = "as_it_is")]
    pub input_volume: f32,
    /// How loud everybody is played: 1.0 as sent.
    #[serde(default = "as_it_is")]
    pub output_volume: f32,
    /// How many bits a second voice is encoded at.
    #[serde(default = "usual_bitrate")]
    pub bitrate_bps: u32,
    /// Whether voice travels over TCP, for a network that blocks UDP.
    #[serde(default)]
    pub voice_over_tcp: bool,
    /// The level that closes the gate, as a part of the one that opens it.
    #[serde(default = "usual_close_ratio")]
    pub close_ratio: f32,
    /// Frames the gate stays open after the voice drops below closing.
    #[serde(default = "usual_hold_frames")]
    pub hold_frames: u32,
    /// The most automatic gain raises the voice by, in dB.
    #[serde(default = "usual_max_gain")]
    pub max_gain_db: f32,
    /// Whether the gate calibrates itself from what the meter hears,
    /// rather than being set by hand.
    #[serde(default)]
    pub auto_calibrate: bool,
    /// How much voice one packet carries, in milliseconds.
    #[serde(default = "usual_frame_ms")]
    pub frame_ms: u32,
    /// Which noise suppressor runs, while one does.
    #[serde(default)]
    pub denoiser: crate::sound_check::Denoiser,
    /// Whether the microphone is taken for this client alone (Windows).
    #[serde(default)]
    pub exclusive_input: bool,
    /// Whether the legacy audio backend is used.
    #[serde(default)]
    pub legacy_backend: bool,
}

impl Default for VoiceSettings {
    /// What the engine starts with.
    fn default() -> Self {
        Self {
            push_to_talk: false,
            threshold: 0.01,
            noise_suppression: true,
            automatic_gain: true,
            input_volume: as_it_is(),
            output_volume: as_it_is(),
            bitrate_bps: usual_bitrate(),
            voice_over_tcp: false,
            close_ratio: usual_close_ratio(),
            hold_frames: usual_hold_frames(),
            max_gain_db: usual_max_gain(),
            auto_calibrate: false,
            frame_ms: usual_frame_ms(),
            denoiser: crate::sound_check::Denoiser::default(),
            exclusive_input: false,
            legacy_backend: false,
        }
    }
}

/// The engine's own starting values, for settings written before the
/// view kept them.
fn usual_close_ratio() -> f32 {
    0.8
}

fn usual_hold_frames() -> u32 {
    15
}

fn usual_max_gain() -> f32 {
    15.0
}

fn usual_frame_ms() -> u32 {
    20
}

/// A volume that changes nothing: what settings written before there was
/// one are read as.
fn as_it_is() -> f32 {
    1.0
}

/// The bitrate the engine starts with.
fn usual_bitrate() -> u32 {
    72_000
}

/// Something the user asks of the server about a user or a channel, or of
/// this client about how a user is played.
///
/// The server may refuse any of the ones addressed to it; a refusal comes
/// back as a notice.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Action {
    /// Play `session` at `volume` here: 0.0 silent, 1.0 as sent.
    SetUserVolume {
        session: Session,
        volume: f32,
    },
    /// Remove `session` from the server.
    Kick {
        session: Session,
        reason: String,
    },
    /// Remove `session` and ban them from returning.
    Ban {
        session: Session,
        reason: String,
    },
    /// Mute or unmute `session` for everyone.
    ServerMute {
        session: Session,
        muted: bool,
    },
    /// Deafen or undeafen `session` for everyone.
    ServerDeafen {
        session: Session,
        deafened: bool,
    },
    /// Move `session` into `channel`.
    MoveUser {
        session: Session,
        channel: ChannelId,
    },
    /// Take away `session`'s comment, or their picture: for a moderator.
    ResetComment {
        session: Session,
    },
    RemovePicture {
        session: Session,
    },
    /// Call the registered account `id` something else.
    RenameRegistered {
        id: u32,
        name: String,
    },
    /// Register `session` on the server under their certificate.
    Register {
        session: Session,
    },
    /// Create a channel with everything the form for one says of it.
    MakeChannel(NewChannel),
    /// Move everybody in the channel `from` to the channel `to`.
    MoveEveryone {
        from: ChannelId,
        to: ChannelId,
    },
    /// Delete everything the server keeps of `channel`: all of it, or with
    /// `by` what the user on that session said there.
    Purge {
        channel: ChannelId,
        by: Option<Session>,
    },
    /// Give the key of the encrypted `channel` to the one asking for it
    /// under `hash`, or turn them down.
    AnswerKeyRequest {
        channel: ChannelId,
        hash: String,
        share: bool,
    },
    /// Rename `channel`.
    RenameChannel {
        channel: ChannelId,
        name: String,
    },
    /// Say `text` about `channel`: its description. Empty says nothing.
    DescribeChannel {
        channel: ChannelId,
        text: String,
    },
    /// Change `channel` from its information sheet: its name, and its
    /// description as HTML, written as it is to go out (with the channel's
    /// look at its head). What is `None` is left as it is.
    ChangeChannel {
        channel: ChannelId,
        name: Option<String>,
        html: Option<String>,
    },
    /// Take the key of the sealed `channel` over: with `wipe`, deleting
    /// everything the server keeps of it; without, keeping it.
    TakeKeyOver {
        channel: ChannelId,
        wipe: bool,
    },
    /// Have `channel` entered with `password`; empty lets anybody in.
    SetChannelPassword {
        channel: ChannelId,
        password: String,
    },
    /// Delete `channel`, and everything under it.
    DeleteChannel {
        channel: ChannelId,
    },
    /// Move into `channel`, presenting `password`.
    JoinWithPassword {
        channel: ChannelId,
        password: String,
    },
    /// Set the local user's comment.
    SetComment(String),
    /// Set the local user's picture, from an encoded image.
    SetAvatar(Vec<u8>),
    /// Set the picture across the head of the local user's card, from an
    /// encoded image; empty removes it.
    SetBanner(Vec<u8>),
    /// Merge these fields into the profile the local user's comment
    /// carries, as `crate::profile_fields` merges: `null` takes one away.
    PatchProfile(serde_json::Map<String, serde_json::Value>),
    /// Replace the text of the local user's message `id`.
    EditMessage {
        channel: ChannelId,
        id: String,
        text: String,
    },
    /// Delete the message `id` for everyone.
    DeleteMessage {
        channel: ChannelId,
        id: String,
    },
    /// Delete several messages of `channel` for everyone, at once.
    DeleteMessages {
        channel: ChannelId,
        ids: Vec<String>,
    },
    /// Put a poll to `channel`.
    CreatePoll {
        channel: ChannelId,
        question: String,
        options: Vec<String>,
        multiple: bool,
    },
    /// Answer the poll `poll` of `channel` with the options at
    /// `selected`, replacing what was answered before.
    Vote {
        channel: ChannelId,
        poll: String,
        selected: Vec<u32>,
    },
    /// Replace a channel's rules with these.
    SetAcl(Acl),
    /// Replace the server's ban list with this one.
    SetBans(Vec<Ban>),
    /// Remove the registration of the account `id`.
    Unregister {
        id: u32,
    },
    /// Have the server send `body` to `channel` at `at_ms`, Unix epoch
    /// milliseconds, whether or not this client is still there then.
    SendLater {
        channel: ChannelId,
        body: String,
        at_ms: u64,
    },
    /// Have the waiting message with this id not sent after all.
    CancelScheduled(SharedString),
    /// Pin the message `id` for everyone, or take the pin off.
    Pin {
        channel: ChannelId,
        id: String,
        pinned: bool,
    },
    /// Start hearing `channel` without being in it, or stop.
    ToggleListen {
        channel: ChannelId,
    },
    /// Have `session` heard over everybody else in their channel, or not.
    PrioritySpeaker {
        session: Session,
        priority: bool,
    },
    /// Put `emoji` on the message `id`, or take the local user's off.
    React {
        channel: ChannelId,
        id: String,
        emoji: String,
        add: bool,
    },
}

/// Who a whisper goes to instead of the channel the speaker is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WhisperTarget {
    /// One user, wherever they are.
    User(Session),
    /// Everybody in a channel: a shout.
    Channel(ChannelId),
}

/// Who may do what in a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Acl {
    pub channel: ChannelId,
    /// Whether the parent channel's rules apply here too.
    pub inherit: bool,
    /// The groups with members of their own that rules can name.
    pub groups: Vec<AclGroup>,
    /// The rules, in the order they apply: a later one over an earlier.
    pub rules: Vec<AclRule>,
}

/// A group of registered accounts a rule can name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AclGroup {
    pub name: SharedString,
    /// The accounts it has from the parent channel,
    pub inherited: Vec<u32>,
    /// those added in this channel,
    pub added: Vec<u32>,
    /// and those of the parent's taken out in this one.
    pub removed: Vec<u32>,
    /// Whether the group itself is a parent channel's: read here, changed
    /// there.
    pub from_parent: bool,
    /// Whether it takes the parent's members,
    pub inherit: bool,
    /// and whether the channels under it have it too.
    pub inheritable: bool,
    /// How a Fancy server has it drawn, where it is a role.
    pub look: GroupLook,
}

/// How a Fancy server has a group drawn as a role: kept as the server sent
/// it, so what the view does not change goes back as it came.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct GroupLook {
    /// Its colour, as the server writes it (`#e09a4b`).
    pub color: Option<SharedString>,
    /// Its icon: a picture's bytes.
    pub icon: Option<std::sync::Arc<[u8]>>,
    /// The style it is drawn in (`neon`, `gradient`, `minimal`).
    pub style: Option<SharedString>,
    /// Whatever else the server says of it, by key.
    pub metadata: std::collections::BTreeMap<SharedString, SharedString>,
}

impl AclGroup {
    /// A group of this channel's own called `name`, with nobody in it: as
    /// groups are made, it takes its parent's members and passes them on.
    pub(crate) fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            inherited: Vec::new(),
            added: Vec::new(),
            removed: Vec::new(),
            from_parent: false,
            inherit: true,
            inheritable: true,
            look: GroupLook::default(),
        }
    }

    /// Who is in the group here: the parent's and those added, less those
    /// taken out. In order, each once.
    pub(crate) fn members(&self) -> Vec<u32> {
        let mut members: Vec<u32> = self
            .inherited
            .iter()
            .chain(&self.added)
            .copied()
            .filter(|account| !self.removed.contains(account))
            .collect();
        members.sort_unstable();
        members.dedup();
        members
    }
}

/// One rule: for a group or one account, what is allowed and denied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AclRule {
    /// Whether it applies in the channel itself,
    pub here: bool,
    /// and in the channels under it.
    pub subs: bool,
    /// Whether it comes from a parent channel, and cannot be changed here.
    pub inherited: bool,
    /// The account it is for, or
    pub user: Option<u32>,
    /// the group.
    pub group: Option<SharedString>,
    /// The permissions allowed, as Mumble's bits,
    pub grant: u32,
    /// and those denied.
    pub deny: u32,
}

/// A channel to be made, as the form for one describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NewChannel {
    pub parent: ChannelId,
    pub name: String,
    /// What is said about it; empty for nothing.
    pub about: String,
    /// What it is entered with; empty for none.
    pub password: String,
    /// How many may be in it at once; `None` for as many as the server
    /// lets into any.
    pub most: Option<u32>,
    /// Where it stands among its siblings, where that was said.
    pub position: Option<i32>,
    /// Gone when the last one in it leaves.
    pub temporary: bool,
    /// Shown only to those let in.
    pub hidden: bool,
    pub kept: Kept,
}

/// What becomes of what is said in a channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Kept {
    /// Gone once it was read.
    #[default]
    No,
    /// Kept by the server.
    OnServer,
    /// Kept sealed with a key the server does not have.
    Sealed,
    /// Sealed the Signal way.
    Signal,
}

/// One of the lists a server's administrator looks after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Listing {
    Bans,
    Registered,
}

/// One entry of the server's ban list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ban {
    pub address: SharedString,
    /// How many leading bits of the address count; 32 or 128 is that one
    /// address.
    pub mask: u32,
    /// The name the banned user had; empty when the ban names nobody.
    pub name: SharedString,
    /// The banned certificate's hash, where there was one.
    pub hash: SharedString,
    pub reason: SharedString,
    /// When it started, as the server writes it.
    pub start: SharedString,
    /// How long it lasts; zero is for good.
    pub duration_secs: u32,
}

/// One account registered on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Registered {
    pub id: u32,
    pub name: SharedString,
    /// When it was last on, as the server writes it.
    pub last_seen: Option<SharedString>,
    /// The channel it was last in.
    pub last_channel: Option<ChannelId>,
    /// Whether it has a picture, read with [`Engine::account_picture`].
    pub picture: bool,
}

/// Something done to the certificates the client holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CertificateTask {
    /// Delete the one with this label, keys and all.
    Delete(String),
    /// Write the one with this label, private key included, to a file.
    Export {
        label: String,
        to: std::path::PathBuf,
    },
    /// Take in one exported to this file.
    Import(std::path::PathBuf),
    /// Make a new one with this label.
    Create(String),
}

/// One of the servers the engine is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionEntry {
    /// What names it to [`Engine::activate_session`].
    pub id: SharedString,
    /// What the user calls the server: its saved label, or its host.
    pub name: SharedString,
    /// Its address, `host:port`: what its tile's colours are taken from.
    pub key: SharedString,
    /// Whether it is the one the snapshot is of.
    pub active: bool,
    /// Whether its connection is still being made.
    pub connecting: bool,
}

/// What the web client on this computer holds that this one does not:
/// how much there is to bring over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CarryOver {
    /// Saved ways onto servers.
    pub servers: usize,
    /// Certificates: who the user is on those servers.
    pub certificates: usize,
}

/// A lost connection that is being tried again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Retry {
    /// Which attempt the next one is, from one.
    pub attempt: u32,
    /// When it is made.
    pub at: std::time::Instant,
}

/// One channel of the server's tree.
#[derive(Debug, Clone)]
pub(crate) struct Channel {
    pub id: ChannelId,
    /// `None` for the root.
    pub parent: Option<ChannelId>,
    pub name: SharedString,
    /// Where the channel sorts among its siblings; ties go by name.
    pub position: i32,
    /// Messages in it the user has not read.
    pub unread: u32,
    /// Whether the server keeps what is said here.
    pub history: bool,
    /// Whether what is kept is sealed with a key only those in the
    /// channel hold.
    pub encrypted: bool,
    /// Whether the local user hears it without being in it.
    pub listening: bool,
    /// Whether what is kept is sealed the Signal way, not with the one
    /// key a channel's archive has.
    pub signal: bool,
    /// What the server lets the local user do here.
    pub rights: crate::rights::Rights,
    /// Whether a password is what lets one in.
    pub restricted: bool,
    /// Whether the server removes it once it is empty.
    pub temporary: bool,
    /// How many may be in it at once; 0 for no limit.
    pub max_users: u32,
    /// Whether it is a private room: detached from the tree, its members
    /// let in by name.
    pub private: bool,
    /// Whether it only gathers the rooms under it: it is never entered.
    pub category: bool,
    /// Whether the server keeps it out of the tree of those not let in.
    pub hidden: bool,
}

impl Channel {
    /// Whether the local user may delete what others said here: the server
    /// keeps it, and lets them.
    pub(crate) fn moderated(&self) -> bool {
        self.history && self.rights.has(crate::rights::Right::DELETE_MESSAGE)
    }
}

/// One connected user.
#[derive(Debug, Clone)]
pub(crate) struct User {
    pub session: Session,
    pub name: SharedString,
    /// The channel the user is in.
    pub channel: ChannelId,
    /// Muted, by themselves or by the server.
    pub muted: bool,
    /// Deafened, by themselves or by the server.
    pub deafened: bool,
    /// Muted by the server: what somebody with the right can lift. A mute
    /// of their own is theirs to lift.
    pub server_muted: bool,
    /// Deafened by the server.
    pub server_deafened: bool,
    /// The user's picture, once it has been fetched.
    pub avatar: Option<std::sync::Arc<gpui::Image>>,
    /// Direct messages from them the user has not read.
    pub unread: u32,
    /// Heard over everybody else in their channel.
    pub priority: bool,
    /// The account they are registered as, if they are.
    pub account: Option<u32>,
    /// The hash of their certificate: who they are on every server.
    pub hash: Option<SharedString>,
}

/// How a stretch of what is being typed will be set once it is sent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is a way of setting text, and any may be on with any other"
)]
pub(crate) struct Setting {
    pub bold: bool,
    pub italic: bool,
    pub struck: bool,
    pub underlined: bool,
    /// Hidden until the reader asks for it.
    pub hidden: bool,
    pub code: bool,
    /// Quoted from somebody.
    pub quoted: bool,
    /// One of the marks themselves, which the message will not show.
    pub mark: bool,
    /// The words of a link.
    pub linked: bool,
}

/// One chat message, as the conversation shows it.
#[derive(Debug, Clone)]
pub(crate) struct Message {
    /// Who sent it; `None` once that user has left.
    pub sender: Option<Session>,
    pub sender_name: SharedString,
    /// The message as plain text: what is copied, and what an edit starts
    /// from.
    pub body: SharedString,
    /// The message as it was sent: HTML.
    pub html: SharedString,
    /// When it was sent, in Unix epoch milliseconds, where the server said.
    pub sent_at_ms: Option<u64>,
    /// Whether the local user sent it.
    pub own: bool,
    /// What names it to an edit, a reaction or a deletion; only a Fancy
    /// server hands these out.
    pub id: Option<SharedString>,
    /// Whether it was changed after it was sent.
    pub edited: bool,
    /// Whether the server refused it.
    pub failed: bool,
    /// Whether it is pinned in its channel.
    pub pinned: bool,
    /// The files it shares.
    pub files: Vec<Attachment>,
    /// The message it is a reply to.
    pub reply_to: Option<SharedString>,
    /// The reactions on it, in the order each emoji was first used.
    pub reactions: Vec<Reaction>,
}

/// Somebody who holds the key of a channel whose history is sealed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyHolder {
    /// Their certificate's hash: who they are, wherever they are.
    pub hash: SharedString,
    pub name: SharedString,
    /// Whether they are connected now.
    pub online: bool,
}

/// Somebody who joined an encrypted channel and asks for its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyRequest {
    /// What names them to an answer.
    pub hash: SharedString,
    pub name: SharedString,
}

/// A role: a group of the server's root channel, which is what a server's
/// operator names its people by.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Role {
    pub name: SharedString,
    /// The colour the server gave it, if it gave one.
    pub color: Option<gpui::Hsla>,
    /// The registered accounts in it.
    pub members: Vec<u32>,
}

/// A message waiting on the server to be sent later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scheduled {
    /// What names it to a cancellation.
    pub id: SharedString,
    /// The channels it will be sent to.
    pub channels: Vec<ChannelId>,
    /// What it says, as HTML.
    pub html: SharedString,
    /// When it will be sent, in Unix epoch milliseconds.
    pub at_ms: u64,
}

/// A poll put to a channel, with how it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Poll {
    /// What names it to a vote.
    pub id: SharedString,
    pub question: SharedString,
    pub options: Vec<PollOption>,
    /// Whether more than one answer may be chosen.
    pub multiple: bool,
    /// Who asked.
    pub by: SharedString,
    /// When it arrived here, in Unix epoch milliseconds: where it sits
    /// among the messages.
    pub at_ms: u64,
}

/// One answer of a poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PollOption {
    pub text: SharedString,
    /// How many chose it.
    pub votes: u32,
    /// Whether the local user is one of them.
    pub own: bool,
}

/// How far somebody else has read a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reader {
    pub name: SharedString,
    /// The newest message they have read.
    pub read_up_to: SharedString,
}

/// A message that matched what was typed in the search field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    /// The part of the message that matched.
    pub text: SharedString,
    /// Who said it and where, in words.
    pub about: SharedString,
    /// The conversation it is in.
    pub conversation: Conversation,
    /// What names it and how far back from the newest message it is, the
    /// newest being one: what going to it takes. `None` where the server
    /// gave it no name, or it is no longer held.
    pub at: Option<(SharedString, usize)>,
}

/// What a server found behind a link, for a card under the message.
#[derive(Debug, Clone, Default)]
pub(crate) struct Preview {
    /// The link as it stands in the message.
    pub url: SharedString,
    pub title: Option<SharedString>,
    pub description: Option<SharedString>,
    pub site: Option<SharedString>,
    /// A small picture, fetched by the server.
    pub picture: Option<std::sync::Arc<gpui::Image>>,
    /// What the server says the link is: "image", "video", "article"...
    pub kind: Option<SharedString>,
    /// Where the card's picture lives at its origin: fetched only where
    /// the reader asks.
    pub picture_url: Option<SharedString>,
    /// The site's own icon, fetched by the server.
    pub icon: Option<std::sync::Arc<gpui::Image>>,
    /// The rest of what the server said of it.
    pub details: PreviewDetails,
}

/// What else a server said of a link: what the card's poster prints.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PreviewDetails {
    /// How large the page says its picture is whole, width by height.
    pub picture_size: Option<(u32, u32)>,
    /// Who made it: a channel, an account, an author.
    pub author: Option<SharedString>,
    /// Its playing time, as a clock: "1:00:14".
    pub duration: Option<SharedString>,
    /// When the page says it was published, as it wrote it.
    pub published: Option<SharedString>,
    /// The page's own labelled facts, name and value, in its order.
    pub facts: Vec<(SharedString, SharedString)>,
    /// What it costs, for a listing.
    pub price: Option<PreviewPrice>,
}

/// What a listing costs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PreviewPrice {
    /// "89.99".
    pub amount: SharedString,
    /// ISO 4217, or empty.
    pub currency: SharedString,
    /// What it cost before, or empty.
    pub was: SharedString,
    /// "instock", "oos", "preorder", as the page wrote it.
    pub availability: SharedString,
}

impl PartialEq for Preview {
    /// The same card: the same words, and the very same pictures.
    fn eq(&self, other: &Self) -> bool {
        let same =
            |one: &Option<std::sync::Arc<gpui::Image>>,
             other: &Option<std::sync::Arc<gpui::Image>>| match (one, other) {
                (Some(one), Some(other)) => std::sync::Arc::ptr_eq(one, other),
                (None, None) => true,
                _ => false,
            };
        self.url == other.url
            && self.title == other.title
            && self.description == other.description
            && self.site == other.site
            && self.kind == other.kind
            && self.picture_url == other.picture_url
            && self.details == other.details
            && same(&self.picture, &other.picture)
            && same(&self.icon, &other.icon)
    }
}

impl Eq for Preview {}

/// A message pinned in a conversation, for the list of what is pinned
/// there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pin {
    /// The message pinned.
    pub id: SharedString,
    /// Who pinned it, where the server said.
    pub by: Option<SharedString>,
    /// When, in Unix epoch milliseconds, where the server said.
    pub at_ms: Option<u64>,
    /// The message itself, if it is held: one pinned long ago may be
    /// further back than what has been fetched.
    pub said: Option<Pinned>,
}

/// What a pinned message says, as far as its list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pinned {
    /// Who said it.
    pub sender_name: SharedString,
    /// What they said, as plain text.
    pub text: SharedString,
    /// When, in Unix epoch milliseconds, where known.
    pub sent_at_ms: Option<u64>,
    /// How many messages back from the newest it is, the newest being
    /// one: how much of the conversation has to be shown to show it.
    pub from_newest: usize,
}

/// The newest messages of a conversation.
#[derive(Debug, Clone, Default)]
pub(crate) struct Window {
    /// Oldest first.
    pub messages: Vec<Message>,
    /// Whether there are older ones than these.
    pub earlier: bool,
}

/// A file shared in a message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Attachment {
    pub name: SharedString,
    /// Its size in bytes, where the sender said.
    pub size: Option<u64>,
    /// What the server keeps it under: what [`Engine::save_file`] takes.
    pub key: Option<SharedString>,
    /// A link anybody can fetch it from, where it has one.
    pub url: Option<SharedString>,
    /// Who can reach it.
    pub open_to: OpenTo,
    /// What a small picture standing in for it is kept under.
    pub stand_in: Option<SharedString>,
    /// How large it is in pixels, where it is a picture and its sender
    /// measured it.
    pub pixels: Option<(u32, u32)>,
    /// Where it is a recorded voice message: how long it is and its
    /// shape, as its sender said.
    pub voice: Option<crate::voice::Note>,
    /// When the server lets it go, in Unix epoch seconds, where it does.
    pub expires_at: Option<u64>,
}

impl Attachment {
    /// What to fetch to show it as a picture in the conversation: the
    /// small copy that stands in for it, or itself where it is a picture
    /// small enough. Nothing for what is sealed with a password, which is
    /// not a picture to anybody who has not opened it.
    pub(crate) fn shown_from(&self) -> Option<&SharedString> {
        /// The largest picture fetched whole to be shown: one sent with no
        /// small copy beside it, by a sender that could not make one, is
        /// otherwise shown as nothing at all. It is read small to be shown,
        /// so this is what is downloaded, not what is held decoded.
        const WHOLE_MOST: u64 = 32 << 20;
        if self.open_to == OpenTo::Password {
            return None;
        }
        let pictured = self.pixels.is_some() || {
            let name = self.name.to_ascii_lowercase();
            [".png", ".jpg", ".jpeg", ".gif", ".webp"]
                .iter()
                .any(|ending| name.ends_with(ending))
        };
        self.stand_in.as_ref().or_else(|| {
            self.key
                .as_ref()
                .filter(|_| pictured && self.size.is_some_and(|size| size <= WHOLE_MOST))
        })
    }
}

/// What a shared file may be on a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileSharing {
    /// Whether by a link (and a link and a password).
    pub by_link: bool,
    /// Whether for a while only.
    pub expiring: bool,
}

impl Default for FileSharing {
    fn default() -> Self {
        Self {
            by_link: true,
            expiring: true,
        }
    }
}

/// Who can reach a shared file, as its message says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum OpenTo {
    /// Those it was shared with.
    #[default]
    Here,
    /// Anybody holding its link.
    Link,
    /// Anybody holding its link who knows its password.
    Password,
}

/// Who is to reach what is being shared.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Reach {
    /// Those in the conversation.
    #[default]
    Here,
    /// Anybody holding the link.
    Link,
    /// Anybody holding the link who knows this password.
    Password(String),
}

/// How long the server keeps what is shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Lasts {
    Day,
    /// Long enough to be of use, and not for ever by accident.
    #[default]
    Week,
    Always,
}

impl Lasts {
    /// In seconds, as a server is told; nought for always.
    pub(crate) const fn secs(self) -> u64 {
        match self {
            Self::Day => 24 * 60 * 60,
            Self::Week => 7 * 24 * 60 * 60,
            Self::Always => 0,
        }
    }
}

/// Where a file going up has got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Uploaded {
    /// This much of this much has gone.
    Sent { bytes: u64, of: u64 },
    /// All of it, and the message naming it went too.
    Done,
    /// It did not go, for this reason.
    Failed(SharedString),
    /// It was stopped, as asked with [`Engine::cancel_upload`].
    Cancelled,
}

/// How a batch of files is shared: one answer for all of them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ShareAs {
    pub reach: Reach,
    pub lasts: Lasts,
    /// Whether large pictures go up as they are, and not made smaller.
    pub full: bool,
}

/// One emoji on a message, and how many put it there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reaction {
    pub emoji: SharedString,
    pub count: u32,
    /// Whether the local user is one of them.
    pub own: bool,
}

/// The server as it stands: everything the shell mirrors.
#[derive(Debug, Clone)]
pub(crate) struct Snapshot {
    pub connection: Connection,
    /// The local user's session, once connected.
    pub own_session: Option<Session>,
    /// The channel the local user is in.
    pub current_channel: Option<ChannelId>,
    pub channels: Vec<Channel>,
    pub users: Vec<User>,
    /// The local voice state.
    pub voice: Voice,
    /// Whether the local user is deafened.
    pub deafened: bool,
    /// The server's welcome message, as HTML.
    pub welcome: Option<SharedString>,
    /// Every server the engine is on; this snapshot is of the active one.
    pub sessions: Vec<SessionEntry>,
    /// Whether the server speaks the Fancy extensions: messages can be
    /// edited, reacted to and deleted, and people are seen writing.
    pub fancy: bool,
    /// The attempt to get a lost connection back that is waited for, while
    /// there is one.
    pub retry: Option<Retry>,
}

impl Snapshot {
    /// What there is to show when not on a server.
    pub(crate) fn disconnected() -> Self {
        Self {
            connection: Connection::Disconnected,
            own_session: None,
            current_channel: None,
            channels: Vec::new(),
            users: Vec::new(),
            voice: Voice::Off,
            deafened: false,
            welcome: None,
            sessions: Vec::new(),
            fancy: false,
            retry: None,
        }
    }
}

/// What a server that turned the user away wants typed before the next
/// try. A client cannot know beforehand: a password and a second factor are
/// asked for by being refused without them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// A password: the name's own, or the server's.
    Password,
    /// The one-time code of an account with a second factor.
    Code,
}

/// One of the devices an account is on at once, as a server tells an
/// administrator of it: its name, and what it knows of that connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceFacts {
    /// The device's own session.
    pub session: Session,
    /// What it is called, or `Device <session>` where it is not named.
    pub name: SharedString,
    /// The same names and values a user's connection is described with.
    pub facts: Vec<(SharedString, SharedString)>,
}

/// Something happened in the engine. Each names what to read again.
///
/// Named after the engine's own events so the adapter is one `match`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EngineEvent {
    /// Channels, users or the connection changed: take a new [`Snapshot`].
    StateChanged,
    /// The local user is now in another channel.
    CurrentChannelChanged,
    /// A user started or stopped talking.
    UserTalking { session: Session, talking: bool },
    /// A conversation received, changed or lost a message.
    NewMessage { conversation: Conversation },
    /// The saved servers, or what is known of whether they are up, changed.
    ServersChanged,
    /// What was asked for with [`Engine::about`] has arrived: the comment or
    /// description, as HTML, or `None` if there is none.
    About {
        subject: Subject,
        html: Option<SharedString>,
    },
    /// Something the user should be told: a refused connection, a failed
    /// command. `None` clears what was said before.
    Notice(Option<SharedString>),
    /// The server that turned the user away wants this typed before the
    /// next try.
    Wanted(Wanted),
    /// Something the user asked for was done: said in passing, and
    /// nothing to answer.
    Done(SharedString),
    /// The local user started whispering, or stopped.
    Whispering(bool),
    /// Who is asking for the key of `channel` changed: read
    /// [`Engine::key_requests`] again.
    KeyRequests { channel: ChannelId },
    /// Who holds the key of `channel` changed: read
    /// [`Engine::key_holders`] again.
    KeyHolders { channel: ChannelId },
    /// How far each other reader of `channel` has read.
    Readers {
        channel: ChannelId,
        readers: Vec<Reader>,
    },
    /// What lies behind links asked about with [`Engine::previews`]. A
    /// link the server found nothing behind is not among them.
    Previews(Vec<Preview>),
    /// A shared picture asked for with [`Engine::fetch_shared`].
    Shared {
        key: SharedString,
        picture: Option<std::sync::Arc<gpui::Image>>,
    },
    /// What became of a file given to [`Engine::share_tracked`] under `id`.
    Upload { id: SharedString, now: Uploaded },
    /// A channel's rules, asked for with [`Engine::request_acl`].
    Acl(Acl),
    /// The server's ban list, asked for with [`Engine::list`].
    Bans(Vec<Ban>),
    /// The server's registered accounts, asked for with [`Engine::list`].
    Registered(Vec<Registered>),
    /// The server would not list its accounts when asked with
    /// [`Engine::directory`]: the member list shows who is on, and nobody
    /// else.
    DirectoryRefused,
    /// The local user's messages that wait to be sent later, asked for
    /// with [`Engine::request_scheduled`].
    Scheduled(Vec<Scheduled>),
    /// The server took a message to send later, or a cancellation of one.
    /// A refusal is said in a notice instead.
    ScheduleTaken,
    /// The certificates held changed: read [`Engine::certificates`] again.
    CertificatesChanged,
    /// What is known about `subject` besides its text, as names and
    /// values: a user's connection, a server's version. For a user on
    /// several devices, told to an administrator, each device's as well;
    /// empty for anybody else.
    Facts {
        subject: Subject,
        facts: Vec<(SharedString, SharedString)>,
        devices: Vec<DeviceFacts>,
    },
    /// Everything the server measured of one user's connection, as asked
    /// for with [`Engine::about`] or [`Engine::watch_stats`]: what the sheet
    /// of what the server knows of them charts.
    Stats(Box<mumble_tauri_lib::engine_api::UserStats>),
    /// Somebody is writing in a channel. Said again while they go on;
    /// nothing says when they stop.
    Typing {
        channel: ChannelId,
        session: Session,
    },
    /// What the server at `key` (`host:port`) answered when asked for its
    /// livery with [`Engine::probe_livery`]: `None` when it did not.
    LiveryProbed {
        key: SharedString,
        livery: Option<std::sync::Arc<crate::livery::Livery>>,
    },
    /// A server the engine is on said what it looks like, or changed it:
    /// read [`Engine::live_livery`] again.
    LiveryChanged,
    /// What was asked for with [`Engine::save_about`] was saved, leaving
    /// out this many thumbnails to fit the server; or why it was not.
    AboutSaved(Result<usize, SharedString>),
    /// The full profile asked for with [`Engine::fetch_page`], under the
    /// key it is kept under; or why it could not be had.
    ProfilePage {
        key: SharedString,
        page: Result<std::sync::Arc<mumble_tauri_lib::engine_api::about::Page>, SharedString>,
    },
    /// Something of screen sharing: a share began or ended, a stroke was
    /// drawn, a peer's standing changed.
    Share(crate::share::Heard),
    /// What the server said of the local user's account.
    Account(AccountNews),
    /// What the server said of the questions it asks new members, or of
    /// the local user's answers.
    Onboarding(OnboardingNews),
    /// The server said which plugins it runs: read
    /// [`Engine::server_plugins`] again.
    PluginsChanged,
    /// What the server said to the pages of its administration.
    ServerAdmin(AdminNews),
}

/// An engine, as this view sees one.
///
/// Reads are cheap copies of what the engine already holds; commands return
/// at once and report their effect through [`EngineEvent`]s.
pub(crate) trait Engine: Send + Sync + 'static {
    /// The stream of events. Called once, by the shell.
    fn events(&self) -> async_channel::Receiver<EngineEvent>;

    /// The server as it stands now.
    fn snapshot(&self) -> Snapshot;

    /// Every saved identity, in the order the user keeps them.
    fn saved_servers(&self) -> Vec<SavedServer>;

    /// The latest answer from the server at `host:port`, or `None` while it
    /// has not answered (or is down).
    fn ping(&self, host: &str, port: u16) -> Option<ServerPing>;

    /// What the latest ping of `host:port` said, the digest of its livery
    /// with it; `None` while none has come back.
    fn pinged(&self, host: &str, port: u16) -> Option<crate::livery::Pinged>;

    /// The livery of the server at `key` (`host:port`), while the engine is
    /// on it and the server has said what it looks like.
    fn live_livery(&self, key: &str) -> Option<std::sync::Arc<crate::livery::Livery>>;

    /// Ask the server at `host:port` what it looks like, without joining
    /// it; [`EngineEvent::LiveryProbed`] says what came back.
    fn probe_livery(&self, host: &str, port: u16);

    /// Who is asking for the key of the encrypted channel `channel`.
    fn key_requests(&self, channel: ChannelId) -> Vec<KeyRequest>;

    /// The server's roles, in the order it lists them. Empty where the
    /// server keeps them to its administrators, or has none.
    fn roles(&self) -> Vec<Role>;

    /// The most a picture sent to the server may weigh, in bytes: what it
    /// takes in a message. A server that says nothing takes a stock
    /// server's 128 KiB.
    fn picture_limit(&self) -> usize {
        128 * 1024
    }

    /// Whether channels sealed the Signal way can be made and read here:
    /// that takes a library that is not always installed.
    fn signal_available(&self) -> bool;

    /// The polls put to `conversation` while this client was there,
    /// oldest first, with how each stands.
    fn polls(&self, conversation: Conversation) -> Vec<Poll>;

    /// The local user has read `conversation` up to the message `id`:
    /// say so to those in it, and ask how far they have read. Only a
    /// Fancy server keeps track; elsewhere this does nothing.
    fn read_up_to(&self, conversation: Conversation, id: SharedString);

    /// The messages held that match `query`, best first. Searches what
    /// the client holds, so it may be asked off the view's thread.
    fn search_messages(&self, query: &str) -> Vec<Found>;

    /// Ask what lies behind `urls`. The answers arrive as
    /// [`EngineEvent::Previews`]; a server that does not look never
    /// answers.
    fn previews(&self, urls: Vec<SharedString>);

    /// Ask the server who may do what in `channel`. The answer is an
    /// [`EngineEvent::Acl`], or a refusal said in a notice.
    fn request_acl(&self, channel: ChannelId);

    /// Ask the server for one of its administrator's lists. It arrives as
    /// an event, or is refused with a notice.
    fn list(&self, listing: Listing);

    /// Ask the server for its registered accounts for the member list.
    /// They arrive as [`EngineEvent::Registered`]; a refusal is no news,
    /// and arrives as [`EngineEvent::DirectoryRefused`].
    fn directory(&self) {
        self.list(Listing::Registered);
    }

    /// The picture of the registered account `account`, from the last
    /// list of accounts; `None` where it has none.
    fn account_picture(&self, account: u32) -> Option<std::sync::Arc<gpui::Image>> {
        let _ = account;
        None
    }

    /// Nothing shows the accounts' pictures any more: let go of them.
    fn put_directory_away(&self) {}

    /// Ask the server for the local user's messages that wait to be sent
    /// later. The answer is an [`EngineEvent::Scheduled`].
    fn request_scheduled(&self);

    /// The labels of the certificates held, in order.
    fn certificates(&self) -> Vec<SharedString>;

    /// Delete, export or import a certificate. How it went is said in a
    /// notice; a change in [`EngineEvent::CertificatesChanged`].
    fn manage_certificate(&self, task: CertificateTask);

    /// The 24-word recovery phrase of the identity `label`.
    fn recovery_phrase(&self, label: &str) -> Result<String, String> {
        Err(format!("no recovery phrase for {label}"))
    }

    /// Give the identity `label` the seed the recovery phrase `phrase`
    /// stands for.
    fn restore_phrase(&self, label: &str, phrase: &str) -> Result<(), String> {
        let _ = phrase;
        Err(format!("nothing to restore {label} with"))
    }

    /// Ask every saved server again whether it is up. The answers arrive
    /// later, each announced by [`EngineEvent::ServersChanged`].
    fn refresh_pings(&self);

    /// Save `server`: a new record, or a replacement for the one with its id.
    fn save_server(&self, server: SavedServer);

    /// Forget the saved identity `id`.
    fn remove_server(&self, id: &str);

    /// Remember `password` for the saved identity `id`, so the next connect
    /// as it sends it without asking; `None` forgets the one remembered.
    fn remember_password(&self, id: &str, password: Option<String>) {
        let _ = (id, password);
    }

    /// Connect as the saved identity `id`, with the server's password if it
    /// wants one; without one, with the password remembered for it.
    fn connect(&self, id: &str, password: Option<String>);

    /// The same, with the one-time code of an account that signs in with a
    /// second factor. The code is used for this attempt and not kept.
    fn connect_with_code(&self, id: &str, password: Option<String>, code: Option<String>) {
        let _ = code;
        self.connect(id, password);
    }

    /// Leave the server the snapshot is of. A lost connection that was
    /// being tried again is given up.
    fn disconnect(&self);

    /// What the web client on this computer holds that this one does not,
    /// if it holds anything: its saved servers and certificates.
    fn carry_over(&self) -> Option<CarryOver>;

    /// Bring that over. The saved servers change, and a notice says what
    /// was brought. Nothing here is written over, and nothing there is
    /// touched.
    fn carry_now(&self);

    /// Try for a lost connection now, not when its pause is over.
    fn retry_now(&self);

    /// Whether a lost connection is tried for again at all. It is, unless
    /// this says otherwise.
    fn set_reconnecting(&self, reconnecting: bool);

    /// Whether a message to an encrypted channel also goes out as a plain
    /// placeholder, for clients without its encryption (Settings, Privacy).
    fn set_dual_path(&self, sending: bool) {
        let _ = sending;
    }

    /// The messages of `conversation`, oldest first.
    #[cfg(test)]
    fn messages(&self, conversation: Conversation) -> Vec<Message> {
        self.window(conversation, usize::MAX).messages
    }

    /// The whole of the message `id` of `conversation`, pictures and all,
    /// where what [`Self::window`] handed out of it is held light
    /// ([`crate::away`]). `None` for a message that is not, or is gone.
    fn whole(&self, conversation: Conversation, id: &str) -> Option<String> {
        let _ = (conversation, id);
        None
    }

    /// How long the body of the message `id` was before it was put away
    /// ([`crate::away`]), in bytes: what the heap got back for it. `None`
    /// for one that was not.
    fn kept_weight(&self, id: &str) -> Option<usize> {
        let _ = id;
        None
    }

    /// How many messages are put away, in every conversation.
    fn kept_count(&self) -> usize {
        0
    }

    /// Who holds the key of the sealed `channel`, as the server last said:
    /// read again on [`EngineEvent::KeyHolders`].
    fn key_holders(&self, channel: ChannelId) -> Vec<KeyHolder> {
        let _ = channel;
        Vec::new()
    }

    /// Ask the server who holds the key of `channel`; the answer comes as
    /// [`EngineEvent::KeyHolders`].
    fn ask_key_holders(&self, channel: ChannelId) {
        let _ = channel;
    }

    /// The newest `limit` messages of `conversation`, oldest first, and
    /// whether there are older ones. What the conversation is drawn from:
    /// a long history costs what is shown of it.
    fn window(&self, conversation: Conversation, limit: usize) -> Window;

    /// Fetch messages of `conversation` older than the message `before`
    /// from the server, where it keeps any. They are announced as a
    /// [`EngineEvent::NewMessage`].
    fn load_earlier(&self, conversation: Conversation, before: Option<SharedString>);

    /// Everything pinned in `conversation`, the pin put on last first.
    /// The whole list, not only what is among the messages on screen.
    fn pins(&self, conversation: Conversation) -> Vec<Pin>;

    /// How many messages `conversation` holds. Cheap: for asking whether
    /// [`Self::messages`] is worth reading again.
    fn message_count(&self, conversation: Conversation) -> usize;

    /// The user is looking at `conversation`: mark it read, and fetch its
    /// stored history where the server keeps one.
    fn open(&self, conversation: Conversation);

    /// Move the local user into `channel`.
    fn join_channel(&self, channel: ChannelId);

    /// Send `body` to `conversation`.
    fn send_message(&self, conversation: Conversation, body: String);

    /// Send `body` to `conversation` as a reply to the message `to`.
    fn send_reply(&self, conversation: Conversation, to: SharedString, body: String);

    /// Send the picture in `file`, an encoded image, to `conversation`,
    /// scaled down as far as the server's limit on a message asks.
    fn send_picture(&self, conversation: Conversation, file: Vec<u8>);

    /// What a shared file may be on this server: whether by a link, and
    /// whether for a while only. A server that keeps files the canon way
    /// allows both.
    fn file_sharing(&self) -> FileSharing {
        FileSharing::default()
    }

    /// Send the pictures in `files` to `conversation` in one message, as the
    /// web client sends pictures put in its composer together: they share
    /// what the server's limit on a message allows. Where that is too little
    /// for each, they go a message each.
    fn send_pictures(&self, conversation: Conversation, files: Vec<Vec<u8>>) {
        for file in files {
            self.send_picture(conversation, file);
        }
    }

    /// Send the GIF at `url` to `conversation`, answering the message
    /// `reply_to` if one is given: as the web client sends one picked.
    fn send_gif(
        &self,
        conversation: Conversation,
        url: SharedString,
        reply_to: Option<SharedString>,
    );

    /// The GIF service of the server on screen, once it has said what it
    /// offers; `None` before then and where it never will.
    fn gif_service(&self) -> Option<crate::gif::Service> {
        None
    }

    /// Share the file at `path` with `conversation`. A server that keeps
    /// no files says so in a notice.
    fn send_file(&self, conversation: Conversation, path: std::path::PathBuf);

    /// Share `files` with `conversation` in one message that also says
    /// `text`, kept by the server as `how` says. A server that keeps no
    /// files says so in a notice, and nothing is said.
    fn share(
        &self,
        conversation: Conversation,
        text: String,
        files: Vec<std::path::PathBuf>,
        how: ShareAs,
    );

    /// [`Self::share`], each file under an id the view follows it by: how
    /// far it has gone up, and whether it went, arrive as
    /// [`EngineEvent::Upload`]. A file that fails or is cancelled does not
    /// stop the rest. Where an engine follows nothing, as [`Self::share`].
    fn share_tracked(
        &self,
        conversation: Conversation,
        text: String,
        files: Vec<(SharedString, std::path::PathBuf)>,
        how: ShareAs,
    ) {
        let files = files.into_iter().map(|(_, path)| path).collect();
        self.share(conversation, text, files, how);
    }

    /// Stop the file going up under `id`, or not yet going up: it does not
    /// go, and the rest of its batch does.
    fn cancel_upload(&self, _id: SharedString) {}

    /// Fetch the shared picture kept under `key`, to be shown. It arrives
    /// as an [`EngineEvent::Shared`], with no picture if it is not one or
    /// could not be fetched.
    fn fetch_shared(&self, key: SharedString);

    /// Fetch the shared file kept under `key` and write it to `to`. How
    /// it went is said in a notice.
    fn save_file(&self, key: SharedString, to: std::path::PathBuf);

    /// What the server allows of voice messages; `None` until it has
    /// said, which is no.
    fn voice_support(&self) -> Option<crate::voice::Support>;

    /// A recorder of voice messages: made when the microphone button is
    /// first pressed, and not before.
    fn recorder(&self) -> Box<dyn crate::voice::Recorder>;

    /// A player of voice messages: made when one is first played.
    fn voice_player(&self) -> Box<dyn crate::voice::Player>;

    /// Send `clip` to `conversation` as a voice message, the way the web
    /// client sends one. Its file is let go of whether or not it went; a
    /// refusal is said in a notice.
    fn send_voice(&self, conversation: Conversation, clip: crate::voice::Clip);

    /// The microphone button: turns voice on when it is off, mutes or
    /// unmutes when it is on.
    fn toggle_microphone(&self);

    /// Deafen or undeafen the local user.
    fn toggle_deafen(&self);

    /// Turn voice off: nothing is captured and nothing is heard, until the
    /// microphone button turns it on again.
    fn turn_voice_off(&self);

    /// Whether what is heard is being written to a file.
    fn is_recording(&self) -> bool;

    /// Start writing what is heard to a file in `directory`, or with
    /// `None` stop. Where the file is, or why there is none, is said in a
    /// notice.
    fn record(&self, directory: Option<std::path::PathBuf>);

    /// The microphones and speakers the system offers. Blocking: call it
    /// off the view's thread.
    fn audio_devices(&self) -> AudioDevices;

    /// The devices in use.
    fn chosen_devices(&self) -> ChosenDevices;

    /// Use these devices from now on.
    fn choose_devices(&self, devices: ChosenDevices);

    /// The local user is writing in `conversation`. Call it as often as
    /// they type: the engine says so to the server only every few seconds.
    fn typing(&self, conversation: Conversation);

    /// How the stretches of `text`, as it stands in the composer, will be
    /// set once it is sent: in order, not overlapping, the plain ones left
    /// out. The composer sets them so while they are typed.
    fn typed(&self, text: &str) -> Vec<(std::ops::Range<usize>, Setting)>;

    /// What, typed, is sent as `html`: a sent message as its writer would
    /// type it, marks and all, to be changed and sent again.
    fn source(&self, html: &str) -> String;

    /// Make the session `id` the one the snapshot, and every command, is
    /// about.
    fn activate_session(&self, id: &str);

    /// Leave the server of the session `id`, whichever one is showing.
    fn leave_session(&self, id: &str);

    /// The window gained or lost the user's attention.
    fn set_focused(&self, focused: bool);

    /// Do `action`.
    fn act(&self, action: Action);

    /// Fetch what there is to read about `subject`; it arrives as
    /// [`EngineEvent::About`].
    fn about(&self, subject: Subject);

    /// Ask the server again what it measures of `session`'s connection,
    /// and nothing else: it arrives as [`EngineEvent::Stats`]. Asked
    /// once a second while somebody's sheet is open.
    fn watch_stats(&self, session: Session) {
        let _ = session;
    }

    /// How the microphone is used.
    fn voice_settings(&self) -> VoiceSettings;

    /// Change how the microphone is used.
    fn set_voice_settings(&self, settings: VoiceSettings);

    /// The push-to-talk key went down (`held`) or came up.
    fn push_to_talk(&self, held: bool);

    /// Tune the noise suppressor with these knobs, by their ids; a knob
    /// left out takes its usual value.
    fn tune_denoiser(&self, knobs: std::collections::BTreeMap<String, f32>);

    /// A check of the voice: the meter, the gate's calibration, hearing
    /// oneself. Made when the Voice page is open and one is started.
    fn sound_check(&self) -> Box<dyn crate::sound_check::SoundCheck>;

    /// How the voice packets fared since connecting; `None` before the
    /// server has said, or with no connection.
    fn voice_stats(&self) -> Option<crate::sound_check::Stats>;

    /// Choose who the whisper key speaks to, or `None` for nobody. The
    /// server is told now, so a whisper loses no first syllable.
    fn set_whisper_target(&self, target: Option<WhisperTarget>);

    /// The whisper key went down (`held`) or came up: while it is held
    /// the local user speaks to the whisper target and to nobody else.
    fn whisper(&self, held: bool);

    /// The application is closing: write out what is held only in memory.
    fn shutdown(&self) {}

    /// Save what the local user says about themselves: keep its full
    /// pictures in the server's file store, write its full profile if
    /// there is a new one, then the about into their comment. Answered
    /// with an [`EngineEvent::AboutSaved`].
    fn save_about(&self, save: crate::profile::Save) {
        let _ = save;
    }

    /// Fetch the full profile `page` names. Answered with an
    /// [`EngineEvent::ProfilePage`].
    fn fetch_page(&self, page: mumble_tauri_lib::engine_api::about::PageRef) {
        let _ = page;
    }

    /// Whether the server on show answers about the local user's account:
    /// a Fancy server new enough.
    fn account_offered(&self) -> bool {
        false
    }

    /// The account as the server last said it stands; `None` before then.
    fn account(&self) -> Option<AccountSettings> {
        None
    }

    /// Ask `action` of the server, proved with the account's `password`
    /// where it has one. Answered with [`EngineEvent::Account`]: an
    /// acknowledgement, and the account after it.
    fn update_account(&self, action: AccountAction, password: Option<String>) {
        let _ = (action, password);
    }

    /// Offer the account to a new device, with the `password` this device
    /// signs in with where it has one. Answered with
    /// [`AccountNews::Link`].
    fn offer_account(&self, password: Option<String>) {
        let _ = password;
    }

    /// Withdraw the offer that would become the device `device`.
    fn withdraw_offer(&self, device: String) {
        let _ = device;
    }

    /// Whether the server on show asks new members questions: a Fancy
    /// server new enough.
    fn onboarding_offered(&self) -> bool {
        false
    }

    /// The questions the server on show asks, as it last said them.
    fn onboarding_config(&self) -> Option<OnboardingConfig> {
        None
    }

    /// The local user's answers, as the server last said them or as they
    /// were last given from here.
    fn onboarding_response(&self) -> Option<OnboardingResponse> {
        None
    }

    /// Ask the server for the answers it keeps of the local user. Answered
    /// with [`OnboardingNews::Response`].
    fn request_onboarding_response(&self) {}

    /// Give the server the local user's answers.
    fn submit_onboarding(&self, response: OnboardingResponse) {
        let _ = response;
    }

    /// Tell the server ahead of time who the slot `slot` reaches; `None`
    /// empties it.
    fn register_whisper(
        &self,
        slot: u8,
        reach: Option<mumble_tauri_lib::engine_api::whisper::WhisperReach>,
    ) {
        let _ = (slot, reach);
    }

    /// The key of the slot `slot` went down (`reach` given) or came up.
    fn whisper_slot(
        &self,
        slot: u8,
        reach: Option<mumble_tauri_lib::engine_api::whisper::WhisperReach>,
    ) {
        let _ = (slot, reach);
    }

    /// Where somebody is on any server the engine is on: by `hash` on every
    /// one, else by `name` on the session `session`. The session they were
    /// found on, and theirs there.
    fn find_user(
        &self,
        hash: Option<&str>,
        name: &str,
        session: Option<&str>,
    ) -> Option<(SharedString, u32)> {
        let _ = (hash, name, session);
        None
    }

    /// The plugins the server on show says it runs.
    fn server_plugins(&self) -> Vec<ServerPlugin> {
        Vec::new()
    }

    /// The settings an operator may change, as the server on show last
    /// said them; `None` before it has.
    fn server_settings(&self) -> Option<ServerSettingsSnapshot> {
        None
    }

    /// Ask the server for its settings. Answered with
    /// [`AdminNews::Settings`], or with nothing by a server that will not
    /// say them.
    fn request_server_settings(&self) {}

    /// Change the settings in `changed`. The server says them again once
    /// it has taken them; [`AdminNews::SettingsRefused`] when they did not
    /// go out.
    fn save_server_settings(&self, changed: Vec<ServerSetting>) {
        let _ = changed;
    }

    /// Ask for the local user's own invites, or everybody's (`everyone`),
    /// as the request `request`. Answered with [`InvitesNews::Listed`] or
    /// [`InvitesNews::Refused`]; a server without invites never answers.
    fn list_invites(&self, request: SharedString, everyone: bool) {
        let _ = (request, everyone);
    }

    /// Write `edit` to the livery of the server the engine has open. The
    /// server pushes the new livery to everyone on it
    /// ([`EngineEvent::LiveryChanged`]); [`AdminNews::LiveryRefused`] when
    /// the change did not go out.
    fn update_livery(&self, edit: LiveryEdit) {
        let _ = edit;
    }

    /// Whether the server on screen keeps emotes of its own, as far as the
    /// engine has learnt; asked once a connection is made.
    fn custom_emotes(&self) -> bool {
        false
    }

    /// Ask for the server's emotes: answered with [`EmotesNews::Listed`] or
    /// [`EmotesNews::Unlisted`].
    fn list_server_emotes(&self) {}

    /// Add `emote`: answered with [`EmotesNews::Added`], then the new set,
    /// or [`EmotesNews::Failed`].
    fn add_server_emote(&self, emote: NewEmote) {
        let _ = emote;
    }

    /// Remove the emote `shortcode`: answered as
    /// [`Engine::add_server_emote`] is.
    fn remove_server_emote(&self, shortcode: SharedString) {
        let _ = shortcode;
    }

    /// Revoke the invite `code`, as the request `request`. Answered with
    /// [`InvitesNews::Revoked`] or [`InvitesNews::Refused`].
    fn revoke_invite(&self, request: SharedString, code: SharedString) {
        let _ = (request, code);
    }

    /// Where the Signal bridge stands; `None` where nothing could say.
    /// Looks on the disk: ask when it is about to be shown, not each frame.
    fn signal_bridge(&self) -> Option<SignalBridge> {
        None
    }

    /// What the server on show says of its version and wire, which the
    /// administration's pages are offered by.
    fn server_facts(&self) -> ServerFacts {
        ServerFacts::default()
    }

    /// Ask something of the server's plugins. The answer arrives as an
    /// [`EngineEvent::ServerAdmin`]; an engine with no server says nothing.
    fn plugin_admin(&self, _task: PluginTask) {}

    /// Which file store the server runs, if any: what its file server page
    /// is offered by.
    fn file_store(&self) -> Option<FileStore> {
        None
    }

    /// Ask `task` of the server's file store; answered as
    /// [`EngineEvent::ServerAdmin`].
    fn file_admin(&self, _task: FileTask) {}

    /// Ask the server's audit log; answered as [`EngineEvent::ServerAdmin`].
    fn audit_query(&self, _query: AuditQuery) {}

    /// Ask how the server is; answered as [`AdminNews::Health`]. An engine
    /// with no server says nothing.
    fn server_health(&self) {}

    /// Whether the server publishes its health to an administrator: what
    /// the health page is offered by.
    fn publishes_health(&self) -> bool {
        false
    }

    /// What the server last said of its audit log, if anything.
    fn audit_facts(&self) -> Option<AuditFacts> {
        None
    }

    /// Screen sharing: what can be shared, sharing it, watching others',
    /// and drawing on them.
    fn media(&self) -> std::sync::Arc<dyn crate::share::Media>;
}
