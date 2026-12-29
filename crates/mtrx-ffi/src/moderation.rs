//! Blocking people, and reporting messages and people to the administrators
//! of the account's server.

use std::sync::Arc;

use mtrx_core::{self as core, OwnedEventId};

use crate::{
    MtrxError, Room, Session, TaskHandle, User,
    error::{room_id, user_id},
    runtime::{follow, run},
};

/// Receives the people blocked (user IDs), now and after every change.
#[uniffi::export(with_foreign)]
pub trait IgnoredUsersListener: Send + Sync {
    fn on_update(&self, users: Vec<String>);
}

#[uniffi::export]
impl Session {
    /// Call `listener` with the people blocked, now and on every change,
    /// from this device or others (also from other Matrix apps).
    pub fn subscribe_ignored_users(
        &self,
        listener: Arc<dyn IgnoredUsersListener>,
    ) -> Arc<TaskHandle> {
        let updates = {
            let _runtime = crate::runtime::enter();
            self.core().ignored_users_updates()
        };
        let ids = |ignored: core::IgnoredUsers| -> Vec<String> {
            ignored.0.iter().map(|id| id.to_string()).collect()
        };
        follow(updates, ids, move |users| listener.on_update(users))
    }

    /// Block `user_id`: their messages and invites no longer show, on all
    /// our devices. Shown at once; if saving fails, taken back.
    pub async fn ignore_user(&self, user_id: String) -> Result<(), MtrxError> {
        let user = self::user_id(&user_id)?;
        let session = self.core();
        run(async move { Ok(session.ignore_user(&user).await?) }).await
    }

    /// Show `user_id`'s messages and invites again.
    pub async fn unignore_user(&self, user_id: String) -> Result<(), MtrxError> {
        let user = self::user_id(&user_id)?;
        let session = self.core();
        run(async move { Ok(session.unignore_user(&user).await?) }).await
    }

    /// Report a message (its `TimelineEvent.eventId`) to our server's
    /// administrators; `reason` may be empty. They can't read an encrypted
    /// message.
    pub async fn report_message(
        &self,
        room_id: String,
        event_id: String,
        reason: String,
    ) -> Result<(), MtrxError> {
        let room = self::room_id(&room_id)?;
        let event = OwnedEventId::try_from(event_id.as_str()).map_err(MtrxError::invalid)?;
        let session = self.core();
        run(async move { Ok(session.report_message(room, event, &reason).await?) }).await
    }

    /// Report a person to our server's administrators; `reason` may be
    /// empty.
    pub async fn report_user(&self, user_id: String, reason: String) -> Result<(), MtrxError> {
        let user = self::user_id(&user_id)?;
        let session = self.core();
        run(async move { Ok(session.report_user(user, &reason).await?) }).await
    }
}

#[uniffi::export]
impl Room {
    /// Who invited us; nil unless we are invited.
    pub async fn inviter(&self) -> Option<User> {
        let room = self.core();
        run(async move { room.inviter().await.as_ref().map(User::from) }).await
    }
}
