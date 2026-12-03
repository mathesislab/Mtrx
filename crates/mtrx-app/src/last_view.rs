//! The space and room last shown, per account, so Mtrx opens where it was
//! left, and the room last open in each space, to go back to when the space
//! is chosen again (`view.json` in the profile's directory).

use std::path::{Path, PathBuf};

use mtrx_core::{Membership, OwnedRoomId, Profile, RoomSummary};
use serde::{Deserialize, Serialize};
use tracing::warn;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastView {
    pub space: Option<OwnedRoomId>,
    pub room: Option<OwnedRoomId>,
    /// The room last open in each space it is listed in.
    pub rooms: Vec<LastRoom>,
}

/// The room last open in a space, or at Home (`space` none).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LastRoom {
    pub space: Option<OwnedRoomId>,
    pub room: OwnedRoomId,
}

impl LastView {
    pub fn path(profile: &Profile) -> PathBuf {
        profile.dir().join("view.json")
    }

    /// The saved view; nothing if there is none or it cannot be read.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let saved = serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::other)
            .and_then(|json| std::fs::write(path, json));
        if let Err(e) = saved {
            warn!("could not save the last view: {e}");
        }
    }

    /// The room last open in `space` (Home if none).
    pub fn last_room(&self, space: Option<&OwnedRoomId>) -> Option<&OwnedRoomId> {
        let last = self
            .rooms
            .iter()
            .find(|last| last.space.as_ref() == space)?;
        Some(&last.room)
    }

    /// `room` is open in `space` (Home if none), listed there.
    pub fn set_last_room(&mut self, space: Option<&OwnedRoomId>, room: &OwnedRoomId) {
        match self
            .rooms
            .iter_mut()
            .find(|last| last.space.as_ref() == space)
        {
            Some(last) => last.room = room.clone(),
            None => self.rooms.push(LastRoom {
                space: space.cloned(),
                room: room.clone(),
            }),
        }
    }

    /// The space and room to show again, once they are in `rooms`: a room
    /// still joined, and the space if it still is one.
    pub fn found(&self, rooms: &[RoomSummary]) -> Option<(Option<OwnedRoomId>, OwnedRoomId)> {
        let room = self.room.as_ref()?;
        (rooms.iter()).find(|r| &r.id == room && r.membership == Membership::Joined)?;
        let space = self
            .space
            .clone()
            .filter(|space| rooms.iter().any(|r| &r.id == space));
        Some((space, room.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_loads_and_finds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("view.json");
        assert_eq!(LastView::load(&path), LastView::default());
        let room: OwnedRoomId = "!room:example.org".try_into().unwrap();
        let space: OwnedRoomId = "!space:example.org".try_into().unwrap();
        let mut view = LastView {
            space: Some(space.clone()),
            room: Some(room.clone()),
            rooms: Vec::new(),
        };
        view.set_last_room(Some(&space), &room);
        view.set_last_room(None, &space);
        view.save(&path);
        assert_eq!(LastView::load(&path), view);
        assert_eq!(view.last_room(Some(&space)), Some(&room));
        assert_eq!(view.last_room(None), Some(&space));
        assert_eq!(view.last_room(Some(&room)), None);
        // Saved before rooms were kept per space.
        std::fs::write(&path, r#"{"space":null,"room":"!room:example.org"}"#).unwrap();
        assert_eq!(LastView::load(&path).room, Some(room.clone()));

        let summary = |id: &OwnedRoomId| RoomSummary {
            id: id.clone(),
            name: String::new(),
            avatar: None,
            topic: Default::default(),
            kind: mtrx_core::RoomKind::Room,
            membership: mtrx_core::Membership::Joined,
            encrypted: false,
            join_rule: mtrx_core::JoinRule::Invite,
            unread_messages: 0,
            unread_mentions: 0,
            unread_notifications: 0,
            last_activity: None,
            tag: mtrx_core::RoomTag::None,
            direct_user: None,
            alias: None,
            joined_members: 1,
            pinned: Vec::new(),
            rights: mtrx_core::Rights::default(),
        };
        assert_eq!(view.found(&[]), None);
        assert_eq!(view.found(&[summary(&room)]), Some((None, room.clone())));
        assert_eq!(
            view.found(&[summary(&room), summary(&space)]),
            Some((Some(space), room))
        );
    }
}
