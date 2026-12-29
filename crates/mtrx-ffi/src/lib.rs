//! Bindings of mtrx-core for the iOS (Swift) and Android (Kotlin) apps,
//! generated with UniFFI; see `docs/mobile.md`.
//!
//! The library runs on its own tokio runtime: async functions run there and
//! are awaited from Swift or Kotlin, and listeners are called on its
//! threads, never on the app's main thread.

// matrix-sdk futures are deeply nested.
#![recursion_limit = "256"]

uniffi::setup_scaffolding!("mtrx");

#[cfg(target_os = "android")]
mod android;
mod audio;
mod client;
mod disappearing;
mod downloads;
mod drafts;
mod encryption;
mod error;
mod manage;
mod math;
mod media;
mod moderation;
mod presence;
mod push;
mod quiet;
mod room;
mod room_list;
mod rooms;
mod runtime;
mod secrets;
mod session;
mod text;
mod timeline;
mod types;

pub use audio::{AudioProgress, playback_time};
pub use client::{Mtrx, OAuthLogin};
pub use disappearing::{
    DisappearChoice, Disappearance, DisappearingLimitListener, DisappearingModeListener,
    LimitChoice, disappear_choices, disappear_words, disappearing_limit_choices,
};
pub use downloads::{Download, DownloadState, DownloadsListener};
pub use drafts::{Draft, DraftKeeper};
pub use encryption::{
    DeviceInfo, EncryptionState, EncryptionStateListener, RecoveryListener, RecoveryStatus,
    RecoveryStep, Verification, VerificationEmoji, VerificationListener,
    VerificationRequestListener, VerificationState,
};
pub use error::MtrxError;
pub use manage::{
    Banned, History, HistoryChoice, LevelChoice, LevelConfirmation, Manage, Member, MuteFor,
    NotifyAction, NotifyChoice, NotifyMode, Permissions, PermissionsChoice, Rights, Role,
    RoomSettings, SpaceLink, level_confirmation, typed_level,
};

pub use math::{FormulaImage, typeset_formula};
pub use media::{
    MediaQuality, MediaQualityChoice, VideoPlan, default_media_quality, media_quality_choices,
    video_thumbnail_edge,
};
pub use moderation::IgnoredUsersListener;
pub use presence::{
    Presence, PresenceActivity, PresenceDot, PresenceListener, PresenceState, presence_dot_label,
    presence_line,
};
pub use push::{Notification, PusherInfo};
pub use quiet::{
    PauseEntry, PauseFor, PauseMenuItem, QuietHours, QuietListener, QuietState, Weekday,
};
pub use room::{Room, RoomSettingsListener};
pub use room_list::{
    Badges, ListSection, RoomLists, RoomListsListener, RoomSort, SectionChoice, SectionLayout,
    SpaceEntry, SpaceKey,
};
pub use rooms::{
    Address, DirectoryKind, DirectoryPage, DirectoryRoom, JoinAction, JoinButton, LinkDraft,
    NewRoom, RoomLink, Topic, compose_topic, link_url, parse_address,
};
pub use runtime::TaskHandle;
pub use secrets::{SecretBackend, SecretError};
pub use session::{ConnectionListener, Session};
pub use text::{BlockKind, Formula, TextBlock, TextRun, TextStyle};
pub use timeline::{
    FileToSend, Timeline, TimelineRowsListener, TypingListener, Upload, UploadsListener, VideoInfo,
};
pub use types::*;

/// Where the server sends the browser back after a browser sign-in, e.g.
/// `io.github.alex-robinson:/oauth`. The app registers its scheme (the part
/// before `:`) and passes the full redirect URL to [`OAuthLogin::finish`].
#[uniffi::export]
pub fn oauth_redirect_uri() -> String {
    mtrx_core::APP_OAUTH_REDIRECT_URI.to_owned()
}

/// Log to standard error (the Xcode console; Android discards it), e.g.
/// with `filter` `"info,matrix_sdk=warn"` (`RUST_LOG` syntax). Only the
/// first call has an effect.
#[uniffi::export]
pub fn init_logging(filter: String) {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .with_writer(std::io::stderr)
        .try_init();
}
