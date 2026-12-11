//! The engine, as a library.
//!
//! What a view that is not the Tauri application links against: a handle to
//! start the engine, the commands a client needs to be a client, and the
//! engine's events as plain values. Deliberately small - connecting, the
//! channel tree, who is where, text chat and voice - and it grows with what
//! such a view actually draws.
//!
//! Everything here is a thin, typed layer over the same `state/` the Tauri
//! commands call; nothing is implemented twice.

pub mod about;
pub mod account;
pub mod carry;
pub mod clock;
pub mod emotes;
pub mod identity;
pub mod jumps;
pub mod keys;
pub mod privacy;
pub mod reset;
pub mod gifs;
pub mod invites;
pub mod legacy_picture;
pub mod sharing;
pub mod livery;
pub mod media;
pub mod onboarding;
pub mod plugins;
pub mod server_settings;
pub mod server_admin;
pub mod server_health;
pub mod file_admin;
pub mod audit;
pub mod voice;
pub mod whisper;
pub mod audio;
pub use livery::{LiveryArt, LiveryChange, LiveryColours, LiveryInfo, LiveryTagInfo};
#[cfg(feature = "logs")]
pub mod logs;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::constants::DM_CHANNEL_PREFIX;
use crate::state::core_event::{CoreEvent, Event};
use crate::state::host::{
    AppDirs, EventSink, Host, HostParts, NoBackgroundService, NoSignalInterceptor, Notifier,
};
use crate::state::pchat::IdentityStore;
use crate::state::types::{
    AclEntryInput, AclGroupInput, AclInput, BanEntryInput, ChannelEntry, ChatMessage,
    ConnectionStatus, RegisteredUserUpdate, UserEntry, VoiceState,
};
use crate::state::types::{AclPayload, PageRequest, SearchFilter};
use crate::state::{AppState, Credentials, LinkEmbed, WhisperEntry};
use mumble_protocol::state::PchatProtocol;

/// How what is typed will be set once it is sent: for a field that sets it
/// so while it is typed. The reading is the one a sent message is made by.
pub use crate::markup::{Setting, Typed, source, typed};

/// Where the engine keeps its files.
#[derive(Debug, Clone)]
pub struct EngineDirs {
    /// Certificates, identities and message keys. Created on demand.
    pub data: PathBuf,
    /// Files the system may delete, if the platform has such a place.
    pub cache: Option<PathBuf>,
}

/// Where the connection to the server stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    /// Not connected.
    Disconnected,
    /// A connection attempt is under way.
    Connecting,
    /// Connected and synchronised.
    Connected,
}

/// The local voice state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    /// Voice is off: nothing is captured and nothing is heard.
    Off,
    /// Hearing and transmitting.
    On,
    /// Hearing, with the microphone muted.
    Muted,
}

/// What a server that refused a connection wants typed before the next try.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wanted {
    /// Nothing that typing would mend.
    #[default]
    Nothing,
    /// A password: the name's own, or the server's.
    Password,
    /// The one-time code of an account with a second factor.
    Code,
}

impl Wanted {
    /// Read from the kind of refusal, as the server numbers it, and from
    /// its words where it gave no kind: older servers refuse a wrong
    /// password without one.
    #[must_use]
    pub fn of(kind: Option<i32>, reason: &str) -> Self {
        use mumble_protocol::proto::mumble_tcp::reject::RejectType;
        let said = reason.to_lowercase();
        match kind.map(RejectType::try_from) {
            Some(Ok(RejectType::TotpRequired | RejectType::TotpInvalid)) => Self::Code,
            Some(Ok(RejectType::WrongUserPw | RejectType::WrongServerPw)) => Self::Password,
            Some(_) => Self::Nothing,
            None if said.contains("two-factor") || said.contains("authentication code") => {
                Self::Code
            }
            None if said.contains("password") || said.contains("certificate") => Self::Password,
            None => Self::Nothing,
        }
    }
}

/// Something that happened in the engine. Each says what to read again.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineEvent {
    /// A connection attempt has started.
    Connecting,
    /// The server accepted the connection and sent its initial state.
    Connected,
    /// The session ended, by either side.
    Disconnected {
        /// Why, when the engine knows.
        reason: Option<String>,
    },
    /// The server refused the connection or removed the user.
    Rejected {
        /// The server's words.
        reason: String,
        /// What it wants typed before the next try.
        wants: Wanted,
    },
    /// Channels, users or their properties changed.
    StateChanged,
    /// The local user is now in another channel.
    CurrentChannelChanged,
    /// A user started or stopped talking.
    UserTalking {
        /// The session that is talking, or has stopped.
        session: u32,
        /// Whether it is talking now.
        talking: bool,
    },
    /// The local voice state changed.
    VoiceChanged,
    /// A channel received, changed or lost a message.
    NewMessage {
        /// The channel.
        channel: u32,
    },
    /// A direct message arrived from, or was sent to, this user.
    NewDirectMessage {
        /// The other party's session.
        session: u32,
    },
    /// The counts of unread messages changed.
    UnreadChanged,
    /// Something happened that the user should hear of while they are
    /// looking elsewhere: show a system notification.
    Notify {
        /// Who or what it is about.
        title: String,
        /// What happened, as plain text.
        body: String,
    },
    /// Ask for the user's attention without interrupting them.
    Attention,
    /// The server refused something the user asked for: entering a channel,
    /// sending a message that is too long.
    Denied {
        /// The server's words, where it gave any.
        reason: Option<String>,
        /// The permission that was missing, as Mumble's bits, where the
        /// server said.
        permission: Option<u32>,
        /// The channel it was missing in, where the server said.
        channel: Option<u32>,
    },
    /// Somebody is writing in a channel. Said again every few seconds for
    /// as long as they are; nothing says when they stop.
    Typing {
        /// The channel they are writing in.
        channel: u32,
        /// Who is writing.
        session: u32,
    },
    /// A reaction was put on a message, or taken off it.
    Reaction {
        /// The channel the message is in.
        channel: u32,
        /// The reaction.
        reaction: ReactionInfo,
        /// Whether it was put on; `false` when it was taken off.
        added: bool,
    },
    /// The local user started whispering, or stopped.
    Whispering(bool),
    /// Who is asking for the key of an encrypted channel changed: read
    /// [`EngineHandle::key_requests`] again.
    KeyRequests {
        /// The channel.
        channel: u32,
    },
    /// Who holds the key of a channel whose history is sealed changed:
    /// read [`EngineHandle::key_holders`] again.
    KeyHolders {
        /// The channel.
        channel: u32,
    },
    /// Somebody else put a poll to a channel.
    Poll(PollInfo),
    /// Somebody else answered a poll.
    PollVote(PollVoteInfo),
    /// How far each reader of a channel has read: said when one of them
    /// reads on, and in answer to [`EngineHandle::request_readers`].
    Readers {
        /// The channel.
        channel: u32,
        /// Its readers; one who has read nothing is not among them.
        readers: Vec<ReaderInfo>,
    },
    /// The server looked behind links asked about with
    /// [`EngineHandle::link_previews`].
    LinkPreviews(Vec<LinkPreview>),
    /// The messages of the local user's that wait to be sent later: in
    /// answer to [`EngineHandle::request_scheduled`].
    Scheduled(Vec<ScheduledInfo>),
    /// The server took a message to send later, or a cancellation of one;
    /// `refused` says why not, when it did not.
    ScheduleAnswered {
        /// The server's words, when it refused.
        refused: Option<String>,
    },
    /// The server answered [`EngineHandle::request_acl`].
    Acl(AclInfo),
    /// The server answered [`EngineHandle::request_bans`].
    Bans(Vec<BanInfo>),
    /// The server answered [`EngineHandle::request_registered`].
    Registered(Vec<RegisteredInfo>),
    /// The server answered [`EngineHandle::request_user_stats`].
    UserStats(UserStats),
    /// The reactions a channel's messages already carried, read from the
    /// server's store.
    Reactions {
        /// The channel.
        channel: u32,
        /// Every reaction on its messages.
        reactions: Vec<ReactionInfo>,
    },
    /// A message was pinned in a channel, or its pin taken off. The
    /// message, if it is held, already says so.
    Pin {
        /// The channel the message is in.
        channel: u32,
        /// The pin.
        pin: PinInfo,
        /// Whether it was put on; `false` when it was taken off.
        pinned: bool,
    },
    /// Everything pinned in a channel, read from the server's store:
    /// also the messages too far back to be held.
    Pins {
        /// The channel.
        channel: u32,
        /// Every pin in it.
        pins: Vec<PinInfo>,
    },
    /// A server the engine is on said what it looks like, or changed it:
    /// read [`EngineHandle::livery`] again.
    Livery,
    /// A file given to [`EngineHandle::share_files`] under `upload_id` has
    /// gone this far up.
    UploadProgress {
        /// The id it was given to share under.
        upload_id: String,
        /// How much has gone.
        bytes_sent: u64,
        /// How much there is.
        total_bytes: u64,
    },
    /// What the server allows of voice messages: in answer to
    /// [`EngineHandle::request_voice_support`], and whenever it changes.
    VoiceSupport(voice::VoiceSupport),
    /// How the voice message being recorded is going.
    VoiceRecording(voice::VoiceRecording),
    /// The microphone's level while the meter runs
    /// ([`EngineHandle::start_meter`]), after the filters: what the gate
    /// sees, from 0 to 1 in millionths.
    MicLevel {
        /// Its loudness.
        rms: u32,
        /// Its loudest sample.
        peak: u32,
    },
    /// The gate calibrated itself from what the meter heard: read
    /// [`EngineHandle::audio_settings`] again.
    GateCalibrated,
    /// How hearing oneself is going.
    Replay(audio::Replay),
    /// How the voice packets fared since connecting.
    VoiceStats(audio::VoiceStats),
    /// WebRTC signalling for a screen share: an announcement, or what a
    /// peer of the view's waits for. Arrives on the engine's receive thread.
    WebRtcSignal(media::SignalInfo),
    /// A stroke drawn over a shared screen, or a clearing of strokes.
    DrawStroke(media::StrokeInfo),
    /// What the server's GIF service offers: in answer to
    /// [`EngineHandle::request_gif_support`].
    GifSupport(gifs::GifSupport),
    /// A page of GIFs: in answer to [`EngineHandle::request_gif_search`].
    GifPage(gifs::GifPage),
    /// The server would not search: in answer to
    /// [`EngineHandle::request_gif_search`].
    GifRefused(gifs::GifRefused),
    /// How the local user's account stands, as the server said: asked
    /// for with [`account::AccountAction::Query`], and after each change.
    Account(account::AccountSettings),
    /// How one change asked with [`EngineHandle::update_account`] went.
    AccountAck(account::AccountAck),
    /// The questions the server asks new members, as it said them after
    /// connecting or changed them.
    OnboardingConfig(onboarding::OnboardingConfig),
    /// The local user's answers as the server keeps them, or that it keeps
    /// none: in answer to
    /// [`EngineHandle::request_onboarding_response`].
    OnboardingResponse(Option<onboarding::OnboardingResponse>),
    /// The server said which plugins it runs: read
    /// [`EngineHandle::server_plugins`] again.
    PluginsChanged,
    /// The server said the settings an operator may change: read
    /// [`EngineHandle::server_settings`] again.
    ServerSettings,
    /// The server answered a request about invites.
    Invites(invites::InvitesAnswer),
    /// The server's plugins as its administrator sees them: in answer to
    /// [`EngineHandle::request_server_plugins`], and after each change.
    PluginAdminList(server_admin::AdminPlugins),
    /// How a request about one of the server's plugins went.
    PluginAdminAck(server_admin::PluginAck),
    /// A page of the audit log, in answer to [`EngineHandle::query_audit`].
    AuditPage(audit::AuditPage),
    /// A new entry of the audit log, for a live tail.
    AuditEntry(audit::AuditEntry),
    /// What the server says of its audit log changed.
    AuditConfig(audit::AuditFacts),
}

/// What a server says of itself once connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerDetails {
    /// The host connected to.
    pub host: String,
    /// The port connected to.
    pub port: u16,
    /// How many users are on it.
    pub users: u32,
    /// How many it admits, where it said.
    pub max_users: Option<u32>,
    /// The server software's release, where it said.
    pub release: Option<String>,
    /// The system it runs on, where it said.
    pub os: Option<String>,
    /// The protocol version it speaks, where it said.
    pub protocol: Option<String>,
    /// The most a client may send, in bits a second, where it said.
    pub max_bandwidth: Option<u32>,
    /// Whether it speaks the Fancy extensions.
    pub fancy: bool,
}

/// What a server knows of one user's connection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserStats {
    /// Whose.
    pub session: u32,
    /// The round trip over TCP, in milliseconds.
    pub tcp_ping_ms: u32,
    /// The round trip over UDP, in milliseconds; zero when voice is
    /// tunnelled.
    pub udp_ping_ms: u32,
    /// How long they have been connected, in seconds.
    pub online_secs: Option<u32>,
    /// How long since they last did anything, in seconds.
    pub idle_secs: Option<u32>,
    /// Their client's version.
    pub version: Option<String>,
    /// The system their client runs on.
    pub os: Option<String>,
    /// Their address; a server tells only an administrator.
    pub address: Option<String>,
    /// What the owner calls this device; set on the entries in `devices`.
    pub device_name: Option<String>,
    /// Each device of a user on several, each under its own session. A
    /// server tells only an administrator, and only when there is more than
    /// one; empty otherwise.
    pub devices: Vec<UserStats>,
    /// The control channel's round trips, as the server measured them.
    pub tcp: RoundTrips,
    /// The voice channel's round trips; all zero when voice is tunnelled.
    pub udp: RoundTrips,
    /// How much they send, in bytes a second, where the server said.
    pub bandwidth: Option<u32>,
    /// Whether their certificate is a strong one. A server tells only an
    /// administrator and the user themselves, so `None` is unknown, never
    /// weak.
    pub strong_certificate: Option<bool>,
    /// Whether their client speaks Opus; told as `strong_certificate` is.
    pub opus: Option<bool>,
    /// Voice packets the server took from them since they connected.
    pub from_client: Option<PacketCounts>,
    /// Voice packets the server sent them since they connected.
    pub from_server: Option<PacketCounts>,
    /// The same counts over the server's last few seconds only.
    pub rolling: Option<RollingCounts>,
}

/// One channel's round trips, as a server measured them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoundTrips {
    /// How many pings went over it.
    pub packets: u32,
    /// Their average, in microseconds.
    pub average_us: u32,
    /// How far they strayed from it, in microseconds: the square root of
    /// the variance the server sends, as Mumble's own client shows it.
    pub deviation_us: u32,
}

/// What became of voice packets one way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PacketCounts {
    /// Those that came in time.
    pub good: u32,
    /// Those that came, but too late to play.
    pub late: u32,
    /// Those that never came.
    pub lost: u32,
    /// How often the stream's crypt state had to be set again.
    pub resync: u32,
}

/// Packet counts over a window of recent seconds rather than the whole
/// connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RollingCounts {
    /// How many seconds the window holds.
    pub window_secs: u32,
    /// Those the server took from them in it.
    pub from_client: PacketCounts,
    /// Those the server sent them in it.
    pub from_server: PacketCounts,
}

impl PacketCounts {
    fn counted(packets: crate::state::types::PacketStats) -> Self {
        Self {
            good: packets.good,
            late: packets.late,
            lost: packets.lost,
            resync: packets.resync,
        }
    }
}

impl RoundTrips {
    fn measured(packets: u32, average_ms: f32, variance: f32) -> Self {
        let deviation = if variance.is_finite() && variance > 0.0 {
            variance.sqrt()
        } else {
            0.0
        };
        Self {
            packets,
            average_us: whole_us(average_ms),
            deviation_us: whole_us(deviation),
        }
    }
}

impl From<crate::state::types::UserStatsPayload> for UserStats {
    fn from(payload: crate::state::types::UserStatsPayload) -> Self {
        Self {
            session: payload.session,
            tcp_ping_ms: whole_ms(payload.tcp_ping_avg),
            udp_ping_ms: whole_ms(payload.udp_ping_avg),
            online_secs: payload.onlinesecs,
            idle_secs: payload.idlesecs,
            os: match (payload.os, payload.os_version) {
                (Some(os), Some(version)) if !version.is_empty() => {
                    Some(format!("{os} {version}"))
                }
                (os, _) => os,
            },
            version: payload.version,
            address: payload.address,
            device_name: payload.device_name,
            devices: payload.devices.into_iter().map(Self::from).collect(),
            tcp: RoundTrips::measured(
                payload.tcp_packets,
                payload.tcp_ping_avg,
                payload.tcp_ping_var,
            ),
            udp: RoundTrips::measured(
                payload.udp_packets,
                payload.udp_ping_avg,
                payload.udp_ping_var,
            ),
            bandwidth: payload.bandwidth,
            strong_certificate: payload.strong_certificate,
            opus: payload.opus,
            from_client: payload.from_client.map(PacketCounts::counted),
            from_server: payload.from_server.map(PacketCounts::counted),
            rolling: payload.rolling_stats.map(|rolling| RollingCounts {
                window_secs: rolling.time_window,
                from_client: PacketCounts::counted(rolling.from_client),
                from_server: PacketCounts::counted(rolling.from_server),
            }),
        }
    }
}

/// Who a whisper goes to instead of the channel the speaker is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhisperTarget {
    /// One user, wherever they are.
    User(u32),
    /// Everybody in a channel: a shout.
    Channel(u32),
}

impl WhisperTarget {
    fn entries(self) -> Vec<WhisperEntry> {
        let blank = WhisperEntry {
            sessions: Vec::new(),
            channel_id: None,
            group: None,
            links: false,
            children: false,
        };
        vec![match self {
            Self::User(session) => WhisperEntry {
                sessions: vec![session],
                ..blank
            },
            Self::Channel(channel) => WhisperEntry {
                channel_id: Some(channel),
                ..blank
            },
        }]
    }
}

/// The one slot this API whispers at. A view with one whisper key has one
/// target at a time.
const WHISPER_SLOT: u8 = 1;

/// What to change about a channel; what is `None` is left as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelChange {
    /// Its name.
    pub name: Option<String>,
    /// What is said about it, as plain text; empty says nothing.
    pub description: Option<String>,
    /// The password it is entered with; empty lets anybody in.
    pub password: Option<String>,
}

/// How many messages one deletion names at most, when many are deleted.
const PURGE_CHUNK: usize = 100;

/// A channel to be made, with everything that can be said of one at once.
/// What is left as it defaults is left to the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewChannel {
    /// The channel it is made in.
    pub parent: u32,
    /// What it is called.
    pub name: String,
    /// What is said about it.
    pub description: Option<String>,
    /// What it is entered with; only a Fancy server keeps one.
    pub password: Option<String>,
    /// How many may be in it at once.
    pub max_users: Option<u32>,
    /// Where it stands among its siblings: lower comes first.
    pub position: Option<i32>,
    /// Gone when the last one in it leaves.
    pub temporary: bool,
    /// Shown only to those let in; only a Fancy server hides any.
    pub hidden: bool,
    /// What becomes of what is said in it.
    pub history: History,
}

/// What becomes of the messages of a channel being created.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum History {
    /// Gone when they have been read: stock Mumble.
    #[default]
    None,
    /// Kept by the server, under its own key, for whoever joins later.
    OnServer,
    /// Kept by the server sealed with a key it does not have. Those in
    /// the channel pass the key on to those who join, when they agree to.
    EndToEnd,
    /// Sealed the Signal way: each sender's key goes to those in the
    /// channel as they speak, and nothing said before somebody came is
    /// theirs to read. Needs the Signal bridge library; see
    /// [`EngineHandle::signal_available`].
    Signal,
}

/// Somebody who joined an encrypted channel and asks for its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRequestInfo {
    /// Who: their certificate's hash, which names them to an answer.
    pub hash: String,
    /// Their name.
    pub name: String,
}

/// A file shared in a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentInfo {
    /// The file's name.
    pub filename: String,
    /// Its size in bytes, where the sender said.
    pub size: Option<u64>,
    /// What the server keeps it under: what
    /// [`EngineHandle::save_shared_file`] is asked for it by.
    pub key: Option<String>,
    /// A link anyone holding it can fetch the file from, where it has one.
    pub url: Option<String>,
    /// Who can reach it, as the sender said: `session`, `public` or
    /// `password`.
    pub mode: Option<String>,
    /// When the server lets go of it, in seconds since 1970; `None` for
    /// never, or not said.
    pub expires_at: Option<u64>,
    /// What a small picture standing in for it is kept under, where there
    /// is one: fetched the way the file is.
    pub thumb_key: Option<String>,
    /// How large the picture is in pixels, where it is one and the sender
    /// measured it.
    pub pixels: Option<(u32, u32)>,
    /// Where it is a recorded voice message: its length and loudness, as
    /// its sender said.
    pub voice: Option<voice::VoiceNote>,
}

/// Who can reach a shared file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Reach {
    /// Those it is shared with: every fetch is signed for whoever asks.
    #[default]
    Here,
    /// Anybody holding its link.
    Link,
    /// Anybody holding its link who also knows this password. The file is
    /// sealed with it: the server cannot read it.
    Password(String),
}

impl Reach {
    /// What a message says of it.
    const fn mode(&self) -> &'static str {
        match self {
            Self::Here => "session",
            Self::Link => "public",
            Self::Password(_) => "password",
        }
    }
}

/// How a batch of files is shared: one answer for all of them, because who
/// may see it is a property of the message.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShareAs {
    /// Who can reach them.
    pub reach: Reach,
    /// How long the server keeps them, in seconds; 0 for as long as it
    /// keeps anything.
    pub lasts_secs: u64,
}

/// One file of a batch to share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToShare {
    /// The file.
    pub path: PathBuf,
    /// A small copy that stands in for it where it is a picture, so that a
    /// reader sees it without fetching all of it.
    pub stand_in: Option<PathBuf>,
    /// How large the picture is in pixels, where it is one.
    pub pixels: Option<(u32, u32)>,
    /// The picture as a stock Mumble client is to be shown it, where it is
    /// one: a copy goes inline beside its mark.
    pub legacy: Option<legacy_picture::LegacyPicture>,
    /// What its upload is called in [`EngineEvent::UploadProgress`] and to
    /// [`EngineHandle::cancel_upload`]; empty for an upload nobody follows.
    pub upload_id: String,
}

/// A file of a batch that did not go: cancelled, or refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsent {
    /// The `upload_id` it was given to share under.
    pub upload_id: String,
    /// Why: [`CANCELLED`] where it was cancelled.
    pub why: String,
}

/// Why a file that was cancelled did not go, as [`Unsent::why`] says it.
pub const CANCELLED: &str = "upload cancelled";

/// Uploads cancelled before they started: a batch skips each when it comes
/// to it.
fn cancelled_early() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static EARLY: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    EARLY.get_or_init(std::sync::Mutex::default)
}

/// Whether the upload `upload_id` was cancelled before it started; it is
/// forgotten as it is asked.
fn was_cancelled_early(upload_id: &str) -> bool {
    !upload_id.is_empty()
        && cancelled_early()
            .lock()
            .is_ok_and(|mut early| early.remove(upload_id))
}

/// The mark a shared file is written into a message as: a comment, so a
/// client that does not know it draws nothing.
const FILE_MARK: &str = "<!-- FANCY_FILE:";
const MARK_END: &str = " -->";

/// The files shared in the message `html`, in order.
pub fn attachments_in(html: &str) -> Vec<AttachmentInfo> {
    use base64::Engine as _;
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find(FILE_MARK) {
        rest = &rest[at + FILE_MARK.len()..];
        let Some(end) = rest.find(MARK_END) else {
            break;
        };
        let stated = base64::engine::general_purpose::STANDARD
            .decode(&rest[..end])
            .ok()
            .and_then(|json| serde_json::from_slice::<serde_json::Value>(&json).ok());
        rest = &rest[end..];
        let Some(stated) = stated else {
            continue;
        };
        let text = |name: &str| {
            stated
                .get(name)
                .and_then(serde_json::Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let (key, url) = (text("key"), text("url"));
        let number = |name: &str| stated.get(name).and_then(serde_json::Value::as_u64);
        let side = |name: &str| number(name).and_then(|side| u32::try_from(side).ok());
        // A mark that names no file, or no way to it, is not a file.
        if let Some(filename) = text("filename").filter(|_| key.is_some() || url.is_some()) {
            found.push(AttachmentInfo {
                filename,
                size: number("sizeBytes"),
                key,
                url,
                mode: text("mode"),
                expires_at: number("expiresAt").filter(|at| *at > 0),
                thumb_key: text("thumbKey"),
                pixels: side("width").zip(side("height")),
                voice: stated.get("voice").and_then(voice::VoiceNote::stated),
            });
        }
    }
    found
}

/// The mark a reply names the message it answers with.
const QUOTE_MARK: &str = "<!-- FANCY_QUOTE:";

/// The id of the message that the message `html` is a reply to.
pub fn reply_target(html: &str) -> Option<&str> {
    let after = &html[html.find(QUOTE_MARK)? + QUOTE_MARK.len()..];
    let id = &after[..after.find(MARK_END)?];
    (!id.is_empty()).then_some(id)
}

/// `text` as the message that answers the message `to`.
fn reply_html(to: &str, text: &str) -> String {
    // The id goes into a comment: nothing in it may end one.
    let to = to
        .chars()
        .filter(|c| !matches!(c, '<' | '>'))
        .collect::<String>()
        .replace("--", "");
    format!("{QUOTE_MARK}{to}{MARK_END}{text}")
}

/// `html`, escaped text, with every `@Name` of somebody on the server made
/// the mention a Fancy client draws as one and tells them of; `@everyone`
/// and `@here` likewise. Another client reads the `@Name` it always was.
///
/// A mention starts a word and ends one: `mail@Rin.example` names nobody,
/// and with a Rin and a Rina on the server `@Rina` is Rina.
fn with_mentions(html: &str, users: &[(u32, String)]) -> String {
    if !html.contains('@') {
        return html.to_owned();
    }
    // Names as they stand in the escaped text, longest first.
    let mut names: Vec<(String, String)> = users
        .iter()
        .filter(|(_, name)| !name.is_empty())
        .map(|(session, name)| {
            (
                escape_html(name),
                format!(r#"class="mention mention-user" data-mention-session="{session}""#),
            )
        })
        .chain(["everyone", "here"].map(|all| {
            (
                all.to_owned(),
                format!(r#"class="mention mention-{all}" data-mention-{all}="1""#),
            )
        }))
        .collect();
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));

    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('@') {
        let starts_word = rest[..at]
            .chars()
            .next_back()
            .or_else(|| out.chars().next_back())
            .is_none_or(|before| !before.is_alphanumeric());
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let named = names.iter().find(|(name, _)| {
            starts_word
                && after.starts_with(name.as_str())
                && after[name.len()..]
                    .chars()
                    .next()
                    .is_none_or(|next| !next.is_alphanumeric())
        });
        match named {
            Some((name, attributes)) => {
                out.push_str(&format!("<span {attributes}>@{name}</span>"));
                rest = &after[name.len()..];
            }
            None => {
                out.push('@');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The message that shares a file kept under `key`: the mark every Fancy
/// client draws a card from, and beside it a line for a client that draws
/// a comment as nothing.
fn file_message(filename: &str, size: u64, key: &str, expires_at: u64) -> String {
    file_mark(&AttachmentInfo {
        filename: filename.to_owned(),
        size: Some(size),
        key: Some(key.to_owned()),
        url: None,
        mode: None,
        expires_at: Some(expires_at).filter(|at| *at > 0),
        thumb_key: None,
        pixels: None,
        voice: None,
    })
}

/// The mark one shared file is written into a message as, and the line a
/// client that does not know the mark shows in its place: with the file's
/// link, where anybody may follow it.
fn file_mark(file: &AttachmentInfo) -> String {
    let (mark, line) = file_mark_parts(file);
    mark + &line
}

/// The part of a message that shares `file`, described as `info`.
fn shared_part(file: &ToShare, info: AttachmentInfo) -> legacy_picture::Part {
    let (mark, _) = file_mark_parts(&info);
    // The web client's `durableLink`: a public share's own `https` address,
    // where the share does not expire: an expiring link would sit in every
    // stock client's log after it stopped working.
    let link = info.url.clone().filter(|url| {
        info.mode.as_deref() == Some("public")
            && info.expires_at.is_none()
            && url.len() > 8
            && url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
            && !url.chars().any(char::is_whitespace)
    });
    let line = legacy_picture::file_line(
        &info.filename,
        info.size,
        link.as_deref(),
        info.mode.as_deref() == Some("password"),
    );
    legacy_picture::Part {
        mark,
        line,
        picture: file.legacy.clone(),
        name: info.filename,
        link,
    }
}

/// [`file_mark`] in its two parts: the mark, and the fenced line.
fn file_mark_parts(file: &AttachmentInfo) -> (String, String) {
    use base64::Engine as _;
    let size = file.size.unwrap_or_default();
    let mut stated = serde_json::json!({
        "url": file.url.as_deref().unwrap_or_default(),
        "filename": file.filename,
        "sizeBytes": size,
        "mode": file.mode.as_deref().unwrap_or("session"),
        "expiresAt": file.expires_at,
        "key": file.key.as_deref().unwrap_or_default(),
    });
    if let Some(thumb) = &file.thumb_key {
        stated["thumbKey"] = thumb.as_str().into();
    }
    if let Some((width, height)) = file.pixels {
        stated["width"] = width.into();
        stated["height"] = height.into();
    }
    let link = match file.url.as_deref().filter(|url| !url.is_empty()) {
        Some(url) => format!(": {}", escape_html(url)),
        None => String::new(),
    };
    (
        format!(
            "{FILE_MARK}{}{MARK_END}",
            base64::engine::general_purpose::STANDARD.encode(stated.to_string()),
        ),
        format!(
            "<!-- FANCY_LEGACY -->{} ({size} bytes), shared as a file{link}<!-- /FANCY_LEGACY -->",
            escape_html(&file.filename),
        ),
    )
}

/// The file server a server runs as a plugin, as it told this client it
/// is reached: one that takes files over HTTP, where a server that speaks
/// the canon hands out a place to put each one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PluginFiles {
    /// Where it is reached from here.
    base_url: String,
    /// Where it says it is, which is what the links it hands out start
    /// with: behind a proxy the two differ.
    told_url: String,
    session: u32,
    upload_token: String,
    /// What a fetch of a file shared with those here is signed with.
    session_jwt: String,
}

impl PluginFiles {
    /// Read out of what the plugin sent on connecting; `over` is where the
    /// server says its HTTP side is reached, which wins where it says.
    fn told(told: &[u8], over: Option<&str>) -> Option<Self> {
        let told: serde_json::Value = serde_json::from_slice(told).ok()?;
        let text = |name: &str| told.get(name).and_then(serde_json::Value::as_str);
        let told_url = text("base_url")?.trim_end_matches('/').to_owned();
        let base_url = over
            .map(|over| over.trim_end_matches('/'))
            .filter(|over| !over.is_empty())
            .map_or_else(|| told_url.clone(), str::to_owned);
        Some(Self {
            base_url,
            told_url,
            session: u32::try_from(told.get("session_id")?.as_u64()?).ok()?,
            upload_token: text("upload_token")?.to_owned(),
            session_jwt: text("session_jwt").unwrap_or_default().to_owned(),
        })
    }

    /// `url`, a link the plugin handed out, as it is reached from here.
    fn reached(&self, url: &str) -> String {
        match url.strip_prefix(&self.told_url) {
            Some(rest) if self.told_url != self.base_url => format!("{}{rest}", self.base_url),
            _ => url.to_owned(),
        }
    }
}

/// What kind of file `filename` says it is, for the kinds a browser shows
/// instead of saving: a link to a picture then opens as a picture.
fn kind_of(filename: &str) -> Option<String> {
    let ending = filename.rsplit_once('.')?.1.to_ascii_lowercase();
    let kind = match ending.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        _ => return None,
    };
    Some(kind.to_owned())
}

/// A poll put to a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollInfo {
    /// The channel it was put to.
    pub channel: u32,
    /// What names it to a vote.
    pub id: String,
    /// What is asked.
    pub question: String,
    /// The answers to choose from.
    pub options: Vec<String>,
    /// Whether more than one answer may be chosen.
    pub multiple: bool,
    /// Who asked.
    pub creator: u32,
    /// Their name, where the server gave it.
    pub creator_name: Option<String>,
}

/// One user's answer to a poll: all of it, replacing what they answered
/// before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollVoteInfo {
    /// The channel the poll was put to.
    pub channel: u32,
    /// The poll.
    pub poll: String,
    /// The answers chosen, as places among the poll's options.
    pub selected: Vec<u32>,
    /// Who answered.
    pub voter: u32,
}

/// How far somebody has read a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderInfo {
    /// Who: their certificate's hash, which outlives a session.
    pub hash: String,
    /// Their name.
    pub name: String,
    /// The newest message they have read.
    pub read_up_to: String,
}

/// A message that matched a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundMessage {
    /// The part of the message that matched, as plain text.
    pub text: String,
    /// Who sent it.
    pub sender_name: String,
    /// Where it was said, in words: `in #Gaming`, `DM with enot`.
    pub place: String,
    /// The channel it was said in, or
    pub channel: Option<u32>,
    /// the other party of the direct conversation it was said in.
    pub direct: Option<u32>,
    /// When it was sent, in Unix epoch milliseconds, where known.
    pub sent_at_ms: Option<u64>,
    /// What names the message, where the server gave it a name: what a
    /// view finds it by, to go to it.
    pub id: Option<String>,
}

/// What a server found behind a link: enough for a small card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPreview {
    /// The link as it stands in the message: what to file the card under.
    pub url: String,
    /// The page's title.
    pub title: Option<String>,
    /// What the page says of itself.
    pub description: Option<String>,
    /// The site's name.
    pub site: Option<String>,
    /// A small picture for the card, as an encoded image. Fetched by the
    /// server: showing it contacts nobody.
    pub thumbnail: Option<Vec<u8>>,
    /// What the server says the link is: "image", "gifv", "video",
    /// "article", "link" and so on.
    pub kind: Option<String>,
    /// Where the card's picture lives at its origin, whole. Fetching it
    /// tells that host who is reading: only where the reader asks.
    pub picture_url: Option<String>,
    /// How large the page says its picture is whole, width by height:
    /// what a card states about a piece of art.
    pub picture_size: Option<(u32, u32)>,
    /// The site's own icon, as an encoded image fetched by the server.
    pub icon: Option<Vec<u8>>,
    /// Who made it: a channel, an account, an author.
    pub author: Option<String>,
    /// Its playing time, as a clock ("1:00:14"), for video and audio.
    pub duration: Option<String>,
    /// When the page says it was published, as it wrote it.
    pub published: Option<String>,
    /// The page's own labelled facts, in its order: a name the server
    /// recognised ("score", "comments", "views", "sellers"...) or the
    /// page's own label, and the value.
    pub facts: Vec<(String, String)>,
    /// What it costs, for a listing.
    pub price: Option<LinkPrice>,
}

/// What a listing behind a link costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPrice {
    /// The amount, decimal point and all: "89.99".
    pub amount: String,
    /// ISO 4217 where the page named one, empty where it did not.
    pub currency: String,
    /// What it cost before, where it advertises a reduction; empty if not.
    pub was: String,
    /// "instock", "oos", "preorder", as the page wrote it.
    pub availability: String,
}

impl LinkPreview {
    fn from_embed(url: String, embed: LinkEmbed) -> Self {
        use base64::Engine as _;
        let said = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        // A data URL's bytes.
        let decoded = |data_url: Option<&String>| {
            let (_, encoded) = data_url?.split_once(";base64,")?;
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .ok()
        };
        // The web client's order: the page's picture, then its thumbnail.
        let picture = [&embed.image, &embed.thumbnail]
            .into_iter()
            .flatten()
            .find(|media| media.preview.is_some());
        let picture_url = [&embed.image, &embed.thumbnail]
            .into_iter()
            .flatten()
            .find_map(|media| said(Some(media.url.clone())));
        let picture_size = picture.and_then(|media| {
            let width = media.width.or(media.preview.as_ref()?.width)?;
            let height = media.height.or(media.preview.as_ref()?.height)?;
            Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
        });
        Self {
            url,
            title: said(embed.title),
            description: said(embed.description).or_else(|| said(embed.summary)),
            site: said(embed.site_name)
                .or_else(|| embed.provider.as_ref().map(|provider| provider.name.clone())),
            thumbnail: decoded(picture.and_then(|media| Some(&media.preview.as_ref()?.data_url))),
            kind: said(embed.r#type),
            picture_url,
            picture_size,
            icon: decoded(
                embed
                    .favicon
                    .as_ref()
                    .and_then(|media| Some(&media.preview.as_ref()?.data_url)),
            ),
            author: embed.author.and_then(|author| said(Some(author.name))),
            duration: said(embed.media_duration),
            published: said(embed.published_time),
            facts: embed
                .fields
                .into_iter()
                .map(|field| (field.name, field.value))
                .collect(),
            price: embed
                .price
                .filter(|price| !price.amount.trim().is_empty())
                .map(|price| LinkPrice {
                    amount: price.amount,
                    currency: price.currency,
                    was: price.was,
                    availability: price.availability,
                }),
        }
    }
}

/// Who may do what in a channel: its groups and its rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclInfo {
    /// The channel.
    pub channel: u32,
    /// Whether the parent channel's rules apply here too.
    pub inherit: bool,
    /// The groups rules can name.
    pub groups: Vec<AclGroupInfo>,
    /// The rules, in the order they are applied: a later one overrides an
    /// earlier one.
    pub rules: Vec<AclRuleInfo>,
}

/// A group of users a rule can name. Everything here goes back to the
/// server with [`EngineHandle::set_acl`], so a view that changes only the
/// rules hands the groups back as it got them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclGroupInfo {
    /// The group's name.
    pub name: String,
    /// Whether it comes from a parent channel.
    pub inherited: bool,
    /// Whether it takes the parent's members.
    pub inherit: bool,
    /// Whether sub-channels take it.
    pub inheritable: bool,
    /// The accounts added here.
    pub add: Vec<u32>,
    /// The accounts taken out here.
    pub remove: Vec<u32>,
    /// The accounts it has from the parent.
    pub inherited_members: Vec<u32>,
    /// How a Fancy server has the group drawn: its colour,
    pub color: Option<String>,
    /// its icon,
    pub icon: Option<Vec<u8>>,
    /// its style,
    pub style_preset: Option<String>,
    /// and whatever else it says of it.
    pub metadata: std::collections::HashMap<String, String>,
}

/// One rule: for a group or one account, what is allowed and what denied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclRuleInfo {
    /// Whether it applies in this channel.
    pub apply_here: bool,
    /// Whether it applies in the channels under it.
    pub apply_subs: bool,
    /// Whether it comes from a parent channel: it cannot be changed here.
    pub inherited: bool,
    /// The account it is for, or
    pub user: Option<u32>,
    /// the group.
    pub group: Option<String>,
    /// The permissions allowed, as Mumble's bits.
    pub grant: u32,
    /// The permissions denied.
    pub deny: u32,
}

impl From<AclPayload> for AclInfo {
    fn from(acl: AclPayload) -> Self {
        Self {
            channel: acl.channel_id,
            inherit: acl.inherit_acls,
            groups: acl
                .groups
                .into_iter()
                .map(|group| AclGroupInfo {
                    name: group.name,
                    inherited: group.inherited,
                    inherit: group.inherit,
                    inheritable: group.inheritable,
                    add: group.add,
                    remove: group.remove,
                    inherited_members: group.inherited_members,
                    color: group.color,
                    icon: group.icon,
                    style_preset: group.style_preset,
                    metadata: group.metadata,
                })
                .collect(),
            rules: acl
                .acls
                .into_iter()
                .map(|rule| AclRuleInfo {
                    apply_here: rule.apply_here,
                    apply_subs: rule.apply_subs,
                    inherited: rule.inherited,
                    user: rule.user_id,
                    group: rule.group,
                    grant: rule.grant,
                    deny: rule.deny,
                })
                .collect(),
        }
    }
}

/// One entry of the server's ban list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanInfo {
    /// The banned address.
    pub address: String,
    /// How many leading bits of the address count: 32 or 128 is that one
    /// address, less is a network.
    pub mask: u32,
    /// The name the banned user had.
    pub name: String,
    /// The banned certificate's hash, where there was one.
    pub hash: String,
    /// Why, in the banner's words.
    pub reason: String,
    /// When it started, as the server writes it.
    pub start: String,
    /// How long it lasts, in seconds; zero is for good.
    pub duration_secs: u32,
}

/// A message waiting on the server to be sent at a later time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledInfo {
    /// What names it to a cancellation.
    pub id: String,
    /// The channels it will be sent to.
    pub channels: Vec<u32>,
    /// What it says, as HTML.
    pub html: String,
    /// When it will be sent, in Unix epoch milliseconds.
    pub at_ms: u64,
}

/// One account registered on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredInfo {
    /// The account's id.
    pub id: u32,
    /// Its name.
    pub name: String,
    /// When it was last on, as the server writes it.
    pub last_seen: Option<String>,
    /// The channel it was last in.
    pub last_channel: Option<u32>,
    /// Whether the server sent its picture with the list; the picture
    /// itself is read with [`EngineHandle::registered_avatar`].
    pub picture: bool,
}

/// A pin on a message: which, who put it there and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinInfo {
    /// The message pinned.
    pub message: String,
    /// The name of whoever pinned it.
    pub by: String,
    /// When, in Unix epoch milliseconds.
    pub at_ms: u64,
}

/// One user's reaction to one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionInfo {
    /// The message reacted to.
    pub message: String,
    /// The emoji, or a server emote's `:shortcode:`.
    pub emoji: String,
    /// Whose reaction: their certificate's hash, which outlives a session.
    pub by: String,
    /// Their name when they reacted.
    pub by_name: String,
}

impl EngineEvent {
    /// The engine's event as this API reports it, or `None` for the many a
    /// minimal view has no use for yet.
    fn from_core(event: CoreEvent) -> Option<Self> {
        Some(match event {
            CoreEvent::Connecting => Self::Connecting,
            CoreEvent::Connected => Self::Connected,
            CoreEvent::Disconnected(payload) => Self::Disconnected {
                reason: payload.reason,
            },
            CoreEvent::ConnectionRejected(payload) => Self::Rejected {
                wants: Wanted::of(payload.reject_type, &payload.reason),
                reason: payload.reason,
            },
            CoreEvent::StateChanged => Self::StateChanged,
            CoreEvent::CurrentChannelChanged(_) => Self::CurrentChannelChanged,
            CoreEvent::UserTalking { session, talking } => Self::UserTalking { session, talking },
            CoreEvent::VoiceStateChanged(_) => Self::VoiceChanged,
            CoreEvent::NewMessage(payload) => Self::NewMessage {
                channel: payload.channel_id,
            },
            CoreEvent::NewDm(payload) => Self::NewDirectMessage {
                session: payload.session,
            },
            CoreEvent::UnreadChanged(_) | CoreEvent::DmUnreadChanged(_) => Self::UnreadChanged,
            CoreEvent::PermissionDenied(payload) => Self::Denied {
                reason: payload.reason.filter(|reason| !reason.is_empty()),
                permission: payload.permission,
                channel: payload.channel_id,
            },
            // Sent beside the refusal above for anything refused in a
            // channel, listening or not: the refusal says what it was.
            CoreEvent::ListenDenied(_) => return None,
            CoreEvent::ServerLivery(_) => Self::Livery,
            CoreEvent::UploadProgress(payload) => Self::UploadProgress {
                upload_id: payload.upload_id,
                bytes_sent: payload.bytes_sent,
                total_bytes: payload.total_bytes,
            },
            CoreEvent::PchatPinDelivered(payload) => Self::Pin {
                channel: payload.channel_id,
                pinned: payload.pinned,
                pin: PinInfo {
                    message: payload.message_id,
                    by: payload.pinner_name,
                    at_ms: payload.timestamp,
                },
            },
            CoreEvent::PchatPinsFetched(payload) => Self::Pins {
                channel: payload.channel_id,
                pins: payload
                    .pins
                    .into_iter()
                    .map(|stored| PinInfo {
                        message: stored.message_id,
                        by: stored.pinner_name,
                        at_ms: stored.timestamp,
                    })
                    .collect(),
            },
            CoreEvent::TypingIndicator(payload) => Self::Typing {
                channel: payload.channel_id,
                session: payload.session,
            },
            CoreEvent::PchatReactionDelivered(payload) => Self::Reaction {
                channel: payload.channel_id,
                added: payload.action != "remove",
                reaction: ReactionInfo {
                    message: payload.message_id,
                    emoji: payload.emoji,
                    by: payload.sender_hash,
                    by_name: payload.sender_name,
                },
            },
            CoreEvent::PchatReactionsFetched(payload) => Self::Reactions {
                channel: payload.channel_id,
                reactions: payload
                    .reactions
                    .into_iter()
                    .map(|stored| ReactionInfo {
                        message: stored.message_id,
                        emoji: stored.emoji,
                        by: stored.sender_hash,
                        by_name: stored.sender_name,
                    })
                    .collect(),
            },
            // A pin, an edit or a deletion read back from the store changes
            // messages already on screen.
            CoreEvent::PchatFetchComplete(payload) => Self::NewMessage {
                channel: payload.channel_id,
            },
            other => return Self::answer_from_core(other),
        })
    }

    /// The rest of [`Self::from_core`]: what a server answers when asked.
    fn answer_from_core(event: CoreEvent) -> Option<Self> {
        Some(match event {
            CoreEvent::WhisperState(active) => Self::Whispering(active),
            // Only a refusal is news; a list that merely shrank is not.
            CoreEvent::WhisperDenials(denials) => {
                Self::Denied {
                    reason: Some(denials.latest?.reason.unwrap_or_else(|| {
                        "The server does not let you whisper there.".to_owned()
                    })),
                    permission: None,
                    channel: None,
                }
            }
            CoreEvent::PchatKeyShareRequested(payload) => Self::KeyRequests {
                channel: payload.channel_id,
            },
            CoreEvent::PchatKeyShareRequestsChanged(payload) => Self::KeyRequests {
                channel: payload.channel_id,
            },
            CoreEvent::PchatKeyHoldersChanged(payload) => Self::KeyHolders {
                channel: payload.channel_id,
            },
            CoreEvent::Poll(payload) => Self::Poll(PollInfo {
                channel: payload.channel_id,
                id: payload.poll_id,
                question: payload.question,
                options: payload.options,
                multiple: payload.multiple,
                creator: payload.creator_session,
                creator_name: payload.creator_name,
            }),
            CoreEvent::PollVote(payload) => Self::PollVote(PollVoteInfo {
                channel: payload.channel_id,
                poll: payload.poll_id,
                selected: payload.selected,
                voter: payload.voter_session,
            }),
            CoreEvent::ReadReceipts(payload) => Self::Readers {
                channel: payload.channel_id,
                readers: payload
                    .read_states
                    .into_iter()
                    .filter(|state| !state.last_read_message_id.is_empty())
                    .map(|state| ReaderInfo {
                        hash: state.cert_hash,
                        name: state.name,
                        read_up_to: state.last_read_message_id,
                    })
                    .collect(),
            },
            CoreEvent::LinkPreviews(payload) => Self::LinkPreviews(
                payload
                    .requested_urls
                    .into_iter()
                    .zip(payload.embeds)
                    .map(|(url, embed)| LinkPreview::from_embed(url, embed))
                    .collect(),
            ),
            CoreEvent::Acl(acl) => Self::Acl(acl.into()),
            CoreEvent::ScheduledMessages(waiting) => Self::Scheduled(
                waiting
                    .into_iter()
                    // Those still to come: status 0 is pending.
                    .filter(|message| message.status == 0)
                    .map(|message| ScheduledInfo {
                        id: message.schedule_id,
                        channels: message.channel_ids,
                        html: message.message.unwrap_or_default(),
                        at_ms: message.deliver_at.unwrap_or_default(),
                    })
                    .collect(),
            ),
            // Status 3 is a refusal; anything else is the server agreeing.
            CoreEvent::ScheduledMessageAck(ack) => Self::ScheduleAnswered {
                refused: (ack.status == 3).then(|| {
                    ack.reason
                        .filter(|reason| !reason.is_empty())
                        .unwrap_or_else(|| "The server did not take that.".to_owned())
                }),
            },
            other => return Self::administrative_from_core(other),
        })
    }

    /// The rest of [`Self::answer_from_core`]: what an administrator, or a
    /// user asking after another, is told.
    fn administrative_from_core(event: CoreEvent) -> Option<Self> {
        Some(match event {
            CoreEvent::BanList(bans) => Self::Bans(
                bans.into_iter()
                    .map(|ban| BanInfo {
                        address: ban.address,
                        mask: ban.mask,
                        name: ban.name,
                        hash: ban.hash,
                        reason: ban.reason,
                        start: ban.start,
                        duration_secs: ban.duration,
                    })
                    .collect(),
            ),
            CoreEvent::RegisteredUsers(users) => Self::Registered(
                users
                    .into_iter()
                    .map(|user| RegisteredInfo {
                        id: user.user_id,
                        name: user.name,
                        last_seen: user.last_seen,
                        last_channel: user.last_channel,
                        picture: user.texture_size.is_some(),
                    })
                    .collect(),
            ),
            CoreEvent::UserStats(payload) => Self::UserStats(payload.into()),
            CoreEvent::VoiceSupport(payload) => Self::VoiceSupport(voice::VoiceSupport {
                available: payload.available,
                max_seconds: payload.max_seconds,
                max_bytes: payload.max_bytes,
            }),
            CoreEvent::VoiceMessageState(state) => Self::VoiceRecording(state.into()),
            CoreEvent::MicAmplitude(level) => Self::MicLevel {
                rms: audio::millionths(level.rms),
                peak: audio::millionths(level.peak),
            },
            CoreEvent::VoiceActivationCalibrated(_) => Self::GateCalibrated,
            CoreEvent::VoiceReplayState(state) => Self::Replay(state.into()),
            CoreEvent::CryptoStats(stats) => Self::VoiceStats(audio::VoiceStats {
                to_client: (&stats.to_client).into(),
                from_client: (&stats.from_client).into(),
            }),
            CoreEvent::GifSupport(payload) => Self::GifSupport(payload.into()),
            CoreEvent::GifPage(payload) => Self::GifPage(payload.into()),
            CoreEvent::GifSearchRefused(payload) => Self::GifRefused(payload.into()),
            CoreEvent::AccountSettings(account) => Self::Account(account),
            CoreEvent::AccountAck(ack) => Self::AccountAck(ack),
            CoreEvent::OnboardingConfig(config) => Self::OnboardingConfig(config),
            CoreEvent::OnboardingResponse(response) => Self::OnboardingResponse(response),
            CoreEvent::PluginRegistry(_) => Self::PluginsChanged,
            CoreEvent::ServerSettings(_) => Self::ServerSettings,
            CoreEvent::Invites(payload) => Self::Invites(invites::InvitesAnswer::of(payload)?),
            CoreEvent::PluginAdminList(list) => Self::PluginAdminList(list.into()),
            CoreEvent::PluginAdminAck(ack) => Self::PluginAdminAck(ack.into()),
            CoreEvent::AuditResponse(page) => Self::AuditPage(page.into()),
            CoreEvent::AuditEvent(entry) => Self::AuditEntry(entry.into()),
            CoreEvent::AuditConfig(config) => Self::AuditConfig((&config).into()),
            _ => return None,
        })
    }
}

/// The bit of a channel's attributes that marks it as one that only
/// gathers the rooms under it.
const STRUCTURAL_ATTRIBUTE: u32 = 6;

/// One channel of the server's tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelInfo {
    /// The channel's id on its server.
    pub id: u32,
    /// The parent channel; `None` for the root.
    pub parent: Option<u32>,
    /// The channel's name.
    pub name: String,
    /// Where the channel sorts among its siblings.
    pub position: i32,
    /// Whether the server keeps what is said here, for those who come
    /// later.
    pub keeps_history: bool,
    /// Whether what is kept is sealed with a key the server does not
    /// have: only those in the channel who were given it can read it.
    pub encrypted: bool,
    /// Whether it is a friend chat or the user's own notepad: a detached
    /// room named `__dm:...`, reached through the friends list and never
    /// drawn in the tree.
    pub friend_chat: bool,
    /// What the server last said the user may do here, as Mumble's
    /// permission bits; `None` until it has answered.
    pub permissions: Option<u32>,
    /// Whether what is kept is sealed the Signal way: a key of each
    /// sender's, and nothing from before one joined.
    pub signal: bool,
    /// Whether the server removes it once it is empty.
    pub temporary: bool,
    /// How many may be in it at once; 0 for no limit.
    pub max_users: u32,
    /// Whether a password is what lets one in. A hidden room marked so is
    /// one its invitees are let into by name: it has no password to ask
    /// for, and is not counted.
    pub restricted: bool,
    /// Whether it is a private room: detached from the tree, its members
    /// let in by name.
    pub private: bool,
    /// Whether it only gathers the rooms under it (the structural
    /// attribute): it is never entered and holds nobody.
    pub category: bool,
    /// Whether the server keeps it out of the tree of those not let in.
    pub hidden: bool,
}

impl From<ChannelEntry> for ChannelInfo {
    fn from(channel: ChannelEntry) -> Self {
        Self {
            friend_chat: channel.detached && channel.name.starts_with(DM_CHANNEL_PREFIX),
            private: channel.detached,
            category: channel.attributes & (1 << STRUCTURAL_ATTRIBUTE) != 0,
            hidden: channel.hidden,
            permissions: channel.permissions,
            signal: channel.pchat_protocol == Some(PchatProtocol::SignalV1),
            temporary: channel.temporary,
            max_users: channel.max_users,
            restricted: channel.is_enter_restricted && !channel.hidden,
            id: channel.id,
            parent: channel.parent_id,
            name: channel.name,
            position: channel.position,
            keeps_history: channel
                .pchat_protocol
                .is_some_and(|protocol| protocol != PchatProtocol::None),
            encrypted: matches!(
                channel.pchat_protocol,
                Some(PchatProtocol::FancyV1FullArchive | PchatProtocol::SignalV1)
            ),
        }
    }
}

/// One connected user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserInfo {
    /// The user's session id.
    pub session: u32,
    /// The user's name.
    pub name: String,
    /// The channel the user is in.
    pub channel: u32,
    /// Muted, by themselves or by the server.
    pub muted: bool,
    /// Deafened, by themselves or by the server.
    pub deafened: bool,
    /// Muted by the server, or kept from speaking in this channel: what
    /// somebody with the right can lift, where a mute of their own is theirs.
    pub muted_by_server: bool,
    /// Deafened by the server.
    pub deafened_by_server: bool,
    /// Present when the user has a picture; changes when the picture does.
    /// The picture itself is fetched with [`EngineHandle::user_avatar`].
    pub avatar: Option<u32>,
    /// Whether the user is heard over everybody else in their channel.
    pub priority_speaker: bool,
    /// The account the user is registered as, for one who is: what a
    /// group of a channel's rules lists its members by.
    pub account: Option<u32>,
    /// The hash of the certificate they came with: who they are on every
    /// server, registered or not.
    pub hash: Option<String>,
}

impl From<UserEntry> for UserInfo {
    fn from(user: UserEntry) -> Self {
        Self {
            session: user.session,
            name: user.name,
            channel: user.channel_id,
            muted: user.self_mute || user.mute || user.suppress,
            deafened: user.self_deaf || user.deaf,
            muted_by_server: user.mute || user.suppress,
            deafened_by_server: user.deaf,
            avatar: user.texture_marker.filter(|size| *size > 0),
            priority_speaker: user.priority_speaker,
            account: user.user_id,
            hash: user.hash.filter(|hash| !hash.is_empty()),
        }
    }
}

/// One chat message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageInfo {
    /// Who sent it; `None` once that user has left.
    pub sender: Option<u32>,
    /// The sender's name at the time.
    pub sender_name: String,
    /// The message as plain text. A message that is only a picture or a
    /// file says what was sent.
    pub text: String,
    /// The message as it was sent: HTML.
    pub html: String,
    /// When it was sent, in Unix epoch milliseconds, where known.
    pub sent_at_ms: Option<u64>,
    /// Whether the local user sent it.
    pub own: bool,
    /// What names the message to an edit, a reaction or a deletion. Only a
    /// Fancy server hands these out.
    pub id: Option<String>,
    /// Whether it was changed after it was sent.
    pub edited: bool,
    /// Whether it is pinned in its channel.
    pub pinned: bool,
    /// When it was pinned, in Unix epoch milliseconds, where known.
    pub pinned_at_ms: Option<u64>,
    /// Whether the server refused it: nobody else has seen it.
    pub failed: bool,
}

impl From<ChatMessage> for MessageInfo {
    fn from(message: ChatMessage) -> Self {
        Self {
            sender: message.sender_session,
            sender_name: message.sender_name,
            text: fancy_utils::html::message_preview(&message.body),
            html: message.body,
            sent_at_ms: message.timestamp,
            own: message.is_own,
            id: message.message_id,
            edited: message.edited_at.is_some(),
            pinned: message.pinned,
            pinned_at_ms: message.pinned_at,
            failed: message.send_failed,
        }
    }
}

/// The newest messages of a conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageWindow {
    /// The messages, oldest first.
    pub messages: Vec<MessageInfo>,
    /// Whether there are older ones: held here, or kept by the server.
    pub earlier: bool,
}

/// What [`EngineHandle::fetch_web`] brought back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebFile {
    /// What the host sent.
    pub bytes: Vec<u8>,
    /// What the host said it is, as its `Content-Type`.
    pub content_type: Option<String>,
}

/// What a server answered when asked, without connecting, whether it is up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PingInfo {
    /// Whether anything answered at that address.
    pub online: bool,
    /// Round trip, in milliseconds.
    pub latency_ms: Option<u32>,
    /// Users connected right now.
    pub users: Option<u32>,
    /// The most the server admits.
    pub max_users: Option<u32>,
    /// The server's version, as it reports it.
    pub version: Option<String>,
    /// The digest of the server's livery, as lowercase hex: `None` from a
    /// server that does not say, empty from one that says it has none.
    pub livery_digest: Option<String>,
}

/// One of the servers the engine is on, or was and may be again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// What names the session to [`EngineHandle::activate_session`].
    pub id: String,
    /// The server's host name.
    pub host: String,
    /// The server's port.
    pub port: u16,
    /// The name the user is there under.
    pub username: String,
    /// Where its connection stands.
    pub connection: Connection,
    /// Whether it is the one every other call here is about.
    pub active: bool,
}

/// A microphone or a speaker the system offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    /// The device's name; what [`EngineHandle::select_devices`] takes.
    pub name: String,
    /// Whether it is the system's default.
    pub is_default: bool,
}

/// The audio devices the system offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioDevices {
    /// Microphones.
    pub inputs: Vec<AudioDeviceInfo>,
    /// Speakers.
    pub outputs: Vec<AudioDeviceInfo>,
}

/// How the microphone is used.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceSettings {
    /// Transmit only while the push-to-talk key is held, instead of
    /// whenever the microphone hears something.
    pub push_to_talk: bool,
    /// How loud the microphone must be before it counts as speech, from
    /// 0.0 to 1.0. Not used with push to talk.
    pub activation_threshold: f32,
    /// Whether background noise is filtered out.
    pub noise_suppression: bool,
    /// Whether quiet speech is brought up to a common level.
    pub automatic_gain: bool,
    /// How loud the microphone is sent: 1.0 as captured, 0.0 silent.
    pub input_volume: f32,
    /// How loud everybody is played: 1.0 as sent, 0.0 silent.
    pub output_volume: f32,
    /// How many bits a second voice is encoded at.
    pub bitrate_bps: u32,
    /// Whether voice travels with everything else over TCP, for a network
    /// that loses or blocks UDP. Slower to arrive.
    pub voice_over_tcp: bool,
}

/// Who to connect as, and where.
#[derive(Debug, Clone, Default)]
pub struct ConnectTarget {
    /// The server's host name or address.
    pub host: String,
    /// The server's port.
    pub port: u16,
    /// The name to arrive under.
    pub username: String,
    /// The identity (client certificate) to present, by its label. It is
    /// created if it does not exist yet. `None` connects without one.
    pub certificate: Option<String>,
    /// The server's password, if it has one.
    pub password: Option<String>,
    /// The one-time code of an account that signs in with a second
    /// factor. Good for one attempt.
    pub totp: Option<String>,
}

/// Where the engine's events go, and where its files live.
struct Embedder {
    on_event: Box<dyn Fn(EngineEvent) + Send + Sync>,
    dirs: EngineDirs,
    /// The file store's answers its administrator's requests wait on.
    file_waits: Arc<file_admin::FileWaits>,
}

impl EventSink for Embedder {
    fn emit(&self, event: Event) {
        let Event { server, kind } = event;
        let Some(kind) = self.file_waits.claim(kind) else {
            return;
        };
        if let Some(event) = EngineEvent::from_event(Event { server, kind }) {
            (self.on_event)(event);
        }
    }
}

impl EngineEvent {
    /// The engine's event as this API reports it: those that must say which
    /// server they came from, and then [`Self::from_core`].
    fn from_event(event: Event) -> Option<Self> {
        let server = event.server.map(|id| id.to_string());
        Some(match event.kind {
            CoreEvent::WebRtcSignal(payload) => Self::WebRtcSignal(media::SignalInfo {
                server,
                sender: payload.sender_session,
                target: payload.target_session,
                kind: payload.signal_type,
                payload: payload.payload,
            }),
            CoreEvent::DrawStroke(payload) => Self::DrawStroke(media::StrokeInfo {
                sender: payload.sender_session,
                channel: payload.channel_id,
                id: payload.stroke_id,
                colour: payload.color,
                width: payload.width,
                width_frac: payload.width_frac,
                points: payload.points,
                end: payload.is_end,
                clear: payload.is_clear,
                clear_all: payload.clear_all,
            }),
            kind => return Self::from_core(kind),
        })
    }
}

impl Notifier for Embedder {
    fn request_user_attention(&self) {
        (self.on_event)(EngineEvent::Attention);
    }

    fn show_notification(&self, title: &str, body: &str, _: Option<&[u8]>, _: Option<u32>) {
        (self.on_event)(EngineEvent::Notify {
            title: title.to_owned(),
            body: body.to_owned(),
        });
    }
}

impl AppDirs for Embedder {
    fn app_data_dir(&self) -> Result<PathBuf, String> {
        Ok(self.dirs.data.clone())
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        self.dirs.cache.clone()
    }
}

/// A running engine.
///
/// Cheap to clone; every clone is the same engine.
#[derive(Clone)]
pub struct EngineHandle {
    state: AppState,
    data_dir: PathBuf,
    file_waits: Arc<file_admin::FileWaits>,
}

impl std::fmt::Debug for EngineHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineHandle")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

impl EngineHandle {
    /// Start an engine that keeps its files in `dirs`, runs its background
    /// work on `runtime` and reports to `on_event`.
    ///
    /// `on_event` is called from the engine's own threads and must not
    /// block: hand the event to the view's thread and return.
    pub fn start(
        dirs: EngineDirs,
        runtime: tokio::runtime::Handle,
        on_event: impl Fn(EngineEvent) + Send + Sync + 'static,
    ) -> Self {
        // Idempotent; only the first provider installed is used.
        let _ = rustls::crypto::ring::default_provider().install_default();
        crate::state::runtime::adopt(runtime);
        let data_dir = dirs.data.clone();
        let file_waits = Arc::new(file_admin::FileWaits::default());
        let embedder = Arc::new(Embedder {
            on_event: Box::new(on_event),
            dirs,
            file_waits: Arc::clone(&file_waits),
        });
        let state = AppState::new();
        state.set_host(Host::new(HostParts {
            events: embedder.clone(),
            dirs: embedder.clone(),
            notifier: embedder,
            background: Arc::new(NoBackgroundService),
            signals: Arc::new(NoSignalInterceptor),
        }));
        Self {
            state,
            data_dir,
            file_waits,
        }
    }

    /// Connect to a server. Returns once the attempt is under way; how it
    /// goes arrives as events.
    ///
    /// # Errors
    ///
    /// When the identity cannot be created or the attempt cannot start.
    pub async fn connect(&self, target: ConnectTarget) -> Result<(), String> {
        if let Some(label) = target.certificate.as_deref() {
            IdentityStore::new(self.data_dir.clone()).generate_cert(label)?;
        }
        self.state
            .connect(
                target.host,
                target.port,
                target.username,
                target.certificate,
                Credentials {
                    password: target.password,
                    totp: target.totp,
                    ..Credentials::default()
                },
            )
            .await
    }

    /// The labels of the certificates held, in order.
    pub fn certificates(&self) -> Vec<String> {
        IdentityStore::new(self.data_dir.clone()).list_labels()
    }

    /// Delete the certificate `label` and its keys. Registrations made
    /// with it are lost with it.
    ///
    /// # Errors
    ///
    /// When its files could not be removed.
    pub fn delete_certificate(&self, label: &str) -> Result<(), String> {
        IdentityStore::new(self.data_dir.clone()).delete(label)
    }

    /// Write the certificate `label`, private key included, to the file
    /// `to`.
    ///
    /// # Errors
    ///
    /// When there is no such certificate, or the file could not be written.
    pub fn export_certificate(&self, label: &str, to: &Path) -> Result<(), String> {
        IdentityStore::new(self.data_dir.clone()).export(label, to)
    }

    /// Take in a certificate exported to the file `from`; says the label
    /// it is held under.
    ///
    /// # Errors
    ///
    /// When the file is not an exported certificate.
    pub fn import_certificate(&self, from: &Path) -> Result<String, String> {
        IdentityStore::new(self.data_dir.clone()).import(from)
    }

    /// Take in the certificates `labels` of the install whose data
    /// directory is `from`; one this install already has under the same
    /// label is left as it is. Says which were taken.
    ///
    /// # Errors
    ///
    /// When one of them could not be read or written.
    pub fn take_certificates(&self, from: &Path, labels: &[String]) -> Result<Vec<String>, String> {
        carry::take_certificates(from, &self.data_dir, labels)
    }

    /// Leave the server.
    ///
    /// # Errors
    ///
    /// When the session could not be torn down cleanly.
    pub async fn disconnect(&self) -> Result<(), String> {
        self.state.disconnect().await
    }

    /// Leave the server of the session `id`, whichever one is active.
    ///
    /// # Errors
    ///
    /// When `id` names no session, or it could not be torn down cleanly.
    pub async fn disconnect_session(&self, id: &str) -> Result<(), String> {
        let id = id.parse().map_err(|_| "no such session".to_owned())?;
        self.state.disconnect_session(id).await
    }

    /// Where the connection stands.
    pub fn connection(&self) -> Connection {
        match self.state.status() {
            ConnectionStatus::Disconnected => Connection::Disconnected,
            ConnectionStatus::Connecting => Connection::Connecting,
            ConnectionStatus::Connected => Connection::Connected,
        }
    }

    /// The local user's session, once connected.
    pub fn own_session(&self) -> Option<u32> {
        self.state.get_own_session()
    }

    /// The channel the local user is in.
    pub fn current_channel(&self) -> Option<u32> {
        self.state.current_channel()
    }

    /// Every channel of the server.
    pub fn channels(&self) -> Vec<ChannelInfo> {
        self.state.channels().into_iter().map(Into::into).collect()
    }

    /// Every connected user.
    pub fn users(&self) -> Vec<UserInfo> {
        self.state.users().into_iter().map(Into::into).collect()
    }

    /// The picture of the user `session`, as the encoded image they
    /// uploaded; `None` if they have none. Asks the server on first use.
    pub async fn user_avatar(&self, session: u32) -> Option<Vec<u8>> {
        self.state.user_texture_or_fetch(session).await
    }

    /// The picture of the registered account `id`, as the last list of
    /// accounts brought it; `None` if it brought none, or the pictures
    /// were let go of with [`Self::release_registered_avatars`].
    pub fn registered_avatar(&self, id: u32) -> Option<Vec<u8>> {
        self.state.registered_user_texture(id)
    }

    /// Let go of the pictures the last list of accounts brought: nothing
    /// that shows them is open. The next list brings them again.
    pub fn release_registered_avatars(&self) {
        self.state.release_registered_user_textures();
    }

    /// The messages of `channel`, oldest first.
    pub fn messages(&self, channel: u32) -> Vec<MessageInfo> {
        self.state
            .messages(channel)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// The newest `limit` messages of `channel`. What a view shows: a long
    /// channel costs what is on screen, not what was ever said. In a
    /// channel whose messages the server keeps, the engine lets go of what
    /// lies far outside the window; it can be fetched again.
    pub fn messages_tail(&self, channel: u32, limit: usize) -> MessageWindow {
        let page = self.state.messages_page(&PageRequest {
            channel_id: channel,
            offset_from_tail: 0,
            limit: limit.clamp(1, MAX_WINDOW),
        });
        MessageWindow {
            messages: page.rows.into_iter().map(Into::into).collect(),
            earlier: page.more_before,
        }
    }

    /// The newest `limit` direct messages exchanged with `session`.
    pub fn direct_messages_tail(&self, session: u32, limit: usize) -> MessageWindow {
        let (messages, earlier) = self.state.dm_messages_tail(session, limit);
        MessageWindow {
            messages: messages.into_iter().map(Into::into).collect(),
            earlier,
        }
    }

    /// Ask the server for up to `limit` messages of `channel` older than
    /// the message `before`; they join the channel's messages and are
    /// announced as an [`EngineEvent::NewMessage`]. Only a channel whose
    /// messages the server keeps has any.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn fetch_earlier(
        &self,
        channel: u32,
        before: Option<String>,
        limit: u32,
    ) -> Result<(), String> {
        self.state
            .fetch_older_messages(channel, before, limit)
            .await
    }

    /// The messages held that match `query`, best first, a couple of
    /// dozen at the most. Only what this client holds is searched.
    pub fn search_messages(&self, query: &str) -> Vec<FoundMessage> {
        self.state
            .super_search(query, SearchFilter::Messages, None)
            .into_iter()
            .filter_map(|found| {
                let message = found.message?;
                let (channel, direct) = if message.dm {
                    (None, found.id)
                } else {
                    (found.id, None)
                };
                Some(FoundMessage {
                    text: found.title,
                    sender_name: message.sender_name,
                    place: message.context,
                    channel,
                    direct,
                    sent_at_ms: message.timestamp,
                    id: found.string_id,
                })
            })
            .collect()
    }

    /// How many messages of `channel` are held. Cheap: for asking whether
    /// [`Self::messages`] is worth reading again.
    pub fn message_count(&self, channel: u32) -> usize {
        self.state.message_count(channel)
    }

    /// How many direct messages with `session` are held; as cheap as
    /// [`Self::message_count`].
    pub fn direct_message_count(&self, session: u32) -> usize {
        self.state.dm_message_count(session)
    }

    /// The direct messages exchanged with the user `session`, oldest first.
    pub fn direct_messages(&self, session: u32) -> Vec<MessageInfo> {
        self.state
            .dm_messages(session)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// Open the direct conversation with `session`, marking it read.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub fn open_direct(&self, session: u32) -> Result<(), String> {
        self.state.select_dm_user(session)?;
        self.state.mark_dm_read(session);
        Ok(())
    }

    /// Send `text` to the user `session` as a plain-text direct message.
    ///
    /// # Errors
    ///
    /// When not connected, or the message could not be sent.
    pub async fn send_direct_text(&self, session: u32, text: &str) -> Result<(), String> {
        self.state.send_dm(session, self.composed(text)).await
    }

    /// `text` as the message it is sent as: escaped, its line breaks kept,
    /// the marks people type for emphasis and code made that (see
    /// `markup`), and on a Fancy server the people it names mentioned.
    fn composed(&self, text: &str) -> String {
        let html = crate::markup::marked(text);
        if !html.contains('@') || !self.fancy() {
            return html;
        }
        let users: Vec<(u32, String)> = self
            .state
            .users()
            .into_iter()
            .map(|user| (user.session, user.name))
            .collect();
        with_mentions(&html, &users)
    }

    /// Send `text` to `channel` as a reply to the message `to`. A client
    /// that knows replies draws what is answered above it; another draws
    /// the text alone.
    ///
    /// # Errors
    ///
    /// When not connected, or the message could not be sent.
    pub async fn reply_text(&self, channel: u32, to: &str, text: &str) -> Result<(), String> {
        self.state
            .send_message(channel, reply_html(to, &self.composed(text)))
            .await
    }

    /// Send `text` to the user `session` as a reply to the message `to`.
    ///
    /// # Errors
    ///
    /// When not connected, or the message could not be sent.
    pub async fn reply_direct_text(
        &self,
        session: u32,
        to: &str,
        text: &str,
    ) -> Result<(), String> {
        self.state
            .send_dm(session, reply_html(to, &self.composed(text)))
            .await
    }

    /// Send `html` to `channel` as it stands: for what plain text cannot
    /// say, a picture above all. The server's limits apply.
    ///
    /// # Errors
    ///
    /// When not connected, or the message could not be sent.
    pub async fn send_html(&self, channel: u32, html: String) -> Result<(), String> {
        self.state.send_message(channel, html).await
    }

    /// Send `html` to the user `session` as it stands.
    ///
    /// # Errors
    ///
    /// When not connected, or the message could not be sent.
    pub async fn send_direct_html(&self, session: u32, html: String) -> Result<(), String> {
        self.state.send_dm(session, html).await
    }

    /// The longest message carrying a picture that can be sent, in bytes:
    /// what the server takes, and never more than one packet carries.
    pub fn picture_limit(&self) -> usize {
        picture_limit(self.state.server_config().max_image_message_length as usize)
    }

    /// Unread messages per channel; channels with none are absent.
    pub fn unread_channels(&self) -> std::collections::HashMap<u32, u32> {
        self.state.unread_counts()
    }

    /// Unread direct messages per user session; users with none are absent.
    pub fn unread_directs(&self) -> std::collections::HashMap<u32, u32> {
        self.state.dm_unread_counts()
    }

    /// Mark `channel` read, because the user is looking at it.
    pub fn mark_channel_read(&self, channel: u32) {
        self.state.mark_read(channel);
    }

    /// Mark the direct conversation with `session` read.
    pub fn mark_direct_read(&self, session: u32) {
        self.state.mark_dm_read(session);
    }

    /// Move into `channel`, without changing which conversation is open.
    ///
    /// # Errors
    ///
    /// When not connected, or the server refuses.
    pub async fn join_channel(&self, channel: u32) -> Result<(), String> {
        self.state.join_channel(channel, None).await
    }

    /// Move into `channel` and open its conversation.
    ///
    /// # Errors
    ///
    /// When not connected, or the server refuses.
    pub async fn enter_channel(&self, channel: u32) -> Result<(), String> {
        self.state.join_channel(channel, None).await?;
        self.state.select_channel(channel).await
    }

    /// Open the conversation of `channel` without moving into it: marks it
    /// read and fetches its stored history where the server keeps one.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn open_conversation(&self, channel: u32) -> Result<(), String> {
        self.state.select_channel(channel).await
    }

    /// Send `text` to `channel` as a plain-text message.
    ///
    /// # Errors
    ///
    /// When not connected, or the message could not be sent.
    pub async fn send_text(&self, channel: u32, text: &str) -> Result<(), String> {
        self.state.send_message(channel, self.composed(text)).await
    }

    /// Whether the server speaks the Fancy extensions: messages there have
    /// ids, and can be edited, reacted to and deleted.
    pub fn fancy(&self) -> bool {
        self.state.server_info().fancy_version.is_some()
    }

    /// The local user's certificate hash on this server: what a reaction
    /// of theirs is signed with.
    pub fn own_hash(&self) -> Option<String> {
        let own = self.state.get_own_session()?;
        self.state
            .users()
            .into_iter()
            .find(|user| user.session == own)
            .and_then(|user| user.hash)
    }

    /// Replace the text of the local user's message `id` in `channel`.
    ///
    /// # Errors
    ///
    /// When not connected, or the server is not a Fancy one.
    pub async fn edit_text(&self, channel: u32, id: &str, text: &str) -> Result<(), String> {
        // What the message answers is said in a mark ahead of its words:
        // changing the words does not make it answer nothing.
        let answered = self
            .messages(channel)
            .into_iter()
            .find(|message| message.id.as_deref() == Some(id))
            .and_then(|message| reply_target(&message.html).map(str::to_owned));
        let words = self.composed(text);
        let html = match answered {
            Some(to) => reply_html(&to, &words),
            None => words,
        };
        self.state.edit_message(channel, id.to_owned(), html).await
    }

    /// Delete the messages `ids` of `channel` from the server's store.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn delete_messages(&self, channel: u32, ids: Vec<String>) -> Result<(), String> {
        self.state
            .delete_pchat_messages(channel, ids.clone(), None, None, None)
            .await?;
        // The server said yes; this side's copy goes too.
        self.state.forget_local_messages(channel, ids);
        Ok(())
    }

    /// Delete from the server's store everything said in `channel`, or
    /// with `by` everything said there by whoever has that certificate
    /// hash; this side's copies go too.
    ///
    /// The messages this engine holds of the channel are deleted by name,
    /// which every server that keeps messages understands, and the call
    /// waits for that. The server is also asked, without being waited for,
    /// to delete the rest by span or by sender: not every server does
    /// (Starling drops such a request unanswered), so on one that does not,
    /// what was never loaded here stays.
    ///
    /// # Errors
    ///
    /// When not connected, or when the server refuses.
    pub async fn purge_messages(&self, channel: u32, by: Option<String>) -> Result<(), String> {
        let held: Vec<String> = self
            .state
            .messages(channel)
            .into_iter()
            .filter(|message| by.is_none() || message.sender_hash == by)
            .filter_map(|message| message.message_id)
            .collect();
        // Everything is a span of time with no ends; a sender needs none.
        let (from, to) = if by.is_some() {
            (None, None)
        } else {
            (Some(0), Some(u64::MAX))
        };
        let state = self.state.clone();
        let sender = by.clone();
        // On the engine's own runtime, whatever the caller polls this on.
        drop(crate::state::runtime::spawn(async move {
            // No answer is not an error: see above.
            let _ = state
                .delete_pchat_messages(channel, Vec::new(), from, to, sender)
                .await;
        }));
        for ids in held.chunks(PURGE_CHUNK) {
            self.state
                .delete_pchat_messages(channel, ids.to_vec(), None, None, None)
                .await?;
        }
        self.state.forget_local_messages(channel, held);
        self.state.forget_local_span(channel, from, to, by);
        Ok(())
    }

    /// Put `emoji` on the message `id` of `channel`, or with `add` false
    /// take it off again.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn react(
        &self,
        channel: u32,
        id: &str,
        emoji: &str,
        add: bool,
    ) -> Result<(), String> {
        let action = if add { "add" } else { "remove" };
        self.state
            .send_reaction(channel, id.to_owned(), emoji.to_owned(), action.to_owned())
            .await
    }

    /// Pin the message `id` of `channel` for everyone, or with `pinned`
    /// false take the pin off.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn pin(&self, channel: u32, id: &str, pinned: bool) -> Result<(), String> {
        self.state
            .pin_message(channel, id.to_owned(), !pinned)
            .await
    }

    /// The channels the local user hears without being in them.
    pub fn listening(&self) -> Vec<u32> {
        self.state.listened_channels()
    }

    /// Start hearing `channel` without being in it, or stop. Says which
    /// it now is.
    ///
    /// # Errors
    ///
    /// When the server's permissions rule it out.
    pub async fn toggle_listen(&self, channel: u32) -> Result<bool, String> {
        self.state.toggle_listen(channel).await
    }

    /// What the server says of itself.
    pub fn server(&self) -> ServerDetails {
        let info = self.state.server_info();
        ServerDetails {
            host: info.host,
            port: info.port,
            users: info.user_count,
            max_users: info.max_users,
            release: info.release,
            os: info.os,
            protocol: info.protocol_version,
            max_bandwidth: info.max_bandwidth,
            fancy: info.fancy_version.is_some(),
        }
    }

    /// Ask the server what it knows of `session`'s connection; the answer
    /// is an [`EngineEvent::UserStats`].
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn request_user_stats(&self, session: u32) -> Result<(), String> {
        self.state.request_user_stats(session).await
    }

    /// Share the file at `path` with `channel`: upload it to the server
    /// and send the message that names it. For those in the channel only.
    ///
    /// # Errors
    ///
    /// When the file cannot be read, the server keeps no files, or it
    /// refuses this one.
    pub async fn share_file(&self, channel: u32, path: &Path) -> Result<(), String> {
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or("that is not a file")?;
        let shared = self
            .state
            .starling_upload_file(
                path.to_string_lossy().into_owned(),
                channel,
                None,
                String::new(),
                mumble_protocol::proto::fancy::files::Visibility::Session,
                0,
                String::new(),
                None,
            )
            .await?;
        self.state
            .send_message(
                channel,
                file_message(&filename, shared.size, &shared.key, shared.expires_at),
            )
            .await
    }

    /// Stop the upload given to [`Self::share_files`] as `upload_id`: it is
    /// answered among the [`Unsent`], [`CANCELLED`], and the rest go on.
    /// Whether there was such an upload still going.
    pub fn cancel_upload(&self, upload_id: &str) -> bool {
        if self.state.cancel_upload(upload_id) {
            return true;
        }
        // Not going up yet: it is not to start.
        if !upload_id.is_empty()
            && let Ok(mut waiting) = cancelled_early().lock()
        {
            let _ = waiting.insert(upload_id.to_owned());
        }
        false
    }

    /// Share `files` with `channel` in one message that also says `text`:
    /// each is given to the server to keep as `how` says, and the message
    /// names them all. A picture's small copy goes up beside it, kept the
    /// same way; not beside one sealed with a password, which the server
    /// is not to be able to look at.
    ///
    /// # Errors
    ///
    /// When a password share has no password, the server keeps no files,
    /// or the message cannot be sent. A file that is cancelled or refused
    /// does not stop the rest: it is answered among the [`Unsent`], and the
    /// message names the files that went. Where none went, nothing is said.
    pub async fn share_files(
        &self,
        channel: u32,
        text: &str,
        files: &[ToShare],
        how: &ShareAs,
    ) -> Result<Vec<Unsent>, String> {
        use mumble_protocol::proto::fancy::files::Visibility;
        if let Reach::Password(password) = &how.reach
            && password.is_empty()
        {
            return Err("a password share needs a password".to_owned());
        }
        if let Some(plugin) = self.plugin_files() {
            return self.share_over_plugin(&plugin, channel, text, files, how).await;
        }
        let (visibility, password) = match &how.reach {
            Reach::Here => (Visibility::Session, String::new()),
            Reach::Link => (Visibility::Public, String::new()),
            Reach::Password(password) if password.is_empty() => {
                return Err("a password share needs a password".to_owned());
            }
            Reach::Password(password) => (Visibility::Password, password.clone()),
        };
        let upload = |path: &Path, filename: &str, upload_id: String| {
            self.state.starling_upload_file(
                path.to_string_lossy().into_owned(),
                channel,
                kind_of(filename),
                upload_id,
                visibility,
                how.lasts_secs,
                password.clone(),
                None,
            )
        };
        let lead = match text.trim() {
            "" => String::new(),
            said => self.composed(said),
        };
        let mut parts = Vec::with_capacity(files.len());
        let mut unsent = Vec::new();
        for file in files {
            let Some(filename) = file.path.file_name().map(|name| name.to_string_lossy().into_owned()) else {
                unsent.push(Unsent { upload_id: file.upload_id.clone(), why: "that is not a file".to_owned() });
                continue;
            };
            if was_cancelled_early(&file.upload_id) {
                unsent.push(Unsent { upload_id: file.upload_id.clone(), why: CANCELLED.to_owned() });
                continue;
            }
            // The small copy goes up beside the file, not after it: it is
            // done long before the file is, and the message waits on
            // neither longer than on the file. A courtesy: the file is
            // shared whether or not it goes up.
            let stand_in = async {
                match &file.stand_in {
                    Some(small) if !matches!(how.reach, Reach::Password(_)) => {
                        upload(small, &filename, String::new()).await.ok().map(|small| small.key)
                    }
                    _ => None,
                }
            };
            let (shared, thumb_key) =
                tokio::join!(upload(&file.path, &filename, file.upload_id.clone()), stand_in);
            let shared = match shared {
                Ok(shared) => shared,
                Err(why) => {
                    unsent.push(Unsent { upload_id: file.upload_id.clone(), why });
                    continue;
                }
            };
            parts.push(shared_part(
                file,
                AttachmentInfo {
                    filename,
                    size: Some(shared.size),
                    key: Some(shared.key),
                    url: Some(shared.share_url).filter(|url| !url.is_empty()),
                    mode: Some(how.reach.mode().to_owned()),
                    expires_at: Some(shared.expires_at).filter(|at| *at > 0),
                    thumb_key,
                    pixels: file.pixels,
                    voice: None,
                },
            ));
        }
        if parts.is_empty() {
            return Ok(unsent);
        }
        let message = self.shared_message(channel, lead, parts, how).await;
        self.state.send_message(channel, message).await?;
        Ok(unsent)
    }

    /// The file server this server runs as a plugin, if it runs one and
    /// has said how it is reached.
    fn plugin_files(&self) -> Option<PluginFiles> {
        let told = self
            .state
            .get_plugin_broadcasts()
            .into_iter()
            .rev()
            .find(|told| told.data_id == "fancy-file-server-config")?;
        let over = self.state.server_config().fancy_rest_api_url;
        PluginFiles::told(&told.data, over.as_deref())
    }

    /// [`Self::share_files`] on a server whose files are kept by its
    /// plugin: each goes up over HTTP, and the message names the link the
    /// plugin gave it. No small copies: the plugin keeps one file a share.
    async fn share_over_plugin(
        &self,
        plugin: &PluginFiles,
        channel: u32,
        text: &str,
        files: &[ToShare],
        how: &ShareAs,
    ) -> Result<Vec<Unsent>, String> {
        use crate::state::{FileAccessMode, UploadRequest};
        let (mode, password) = match &how.reach {
            Reach::Here => (FileAccessMode::Session, None),
            Reach::Link => (FileAccessMode::Public, None),
            Reach::Password(password) => (FileAccessMode::Password, Some(password.clone())),
        };
        let lead = match text.trim() {
            "" => String::new(),
            said => self.composed(said),
        };
        let mut parts = Vec::with_capacity(files.len());
        let mut unsent = Vec::new();
        for file in files {
            let Some(filename) = file.path.file_name().map(|name| name.to_string_lossy().into_owned()) else {
                unsent.push(Unsent { upload_id: file.upload_id.clone(), why: "that is not a file".to_owned() });
                continue;
            };
            if was_cancelled_early(&file.upload_id) {
                unsent.push(Unsent { upload_id: file.upload_id.clone(), why: CANCELLED.to_owned() });
                continue;
            }
            let uploaded = self
                .state
                .upload_file(UploadRequest {
                    base_url: plugin.base_url.clone(),
                    session: plugin.session,
                    upload_token: plugin.upload_token.clone(),
                    channel_id: channel,
                    file_path: file.path.clone(),
                    mime_type: kind_of(&filename),
                    filename: Some(filename.clone()),
                    mode,
                    password: password.clone(),
                    ttl_seconds: Some(how.lasts_secs),
                    upload_id: file.upload_id.clone(),
                })
                .await;
            let shared = match uploaded {
                Ok(shared) => shared,
                Err(why) => {
                    unsent.push(Unsent { upload_id: file.upload_id.clone(), why });
                    continue;
                }
            };
            parts.push(shared_part(
                file,
                AttachmentInfo {
                    filename,
                    size: Some(shared.size_bytes),
                    key: None,
                    url: Some(shared.download_url),
                    mode: Some(how.reach.mode().to_owned()),
                    expires_at: shared.expires_at.filter(|at| *at > 0),
                    thumb_key: None,
                    pixels: file.pixels,
                    voice: None,
                },
            ));
        }
        if parts.is_empty() {
            return Ok(unsent);
        }
        let message = self.shared_message(channel, lead, parts, how).await;
        self.state.send_message(channel, message).await?;
        Ok(unsent)
    }

    /// Fetch the shared file kept under `key` and write it to `to`; says
    /// how many bytes were written. A file kept by a server's plugin is
    /// named by its link, and that is what `key` then is.
    ///
    /// # Errors
    ///
    /// When the server no longer has it, or the file cannot be written.
    pub async fn save_shared_file(&self, key: &str, to: &Path) -> Result<u64, String> {
        if key.starts_with("http://") || key.starts_with("https://") {
            return self.save_linked_file(key, to).await;
        }
        self.state
            .starling_download_to_file(key.to_owned(), to.to_string_lossy().into_owned(), None)
            .await
    }

    /// Fetch the file a server's plugin keeps behind the link `url`. One
    /// anybody may fetch is fetched as it is; one shared with those here
    /// is asked for again as who this client is there.
    async fn save_linked_file(&self, url: &str, to: &Path) -> Result<u64, String> {
        use crate::state::{DownloadCredential, DownloadRequest};
        let plugin = self.plugin_files();
        let url = plugin.as_ref().map_or_else(|| url.to_owned(), |plugin| plugin.reached(url));
        let asked = |credential| DownloadRequest {
            url: url.clone(),
            dest_path: to.to_path_buf(),
            credential,
        };
        match self.state.download_file(asked(None)).await {
            Ok(written) => Ok(written),
            Err(refused) => {
                let signed = plugin
                    .map(|plugin| plugin.session_jwt)
                    .filter(|signed| !signed.is_empty())
                    .ok_or(refused)?;
                self.state
                    .download_file(asked(Some(DownloadCredential::Session { value: signed })))
                    .await
            }
        }
    }

    /// Who is asking for the key of the encrypted channel `channel`.
    pub fn key_requests(&self, channel: u32) -> Vec<KeyRequestInfo> {
        self.state
            .pending_key_shares(channel)
            .into_iter()
            .map(|pending| KeyRequestInfo {
                hash: pending.peer_cert_hash,
                name: pending.peer_name,
            })
            .collect()
    }

    /// Give the key of `channel` to the one asking for it under `hash`,
    /// or with `share` false turn them down.
    ///
    /// # Errors
    ///
    /// When nobody is asking under that hash, or the key could not be
    /// sent.
    pub async fn answer_key_request(
        &self,
        channel: u32,
        hash: &str,
        share: bool,
    ) -> Result<(), String> {
        if share {
            self.state.approve_key_share(channel, hash.to_owned()).await
        } else {
            self.state.dismiss_key_share(channel, hash)
        }
    }

    /// Put a poll to `channel`; says the id it goes by. The server passes
    /// it on to everybody else there and does not send it back: the
    /// caller already has it.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn create_poll(
        &self,
        channel: u32,
        question: String,
        options: Vec<String>,
        multiple: bool,
    ) -> Result<String, String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.state
            .send_fancy_poll(
                channel,
                id.clone(),
                question,
                options,
                multiple,
                chrono::Utc::now().to_rfc3339(),
            )
            .await?;
        Ok(id)
    }

    /// Answer the poll `poll` of `channel` with the options at `selected`,
    /// replacing what was answered before. Not sent back either.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn vote(&self, channel: u32, poll: &str, selected: Vec<u32>) -> Result<(), String> {
        self.state
            .send_fancy_poll_vote(channel, poll.to_owned(), selected)
            .await
    }

    /// Say that the local user has read `channel` up to the message `id`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn mark_read_up_to(&self, channel: u32, id: &str) -> Result<(), String> {
        self.state.send_read_receipt(channel, id.to_owned()).await
    }

    /// Ask how far everybody has read `channel`; the answer is an
    /// [`EngineEvent::Readers`].
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn request_readers(&self, channel: u32) -> Result<(), String> {
        self.state.query_read_receipts(channel).await
    }

    /// What is behind `urls`. The cards this client already holds come
    /// back at once; the server is asked about the rest, and answers in an
    /// [`EngineEvent::LinkPreviews`]. Only a Fancy server looks.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn link_previews(&self, urls: Vec<String>) -> Result<Vec<LinkPreview>, String> {
        let request = uuid::Uuid::new_v4().to_string();
        Ok(self
            .state
            .request_link_preview(urls, request)
            .await?
            .into_iter()
            .map(|hit| LinkPreview::from_embed(hit.requested_url, hit.embed))
            .collect())
    }

    /// Fetch what lies at the web address `url`, for a reader who asked
    /// to see it: a picture a message links to, say. Gives up past `most`
    /// bytes or after `within`. No cookie and no referrer go with the
    /// request; the host still learns who is asking.
    ///
    /// # Errors
    ///
    /// When `url` is not a web address, its host does not answer in time
    /// or with success, or what it sends is larger than `most`.
    pub async fn fetch_web(
        url: &str,
        most: usize,
        within: std::time::Duration,
    ) -> Result<WebFile, String> {
        let address = url::Url::parse(url).map_err(|error| error.to_string())?;
        if !matches!(address.scheme(), "http" | "https") {
            return Err("not a web address".to_owned());
        }
        let client = reqwest::Client::builder()
            .timeout(within)
            .redirect(reqwest::redirect::Policy::limited(5))
            .user_agent(concat!("FancyMumble/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| error.to_string())?;
        let mut response = client
            .get(address)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| error.to_string())?;
        let too_large = || format!("larger than {most} bytes");
        if response.content_length().is_some_and(|length| length > most as u64) {
            return Err(too_large());
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
            if bytes.len() + chunk.len() > most {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(WebFile {
            bytes,
            content_type,
        })
    }

    /// Have the server send `text` to `channel` at `at_ms`, Unix epoch
    /// milliseconds, whether or not this client is still there then.
    /// The server's answer is an [`EngineEvent::ScheduleAnswered`].
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn schedule_text(&self, channel: u32, text: &str, at_ms: u64) -> Result<(), String> {
        self.state
            .send_fancy_scheduled_message(vec![channel], Vec::new(), self.composed(text), at_ms)
            .await
    }

    /// Ask for the local user's messages that wait to be sent; the answer
    /// is an [`EngineEvent::Scheduled`].
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn request_scheduled(&self) -> Result<(), String> {
        self.state.request_fancy_scheduled_messages().await
    }

    /// Have the waiting message `id` not sent after all.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn cancel_scheduled(&self, id: &str) -> Result<(), String> {
        self.state
            .cancel_fancy_scheduled_message(id.to_owned())
            .await
    }

    /// Ask the server who may do what in `channel`; the answer is an
    /// [`EngineEvent::Acl`], or a refusal.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn request_acl(&self, channel: u32) -> Result<(), String> {
        self.state.request_acl(channel).await
    }

    /// Replace the groups and rules of a channel with those of `acl`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn set_acl(&self, acl: AclInfo) -> Result<(), String> {
        self.state
            .update_acl(AclInput {
                channel_id: acl.channel,
                inherit_acls: acl.inherit,
                groups: acl
                    .groups
                    .into_iter()
                    .map(|group| AclGroupInput {
                        name: group.name,
                        inherited: group.inherited,
                        inherit: group.inherit,
                        inheritable: group.inheritable,
                        add: group.add,
                        remove: group.remove,
                        inherited_members: group.inherited_members,
                        color: group.color,
                        icon: group.icon,
                        style_preset: group.style_preset,
                        metadata: group.metadata,
                    })
                    .collect(),
                acls: acl
                    .rules
                    .into_iter()
                    .map(|rule| AclEntryInput {
                        apply_here: rule.apply_here,
                        apply_subs: rule.apply_subs,
                        inherited: rule.inherited,
                        user_id: rule.user,
                        group: rule.group,
                        grant: rule.grant,
                        deny: rule.deny,
                    })
                    .collect(),
            })
            .await
    }

    /// Ask the server for its ban list; the answer is an
    /// [`EngineEvent::Bans`], or a refusal.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn request_bans(&self) -> Result<(), String> {
        self.state.request_ban_list().await
    }

    /// Replace the server's ban list with `bans`.
    ///
    /// # Errors
    ///
    /// When not connected, or an address is not one.
    pub async fn set_bans(&self, bans: Vec<BanInfo>) -> Result<(), String> {
        let bans = bans
            .into_iter()
            .map(|ban| BanEntryInput {
                address: ban.address,
                mask: ban.mask,
                name: ban.name,
                hash: ban.hash,
                reason: ban.reason,
                start: ban.start,
                duration: ban.duration_secs,
            })
            .collect();
        self.state.update_ban_list(bans).await
    }

    /// Ask the server for its registered accounts; the answer is an
    /// [`EngineEvent::Registered`], or a refusal.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn request_registered(&self) -> Result<(), String> {
        self.state.request_user_list().await
    }

    /// Rename the registered account `id`, or with `name` `None` remove
    /// its registration.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn change_registered(&self, id: u32, name: Option<String>) -> Result<(), String> {
        self.state
            .update_user_list(vec![RegisteredUserUpdate { user_id: id, name }])
            .await
    }

    /// Have `session` heard over everybody else in their channel, or not.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn set_priority_speaker(&self, session: u32, priority: bool) -> Result<(), String> {
        self.state.set_priority_speaker(session, priority).await
    }

    /// Say that the local user is writing in `channel`. To be said again
    /// every few seconds while they are.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn typing(&self, channel: u32) -> Result<(), String> {
        self.state.send_typing_indicator(channel).await
    }

    /// The local voice state.
    pub fn voice(&self) -> Voice {
        match self.state.voice_state() {
            VoiceState::Inactive => Voice::Off,
            VoiceState::Active => Voice::On,
            VoiceState::Muted => Voice::Muted,
        }
    }

    /// Whether the local user is deafened.
    pub fn deafened(&self) -> bool {
        self.state.self_deafened()
    }

    /// The microphone button: turns voice on when it is off, and mutes or
    /// unmutes when it is on.
    ///
    /// # Errors
    ///
    /// When not connected, or the audio devices cannot be opened.
    pub async fn toggle_microphone(&self) -> Result<(), String> {
        match self.state.voice_state() {
            VoiceState::Inactive => self.state.enable_voice().await,
            VoiceState::Active | VoiceState::Muted => self.state.toggle_mute().await,
        }
    }

    /// Turn voice off: nothing is captured and nothing is heard, until the
    /// microphone button turns it on again.
    ///
    /// # Errors
    ///
    /// When the audio devices cannot be let go of.
    pub async fn turn_voice_off(&self) -> Result<(), String> {
        match self.state.voice_state() {
            VoiceState::Inactive => Ok(()),
            VoiceState::Active | VoiceState::Muted => self.state.disable_voice().await,
        }
    }

    /// Deafen or undeafen.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn toggle_deafen(&self) -> Result<(), String> {
        self.state.toggle_deafen().await
    }

    /// The microphones and speakers the system offers.
    ///
    /// Blocking - enumeration can stall on a driver - so call it off the
    /// view's thread.
    pub fn audio_devices() -> AudioDevices {
        #[cfg(not(target_os = "android"))]
        {
            let info = |device: crate::state::types::AudioDevice| AudioDeviceInfo {
                name: device.name,
                is_default: device.is_default,
            };
            AudioDevices {
                inputs: crate::state::audio_devices::inputs()
                    .into_iter()
                    .map(info)
                    .collect(),
                outputs: crate::state::audio_devices::outputs()
                    .into_iter()
                    .map(info)
                    .collect(),
            }
        }
        #[cfg(target_os = "android")]
        AudioDevices::default()
    }

    /// The chosen microphone and speaker, by name; `None` is the system's
    /// default.
    pub fn selected_devices(&self) -> (Option<String>, Option<String>) {
        let settings = self.state.audio_settings();
        (settings.selected_device, settings.selected_output_device)
    }

    /// Use the microphone `input` and the speaker `output`, by name; `None`
    /// is the system's default. Takes effect at once if voice is on.
    ///
    /// # Errors
    ///
    /// When a chosen device cannot be opened.
    pub fn select_devices(
        &self,
        input: Option<String>,
        output: Option<String>,
    ) -> Result<(), String> {
        let mut settings = self.state.audio_settings();
        settings.selected_device = input;
        settings.selected_output_device = output;
        self.state.apply_audio_settings(settings)
    }

    /// Every server the engine is on. Connecting to another adds one and
    /// makes it the active one.
    pub fn sessions(&self) -> Vec<SessionInfo> {
        let active = self.state.registry.active_id();
        self.state
            .registry
            .list_meta()
            .into_iter()
            .map(|session| SessionInfo {
                active: active == Some(session.id),
                id: session.id.to_string(),
                host: session.host,
                port: session.port,
                username: session.username,
                connection: match session.status {
                    ConnectionStatus::Disconnected => Connection::Disconnected,
                    ConnectionStatus::Connecting => Connection::Connecting,
                    ConnectionStatus::Connected => Connection::Connected,
                },
            })
            .collect()
    }

    /// Make the session `id` the one every other call here is about; voice
    /// moves with it.
    ///
    /// # Errors
    ///
    /// When `id` names no session.
    pub async fn activate_session(&self, id: &str) -> Result<(), String> {
        let id = id.parse().map_err(|_| "no such session".to_owned())?;
        self.state.switch_active_with_voice(id).await
    }

    /// Tell the engine whether the user is looking at the application. While
    /// they are not, arriving messages count as unread and raise
    /// [`EngineEvent::Notify`].
    pub fn set_focused(&self, focused: bool) {
        self.state.set_app_focused(focused);
    }

    /// The server's welcome message, as HTML, once connected.
    pub fn welcome(&self) -> Option<String> {
        self.state
            .welcome_text()
            .filter(|text| !text.trim().is_empty())
    }

    /// The comment of the user `session`, as HTML; `None` if they have
    /// none. Asks the server on first use.
    pub async fn user_comment(&self, session: u32) -> Option<String> {
        self.state.user_comment_or_fetch(session).await
    }

    /// The description of `channel`, as HTML; `None` if it has none, or it
    /// has not arrived yet.
    pub fn channel_description(&self, channel: u32) -> Option<String> {
        self.state
            .channel_description(channel)
            .filter(|text| !text.trim().is_empty())
    }

    /// Move into `channel`, presenting `password`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn join_channel_with_password(
        &self,
        channel: u32,
        password: String,
    ) -> Result<(), String> {
        self.state.join_channel(channel, Some(password)).await
    }

    /// How loud the user `session` is played here: 0.0 is silent, 1.0 as
    /// sent, 2.0 twice as loud. Local only; nobody else is told.
    pub fn set_user_volume(&self, session: u32, volume: f32) {
        self.state.set_user_volume(session, volume);
    }

    /// Remove the user `session` from the server.
    ///
    /// # Errors
    ///
    /// When not connected. A refusal arrives as [`EngineEvent::Denied`].
    pub async fn kick(&self, session: u32, reason: Option<String>) -> Result<(), String> {
        self.state.kick_user(session, reason).await
    }

    /// Remove the user `session` and ban them from returning.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn ban(&self, session: u32, reason: Option<String>) -> Result<(), String> {
        self.state.ban_user(session, reason).await
    }

    /// Mute or unmute the user `session` for everyone.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn server_mute(&self, session: u32, muted: bool) -> Result<(), String> {
        self.state.mute_user(session, muted).await
    }

    /// Deafen or undeafen the user `session` for everyone.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn server_deafen(&self, session: u32, deafened: bool) -> Result<(), String> {
        self.state.deafen_user(session, deafened).await
    }

    /// Move the user `session` into `channel`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn move_user(&self, session: u32, channel: u32) -> Result<(), String> {
        self.state.move_user(session, channel).await
    }

    /// Take away what the user `session` says of themselves: their comment.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn reset_comment(&self, session: u32) -> Result<(), String> {
        self.state.reset_user_comment(session).await
    }

    /// Take away the picture of the user `session`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn remove_avatar(&self, session: u32) -> Result<(), String> {
        self.state.remove_user_avatar(session).await
    }

    /// Register the user `session` on the server under their certificate.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn register(&self, session: u32) -> Result<(), String> {
        self.state.register_user(session).await
    }

    /// Start writing what is heard to a WAV file in `directory`, named for
    /// the server, the channel and the time; the file's path is returned.
    ///
    /// # Errors
    ///
    /// When voice is off, when a recording is already running, or when the
    /// file cannot be made.
    pub fn start_recording(&self, directory: &Path) -> Result<PathBuf, String> {
        self.state
            .start_recording(
                directory.to_string_lossy().into_owned(),
                "{host}_{channel}_{datetime}".to_owned(),
                crate::state::recording::RecordingFormat::Wav,
            )
            .map(PathBuf::from)
    }

    /// Stop recording and finish the file, whose path is returned.
    ///
    /// # Errors
    ///
    /// When nothing is being recorded.
    pub fn stop_recording(&self) -> Result<PathBuf, String> {
        self.state.stop_recording().map(PathBuf::from)
    }

    /// Whether what is heard is being recorded.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.state.recording_state().is_recording
    }

    /// Whether the Signal bridge library is there to be loaded: without it
    /// a channel sealed the Signal way can be neither written to nor read.
    /// It is a library of its own, under its own licence, and is looked for
    /// beside the executable and where a package would put it.
    #[must_use]
    pub fn signal_available(&self) -> bool {
        #[cfg(not(target_os = "android"))]
        {
            crate::state::pchat::find_bridge_library().is_some()
        }
        #[cfg(target_os = "android")]
        {
            true
        }
    }

    /// Create the channel `name` under `parent`, keeping its messages as
    /// `history` says; only a Fancy server keeps any.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn create_channel(
        &self,
        parent: u32,
        name: String,
        history: History,
    ) -> Result<(), String> {
        self.make_channel(parent, name, history, false).await
    }

    /// Create the channel `name` under `parent` for as long as somebody is
    /// in it: the server takes it away when the last one leaves.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn create_temporary_channel(&self, parent: u32, name: String) -> Result<(), String> {
        self.make_channel(parent, name, History::None, true).await
    }

    async fn make_channel(
        &self,
        parent: u32,
        name: String,
        history: History,
        temporary: bool,
    ) -> Result<(), String> {
        self.create_channel_as(NewChannel {
            parent,
            name,
            temporary,
            history,
            ..NewChannel::default()
        })
        .await
    }

    /// Create a channel with everything `new` says of it.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn create_channel_as(&self, new: NewChannel) -> Result<(), String> {
        self.state
            .create_channel(
                new.parent,
                new.name,
                new.description,
                new.position,
                new.temporary.then_some(true),
                new.max_users,
                match new.history {
                    History::None => None,
                    History::OnServer => Some("server_managed".to_owned()),
                    History::EndToEnd => Some("fancy_v1_full_archive".to_owned()),
                    History::Signal => Some("signal_v1".to_owned()),
                },
                None,
                None,
                new.password,
                new.hidden.then_some(true),
                None,
                None,
                Vec::new(),
                Vec::new(),
            )
            .await
    }

    /// Move everybody in the channel `from` to the channel `to`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn move_everyone(&self, from: u32, to: u32) -> Result<(), String> {
        self.state.move_channel_users(from, to).await
    }

    /// Rename `channel`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn rename_channel(&self, channel: u32, name: String) -> Result<(), String> {
        self.change_channel(
            channel,
            ChannelChange {
                name: Some(name),
                ..ChannelChange::default()
            },
        )
        .await
    }

    /// Change what `change` names about `channel`, and leave the rest.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn change_channel(&self, channel: u32, change: ChannelChange) -> Result<(), String> {
        self.state
            .update_channel(
                channel,
                None,
                change.name,
                change.description.as_deref().map(escape_html),
                None,
                None,
                None,
                None,
                None,
                None,
                change.password,
                None,
                None,
                None,
                Vec::new(),
                Vec::new(),
            )
            .await
    }

    /// Delete `channel`, and everything under it.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn delete_channel(&self, channel: u32) -> Result<(), String> {
        self.state.delete_channel(channel).await
    }

    /// Set the local user's comment: what others read about them.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn set_comment(&self, text: &str) -> Result<(), String> {
        // The comment also carries the user's profile, in a mark ahead of
        // the words. Changing the words is not giving up the profile.
        let held = match self.state.get_own_session() {
            Some(own) => self.user_comment(own).await,
            None => None,
        };
        let words = escape_html(text);
        let comment = match held.as_deref().and_then(profile_mark) {
            Some(mark) => format!("{mark}\n{words}"),
            None => words,
        };
        self.state.set_user_comment(comment).await
    }

    /// Set the profile the local user's comment carries: `profile` is the
    /// profile as JSON, which goes into the mark ahead of the words. The
    /// words stay as they are.
    ///
    /// # Errors
    ///
    /// When `profile` is not a JSON object, or not connected.
    pub async fn set_profile(&self, profile: &str) -> Result<(), String> {
        let held = match self.state.get_own_session() {
            Some(own) => self.user_comment(own).await,
            None => None,
        };
        let comment = with_profile(held.as_deref().unwrap_or_default(), profile)?;
        self.state.set_user_comment(comment).await
    }

    /// Set the local user's picture, from an encoded image; empty removes it.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn set_avatar(&self, image: Vec<u8>) -> Result<(), String> {
        self.state.set_user_texture(image).await
    }

    /// How the microphone is used.
    pub fn voice_settings(&self) -> VoiceSettings {
        let settings = self.state.audio_settings();
        VoiceSettings {
            push_to_talk: settings.push_to_talk,
            activation_threshold: settings.vad_threshold,
            noise_suppression: settings.noise_suppression,
            automatic_gain: settings.auto_gain,
            input_volume: settings.input_volume,
            output_volume: settings.output_volume,
            bitrate_bps: u32::try_from(settings.bitrate_bps).unwrap_or(0),
            voice_over_tcp: settings.force_tcp_audio,
        }
    }

    /// Change how the microphone is used. Takes effect at once if voice is
    /// on.
    ///
    /// # Errors
    ///
    /// When the capture pipeline could not be restarted.
    pub fn set_voice_settings(&self, voice: VoiceSettings) -> Result<(), String> {
        let mut settings = self.state.audio_settings();
        settings.push_to_talk = voice.push_to_talk;
        settings.vad_threshold = voice.activation_threshold.clamp(0.0, 1.0);
        settings.noise_suppression = voice.noise_suppression;
        settings.auto_gain = voice.automatic_gain;
        settings.input_volume = voice.input_volume.clamp(0.0, MAX_VOLUME);
        settings.output_volume = voice.output_volume.clamp(0.0, MAX_VOLUME);
        settings.bitrate_bps =
            i32::try_from(voice.bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE)).unwrap_or(i32::MAX);
        settings.force_tcp_audio = voice.voice_over_tcp;
        self.state.apply_audio_settings(settings)
    }

    /// Tell the server ahead of time who a whisper will go to, so that
    /// the first syllable of one is not lost; `None` forgets the target.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn prepare_whisper(&self, target: Option<WhisperTarget>) -> Result<(), String> {
        let entries = target.map(WhisperTarget::entries).unwrap_or_default();
        self.state
            .whisper_register(WHISPER_SLOT, entries)
            .await
            .map(|_| ())
    }

    /// The whisper key went down: speak to `target` and to nobody else,
    /// whatever the microphone was doing.
    ///
    /// # Errors
    ///
    /// When not connected, or the microphone cannot be opened.
    pub async fn whisper_start(&self, target: WhisperTarget) -> Result<(), String> {
        self.state
            .whisper_start(WHISPER_SLOT, target.entries())
            .await
    }

    /// The whisper key came up: back to the channel, and to what the
    /// microphone was doing before.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn whisper_end(&self) -> Result<(), String> {
        self.state.whisper_end().await
    }

    /// The push-to-talk key went down (`held`) or came up.
    ///
    /// # Errors
    ///
    /// When not connected, or the microphone cannot be opened.
    pub async fn push_to_talk(&self, held: bool) -> Result<(), String> {
        if held {
            self.state.push_to_talk_start().await
        } else {
            self.state.push_to_talk_end().await
        }
    }

    /// Ask the server at `host:port` whether it is up, without connecting.
    pub async fn ping(host: &str, port: u16) -> PingInfo {
        let answer = crate::state::server_ping::ping_server(host, port).await;
        PingInfo {
            online: answer.online,
            latency_ms: answer.latency_ms,
            users: answer.user_count,
            max_users: answer.max_user_count,
            version: answer.server_version,
            livery_digest: answer.livery_digest,
        }
    }

    /// Ask the server at `host:port` what it looks like, without joining
    /// it: a connection that asks one question and hangs up, with no
    /// certificate. `Ok(None)` from a server that did not answer the
    /// question.
    ///
    /// # Errors
    ///
    /// When the server cannot be reached, or does not answer in time.
    pub async fn probe_livery(host: &str, port: u16) -> Result<Option<LiveryInfo>, String> {
        let answer = crate::state::livery_probe::probe(host.to_owned(), port, Vec::new()).await?;
        Ok(answer.as_ref().map(LiveryInfo::from))
    }

    /// What the server of the session `id` says it looks like, once it has
    /// said; [`EngineEvent::Livery`] says when that changes.
    pub fn livery(&self, id: &str) -> Option<LiveryInfo> {
        let session = self.state.registry.session(id.parse().ok()?)?;
        let state = session.lock().ok()?;
        state.livery.as_ref().map(LiveryInfo::from)
    }

    /// Put the body of the message `id` of `channel` away: out of memory,
    /// sealed in a file for as long as the engine runs. What the engine
    /// hands out for that message afterwards is a mark where the body was;
    /// [`Self::put_away_body`] reads the body itself. For bodies that carry
    /// pictures, which a view holds as it draws them and not as they came.
    ///
    /// # Errors
    ///
    /// When there is no such message, or its body cannot be written.
    pub fn put_away(&self, channel: u32, id: &str) -> Result<(), String> {
        self.put_away_in("channel", channel, id)
    }

    /// The same for a direct message exchanged with `session`.
    ///
    /// # Errors
    ///
    /// As [`Self::put_away`].
    pub fn put_away_direct(&self, session: u32, id: &str) -> Result<(), String> {
        self.put_away_in("dm", session, id)
    }

    fn put_away_in(&self, scope: &str, of: u32, id: &str) -> Result<(), String> {
        // Made once for a connection, and never again while it lasts: a
        // new one could not read what the last one put away.
        if !self.state.has_offload_store() {
            self.state.init_offload_store()?;
        }
        self.state
            .offload_message(id.to_owned(), scope.to_owned(), of.to_string())
    }

    /// Whether `body`, as the engine hands a message's out, is the mark of
    /// one that was put away.
    #[must_use]
    pub fn is_put_away(body: &str) -> bool {
        body.starts_with(crate::state::OFFLOADED_PREFIX)
    }

    /// The body of the message `id` that was put away, read back without
    /// taking it back: it stays away.
    ///
    /// # Errors
    ///
    /// When it was not put away, or cannot be read.
    pub fn put_away_body(&self, id: &str) -> Result<String, String> {
        self.state.peek_offloaded_message(id)
    }

    /// Write out what the engine holds only in memory. Call before exiting.
    pub fn shutdown(&self) {
        self.state.flush_pchat_state();
        self.state.shutdown_offload_store();
    }
}

/// `text` as the HTML that shows exactly that text.
///
/// Chat bodies are HTML on the wire, so text a person typed has to have the
/// three characters that mean something in HTML written out, or `1 < 2`
/// arrives as the start of a tag - and its line breaks written as breaks.
/// The loudest a volume goes: twice as captured or as sent.
const MAX_VOLUME: f32 = 2.0;
/// What Opus is asked to encode voice at, at the least and at the most.
const MIN_BITRATE: u32 = 8_000;
const MAX_BITRATE: u32 = 192_000;

/// The mark a comment opens with when it carries a Fancy Mumble profile:
/// an HTML comment holding the profile, which other clients show as nothing.
fn profile_mark(comment: &str) -> Option<&str> {
    const OPENS: &str = "<!--FANCY:";
    const CLOSES: &str = "-->";
    let from = comment.len() - comment.trim_start().len();
    let rest = comment[from..].strip_prefix(OPENS)?;
    let end = rest.find(CLOSES)?;
    Some(&comment[from..from + OPENS.len() + end + CLOSES.len()])
}

/// `comment` with `profile`, a JSON object, in the mark it opens with, in
/// place of whatever profile it carried.
fn with_profile(comment: &str, profile: &str) -> Result<String, String> {
    let read: serde_json::Value =
        serde_json::from_str(profile).map_err(|error| format!("not a profile: {error}"))?;
    // The mark is an HTML comment: nothing in it may end one.
    if !read.is_object() || profile.contains("-->") {
        return Err("not a profile".to_owned());
    }
    let words = match profile_mark(comment) {
        Some(mark) => comment.trim_start().get(mark.len()..).unwrap_or_default(),
        None => comment,
    };
    Ok(format!("<!--FANCY:{profile}-->\n{}", words.trim_start()))
}

/// The most messages a view is handed at once, whatever it asks for.
const MAX_WINDOW: usize = 10_000;

/// What of a packet is left for the rest of a message: its id, whom it is
/// for, and in a channel that keeps messages the sealing of its second copy.
const PACKET_HEADROOM: usize = 64 * 1024;

/// The longest message carrying a picture that can be sent when the server
/// states `stated`, where zero is no limit. A server with no limit, or a
/// generous one, still closes the connection of whoever sends it more than
/// a packet holds: without this a large picture logs its sender out.
fn picture_limit(stated: usize) -> usize {
    let fits = mumble_protocol::transport::codec::MAX_PAYLOAD_SIZE as usize - PACKET_HEADROOM;
    match stated {
        0 => fits,
        stated => stated.min(fits),
    }
}

/// A measured time in whole milliseconds; nonsense reads as zero.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to what a u32 holds first"
)]
fn whole_ms(measured: f32) -> u32 {
    if measured.is_finite() {
        measured.round().clamp(0.0, 86_400_000.0) as u32
    } else {
        0
    }
}

/// A time measured in milliseconds, in whole microseconds; nonsense reads
/// as zero.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to what a u32 holds first"
)]
fn whole_us(measured: f32) -> u32 {
    if measured.is_finite() {
        (f64::from(measured) * 1000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

fn escape_html(text: &str) -> String {
    let mut html = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            // HTML folds a line break into a space; a typed one is meant.
            '\n' => html.push_str("<br>"),
            other => html.push(other),
        }
    }
    html
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::state::types::{
        CurrentChannelPayload, DisconnectedPayload, NewMessagePayload, RejectedPayload,
    };

    #[test]
    fn a_profile_is_written_ahead_of_the_words_that_were_there() {
        let written = with_profile("Draws.", r#"{"v":1}"#).expect("written");
        assert_eq!(written, "<!--FANCY:{\"v\":1}-->\nDraws.");
        // Another one takes its place, and the words are the same words.
        let again = with_profile(&written, r#"{"v":1,"status":"Out"}"#).expect("written");
        assert_eq!(again, "<!--FANCY:{\"v\":1,\"status\":\"Out\"}-->\nDraws.");
        assert_eq!(profile_mark(&again), again.split('\n').next());
        assert!(with_profile("Draws.", "[]").is_err(), "an object");
        assert!(with_profile("Draws.", r#"{"a":"-->"}"#).is_err());
        assert!(with_profile("Draws.", "not json").is_err());
    }

    #[test]
    fn the_profile_a_comment_carries_is_found_whole_or_not_at_all() {
        let mark = r##"<!--FANCY:{"v":1,"pronouns":"she/her"}-->"##;
        assert_eq!(profile_mark(&format!("{mark}\nDraws.")), Some(mark));
        assert_eq!(profile_mark(&format!("  \n{mark}")), Some(mark));
        // Words alone, a mark that is not first, and one never closed.
        assert_eq!(profile_mark("Draws."), None);
        assert_eq!(profile_mark(&format!("Draws. {mark}")), None);
        assert_eq!(profile_mark("<!--FANCY:{\"v\":1"), None);
    }

    #[test]
    fn a_picture_is_never_allowed_more_than_a_packet_holds() {
        let packet = mumble_protocol::transport::codec::MAX_PAYLOAD_SIZE as usize;
        // What the server states, where that fits.
        assert_eq!(picture_limit(131_072), 131_072);
        // No limit, or one beyond a packet, is still a packet at the most.
        assert!(picture_limit(0) < packet && picture_limit(0) > packet / 2);
        assert_eq!(picture_limit(64 * 1024 * 1024), picture_limit(0));
    }

    #[test]
    fn a_name_after_an_at_sign_becomes_a_mention() {
        let users = [
            (3, "Rin".to_owned()),
            (7, "Rina".to_owned()),
            (9, "A&B".to_owned()),
        ];
        let said = |text: &str| with_mentions(&escape_html(text), &users);
        assert_eq!(
            said("hi @Rin!"),
            r#"hi <span class="mention mention-user" data-mention-session="3">@Rin</span>!"#
        );
        // The longer name wins, and a name has to end where the word does.
        assert!(said("@Rina").contains(r#"data-mention-session="7""#));
        assert_eq!(said("@Rinaldo"), "@Rinaldo");
        // It has to start a word, too.
        assert_eq!(said("mail@Rin.example"), "mail@Rin.example");
        assert!(
            said("@A&B").contains(">@A&amp;B</span>"),
            "a name is escaped as the text is"
        );
        assert_eq!(
            said("@everyone"),
            r#"<span class="mention mention-everyone" data-mention-everyone="1">@everyone</span>"#
        );
        assert_eq!(said("nobody @ all"), "nobody @ all");
        assert_eq!(said("plain"), "plain");
    }

    #[test]
    fn only_a_detached_dm_room_is_a_friend_chat() {
        let channel = |name: &str, detached: bool| ChannelEntry {
            id: 7,
            parent_id: None,
            name: name.to_owned(),
            description: String::new(),
            description_hash: None,
            user_count: 0,
            permissions: None,
            temporary: false,
            position: 0,
            max_users: 0,
            pchat_protocol: None,
            pchat_max_history: None,
            pchat_retention_days: None,
            pchat_key_custodians: Vec::new(),
            is_enter_restricted: false,
            hidden: false,
            detached,
            attributes: 0,
            expiry_mode: 0,
            expiry_duration_secs: 0,
            expires_at: 0,
        };
        let friend_chat =
            |name: &str, detached: bool| ChannelInfo::from(channel(name, detached)).friend_chat;
        // A room behind a password asks for it; a hidden one marked the
        // same lets its invitees in by name, and has none to ask for.
        let restricted = |hidden: bool| {
            ChannelInfo::from(ChannelEntry {
                is_enter_restricted: true,
                permissions: Some(0x4),
                hidden,
                ..channel("x", false)
            })
        };
        assert!(restricted(false).restricted);
        assert!(!restricted(true).restricted);
        assert_eq!(restricted(false).permissions, Some(0x4));
        assert!(friend_chat("__dm:3-9", true), "a chat between two friends");
        assert!(friend_chat("__dm:3", true), "the user's own notepad");
        assert!(
            !friend_chat("Sprint Review [a1b2c3d4]", true),
            "a meeting room"
        );
        assert!(
            !friend_chat("__dm:3-9", false),
            "an ordinary channel that only looks like one"
        );
    }

    #[test]
    fn a_reply_names_what_it_answers_and_is_read_back() {
        let reply = reply_html("0191-abcd", "yes &amp; no");
        assert_eq!(reply, "<!-- FANCY_QUOTE:0191-abcd -->yes &amp; no");
        assert_eq!(reply_target(&reply), Some("0191-abcd"));
        assert_eq!(reply_target("no mark here"), None);
        assert_eq!(reply_target("<!-- FANCY_QUOTE: -->x"), None);
        // An id cannot close the comment it sits in.
        let sly = reply_html("a--><b>", "x");
        assert_eq!(reply_target(&sly), Some("ab"));
        assert!(!sly.contains("<b>"));
    }

    #[test]
    fn a_shared_file_is_read_back_out_of_the_message_that_shares_it() {
        let message = file_message("notes <1>.txt", 42, "k/1", 0);
        assert_eq!(
            attachments_in(&message),
            [AttachmentInfo {
                filename: "notes <1>.txt".to_owned(),
                size: Some(42),
                key: Some("k/1".to_owned()),
                url: None,
                mode: Some("session".to_owned()),
                expires_at: None,
                thumb_key: None,
                pixels: None,
                voice: None,
            }]
        );
        // One shared by link, for a week, with a small copy and its size:
        // all of it comes back out, and other clients are given the link.
        let photo = AttachmentInfo {
            filename: "cat.jpg".to_owned(),
            size: Some(9),
            key: Some("k/2".to_owned()),
            url: Some("https://files.example/s/abc".to_owned()),
            mode: Some("public".to_owned()),
            expires_at: Some(1_800_000_000),
            thumb_key: Some("k/2-small".to_owned()),
            pixels: Some((4000, 3000)),
            voice: None,
        };
        let two = format!("{message}{}", file_mark(&photo));
        assert_eq!(attachments_in(&two).get(1), Some(&photo));
        assert!(two.contains("shared as a file: https://files.example/s/abc"));
        assert_eq!(kind_of("Cat.JPG").as_deref(), Some("image/jpeg"));
        // What a server's file plugin says of itself on connecting, and a
        // link of its own as it is reached from behind a proxy.
        let told = br#"{"base_url":"http://10.0.0.5:64739/","session_id":7,"upload_token":"t","session_jwt":"j"}"#;
        let plain = PluginFiles::told(told, None).expect("read");
        assert_eq!((plain.base_url.as_str(), plain.session), ("http://10.0.0.5:64739", 7));
        assert_eq!(plain.reached("http://10.0.0.5:64739/files/a"), "http://10.0.0.5:64739/files/a");
        let proxied = PluginFiles::told(told, Some("https://files.example/")).expect("read");
        assert_eq!(
            proxied.reached("http://10.0.0.5:64739/files/a?x=1"),
            "https://files.example/files/a?x=1"
        );
        assert_eq!(proxied.reached("https://elsewhere.example/a"), "https://elsewhere.example/a");
        assert!(PluginFiles::told(br#"{"base_url":"http://x"}"#, None).is_none());
        assert_eq!(kind_of("notes"), None);
        assert_eq!(Reach::Password("x".to_owned()).mode(), "password");
        assert!(
            message.contains("notes &lt;1&gt;.txt"),
            "the line for other clients"
        );
        // Marks that name nothing, or are not marks, are passed over.
        assert!(attachments_in("plain <!-- FANCY_FILE:!!! --> text").is_empty());
        assert!(attachments_in("<!-- FANCY_FILE:e30= -->").is_empty());
        assert!(attachments_in("<!-- FANCY_FILE:unfinished").is_empty());
    }

    #[test]
    fn typed_text_survives_as_html() {
        assert_eq!(
            escape_html("1 < 2 && 3 > 2"),
            "1 &lt; 2 &amp;&amp; 3 &gt; 2"
        );
        assert_eq!(escape_html("plain"), "plain");
        assert_eq!(escape_html("one\ntwo"), "one<br>two");
        // Round trip: what is sent reads back as what was typed.
        assert_eq!(
            fancy_utils::html::message_preview(&escape_html("<b>not bold</b> & co")),
            "<b>not bold</b> & co"
        );
    }

    #[test]
    fn the_events_a_client_needs_are_reported() {
        let reported = |event| EngineEvent::from_core(event);
        assert_eq!(
            reported(CoreEvent::Connecting),
            Some(EngineEvent::Connecting)
        );
        assert_eq!(reported(CoreEvent::Connected), Some(EngineEvent::Connected));
        assert_eq!(
            reported(CoreEvent::StateChanged),
            Some(EngineEvent::StateChanged)
        );
        assert_eq!(
            reported(CoreEvent::Disconnected(DisconnectedPayload {
                server_id: None,
                reason: Some("bye".to_owned()),
            })),
            Some(EngineEvent::Disconnected {
                reason: Some("bye".to_owned())
            })
        );
        assert_eq!(
            reported(CoreEvent::ConnectionRejected(RejectedPayload {
                server_id: None,
                reason: "wrong password".to_owned(),
                reject_type: Some(3),
            })),
            Some(EngineEvent::Rejected {
                reason: "wrong password".to_owned(),
                wants: Wanted::Password,
            })
        );
        // A second factor is asked for by its own kinds, and a server that
        // gives no kind is read by its words.
        assert_eq!(Wanted::of(Some(10), "a code is needed"), Wanted::Code);
        assert_eq!(Wanted::of(Some(11), "that code is wrong"), Wanted::Code);
        assert_eq!(Wanted::of(Some(4), "no"), Wanted::Password);
        assert_eq!(Wanted::of(Some(6), "the password of the day"), Wanted::Nothing);
        assert_eq!(Wanted::of(None, "Wrong certificate or password"), Wanted::Password);
        assert_eq!(Wanted::of(None, "Two-factor code needed"), Wanted::Code);
        assert_eq!(Wanted::of(None, "Server is full"), Wanted::Nothing);
        assert_eq!(
            reported(CoreEvent::CurrentChannelChanged(CurrentChannelPayload {
                channel_id: 3
            })),
            Some(EngineEvent::CurrentChannelChanged)
        );
        assert_eq!(
            reported(CoreEvent::UserTalking {
                session: 7,
                talking: true
            }),
            Some(EngineEvent::UserTalking {
                session: 7,
                talking: true
            })
        );
        assert_eq!(
            reported(CoreEvent::NewMessage(NewMessagePayload {
                channel_id: 3,
                sender_session: None,
            })),
            Some(EngineEvent::NewMessage { channel: 3 })
        );
        assert_eq!(
            reported(CoreEvent::PermissionDenied(
                crate::state::types::PermissionDeniedPayload {
                    deny_type: Some(1),
                    reason: Some(String::new()),
                    permission: Some(0x2_0000),
                    channel_id: Some(0),
                }
            )),
            Some(EngineEvent::Denied {
                reason: None,
                permission: Some(0x2_0000),
                channel: Some(0),
            }),
            "an empty reason is no reason"
        );
        // One of the many this API does not carry yet.
        assert_eq!(reported(CoreEvent::ServerConfigChanged), None);
    }

    #[test]
    fn a_message_is_reported_as_its_visible_text() {
        let message = MessageInfo::from(ChatMessage {
            sender_session: Some(4),
            sender_name: "Ada".to_owned(),
            body: "<b>hi</b> &amp; bye".to_owned(),
            channel_id: 1,
            is_own: true,
            timestamp: Some(17),
            ..ChatMessage::default()
        });
        assert_eq!(message.text, "hi & bye");
        assert_eq!((message.sender, message.own), (Some(4), true));
        assert_eq!(message.sent_at_ms, Some(17));
    }

    #[test]
    fn muted_and_deafened_fold_the_server_and_the_user_together() {
        let mut user = UserEntry::new(4);
        user.suppress = true;
        user.deaf = true;
        let info = UserInfo::from(user);
        assert!(info.muted && info.deafened);
        assert!(!UserInfo::from(UserEntry::new(5)).muted);
    }

    #[tokio::test]
    async fn a_fresh_engine_is_disconnected_and_empty() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let engine = EngineHandle::start(
            EngineDirs {
                data: dir.path().to_path_buf(),
                cache: None,
            },
            tokio::runtime::Handle::current(),
            move |event| sink.lock().expect("the event log").push(event),
        );
        assert_eq!(engine.connection(), Connection::Disconnected);
        assert_eq!(engine.voice(), Voice::Off);
        assert!(engine.channels().is_empty() && engine.users().is_empty());
        assert!(engine.own_session().is_none() && engine.current_channel().is_none());
        assert!(engine.messages(0).is_empty());
        let mut voice = engine.voice_settings();
        assert!(!voice.push_to_talk, "voice activation is the default");
        voice.push_to_talk = true;
        voice.activation_threshold = 7.0;
        engine
            .set_voice_settings(voice)
            .expect("nothing to restart");
        let voice = engine.voice_settings();
        assert!(voice.push_to_talk);
        assert!(
            (voice.activation_threshold - 1.0).abs() < f32::EPSILON,
            "a threshold is held within its range"
        );
        assert_eq!(engine.selected_devices(), (None, None));
        engine
            .select_devices(None, Some("Somewhere".to_owned()))
            .expect("choosing a device while voice is off opens nothing");
        assert_eq!(
            engine.selected_devices(),
            (None, Some("Somewhere".to_owned()))
        );
        // Leaving when not on a server is not an error.
        assert!(engine.disconnect().await.is_ok());
        engine.shutdown();
    }
}
