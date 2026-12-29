//! Plain data handed to the apps, converted from mtrx-core's types. IDs are
//! strings; times are `Date` (Swift) and `Instant` (Kotlin).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mtrx_core::{self as core, UserId};

use crate::{Disappearance, TextBlock};

/// Whether the server is reachable and still accepts the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectionState {
    Online,
    /// The server is unreachable; sync retries until it answers. Messages
    /// wait in the send queue meanwhile.
    Offline,
    /// The server no longer accepts the session (it expired or was signed
    /// out elsewhere): call `Session.forget()` and sign in again.
    SignedOut,
}

impl From<core::Connection> for ConnectionState {
    fn from(connection: core::Connection) -> Self {
        match connection {
            core::Connection::Online => Self::Online,
            core::Connection::Offline => Self::Offline,
            core::Connection::SignedOut => Self::SignedOut,
        }
    }
}

/// Who may join a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum JoinRule {
    /// Only invited people.
    Invite,
    /// Anyone may ask; members let them in.
    Knock,
    /// Members of the spaces it is in.
    SpaceMembers,
    Public,
}

impl From<core::JoinRule> for JoinRule {
    fn from(rule: core::JoinRule) -> Self {
        match rule {
            core::JoinRule::Invite => Self::Invite,
            core::JoinRule::Knock => Self::Knock,
            core::JoinRule::SpaceMembers => Self::SpaceMembers,
            core::JoinRule::Public => Self::Public,
        }
    }
}

impl From<JoinRule> for core::JoinRule {
    fn from(rule: JoinRule) -> Self {
        match rule {
            JoinRule::Invite => Self::Invite,
            JoinRule::Knock => Self::Knock,
            JoinRule::SpaceMembers => Self::SpaceMembers,
            JoinRule::Public => Self::Public,
        }
    }
}

/// A join rule a room's settings offer, with its words.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct JoinRuleChoice {
    pub rule: JoinRule,
    /// As the menu names it: "Invited people", "Ask to join", "Space
    /// members", "Anyone".
    pub title: String,
    /// As a room's facts say it: "Private: by invitation"…
    pub fact: String,
}

impl From<core::JoinRule> for JoinRuleChoice {
    fn from(rule: core::JoinRule) -> Self {
        Self {
            rule: rule.into(),
            title: rule.title().to_owned(),
            fact: rule.fact().to_owned(),
        }
    }
}

/// Our membership of a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Membership {
    Joined,
    Invited,
    /// We asked to join, and wait to be let in.
    Asked,
}

impl From<core::Membership> for Membership {
    fn from(membership: core::Membership) -> Self {
        match membership {
            core::Membership::Joined => Self::Joined,
            core::Membership::Invited => Self::Invited,
            core::Membership::Asked => Self::Asked,
        }
    }
}

impl From<Membership> for core::Membership {
    fn from(membership: Membership) -> Self {
        match membership {
            Membership::Joined => Self::Joined,
            Membership::Invited => Self::Invited,
            Membership::Asked => Self::Asked,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RoomKind {
    Room,
    Space,
    /// A direct chat with one person.
    Direct,
}

/// One entry of the room list.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RoomSummary {
    /// `!…:server`; pass it to `Session.timeline`.
    pub id: String,
    pub name: String,
    /// `mxc://` URI, for `Session.avatar`. For a direct chat without its own
    /// picture, the other person's.
    pub avatar_url: Option<String>,
    pub topic: crate::Topic,
    pub kind: RoomKind,
    /// Joined, or invited and not joined yet. Rooms asked to join are not
    /// listed: `RoomLists.membership`.
    pub membership: Membership,
    pub encrypted: bool,
    pub unread_messages: u64,
    pub unread_mentions: u64,
    pub unread_notifications: u64,
    pub last_activity: Option<SystemTime>,
    /// For a direct chat, the other person.
    pub direct_user: Option<User>,
    /// The room's address, e.g. `#ice-sheets:example.org`.
    pub alias: Option<String>,
    pub joined_members: u64,
    /// Who may join.
    pub join_rule: JoinRule,
    /// Who may join, in words: "Public: anyone can join"…
    pub join_rule_fact: String,
    /// Event IDs of its pinned messages, first pinned first.
    #[uniffi(default)]
    pub pinned: Vec<String>,
    /// What we may do in it.
    pub rights: crate::Rights,
    /// Muted (its own mode is Mute), for a time or not; as `RoomLists`
    /// give it, false elsewhere.
    #[uniffi(default)]
    pub muted: bool,
}

impl From<&core::RoomSummary> for RoomSummary {
    fn from(room: &core::RoomSummary) -> Self {
        Self {
            id: room.id.to_string(),
            name: room.name.clone(),
            avatar_url: room.avatar.as_ref().map(ToString::to_string),
            topic: crate::Topic::from(&room.topic),
            kind: match room.kind {
                core::RoomKind::Room => RoomKind::Room,
                core::RoomKind::Space => RoomKind::Space,
                core::RoomKind::Direct => RoomKind::Direct,
            },
            membership: room.membership.into(),
            encrypted: room.encrypted,
            unread_messages: room.unread_messages,
            unread_mentions: room.unread_mentions,
            unread_notifications: room.unread_notifications,
            last_activity: room.last_activity,
            direct_user: room.direct_user.as_ref().map(User::from),
            alias: room.alias.clone(),
            joined_members: room.joined_members,
            join_rule: room.join_rule.into(),
            join_rule_fact: room.join_rule.fact().to_owned(),
            pinned: room.pinned.iter().map(ToString::to_string).collect(),
            rights: room.rights.into(),
            muted: false,
        }
    }
}

/// Someone: their user ID, with their name and picture as far as known.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct User {
    /// `@user:server`.
    pub user_id: String,
    /// Display name, if they set one.
    pub name: Option<String>,
    /// `mxc://` URI, for `Session.avatar`.
    pub avatar_url: Option<String>,
    /// What to call them: their name, else their user ID's localpart.
    pub display_name: String,
}

impl From<&core::User> for User {
    fn from(user: &core::User) -> Self {
        Self {
            user_id: user.id.to_string(),
            name: user.name.clone(),
            avatar_url: user.avatar.as_ref().map(ToString::to_string),
            display_name: user.display_name(),
        }
    }
}

impl TryFrom<&User> for core::User {
    type Error = crate::MtrxError;

    /// Back, for the apps' tests; `display_name` is worked out again.
    fn try_from(user: &User) -> Result<Self, crate::MtrxError> {
        Ok(Self {
            id: crate::error::user_id(&user.user_id)?,
            name: user.name.clone(),
            avatar: user.avatar_url.clone().map(Into::into),
        })
    }
}

/// One row of a timeline as shown: messages grouped by sender, runs of state
/// events in one line.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TimelineRow {
    /// Unique in the timeline and stable while the row stays (also when a
    /// sent message's local echo becomes the server's event): use it as the
    /// row's identity in lists. A summary has its first event's.
    pub id: String,
    pub content: RowContent,
}

// Nearly all rows are messages, so boxing would only add indirection.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum RowContent {
    /// The room's beginning; back-pagination reached it.
    Start,
    /// The first event of a new day follows.
    Day { date: SystemTime },
    /// Everything below was not read yet.
    ReadMarker,
    /// A run of state events (joins, renames, ...) in one line, e.g. "alice
    /// created and configured the room · bob joined".
    Summary { text: String },
    /// A message, or a deleted or undecryptable one.
    Message {
        event: TimelineEvent,
        /// Starts a group of messages by one sender.
        first_in_group: bool,
        /// Show the sender's name above it and their avatar beside it: the
        /// first of a group by someone else, outside direct chats.
        show_sender: bool,
        /// Someone else's message outside a direct chat: the avatars'
        /// column is on its left.
        avatar_column: bool,
        /// Undecryptable while message keys arrive: it may decrypt
        /// meanwhile ("Decrypting…").
        decrypting: bool,
        /// What holding it offers, in the menu's order.
        actions: Vec<MessageAction>,
    },
}

/// What can be done with a message, in the menu's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum MessageAction {
    /// Add (or remove) a reaction: `Timeline.react`.
    React,
    /// Answer it: `Timeline.reply`.
    Reply,
    /// Copy its text (`Message.body`).
    Copy,
    /// Show its text to select from.
    SelectText,
    /// Change its text: `Timeline.edit`.
    Edit,
    /// Pin it, or unpin it: `Session.setPinned`.
    Pin,
    Unpin,
    /// Delete it for everyone: `Timeline.delete`.
    Delete,
    /// Report it to our server's administrators: `Session.reportMessage`.
    Report,
    /// Send it again after the server refused it: `Timeline.retry`.
    Retry,
    /// Take it out of the send queue (sending, waiting or refused), its
    /// text back in the composer: `Timeline.unsend`.
    Unsend,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TimelineEvent {
    /// The server's ID; `None` while a message we sent is not sent yet.
    pub event_id: Option<String>,
    /// Their name and picture arrive in a later update when not yet known.
    pub sender: User,
    pub timestamp: SystemTime,
    /// We sent it.
    pub own: bool,
    pub content: EventContent,
    pub send_state: SendState,
    /// We may edit it (our own text message): `Timeline.edit`.
    #[uniffi(default)]
    pub editable: bool,
    /// Others whose read receipt is on this event: they read up to here.
    /// Moved off state events to the message before, as the desktop shows
    /// them. Names and avatars arrive in a later update when not yet known.
    #[uniffi(default)]
    pub read_by: Vec<User>,
    /// For `EventContent.unableToDecrypt`, why, as far as known.
    #[uniffi(default)]
    pub utd_cause: Option<UtdCause>,
    /// It disappears once read, as its sender marked it: an hourglass by
    /// its time, its words in its menu.
    #[uniffi(default)]
    pub disappear: Option<Disappearance>,
}

/// Why a message could not be decrypted (the SDK's best guess).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum UtdCause {
    /// The key is missing, without a known reason: it may still arrive
    /// (from the key backup, or the sender's device).
    Unknown,
    /// Sent before we joined the room; its key was not shared with us.
    SentBeforeWeJoined,
    /// The sender's identity was verified before but has changed since.
    VerificationViolation,
    /// The sender's device is not signed by its owner.
    UnsignedDevice,
    /// The sender's device is unknown (deleted, say).
    UnknownDevice,
    /// Sent before this device existed, and the account has no key backup.
    HistoricalMessageAndBackupIsDisabled,
    /// Sent before this device existed; the key backup can be used once this
    /// device is verified.
    HistoricalMessageAndDeviceIsUnverified,
    /// The sender withheld the key as this device is not verified or
    /// insecure.
    WithheldForUnverifiedOrInsecureDevice,
    /// The sender did not, or could not, share the key with this device.
    WithheldBySender,
}

impl From<core::UtdCause> for UtdCause {
    fn from(cause: core::UtdCause) -> Self {
        match cause {
            core::UtdCause::Unknown => Self::Unknown,
            core::UtdCause::SentBeforeWeJoined => Self::SentBeforeWeJoined,
            core::UtdCause::VerificationViolation => Self::VerificationViolation,
            core::UtdCause::UnsignedDevice => Self::UnsignedDevice,
            core::UtdCause::UnknownDevice => Self::UnknownDevice,
            core::UtdCause::HistoricalMessageAndBackupIsDisabled => {
                Self::HistoricalMessageAndBackupIsDisabled
            }
            core::UtdCause::HistoricalMessageAndDeviceIsUnverified => {
                Self::HistoricalMessageAndDeviceIsUnverified
            }
            core::UtdCause::WithheldForUnverifiedOrInsecureDevice => {
                Self::WithheldForUnverifiedOrInsecureDevice
            }
            core::UtdCause::WithheldBySender => Self::WithheldBySender,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SendState {
    Sent,
    Sending,
    /// Not sent because the server is unreachable; sent once it is back.
    Waiting,
    /// The server refused it: `Timeline.retry` or `Timeline.unsend` it.
    /// Later messages wait until then.
    Failed {
        error: String,
    },
}

/// Everyone who reacted to a message with one key.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Reaction {
    /// Usually an emoji.
    pub key: String,
    pub count: u64,
    /// We reacted with it: `Timeline.react` with it removes ours.
    pub by_us: bool,
    /// Who reacted, us included, in the order they did.
    pub senders: Vec<User>,
}

/// The message a reply answers, as quoted above the reply.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReplyQuote {
    /// The original's event ID: `TimelineEvent.eventId` of its row once
    /// loaded in the timeline.
    pub event_id: String,
    pub state: QuoteState,
    /// The original's sender, once loaded.
    pub sender: Option<User>,
    /// The original's kind once loaded, if it is a message (`None` if it was
    /// deleted, or is a poll, say).
    pub kind: Option<MessageKind>,
    /// Its text on one line, shortened, once loaded: for a file its name
    /// (or caption); "Message deleted" or "…" if it is no message.
    pub body: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum QuoteState {
    /// Being fetched from the server; the quote updates by itself.
    Loading,
    Loaded,
    /// Not available to us, e.g. sent before we joined, or no such event.
    Failed,
}

// Most events are messages, so boxing would only add indirection.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EventContent {
    Message {
        message: Message,
    },
    /// Deleted.
    Redacted,
    /// Encrypted, and no key (yet). Keys may still arrive.
    UnableToDecrypt,
    Membership {
        user_id: String,
        name: Option<String>,
        change: MembershipChange,
    },
    DisplayNameChange {
        user_id: String,
        new_name: Option<String>,
    },
    /// A state event shown only by its type, e.g. `m.room.topic`.
    OtherState {
        event_type: String,
    },
    /// An event shown only by a description, e.g. `poll`.
    Other {
        description: String,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Message {
    pub kind: MessageKind,
    /// The text, without formatting. Math keeps its LaTeX source. For
    /// copying, selecting and screen readers; draw `text`.
    pub body: String,
    pub edited: bool,
    /// The file of an image, video, audio or file message.
    pub media: Option<Media>,
    /// Reactions, in the order they were first given.
    #[uniffi(default)]
    pub reactions: Vec<Reaction>,
    /// The message this one answers.
    #[uniffi(default)]
    pub reply_to: Option<ReplyQuote>,
    /// The text as sent, unformatted: for our messages, the Markdown typed.
    /// An edit starts from it.
    #[uniffi(default)]
    pub raw_body: String,
    /// What its text shows, formatted. Empty for a file without a caption.
    /// An emote starts with the sender's name, and all its runs are italic.
    #[uniffi(default)]
    pub text: Vec<TextBlock>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MessageKind {
    Text,
    Notice,
    Emote,
    Image,
    Video,
    Audio,
    File,
    Location,
    Other,
}

/// A file sent in a message. Pass it to `Session.media_preview`,
/// `Session.audio_file` or `Room.download`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Media {
    pub kind: MediaKind,
    pub filename: String,
    /// In bytes.
    pub size: Option<u64>,
    pub mimetype: Option<String>,
    /// In pixels, for images and videos: lay out before the image loads.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Where the file is (and its decryption key): opaque, for the library.
    pub source: String,
    /// Audio and video: as sent.
    #[uniffi(default)]
    pub duration: Option<Duration>,
    /// [`Media::duration`] as a player shows it: "0:42".
    #[uniffi(default)]
    pub duration_label: Option<String>,
    /// A voice message: its file name means nothing.
    #[uniffi(default)]
    pub voice: bool,
    /// Audio: the sender's waveform, `WAVEFORM_BARS` (40) values from 0 to
    /// 1; empty if none.
    #[uniffi(default)]
    pub waveform: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MembershipChange {
    Joined,
    Left,
    Invited,
    InvitationAccepted,
    InvitationRejected,
    InvitationRevoked,
    Kicked,
    Banned,
    Unbanned,
    Knocked,
    Other,
}

impl TimelineRow {
    /// `row` as shown to us, `own`.
    pub(crate) fn new(row: &core::Row, own: &UserId) -> Self {
        let (id, content) = match row {
            core::Row::Start => ("start".into(), RowContent::Start),
            core::Row::Day(date) => (
                // One per day.
                format!(
                    "day-{}",
                    date.duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                ),
                RowContent::Day { date: *date },
            ),
            core::Row::ReadMarker => ("read-marker".into(), RowContent::ReadMarker),
            core::Row::Summary { id, text } => {
                (id.clone(), RowContent::Summary { text: text.clone() })
            }
            core::Row::Message(row) => (
                row.event.id.clone(),
                RowContent::Message {
                    event: TimelineEvent::new(&row.event, own),
                    first_in_group: row.first_in_group,
                    show_sender: row.show_sender,
                    avatar_column: row.avatar_column,
                    decrypting: row.decrypting,
                    actions: row
                        .actions
                        .iter()
                        .map(|a| MessageAction::from(*a))
                        .collect(),
                },
            ),
        };
        Self { id, content }
    }
}

impl From<core::MessageAction> for MessageAction {
    fn from(action: core::MessageAction) -> Self {
        match action {
            core::MessageAction::React => Self::React,
            core::MessageAction::Reply => Self::Reply,
            core::MessageAction::Copy => Self::Copy,
            core::MessageAction::SelectText => Self::SelectText,
            core::MessageAction::Edit => Self::Edit,
            core::MessageAction::Pin => Self::Pin,
            core::MessageAction::Unpin => Self::Unpin,
            core::MessageAction::Delete => Self::Delete,
            core::MessageAction::Report => Self::Report,
            core::MessageAction::Retry => Self::Retry,
            core::MessageAction::Unsend => Self::Unsend,
        }
    }
}

impl TimelineEvent {
    /// `event` as shown to us, `own`.
    pub(crate) fn new(event: &core::Event, own: &UserId) -> Self {
        Self {
            event_id: event.event_id.as_ref().map(ToString::to_string),
            sender: User::from(&event.sender),
            timestamp: event.timestamp,
            own: event.own,
            content: EventContent::new(&event.content, &event.sender, own),
            send_state: match &event.send_state {
                core::SendState::Sent => SendState::Sent,
                core::SendState::Sending => SendState::Sending,
                core::SendState::Waiting => SendState::Waiting,
                core::SendState::Failed(error) => SendState::Failed {
                    error: error.clone(),
                },
            },
            editable: event.editable,
            read_by: event.read_by.iter().map(User::from).collect(),
            utd_cause: event.utd_cause.map(UtdCause::from),
            disappear: (event.disappear).map(|d| Disappearance::new(d, event.own)),
        }
    }
}

impl From<&core::Reaction> for Reaction {
    fn from(reaction: &core::Reaction) -> Self {
        Self {
            key: reaction.key.clone(),
            count: reaction.count as u64,
            by_us: reaction.own,
            senders: reaction.by.iter().map(User::from).collect(),
        }
    }
}

impl From<&core::Reply> for ReplyQuote {
    fn from(reply: &core::Reply) -> Self {
        Self {
            event_id: reply.event_id.to_string(),
            state: if reply.failed {
                QuoteState::Failed
            } else if reply.preview.is_some() {
                QuoteState::Loaded
            } else {
                QuoteState::Loading
            },
            sender: reply.sender.as_ref().map(User::from),
            kind: reply.kind.map(message_kind),
            body: reply.preview.clone(),
        }
    }
}

impl EventContent {
    /// `content` from `sender`, as shown to us, `own`.
    fn new(content: &core::EventContent, sender: &core::User, own: &UserId) -> Self {
        match content {
            core::EventContent::Message(message) => Self::Message {
                message: Message::new(message, sender, own),
            },
            core::EventContent::Redacted => Self::Redacted,
            core::EventContent::UnableToDecrypt => Self::UnableToDecrypt,
            core::EventContent::Membership { user, name, change } => Self::Membership {
                user_id: user.to_string(),
                name: name.clone(),
                change: membership_change(*change),
            },
            core::EventContent::DisplayNameChange { user, new_name } => Self::DisplayNameChange {
                user_id: user.to_string(),
                new_name: new_name.clone(),
            },
            core::EventContent::Topic { .. } => Self::OtherState {
                event_type: "m.room.topic".into(),
            },
            core::EventContent::Pins(_) => Self::OtherState {
                event_type: "m.room.pinned_events".into(),
            },
            core::EventContent::OtherState { event_type } => Self::OtherState {
                event_type: event_type.clone(),
            },
            core::EventContent::Other { description } => Self::Other {
                description: description.clone(),
            },
        }
    }
}

impl Message {
    /// `message` from `sender`, as shown to us, `own`.
    fn new(message: &core::Message, sender: &core::User, own: &UserId) -> Self {
        Self {
            kind: message_kind(message.kind),
            body: message.document.to_plain_text(),
            edited: message.edited,
            media: message.media.as_ref().map(Media::from),
            reactions: message.reactions.iter().map(Reaction::from).collect(),
            reply_to: message.in_reply_to.as_ref().map(ReplyQuote::from),
            raw_body: message.body.clone(),
            text: crate::text::message_text(message, sender, own),
        }
    }
}

fn message_kind(kind: core::MessageKind) -> MessageKind {
    match kind {
        core::MessageKind::Text => MessageKind::Text,
        core::MessageKind::Notice => MessageKind::Notice,
        core::MessageKind::Emote => MessageKind::Emote,
        core::MessageKind::Image => MessageKind::Image,
        core::MessageKind::Video => MessageKind::Video,
        core::MessageKind::Audio => MessageKind::Audio,
        core::MessageKind::File => MessageKind::File,
        core::MessageKind::Location => MessageKind::Location,
        core::MessageKind::Other => MessageKind::Other,
    }
}

impl From<&core::Media> for Media {
    fn from(media: &core::Media) -> Self {
        Self {
            kind: media.kind.into(),
            filename: media.filename.clone(),
            size: media.size,
            mimetype: media.mimetype.clone(),
            width: media.width,
            height: media.height,
            source: serde_json::to_string(&media.source).expect("media sources serialize"),
            duration: media.duration,
            duration_label: media.duration.map(core::playback_time),
            voice: media.voice,
            waveform: media.waveform.clone(),
        }
    }
}

impl From<core::MediaKind> for MediaKind {
    fn from(kind: core::MediaKind) -> Self {
        match kind {
            core::MediaKind::Image => Self::Image,
            core::MediaKind::Video => Self::Video,
            core::MediaKind::Audio => Self::Audio,
            core::MediaKind::File => Self::File,
        }
    }
}

impl Media {
    /// The core's reference to the file, from [`Media::source`].
    pub(crate) fn media_ref(&self) -> Result<core::MediaRef, crate::MtrxError> {
        serde_json::from_str(&self.source).map_err(crate::MtrxError::invalid)
    }

    /// The core's message file.
    pub(crate) fn to_core(&self) -> Result<core::Media, crate::MtrxError> {
        Ok(core::Media {
            kind: match self.kind {
                MediaKind::Image => core::MediaKind::Image,
                MediaKind::Video => core::MediaKind::Video,
                MediaKind::Audio => core::MediaKind::Audio,
                MediaKind::File => core::MediaKind::File,
            },
            filename: self.filename.clone(),
            size: self.size,
            mimetype: self.mimetype.clone(),
            width: self.width,
            height: self.height,
            source: self.media_ref()?,
            duration: self.duration,
            voice: self.voice,
            waveform: self.waveform.clone(),
        })
    }
}

fn membership_change(change: core::MembershipChange) -> MembershipChange {
    match change {
        core::MembershipChange::Joined => MembershipChange::Joined,
        core::MembershipChange::Left => MembershipChange::Left,
        core::MembershipChange::Invited => MembershipChange::Invited,
        core::MembershipChange::InvitationAccepted => MembershipChange::InvitationAccepted,
        core::MembershipChange::InvitationRejected => MembershipChange::InvitationRejected,
        core::MembershipChange::InvitationRevoked => MembershipChange::InvitationRevoked,
        core::MembershipChange::Kicked => MembershipChange::Kicked,
        core::MembershipChange::Banned => MembershipChange::Banned,
        core::MembershipChange::Unbanned => MembershipChange::Unbanned,
        core::MembershipChange::Knocked => MembershipChange::Knocked,
        core::MembershipChange::Other => MembershipChange::Other,
    }
}

#[cfg(test)]
mod tests {
    use mtrx_format::Document;

    use crate::{BlockKind, TextRun, TextStyle};

    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    /// Us: Alice.
    fn own() -> core::OwnedUserId {
        "@alice:example.org".try_into().unwrap()
    }

    fn event(id: &str, content: core::EventContent) -> core::Event {
        core::Event {
            id: id.into(),
            key: core::EventKey::local(id),
            event_id: None,
            sender: core::User {
                id: "@alice:example.org".try_into().unwrap(),
                name: Some("Alice".into()),
                avatar: Some("mxc://example.org/alice".into()),
            },
            timestamp: at(1_700_000_000),
            own: true,
            editable: true,
            content,
            send_state: core::SendState::Sending,
            read_by: Vec::new(),
            utd_cause: None,
            disappear: None,
        }
    }

    #[test]
    fn undecryptable_events_say_why() {
        let mut undecryptable = event("a", core::EventContent::UnableToDecrypt);
        undecryptable.utd_cause = Some(core::UtdCause::SentBeforeWeJoined);
        let causes: Vec<_> = [undecryptable, event("b", core::EventContent::Redacted)]
            .iter()
            .map(|event| TimelineEvent::new(event, &own()))
            .map(|event| (event.content, event.utd_cause))
            .collect();
        assert_eq!(
            causes,
            [
                (
                    EventContent::UnableToDecrypt,
                    Some(UtdCause::SentBeforeWeJoined)
                ),
                (EventContent::Redacted, None),
            ]
        );
    }

    #[test]
    fn users_keep_what_is_set_and_are_named() {
        let mut bob = core::User {
            id: "@bob:example.org".try_into().unwrap(),
            name: Some("Bob".into()),
            avatar: None,
        };
        assert_eq!(
            User::from(&bob),
            User {
                user_id: "@bob:example.org".into(),
                name: Some("Bob".into()),
                avatar_url: None,
                display_name: "Bob".into(),
            }
        );
        bob.name = None;
        assert_eq!(User::from(&bob).display_name, "bob");
        assert_eq!(core::User::try_from(&User::from(&bob)).unwrap(), bob);
    }

    fn message(document: Document, media: Option<core::Media>) -> core::EventContent {
        core::EventContent::Message(core::Message {
            kind: if media.is_some() {
                core::MessageKind::Image
            } else {
                core::MessageKind::Text
            },
            body: "**raw** body".into(),
            document,
            edited: false,
            in_reply_to: None,
            reactions: Vec::new(),
            media,
        })
    }

    #[test]
    fn timeline_rows_have_unique_ids() {
        let message = core::MessageRow {
            event: event("b", core::EventContent::UnableToDecrypt),
            first_in_group: true,
            show_sender: false,
            avatar_column: false,
            decrypting: true,
            actions: vec![core::MessageAction::Delete],
        };
        let rows = [
            core::Row::Start,
            core::Row::Day(at(86_400)),
            core::Row::Summary {
                id: "a".into(),
                text: "bob joined".into(),
            },
            core::Row::ReadMarker,
            core::Row::Day(at(2 * 86_400)),
            core::Row::Message(message),
        ];
        let rows: Vec<_> = rows
            .iter()
            .map(|row| TimelineRow::new(row, &own()))
            .collect();
        let ids: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "start",
                "day-86400000",
                "a",
                "read-marker",
                "day-172800000",
                "b"
            ]
        );
        assert_eq!(
            rows[2].content,
            RowContent::Summary {
                text: "bob joined".into()
            }
        );
        let RowContent::Message {
            event,
            decrypting,
            actions,
            ..
        } = &rows[5].content
        else {
            panic!("not a message: {:?}", rows[5]);
        };
        assert_eq!(event.content, EventContent::UnableToDecrypt);
        assert!(decrypting);
        assert_eq!(actions, &[MessageAction::Delete]);
    }

    #[test]
    fn events_carry_plain_ids_and_text() {
        let event = TimelineEvent::new(
            &event("a", message(Document::from_html("<b>bold</b> text"), None)),
            &own(),
        );
        assert_eq!(event.sender.user_id, "@alice:example.org");
        assert_eq!(event.sender.display_name, "Alice");
        assert_eq!(
            event.sender.avatar_url.as_deref(),
            Some("mxc://example.org/alice")
        );
        assert_eq!(event.timestamp, at(1_700_000_000));
        assert_eq!(event.send_state, SendState::Sending);
        assert_eq!(
            event.content,
            EventContent::Message {
                message: Message {
                    kind: MessageKind::Text,
                    body: "bold text".into(),
                    edited: false,
                    media: None,
                    reactions: Vec::new(),
                    reply_to: None,
                    raw_body: "**raw** body".into(),
                    text: vec![TextBlock {
                        kind: BlockKind::Paragraph {
                            runs: vec![
                                TextRun::Text {
                                    text: "bold".into(),
                                    style: TextStyle {
                                        bold: true,
                                        ..TextStyle::default()
                                    },
                                    link: None,
                                },
                                plain(" text"),
                            ]
                        },
                        quotes: 0,
                        lists: 0,
                        marker: None,
                    }],
                }
            }
        );
    }

    fn plain(text: &str) -> TextRun {
        TextRun::Text {
            text: text.into(),
            style: TextStyle::default(),
            link: None,
        }
    }

    /// The runs of a message's only paragraph.
    fn runs(content: core::EventContent, sender: &core::User) -> Vec<TextRun> {
        let EventContent::Message { message } = EventContent::new(&content, sender, &own()) else {
            panic!("not a message");
        };
        match message.text.as_slice() {
            [
                TextBlock {
                    kind: BlockKind::Paragraph { runs },
                    ..
                },
            ] => runs.clone(),
            text => panic!("not one paragraph: {text:?}"),
        }
    }

    #[test]
    fn mentions_of_us_are_marked() {
        let alice = event("a", core::EventContent::Redacted).sender;
        let document = Document::from_html(
            r#"<a href="https://matrix.to/#/@alice:example.org">Alice</a> and <a href="https://matrix.to/#/@bob:example.org">Bob</a>"#,
        );
        let mention = |user_id: &str, name: &str, you| TextRun::Mention {
            user_id: user_id.into(),
            name: name.into(),
            style: TextStyle::default(),
            you,
        };
        assert_eq!(
            runs(message(document, None), &alice),
            [
                mention("@alice:example.org", "Alice", true),
                plain(" and "),
                mention("@bob:example.org", "Bob", false),
            ]
        );
    }

    #[test]
    fn an_emote_starts_with_its_sender_all_italic() {
        let alice = event("a", core::EventContent::Redacted).sender;
        let core::EventContent::Message(mut emote) =
            message(Document::from_html("waves at <code>you</code>"), None)
        else {
            unreachable!()
        };
        emote.kind = core::MessageKind::Emote;
        let italic = TextStyle {
            italic: true,
            ..TextStyle::default()
        };
        assert_eq!(
            runs(core::EventContent::Message(emote), &alice),
            [
                TextRun::Text {
                    text: "Alice waves at ".into(),
                    style: italic,
                    link: None,
                },
                TextRun::Code {
                    code: "you".into(),
                    style: italic,
                    link: None,
                },
            ]
        );
    }

    #[test]
    fn a_file_shows_text_only_with_a_caption() {
        let alice = event("a", core::EventContent::Redacted).sender;
        let file = core::Media {
            kind: core::MediaKind::Image,
            filename: "ice.png".into(),
            size: None,
            mimetype: None,
            width: None,
            height: None,
            source: core::MediaRef::plain("mxc://example.org/ice"),
            duration: None,
            voice: false,
            waveform: Vec::new(),
        };
        let text = |body: &str| {
            let content = core::EventContent::Message(core::Message {
                body: body.into(),
                ..match message(Document::from_plain(body), Some(file.clone())) {
                    core::EventContent::Message(message) => message,
                    _ => unreachable!(),
                }
            });
            match EventContent::new(&content, &alice, &own()) {
                EventContent::Message { message } => message.text,
                _ => unreachable!(),
            }
        };
        assert_eq!(text("ice.png"), []);
        assert_eq!(text("The ice sheet").len(), 1);
    }

    #[test]
    fn messages_carry_reactions_quotes_and_readers() {
        let bob = |name: Option<&str>| core::User {
            id: "@bob:example.org".try_into().unwrap(),
            name: name.map(Into::into),
            avatar: Some("mxc://example.org/bob".into()),
        };
        let reply = |preview: Option<&str>, failed| core::Reply {
            event_id: "$original:example.org".try_into().unwrap(),
            sender: preview.map(|_| bob(Some("Bob"))),
            preview: preview.map(Into::into),
            kind: preview.map(|_| core::MessageKind::Image),
            failed,
        };
        let mut event = event("a", message(Document::from_plain("hi"), None));
        event.editable = false;
        event.read_by = vec![bob(None)];
        let core::EventContent::Message(m) = &mut event.content else {
            unreachable!()
        };
        m.reactions = vec![core::Reaction {
            key: "👍".into(),
            count: 1,
            own: false,
            by: vec![bob(Some("Bob"))],
        }];
        m.in_reply_to = Some(reply(Some("ice.png"), false));

        let converted = TimelineEvent::new(&event, &own());
        assert!(!converted.editable);
        let bob_user = |name: Option<&str>| User {
            user_id: "@bob:example.org".into(),
            name: name.map(Into::into),
            avatar_url: Some("mxc://example.org/bob".into()),
            display_name: name.unwrap_or("bob").into(),
        };
        assert_eq!(converted.read_by, [bob_user(None)]);
        let EventContent::Message { message } = converted.content else {
            panic!("not a message");
        };
        assert_eq!(
            message.reactions,
            [Reaction {
                key: "👍".into(),
                count: 1,
                by_us: false,
                senders: vec![bob_user(Some("Bob"))],
            }]
        );
        assert_eq!(
            message.reply_to,
            Some(ReplyQuote {
                event_id: "$original:example.org".into(),
                state: QuoteState::Loaded,
                sender: Some(bob_user(Some("Bob"))),
                kind: Some(MessageKind::Image),
                body: Some("ice.png".into()),
            })
        );

        let state = |reply| ReplyQuote::from(&reply).state;
        assert_eq!(state(reply(None, false)), QuoteState::Loading);
        assert_eq!(state(reply(None, true)), QuoteState::Failed);
    }

    #[test]
    fn media_sources_round_trip() {
        let core_media = core::Media {
            kind: core::MediaKind::Image,
            filename: "ice.png".into(),
            size: Some(1234),
            mimetype: Some("image/png".into()),
            width: Some(800),
            height: Some(600),
            source: core::MediaRef::plain("mxc://example.org/ice"),
            duration: None,
            voice: false,
            waveform: Vec::new(),
        };
        let media = Media::from(&core_media);
        assert_eq!((media.width, media.height), (Some(800), Some(600)));
        assert_eq!(media.media_ref().unwrap(), core_media.source);
        assert_eq!(
            media.media_ref().unwrap().uri().as_str(),
            "mxc://example.org/ice"
        );

        let tampered = Media {
            source: "{}".into(),
            ..media
        };
        assert!(matches!(
            tampered.media_ref(),
            Err(crate::MtrxError::InvalidInput { .. })
        ));
    }

    #[test]
    fn voice_messages_carry_their_length_and_waveform() {
        let core_media = core::Media {
            kind: core::MediaKind::Audio,
            filename: "Voice message.ogg".into(),
            size: Some(18_045),
            mimetype: Some("audio/ogg".into()),
            width: None,
            height: None,
            source: core::MediaRef::plain("mxc://example.org/voice"),
            duration: Some(Duration::from_millis(42_600)),
            voice: true,
            waveform: (0..core::WAVEFORM_BARS).map(|i| i as f32 / 39.0).collect(),
        };
        let media = Media::from(&core_media);
        assert_eq!(media.duration, Some(Duration::from_millis(42_600)));
        assert_eq!(media.duration_label.as_deref(), Some("0:42"));
        assert!(media.voice);
        assert_eq!(media.waveform.len(), 40);
        assert_eq!(media.to_core().unwrap(), core_media);

        // A label from the apps is not the library's.
        let edited = Media {
            duration_label: Some("long".into()),
            ..media
        };
        assert_eq!(edited.to_core().unwrap(), core_media);
    }

    #[test]
    fn room_summaries_use_plain_ids() {
        let room = core::RoomSummary {
            id: "!room:example.org".try_into().unwrap(),
            name: "Ice sheets".into(),
            avatar: None,
            topic: core::Topic::parse(
                "Greenland\n[call Weekly passcode 1] https://zoom.us/j/1\n[link] https://a.org/",
            ),
            kind: core::RoomKind::Direct,
            membership: core::Membership::Joined,
            encrypted: true,
            join_rule: core::JoinRule::Invite,
            unread_messages: 3,
            unread_mentions: 1,
            unread_notifications: 2,
            last_activity: Some(at(5)),
            tag: core::RoomTag::None,
            direct_user: Some(core::User {
                id: "@bob:example.org".try_into().unwrap(),
                name: Some("Bob".into()),
                avatar: None,
            }),
            alias: None,
            joined_members: 2,
            pinned: Vec::new(),
            rights: core::Rights::default(),
        };
        let summary = RoomSummary::from(&room);
        assert_eq!(summary.id, "!room:example.org");
        assert_eq!(summary.kind, RoomKind::Direct);
        assert_eq!(summary.join_rule_fact, "Private: by invitation");
        let bob = summary.direct_user.as_ref().unwrap();
        assert_eq!(
            (bob.user_id.as_str(), bob.display_name.as_str()),
            ("@bob:example.org", "Bob")
        );
        assert_eq!(summary.last_activity, Some(at(5)));
        assert_eq!(summary.unread_mentions, 1);
        // Back, for the apps' tests.
        assert_eq!(core::RoomSummary::try_from(&summary).unwrap(), room);
    }

    #[test]
    fn connection_states_map_one_to_one() {
        assert_eq!(
            ConnectionState::from(core::Connection::SignedOut),
            ConnectionState::SignedOut
        );
        assert_eq!(
            ConnectionState::from(core::Connection::Offline),
            ConnectionState::Offline
        );
    }
}
