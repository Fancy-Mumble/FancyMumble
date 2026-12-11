//! Translation between this client's message vocabulary and the epoch-1 canon.
//!
//! [`ControlMessage`] is the client's own language and stays that way: the app
//! above the codec is built on it, and making the wire format reach up into the
//! UI is how a protocol migration turns into a rewrite. So the boundary is
//! here, and it is the only place that knows both shapes.
//!
//! # Why this is not a whole-protocol mapping
//!
//! Only the services whose canon can carry the feature are translated. The rest
//! return `None` and fall back to the `PluginDataTransmission` relay, which is
//! epoch-independent and works through any Mumble server - so those features
//! keep working rather than being silently truncated. The rule is the one
//! `PROTOCOL-REDESIGN.md` M2b arrived at the hard way: **a message is only
//! translated when nothing a receiver needs is lost on the way.**
//!
//! Not translated today, and why:
//!
//! * **link-preview, userdata, plugins admin** - the canon does not cover these
//!   yet, deliberately: their services do not implement them, and designing a
//!   wire ahead of the code is what produced the gaps in the first place.
//!
//! # Screen sharing
//!
//! `WebRtcSignal` was on that list once, on the argument that the canon models
//! a share where this models a relayed blob. What made that wrong is what
//! `None` *does*: it routes the feature down the `PluginDataTransmission`
//! relay, which is client-to-client mesh, so screen sharing worked against
//! Starling while its SFU never saw a packet - and an SFU is exactly what a
//! share with more than a couple of viewers needs.
//!
//! The canon carries `WebRtcSignal` at inner tag 7 of the screenshare
//! envelope: same four fields, same numbers, same meanings.

use prost::Message as _;

use crate::error::Result;
use crate::message::ControlMessage;
use crate::proto::fancy;
use crate::proto::mumble_tcp;

/// Outer type for social: reactions, typing, polls, drawing.
const SOCIAL: u16 = 1015;
/// Outer type for persistent chat.
const PCHAT: u16 = 1006;
/// Outer type for push notifications.
const PUSH: u16 = 1011;
/// Outer type for server-fetched link previews.
const LINK_PREVIEW: u16 = 1016;
/// Outer type for screen- and camera-share signalling.
const SCREENSHARE: u16 = 1008;
/// Outer type for the operator record.
const AUDIT: u16 = 1012;
/// Outer type for file sharing: the URL handshake, not the bytes.
const FILES: u16 = 1009;
/// Outer type for GIF search, which the server runs against a provider whose
/// key only it holds.
const GIFS: u16 = 1018;
/// Outer type for invite links: what a session may do with them, and minting,
/// listing and revoking them.
const INVITES: u16 = 1019;
/// Outer type for the plugin host: the loaded set, and the opaque envelopes
/// a plugin exchanges with its own half in this client.
const PLUGINS: u16 = 1010;
/// Outer type for chat and its history - which is where scheduled messages
/// live, because at the due time a scheduled message *is* a text message.
const TEXT: u16 = 1005;
/// Outer type for accounts: the caller's own registration, and the settings
/// stored against it.
const USERDATA: u16 = 1003;

/// The userdata envelope's bodies, named once so the record arms read short.
use fancy::domain::userdata_envelope::Body as Userdata;
/// Outer type for runtime-mutable settings, which is where livery lives:
/// `server-config` owns the document, so its envelope carries it.
const SERVER_CONFIG: u16 = 1013;
/// Outer type for the questions a server asks a new member, and the answers.
const ONBOARDING: u16 = 1014;

mod onboarding;

/// The page size the server caps a query at, mirrored so the client can say
/// `has_more` from the size of the page it got back.
const AUDIT_MAX_LIMIT: u32 = 200;
/// What an audit query asks for when it names no limit.
const AUDIT_DEFAULT_LIMIT: u32 = 50;

/// Frame `msg` as the canon, or `None` when it has no faithful canon form.
///
/// `None` is not a failure: it means the caller should use the relay path. See
/// the module docs for which messages that covers and why.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one match arm per translated ControlMessage variant, mechanically; splitting it \
              adds indirection without reducing what a reader has to check"
)]
pub fn to_canon(msg: &ControlMessage) -> Option<(u16, Vec<u8>)> {
    use fancy::files::files_envelope::Body as Files;
    use fancy::social::social_envelope::Body as Social;

    let body = match msg {
        ControlMessage::FancyTypingIndicator(typing) => Social::Typing(fancy::social::Typing {
            channel: typing.channel_id.unwrap_or_default(),
            // Carried rather than blanked. The server overwrites every actor
            // field on relay, so this changes nothing on the wire - but keeping
            // it makes the translation lossless, and a translation that drops
            // what it could have kept is one nobody can reason about.
            actor: typing.actor.unwrap_or_default(),
            // Epoch 0 had no way to say "stopped typing" - the indicator simply
            // expired. Sending `true` keeps that behaviour rather than inventing
            // a stop the client never sends.
            typing: true,
        }),
        ControlMessage::PchatReaction(reaction) => Social::Reaction(fancy::social::Reaction {
            channel: reaction.channel_id.unwrap_or_default(),
            message_id: reaction.message_id.clone().unwrap_or_default(),
            actor: 0,
            // Both identity fields are the server's to write, so both go out
            // empty: it resolves them from the connection the frame arrived
            // on, and anything written here would be a claim it overwrites.
            actor_cert: Vec::new(),
            // `REACTION_REMOVE` is 1; anything else is an add.
            remove: reaction.action == Some(1),
            emoji: emoji_to_canon(reaction.emoji.as_ref()),
        }),
        // Only the watermark update. A query (`query = true`) asks the server
        // for stored read state, and the canon models a receipt as an event it
        // relays, not state it keeps - so a query has no canon form and stays
        // untranslated, like the audit config write below.
        ControlMessage::FancyReadReceipt(receipt) if receipt.query != Some(true) => {
            Social::Receipt(fancy::social::ReadReceipt {
                channel: receipt.channel_id.unwrap_or_default(),
                message_id: receipt.last_read_message_id.clone().unwrap_or_default(),
                // Identity and time are the server's to write, as with a
                // reaction: it resolves both from the connection the frame
                // arrived on, and anything written here is a claim it
                // overwrites.
                actor: 0,
                actor_cert: Vec::new(),
                at_ms: receipt.timestamp.unwrap_or_default(),
            })
        }
        ControlMessage::FancyPoll(poll) => Social::Poll(fancy::social::Poll {
            poll_id: poll.poll_id.clone().unwrap_or_default(),
            channel: poll.channel_id.unwrap_or_default(),
            question: poll.question.clone().unwrap_or_default(),
            options: poll.options.clone(),
            multiple: poll.multiple.unwrap_or_default(),
            // Epoch 0 polls never closed on their own.
            closes_at_ms: 0,
            creator: poll.creator_session.unwrap_or_default(),
        }),
        ControlMessage::FancyPollVote(vote) => Social::Vote(fancy::social::PollVote {
            poll_id: vote.poll_id.clone().unwrap_or_default(),
            options: vote.selected.clone(),
            voter: vote.voter_session.unwrap_or_default(),
            // Carried, like the typing actor above: the server replaces it
            // with the poll's own channel, and a translation that drops what
            // it could have kept is one nobody can reason about.
            channel: vote.channel_id.unwrap_or_default(),
        }),
        // A clear is its own canon message: sent as a stroke it arrived as an
        // empty one, and no receiver cleared anything.
        ControlMessage::FancyDrawStroke(stroke) if stroke.is_clear.unwrap_or_default() => {
            Social::Clear(fancy::social::DrawClear {
                channel: stroke.channel_id.unwrap_or_default(),
                actor: stroke.sender_session.unwrap_or_default(),
                all: stroke.clear_all.unwrap_or_default(),
            })
        }
        ControlMessage::FancyDrawStroke(stroke) => Social::Stroke(fancy::social::DrawStroke {
            channel: stroke.channel_id.unwrap_or_default(),
            actor: stroke.sender_session.unwrap_or_default(),
            colour: css_colour(stroke.color.unwrap_or_default()),
            // The fractional width is the resolution-independent one, so it
            // wins when present - a stroke sized in pixels of the sharer's
            // screen is the wrong thickness on every other screen.
            width: stroke.width_frac.or(stroke.width).unwrap_or_default(),
            points: stroke.points.clone(),
            stroke_id: stroke.stroke_id.clone().unwrap_or_default(),
            end: stroke.is_end.unwrap_or_default(),
            width_px: stroke.width.unwrap_or_default(),
            // The colour is ARGB; `colour` carries the RGB.
            alpha: stroke.color.unwrap_or_default() >> 24,
        }),
        ControlMessage::FancyLinkPreviewRequest(request) => {
            // Every URL in one frame. The canon takes `repeated urls` for this
            // reason: a chat message carries as many links as somebody typed,
            // and one frame per link would meter a single message against a
            // rate limiter that counts frames.
            let envelope = fancy::feature::LinkPreviewEnvelope {
                body: Some(fancy::feature::link_preview_envelope::Body::Request(
                    fancy::feature::PreviewRequest {
                        request_id: request.request_id.clone().unwrap_or_default(),
                        urls: request.urls.clone(),
                    },
                )),
            };
            return Some((LINK_PREVIEW, envelope.encode_to_vec()));
        }
        ControlMessage::FancyPushRegister(register) => {
            // The canon used to model this as an *inclusion* list, which no
            // client could fill: a user mutes two rooms out of forty. It now
            // carries the mute set, so the translation is faithful and push
            // leaves the relay.
            let envelope = fancy::feature::PushEnvelope {
                body: Some(fancy::feature::push_envelope::Body::Register(
                    fancy::feature::Register {
                        token: register.token.clone().unwrap_or_default(),
                        platform: std::env::consts::OS.to_owned(),
                        muted: register.muted_channels.clone(),
                    },
                )),
            };
            return Some((PUSH, envelope.encode_to_vec()));
        }
        ControlMessage::FancyPushUpdate(update) => {
            return Some((PUSH, subscribe(&update.muted_channels)));
        }
        ControlMessage::FancySubscribePush(subscribe_push) => {
            // Not `subscribe`, which is the *device* mute set. This is the
            // live-delivery subscription for this session (fork wire 125), and
            // the two were one body until Starling grew the second: a client
            // muting a channel for its phone was also silently re-registering
            // for live delivery, and the server could not tell which had been
            // asked for.
            return Some((PUSH, live_subscribe(&subscribe_push.muted_channels)));
        }
        ControlMessage::FancyAccountSettingsUpdate(update) => {
            return account_update_to_canon(update).map(|payload| (USERDATA, payload));
        }
        // The account's own record store. A rewrap rather than a translation:
        // these have no epoch-0 twin, so the variant already carries the canon
        // type and only needs its envelope.
        ControlMessage::FancyAccountRecordGet(get) => {
            return Some((
                USERDATA,
                userdata_envelope(Userdata::RecordGet(get.clone())),
            ));
        }
        ControlMessage::FancyAccountRecordPut(put) => {
            return Some((
                USERDATA,
                userdata_envelope(Userdata::RecordPut(put.clone())),
            ));
        }
        ControlMessage::FancyAccountRecordList(list) => {
            return Some((
                USERDATA,
                userdata_envelope(Userdata::RecordList(list.clone())),
            ));
        }
        ControlMessage::FancyAuditQuery(query) => {
            return Some((AUDIT, audit_query_to_canon(query)));
        }
        ControlMessage::FancyAuditSnapshotQuery(query) => {
            let envelope = fancy::feature::AuditEnvelope {
                body: Some(fancy::feature::audit_envelope::Body::SnapshotQuery(
                    query.clone(),
                )),
            };
            return Some((AUDIT, envelope.encode_to_vec()));
        }
        // The screen-share signalling, reframed rather than mapped: the canon
        // carries this message itself, with the same four fields under the same
        // numbers. `sender_session` goes out empty whatever this client put
        // there - the server stamps it from the connection the frame arrived
        // on, and on this path a sender field a client fills is a client
        // signalling as somebody else, which is hijacking their broadcast.
        ControlMessage::WebRtcSignal(signal) => {
            let envelope = fancy::screenshare::ScreenshareEnvelope {
                body: Some(fancy::screenshare::screenshare_envelope::Body::Signal(
                    fancy::screenshare::WebRtcSignal {
                        target_session: signal.target_session.unwrap_or_default(),
                        sender_session: 0,
                        signal_type: signal.signal_type.unwrap_or_default(),
                        payload: signal.payload.clone().unwrap_or_default(),
                    },
                )),
            };
            return Some((SCREENSHARE, envelope.encode_to_vec()));
        }
        ControlMessage::FancyAuditConfigUpdate(_) => {
            // The epoch-0 shape is a list of `Setting` rows whose schema the
            // *plugin* owned, and the canon has three typed fields. There is no
            // faithful mapping from arbitrary key/value rows onto them, and
            // guessing which key means `retention_days` is how a config write
            // silently sets the wrong thing. Reading the config is translated
            // below; writing it waits for a canon that models the same schema.
            return None;
        }
        ControlMessage::FancyScheduledMessage(request) => {
            return Some((TEXT, schedule_to_canon(request)));
        }
        ControlMessage::FancyScheduledMessageList(_) => {
            let envelope = fancy::feature::TextEnvelope {
                body: Some(fancy::feature::text_envelope::Body::Query(
                    fancy::feature::ScheduleQuery {
                        // The panel this feeds shows what is still pending, and
                        // epoch 0 never modelled asking for the finished ones -
                        // so the faithful translation is the canon's default.
                        include_finished: false,
                    },
                )),
            };
            return Some((TEXT, envelope.encode_to_vec()));
        }
        ControlMessage::FancyScheduledMessageCancel(cancel) => {
            let envelope = fancy::feature::TextEnvelope {
                body: Some(fancy::feature::text_envelope::Body::Cancel(
                    fancy::feature::ScheduleCancel {
                        schedule_id: cancel.schedule_id.clone().unwrap_or_default(),
                    },
                )),
            };
            return Some((TEXT, envelope.encode_to_vec()));
        }
        ControlMessage::PchatMessage(message) => {
            return Some((PCHAT, pchat_message_to_canon(message)));
        }
        // -- The fancy_v1 key ladder ---------------------------------------
        //
        // Every field below is load-bearing, and the reason this arm is written
        // out rather than mapped mechanically: the recipient *verifies* these.
        // An announce is refused unless its Ed25519 self-signature checks out
        // over the tuple it carries, and a delivery cannot even be opened
        // without `sender_cert` to resolve the sealer's keys. A translation
        // that dropped any of them would put a frame on the wire that looks
        // right, relays fine, and fails at the far end as a crypto error.
        //
        // Certificate hashes cross as bytes and live in this client as lowercase
        // hex, the same convention `pchat_deliver` reads them back under. The
        // hex form is what the announce signature is computed over, so the
        // round trip has to be exact - `canon-fixtures.json` is what holds that
        // to account rather than a comment.
        ControlMessage::PchatKeyAnnounce(announce) => {
            let envelope = fancy::pchat::PchatEnvelope {
                body: Some(fancy::pchat::pchat_envelope::Body::KeyAnnounce(
                    fancy::pchat::KeyAnnounce {
                        channel: announce.channel_id.unwrap_or_default(),
                        epoch: 0,
                        public_key: announce.identity_public.clone().unwrap_or_default(),
                        holder_cert: unhex(announce.cert_hash.as_deref().unwrap_or_default()),
                        signing_public: announce.signing_public.clone().unwrap_or_default(),
                        signature: announce.signature.clone().unwrap_or_default(),
                        tls_signature: announce.tls_signature.clone().unwrap_or_default(),
                        algorithm_version: announce.algorithm_version.unwrap_or_default(),
                        announced_at_ms: announce.timestamp.unwrap_or_default(),
                    },
                )),
            };
            return Some((PCHAT, envelope.encode_to_vec()));
        }
        ControlMessage::PchatKeyRequest(request) => {
            let envelope = fancy::pchat::PchatEnvelope {
                body: Some(fancy::pchat::pchat_envelope::Body::KeyRequest(
                    fancy::pchat::KeyRequest {
                        channel: request.channel_id.unwrap_or_default(),
                        epoch: 0,
                        requester_key: request.requester_public.clone().unwrap_or_default(),
                        requester_cert: unhex(
                            request.requester_hash.as_deref().unwrap_or_default(),
                        ),
                        request_id: request.request_id.clone().unwrap_or_default(),
                        protocol: request.protocol.unwrap_or_default(),
                        relay_cap: request.relay_cap.unwrap_or_default(),
                        requested_at_ms: request.timestamp.unwrap_or_default(),
                    },
                )),
            };
            return Some((PCHAT, envelope.encode_to_vec()));
        }
        // A key exchange is this client's name for the canon's `KeyDeliver`.
        // `recipient` is left 0 deliberately: the sender addresses an identity,
        // and the server resolves it to a live session from `recipient_cert`,
        // which is the only end that holds that map.
        ControlMessage::PchatKeyExchange(exchange) => {
            let envelope = fancy::pchat::PchatEnvelope {
                body: Some(fancy::pchat::pchat_envelope::Body::KeyDeliver(
                    fancy::pchat::KeyDeliver {
                        channel: exchange.channel_id.unwrap_or_default(),
                        epoch: exchange.epoch.unwrap_or_default(),
                        recipient: 0,
                        sealed_key: exchange.encrypted_key.clone().unwrap_or_default(),
                        countersignature: exchange.countersignature.clone().unwrap_or_default(),
                        recipient_cert: unhex(
                            exchange.recipient_hash.as_deref().unwrap_or_default(),
                        ),
                        sender_cert: unhex(exchange.sender_hash.as_deref().unwrap_or_default()),
                        signature: exchange.signature.clone().unwrap_or_default(),
                        request_id: exchange.request_id.clone().unwrap_or_default(),
                        epoch_fingerprint: exchange.epoch_fingerprint.clone().unwrap_or_default(),
                        parent_fingerprint: exchange.parent_fingerprint.clone().unwrap_or_default(),
                        countersigner_cert: unhex(
                            exchange.countersigner_hash.as_deref().unwrap_or_default(),
                        ),
                        algorithm_version: exchange.algorithm_version.unwrap_or_default(),
                        protocol: exchange.protocol.unwrap_or_default(),
                        delivered_at_ms: exchange.timestamp.unwrap_or_default(),
                    },
                )),
            };
            return Some((PCHAT, envelope.encode_to_vec()));
        }
        // One holder, ourselves: this client reports what it holds, and the
        // canon's plural carries the whole set a server would have aggregated.
        ControlMessage::PchatKeyHolderReport(report) => {
            let envelope = fancy::pchat::PchatEnvelope {
                body: Some(fancy::pchat::pchat_envelope::Body::HolderReport(
                    fancy::pchat::HolderReport {
                        channel: report.channel_id.unwrap_or_default(),
                        epoch: 0,
                        holder_certs: vec![unhex(report.cert_hash.as_deref().unwrap_or_default())],
                        takeover_mode: report.takeover_mode.unwrap_or_default(),
                    },
                )),
            };
            return Some((PCHAT, envelope.encode_to_vec()));
        }
        ControlMessage::PchatKeyHoldersQuery(query) => {
            let envelope = fancy::pchat::PchatEnvelope {
                body: Some(fancy::pchat::pchat_envelope::Body::HolderQuery(
                    fancy::pchat::HolderQuery {
                        channel: query.channel_id.unwrap_or_default(),
                    },
                )),
            };
            return Some((PCHAT, envelope.encode_to_vec()));
        }
        // Onboarding had no canon arm, so all three went out on the plugin
        // relay, which a canon server does not read: the questions were never
        // saved and nobody was asked them.
        ControlMessage::FancyOnboardingConfigUpdate(update) => {
            return Some((
                ONBOARDING,
                onboarding::envelope(onboarding::update(update.config.as_ref())),
            ));
        }
        ControlMessage::FancyOnboardingResponse(given) => {
            return Some((ONBOARDING, onboarding::envelope(onboarding::answers(given))));
        }
        ControlMessage::FancyOnboardingResponseQuery(_) => {
            return Some((ONBOARDING, onboarding::envelope(onboarding::query())));
        }
        ControlMessage::FancyServerSettingsQuery(query) => {
            return Some((
                SERVER_CONFIG,
                fancy::domain::ServerConfigEnvelope {
                    body: Some(fancy::domain::server_config_envelope::Body::Query(*query)),
                }
                .encode_to_vec(),
            ));
        }
        ControlMessage::FancyServerSettingsUpdate(update) => {
            // Epoch 0 sent whole schema rows back and the server ignored all
            // but two fields; the canon says only what it means to change, so
            // a row with no key is dropped rather than written as "".
            return Some((
                SERVER_CONFIG,
                fancy::domain::ServerConfigEnvelope {
                    body: Some(fancy::domain::server_config_envelope::Body::Update(
                        fancy::domain::ConfigUpdate {
                            values: update
                                .settings
                                .iter()
                                .filter_map(|s| {
                                    let key = s.key.clone()?;
                                    (!key.is_empty())
                                        .then(|| (key, s.value.clone().unwrap_or_default()))
                                })
                                .collect(),
                        },
                    )),
                }
                .encode_to_vec(),
            ));
        }
        ControlMessage::FancyLiveryQuery(query) => {
            return Some((
                SERVER_CONFIG,
                fancy::domain::ServerConfigEnvelope {
                    body: Some(fancy::domain::server_config_envelope::Body::LiveryQuery(
                        query.clone(),
                    )),
                }
                .encode_to_vec(),
            ));
        }
        ControlMessage::FancyLiveryUpdate(update) => {
            return Some((
                SERVER_CONFIG,
                fancy::domain::ServerConfigEnvelope {
                    body: Some(fancy::domain::server_config_envelope::Body::LiveryUpdate(
                        update.clone(),
                    )),
                }
                .encode_to_vec(),
            ));
        }
        ControlMessage::FancyOperatorTicketRequest(request) => {
            return Some((
                SERVER_CONFIG,
                fancy::domain::ServerConfigEnvelope {
                    body: Some(fancy::domain::server_config_envelope::Body::TicketRequest(
                        request.clone(),
                    )),
                }
                .encode_to_vec(),
            ));
        }
        // A pin rides pchat rather than social because a pin is a property of
        // the stored message, whatever the `Pchat*` prefix does for the
        // reactions that share it.
        //
        // `sender_hash` and `timestamp` do not cross, and their absence is the
        // point rather than an omission: both are claims. The server stamps the
        // pinner from the TLS connection and owns the clock, exactly as it does
        // for `PchatMessage.sender_cert`, so a field carrying the client's
        // version is one the far end has to decide to distrust.
        ControlMessage::PchatPin(pin) => {
            let envelope = fancy::pchat::PchatEnvelope {
                body: Some(fancy::pchat::pchat_envelope::Body::Pin(fancy::pchat::Pin {
                    message_id: pin.message_id.clone().unwrap_or_default(),
                    channel: pin.channel_id.unwrap_or_default(),
                    unpin: pin.unpin.unwrap_or_default(),
                    // The server's to write; see above.
                    ..Default::default()
                })),
            };
            return Some((PCHAT, envelope.encode_to_vec()));
        }
        // Only a delete by id has a canon form. A time-range or by-sender delete
        // would ask the server to pick the rows, which it does not offer.
        ControlMessage::PchatDeleteMessages(delete) if !delete.message_ids.is_empty() => {
            let envelope = fancy::pchat::PchatEnvelope {
                body: Some(fancy::pchat::pchat_envelope::Body::Delete(
                    fancy::pchat::Delete {
                        channel: delete.channel_id.unwrap_or_default(),
                        message_ids: delete.message_ids.clone(),
                    },
                )),
            };
            return Some((PCHAT, envelope.encode_to_vec()));
        }
        ControlMessage::PchatFetch(fetch) => {
            let envelope = fancy::pchat::PchatEnvelope {
                body: Some(fancy::pchat::pchat_envelope::Body::Fetch(
                    fancy::pchat::Fetch {
                        channel: fetch.channel_id.unwrap_or_default(),
                        page: Some(fancy::wire::Cursor {
                            before_id: fetch.before_id.clone().unwrap_or_default(),
                            after_id: fetch.after_id.clone().unwrap_or_default(),
                            limit: fetch.limit.unwrap_or_default(),
                        }),
                    },
                )),
            };
            return Some((PCHAT, envelope.encode_to_vec()));
        }
        // Files pass through whole rather than being translated. Epoch 0 had no
        // file message at all - the plugin did this over plugin-data and its
        // own HTTP API - so these variants already carry the canon type and
        // there is nothing to map between. All three are requests: the bytes
        // never travel here, only the ask for a URL to move them over.
        ControlMessage::FancyFileUpload(request) => {
            return Some((FILES, files_envelope(Files::Upload(request.clone()))));
        }
        ControlMessage::FancyFileDownload(request) => {
            return Some((FILES, files_envelope(Files::Download(request.clone()))));
        }
        ControlMessage::FancyFileList(request) => {
            return Some((FILES, files_envelope(Files::List(request.clone()))));
        }
        ControlMessage::FancyFileManage(request) => {
            return Some((FILES, files_envelope(Files::Manage(request.clone()))));
        }
        ControlMessage::FancyFileForget(request) => {
            return Some((FILES, files_envelope(Files::Forget(request.clone()))));
        }
        ControlMessage::FancyEmoteUpload(upload) => {
            return Some((FILES, files_envelope(Files::EmoteUpload(upload.clone()))));
        }
        ControlMessage::FancyEmoteForget(request) => {
            return Some((FILES, files_envelope(Files::EmoteForget(request.clone()))));
        }
        ControlMessage::FancyEmoteQuery(query) => {
            return Some((FILES, files_envelope(Files::EmoteQuery(query.clone()))));
        }
        // No fallback: a server without voice messages never answers, and the
        // composer simply never shows a microphone.
        ControlMessage::FancyVoiceSupportQuery(query) => {
            return Some((FILES, files_envelope(Files::VoiceQuery(query.clone()))));
        }
        // No fallback for this one, and that is the point: epoch 0 had no GIF
        // message because the client called the provider itself. A server that
        // cannot read this simply never answers, and the picker falls back to
        // the user's own key on the timeout - which is the same place the
        // `UNAVAILABLE` refusal lands it.
        ControlMessage::FancyGifQuery(query) => {
            return Some((
                GIFS,
                fancy::media::GifsEnvelope {
                    body: Some(fancy::media::gifs_envelope::Body::Query(query.clone())),
                }
                .encode_to_vec(),
            ));
        }
        // Same reasoning: an old server drops the question unanswered, and the
        // caller's timeout is what reads that as "no server GIFs".
        ControlMessage::FancyGifSupportQuery(query) => {
            return Some((
                GIFS,
                fancy::media::GifsEnvelope {
                    body: Some(fancy::media::gifs_envelope::Body::SupportQuery(
                        query.clone(),
                    )),
                }
                .encode_to_vec(),
            ));
        }
        // Carried whole: the variant already holds the canon envelope. No
        // fallback, as for GIFs - a server without invites never answers, and
        // the menu entries that would ask stay hidden on the timeout.
        ControlMessage::FancyInvitesRequest(envelope) => {
            return Some((INVITES, envelope.encode_to_vec()));
        }
        // The plugin envelope, which is the whole of what a plugin says to
        // its server half or to a peer. Epoch 0 sent it flat at type 200 and
        // the canon nests the same fields in the plugins service, so this is
        // a field move rather than a translation.
        //
        // Without it `to_canon` answered `None` here, which hands the message
        // to the legacy codec - and that codec drops every `ServerOnly`
        // message with one `debug!` line. Every plugin that talks over this
        // envelope was mute on an epoch-1 server: the live-doc open request
        // never left the process, which is one half of why no document ever
        // opened.
        //
        // Three fields do not cross, and none of them is a loss:
        //
        // * `plugin_slot` is an index into the loaded set, so it changes
        //   whenever anything is enabled or disabled. Both ends key on the
        //   name, which is why the canon has no slot to carry.
        // * `channel_id` was a fan-out hint the caller supplied. The plugins
        //   service reads the sender's channel off its own roster instead,
        //   which is the same answer without taking the client's word for
        //   where it is standing.
        // * `sender_session` is stamped by the server on delivery and
        //   ignored on the way in, as its own field docs say.
        ControlMessage::PluginMessage(message) => {
            return Some((
                PLUGINS,
                fancy::feature::PluginsEnvelope {
                    body: Some(fancy::feature::plugins_envelope::Body::Opaque(
                        fancy::feature::Opaque {
                            plugin: message.plugin_name.clone().unwrap_or_default(),
                            payload: message.payload.clone().unwrap_or_default(),
                            recipients: message.target_sessions.clone(),
                            sender: 0,
                            payload_type: message.payload_type.clone().unwrap_or_default(),
                        },
                    )),
                }
                .encode_to_vec(),
            ));
        }
        _ => return None,
    };
    Some((
        SOCIAL,
        fancy::social::SocialEnvelope { body: Some(body) }.encode_to_vec(),
    ))
}

/// One self-service account action, as the canon envelope that carries it.
///
/// The two enums do not line up, and neither is wrong. Epoch 0 names the two
/// halves of enrolling a second factor separately (`TOTP_BEGIN`, then
/// `TOTP_VERIFY`); the canon has one `ENABLE_TOTP` and reads the halves off
/// whether a code came with it, which is also how the server implements it.
/// `QUERY` is not an action at all on the canon - it is its own body, because
/// asking is not a mutation and the surface that answers it needs no password.
fn account_update_to_canon(update: &mumble_tcp::FancyAccountSettingsUpdate) -> Option<Vec<u8>> {
    use fancy::domain::account_action::Kind;
    use fancy::domain::userdata_envelope::Body;
    use mumble_tcp::fancy_account_settings_update::Action;

    let value = update.value.clone().unwrap_or_default();
    let action = Action::try_from(update.action).ok()?;
    let body = match action {
        Action::Query => Body::AccountQuery(fancy::domain::AccountQuery {}),
        _ => {
            let (kind, totp) = match action {
                // Handled above; listed so a new variant fails to compile here
                // rather than silently becoming a password change.
                Action::Query => return None,
                Action::RenameDevice => (Kind::RenameDevice, String::new()),
                Action::RemoveDevice => (Kind::RemoveDevice, String::new()),
                Action::AddDevice => (Kind::AddDevice, String::new()),
                Action::SetPassword => (Kind::SetPassword, String::new()),
                Action::ClearPassword => (Kind::ClearPassword, String::new()),
                Action::Rename => (Kind::Rename, String::new()),
                Action::SetEmail => (Kind::SetEmail, String::new()),
                Action::Unregister => (Kind::Unregister, String::new()),
                // No code yet: this is the half that asks for the secret.
                Action::TotpBegin => (Kind::EnableTotp, String::new()),
                // The same verb, now carrying the proof.
                Action::TotpVerify => (Kind::EnableTotp, value.clone()),
                Action::TotpDisable => (Kind::DisableTotp, value.clone()),
            };
            Body::Action(fancy::domain::AccountAction {
                kind: kind as i32,
                current_password: update.current_password.clone().unwrap_or_default(),
                // The TOTP verbs carry their argument in `totp`, not in
                // `value`; sending it in both would have the server read a code
                // as a new password.
                value: if totp.is_empty() {
                    value
                } else {
                    String::new()
                },
                totp,
                device_id: update.device_id.clone().unwrap_or_default(),
                device_secret: update.device_secret.clone().unwrap_or_default(),
            })
        }
    };
    Some(fancy::domain::UserdataEnvelope { body: Some(body) }.encode_to_vec())
}

/// The epoch-0 action an ack belongs to.
///
/// The inverse of the mapping above, and lossy in exactly one place: the canon
/// answers both halves of an enrolment with `ENABLE_TOTP`. A secret comes back
/// only from the first half, so its presence is what tells them apart - the
/// same signal the client's own store already keys the enrolment on.
fn account_ack_action(ack: &fancy::domain::AccountAck) -> u32 {
    use fancy::domain::account_action::Kind;
    use mumble_tcp::fancy_account_settings_update::Action;

    let action = match Kind::try_from(ack.kind) {
        Ok(Kind::SetPassword) => Action::SetPassword,
        Ok(Kind::ClearPassword) => Action::ClearPassword,
        Ok(Kind::SetEmail) => Action::SetEmail,
        Ok(Kind::Rename) => Action::Rename,
        Ok(Kind::DisableTotp) => Action::TotpDisable,
        Ok(Kind::Unregister) => Action::Unregister,
        Ok(Kind::EnableTotp) if !ack.totp_secret.is_empty() => Action::TotpBegin,
        Ok(Kind::EnableTotp) => Action::TotpVerify,
        Ok(Kind::RenameDevice) => Action::RenameDevice,
        Ok(Kind::RemoveDevice) => Action::RemoveDevice,
        Ok(Kind::AddDevice) => Action::AddDevice,
        // A refusal of something this client did not send - `to_canon` never
        // produces `UNSPECIFIED`. Reported against `QUERY`, the one action that
        // is always in flight when the page is open, so the user sees the
        // server's sentence instead of nothing at all.
        Ok(Kind::Unspecified) | Err(_) => Action::Query,
    };
    action as u32
}

/// One audit query, as the canon envelope that carries it.
///
/// Three different asks arrive as one epoch-0 message, and they are three
/// separate canon bodies: `verify_chain` walks the chain, an empty query on a
/// freshly-opened tab wants the config, and everything else is a search. The
/// split is on the wire rather than in the service because a verify reads every
/// row and a search reads a page; conflating them is how a filter change turns
/// into a full-table scan.
fn audit_query_to_canon(query: &mumble_tcp::FancyAuditQuery) -> Vec<u8> {
    use fancy::feature::audit_envelope::Body;

    let query_id = query.query_id.clone().unwrap_or_default();
    let body = if query.verify_chain.unwrap_or_default() {
        Body::Verify(fancy::feature::Verify { query_id })
    } else {
        Body::Query(fancy::feature::Query {
            query_id,
            since_ms: query.since_ms.unwrap_or_default(),
            until_ms: query.until_ms.unwrap_or_default(),
            // The canon filters on one category; the epoch-0 message offers a
            // list. Taking the first is lossy only when a client sends several,
            // which the tab's filter rail cannot do - it is a single select.
            category: query.categories.first().cloned().unwrap_or_default(),
            target_account: u64::from(query.target_user_id.unwrap_or_default()),
            // These four were dropped here, so the tab's severity, source,
            // channel and search filters asked for the unfiltered log. Actor
            // and SQL stay dropped: the canon has no actor id to match, and no
            // SQL surface; the tab is told so rather than shown everything.
            text: query.text.clone().unwrap_or_default(),
            severity: query.severity.clone().unwrap_or_default(),
            source: query.source.clone().unwrap_or_default(),
            target_channel: query.channel_id,
            page: Some(fancy::wire::Cursor {
                // Keyset pagination by entry id. Epoch 0 numbers entries and
                // the canon names them, so a cursor is the id as text; empty
                // means "from the newest", which is what a first page wants.
                before_id: query
                    .before_id
                    .filter(|id| *id > 0)
                    .map_or_else(String::new, |id| id.to_string()),
                after_id: String::new(),
                limit: query
                    .limit
                    .filter(|limit| *limit > 0)
                    .unwrap_or(AUDIT_DEFAULT_LIMIT)
                    .min(AUDIT_MAX_LIMIT),
            }),
        })
    };

    fancy::feature::AuditEnvelope { body: Some(body) }.encode_to_vec()
}

/// One canon page, as the response the audit tab reads.
fn audit_response(page: &fancy::feature::Page) -> mumble_tcp::FancyAuditResponse {
    let cursor = page.page.clone().unwrap_or_default();
    mumble_tcp::FancyAuditResponse {
        query_id: Some(page.query_id.clone()),
        entries: page.records.iter().map(audit_entry).collect(),
        has_more: Some(cursor.more),
        // The canon pages by entry id as text and epoch 0 by number. Nothing
        // parses this back into an id: `before_id` is round-tripped through
        // `audit_query_to_canon`, so a non-numeric id would come back as 0 and
        // page from the top for ever. Starling's ids are UUIDv7 and do not fit
        // a u64, so the numeric cursor is left unset and the client's
        // `nextBeforeId` stays empty, which is the honest answer: this build
        // pages forward only.
        next_before_id: None,
        ..Default::default()
    }
}

/// One canon record, as the entry the results table renders.
fn audit_entry(record: &fancy::feature::AuditRecord) -> mumble_tcp::AuditEntry {
    mumble_tcp::AuditEntry {
        // Epoch 0 numbers entries; the canon names them. The table keys rows on
        // this only for React, and the id is shown from `detail_json` instead,
        // so a hash of the name is a stable key rather than a lie about order.
        // Leaving it unset made every row id 0: one click selected them all.
        id: Some(audit_row_key(&record.id)),
        ts: Some(record.at_ms),
        // Everything Starling records is server-authoritative; it has no plugin
        // ingest and takes no client claims, so the UI's "reported claim"
        // rendering never applies.
        source: Some("server".to_owned()),
        category: Some(record.category.clone()),
        // The server's, from the category; empty from a server too old to
        // say, which the tab shows as info, as it always did.
        severity: (!record.severity.is_empty()).then(|| record.severity.clone()),
        actor_name: Some(record.actor.clone()),
        target_name: (!record.target_name.is_empty()).then(|| record.target_name.clone()),
        target_user_id: (record.target_account > 0)
            .then(|| u32::try_from(record.target_account).unwrap_or(u32::MAX)),
        channel_id: (record.target_channel > 0).then_some(record.target_channel),
        // The canon's `action` is the verb ("muted", "created"); epoch 0 has no
        // field for it and the tab shows `reason` beside the category, which is
        // where a reader looks for what happened.
        // Marked when the actor did it to themselves: otherwise a user changing
        // channel and a moderator dragging them read the same.
        reason: Some(if record.by_self == Some(true) {
            format!("{} (self)", record.action)
        } else {
            record.action.clone()
        }),
        detail_json: Some(
            serde_json::json!({
                "id": record.id,
                "action": record.action,
                "detail": record.detail,
                "entry_hash": record.entry_hash,
                "has_snapshot": record.has_snapshot,
            })
            .to_string(),
        ),
        entry_hash: Some(record.entry_hash.clone().into_bytes()),
        ..Default::default()
    }
}

/// A stable numeric key for an entry the canon names by UUID.
///
/// FNV-1a, masked to 53 bits so it survives being a JavaScript number.
fn audit_row_key(id: &str) -> u64 {
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    hash & ((1 << 53) - 1)
}

/// The canon config, as the `Setting` rows the config half renders.
///
/// Epoch 0 let the plugin own the schema and sent typed rows for it. The canon
/// has three fields, so these are the three, described here rather than
/// invented in the UI.
fn audit_settings(config: &fancy::feature::Config) -> Vec<mumble_tcp::Setting> {
    vec![
        mumble_tcp::Setting {
            key: Some("audit.enabled".to_owned()),
            r#type: Some("bool".to_owned()),
            group: Some("audit".to_owned()),
            label: Some("Record operator actions".to_owned()),
            value: Some(config.enabled.to_string()),
            help: Some("Whether new entries are added to the chain.".to_owned()),
            options: Vec::new(),
            secret: Some(false),
        },
        mumble_tcp::Setting {
            key: Some("audit.retention_days".to_owned()),
            r#type: Some("int".to_owned()),
            group: Some("audit".to_owned()),
            label: Some("Keep entries for (days)".to_owned()),
            value: Some(config.retention_days.to_string()),
            help: Some(
                "0 keeps everything. Retention is a deletion: the chain does \
                 not re-link across a sweep, so a verify reports a break at the seam."
                    .to_owned(),
            ),
            options: Vec::new(),
            secret: Some(false),
        },
        mumble_tcp::Setting {
            key: Some("audit.categories".to_owned()),
            // A pick from the server's own vocabulary, so nobody has to know
            // the strings to type them.
            r#type: Some("list".to_owned()),
            group: Some("audit".to_owned()),
            label: Some("Recorded categories".to_owned()),
            value: Some(config.categories.join(",")),
            help: Some("What the server records, and what the filter offers.".to_owned()),
            options: config.categories.clone(),
            secret: Some(false),
        },
        mumble_tcp::Setting {
            key: Some("audit.profile_history".to_owned()),
            r#type: Some("int".to_owned()),
            group: Some("audit".to_owned()),
            label: Some("Profile history (per user)".to_owned()),
            value: Some(config.profile_history.to_string()),
            help: Some(
                "Past avatars and comments kept per user, shrunk and compressed. \
                 0 keeps none. Set it in Server settings."
                    .to_owned(),
            ),
            options: Vec::new(),
            secret: Some(false),
        },
    ]
}

/// One canon settings row, as the `Setting` the three admin screens render.
///
/// The schema travels with the value precisely so this is a translation and
/// not a table of keys: a knob Starling grows tomorrow arrives labelled and
/// typed, and renders without a client release.
///
/// `secret` rows arrive with an empty value on purpose - they are write-only -
/// and epoch 0 said that by omitting the field, so an empty one is passed
/// through as absent rather than as a value of "".
fn setting_from_canon(setting: &fancy::domain::Setting) -> mumble_tcp::Setting {
    mumble_tcp::Setting {
        key: Some(setting.key.clone()),
        r#type: Some(setting_kind(setting.kind).to_owned()),
        group: Some(setting.group.clone()),
        label: Some(setting.label.clone()),
        value: (!setting.value.is_empty()).then(|| setting.value.clone()),
        options: setting.options.clone(),
        secret: Some(setting.secret),
        help: (!setting.help.is_empty()).then(|| setting.help.clone()),
    }
}

/// The epoch-0 type string for a canon `Setting.Kind`.
///
/// The names differ where the two vocabularies were invented apart - CHOICE is
/// what epoch 0 called "enum" - and an unknown kind becomes "string", which is
/// the one field every value can be edited in. That fallback is what lets a
/// server declare a kind this client has never heard of without blanking the
/// row.
fn setting_kind(kind: i32) -> &'static str {
    match fancy::domain::setting::Kind::try_from(kind) {
        Ok(fancy::domain::setting::Kind::Text) => "text",
        Ok(fancy::domain::setting::Kind::Bool) => "bool",
        Ok(fancy::domain::setting::Kind::Int) => "int",
        Ok(fancy::domain::setting::Kind::Choice) => "enum",
        Ok(fancy::domain::setting::Kind::Html) => "html",
        Ok(fancy::domain::setting::Kind::String) | Err(_) => "string",
    }
}

/// One pchat message, encoded as a canon envelope.
///
/// Everything the recipient needs to decrypt travels with it. `sender_cert` is
/// deliberately not filled: the server stamps it from the TLS connection, and a
/// value from here would be a claim rather than an identity.
fn pchat_message_to_canon(message: &mumble_tcp::PchatMessage) -> Vec<u8> {
    fancy::pchat::PchatEnvelope {
        body: Some(fancy::pchat::pchat_envelope::Body::Message(
            fancy::pchat::Message {
                message_id: message.message_id.clone().unwrap_or_default(),
                channel: message.channel_id.unwrap_or_default(),
                sender: 0,
                ciphertext: message.envelope.clone().unwrap_or_default(),
                sent_at_ms: message.timestamp.unwrap_or_default(),
                supersedes: message.replaces_id.clone().unwrap_or_default(),
                epoch: message.epoch.unwrap_or_default(),
                sender_cert: Vec::new(),
                epoch_fingerprint: message.epoch_fingerprint.clone().unwrap_or_default(),
                chain_index: message.chain_index.unwrap_or_default(),
                protocol: message.protocol.unwrap_or_default(),
            },
        )),
    }
    .encode_to_vec()
}

/// Decode a canon envelope into the client's own vocabulary.
///
/// `Ok(None)` means "not a service type this build translates", which the
/// caller skips rather than treating as an error - an unreadable member of a
/// service costs nothing to ignore, which is the whole promise of the envelope.
#[allow(
    clippy::too_many_lines,
    reason = "one outer-type arm per translated service, each expanding into one match arm per \
              body variant, mechanically; splitting it adds indirection without reducing what a \
              reader has to check"
)]
pub fn from_canon(type_id: u16, payload: &[u8]) -> Result<Option<ControlMessage>> {
    use fancy::social::social_envelope::Body as Social;

    match type_id {
        SOCIAL => {
            let Ok(envelope) = fancy::social::SocialEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                Some(Social::Typing(typing)) => Some(ControlMessage::FancyTypingIndicator(
                    mumble_tcp::FancyTypingIndicator {
                        actor: session(typing.actor),
                        channel_id: Some(typing.channel),
                    },
                )),
                Some(Social::Reaction(reaction)) => Some(ControlMessage::PchatReactionDeliver(
                    reaction_deliver(&reaction),
                )),
                Some(Social::Receipt(receipt)) => Some(ControlMessage::FancyReadReceiptDeliver(
                    receipt_deliver(&receipt),
                )),
                Some(Social::Poll(poll)) => {
                    Some(ControlMessage::FancyPoll(mumble_tcp::FancyPoll {
                        channel_id: Some(poll.channel),
                        poll_id: Some(poll.poll_id),
                        question: Some(poll.question),
                        options: poll.options,
                        multiple: Some(poll.multiple),
                        creator_session: session(poll.creator),
                        ..Default::default()
                    }))
                }
                Some(Social::Vote(vote)) => {
                    Some(ControlMessage::FancyPollVote(mumble_tcp::FancyPollVote {
                        poll_id: Some(vote.poll_id),
                        selected: vote.options,
                        voter_session: session(vote.voter),
                        // The card this vote belongs to is held per channel,
                        // so a vote that arrives without one is dropped by the
                        // handler and the tally never moves.
                        channel_id: Some(vote.channel),
                        ..Default::default()
                    }))
                }
                // What an older sender or server leaves out reads as before:
                // no id, no end, no pixel width, and a colour with no alpha.
                Some(Social::Stroke(stroke)) => Some(ControlMessage::FancyDrawStroke(
                    mumble_tcp::FancyDrawStroke {
                        channel_id: Some(stroke.channel),
                        sender_session: session(stroke.actor),
                        color: Some(packed_colour(&stroke.colour) | (stroke.alpha.min(0xff) << 24)),
                        width_frac: Some(stroke.width),
                        points: stroke.points,
                        stroke_id: (!stroke.stroke_id.is_empty()).then_some(stroke.stroke_id),
                        is_end: stroke.end.then_some(true),
                        width: (stroke.width_px > 0.0).then_some(stroke.width_px),
                        ..Default::default()
                    },
                )),
                Some(Social::Clear(clear)) => Some(ControlMessage::FancyDrawStroke(
                    mumble_tcp::FancyDrawStroke {
                        channel_id: Some(clear.channel),
                        sender_session: session(clear.actor),
                        is_clear: Some(true),
                        clear_all: Some(clear.all),
                        ..Default::default()
                    },
                )),
                _ => None,
            })
        }
        PUSH => {
            let Ok(envelope) = fancy::feature::PushEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                // The server answers a registration; the client's own message
                // set has no ack type, so the mute set is echoed back as the
                // update it is a confirmation of.
                Some(fancy::feature::push_envelope::Body::Subscribe(subscribe)) => Some(
                    ControlMessage::FancySubscribePush(mumble_tcp::FancySubscribePush {
                        muted_channels: subscribe.muted,
                    }),
                ),
                Some(fancy::feature::push_envelope::Body::LiveSubscribe(subscribe)) => Some(
                    ControlMessage::FancySubscribePush(mumble_tcp::FancySubscribePush {
                        muted_channels: subscribe.muted,
                    }),
                ),
                _ => None,
            })
        }
        LINK_PREVIEW => {
            let Ok(envelope) = fancy::feature::LinkPreviewEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                Some(fancy::feature::link_preview_envelope::Body::Preview(preview)) => Some(
                    ControlMessage::FancyLinkPreviewResponse(preview_response(&preview)),
                ),
                // A refusal becomes an answer with no embeds.
                //
                // `FancyLinkPreviewResponse` has no error field - epoch 0 never
                // modelled one - so the reason stays in the server's log and
                // the client gets the one thing it needs from here: the
                // correlation id, so it stops waiting. Dropped instead, it
                // spins on a preview that is never coming.
                Some(fancy::feature::link_preview_envelope::Body::Error(failed)) => {
                    tracing::debug!(reason = %failed.reason, "link preview refused by the server");
                    Some(ControlMessage::FancyLinkPreviewResponse(
                        mumble_tcp::FancyLinkPreviewResponse {
                            request_id: Some(failed.request_id),
                            embeds: Vec::new(),
                        },
                    ))
                }
                Some(fancy::feature::link_preview_envelope::Body::Request(_)) | None => None,
            })
        }
        SCREENSHARE => {
            let Ok(envelope) = fancy::screenshare::ScreenshareEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                Some(fancy::screenshare::screenshare_envelope::Body::Signal(signal)) => {
                    Some(ControlMessage::WebRtcSignal(mumble_tcp::WebRtcSignal {
                        target_session: Some(signal.target_session),
                        sender_session: Some(signal.sender_session),
                        signal_type: Some(signal.signal_type),
                        payload: Some(signal.payload),
                    }))
                }
                // The share canon's own arms. This client speaks the signal
                // dialect and has no handler for them, and inventing one here
                // would be translating into a vocabulary the app above does not
                // have. `None` leaves them to the codec's unknown-arm path,
                // which is what a message from a newer peer should hit.
                _ => None,
            })
        }
        AUDIT => {
            use fancy::feature::audit_envelope::Body as Audit;

            let Ok(envelope) = fancy::feature::AuditEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                Some(Audit::Page(page)) => {
                    Some(ControlMessage::FancyAuditResponse(audit_response(&page)))
                }
                Some(Audit::VerifyResult(result)) => Some(ControlMessage::FancyAuditResponse(
                    mumble_tcp::FancyAuditResponse {
                        query_id: Some(result.query_id),
                        chain_ok: Some(result.intact),
                        chain_height: Some(result.checked),
                        // Only on a break, and it names where. The card prints
                        // this verbatim, so "entry <id>" is the whole message a
                        // reader gets; an empty string here would render as
                        // "BROKEN: ?".
                        chain_error: (!result.intact)
                            .then(|| format!("chain breaks at entry {}", result.broken_at)),
                        ..Default::default()
                    },
                )),
                Some(Audit::Config(config)) => Some(ControlMessage::FancyAuditConfig(
                    mumble_tcp::FancyAuditConfig {
                        settings: audit_settings(&config),
                        // The canon has no revision; the client uses it only to
                        // drop stale snapshots, and one snapshot per query is
                        // never out of order with itself.
                        revision: Some(0),
                        // Starling has no SQL sandbox, so the editor stays
                        // hidden rather than offering a mode that is refused
                        // on use.
                        advanced_sql_available: Some(false),
                        chain_height: Some(config.chain_height),
                        sql_schema_json: None,
                    },
                )),
                Some(Audit::Snapshot(snapshot)) => {
                    Some(ControlMessage::FancyAuditSnapshot(snapshot))
                }
                // Client->server bodies, and `Event`, which needs a live tail
                // the canon does not model yet.
                _ => None,
            })
        }
        USERDATA => {
            use fancy::domain::userdata_envelope::Body;

            let envelope = fancy::domain::UserdataEnvelope::decode(payload)?;
            Ok(match envelope.body {
                Some(Body::Account(state)) => Some(ControlMessage::FancyAccountSettings(
                    mumble_tcp::FancyAccountSettings {
                        registered: Some(state.registered),
                        user_id: Some(u32::try_from(state.id).unwrap_or(u32::MAX)),
                        name: Some(state.name),
                        email: Some(state.email),
                        has_password: Some(state.has_password),
                        totp_enabled: Some(state.totp_enabled),
                        cert_hash: Some(hex(&state.cert_hash)),
                        cert_matches_session: Some(state.cert_matches_session),
                        devices: state
                            .devices
                            .into_iter()
                            .map(|device| mumble_tcp::FancyAccountDevice {
                                id: Some(device.id),
                                name: Some(device.name),
                                added_at_ms: Some(device.added_at_ms),
                                last_seen_ms: Some(device.last_seen_ms),
                                online: Some(device.online),
                            })
                            .collect(),
                        devices_locked: Some(state.devices_locked),
                        this_device: Some(state.this_device),
                    },
                )),
                Some(Body::Ack(ack)) => Some(ControlMessage::FancyAccountAck(
                    mumble_tcp::FancyAccountAck {
                        action: account_ack_action(&ack),
                        ok: ack.ok,
                        // Epoch 0 promised a machine-readable code and the
                        // canon carries a sentence. Passing the sentence
                        // through is the honest translation: inventing a code
                        // for it would be inventing one the catalogue does not
                        // have, and the panel already falls back to showing
                        // what it was given.
                        error: (!ack.ok && !ack.detail.is_empty()).then(|| ack.detail.clone()),
                        totp_secret: (!ack.totp_secret.is_empty()).then_some(ack.totp_secret),
                        totp_uri: (!ack.totp_uri.is_empty()).then_some(ack.totp_uri),
                    },
                )),
                Some(Body::Record(record)) => Some(ControlMessage::FancyAccountRecord(record)),
                Some(Body::RecordKeys(keys)) => Some(ControlMessage::FancyAccountRecordKeys(keys)),
                // The stored client settings, which this client keeps locally,
                // plus the client->server bodies.
                _ => None,
            })
        }
        ONBOARDING => {
            use fancy::feature::onboarding_envelope::Body;
            let Ok(envelope) = fancy::feature::OnboardingEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                Some(Body::Flow(flow)) => {
                    Some(ControlMessage::FancyOnboardingConfig(onboarding::config(flow)))
                }
                Some(Body::Response(stored)) => Some(
                    ControlMessage::FancyOnboardingResponseDeliver(onboarding::kept(stored)),
                ),
                // The client->server bodies, which a client only sends.
                Some(Body::Query(_) | Body::Update(_)) | None => None,
            })
        }
        SERVER_CONFIG => {
            let envelope = fancy::domain::ServerConfigEnvelope::decode(payload)?;
            Ok(match envelope.body {
                Some(fancy::domain::server_config_envelope::Body::Livery(doc)) => {
                    Some(ControlMessage::FancyServerLivery(doc))
                }
                Some(fancy::domain::server_config_envelope::Body::TicketReply(reply)) => {
                    Some(ControlMessage::FancyOperatorTicketReply(reply))
                }
                Some(fancy::domain::server_config_envelope::Body::Values(values)) => Some(
                    ControlMessage::FancyServerSettings(mumble_tcp::FancyServerSettings {
                        settings: values.settings.iter().map(setting_from_canon).collect(),
                        revision: Some(values.version),
                    }),
                ),
                // The client->server bodies, which a client only sends.
                _ => None,
            })
        }
        TEXT => {
            use fancy::feature::text_envelope::Body as Text;

            let Ok(envelope) = fancy::feature::TextEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                Some(Text::List(list)) => Some(ControlMessage::FancyScheduledMessageListResponse(
                    mumble_tcp::FancyScheduledMessageListResponse {
                        messages: list.messages.iter().map(scheduled_deliver).collect(),
                    },
                )),
                Some(Text::Ack(ack)) => Some(ControlMessage::FancyScheduledMessageAck(
                    mumble_tcp::FancyScheduledMessageAck {
                        // Empty on a refusal that never stored anything, and an
                        // id that never existed is one the client must not see.
                        schedule_id: (!ack.schedule_id.is_empty()).then_some(ack.schedule_id),
                        status: Some(ack.status),
                        reason: (!ack.reason.is_empty()).then_some(ack.reason),
                    },
                )),
                // The chat surface itself still speaks upstream `TextMessage`
                // on this client; `Schedule`, `Query` and `Cancel` are
                // client->server bodies.
                _ => None,
            })
        }
        PCHAT => {
            let Ok(envelope) = fancy::pchat::PchatEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                Some(fancy::pchat::pchat_envelope::Body::Message(message)) => {
                    Some(ControlMessage::PchatMessageDeliver(pchat_deliver(&message)))
                }
                Some(fancy::pchat::pchat_envelope::Body::FetchResponse(response)) => Some(
                    ControlMessage::PchatFetchResponse(mumble_tcp::PchatFetchResponse {
                        channel_id: Some(response.channel),
                        messages: response.messages.iter().map(pchat_stored).collect(),
                        has_more: response.page.as_ref().map(|page| page.more),
                        total_stored: Some(
                            u32::try_from(response.total_stored).unwrap_or(u32::MAX),
                        ),
                    }),
                ),
                // A page the server would not serve. Without this arm the
                // refusal decoded as nothing, and a reader scrolling back saw
                // exactly what the end of the archive looks like.
                Some(fancy::pchat::pchat_envelope::Body::FetchRefused(refused)) => {
                    Some(ControlMessage::PchatFetchRefused(refused))
                }
                // The key ladder, relayed to us by a peer. The inverse of the
                // arms in `to_canon`, and lossless in the same way: what
                // arrives here is what the peer's key manager will verify.
                Some(fancy::pchat::pchat_envelope::Body::KeyAnnounce(announce)) => Some(
                    ControlMessage::PchatKeyAnnounce(mumble_tcp::PchatKeyAnnounce {
                        algorithm_version: Some(announce.algorithm_version),
                        identity_public: Some(announce.public_key.clone()),
                        signing_public: Some(announce.signing_public.clone()),
                        cert_hash: Some(hex(&announce.holder_cert)),
                        timestamp: Some(announce.announced_at_ms),
                        signature: Some(announce.signature.clone()),
                        tls_signature: Some(announce.tls_signature.clone()),
                        channel_id: Some(announce.channel),
                    }),
                ),
                Some(fancy::pchat::pchat_envelope::Body::KeyRequest(request)) => Some(
                    ControlMessage::PchatKeyRequest(mumble_tcp::PchatKeyRequest {
                        channel_id: Some(request.channel),
                        protocol: Some(request.protocol),
                        requester_hash: Some(hex(&request.requester_cert)),
                        requester_public: Some(request.requester_key.clone()),
                        request_id: Some(request.request_id.clone()),
                        timestamp: Some(request.requested_at_ms),
                        relay_cap: Some(request.relay_cap),
                    }),
                ),
                Some(fancy::pchat::pchat_envelope::Body::KeyDeliver(deliver)) => Some(
                    ControlMessage::PchatKeyExchange(mumble_tcp::PchatKeyExchange {
                        channel_id: Some(deliver.channel),
                        protocol: Some(deliver.protocol),
                        epoch: Some(deliver.epoch),
                        encrypted_key: Some(deliver.sealed_key.clone()),
                        sender_hash: Some(hex(&deliver.sender_cert)),
                        recipient_hash: Some(hex(&deliver.recipient_cert)),
                        // The canon has no "absent": what the sender left out
                        // arrives empty, and has to be absent again here. An
                        // empty countersignature read as one that is present
                        // is checked, names no signer, and refuses the whole
                        // exchange - so no shared key was ever accepted.
                        request_id: (!deliver.request_id.is_empty())
                            .then(|| deliver.request_id.clone()),
                        timestamp: Some(deliver.delivered_at_ms),
                        algorithm_version: Some(deliver.algorithm_version),
                        signature: Some(deliver.signature.clone()),
                        parent_fingerprint: (!deliver.parent_fingerprint.is_empty())
                            .then(|| deliver.parent_fingerprint.clone()),
                        epoch_fingerprint: Some(deliver.epoch_fingerprint.clone()),
                        countersignature: (!deliver.countersignature.is_empty())
                            .then(|| deliver.countersignature.clone()),
                        countersigner_hash: (!deliver.countersigner_cert.is_empty())
                            .then(|| hex(&deliver.countersigner_cert)),
                    }),
                ),
                // One report per holder, which is the shape this client's
                // handler folds in; the canon carries the set a server would
                // have aggregated, so a multi-holder report becomes the first
                // entry and the rest arrive as their own reports.
                Some(fancy::pchat::pchat_envelope::Body::HolderReport(report)) => Some(
                    ControlMessage::PchatKeyHolderReport(mumble_tcp::PchatKeyHolderReport {
                        channel_id: Some(report.channel),
                        cert_hash: report.holder_certs.first().map(|cert| hex(cert)),
                        takeover_mode: Some(report.takeover_mode),
                    }),
                ),
                Some(fancy::pchat::pchat_envelope::Body::HolderQuery(query)) => Some(
                    ControlMessage::PchatKeyHoldersQuery(mumble_tcp::PchatKeyHoldersQuery {
                        channel_id: Some(query.channel),
                    }),
                ),
                // Who pinned it and when are the server's to write. A server
                // too old to write them leaves them empty, and they come
                // through absent: the handler resolves a name from the hash and
                // shows nothing when there is none, which beats attributing
                // the pin to whoever wrote the message.
                Some(fancy::pchat::pchat_envelope::Body::Pin(pin)) => Some(
                    ControlMessage::PchatPinDeliver(mumble_tcp::PchatPinDeliver {
                        channel_id: Some(pin.channel),
                        message_id: Some(pin.message_id),
                        unpin: Some(pin.unpin),
                        pinner_hash: (!pin.pinner_cert.is_empty()).then(|| hex(&pin.pinner_cert)),
                        pinner_name: (!pin.pinner_name.is_empty()).then_some(pin.pinner_name),
                        timestamp: (pin.pinned_at_ms != 0).then_some(pin.pinned_at_ms),
                    }),
                ),
                // `pins` says who and when; a server too old to send it sends
                // only the pinned messages, which say which message and no more.
                Some(fancy::pchat::pchat_envelope::Body::PinList(list)) => Some(
                    ControlMessage::PchatPinFetchResponse(mumble_tcp::PchatPinFetchResponse {
                        channel_id: Some(list.channel),
                        pins: if list.pins.is_empty() {
                            list.pinned
                                .into_iter()
                                .map(
                                    |message| mumble_tcp::pchat_pin_fetch_response::PinnedMessage {
                                        message_id: Some(message.message_id),
                                        ..Default::default()
                                    },
                                )
                                .collect()
                        } else {
                            list.pins
                                .into_iter()
                                .map(|pin| mumble_tcp::pchat_pin_fetch_response::PinnedMessage {
                                    message_id: Some(pin.message_id),
                                    pinner_hash: (!pin.pinner_cert.is_empty())
                                        .then(|| hex(&pin.pinner_cert)),
                                    pinner_name: (!pin.pinner_name.is_empty())
                                        .then_some(pin.pinner_name),
                                    timestamp: (pin.pinned_at_ms != 0).then_some(pin.pinned_at_ms),
                                })
                                .collect()
                        },
                    }),
                ),
                // Relayed once the rows are gone, to the deleter as well: their
                // own delete coming back is what confirms it.
                Some(fancy::pchat::pchat_envelope::Body::Delete(delete)) => Some(
                    ControlMessage::PchatDeleteMessages(mumble_tcp::PchatDeleteMessages {
                        channel_id: Some(delete.channel),
                        message_ids: delete.message_ids,
                        ..Default::default()
                    }),
                ),
                _ => None,
            })
        }
        INVITES => {
            let Ok(envelope) = fancy::invites::InvitesEnvelope::decode(payload) else {
                return Ok(None);
            };
            // Only the answer arms. A request arm from a server is confused or
            // newer than this client, and nothing here answers one.
            use fancy::invites::invites_envelope::Body;
            Ok(match envelope.body {
                Some(
                    Body::Support(_)
                    | Body::Created(_)
                    | Body::List(_)
                    | Body::Revoked(_)
                    | Body::Refused(_),
                ) => Some(ControlMessage::FancyInvites(envelope)),
                Some(
                    Body::SupportQuery(_) | Body::Create(_) | Body::ListQuery(_) | Body::Revoke(_),
                )
                | None => None,
            })
        }
        GIFS => {
            let Ok(envelope) = fancy::media::GifsEnvelope::decode(payload) else {
                return Ok(None);
            };
            // A rewrap rather than a translation: the variants carry the canon
            // types, for the reason their docs give.
            Ok(match envelope.body {
                Some(fancy::media::gifs_envelope::Body::Page(page)) => {
                    Some(ControlMessage::FancyGifPage(page))
                }
                Some(fancy::media::gifs_envelope::Body::Refused(refused)) => {
                    Some(ControlMessage::FancyGifRefused(refused))
                }
                Some(fancy::media::gifs_envelope::Body::Support(support)) => {
                    Some(ControlMessage::FancyGifSupport(support))
                }
                // The request arms. A server sending one is either confused or
                // newer than this client; either way nothing here handles it.
                Some(
                    fancy::media::gifs_envelope::Body::Query(_)
                    | fancy::media::gifs_envelope::Body::SupportQuery(_),
                )
                | None => None,
            })
        }
        FILES => {
            use fancy::files::files_envelope::Body as Files;

            let Ok(envelope) = fancy::files::FilesEnvelope::decode(payload) else {
                return Ok(None);
            };
            // Every server-sent body has a variant of its own, so this is a
            // rewrap rather than a translation - see the variants' docs for why
            // they carry the canon type instead of an epoch-0 twin.
            Ok(match envelope.body {
                Some(Files::Grant(grant)) => Some(ControlMessage::FancyFileGrant(grant)),
                Some(Files::Share(share)) => Some(ControlMessage::FancyFileShare(share)),
                Some(Files::Listing(listing)) => Some(ControlMessage::FancyFileListing(listing)),
                Some(Files::Refused(refused)) => Some(ControlMessage::FancyFileRefused(refused)),
                Some(Files::Managed(listing)) => Some(ControlMessage::FancyFileManaged(listing)),
                Some(Files::Emotes(emotes)) => Some(ControlMessage::FancyEmotes(emotes)),
                Some(Files::VoiceSupport(support)) => {
                    Some(ControlMessage::FancyVoiceSupport(support))
                }
                // The request arms. A server sending one of those is either
                // confused or newer than this client; either way there is
                // nothing here that handles it, so it takes the unknown path.
                Some(
                    Files::Upload(_)
                    | Files::Download(_)
                    | Files::List(_)
                    | Files::Manage(_)
                    | Files::Forget(_)
                    | Files::EmoteUpload(_)
                    | Files::EmoteForget(_)
                    | Files::EmoteQuery(_)
                    | Files::VoiceQuery(_),
                )
                | None => None,
            })
        }
        PLUGINS => {
            let Ok(envelope) = fancy::feature::PluginsEnvelope::decode(payload) else {
                return Ok(None);
            };
            Ok(match envelope.body {
                // What a plugin sent us. `sender` is the server's word for who
                // sent it rather than the sender's own claim, and the
                // recipient list has already been spent on the delivery, so a
                // relayed message arrives with it empty.
                Some(fancy::feature::plugins_envelope::Body::Opaque(opaque)) => {
                    Some(ControlMessage::PluginMessage(mumble_tcp::PluginMessage {
                        plugin_name: Some(opaque.plugin),
                        plugin_slot: None,
                        payload_type: Some(opaque.payload_type),
                        payload: Some(opaque.payload),
                        target_sessions: opaque.recipients,
                        channel_id: None,
                        sender_session: Some(opaque.sender),
                        sender_name: None,
                    }))
                }
                // The loaded set. A descriptor that says it is not enabled is
                // dropped rather than listed: this client's registry entry has
                // nowhere to put the flag, and the list means the plugins that
                // are loaded.
                Some(fancy::feature::plugins_envelope::Body::Registry(registry)) => {
                    Some(ControlMessage::PluginRegistry(mumble_tcp::PluginRegistry {
                        plugins: registry
                            .plugins
                            .into_iter()
                            .filter(|plugin| plugin.enabled)
                            .map(|plugin| mumble_tcp::PluginRegistryEntry {
                                plugin_name: plugin.name,
                                version: plugin.version,
                                // No slot exists on this wire; the client
                                // routes on the name.
                                plugin_slot: None,
                                info_json: Some(plugin.info_json),
                            })
                            .collect(),
                    }))
                }
                // The query is ours to ask, and administration is an operator
                // action the client plane carries no identity for - so both
                // those arms and its result take the unknown path.
                Some(
                    fancy::feature::plugins_envelope::Body::Query(_)
                    | fancy::feature::plugins_envelope::Body::Admin(_)
                    | fancy::feature::plugins_envelope::Body::AdminResult(_),
                )
                | None => None,
            })
        }
        _ => Ok(None),
    }
}

/// Wrap one files body in the envelope its outer type expects.
fn files_envelope(body: fancy::files::files_envelope::Body) -> Vec<u8> {
    fancy::files::FilesEnvelope { body: Some(body) }.encode_to_vec()
}

/// Wrap one userdata body in the envelope its outer type expects.
fn userdata_envelope(body: Userdata) -> Vec<u8> {
    fancy::domain::UserdataEnvelope { body: Some(body) }.encode_to_vec()
}

/// A canon reaction, as the delivery this client's UI already handles.
fn reaction_deliver(reaction: &fancy::social::Reaction) -> mumble_tcp::PchatReactionDeliver {
    use mumble_tcp::pchat_reaction_deliver::Emoji;
    mumble_tcp::PchatReactionDeliver {
        channel_id: Some(reaction.channel),
        message_id: Some(reaction.message_id.clone()),
        action: Some(i32::from(reaction.remove)),
        // Hex, because that is the form the rest of this client keys identity
        // on (`peer_keys`, channel originators, the reaction store's reactor
        // set). Absent rather than empty for a peer with no certificate, so
        // "unknown reactor" stays distinguishable from "reactor with an empty
        // hash", which every such peer would otherwise share.
        sender_hash: (!reaction.actor_cert.is_empty()).then(|| hex(&reaction.actor_cert)),
        sender_name: None,
        timestamp: None,
        emoji: reaction.emoji.as_ref().and_then(|emoji| {
            Some(match emoji.kind.as_ref()? {
                fancy::wire::emoji::Kind::Unicode(grapheme) => {
                    Emoji::UnicodeEmoji(mumble_tcp::UnicodeEmoji {
                        grapheme: Some(grapheme.clone()),
                    })
                }
                fancy::wire::emoji::Kind::Shortcode(code) => {
                    Emoji::ServerEmoji(mumble_tcp::ServerEmoji {
                        shortcode: Some(code.clone().into_bytes()),
                    })
                }
            })
        }),
    }
}

/// A canon pchat message, as the delivery this client's store already handles.
fn pchat_deliver(message: &fancy::pchat::Message) -> mumble_tcp::PchatMessageDeliver {
    mumble_tcp::PchatMessageDeliver {
        message_id: Some(message.message_id.clone()),
        channel_id: Some(message.channel),
        timestamp: Some(message.sent_at_ms),
        // The durable identity, hex-encoded because that is the form the
        // client's key ladder keys on (`peer_keys`, channel originators).
        sender_hash: Some(hex(&message.sender_cert)),
        protocol: Some(message.protocol),
        envelope: Some(message.ciphertext.clone()),
        replaces_id: Some(message.supersedes.clone()),
    }
}

/// A canon read receipt, as the delivery this client's store already handles.
///
/// The epoch-0 shape is a server-aggregated list of read states; the canon
/// relays one reader's watermark at a time, so the list has one entry and the
/// receiving store merges it per reader.
fn receipt_deliver(receipt: &fancy::social::ReadReceipt) -> mumble_tcp::FancyReadReceiptDeliver {
    mumble_tcp::FancyReadReceiptDeliver {
        channel_id: Some(receipt.channel),
        read_states: vec![mumble_tcp::fancy_read_receipt_deliver::ReadState {
            // Hex for the same reason as a reaction's; absent rather than
            // empty for a peer with no certificate, so the handler can filter
            // it instead of collapsing every such peer into one reader.
            cert_hash: (!receipt.actor_cert.is_empty()).then(|| hex(&receipt.actor_cert)),
            name: None,
            last_read_message_id: Some(receipt.message_id.clone()),
            timestamp: Some(receipt.at_ms),
        }],
        query_message_id: None,
    }
}

/// A canon archive message, as the stored shape a fetch response lists.
///
/// The same translation as [`pchat_deliver`], into `PchatMessage` rather than
/// the deliver, because that is what `PchatFetchResponse` carries and what the
/// fetch-response handler decrypts - including the decryption context
/// (`epoch`, `chain_index`, `epoch_fingerprint`) the live deliver keeps inside
/// its envelope.
fn pchat_stored(message: &fancy::pchat::Message) -> mumble_tcp::PchatMessage {
    mumble_tcp::PchatMessage {
        message_id: Some(message.message_id.clone()),
        channel_id: Some(message.channel),
        timestamp: Some(message.sent_at_ms),
        sender_hash: Some(hex(&message.sender_cert)),
        protocol: Some(message.protocol),
        envelope: Some(message.ciphertext.clone()),
        epoch: Some(message.epoch),
        chain_index: Some(message.chain_index),
        epoch_fingerprint: Some(message.epoch_fingerprint.clone()),
        replaces_id: Some(message.supersedes.clone()),
    }
}

/// One scheduled message, as the text-service envelope that carries it.
fn schedule_to_canon(request: &mumble_tcp::FancyScheduledMessage) -> Vec<u8> {
    let envelope = fancy::feature::TextEnvelope {
        body: Some(fancy::feature::text_envelope::Body::Schedule(
            fancy::feature::Scheduled {
                // The id and every identity/time field are the server's to
                // write; what the client happens to know is carried anyway,
                // because a translation that drops what it could have kept is
                // one nobody can reason about.
                schedule_id: request.schedule_id.clone().unwrap_or_default(),
                channels: request.channel_id.clone(),
                trees: request.tree_id.clone(),
                body: request.message.clone().unwrap_or_default(),
                deliver_at_ms: request.deliver_at.unwrap_or_default(),
                creator: request.creator_session.unwrap_or_default(),
                // Bytes on the canon, a hex string on epoch 0. The server
                // stamps it from the connection either way, so nothing is
                // lost by not guessing at a decode.
                creator_cert: Vec::new(),
                creator_name: request.creator_name.clone().unwrap_or_default(),
                created_at_ms: request.created_at.unwrap_or_default(),
                status: request.status.unwrap_or_default(),
            },
        )),
    };
    envelope.encode_to_vec()
}

/// One canon scheduled message, as the row the client's panel renders.
fn scheduled_deliver(message: &fancy::feature::Scheduled) -> mumble_tcp::FancyScheduledMessage {
    mumble_tcp::FancyScheduledMessage {
        schedule_id: Some(message.schedule_id.clone()),
        channel_id: message.channels.clone(),
        tree_id: message.trees.clone(),
        message: Some(message.body.clone()),
        deliver_at: Some(message.deliver_at_ms),
        creator_session: session(message.creator),
        creator_hash: (!message.creator_cert.is_empty()).then(|| hex(&message.creator_cert)),
        creator_name: (!message.creator_name.is_empty()).then(|| message.creator_name.clone()),
        created_at: Some(message.created_at_ms),
        status: Some(message.status),
    }
}

/// The client's emoji, as the canon's.
fn emoji_to_canon(emoji: Option<&mumble_tcp::pchat_reaction::Emoji>) -> Option<fancy::wire::Emoji> {
    use mumble_tcp::pchat_reaction::Emoji;
    let kind = match emoji? {
        Emoji::UnicodeEmoji(unicode) => {
            fancy::wire::emoji::Kind::Unicode(unicode.grapheme.clone().unwrap_or_default())
        }
        // Epoch 0 carried a shortcode as bytes; the canon says what it always
        // was, which is text.
        Emoji::ServerEmoji(server) => fancy::wire::emoji::Kind::Shortcode(
            String::from_utf8(server.shortcode.clone().unwrap_or_default()).unwrap_or_default(),
        ),
    };
    Some(fancy::wire::Emoji { kind: Some(kind) })
}

/// One canon `Preview` as the client's own response message.
///
/// The canon carries what a server can honestly extract from a page, and since
/// the crawler learned to classify one that is more than it was: what kind of
/// thing the link is, who made it, how long it plays, what it costs, and the
/// labelled facts the page published about itself. All of those have a home in
/// the epoch-0 `Embed` already, so this is a mapping rather than an extension -
/// the shape a client renders has not moved.
///
/// The one field with no epoch-0 home is the price, which arrives as `fields`
/// rows named `price.amount`, `price.currency`, `price.was` and
/// `price.availability`. The Tauri bridge reads those back into a typed price
/// and keeps them out of the fact list it hands the UI; the names are the
/// contract between the two, and they are spelled out in both places.
///
/// The image travels as `Media::preview_data` and **`Media::url` stays unset**,
/// which is the whole point of the field: the bytes are what the server
/// fetched, so the picture draws from a `data:` URL and no viewer ever contacts
/// the origin. Filling in the remote URL as well would hand that host one
/// request per member of the channel, which is the network probe server-side
/// previews exist to prevent.
///
/// `image_key` is still not mapped: it names a *full-resolution* object in the
/// files service, and nothing stores one yet (`PROTOCOL-MIGRATION.md` M2b).
fn preview_response(preview: &fancy::feature::Preview) -> mumble_tcp::FancyLinkPreviewResponse {
    let author = (!preview.author.is_empty()).then(|| {
        mumble_tcp::fancy_link_preview_response::embed::Author {
            name: Some(preview.author.clone()),
            url: None,
        }
    });
    mumble_tcp::FancyLinkPreviewResponse {
        request_id: Some(preview.request_id.clone()),
        embeds: vec![mumble_tcp::fancy_link_preview_response::Embed {
            url: Some(preview.url.clone()),
            title: Some(preview.title.clone()),
            description: Some(preview.description.clone()),
            site_name: Some(preview.site.clone()),
            r#type: Some(preview_kind(preview.kind).to_owned()),
            image: preview_image(preview),
            favicon: preview_icon(preview),
            author,
            media_duration: (preview.duration_seconds > 0).then(|| clock(preview.duration_seconds)),
            published_time: (!preview.published_at.is_empty())
                .then(|| preview.published_at.clone()),
            // The word travels as a field row (see `preview_fields`) and the
            // flag is derived from it here, because "is this safe to draw in
            // a channel" is a decision every client makes the same way and
            // none of them should have to know which vocabulary the page
            // happened to use.
            nsfw: (!preview.content_rating.is_empty()).then(|| is_adult(&preview.content_rating)),
            fields: preview_fields(preview),
            ..Default::default()
        }],
    }
}

/// The canon kind as the word the epoch-0 `Embed.type` carries.
///
/// A word rather than a number because that is what the field has always held,
/// and because a renderer switching on "video" reads as what it is. An
/// unrecognised kind - a server newer than this client - is "link", which is
/// the generic card and was the only card before any of this.
fn preview_kind(kind: i32) -> &'static str {
    match fancy::feature::preview::Kind::try_from(kind) {
        Ok(fancy::feature::preview::Kind::Article) => "article",
        Ok(fancy::feature::preview::Kind::Video) => "video",
        Ok(fancy::feature::preview::Kind::Image) => "image",
        Ok(fancy::feature::preview::Kind::Audio) => "audio",
        Ok(fancy::feature::preview::Kind::Product) => "product",
        Ok(fancy::feature::preview::Kind::Forum) => "forum",
        Ok(fancy::feature::preview::Kind::Profile) => "profile",
        Ok(fancy::feature::preview::Kind::Page) | Err(_) => "link",
    }
}

/// Whether a page's own content rating means "not in front of everybody".
///
/// The vocabularies disagree and none maps onto another - image boards write
/// "explicit" and "questionable", `OpenGraph` writes "18+", the old
/// `<meta name="rating">` convention writes "adult" or "mature" - so this
/// recognises the words rather than pretending there is a scale. Anything
/// unrecognised is not adult: a picture hidden because nobody could read its
/// rating is a card that failed for a reason the reader cannot see.
fn is_adult(rating: &str) -> bool {
    let rating = rating.to_ascii_lowercase();
    [
        "adult",
        "explicit",
        "mature",
        "restricted",
        "r18",
        "18+",
        "nsfw",
        "questionable",
    ]
    .iter()
    .any(|word| rating.contains(word))
}

/// Seconds as the clock a reader recognises: `3614` is "1:00:14".
///
/// Minutes and seconds are always two digits and the hour is only there when
/// there is one, which is how every player in the world writes a playing time.
fn clock(seconds: u32) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, (seconds / 60) % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The price and the page's own labelled facts, as `Embed` field rows.
///
/// Two kinds of row in one list, told apart by their names: the four
/// `price.*` rows are the bridge for a field epoch-0 never had, and everything
/// else is a fact the page published, named by the crawler's reading of its
/// label where it recognised one and by the label itself where it did not.
/// `inline` marks the second kind, which is the sort a client draws in a row.
fn preview_fields(
    preview: &fancy::feature::Preview,
) -> Vec<mumble_tcp::fancy_link_preview_response::embed::Field> {
    let row = |name: &str, value: &str, inline: bool| {
        mumble_tcp::fancy_link_preview_response::embed::Field {
            name: Some(name.to_owned()),
            value: Some(value.to_owned()),
            inline: Some(inline),
        }
    };
    let mut fields = Vec::new();
    // The rating as the page wrote it, beside the flag derived from it: the
    // flag decides whether to hide the picture, and the word is what a reader
    // is shown when they ask why.
    if !preview.content_rating.is_empty() {
        fields.push(row("content.rating", &preview.content_rating, false));
    }
    if let Some(price) = preview.price.as_ref() {
        fields.push(row("price.amount", &price.amount, false));
        if !price.currency.is_empty() {
            fields.push(row("price.currency", &price.currency, false));
        }
        if !price.was.is_empty() {
            fields.push(row("price.was", &price.was, false));
        }
        if !price.availability.is_empty() {
            fields.push(row("price.availability", &price.availability, false));
        }
    }
    for fact in &preview.facts {
        // The key where the crawler recognised the label, the label itself
        // where it did not: a client draws a shape for the handful it knows
        // and prints the rest as the page wrote them.
        let name = if fact.key.is_empty() {
            &fact.label
        } else {
            &fact.key
        };
        fields.push(row(name, &fact.value, true));
    }
    fields
}

/// The fetched thumbnail as canon media, or `None` when there is none.
///
/// Empty bytes and an unset image are the same thing to a reader - a card with
/// no picture - so a `Media` with nothing in it is never constructed: a client
/// that checks the field rather than its contents would otherwise draw a broken
/// image for every page that offered none.
fn preview_image(
    preview: &fancy::feature::Preview,
) -> Option<mumble_tcp::fancy_link_preview_response::embed::Media> {
    if preview.image.is_empty() {
        return None;
    }
    let dimension = |value: u32| i32::try_from(value).ok().filter(|size| *size > 0);
    Some(mumble_tcp::fancy_link_preview_response::embed::Media {
        preview_data: Some(preview.image.clone()),
        preview_mime: Some(preview.image_mime.clone()),
        preview_width: dimension(preview.image_width),
        preview_height: dimension(preview.image_height),
        // `width`/`height` are the *original's*, which is what those fields
        // have always meant, and the preview pair beside them is the bytes
        // that travelled. The difference is the whole reason a client can lay
        // a 360-wide thumbnail out differently from a 3000-wide photograph
        // shrunk into the same box - after the shrink it is not visible in
        // the picture any more. A server that did not say falls back to the
        // thumbnail's size, which is what this field held before.
        width: dimension(preview.source_width).or_else(|| dimension(preview.image_width)),
        height: dimension(preview.source_height).or_else(|| dimension(preview.image_height)),
        original_size: None,
        url: None,
    })
}

/// The site's own icon as canon media, or `None` where there is none.
///
/// The bytes and never a URL, for the reason [`preview_image`] carries the
/// picture that way: a favicon fetched by each viewer is one request per
/// reader to a host that then knows who is in the channel.
fn preview_icon(
    preview: &fancy::feature::Preview,
) -> Option<mumble_tcp::fancy_link_preview_response::embed::Media> {
    if preview.icon.is_empty() {
        return None;
    }
    Some(mumble_tcp::fancy_link_preview_response::embed::Media {
        preview_data: Some(preview.icon.clone()),
        preview_mime: Some(preview.icon_mime.clone()),
        // Square by nature and tiny by design; the size it is drawn at is the
        // card's business, so no dimensions are claimed for it.
        preview_width: None,
        preview_height: None,
        width: None,
        height: None,
        original_size: None,
        url: None,
    })
}

/// `0xRRGGBB` as the CSS the canon asks for.
fn css_colour(packed: u32) -> String {
    format!("#{:06x}", packed & 0x00ff_ffff)
}

/// The inverse of [`css_colour`], for a stroke arriving from the canon.
///
/// Anything unparseable becomes black rather than an error: a stroke is a
/// drawing, and refusing to render one because its colour was malformed loses
/// the shape as well as the colour.
fn packed_colour(css: &str) -> u32 {
    u32::from_str_radix(css.trim_start_matches('#'), 16).unwrap_or_default() & 0x00ff_ffff
}

/// The whole mute set, replaced rather than added to.
///
/// Both of this client's messages carry the complete list, which is what lets a
/// user say "I have un-muted that one" - an incremental API could not express
/// a removal.
fn subscribe(muted: &[u32]) -> Vec<u8> {
    fancy::feature::PushEnvelope {
        body: Some(fancy::feature::push_envelope::Body::Subscribe(
            fancy::feature::Subscribe {
                muted: muted.to_vec(),
            },
        )),
    }
    .encode_to_vec()
}

/// The same list, asking for live delivery to *this session* rather than for
/// quiet on this device.
///
/// The client sends both after a sync and both when the user changes a mute,
/// carrying the same set; they are separate bodies because they are separate
/// questions, and the server answers them in different places.
fn live_subscribe(muted: &[u32]) -> Vec<u8> {
    fancy::feature::PushEnvelope {
        body: Some(fancy::feature::push_envelope::Body::LiveSubscribe(
            fancy::feature::LiveSubscribe {
                muted: muted.to_vec(),
            },
        )),
    }
    .encode_to_vec()
}

/// A session id, or `None` when the canon left it unset.
///
/// proto3 cannot tell an unset `uint32` from a zero, and this client's messages
/// can - so the zero has to be interpreted rather than passed through. Session 0
/// is not a real session, which is what makes the interpretation safe: nothing
/// is ever legitimately attributed to it.
fn session(id: u32) -> Option<u32> {
    (id != 0).then_some(id)
}

/// Lower-case hex, the form cert hashes are compared in throughout the client.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The inverse of [`hex`], for a certificate hash on its way to the canon.
///
/// Lenient by borrowing `fancy_utils`: a malformed hash yields short bytes
/// rather than an error, and the far end refuses it on the signature it fails
/// to verify - a better failure than a frame this client declines to send for
/// a reason the user cannot see.
fn unhex(value: &str) -> Vec<u8> {
    fancy_utils::hex::hex_to_bytes(value)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "unwrap is acceptable in test code")]
    use super::*;

    /// One live-doc invite, as the plugin mints it: JSON this layer never
    /// reads and must not touch.
    const INVITE: &[u8] = br#"{"channelId":4,"slug":"notes","wsUrl":"wss://x/y"}"#;

    #[test]
    fn a_livery_document_comes_back_off_the_wire() {
        // Without this arm the client sends and receives nothing, silently, and
        // the symptom is a feature that looks implemented and does nothing.
        let payload = fancy::domain::ServerConfigEnvelope {
            body: Some(fancy::domain::server_config_envelope::Body::Livery(
                fancy::domain::LiveryDoc {
                    version: 3,
                    digest: vec![1, 2, 3, 4, 5, 6, 7, 8],
                    tagline: "cozy corner".to_owned(),
                    ..Default::default()
                },
            )),
        }
        .encode_to_vec();

        match from_canon(SERVER_CONFIG, &payload).expect("decodes") {
            Some(ControlMessage::FancyServerLivery(doc)) => {
                assert_eq!(doc.tagline, "cozy corner");
                assert_eq!(doc.version, 3);
                assert_eq!(doc.digest.len(), 8);
            }
            other => panic!("not a livery: {other:?}"),
        }
    }

    #[test]
    fn the_settings_half_of_1013_arrives_as_a_snapshot_the_admin_screen_renders() {
        // Until this translation existed the answer was decoded and thrown
        // away, so the three admin screens reported "this server may not
        // support runtime settings" to admins of a server that does.
        let payload = fancy::domain::ServerConfigEnvelope {
            body: Some(fancy::domain::server_config_envelope::Body::Values(
                fancy::domain::ConfigValues {
                    settings: vec![
                        fancy::domain::Setting {
                            key: "welcometext".to_owned(),
                            kind: fancy::domain::setting::Kind::Html as i32,
                            group: "General".to_owned(),
                            label: "Welcome text".to_owned(),
                            value: "<b>hello</b>".to_owned(),
                            help: "Shown once on join.".to_owned(),
                            ..Default::default()
                        },
                        fancy::domain::Setting {
                            key: "registerpassword".to_owned(),
                            kind: fancy::domain::setting::Kind::String as i32,
                            secret: true,
                            ..Default::default()
                        },
                    ],
                    version: 7,
                },
            )),
        }
        .encode_to_vec();

        let Some(ControlMessage::FancyServerSettings(snapshot)) =
            from_canon(SERVER_CONFIG, &payload).expect("decodes")
        else {
            panic!("the settings answer must reach the settings screen");
        };
        assert_eq!(snapshot.revision, Some(7));

        let welcome = &snapshot.settings[0];
        // HTML is the kind the client had no name for until the proto caught
        // up; without it the welcome text renders as raw tags.
        assert_eq!(welcome.r#type.as_deref(), Some("html"));
        assert_eq!(welcome.group.as_deref(), Some("General"));
        assert_eq!(welcome.value.as_deref(), Some("<b>hello</b>"));
        assert_eq!(welcome.help.as_deref(), Some("Shown once on join."));

        // A withheld secret is absent rather than "", which is what tells the
        // screen "password withheld" from "no password set".
        let secret = &snapshot.settings[1];
        assert_eq!(secret.secret, Some(true));
        assert_eq!(secret.value, None);
        assert_eq!(secret.help, None);
    }

    #[test]
    fn a_settings_kind_this_client_has_never_heard_of_stays_editable() {
        // The schema travels with the value so Starling can grow a knob without
        // a client release; an unknown kind must fall back to a field that can
        // still edit it rather than blanking the row.
        assert_eq!(setting_kind(4), "enum");
        assert_eq!(setting_kind(99), "string");
    }

    #[test]
    fn a_settings_write_names_only_what_it_changes() {
        // Epoch 0 sent whole schema rows back; the canon takes key/value pairs,
        // and a keyless row would otherwise be written as the setting "".
        let (outer, payload) = to_canon(&ControlMessage::FancyServerSettingsUpdate(
            mumble_tcp::FancyServerSettingsUpdate {
                settings: vec![
                    mumble_tcp::Setting {
                        key: Some("welcometext".to_owned()),
                        value: Some("hi".to_owned()),
                        ..Default::default()
                    },
                    mumble_tcp::Setting {
                        key: Some("users".to_owned()),
                        value: None,
                        ..Default::default()
                    },
                    mumble_tcp::Setting::default(),
                ],
            },
        ))
        .expect("settings have a canon home");
        assert_eq!(outer, SERVER_CONFIG);

        let body = fancy::domain::ServerConfigEnvelope::decode(payload.as_slice())
            .expect("our own envelope")
            .body
            .expect("a body");
        let fancy::domain::server_config_envelope::Body::Update(update) = body else {
            panic!("a save must become a ConfigUpdate");
        };
        assert_eq!(update.values.len(), 2);
        assert_eq!(
            update.values.get("welcometext").map(String::as_str),
            Some("hi")
        );
        // A cleared value is a write of "", not a row to skip.
        assert_eq!(update.values.get("users").map(String::as_str), Some(""));
    }

    #[test]
    fn the_settings_question_names_nothing_and_rides_the_livery_service() {
        let (outer, payload) = to_canon(&ControlMessage::FancyServerSettingsQuery(
            fancy::domain::ConfigQuery {},
        ))
        .expect("the question has a canon home");
        assert_eq!(outer, SERVER_CONFIG);

        let body = fancy::domain::ServerConfigEnvelope::decode(payload.as_slice())
            .expect("our own envelope")
            .body
            .expect("a body");
        assert!(matches!(
            body,
            fancy::domain::server_config_envelope::Body::Query(_)
        ));
    }

    /// The canon body one account action translates to.
    fn account_body(
        action: mumble_tcp::fancy_account_settings_update::Action,
        value: Option<&str>,
        password: Option<&str>,
    ) -> fancy::domain::userdata_envelope::Body {
        let (outer, payload) = to_canon(&ControlMessage::FancyAccountSettingsUpdate(
            mumble_tcp::FancyAccountSettingsUpdate {
                action: action as i32,
                value: value.map(str::to_owned),
                current_password: password.map(str::to_owned),
                device_id: None,
                device_secret: None,
            },
        ))
        .expect("the account surface has a canon form");
        assert_eq!(outer, USERDATA);
        fancy::domain::UserdataEnvelope::decode(payload.as_slice())
            .expect("an envelope")
            .body
            .expect("a body")
    }

    #[test]
    fn asking_about_your_own_account_reaches_the_server() {
        // The whole bug: with no arm for this, `to_canon` answered `None`, the
        // codec dropped a `ServerOnly` message, and the account page waited for
        // an answer to a question that was never asked.
        assert!(matches!(
            account_body(
                mumble_tcp::fancy_account_settings_update::Action::Query,
                None,
                None,
            ),
            fancy::domain::userdata_envelope::Body::AccountQuery(_)
        ));
    }

    #[test]
    fn a_totp_code_travels_as_a_code_and_not_as_a_new_password() {
        // Both halves of an enrolment are one canon verb, told apart by whether
        // a code came with it. Putting the code in `value` as well would have
        // the server read it as the argument of whatever verb it decoded.
        let fancy::domain::userdata_envelope::Body::Action(begin) = account_body(
            mumble_tcp::fancy_account_settings_update::Action::TotpBegin,
            None,
            Some("correct horse"),
        ) else {
            panic!("expected an action");
        };
        assert_eq!(
            begin.kind,
            fancy::domain::account_action::Kind::EnableTotp as i32
        );
        assert!(begin.totp.is_empty(), "the first half carries no code");
        assert_eq!(begin.current_password, "correct horse");

        let fancy::domain::userdata_envelope::Body::Action(verify) = account_body(
            mumble_tcp::fancy_account_settings_update::Action::TotpVerify,
            Some("123456"),
            Some("correct horse"),
        ) else {
            panic!("expected an action");
        };
        assert_eq!(
            verify.kind,
            fancy::domain::account_action::Kind::EnableTotp as i32
        );
        assert_eq!(verify.totp, "123456");
        assert!(verify.value.is_empty(), "a code is not a password");
    }

    #[test]
    fn an_enrolment_ack_is_told_from_its_confirmation_by_the_secret_on_it() {
        // One canon verb answers both halves, and the panel keys its enrolment
        // state on the epoch-0 action, so a confirmation reported as a fresh
        // enrolment would show the user a secret they already scanned.
        let with_secret = fancy::domain::UserdataEnvelope {
            body: Some(fancy::domain::userdata_envelope::Body::Ack(
                fancy::domain::AccountAck {
                    kind: fancy::domain::account_action::Kind::EnableTotp as i32,
                    ok: true,
                    totp_secret: "JBSWY3DP".to_owned(),
                    totp_uri: "otpauth://totp/x:ada?secret=JBSWY3DP".to_owned(),
                    ..Default::default()
                },
            )),
        }
        .encode_to_vec();
        let ControlMessage::FancyAccountAck(begun) = from_canon(USERDATA, &with_secret)
            .expect("decodes")
            .expect("an ack")
        else {
            panic!("expected an ack");
        };
        assert_eq!(
            begun.action,
            mumble_tcp::fancy_account_settings_update::Action::TotpBegin as u32
        );
        assert_eq!(
            begun.totp_uri.as_deref(),
            Some("otpauth://totp/x:ada?secret=JBSWY3DP")
        );

        let confirmed = fancy::domain::UserdataEnvelope {
            body: Some(fancy::domain::userdata_envelope::Body::Ack(
                fancy::domain::AccountAck {
                    kind: fancy::domain::account_action::Kind::EnableTotp as i32,
                    ok: true,
                    ..Default::default()
                },
            )),
        }
        .encode_to_vec();
        let ControlMessage::FancyAccountAck(done) = from_canon(USERDATA, &confirmed)
            .expect("decodes")
            .expect("an ack")
        else {
            panic!("expected an ack");
        };
        assert_eq!(
            done.action,
            mumble_tcp::fancy_account_settings_update::Action::TotpVerify as u32
        );
        assert_eq!(done.totp_secret, None);
    }

    #[test]
    fn the_account_snapshot_arrives_with_its_certificate_in_the_form_the_client_compares() {
        // The canon carries the fingerprint as bytes and every comparison on
        // this side is against lower-case hex.
        let payload = fancy::domain::UserdataEnvelope {
            body: Some(fancy::domain::userdata_envelope::Body::Account(
                fancy::domain::AccountState {
                    registered: true,
                    id: 7,
                    name: "ada".to_owned(),
                    email: "ada@example.org".to_owned(),
                    has_password: true,
                    totp_enabled: false,
                    cert_hash: vec![0xde, 0xad, 0xbe, 0xef],
                    cert_matches_session: true,
                    ..fancy::domain::AccountState::default()
                },
            )),
        }
        .encode_to_vec();
        let ControlMessage::FancyAccountSettings(state) = from_canon(USERDATA, &payload)
            .expect("decodes")
            .expect("a snapshot")
        else {
            panic!("expected a snapshot");
        };
        assert_eq!(state.registered, Some(true));
        assert_eq!(state.user_id, Some(7));
        assert_eq!(state.name.as_deref(), Some("ada"));
        assert_eq!(state.cert_hash.as_deref(), Some("deadbeef"));
        assert_eq!(state.cert_matches_session, Some(true));
    }

    #[test]
    fn a_device_action_names_its_device_on_the_canon_and_is_acked_as_itself() {
        use fancy::domain::account_action::Kind;
        use mumble_tcp::fancy_account_settings_update::Action;

        let (_, payload) = to_canon(&ControlMessage::FancyAccountSettingsUpdate(
            mumble_tcp::FancyAccountSettingsUpdate {
                action: Action::AddDevice as i32,
                value: Some("Phone".to_owned()),
                current_password: None,
                device_id: Some("abc".to_owned()),
                device_secret: Some("s3cret".to_owned()),
            },
        ))
        .expect("a canon form");
        let Some(fancy::domain::userdata_envelope::Body::Action(action)) =
            fancy::domain::UserdataEnvelope::decode(payload.as_slice())
                .expect("an envelope")
                .body
        else {
            panic!("expected an action");
        };
        assert_eq!(action.kind, Kind::AddDevice as i32);
        assert_eq!(action.value, "Phone");
        assert_eq!(action.device_id, "abc");
        assert_eq!(action.device_secret, "s3cret");

        // And the ack comes back as the same action, not as a query, which is
        // where an unknown kind lands and where the panel would not look.
        for (kind, legacy) in [
            (Kind::RenameDevice, Action::RenameDevice),
            (Kind::RemoveDevice, Action::RemoveDevice),
            (Kind::AddDevice, Action::AddDevice),
        ] {
            let ack = fancy::domain::AccountAck {
                kind: kind as i32,
                ok: true,
                ..fancy::domain::AccountAck::default()
            };
            assert_eq!(account_ack_action(&ack), legacy as u32);
        }
    }

    #[test]
    fn the_account_snapshot_carries_its_devices() {
        let payload = fancy::domain::UserdataEnvelope {
            body: Some(fancy::domain::userdata_envelope::Body::Account(
                fancy::domain::AccountState {
                    registered: true,
                    devices: vec![fancy::domain::Device {
                        id: "laptop".to_owned(),
                        name: "Windows (DESK)".to_owned(),
                        added_at_ms: 1,
                        last_seen_ms: 2,
                        online: true,
                    }],
                    devices_locked: true,
                    this_device: "laptop".to_owned(),
                    ..fancy::domain::AccountState::default()
                },
            )),
        }
        .encode_to_vec();
        let ControlMessage::FancyAccountSettings(state) = from_canon(USERDATA, &payload)
            .expect("decodes")
            .expect("a snapshot")
        else {
            panic!("expected a snapshot");
        };
        assert_eq!(state.devices.len(), 1);
        assert_eq!(state.devices[0].id.as_deref(), Some("laptop"));
        assert_eq!(state.devices[0].online, Some(true));
        assert_eq!(state.devices_locked, Some(true));
        assert_eq!(state.this_device.as_deref(), Some("laptop"));
    }

    #[test]
    fn a_livery_query_is_framed_on_the_service_that_owns_the_document() {
        let (type_id, payload) = to_canon(&ControlMessage::FancyLiveryQuery(
            fancy::domain::LiveryQuery {
                have_keys: vec!["aa".to_owned()],
            },
        ))
        .expect("livery has a canon form");
        assert_eq!(type_id, SERVER_CONFIG);

        let envelope =
            fancy::domain::ServerConfigEnvelope::decode(payload.as_slice()).expect("an envelope");
        match envelope.body {
            Some(fancy::domain::server_config_envelope::Body::LiveryQuery(query)) => {
                assert_eq!(query.have_keys, vec!["aa".to_owned()]);
            }
            other => panic!("not a livery query: {other:?}"),
        }
    }

    #[test]
    fn what_a_key_exchange_leaves_out_is_still_left_out_on_arrival() {
        // A key shared without a countersignature: the usual case.
        let sent = ControlMessage::PchatKeyExchange(mumble_tcp::PchatKeyExchange {
            channel_id: Some(4),
            epoch: Some(0),
            encrypted_key: Some(vec![1, 2, 3]),
            sender_hash: Some("aa".to_owned()),
            recipient_hash: Some("bb".to_owned()),
            epoch_fingerprint: Some(vec![9; 8]),
            ..Default::default()
        });
        let (outer, payload) = to_canon(&sent).expect("a key exchange has a canon home");
        let back = from_canon(outer, &payload).unwrap().expect("decodes");
        let ControlMessage::PchatKeyExchange(exchange) = back else {
            panic!("expected a key exchange");
        };
        assert_eq!(exchange.countersignature, None);
        assert_eq!(exchange.countersigner_hash, None);
        assert_eq!(exchange.parent_fingerprint, None);
        assert_eq!(exchange.request_id, None);
        assert_eq!(exchange.encrypted_key, Some(vec![1, 2, 3]));

        // One that carries them keeps them.
        let ControlMessage::PchatKeyExchange(mut signed) = sent else {
            unreachable!();
        };
        signed.countersignature = Some(vec![7; 64]);
        signed.countersigner_hash = Some("cc".to_owned());
        signed.request_id = Some("r-1".to_owned());
        let (outer, payload) = to_canon(&ControlMessage::PchatKeyExchange(signed)).unwrap();
        let Some(ControlMessage::PchatKeyExchange(exchange)) = from_canon(outer, &payload).unwrap()
        else {
            panic!("expected a key exchange");
        };
        assert_eq!(exchange.countersignature, Some(vec![7; 64]));
        assert_eq!(exchange.countersigner_hash.as_deref(), Some("cc"));
        assert_eq!(exchange.request_id.as_deref(), Some("r-1"));
    }

    #[test]
    fn a_vote_arrives_with_the_channel_its_card_is_held_under() {
        // The handler drops a vote with no channel, so the tally never moved
        // however faithfully everything else was translated. The server writes
        // the poll's channel; this is the half that reads it.
        let sent = ControlMessage::FancyPollVote(mumble_tcp::FancyPollVote {
            poll_id: Some("p-1".to_owned()),
            channel_id: Some(4),
            selected: vec![1],
            ..Default::default()
        });
        let (outer, payload) = to_canon(&sent).expect("a vote has a canon home");
        assert_eq!(outer, SOCIAL);

        let back = from_canon(outer, &payload).unwrap().expect("decodes");
        let ControlMessage::FancyPollVote(vote) = back else {
            panic!("expected a poll vote");
        };
        assert_eq!(vote.channel_id, Some(4));
        assert_eq!(vote.selected, vec![1]);
    }

    #[test]
    fn a_relayed_reaction_names_the_reactor_by_certificate() {
        // Without it every reactor keys as the same empty hash: two people
        // reacting count once, and either removing it removes both.
        let relayed = fancy::social::SocialEnvelope {
            body: Some(fancy::social::social_envelope::Body::Reaction(
                fancy::social::Reaction {
                    channel: 4,
                    message_id: "m-1".to_owned(),
                    emoji: None,
                    actor: 7,
                    actor_cert: vec![0xab, 0xcd],
                    remove: false,
                },
            )),
        };
        let back = from_canon(SOCIAL, &relayed.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PchatReactionDeliver(deliver) = back else {
            panic!("expected a reaction delivery");
        };
        assert_eq!(deliver.sender_hash.as_deref(), Some("abcd"));

        // And a peer that presented no certificate has no identity, which is
        // not the same as an identity that is the empty string.
        let anonymous = fancy::social::SocialEnvelope {
            body: Some(fancy::social::social_envelope::Body::Reaction(
                fancy::social::Reaction {
                    channel: 4,
                    message_id: "m-1".to_owned(),
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(SOCIAL, &anonymous.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PchatReactionDeliver(deliver) = back else {
            panic!("expected a reaction delivery");
        };
        assert_eq!(deliver.sender_hash, None);
    }

    #[test]
    fn a_typing_indicator_round_trips_through_the_canon() {
        let sent = ControlMessage::FancyTypingIndicator(mumble_tcp::FancyTypingIndicator {
            actor: None,
            channel_id: Some(4),
        });
        let (outer, payload) = to_canon(&sent).expect("typing has a canon home");
        assert_eq!(outer, SOCIAL);

        let back = from_canon(outer, &payload).unwrap().expect("decodes");
        let ControlMessage::FancyTypingIndicator(typing) = back else {
            panic!("expected a typing indicator");
        };
        assert_eq!(typing.channel_id, Some(4));
    }

    #[test]
    fn a_read_watermark_round_trips_as_the_deliver_its_author_renders() {
        // The gap this closed: `FancyReadReceipt` had no canon home, and it is
        // marked ServerOnly - so on a canon server the codec dropped it with a
        // debug log and the author's "Read" tick never had anything to render.
        let sent = ControlMessage::FancyReadReceipt(mumble_tcp::FancyReadReceipt {
            channel_id: Some(4),
            last_read_message_id: Some("m-9".to_owned()),
            ..Default::default()
        });
        let (outer, payload) = to_canon(&sent).expect("a watermark has a canon home");
        assert_eq!(outer, SOCIAL);
        let envelope = fancy::social::SocialEnvelope::decode(payload.as_slice()).unwrap();
        let Some(fancy::social::social_envelope::Body::Receipt(receipt)) = envelope.body else {
            panic!("expected a canon receipt");
        };
        assert_eq!(receipt.channel, 4);
        assert_eq!(receipt.message_id, "m-9");
        assert_eq!(
            receipt.actor_cert,
            Vec::<u8>::new(),
            "identity is the server's to write"
        );

        // What the server relays back, stamped, becomes the aggregated shape
        // the read-receipt store merges - one reader per relay, keyed by the
        // certificate in the form the client compares hashes in.
        let relayed = fancy::social::SocialEnvelope {
            body: Some(fancy::social::social_envelope::Body::Receipt(
                fancy::social::ReadReceipt {
                    channel: 4,
                    message_id: "m-9".to_owned(),
                    actor: 7,
                    at_ms: 1_000,
                    actor_cert: vec![0xab, 0xcd],
                },
            )),
        };
        let back = from_canon(SOCIAL, &relayed.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyReadReceiptDeliver(deliver) = back else {
            panic!("expected a read-receipt delivery");
        };
        assert_eq!(deliver.channel_id, Some(4));
        let [state] = deliver.read_states.as_slice() else {
            panic!("one relay carries one reader");
        };
        assert_eq!(state.cert_hash.as_deref(), Some("abcd"));
        assert_eq!(state.last_read_message_id.as_deref(), Some("m-9"));
        assert_eq!(state.timestamp, Some(1_000));
    }

    #[test]
    fn a_read_state_query_stays_off_the_canon() {
        // The canon models a receipt as an event the server relays, not state
        // it stores, so a query has nothing to be translated into. Truncating
        // it into a watermark update would *write* a watermark - the one thing
        // a read-only ask must never do.
        let query = ControlMessage::FancyReadReceipt(mumble_tcp::FancyReadReceipt {
            channel_id: Some(4),
            query: Some(true),
            ..Default::default()
        });
        assert!(to_canon(&query).is_none());
    }

    #[test]
    fn a_fetched_page_comes_back_as_the_response_the_store_decrypts() {
        // The other half of history replay: `PchatFetch` was translated out,
        // the server answered, and the answer had no inbound arm - so the
        // archive was served and then skipped as an unknown service message.
        let page = fancy::pchat::PchatEnvelope {
            body: Some(fancy::pchat::pchat_envelope::Body::FetchResponse(
                fancy::pchat::FetchResponse {
                    channel: 4,
                    messages: vec![fancy::pchat::Message {
                        message_id: "m-1".to_owned(),
                        channel: 4,
                        sender: 7,
                        ciphertext: b"sealed".to_vec(),
                        sent_at_ms: 1_000,
                        supersedes: String::new(),
                        epoch: 3,
                        sender_cert: vec![0xab, 0xcd],
                        epoch_fingerprint: vec![1, 2, 3, 4, 5, 6, 7, 8],
                        chain_index: 9,
                        protocol: 4,
                    }],
                    total_stored: 12,
                    page: Some(fancy::wire::PageInfo {
                        more: true,
                        next_before_id: "m-1".to_owned(),
                        next_after_id: String::new(),
                    }),
                },
            )),
        };
        let back = from_canon(PCHAT, &page.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PchatFetchResponse(response) = back else {
            panic!("expected a fetch response");
        };
        assert_eq!(response.channel_id, Some(4));
        assert_eq!(response.has_more, Some(true));
        assert_eq!(response.total_stored, Some(12));
        let [message] = response.messages.as_slice() else {
            panic!("expected the one stored message");
        };
        assert_eq!(message.message_id.as_deref(), Some("m-1"));
        assert_eq!(message.sender_hash.as_deref(), Some("abcd"));
        assert_eq!(message.envelope.as_deref(), Some(b"sealed".as_slice()));
        assert_eq!(message.epoch, Some(3));
        assert_eq!(message.chain_index, Some(9));
        assert_eq!(
            message.epoch_fingerprint.as_deref(),
            Some([1, 2, 3, 4, 5, 6, 7, 8].as_slice())
        );
        assert_eq!(message.protocol, Some(4));
    }

    #[test]
    fn a_refused_page_comes_back_as_a_refusal_not_as_nothing() {
        // Starling answers a throttled or refused history page with
        // `FetchRefused`. Decoded as an unknown body it was dropped, and the
        // client could not tell a refusal from the end of the archive.
        let refused = fancy::pchat::PchatEnvelope {
            body: Some(fancy::pchat::pchat_envelope::Body::FetchRefused(
                fancy::pchat::FetchRefused {
                    channel: 4,
                    refusal: Some(fancy::wire::Refusal {
                        kind: fancy::wire::refusal::Kind::RateLimited as i32,
                        detail: "slow down".to_owned(),
                        retry_after_ms: 1_500,
                    }),
                },
            )),
        };
        let back = from_canon(PCHAT, &refused.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PchatFetchRefused(back) = back else {
            panic!("expected a fetch refusal");
        };
        assert_eq!(back.channel, 4);
        let refusal = back.refusal.expect("carries the refusal");
        assert_eq!(refusal.kind(), fancy::wire::refusal::Kind::RateLimited);
        assert_eq!(refusal.detail, "slow down");
        assert_eq!(refusal.retry_after_ms, 1_500);
    }

    #[test]
    fn every_link_in_one_message_is_asked_for() {
        // The gap this closed: the client sent `FancyLinkPreviewRequest` flat
        // as type 132, which has no canon home, so it took the PluginData
        // relay - and Starling's link-preview service only ever decodes a
        // `LinkPreviewEnvelope` under outer type 1016. The server fetched
        // correctly and the request never arrived.
        let sent = ControlMessage::FancyLinkPreviewRequest(mumble_tcp::FancyLinkPreviewRequest {
            request_id: Some("r-1".to_owned()),
            urls: vec![
                "https://example.com/a".to_owned(),
                "https://example.org/b".to_owned(),
            ],
        });
        let (outer, payload) = to_canon(&sent).expect("link preview has a canon home");
        assert_eq!(outer, LINK_PREVIEW);

        let envelope = fancy::feature::LinkPreviewEnvelope::decode(payload.as_slice())
            .expect("the server's own decode");
        let Some(fancy::feature::link_preview_envelope::Body::Request(request)) = envelope.body
        else {
            panic!("expected a request");
        };
        assert_eq!(request.request_id, "r-1");
        assert_eq!(
            request.urls,
            vec![
                "https://example.com/a".to_owned(),
                "https://example.org/b".to_owned()
            ],
            "a message with two links must ask about both"
        );
    }

    #[test]
    fn a_preview_comes_back_as_an_embed_and_a_refusal_as_an_empty_answer() {
        let preview = fancy::feature::LinkPreviewEnvelope {
            body: Some(fancy::feature::link_preview_envelope::Body::Preview(
                fancy::feature::Preview {
                    request_id: "r-2".to_owned(),
                    url: "https://example.com/a".to_owned(),
                    title: "Example Domain".to_owned(),
                    description: "A page".to_owned(),
                    site: "Example".to_owned(),
                    image_key: String::new(),
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(LINK_PREVIEW, &preview.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyLinkPreviewResponse(response) = back else {
            panic!("expected a preview response");
        };
        assert_eq!(response.request_id.as_deref(), Some("r-2"));
        assert_eq!(
            response.embeds.first().and_then(|e| e.title.as_deref()),
            Some("Example Domain")
        );

        // A refusal carries no embeds, and must still carry the correlation id:
        // without it the client waits for a preview that is never coming.
        let refused = fancy::feature::LinkPreviewEnvelope {
            body: Some(fancy::feature::link_preview_envelope::Body::Error(
                fancy::feature::PreviewError {
                    request_id: "r-3".to_owned(),
                    reason: "that address is inside the server's network".to_owned(),
                },
            )),
        };
        let back = from_canon(LINK_PREVIEW, &refused.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyLinkPreviewResponse(response) = back else {
            panic!("expected a preview response");
        };
        assert_eq!(response.request_id.as_deref(), Some("r-3"));
        assert!(response.embeds.is_empty());
    }

    #[test]
    fn a_previews_picture_arrives_as_bytes_and_never_as_a_url_to_go_and_fetch() {
        // The privacy property of the whole feature, as a test: the client is
        // given the picture, not somewhere to get it. A `Media::url` here would
        // have every viewer of the message load the origin's image, which is
        // the probe server-side previews exist to prevent.
        let preview = fancy::feature::LinkPreviewEnvelope {
            body: Some(fancy::feature::link_preview_envelope::Body::Preview(
                fancy::feature::Preview {
                    request_id: "r-4".to_owned(),
                    url: "https://example.com/a".to_owned(),
                    title: "Example Domain".to_owned(),
                    image: vec![0xff, 0xd8, 0xff, 0xe0],
                    image_mime: "image/jpeg".to_owned(),
                    image_width: 640,
                    image_height: 336,
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(LINK_PREVIEW, &preview.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyLinkPreviewResponse(response) = back else {
            panic!("expected a preview response");
        };
        let media = response
            .embeds
            .first()
            .and_then(|embed| embed.image.as_ref())
            .expect("the picture travels");
        assert_eq!(
            media.preview_data.as_deref(),
            Some([0xff, 0xd8, 0xff, 0xe0].as_slice())
        );
        assert_eq!(media.preview_mime.as_deref(), Some("image/jpeg"));
        assert_eq!(
            (media.preview_width, media.preview_height),
            (Some(640), Some(336))
        );
        assert_eq!(media.url, None, "a URL here is the network probe");
    }

    #[test]
    fn a_preview_with_no_picture_carries_no_media_at_all() {
        // An empty `Media` and no `Media` mean the same thing to a reader, and
        // a client that checks the field rather than its contents would draw a
        // broken image for every page that offered no picture.
        let preview = fancy::feature::LinkPreviewEnvelope {
            body: Some(fancy::feature::link_preview_envelope::Body::Preview(
                fancy::feature::Preview {
                    request_id: "r-5".to_owned(),
                    title: "No Picture".to_owned(),
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(LINK_PREVIEW, &preview.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyLinkPreviewResponse(response) = back else {
            panic!("expected a preview response");
        };
        assert!(response.embeds.first().expect("an embed").image.is_none());
    }

    #[test]
    fn what_the_crawler_decided_the_link_was_survives_the_translation() {
        // The card the client draws is chosen by the kind, so a kind that is
        // dropped here is a shop listing rendered as a generic page. The
        // facets travel with it, each into the epoch-0 field that already
        // meant that thing.
        let preview = fancy::feature::LinkPreviewEnvelope {
            body: Some(fancy::feature::link_preview_envelope::Body::Preview(
                fancy::feature::Preview {
                    request_id: "r-6".to_owned(),
                    url: "https://shop.example/c64".to_owned(),
                    title: "THE C64 Maxi".to_owned(),
                    kind: fancy::feature::preview::Kind::Product as i32,
                    author: "Retro Games Ltd".to_owned(),
                    duration_seconds: 3614,
                    price: Some(fancy::feature::preview::Price {
                        amount: "89.99".to_owned(),
                        currency: "EUR".to_owned(),
                        was: "129.99".to_owned(),
                        availability: "instock".to_owned(),
                    }),
                    facts: vec![
                        fancy::feature::preview::Fact {
                            key: "shipping".to_owned(),
                            label: "Shipping".to_owned(),
                            value: "Free".to_owned(),
                        },
                        fancy::feature::preview::Fact {
                            key: String::new(),
                            label: "Assembled by".to_owned(),
                            value: "hand".to_owned(),
                        },
                    ],
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(LINK_PREVIEW, &preview.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyLinkPreviewResponse(response) = back else {
            panic!("expected a preview response");
        };
        let embed = response.embeds.first().expect("an embed");
        assert_eq!(embed.r#type.as_deref(), Some("product"));
        assert_eq!(
            embed
                .author
                .as_ref()
                .and_then(|author| author.name.as_deref()),
            Some("Retro Games Ltd")
        );
        // Seconds on the wire, a clock on the card: "1:00:14" is how every
        // player in the world writes a playing time.
        assert_eq!(embed.media_duration.as_deref(), Some("1:00:14"));

        let named = |name: &str| {
            embed
                .fields
                .iter()
                .find(|field| field.name.as_deref() == Some(name))
                .and_then(|field| field.value.as_deref())
        };
        assert_eq!(named("price.amount"), Some("89.99"));
        assert_eq!(named("price.currency"), Some("EUR"));
        assert_eq!(named("price.was"), Some("129.99"));
        assert_eq!(named("price.availability"), Some("instock"));
        // A fact the crawler recognised is filed under its key; one it did not
        // keeps the label the page wrote, so it can still be printed.
        assert_eq!(named("shipping"), Some("Free"));
        assert_eq!(named("Assembled by"), Some("hand"));
    }

    #[test]
    fn a_creator_a_date_and_a_rating_all_reach_the_card() {
        // What the crawler learned from the page's structured data, which is
        // where the facts a sharing vocabulary has no room for live.
        let preview = fancy::feature::LinkPreviewEnvelope {
            body: Some(fancy::feature::link_preview_envelope::Body::Preview(
                fancy::feature::Preview {
                    request_id: "r-8".to_owned(),
                    url: "https://art.example/piece".to_owned(),
                    author: "ame".to_owned(),
                    published_at: "2026-08-04".to_owned(),
                    content_rating: "Explicit".to_owned(),
                    facts: vec![fancy::feature::preview::Fact {
                        key: "likes".to_owned(),
                        label: "Likes".to_owned(),
                        value: "12400".to_owned(),
                    }],
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(LINK_PREVIEW, &preview.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyLinkPreviewResponse(response) = back else {
            panic!("expected a preview response");
        };
        let embed = response.embeds.first().expect("an embed");
        assert_eq!(
            embed
                .author
                .as_ref()
                .and_then(|author| author.name.as_deref()),
            Some("ame")
        );
        assert_eq!(embed.published_time.as_deref(), Some("2026-08-04"));
        // The word as the page wrote it, and the flag every client would
        // otherwise have to derive from it with its own list of vocabularies.
        assert_eq!(embed.nsfw, Some(true));
        let rating = embed
            .fields
            .iter()
            .find(|field| field.name.as_deref() == Some("content.rating"));
        assert_eq!(
            rating.and_then(|field| field.value.as_deref()),
            Some("Explicit")
        );
    }

    #[test]
    fn a_rating_nobody_recognises_is_not_treated_as_adult() {
        // A card hidden because its rating could not be read is a card that
        // failed for a reason the reader cannot see.
        let preview = fancy::feature::LinkPreviewEnvelope {
            body: Some(fancy::feature::link_preview_envelope::Body::Preview(
                fancy::feature::Preview {
                    request_id: "r-9".to_owned(),
                    content_rating: "PEGI 3".to_owned(),
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(LINK_PREVIEW, &preview.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyLinkPreviewResponse(response) = back else {
            panic!("expected a preview response");
        };
        assert_eq!(response.embeds.first().expect("an embed").nsfw, Some(false));
    }

    #[test]
    fn a_preview_says_how_big_the_picture_was_before_it_was_shrunk() {
        // Both sizes, because the card is laid out from the difference: a
        // 360-wide thumbnail may not be blown up to a banner, and a 3000-wide
        // photograph in the same box may be cropped to one. After the shrink
        // that difference is no longer visible in the bytes.
        let preview = fancy::feature::LinkPreviewEnvelope {
            body: Some(fancy::feature::link_preview_envelope::Body::Preview(
                fancy::feature::Preview {
                    request_id: "r-7".to_owned(),
                    image: vec![0xff, 0xd8],
                    image_mime: "image/jpeg".to_owned(),
                    image_width: 640,
                    image_height: 360,
                    source_width: 1920,
                    source_height: 1080,
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(LINK_PREVIEW, &preview.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyLinkPreviewResponse(response) = back else {
            panic!("expected a preview response");
        };
        let media = response
            .embeds
            .first()
            .and_then(|embed| embed.image.as_ref())
            .expect("the picture travels");
        assert_eq!((media.width, media.height), (Some(1920), Some(1080)));
        assert_eq!(
            (media.preview_width, media.preview_height),
            (Some(640), Some(360))
        );
    }

    #[test]
    fn a_reaction_keeps_which_kind_of_emoji_it_was() {
        // The distinction a bare string could not carry, and the reason
        // `wire.Emoji` exists: a shortcode is resolved against the server's
        // custom set, a grapheme is rendered as-is.
        for (original, expect_shortcode) in [
            (
                mumble_tcp::pchat_reaction::Emoji::UnicodeEmoji(mumble_tcp::UnicodeEmoji {
                    grapheme: Some("\u{1f44d}".to_owned()),
                }),
                false,
            ),
            (
                mumble_tcp::pchat_reaction::Emoji::ServerEmoji(mumble_tcp::ServerEmoji {
                    shortcode: Some(b"mumble_parrot".to_vec()),
                }),
                true,
            ),
        ] {
            let sent = ControlMessage::PchatReaction(mumble_tcp::PchatReaction {
                channel_id: Some(4),
                message_id: Some("m-1".to_owned()),
                emoji: Some(original),
                action: Some(0),
                ..Default::default()
            });
            let (outer, payload) = to_canon(&sent).expect("reactions have a canon home");
            let back = from_canon(outer, &payload).unwrap().expect("decodes");
            let ControlMessage::PchatReactionDeliver(deliver) = back else {
                panic!("expected a reaction delivery");
            };
            assert_eq!(deliver.message_id.as_deref(), Some("m-1"));
            assert_eq!(
                matches!(
                    deliver.emoji,
                    Some(mumble_tcp::pchat_reaction_deliver::Emoji::ServerEmoji(_))
                ),
                expect_shortcode
            );
        }
    }

    #[test]
    fn a_pchat_message_carries_everything_needed_to_decrypt_it() {
        // The reason pchat could not be translated until the canon grew these:
        // without the fingerprint a recipient cannot tell which epoch key
        // sealed the ciphertext, and a channel that forked has two epoch 4s.
        let sent = ControlMessage::PchatMessage(mumble_tcp::PchatMessage {
            message_id: Some("m-9".to_owned()),
            channel_id: Some(4),
            envelope: Some(b"\x00\xffsealed".to_vec()),
            epoch: Some(4),
            epoch_fingerprint: Some(b"12345678".to_vec()),
            chain_index: Some(11),
            protocol: Some(1),
            ..Default::default()
        });
        let (outer, payload) = to_canon(&sent).expect("pchat has a canon home");
        assert_eq!(outer, PCHAT);

        let envelope = fancy::pchat::PchatEnvelope::decode(payload.as_slice()).unwrap();
        let Some(fancy::pchat::pchat_envelope::Body::Message(message)) = envelope.body else {
            panic!("expected a pchat message");
        };
        assert_eq!(message.ciphertext, b"\x00\xffsealed".to_vec());
        assert_eq!(message.epoch_fingerprint, b"12345678".to_vec());
        assert_eq!(message.chain_index, 11);
        assert_eq!(message.epoch, 4);
        assert!(
            message.sender_cert.is_empty(),
            "identity is the server's to stamp, never the client's to claim"
        );
    }

    #[test]
    fn a_pin_reaches_the_server_and_a_peer_sees_it() {
        // Without a canon arm `to_canon` answers `None`, which hands the pin to
        // the legacy codec - and that codec drops every `ServerOnly` message
        // with one `debug!` line. The pin button worked, the menu closed, and
        // the pin never left the process.
        let sent = ControlMessage::PchatPin(mumble_tcp::PchatPin {
            channel_id: Some(4),
            message_id: Some("m-9".to_owned()),
            sender_hash: Some("deadbeef".to_owned()),
            unpin: Some(true),
            timestamp: Some(1_700_000_000_000),
        });
        let (outer, payload) = to_canon(&sent).expect("a pin has a canon home");
        assert_eq!(outer, PCHAT);

        let envelope = fancy::pchat::PchatEnvelope::decode(payload.as_slice()).unwrap();
        let Some(fancy::pchat::pchat_envelope::Body::Pin(pin)) = envelope.body else {
            panic!("expected a pin");
        };
        assert_eq!(pin.message_id, "m-9");
        assert_eq!(pin.channel, 4);
        assert!(
            pin.unpin,
            "an unpin that arrives as a pin is worse than a drop"
        );

        // The server relays the body unaltered, so this is what a peer decodes.
        let back = from_canon(outer, &payload).unwrap().expect("decodes");
        let ControlMessage::PchatPinDeliver(deliver) = back else {
            panic!("expected a pin delivery");
        };
        assert_eq!(deliver.channel_id, Some(4));
        assert_eq!(deliver.message_id.as_deref(), Some("m-9"));
        assert_eq!(deliver.unpin, Some(true));
    }

    #[test]
    fn a_delete_by_id_reaches_the_server_and_comes_back_as_a_delete() {
        // Without this arm the delete was a `ServerOnly` message with no canon
        // home: dropped in-process, and the caller timed out waiting.
        let sent = ControlMessage::PchatDeleteMessages(mumble_tcp::PchatDeleteMessages {
            channel_id: Some(7),
            message_ids: vec!["a".to_owned(), "b".to_owned()],
            ..Default::default()
        });
        let (outer, payload) = to_canon(&sent).expect("a delete by id has a canon home");
        assert_eq!(outer, PCHAT);

        let back = from_canon(outer, &payload).unwrap().expect("decodes");
        let ControlMessage::PchatDeleteMessages(delete) = back else {
            panic!("expected a delete");
        };
        assert_eq!(delete.channel_id, Some(7));
        assert_eq!(delete.message_ids, vec!["a".to_owned(), "b".to_owned()]);
    }

    #[test]
    fn a_delete_without_ids_has_no_canon_form() {
        let by_sender = ControlMessage::PchatDeleteMessages(mumble_tcp::PchatDeleteMessages {
            channel_id: Some(7),
            sender_hash: Some("deadbeef".to_owned()),
            ..Default::default()
        });
        assert!(to_canon(&by_sender).is_none());
    }

    #[test]
    fn a_pin_list_marks_its_messages_and_claims_nothing_else() {
        let listed = fancy::pchat::PchatEnvelope {
            body: Some(fancy::pchat::pchat_envelope::Body::PinList(
                fancy::pchat::PinList {
                    channel: 7,
                    pinned: vec![fancy::pchat::Message {
                        message_id: "m-1".to_owned(),
                        sender_cert: vec![0xab, 0xcd],
                        ..fancy::pchat::Message::default()
                    }],
                    // What a server before `pins` sends.
                    pins: Vec::new(),
                },
            )),
        };
        let back = from_canon(PCHAT, &listed.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PchatPinFetchResponse(response) = back else {
            panic!("expected a pin list");
        };
        assert_eq!(response.channel_id, Some(7));
        assert_eq!(response.pins.len(), 1);
        assert_eq!(response.pins[0].message_id.as_deref(), Some("m-1"));
        assert!(
            response.pins[0].pinner_hash.is_none(),
            "the message's author is not the person who pinned it"
        );
    }

    #[test]
    fn a_stroke_keeps_its_id_end_pixel_width_and_alpha_through_the_canon() {
        // The canon stroke had channel, actor, colour, width and points only,
        // so a receiver could not tell one stroke from the next or where one
        // ended, and the web client joined all of a person's strokes into one
        // line.
        let sent = mumble_tcp::FancyDrawStroke {
            sender_session: Some(5),
            channel_id: Some(4),
            stroke_id: Some("s-1".to_owned()),
            color: Some(0x80_00_88_ff),
            width: Some(6.0),
            points: vec![0.25, 0.5, 0.75, 0.5],
            is_end: Some(true),
            width_frac: Some(0.01),
            ..Default::default()
        };
        let (outer, payload) =
            to_canon(&ControlMessage::FancyDrawStroke(sent.clone())).expect("a stroke");
        let back = from_canon(outer, &payload).unwrap().expect("decodes");
        let ControlMessage::FancyDrawStroke(back) = back else {
            panic!("expected a stroke");
        };
        assert_eq!(back.stroke_id.as_deref(), Some("s-1"));
        assert_eq!(back.is_end, Some(true));
        assert_eq!(back.width, Some(6.0));
        assert_eq!(back.width_frac, Some(0.01));
        assert_eq!(back.color, Some(0x80_00_88_ff), "alpha and all");
        assert_eq!(back.points, sent.points);
        assert_eq!(back.channel_id, Some(4));
        assert_eq!(back.sender_session, Some(5));
    }

    #[test]
    fn a_clear_travels_as_a_clear_and_not_as_an_empty_stroke() {
        let sent = mumble_tcp::FancyDrawStroke {
            sender_session: Some(5),
            channel_id: Some(4),
            is_clear: Some(true),
            clear_all: Some(true),
            ..Default::default()
        };
        let (outer, payload) =
            to_canon(&ControlMessage::FancyDrawStroke(sent)).expect("a clear");
        let back = from_canon(outer, &payload).unwrap().expect("decodes");
        let ControlMessage::FancyDrawStroke(back) = back else {
            panic!("expected a stroke message");
        };
        assert_eq!(back.is_clear, Some(true));
        assert_eq!(back.clear_all, Some(true));
        assert!(back.points.is_empty());
    }

    #[test]
    fn a_forward_page_says_whether_newer_messages_remain() {
        // A forward page that was cut off names where to continue; one that
        // reached the newest message names nothing, and that is the reader's
        // sign to follow the live tail. A server before `next_after_id` sends
        // only `more`, which reads the same.
        let page = |info: fancy::wire::PageInfo| fancy::pchat::PchatEnvelope {
            body: Some(fancy::pchat::pchat_envelope::Body::FetchResponse(
                fancy::pchat::FetchResponse {
                    channel: 4,
                    page: Some(info),
                    ..Default::default()
                },
            )),
        };
        let more = |info: fancy::wire::PageInfo| {
            let ControlMessage::PchatFetchResponse(response) =
                from_canon(PCHAT, &page(info).encode_to_vec())
                    .unwrap()
                    .expect("decodes")
            else {
                panic!("expected a page");
            };
            response.has_more
        };
        let cut_off = fancy::wire::PageInfo {
            more: true,
            next_before_id: String::new(),
            next_after_id: "m-9".to_owned(),
        };
        assert_eq!(more(cut_off), Some(true));
        assert_eq!(more(fancy::wire::PageInfo::default()), Some(false), "caught up");
        let without_the_field = fancy::wire::PageInfo {
            more: true,
            ..Default::default()
        };
        assert_eq!(more(without_the_field), Some(true));
    }

    #[test]
    fn a_stroke_from_a_server_that_carries_only_the_old_fields_reads_as_before() {
        // Starling 0.2.20 decodes a stroke and re-encodes it, so what it relays
        // has none of the newer fields: the receiver's own fallbacks (strokes
        // joined by time, a colour without alpha as opaque) still apply.
        let old = fancy::social::SocialEnvelope {
            body: Some(fancy::social::social_envelope::Body::Stroke(
                fancy::social::DrawStroke {
                    channel: 4,
                    actor: 5,
                    colour: "#0088ff".to_owned(),
                    width: 0.01,
                    points: vec![0.5, 0.5],
                    ..Default::default()
                },
            )),
        };
        let back = from_canon(SOCIAL, &old.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyDrawStroke(back) = back else {
            panic!("expected a stroke");
        };
        assert_eq!(back.stroke_id, None);
        assert_eq!(back.is_end, None);
        assert_eq!(back.width, None);
        assert_eq!(back.color, Some(0x00_00_88_ff), "no alpha, as before");
        assert_eq!(back.width_frac, Some(0.01));
    }

    #[test]
    fn a_pin_from_a_server_says_who_pinned_it_and_when() {
        let pinned = fancy::pchat::PchatEnvelope {
            body: Some(fancy::pchat::pchat_envelope::Body::Pin(fancy::pchat::Pin {
                message_id: "m-1".to_owned(),
                channel: 4,
                unpin: false,
                pinner: 3,
                pinner_cert: vec![0xab, 0xcd],
                pinner_name: "SuperUser".to_owned(),
                pinned_at_ms: 1_700_000_000_000,
            })),
        };
        let back = from_canon(PCHAT, &pinned.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PchatPinDeliver(deliver) = back else {
            panic!("expected a pin delivery");
        };
        assert_eq!(deliver.pinner_hash.as_deref(), Some("abcd"));
        assert_eq!(deliver.pinner_name.as_deref(), Some("SuperUser"));
        assert_eq!(deliver.timestamp, Some(1_700_000_000_000));

        // From a server that writes none of it (0.2.20), the same as before.
        let bare = fancy::pchat::PchatEnvelope {
            body: Some(fancy::pchat::pchat_envelope::Body::Pin(fancy::pchat::Pin {
                message_id: "m-1".to_owned(),
                channel: 4,
                ..Default::default()
            })),
        };
        let ControlMessage::PchatPinDeliver(bare) = from_canon(PCHAT, &bare.encode_to_vec())
            .unwrap()
            .expect("decodes")
        else {
            panic!("expected a pin delivery");
        };
        assert_eq!(
            (bare.pinner_hash, bare.pinner_name, bare.timestamp),
            (None, None, None)
        );
    }

    #[test]
    fn a_pin_list_with_who_and_when_is_read_from_its_pins() {
        let listed = fancy::pchat::PchatEnvelope {
            body: Some(fancy::pchat::pchat_envelope::Body::PinList(
                fancy::pchat::PinList {
                    channel: 7,
                    // What an older client reads; a newer one reads `pins`.
                    pinned: vec![fancy::pchat::Message {
                        message_id: "m-1".to_owned(),
                        ..fancy::pchat::Message::default()
                    }],
                    pins: vec![fancy::pchat::Pin {
                        message_id: "m-1".to_owned(),
                        channel: 7,
                        pinner_cert: vec![0x01],
                        pinner_name: "alice".to_owned(),
                        pinned_at_ms: 42,
                        ..Default::default()
                    }],
                },
            )),
        };
        let ControlMessage::PchatPinFetchResponse(response) =
            from_canon(PCHAT, &listed.encode_to_vec())
                .unwrap()
                .expect("decodes")
        else {
            panic!("expected a pin list");
        };
        assert_eq!(response.pins.len(), 1, "one pin, not one per field");
        assert_eq!(response.pins[0].message_id.as_deref(), Some("m-1"));
        assert_eq!(response.pins[0].pinner_hash.as_deref(), Some("01"));
        assert_eq!(response.pins[0].pinner_name.as_deref(), Some("alice"));
        assert_eq!(response.pins[0].timestamp, Some(42));
    }

    #[test]
    fn a_plugin_message_reaches_its_plugin_and_the_answer_comes_back() {
        // Both halves of every plugin conversation. Before this arm existed
        // `to_canon` answered `None` and the legacy codec dropped the request,
        // while an inbound 1010 frame was skipped as a service this build does
        // not translate - so the feature was dark in both directions and said
        // nothing about it.
        let sent = ControlMessage::PluginMessage(mumble_tcp::PluginMessage {
            plugin_name: Some("fancy-live-doc".to_owned()),
            plugin_slot: Some(3),
            payload_type: Some("OpenRequest".to_owned()),
            payload: Some(INVITE.to_vec()),
            target_sessions: vec![7, 9],
            channel_id: Some(4),
            sender_session: None,
            sender_name: None,
        });
        let (outer, payload) = to_canon(&sent).expect("a plugin envelope has a canon home");
        assert_eq!(outer, PLUGINS);

        let envelope = fancy::feature::PluginsEnvelope::decode(payload.as_slice()).unwrap();
        let Some(fancy::feature::plugins_envelope::Body::Opaque(opaque)) = envelope.body else {
            panic!("expected an opaque plugin message");
        };
        assert_eq!(opaque.plugin, "fancy-live-doc");
        assert_eq!(opaque.payload_type, "OpenRequest");
        assert_eq!(opaque.payload, INVITE);
        assert_eq!(
            opaque.recipients,
            vec![7, 9],
            "an addressed message that arrives unaddressed reaches nobody"
        );

        // The shape the plugins service relays, which is what a peer decodes.
        let relayed = fancy::feature::PluginsEnvelope {
            body: Some(fancy::feature::plugins_envelope::Body::Opaque(
                fancy::feature::Opaque {
                    sender: 11,
                    recipients: Vec::new(),
                    ..opaque
                },
            )),
        };
        let back = from_canon(PLUGINS, &relayed.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PluginMessage(received) = back else {
            panic!("expected a plugin message");
        };
        assert_eq!(received.plugin_name.as_deref(), Some("fancy-live-doc"));
        assert_eq!(received.payload_type.as_deref(), Some("OpenRequest"));
        assert_eq!(received.payload.as_deref(), Some(INVITE));
        assert_eq!(
            received.sender_session,
            Some(11),
            "the server's word for who sent it, not the sender's own"
        );
    }

    #[test]
    fn a_live_doc_invite_survives_the_crossing_byte_for_byte() {
        // The invite the plugin mints is JSON the protocol layer never reads.
        // What matters is that it arrives whole and under a name the frontend
        // routes on: an empty `plugin_name` is dropped by the handler before
        // any of it reaches the UI.
        let delivered = fancy::feature::PluginsEnvelope {
            body: Some(fancy::feature::plugins_envelope::Body::Opaque(
                fancy::feature::Opaque {
                    plugin: "fancy-live-doc".to_owned(),
                    payload: INVITE.to_vec(),
                    recipients: Vec::new(),
                    sender: 0,
                    payload_type: "Invite".to_owned(),
                },
            )),
        };
        let back = from_canon(PLUGINS, &delivered.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PluginMessage(received) = back else {
            panic!("expected a plugin message");
        };
        assert_eq!(received.plugin_name.as_deref(), Some("fancy-live-doc"));
        assert_eq!(received.payload_type.as_deref(), Some("Invite"));
        assert_eq!(received.payload.as_deref(), Some(INVITE));
    }

    #[test]
    fn the_registry_lists_what_is_loaded_and_nothing_else() {
        let registry = fancy::feature::PluginsEnvelope {
            body: Some(fancy::feature::plugins_envelope::Body::Registry(
                fancy::feature::Registry {
                    plugins: vec![
                        fancy::feature::PluginDescriptor {
                            id: "fancy-live-doc".to_owned(),
                            name: "fancy-live-doc".to_owned(),
                            version: "0.4.0".to_owned(),
                            enabled: true,
                            info_json: "{}".to_owned(),
                        },
                        fancy::feature::PluginDescriptor {
                            name: "fancy-off".to_owned(),
                            enabled: false,
                            ..fancy::feature::PluginDescriptor::default()
                        },
                    ],
                },
            )),
        };
        let back = from_canon(PLUGINS, &registry.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::PluginRegistry(listed) = back else {
            panic!("expected a registry");
        };
        assert_eq!(
            listed.plugins.len(),
            1,
            "a plugin that is off is not one the client can talk to"
        );
        assert_eq!(listed.plugins[0].plugin_name, "fancy-live-doc");
        assert_eq!(listed.plugins[0].version, "0.4.0");
        assert_eq!(listed.plugins[0].info_json.as_deref(), Some("{}"));
    }

    #[test]
    fn a_file_request_reaches_the_files_service_and_its_answers_come_back() {
        // The whole point of the handshake: an upload is an ask for a URL, and
        // the URL arrives as a `Grant` correlated by `request_id`. If either
        // direction fell through to the relay the client would be negotiating
        // an upload with the other clients rather than with the file server.
        let asked = ControlMessage::FancyFileUpload(fancy::files::UploadRequest {
            request_id: "r-7".to_owned(),
            channel: 3,
            filename: "sunset.png".to_owned(),
            content_type: "image/png".to_owned(),
            size: 4096,
            visibility: fancy::files::Visibility::Public as i32,
            ..fancy::files::UploadRequest::default()
        });
        let (outer, payload) = to_canon(&asked).expect("files has a canon home");
        assert_eq!(outer, FILES);

        let envelope = fancy::files::FilesEnvelope::decode(payload.as_slice()).unwrap();
        let Some(fancy::files::files_envelope::Body::Upload(request)) = envelope.body else {
            panic!("expected an UploadRequest");
        };
        assert_eq!(request.request_id, "r-7");
        assert_eq!(request.filename, "sunset.png");
        assert_eq!(
            request.visibility,
            fancy::files::Visibility::Public as i32,
            "the visibility travels with the ask: a share the server was never \
             told to make public would come back as a link that is not one"
        );

        let answer = fancy::files::FilesEnvelope {
            body: Some(fancy::files::files_envelope::Body::Grant(
                fancy::files::Grant {
                    request_id: "r-7".to_owned(),
                    key: "3/0189/sunset.png".to_owned(),
                    url: "https://files.example/3/0189/sunset.png?expires=1&sig=aa".to_owned(),
                    method: "PUT".to_owned(),
                    expires_at_ms: 1,
                    share_url: "https://files.example/s/3/0189/sunset.png".to_owned(),
                    share_expires_at_ms: 0,
                },
            )),
        };
        let back = from_canon(FILES, &answer.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyFileGrant(grant) = back else {
            panic!("expected a Grant back");
        };
        assert_eq!(
            grant.request_id, "r-7",
            "the correlation is what tells one in-flight upload from another"
        );
        assert_eq!(grant.method, "PUT");
        assert_eq!(
            grant.share_url, "https://files.example/s/3/0189/sunset.png",
            "and the lasting link comes back with it - the signed one expires, \
             so it is not what a message can carry"
        );
    }

    #[test]
    fn a_files_request_coming_back_from_a_server_is_left_alone() {
        // A server has no business sending the client an `UploadRequest`. There
        // is no handler for one, so inventing a `ControlMessage` for it would
        // be translating into a vocabulary the app above does not have.
        let request = fancy::files::FilesEnvelope {
            body: Some(fancy::files::files_envelope::Body::Download(
                fancy::files::DownloadRequest {
                    request_id: "r-1".to_owned(),
                    key: "3/0189/sunset.png".to_owned(),
                },
            )),
        };
        assert!(
            from_canon(FILES, &request.encode_to_vec())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_message_with_no_faithful_canon_form_is_left_to_the_relay() {
        // An audit config write: the epoch-0 shape is key/value rows whose
        // schema the plugin owned, and the canon has three typed fields.
        // Guessing which key means `retention_days` is how a config write
        // silently sets the wrong thing.
        let write = ControlMessage::FancyAuditConfigUpdate(mumble_tcp::FancyAuditConfigUpdate {
            settings: Vec::new(),
        });
        assert!(to_canon(&write).is_none());
    }

    #[test]
    fn screen_share_signalling_crosses_intact_in_both_directions() {
        // The translation that decides whether the server's SFU is reachable at
        // all: with no canon form this went down the `PluginData` relay, which
        // is client-to-client mesh, and the SFU never saw a packet.
        let sent = ControlMessage::WebRtcSignal(mumble_tcp::WebRtcSignal {
            target_session: Some(7),
            sender_session: Some(999),
            signal_type: Some(2),
            payload: Some("v=0 offer".to_owned()),
        });
        let (outer, payload) = to_canon(&sent).expect("screenshare has a canon home");
        assert_eq!(outer, SCREENSHARE);

        let envelope = fancy::screenshare::ScreenshareEnvelope::decode(payload.as_slice()).unwrap();
        let Some(fancy::screenshare::screenshare_envelope::Body::Signal(signal)) = envelope.body
        else {
            panic!("expected a WebRtcSignal");
        };
        assert_eq!(signal.target_session, 7);
        assert_eq!(signal.signal_type, 2);
        assert_eq!(signal.payload, "v=0 offer");
        assert_eq!(
            signal.sender_session, 0,
            "identity is the server's to stamp; on this path a sender field a \
             client fills is a client hijacking somebody else's broadcast"
        );

        let back = from_canon(outer, &payload).unwrap().expect("decodes");
        let ControlMessage::WebRtcSignal(returned) = back else {
            panic!("expected a WebRtcSignal back");
        };
        assert_eq!(returned.target_session, Some(7));
        assert_eq!(returned.signal_type, Some(2));
        assert_eq!(returned.payload.as_deref(), Some("v=0 offer"));
    }

    #[test]
    fn an_ice_candidate_still_crosses_even_though_nothing_sends_one() {
        // The half of the old objection that was about `ICE_CANDIDATE` having
        // no home. It has one now, and it matters that it does: this client
        // stopped trickling when the SFU turned out to be ICE-lite, but a peer
        // that trickles anyway must not have its signalling silently reshaped.
        let candidate = ControlMessage::WebRtcSignal(mumble_tcp::WebRtcSignal {
            signal_type: Some(4),
            payload: Some("candidate:...".to_owned()),
            ..Default::default()
        });
        let (_, payload) = to_canon(&candidate).expect("a candidate has a home");
        let back = from_canon(SCREENSHARE, &payload).unwrap().expect("decodes");
        let ControlMessage::WebRtcSignal(returned) = back else {
            panic!("expected a WebRtcSignal back");
        };
        assert_eq!(returned.signal_type, Some(4));
        assert_eq!(returned.payload.as_deref(), Some("candidate:..."));
    }

    #[test]
    fn everything_this_encodes_can_also_be_decoded() {
        // Translation must be symmetric or messages vanish: encoded into the
        // canon on the way out, unrecognised on the way in, skipped as an arm
        // this build does not know. `message.rs` generates both directions from
        // one list to make that impossible; this module is written by hand, so
        // the property needs asserting instead.
        //
        // Caught exactly that: polls, votes and strokes were translated outbound
        // and had no inbound arm at all.
        let samples = [
            ControlMessage::FancyTypingIndicator(mumble_tcp::FancyTypingIndicator {
                channel_id: Some(4),
                actor: None,
            }),
            ControlMessage::PchatReaction(mumble_tcp::PchatReaction {
                channel_id: Some(4),
                message_id: Some("m".to_owned()),
                ..Default::default()
            }),
            ControlMessage::FancyPoll(mumble_tcp::FancyPoll {
                channel_id: Some(4),
                poll_id: Some("p".to_owned()),
                question: Some("?".to_owned()),
                ..Default::default()
            }),
            ControlMessage::FancyPollVote(mumble_tcp::FancyPollVote {
                poll_id: Some("p".to_owned()),
                selected: vec![1],
                ..Default::default()
            }),
            ControlMessage::FancyDrawStroke(mumble_tcp::FancyDrawStroke {
                channel_id: Some(4),
                color: Some(0x00ff_8800),
                points: vec![1.0, 2.0],
                ..Default::default()
            }),
            ControlMessage::FancyReadReceipt(mumble_tcp::FancyReadReceipt {
                channel_id: Some(4),
                last_read_message_id: Some("m".to_owned()),
                ..Default::default()
            }),
            ControlMessage::PchatMessage(mumble_tcp::PchatMessage {
                channel_id: Some(4),
                envelope: Some(b"sealed".to_vec()),
                ..Default::default()
            }),
            ControlMessage::FancySubscribePush(mumble_tcp::FancySubscribePush {
                muted_channels: vec![7],
            }),
        ];

        for sent in samples {
            let label = sent.type_id();
            let (outer, payload) = to_canon(&sent).expect("sample has a canon home");
            assert!(
                from_canon(outer, &payload)
                    .expect("a canon payload we wrote must not fail to decode")
                    .is_some(),
                "type {label} encodes into the canon but nothing decodes it back"
            );
        }
    }

    #[test]
    fn muting_a_device_and_subscribing_a_session_are_different_messages() {
        // They were one: both translated to `Subscribe`, so a user muting a
        // channel for their phone also re-registered for live delivery, and
        // Starling could not tell which of the two had been asked for. The
        // fork carries them as separate wire types (123 and 125) for the same
        // reason, and they are answered in different places on the server.
        let update = ControlMessage::FancyPushUpdate(mumble_tcp::FancyPushUpdate {
            muted_channels: vec![7],
        });
        let (outer, payload) = to_canon(&update).expect("push update has a canon home");
        assert_eq!(outer, PUSH);
        let envelope = fancy::feature::PushEnvelope::decode(payload.as_slice()).unwrap();
        assert!(
            matches!(
                envelope.body,
                Some(fancy::feature::push_envelope::Body::Subscribe(_))
            ),
            "a device mute update is a Subscribe"
        );

        let subscribe = ControlMessage::FancySubscribePush(mumble_tcp::FancySubscribePush {
            muted_channels: vec![7],
        });
        let (outer, payload) = to_canon(&subscribe).expect("live subscribe has a canon home");
        assert_eq!(outer, PUSH);
        let envelope = fancy::feature::PushEnvelope::decode(payload.as_slice()).unwrap();
        let Some(fancy::feature::push_envelope::Body::LiveSubscribe(live)) = envelope.body else {
            panic!("a live subscription is a LiveSubscribe");
        };
        assert_eq!(live.muted, vec![7], "and it still carries the whole set");
    }

    #[test]
    fn a_scheduled_message_goes_out_under_the_text_service() {
        // The gap this closes is the pchat_protocol lesson again: without a
        // text arm the schedule takes the PluginData relay, and Starling's
        // text service only reads a `TextEnvelope` under outer type 1005 - so
        // the panel would say "scheduled" over a frame that routed nowhere.
        let sent = ControlMessage::FancyScheduledMessage(mumble_tcp::FancyScheduledMessage {
            channel_id: vec![4],
            tree_id: vec![7],
            message: Some("stand-up in five".to_owned()),
            deliver_at: Some(1_723_200_000_000),
            ..Default::default()
        });
        let (outer, payload) = to_canon(&sent).expect("a schedule has a canon home");
        assert_eq!(outer, TEXT);

        let envelope = fancy::feature::TextEnvelope::decode(payload.as_slice())
            .expect("the server's own decode");
        let Some(fancy::feature::text_envelope::Body::Schedule(schedule)) = envelope.body else {
            panic!("expected a schedule");
        };
        assert_eq!(schedule.channels, vec![4]);
        assert_eq!(schedule.trees, vec![7]);
        assert_eq!(schedule.body, "stand-up in five");
        assert_eq!(schedule.deliver_at_ms, 1_723_200_000_000);
        assert!(
            schedule.schedule_id.is_empty(),
            "the id is the server's to assign"
        );
    }

    #[test]
    fn a_schedule_list_comes_back_as_the_rows_the_panel_renders() {
        let list = fancy::feature::TextEnvelope {
            body: Some(fancy::feature::text_envelope::Body::List(
                fancy::feature::ScheduleList {
                    messages: vec![fancy::feature::Scheduled {
                        schedule_id: "s-1".to_owned(),
                        channels: vec![4],
                        trees: Vec::new(),
                        body: "stand-up in five".to_owned(),
                        deliver_at_ms: 1_723_200_000_000,
                        creator: 9,
                        creator_cert: vec![0xab, 0xcd],
                        creator_name: "alice".to_owned(),
                        created_at_ms: 1_723_100_000_000,
                        status: fancy::feature::ScheduleStatus::SchedulePending as i32,
                    }],
                },
            )),
        };
        let back = from_canon(TEXT, &list.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyScheduledMessageListResponse(response) = back else {
            panic!("expected a schedule list");
        };
        let [row] = response.messages.as_slice() else {
            panic!("expected the one pending row");
        };
        assert_eq!(row.schedule_id.as_deref(), Some("s-1"));
        assert_eq!(row.channel_id, vec![4]);
        assert_eq!(row.message.as_deref(), Some("stand-up in five"));
        assert_eq!(row.deliver_at, Some(1_723_200_000_000));
        assert_eq!(row.creator_session, Some(9));
        assert_eq!(row.creator_hash.as_deref(), Some("abcd"));
        assert_eq!(row.creator_name.as_deref(), Some("alice"));
        assert_eq!(row.status, Some(0), "pending, in both vocabularies");
    }

    #[test]
    fn a_cancel_names_its_schedule_and_a_refusal_arrives_with_the_reason() {
        let sent =
            ControlMessage::FancyScheduledMessageCancel(mumble_tcp::FancyScheduledMessageCancel {
                schedule_id: Some("s-1".to_owned()),
            });
        let (outer, payload) = to_canon(&sent).expect("a cancel has a canon home");
        assert_eq!(outer, TEXT);
        let envelope = fancy::feature::TextEnvelope::decode(payload.as_slice())
            .expect("the server's own decode");
        let Some(fancy::feature::text_envelope::Body::Cancel(cancel)) = envelope.body else {
            panic!("expected a cancel");
        };
        assert_eq!(cancel.schedule_id, "s-1");

        // A refusal never stored anything, so its ack names no id - and the
        // client must see `None` rather than an id that never existed.
        let refusal = fancy::feature::TextEnvelope {
            body: Some(fancy::feature::text_envelope::Body::Ack(
                fancy::feature::ScheduleAck {
                    schedule_id: String::new(),
                    status: fancy::feature::ScheduleStatus::ScheduleRefused as i32,
                    reason: "a scheduled message needs a target channel".to_owned(),
                },
            )),
        };
        let back = from_canon(TEXT, &refusal.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyScheduledMessageAck(ack) = back else {
            panic!("expected an ack");
        };
        assert_eq!(ack.schedule_id, None);
        assert_eq!(ack.status, Some(3), "refused, in both vocabularies");
        assert_eq!(
            ack.reason.as_deref(),
            Some("a scheduled message needs a target channel")
        );
    }

    /// The canon body an audit query becomes.
    fn audit_body(query: mumble_tcp::FancyAuditQuery) -> fancy::feature::audit_envelope::Body {
        let (outer, payload) =
            to_canon(&ControlMessage::FancyAuditQuery(query)).expect("audit has a canon home");
        assert_eq!(outer, AUDIT);
        fancy::feature::AuditEnvelope::decode(payload.as_slice())
            .expect("our own envelope")
            .body
            .expect("a body")
    }

    #[test]
    fn an_audit_query_carries_its_filters_into_the_canon() {
        // Before this translation existed the tab's query was `ServerOnly` with
        // no canon form, so the codec refused to send it at all: against
        // Starling the Audit tab produced silence, not an error.
        let body = audit_body(mumble_tcp::FancyAuditQuery {
            query_id: Some("q-1".to_owned()),
            categories: vec!["audit.ban".to_owned()],
            target_user_id: Some(7),
            since_ms: Some(100),
            until_ms: Some(200),
            limit: Some(25),
            severity: Some("notice".to_owned()),
            source: Some("server".to_owned()),
            channel_id: Some(0),
            text: Some("spam".to_owned()),
            ..Default::default()
        });
        let fancy::feature::audit_envelope::Body::Query(query) = body else {
            panic!("a search must become a Query");
        };
        assert_eq!(query.query_id, "q-1");
        assert_eq!(query.category, "audit.ban");
        assert_eq!(query.target_account, 7);
        assert_eq!(query.since_ms, 100);
        assert_eq!(query.until_ms, 200);
        assert_eq!(query.page.expect("a cursor").limit, 25);
        // Dropped here before, so the tab's filter rail did nothing.
        assert_eq!(query.severity, "notice");
        assert_eq!(query.source, "server");
        assert_eq!(query.target_channel, Some(0), "the root is a channel too");
        assert_eq!(query.text, "spam");
    }

    #[test]
    fn an_audit_entry_names_its_target_and_marks_its_own_actions() {
        let own = audit_entry(&fancy::feature::AuditRecord {
            action: "moved".to_owned(),
            actor: "Sebi".to_owned(),
            target_name: "Sebi".to_owned(),
            by_self: Some(true),
            ..Default::default()
        });
        assert_eq!(own.target_name.as_deref(), Some("Sebi"));
        assert_eq!(own.reason.as_deref(), Some("moved (self)"));
        let forced = audit_entry(&fancy::feature::AuditRecord {
            action: "moved".to_owned(),
            actor: "Sebi".to_owned(),
            target_name: "Sebi2".to_owned(),
            by_self: Some(false),
            ..Default::default()
        });
        assert_eq!(forced.target_name.as_deref(), Some("Sebi2"));
        assert_eq!(forced.reason.as_deref(), Some("moved"));
    }

    #[test]
    fn an_audit_entry_says_the_servers_severity() {
        let entry = audit_entry(&fancy::feature::AuditRecord {
            category: "audit.ban".to_owned(),
            severity: "warning".to_owned(),
            ..Default::default()
        });
        assert_eq!(entry.severity.as_deref(), Some("warning"));
        let older = audit_entry(&fancy::feature::AuditRecord::default());
        assert_eq!(older.severity, None, "an older server says nothing");
    }

    #[test]
    fn an_unlimited_query_asks_for_a_page_rather_than_none() {
        // proto3 cannot tell "no limit" from zero, and a zero forwarded as-is
        // is what made an unbounded query return a single row.
        let body = audit_body(mumble_tcp::FancyAuditQuery::default());
        let fancy::feature::audit_envelope::Body::Query(query) = body else {
            panic!("a search must become a Query");
        };
        assert_eq!(query.page.expect("a cursor").limit, AUDIT_DEFAULT_LIMIT);

        // And a client asking for more than the server will give is clamped
        // here rather than being silently given less than it asked for.
        let body = audit_body(mumble_tcp::FancyAuditQuery {
            limit: Some(10_000),
            ..Default::default()
        });
        let fancy::feature::audit_envelope::Body::Query(query) = body else {
            panic!("a search must become a Query");
        };
        assert_eq!(query.page.expect("a cursor").limit, AUDIT_MAX_LIMIT);
    }

    #[test]
    fn a_chain_verification_is_its_own_canon_body() {
        // Not a search with a flag on it: a verify reads every row and a search
        // reads a page, so they are separated on the wire.
        let body = audit_body(mumble_tcp::FancyAuditQuery {
            query_id: Some("v-1".to_owned()),
            verify_chain: Some(true),
            ..Default::default()
        });
        let fancy::feature::audit_envelope::Body::Verify(verify) = body else {
            panic!("verify_chain must become a Verify");
        };
        assert_eq!(verify.query_id, "v-1");
    }

    #[test]
    fn a_snapshot_ask_and_its_answer_cross_the_canon_unchanged() {
        let ask = fancy::feature::SnapshotQuery {
            entry_id: "0192-abc".to_owned(),
            query_id: "s-1".to_owned(),
        };
        let (outer, payload) = to_canon(&ControlMessage::FancyAuditSnapshotQuery(ask.clone()))
            .expect("a snapshot ask has a canon home");
        assert_eq!(outer, AUDIT);
        let envelope = fancy::feature::AuditEnvelope::decode(payload.as_slice()).expect("decodes");
        assert_eq!(
            envelope.body,
            Some(fancy::feature::audit_envelope::Body::SnapshotQuery(ask))
        );

        let kept = fancy::feature::ProfileSnapshot {
            entry_id: "0192-abc".to_owned(),
            query_id: "s-1".to_owned(),
            found: true,
            kind: "comment".to_owned(),
            mime: "text/html".to_owned(),
            body: b"<b>hi</b>".to_vec(),
            original_size: 9,
            stored_size: 9,
        };
        let reply = fancy::feature::AuditEnvelope {
            body: Some(fancy::feature::audit_envelope::Body::Snapshot(kept.clone())),
        };
        let decoded = from_canon(AUDIT, &reply.encode_to_vec())
            .expect("decodable")
            .expect("a snapshot is translated");
        let ControlMessage::FancyAuditSnapshot(back) = decoded else {
            panic!("a ProfileSnapshot must become a FancyAuditSnapshot");
        };
        assert_eq!(back, kept);
    }

    #[test]
    fn a_voice_support_question_and_its_answer_cross_the_canon_unchanged() {
        let ask = fancy::files::VoiceSupportQuery {
            request_id: "v-1".to_owned(),
        };
        let (outer, payload) = to_canon(&ControlMessage::FancyVoiceSupportQuery(ask.clone()))
            .expect("a voice support question has a canon home");
        assert_eq!(outer, FILES);
        let envelope = fancy::files::FilesEnvelope::decode(payload.as_slice()).expect("decodes");
        assert_eq!(
            envelope.body,
            Some(fancy::files::files_envelope::Body::VoiceQuery(ask))
        );

        let support = fancy::files::VoiceSupport {
            request_id: String::new(),
            available: true,
            max_seconds: 120,
            max_bytes: 2 * 1024 * 1024,
        };
        let pushed = fancy::files::FilesEnvelope {
            body: Some(fancy::files::files_envelope::Body::VoiceSupport(
                support.clone(),
            )),
        };
        let decoded = from_canon(FILES, &pushed.encode_to_vec())
            .expect("decodable")
            .expect("an answer is translated");
        let ControlMessage::FancyVoiceSupport(back) = decoded else {
            panic!("a VoiceSupport must become a FancyVoiceSupport");
        };
        assert_eq!(back, support);
    }

    #[test]
    fn an_invite_request_goes_out_whole_and_only_answers_come_back() {
        use fancy::invites::{InviteCreate, InviteSupport, InvitesEnvelope, invites_envelope};

        let ask = InvitesEnvelope {
            body: Some(invites_envelope::Body::Create(InviteCreate {
                request_id: "i-1".to_owned(),
                channel_id: 4,
                max_age_s: 3600,
                max_uses: 2,
            })),
        };
        let (outer, payload) = to_canon(&ControlMessage::FancyInvitesRequest(ask.clone()))
            .expect("an invite request has a canon home");
        assert_eq!(outer, INVITES);
        assert_eq!(
            InvitesEnvelope::decode(payload.as_slice()).expect("decodes"),
            ask
        );

        let answer = InvitesEnvelope {
            body: Some(invites_envelope::Body::Support(InviteSupport {
                request_id: "i-2".to_owned(),
                available: true,
                may_create: true,
                ..InviteSupport::default()
            })),
        };
        let decoded = from_canon(INVITES, &answer.encode_to_vec())
            .expect("decodable")
            .expect("an answer is translated");
        let ControlMessage::FancyInvites(back) = decoded else {
            panic!("an invites answer must become FancyInvites");
        };
        assert_eq!(back, answer);

        // A request coming the other way is nothing this client answers.
        assert!(
            from_canon(INVITES, &ask.encode_to_vec())
                .expect("decodable")
                .is_none()
        );
    }

    #[test]
    fn a_gif_support_question_and_its_answer_cross_the_canon_unchanged() {
        let ask = fancy::media::GifSupportQuery {
            request_id: "g-1".to_owned(),
        };
        let (outer, payload) = to_canon(&ControlMessage::FancyGifSupportQuery(ask.clone()))
            .expect("a support question has a canon home");
        assert_eq!(outer, GIFS);
        let envelope = fancy::media::GifsEnvelope::decode(payload.as_slice()).expect("decodes");
        assert_eq!(
            envelope.body,
            Some(fancy::media::gifs_envelope::Body::SupportQuery(ask.clone()))
        );

        let support = fancy::media::GifSupport {
            request_id: "g-1".to_owned(),
            available: true,
            media_base: "https://chat.example.org/gif?".to_owned(),
            provider: "klipy".to_owned(),
        };
        let reply = fancy::media::GifsEnvelope {
            body: Some(fancy::media::gifs_envelope::Body::Support(support.clone())),
        };
        let decoded = from_canon(GIFS, &reply.encode_to_vec())
            .expect("decodable")
            .expect("an answer is translated");
        let ControlMessage::FancyGifSupport(back) = decoded else {
            panic!("a GifSupport must become a FancyGifSupport");
        };
        assert_eq!(back, support);

        // The question coming the other way is nothing this client answers.
        let echoed = fancy::media::GifsEnvelope {
            body: Some(fancy::media::gifs_envelope::Body::SupportQuery(ask)),
        };
        assert!(
            from_canon(GIFS, &echoed.encode_to_vec())
                .expect("decodable")
                .is_none()
        );
    }

    #[test]
    fn a_page_comes_back_correlated_to_the_query_that_asked_for_it() {
        // The store drops any response whose `queryId` is not the one it last
        // sent, so a page that loses the id is a page the tab never renders -
        // indistinguishable, on screen, from a server that answered nothing.
        let envelope = fancy::feature::AuditEnvelope {
            body: Some(fancy::feature::audit_envelope::Body::Page(
                fancy::feature::Page {
                    query_id: "q-9".to_owned(),
                    records: vec![fancy::feature::AuditRecord {
                        id: "0192-abc".to_owned(),
                        at_ms: 1_700_000_000_000,
                        category: "audit.ban".to_owned(),
                        action: "issued".to_owned(),
                        actor: "SuperUser".to_owned(),
                        detail: "spam".to_owned(),
                        entry_hash: "deadbeef".to_owned(),
                        target_account: 7,
                        target_channel: 3,
                        has_snapshot: true,
                        severity: "warning".to_owned(),
                        target_name: String::new(),
                        by_self: None,
                    }],
                    page: Some(fancy::wire::PageInfo {
                        more: true,
                        ..Default::default()
                    }),
                },
            )),
        };

        let decoded = from_canon(AUDIT, &envelope.encode_to_vec())
            .expect("decodable")
            .expect("a page is translated");
        let ControlMessage::FancyAuditResponse(response) = decoded else {
            panic!("a Page must become a FancyAuditResponse");
        };
        assert_eq!(response.query_id.as_deref(), Some("q-9"));
        assert_eq!(response.has_more, Some(true));
        assert_eq!(response.entries.len(), 1);

        let entry = &response.entries[0];
        assert_eq!(entry.category.as_deref(), Some("audit.ban"));
        assert_eq!(entry.actor_name.as_deref(), Some("SuperUser"));
        assert_eq!(entry.target_user_id, Some(7));
        assert_eq!(entry.channel_id, Some(3));
        // The verb has to survive: the table shows it, and a row that says
        // "audit.ban" without "issued" has lost what happened.
        assert_eq!(entry.reason.as_deref(), Some("issued"));
        // The results drawer offers the kept avatar or comment only when this
        // says there is one.
        assert!(
            entry
                .detail_json
                .as_deref()
                .is_some_and(|json| json.contains("\"has_snapshot\":true"))
        );
        assert!(entry.id.is_some_and(|id| id > 0 && id < 1 << 53));
        assert!(
            entry
                .detail_json
                .as_deref()
                .unwrap_or_default()
                .contains("spam")
        );
    }

    #[test]
    fn a_verify_result_becomes_the_chain_status_the_card_renders() {
        for (intact, checked) in [(true, 12_u64), (false, 4)] {
            let envelope = fancy::feature::AuditEnvelope {
                body: Some(fancy::feature::audit_envelope::Body::VerifyResult(
                    fancy::feature::VerifyResult {
                        intact,
                        checked,
                        broken_at: if intact {
                            String::new()
                        } else {
                            "0192-x".to_owned()
                        },
                        query_id: "v-2".to_owned(),
                    },
                )),
            };
            let decoded = from_canon(AUDIT, &envelope.encode_to_vec())
                .expect("decodable")
                .expect("a verify result is translated");
            let ControlMessage::FancyAuditResponse(response) = decoded else {
                panic!("a VerifyResult must become a FancyAuditResponse");
            };
            assert_eq!(response.query_id.as_deref(), Some("v-2"));
            assert_eq!(response.chain_ok, Some(intact));
            assert_eq!(response.chain_height, Some(checked));
            // The card prints this verbatim on a break and hides it otherwise.
            assert_eq!(response.chain_error.is_some(), !intact);
        }
    }

    #[test]
    fn a_config_carries_the_chain_height_the_card_shows_before_any_verify() {
        let envelope = fancy::feature::AuditEnvelope {
            body: Some(fancy::feature::audit_envelope::Body::Config(
                fancy::feature::Config {
                    enabled: true,
                    categories: vec!["audit.ban".to_owned(), "audit.move".to_owned()],
                    retention_days: 30,
                    chain_height: 41,
                    profile_history: 3,
                },
            )),
        };
        let decoded = from_canon(AUDIT, &envelope.encode_to_vec())
            .expect("decodable")
            .expect("a config is translated");
        let ControlMessage::FancyAuditConfig(config) = decoded else {
            panic!("a Config must become a FancyAuditConfig");
        };
        assert_eq!(config.chain_height, Some(41));
        // Starling has no SQL sandbox; offering the editor would be offering a
        // mode every use of which is refused.
        assert_eq!(config.advanced_sql_available, Some(false));
        assert!(
            config
                .settings
                .iter()
                .any(|s| s.key.as_deref() == Some("audit.retention_days")
                    && s.value.as_deref() == Some("30"))
        );
        let categories = config
            .settings
            .iter()
            .find(|s| s.key.as_deref() == Some("audit.categories"))
            .expect("a categories row");
        assert_eq!(categories.r#type.as_deref(), Some("list"));
        assert_eq!(categories.options, ["audit.ban", "audit.move"]);
        assert_eq!(categories.value.as_deref(), Some("audit.ban,audit.move"));
    }

    #[test]
    fn a_stroke_keeps_its_colour_across_both_conversions() {
        assert_eq!(packed_colour(&css_colour(0x00ff_8800)), 0x00ff_8800);
        // A malformed colour renders black rather than losing the stroke.
        assert_eq!(packed_colour("not-a-colour"), 0);
    }

    #[test]
    fn a_packed_colour_becomes_the_css_the_canon_asks_for() {
        assert_eq!(css_colour(0x00ff_8800), "#ff8800");
        // The high byte is not part of the colour; a stroke that let it through
        // would render as a seven-digit string nothing parses.
        assert_eq!(css_colour(0xff00_0000), "#000000");
    }

    #[test]
    fn a_record_get_rides_the_userdata_envelope() {
        let (outer, payload) = to_canon(&ControlMessage::FancyAccountRecordGet(
            fancy::domain::RecordGet {
                request_id: "r-1".to_owned(),
                key: "livedoc/sidebar".to_owned(),
            },
        ))
        .expect("a canon form");

        assert_eq!(outer, USERDATA);
        let envelope =
            fancy::domain::UserdataEnvelope::decode(payload.as_slice()).expect("an envelope");
        let Some(fancy::domain::userdata_envelope::Body::RecordGet(get)) = envelope.body else {
            panic!("expected a record get");
        };
        assert_eq!(get.key, "livedoc/sidebar");
        assert_eq!(
            get.request_id, "r-1",
            "the correlation is what tells one in-flight read from another"
        );
    }

    #[test]
    fn a_record_put_carries_its_bytes_and_its_removal_flag() {
        let (outer, payload) = to_canon(&ControlMessage::FancyAccountRecordPut(
            fancy::domain::RecordPut {
                request_id: "r-2".to_owned(),
                key: "calendar".to_owned(),
                value: b"{}".to_vec(),
                remove: true,
            },
        ))
        .expect("a canon form");

        assert_eq!(outer, USERDATA);
        let envelope =
            fancy::domain::UserdataEnvelope::decode(payload.as_slice()).expect("an envelope");
        let Some(fancy::domain::userdata_envelope::Body::RecordPut(put)) = envelope.body else {
            panic!("expected a record put");
        };
        assert_eq!(put.value, b"{}");
        assert!(
            put.remove,
            "a removal that arrived as a write would store an empty document              instead of dropping the key"
        );
    }

    #[test]
    fn a_record_comes_back_as_the_variant_that_carries_it() {
        let answer = fancy::domain::UserdataEnvelope {
            body: Some(fancy::domain::userdata_envelope::Body::Record(
                fancy::domain::Record {
                    request_id: "r-1".to_owned(),
                    key: "livedoc/sidebar".to_owned(),
                    value: b"{\"sections\":[]}".to_vec(),
                    found: true,
                    updated_at_ms: 42,
                    refused: None,
                },
            )),
        };

        let back = from_canon(USERDATA, &answer.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyAccountRecord(record) = back else {
            panic!("expected a record back");
        };
        assert!(record.found);
        assert_eq!(record.value, b"{\"sections\":[]}");
        assert_eq!(record.updated_at_ms, 42);
    }

    #[test]
    fn a_refusal_survives_the_trip_so_the_client_can_tell_it_from_an_empty_library() {
        // The distinction the whole store turns on: a record that is simply
        // not there yet is a normal first run, and a refusal is not.
        let refused = fancy::domain::UserdataEnvelope {
            body: Some(fancy::domain::userdata_envelope::Body::Record(
                fancy::domain::Record {
                    request_id: "r-1".to_owned(),
                    key: "livedoc/sidebar".to_owned(),
                    refused: Some(fancy::wire::Refusal {
                        kind: fancy::wire::refusal::Kind::Permission as i32,
                        detail: "records are kept per account".to_owned(),
                        retry_after_ms: 0,
                    }),
                    ..Default::default()
                },
            )),
        };

        let back = from_canon(USERDATA, &refused.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyAccountRecord(record) = back else {
            panic!("expected a record back");
        };
        assert!(!record.found);
        assert_eq!(
            record.refused.expect("a refusal").kind,
            fancy::wire::refusal::Kind::Permission as i32
        );
    }

    #[test]
    fn a_key_listing_comes_back_whole() {
        let answer = fancy::domain::UserdataEnvelope {
            body: Some(fancy::domain::userdata_envelope::Body::RecordKeys(
                fancy::domain::RecordKeys {
                    request_id: "r-3".to_owned(),
                    keys: vec!["livedoc/sidebar".to_owned(), "livedoc/sources".to_owned()],
                    refused: None,
                },
            )),
        };

        let back = from_canon(USERDATA, &answer.encode_to_vec())
            .unwrap()
            .expect("decodes");
        let ControlMessage::FancyAccountRecordKeys(keys) = back else {
            panic!("expected keys back");
        };
        assert_eq!(keys.keys.len(), 2);
    }
}
