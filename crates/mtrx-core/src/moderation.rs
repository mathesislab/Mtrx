//! Keeping unwanted people and messages away: blocking people (Matrix's
//! ignore list, global account data `m.ignored_user_list`, which the user's
//! other Matrix apps follow too), and reporting messages and people to the
//! administrators of the user's server.
//!
//! The server stops sending what a blocked person writes, and their
//! invites; the SDK then loads the timelines again without their messages.

use std::collections::BTreeSet;

use matrix_sdk::ruma::{
    OwnedRoomId, OwnedUserId, UserId,
    api::client::{reporting::report_user, room::report_content},
    events::ignored_user_list::IgnoredUserListEventContent,
};

use crate::{Live, OwnedEventId, Result, RoomHandle, Session, User, account_data::AccountData};

/// The people the user blocked, on all their devices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IgnoredUsers(pub BTreeSet<OwnedUserId>);

impl AccountData for IgnoredUsers {
    type Content = IgnoredUserListEventContent;

    fn from_content(content: Self::Content) -> Self {
        Self(content.ignored_users.into_keys().collect())
    }

    fn into_content(self) -> Self::Content {
        IgnoredUserListEventContent::users(self.0)
    }
}

/// A report's reason as sent: none if nothing was written.
fn reason(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

impl Session {
    pub fn ignored_users(&self) -> IgnoredUsers {
        self.ignored_users.get()
    }

    /// The people blocked, then every change, from this device or others.
    pub fn ignored_users_updates(&self) -> Live<IgnoredUsers> {
        self.ignored_users.updates()
    }

    /// Block `user`: their messages and invites no longer show. Fails for
    /// ourselves.
    pub async fn ignore_user(&self, user: &UserId) -> Result<()> {
        if self.user_id() == *user {
            return Err(matrix_sdk::Error::CantIgnoreLoggedInUser.into());
        }
        (self.ignored_users)
            .change(|ignored| {
                ignored.0.insert(user.to_owned());
            })
            .await
    }

    /// Show `user`'s messages and invites again.
    pub async fn unignore_user(&self, user: &UserId) -> Result<()> {
        (self.ignored_users)
            .change(|ignored| {
                ignored.0.remove(user);
            })
            .await
    }

    /// Report a message to our server's administrators, with a reason if
    /// any was written. They can't read an encrypted message.
    pub async fn report_message(
        &self,
        room: OwnedRoomId,
        event: OwnedEventId,
        why: &str,
    ) -> Result<()> {
        let mut request = report_content::v3::Request::new(room, event);
        request.reason = reason(why);
        self.client.send(request).await?;
        Ok(())
    }

    /// Report a person to our server's administrators, with a reason if any
    /// was written.
    pub async fn report_user(&self, user: OwnedUserId, why: &str) -> Result<()> {
        let request = report_user::v3::Request::new(user, reason(why).unwrap_or_default());
        self.client.send(request).await?;
        Ok(())
    }
}

impl RoomHandle {
    /// Who invited us to the room; none unless we are invited.
    pub async fn inviter(&self) -> Option<User> {
        let invite = self.room.invite_details().await.ok()?;
        Some(User {
            name: (invite.inviter.as_ref())
                .and_then(|member| member.display_name())
                .map(str::to_owned),
            avatar: (invite.inviter.as_ref())
                .and_then(|member| member.avatar_url())
                .map(ToOwned::to_owned),
            id: invite.inviter_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ignore_list_as_matrix_keeps_it() {
        let json = serde_json::json!({ "ignored_users": { "@spam:example.org": {} } });
        let content: IgnoredUserListEventContent = serde_json::from_value(json.clone()).unwrap();
        let ignored = IgnoredUsers::from_content(content);
        assert_eq!(
            ignored.0.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            ["@spam:example.org"]
        );
        assert_eq!(serde_json::to_value(ignored.into_content()).unwrap(), json);
    }

    #[test]
    fn a_blank_reason_is_none() {
        assert_eq!(reason(" \n"), None);
        assert_eq!(reason(" Spam "), Some("Spam".to_owned()));
    }
}
