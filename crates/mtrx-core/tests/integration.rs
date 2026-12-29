//! End-to-end tests against the local Synapse from `testserver/`.
//!
//! ```sh
//! testserver/run.sh
//! cargo test -p mtrx-core --test integration -- --ignored
//! ```
//!
//! Each test registers fresh users, so tests are independent and can run in
//! parallel against a long-lived server.

#![recursion_limit = "256"]

use std::{
    future::Future,
    panic::Location,
    sync::Arc,
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, bail};
use futures_util::{Stream, StreamExt};
use mtrx_core::{
    Activity, Attachment, CallService, Connection, DirectoryKind, Disappear, DownloadState, Draft,
    EventContent, ExportFiles, ExportFormat, ExportOf, ExportRange, ExportRequest, ExportState,
    History, JoinAction, JoinRule, MediaQuality, Membership, MembershipChange, MessageAction,
    NewRoom, Notification, NotifyMode, PauseFor, Permissions, PinsChange, PresenceState, Profile,
    QuietStatus, RecoveryStatus, Rights, Role, RoomKind, SaveTo, SecretStore, Session,
    TimelineEntry, VerificationState,
    test_support::{self, PASSWORD, homeserver, unique_name},
};
use mtrx_format::{Block, Inline, Style};
use tempfile::TempDir;

mod watch;

const TIMEOUT: Duration = Duration::from_secs(30);

async fn register(name: &str) -> Result<()> {
    watch::step("registering", Location::caller());
    test_support::register(name)
        .await
        .map_err(anyhow::Error::msg)
}

/// A logged-in device with its own data directory.
struct Device {
    session: Arc<Session>,
    _dir: TempDir,
}

async fn login(user: &str) -> Result<Device> {
    watch::step("signing in", Location::caller());
    let dir = TempDir::new()?;
    let profile = Profile::new("test", dir.path(), SecretStore::File)?;
    let session = Session::login(profile, &homeserver(), user, PASSWORD).await?;
    session.start_sync().await;
    Ok(Device {
        session: Arc::new(session),
        _dir: dir,
    })
}

async fn new_user(prefix: &str) -> Result<(String, Device)> {
    let name = unique_name(prefix);
    register(&name).await?;
    let device = login(&name).await?;
    Ok((name, device))
}

#[track_caller]
fn timeout<T>(what: &str, future: impl Future<Output = T>) -> impl Future<Output = Result<T>> {
    timeout_at(Location::caller(), what, future)
}

/// [`timeout`], called `at` in the test.
async fn timeout_at<T>(
    at: &Location<'_>,
    what: &str,
    future: impl Future<Output = T>,
) -> Result<T> {
    watch::step(&format!("waiting for: {what}"), at);
    let result = tokio::time::timeout(TIMEOUT, future).await;
    watch::step(&format!("after waiting for: {what}"), at);
    result.with_context(|| format!("timed out: {what}"))
}

/// Wait until a stream yields an item matching `pred`.
#[track_caller]
fn wait_for<T>(
    what: &str,
    stream: impl Stream<Item = T>,
    mut pred: impl FnMut(&T) -> bool,
) -> impl Future<Output = Result<T>> {
    let at = Location::caller();
    async move {
        let mut stream = std::pin::pin!(stream);
        let found = async {
            while let Some(item) = stream.next().await {
                if pred(&item) {
                    return Ok(item);
                }
            }
            bail!("stream ended: {what}")
        };
        timeout_at(at, what, found).await?
    }
}

/// Wait until the room list gives `room` rights that `want` accepts.
async fn wait_for_rights(
    what: &str,
    session: &Session,
    room: &mtrx_core::OwnedRoomId,
    want: impl Fn(&Rights) -> bool,
) -> Result<()> {
    let list = session.room_list().await?;
    wait_for(what, list.updates(), |s| {
        (s.rooms.iter()).any(|r| &r.id == room && want(&r.rights))
    })
    .await?;
    Ok(())
}

fn has_message(entries: &[TimelineEntry], body: &str) -> bool {
    entries.iter().any(|e| match e {
        TimelineEntry::Event(ev) => {
            matches!(&ev.content, EventContent::Message(m) if m.body == body)
        }
        _ => false,
    })
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn login_restore_logout() -> Result<()> {
    let name = unique_name("login");
    register(&name).await?;
    let dir = TempDir::new()?;
    let profile = || Profile::new("p", dir.path(), SecretStore::File);

    let session = Session::login(profile()?, &homeserver(), &name, PASSWORD).await?;
    let device = session.device_id();
    drop(session);

    let session = Session::restore(profile()?).await?;
    assert_eq!(session.device_id(), device);
    assert_eq!(session.user_id().localpart(), name);
    session.logout().await?;

    assert!(matches!(
        Session::restore(profile()?).await,
        Err(mtrx_core::Error::NotLoggedIn(_))
    ));
    assert!(!dir.path().join("profiles/p").exists());

    let wrong = Session::login(profile()?, &homeserver(), &name, "wrong").await;
    assert!(wrong.is_err());
    assert!(
        !dir.path().join("profiles/p").exists(),
        "failed login leaves no data"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn room_list_shows_space_hierarchy() -> Result<()> {
    let (_, alice) = new_user("spaces").await?;
    let s = &alice.session;
    let space = s
        .create_room(NewRoom {
            name: Some("Work".into()),
            space: true,
            ..Default::default()
        })
        .await?;
    let room = s
        .create_room(NewRoom {
            name: Some("general".into()),
            encrypted: true,
            ..Default::default()
        })
        .await?;
    s.room(&space)?.add_child(&room).await?;

    let list = s.room_list().await?;
    let state = wait_for("room in space", list.updates(), |state| {
        state.rooms.iter().any(|r| r.id == room) && state.graph.parents(&room).contains(&space)
    })
    .await?;
    let space_entry = state
        .rooms
        .iter()
        .find(|r| r.id == space)
        .context("space listed")?;
    assert_eq!(space_entry.kind, RoomKind::Space);
    assert_eq!(space_entry.name, "Work");
    let room_entry = state.rooms.iter().find(|r| r.id == room).unwrap();
    assert!(room_entry.encrypted);
    assert_eq!(s.find_room("general").await?, room);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn encrypted_messages_between_users() -> Result<()> {
    let (_, alice) = new_user("alice").await?;
    let (_, bob) = new_user("bob").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("secret".into()),
            encrypted: true,
            invite: vec![bob.session.user_id()],
            ..Default::default()
        })
        .await?;

    let bob_list = bob.session.room_list().await?;
    wait_for("bob invited", bob_list.updates(), |s| {
        s.rooms
            .iter()
            .any(|r| r.id == room && r.membership == Membership::Invited)
    })
    .await?;
    bob.session
        .join(<&mtrx_core::RoomOrAliasId>::from(&*room), &[])
        .await?;

    // Alice must see bob joined, otherwise the room key is not shared with him.
    let alice_timeline = alice.session.timeline(&room).await?;
    wait_for("bob joined", alice_timeline.updates(), |entries| {
        entries.iter().any(|e| {
            matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob.session.user_id()
            && matches!(ev.content, EventContent::Membership {
                change: MembershipChange::InvitationAccepted, ..
            }))
        })
    })
    .await?;

    let event_id = timeout(
        "send",
        alice_timeline
            .send_markdown("hello **bob**", None)
            .await?
            .sent(),
    )
    .await??;

    let bob_timeline = bob.session.timeline(&room).await?;
    let entries = wait_for("bob decrypts", bob_timeline.updates(), |e| {
        has_message(e, "hello **bob**")
    })
    .await?;
    let message = entries
        .iter()
        .find_map(|e| match e {
            TimelineEntry::Event(ev) if ev.event_id.as_ref() == Some(&event_id) => Some(ev.clone()),
            _ => None,
        })
        .context("event by id")?;
    let EventContent::Message(m) = message.content else {
        bail!("not a message")
    };
    assert_eq!(
        m.document.blocks,
        vec![Block::Paragraph(vec![
            Inline::Text("hello ".into()),
            Inline::Styled {
                style: Style::Bold,
                content: vec![Inline::Text("bob".into())]
            },
        ])]
    );
    assert_eq!(message.sender.id, alice.session.user_id());
    Ok(())
}

/// A `size`×`size` PNG with a colour gradient.
fn test_png(size: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(size, size, |x, y| {
        image::Rgb([(x * 255 / size) as u8, (y * 255 / size) as u8, 160])
    });
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn avatars_in_room_list_and_timeline() -> Result<()> {
    let (_, alice) = new_user("alice").await?;
    let (_, bob) = new_user("bob").await?;
    let avatar = bob.session.set_avatar("image/png", test_png(128)).await?;

    let room = alice
        .session
        .create_room(NewRoom {
            invite: vec![bob.session.user_id()],
            direct: true,
            ..Default::default()
        })
        .await?;
    let bob_list = bob.session.room_list().await?;
    wait_for("bob invited", bob_list.updates(), |s| {
        s.rooms
            .iter()
            .any(|r| r.id == room && r.membership == Membership::Invited)
    })
    .await?;
    bob.session
        .join(<&mtrx_core::RoomOrAliasId>::from(&*room), &[])
        .await?;
    let bob_timeline = bob.session.timeline(&room).await?;
    timeout("send", bob_timeline.send_markdown("hi", None).await?.sent()).await??;

    // A DM without a room picture shows the other user's.
    let list = alice.session.room_list().await?;
    wait_for("DM with bob's avatar", list.updates(), |s| {
        s.rooms.iter().any(|r| {
            r.id == room && r.kind == RoomKind::Direct && r.avatar.as_ref() == Some(&avatar)
        })
    })
    .await?;
    let timeline = alice.session.timeline(&room).await?;
    wait_for(
        "message with sender avatar",
        timeline.updates(),
        |entries| {
            entries.iter().any(|e| {
                matches!(e, TimelineEntry::Event(ev)
                if ev.sender.id == bob.session.user_id() && ev.sender.avatar.as_ref() == Some(&avatar))
            })
        },
    )
    .await?;

    let thumbnail = alice.session.thumbnail(&avatar, 32).await?;
    let thumbnail = image::load_from_memory(&thumbnail)?;
    assert!(thumbnail.width() >= 32 && thumbnail.width() <= 128);
    assert_eq!(thumbnail.width(), thumbnail.height());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn recovery_decrypts_history_on_new_device() -> Result<()> {
    let (name, first) = new_user("recovery").await?;
    let room = first
        .session
        .create_room(NewRoom {
            name: Some("diary".into()),
            encrypted: true,
            ..Default::default()
        })
        .await?;
    let timeline = first.session.timeline(&room).await?;
    timeout(
        "send",
        timeline
            .send_markdown("written before recovery", None)
            .await?
            .sent(),
    )
    .await??;
    let key = first.session.enable_recovery().await?;
    assert_eq!(
        first.session.recovery_status().await,
        RecoveryStatus::Enabled
    );

    let second = login(&name).await?;
    assert!(!second.session.is_device_verified().await?);
    (second.session.room_list().await?)
        .wait_for(|s| s.loaded)
        .await;
    second.session.recover(&key, |_| {}).await?;
    assert!(second.session.is_device_verified().await?);

    let timeline = second.session.timeline(&room).await?;
    // Room keys come from the backup when decryption first fails.
    let load = async {
        while !timeline.paginate_back(20).await? {}
        anyhow::Ok(())
    };
    timeout("paginate", load).await??;
    wait_for("decrypt from backup", timeline.updates(), |e| {
        has_message(e, "written before recovery")
    })
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn emoji_self_verification() -> Result<()> {
    let (name, old) = new_user("verify").await?;
    let new = login(&name).await?;
    assert!(old.session.is_device_verified().await?);
    assert!(!new.session.is_device_verified().await?);
    // Both devices must know each other's keys before verifying: a request
    // from a device not known yet is dropped.
    for (device, other) in [(&old, &new), (&new, &old)] {
        let other = other.session.device_id();
        timeout("devices know each other", async {
            while !device
                .session
                .devices()
                .await?
                .iter()
                .any(|d| d.id == other)
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            anyhow::Ok(())
        })
        .await??;
    }

    let mut incoming = std::pin::pin!(old.session.verification_requests());
    let outgoing = new.session.request_self_verification().await?;
    let accepted = timeout("incoming request", incoming.next())
        .await?
        .context("no request")?;
    accepted.accept().await?;

    let emojis = |state: &VerificationState| matches!(state, VerificationState::Emojis(_));
    let a = wait_for("emojis (new)", outgoing.states().updates(), emojis).await?;
    let b = wait_for("emojis (old)", accepted.states().updates(), emojis).await?;
    assert_eq!(a, b, "both devices show the same emojis");

    outgoing.confirm().await?;
    accepted.confirm().await?;
    let done = |state: &VerificationState| matches!(state, VerificationState::Done);
    wait_for("done (new)", outgoing.states().updates(), done).await?;
    wait_for("done (old)", accepted.states().updates(), done).await?;
    assert!(new.session.is_device_verified().await?);
    Ok(())
}

/// Talks to matrix.org: registers the client with its OAuth provider and
/// checks we get a sign-in page URL, then cancels.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs network access to matrix.org"]
async fn matrix_org_offers_browser_login() -> Result<()> {
    assert!(Session::supports_oauth("matrix.org").await?);
    let dir = TempDir::new()?;
    let profile = Profile::new("oauth", dir.path(), SecretStore::File)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let login = Session::login_oauth(profile, "matrix.org", move |url| {
        let _ = tx.send(url);
    });
    // The login waits for the browser forever; stop once the URL is known.
    let url = tokio::select! {
        url = rx => url?,
        result = login => bail!("login ended early: {:?}", result.err()),
    };
    println!("{url}");
    assert_eq!(url.scheme(), "https");
    assert!(
        url.query_pairs()
            .any(|(k, v)| k == "redirect_uri" && v.starts_with("http://127.0.0.1:"))
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn scheduled_messages() -> Result<()> {
    let name = unique_name("later");
    register(&name).await?;
    let dir = TempDir::new()?;
    let profile = || Profile::new("p", dir.path(), SecretStore::File);
    let session = Arc::new(Session::login(profile()?, &homeserver(), &name, PASSWORD).await?);
    session.start_sync().await;
    let room = session
        .create_room(NewRoom {
            name: Some("later".into()),
            encrypted: true,
            ..Default::default()
        })
        .await?;
    wait_for("room synced", session.room_list().await?.updates(), |s| {
        s.rooms.iter().any(|r| r.id == room)
    })
    .await?;
    let in_secs = |s| SystemTime::now() + Duration::from_secs(s);

    assert!(matches!(
        session
            .room(&room)?
            .schedule(
                "past",
                Vec::new(),
                SystemTime::now(),
                None,
                None,
                MediaQuality::Original
            )
            .await,
        Err(mtrx_core::Error::SendTimeInPast)
    ));
    // Files are kept with the message until it is sent.
    let file = Attachment {
        filename: "late.txt".into(),
        mimetype: "text/plain".into(),
        bytes: b"sent late".to_vec(),
        video: None,
    };
    let late = session
        .room(&room)?
        .schedule(
            "late",
            vec![file],
            in_secs(1),
            None,
            None,
            MediaQuality::Original,
        )
        .await?;
    let cancelled = session
        .room(&room)?
        .schedule(
            "cancelled",
            Vec::new(),
            in_secs(3600),
            None,
            None,
            MediaQuality::Original,
        )
        .await?;
    session.unschedule(&cancelled.id).await?;
    session.stop_sync().await;
    drop(session);

    // "late" passes its time while no scheduler runs.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let session = Arc::new(Session::restore(profile()?).await?);
    assert_eq!(session.scheduled(), vec![late.clone()], "persisted");
    session.start_sync().await;
    let on_time = session
        .room(&room)?
        .schedule(
            "on **time**",
            Vec::new(),
            in_secs(2),
            None,
            None,
            MediaQuality::Original,
        )
        .await?;
    session.start_scheduler_for_test(Duration::from_secs(1));

    let timeline = session.timeline(&room).await?;
    wait_for("sent when due", timeline.updates(), |e| {
        has_message(e, "on **time**")
    })
    .await?;
    assert!(SystemTime::now() >= on_time.send_at);
    let held = wait_for(
        "late one held",
        session.scheduled_updates().updates(),
        |s| s.iter().all(|m| m.overdue),
    )
    .await?;
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].id, late.id);
    assert!(!has_message(&timeline.current(), "late"));

    // Editing the text keeps it overdue; a new time makes it wait again.
    session.edit_scheduled(&late.id, "late, edited").await?;
    let edited = &session.scheduled()[0];
    assert_eq!(
        (edited.text.as_str(), edited.overdue),
        ("late, edited", true)
    );
    session.reschedule(&late.id, in_secs(3600)).await?;
    let waiting = &session.scheduled()[0];
    assert_eq!(
        (waiting.text.as_str(), waiting.overdue),
        ("late, edited", false)
    );

    let pending = session.send_scheduled_now(&late.id).await?;
    timeout("rescheduled one sent now", pending.sent()).await??;
    let entries = wait_for("edited text and file sent", timeline.updates(), |e| {
        has_message(e, "late, edited") && find_media(e, "late.txt").is_some()
    })
    .await?;
    let file = find_media(&entries, "late.txt").unwrap();
    assert_eq!(session.media_content(&file.source).await?, b"sent late");
    assert!(session.scheduled().is_empty());
    Ok(())
}

/// A pinned message shows in the room list, in a timeline of its own and
/// as a notice; unpinning takes it out again.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn pinned_messages() -> Result<()> {
    let (_, alice) = new_user("pins").await?;
    let s = &alice.session;
    let room = s
        .create_room(NewRoom {
            name: Some("pins".into()),
            encrypted: true,
            ..Default::default()
        })
        .await?;
    let timeline = s.timeline(&room).await?;
    let plan = timeout(
        "send",
        timeline.send_markdown("The plan", None).await?.sent(),
    )
    .await??;
    wait_for_rights("may pin", s, &room, |r| r.pin).await?;
    s.room(&room)?.set_pinned(&plan, true).await?;
    wait_for(
        "pinned in the list",
        s.room_list().await?.updates(),
        |state| (state.rooms.iter()).any(|r| r.id == room && r.pinned == [plan.clone()]),
    )
    .await?;
    let pinned = s.pinned_timeline(&room).await?;
    wait_for("pinned message loaded", pinned.updates(), |entries| {
        has_message(entries, "The plan")
    })
    .await?;
    let notice = EventContent::Pins(PinsChange {
        pinned: 1,
        unpinned: 0,
    });
    wait_for("notice", timeline.updates(), |entries| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.content == notice))
    })
    .await?;

    s.room(&room)?.set_pinned(&plan, false).await?;
    wait_for("unpinned", s.room_list().await?.updates(), |state| {
        (state.rooms.iter()).any(|r| r.id == room && r.pinned.is_empty())
    })
    .await?;
    wait_for("gone from the pinned", pinned.updates(), |entries| {
        !has_message(entries, "The plan")
    })
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn space_call_services() -> Result<()> {
    let (_, alice) = new_user("calls").await?;
    let (_, bob) = new_user("calls").await?;
    let s = &alice.session;
    let space = s
        .create_room(NewRoom {
            name: Some("Lab".into()),
            space: true,
            ..Default::default()
        })
        .await?;
    let room = s
        .create_room(NewRoom {
            name: Some("meetings".into()),
            invite: vec![bob.session.user_id()],
            permissions: Permissions::Moderators,
            ..Default::default()
        })
        .await?;
    // Names come with the rooms' state, which includes the power levels.
    wait_for("rooms synced", s.room_list().await?.updates(), |state| {
        [(&space, "Lab"), (&room, "meetings")]
            .iter()
            .all(|(id, name)| state.rooms.iter().any(|r| &r.id == *id && r.name == *name))
    })
    .await?;

    wait_for_rights("may change the topic", s, &room, |r| r.change_topic).await?;
    wait_for_rights("may set the call service", s, &space, |r| {
        r.set_call_service
    })
    .await?;

    let service = CallService::jitsi("Lab Jitsi", "https://video.lab.example")?;
    s.room(&space)?
        .set_call_service(Some(service.clone()))
        .await?;
    assert_eq!(s.room(&space)?.call_service().await?, Some(service.clone()));
    // The space's rooms use it.
    s.room(&space)?.add_child(&room).await?;
    // Once synced.
    timeout("the space's service", async {
        while s.room(&room)?.call_service().await? != Some(service.clone()) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        anyhow::Ok(())
    })
    .await??;

    // In a moderated room, members cannot change room state.
    let bob_list = bob.session.room_list().await?;
    wait_for("bob invited", bob_list.updates(), |s| {
        s.rooms.iter().any(|r| r.id == room)
    })
    .await?;
    bob.session
        .join(<&mtrx_core::RoomOrAliasId>::from(&*room), &[])
        .await?;
    wait_for("bob joined", bob_list.updates(), |s| {
        s.rooms
            .iter()
            .any(|r| r.id == room && r.membership == Membership::Joined && r.name == "meetings")
    })
    .await?;
    // Power levels arrive with the joined room's state, after the join.
    wait_for_rights("bob may send", &bob.session, &room, |r| {
        r.send && !r.change_topic
    })
    .await?;
    Ok(())
}

/// Join `room` as `user` and wait until its state (with the power levels) synced.
async fn join_synced(user: &Device, room: &mtrx_core::OwnedRoomId, name: &str) -> Result<()> {
    let list = user.session.room_list().await?;
    wait_for("invited", list.updates(), |s| {
        s.rooms.iter().any(|r| &r.id == room)
    })
    .await?;
    user.session
        .join(<&mtrx_core::RoomOrAliasId>::from(&**room), &[])
        .await?;
    wait_for("joined", list.updates(), |s| {
        s.rooms
            .iter()
            .any(|r| &r.id == room && r.membership == Membership::Joined && r.name == name)
    })
    .await?;
    let joined = user.session.room(room)?;
    timeout("power levels synced", async {
        while joined.permissions().await.is_err() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn everyone_can_edit() -> Result<()> {
    let (_, alice) = new_user("perm").await?;
    let (_, bob) = new_user("perm").await?;
    let (_, carol) = new_user("perm").await?;
    let s = &alice.session;
    let new_room = |name: &str, space, permissions| NewRoom {
        name: Some(name.into()),
        space,
        invite: vec![bob.session.user_id()],
        permissions,
        ..Default::default()
    };

    // New rooms are open: bob may rename and invite, but not change permissions.
    let open = s
        .create_room(new_room("open", false, Permissions::Everyone))
        .await?;
    join_synced(&bob, &open, "open").await?;
    assert_eq!(
        bob.session.room(&open)?.permissions().await?,
        Permissions::Everyone
    );
    wait_for_rights("bob edits the open room", &bob.session, &open, |r| {
        r.change_topic && r.invite && !r.change_levels
    })
    .await?;
    bob.session
        .room(&open)?
        .invite(&carol.session.user_id())
        .await?;

    // A moderated space with a moderated room, opened by alice in one go.
    let space = s
        .create_room(new_room("team", true, Permissions::Moderators))
        .await?;
    let room = s
        .create_room(new_room("closed", false, Permissions::Moderators))
        .await?;
    s.room(&space)?.add_child(&room).await?;
    join_synced(&bob, &room, "closed").await?;
    assert_eq!(
        bob.session.room(&room)?.permissions().await?,
        Permissions::Moderators
    );
    wait_for_rights("bob only sends", &bob.session, &room, |r| {
        r.send && !r.change_topic
    })
    .await?;
    wait_for("space synced", s.room_list().await?.updates(), |state| {
        state.rooms.iter().any(|r| r.id == room) && state.graph.parents(&room).contains(&space)
    })
    .await?;

    let update = s.room(&space)?.let_everyone_edit_all().await?;
    let mut changed = update.changed.clone();
    changed.sort();
    let mut expected = vec![space.clone(), room.clone()];
    expected.sort();
    assert_eq!(changed, expected);
    assert!(update.not_allowed.is_empty());

    let bobs = bob.session.room(&room)?;
    timeout("bob sees the change", async {
        while bobs.permissions().await.ok() != Some(Permissions::Everyone) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await?;
    wait_for_rights("bob edits the opened room", &bob.session, &room, |r| {
        r.change_topic && !r.change_levels
    })
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn room_management() -> Result<()> {
    let (_, alice) = new_user("manage").await?;
    let (bob_name, bob) = new_user("manage").await?;
    let s = &alice.session;
    let space = s
        .create_room(NewRoom {
            name: Some("Lab".into()),
            space: true,
            ..Default::default()
        })
        .await?;
    let room = s
        .create_room(NewRoom {
            name: Some("papers".into()),
            parent: Some(space.clone()),
            ..Default::default()
        })
        .await?;
    let list = s.room_list().await?;
    wait_for("room in space", list.updates(), |state| {
        state.rooms.iter().any(|r| r.id == room) && state.graph.parents(&room).contains(&space)
    })
    .await?;

    s.room(&room)?.set_name("reading list").await?;
    s.room(&room)?.set_topic("Papers to read").await?;
    wait_for("renamed", list.updates(), |state| {
        state
            .rooms
            .iter()
            .any(|r| r.id == room && r.name == "reading list" && r.topic.text == "Papers to read")
    })
    .await?;

    let dm = s.direct_chat(&bob.session.user_id()).await?;
    wait_for("dm listed", list.updates(), |state| {
        state
            .rooms
            .iter()
            .any(|r| r.id == dm && r.kind == RoomKind::Direct)
    })
    .await?;
    assert_eq!(s.direct_chat(&bob.session.user_id()).await?, dm, "reused");

    // The directory lists people sharing a room with us, once both joined;
    // it updates in the background.
    bob.session
        .join(<&mtrx_core::RoomOrAliasId>::from(&*dm), &[])
        .await?;
    timeout("bob in the user directory", async {
        loop {
            let found = s.search_users(&bob_name, 10).await?;
            if found.iter().any(|u| u.id == bob.session.user_id()) {
                return anyhow::Ok(());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await??;

    s.room(&room)?.leave().await?;
    wait_for("left", list.updates(), |state| {
        !state.rooms.iter().any(|r| r.id == room)
    })
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn co_owners() -> Result<()> {
    let (_, alice) = new_user("owners").await?;
    let (_, bob) = new_user("owners").await?;
    let s = &alice.session;
    assert!(s.offers_owners().await);
    let bob_id = bob.session.user_id();
    let room = s
        .create_room(NewRoom {
            name: Some("shared".into()),
            co_owners: vec![bob_id.clone()],
            ..Default::default()
        })
        .await?;
    join_synced(&bob, &room, "shared").await?;
    // Both owners: above every level, neither changed by the other.
    let members = timeout("bob joined", async {
        loop {
            let members = s.room(&room)?.members().await?;
            if (members.iter()).any(|m| m.user.id == bob_id && m.membership == Membership::Joined) {
                return anyhow::Ok(members);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await??;
    assert!(
        members
            .iter()
            .all(|m| m.level.is_none() && m.manage.up_to.is_none())
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn room_settings_and_space_links() -> Result<()> {
    let (_, alice) = new_user("settings").await?;
    let s = &alice.session;
    let space = |name: &str| NewRoom {
        name: Some(name.into()),
        space: true,
        ..Default::default()
    };
    let first = s.create_room(space("First")).await?;
    let second = s.create_room(space("Second")).await?;
    let room = s
        .create_room(NewRoom {
            name: Some("moving".into()),
            parent: Some(first.clone()),
            ..Default::default()
        })
        .await?;
    let live = timeout("settings read", s.room(&room)?.settings()).await?;
    // The settings once they show what `done` waits for.
    let settled = |what: &'static str, done: fn(&mtrx_core::RoomSettings) -> bool| {
        wait_for(what, live.updates(), done)
    };
    let settings = settled("in the first space", |s| s.spaces.len() == 1).await?;
    assert_eq!(settings.version.as_deref(), Some("12"));
    assert_eq!(settings.spaces[0].space, first);
    assert!(settings.spaces[0].can_change && !settings.spaces[0].suggested);
    assert_eq!(settings.listed, Some(false));
    assert_eq!(settings.permissions, Permissions::Everyone);

    // Each change shows in the settings followed, and stays once synced.
    s.room(&first)?.set_suggested(&room, true).await?;
    settled("suggested", |s| s.spaces[0].suggested).await?;
    // Moved: added to the second, out of the first.
    s.room(&second)?.add_child(&room).await?;
    s.room(&first)?.remove_child(&room).await?;
    let in_second = |s: &mtrx_core::RoomSettings| {
        let spaces: Vec<_> = s.spaces.iter().map(|l| &l.space).collect();
        (spaces, &s.can_add_to) == (vec![&second], &vec![first.clone()])
    };
    wait_for("moved", live.updates(), in_second).await?;

    let name = unique_name("moving");
    s.room(&room)?.set_address(Some(&name)).await?;
    let addressed = settled("an address", |s| s.address.is_some()).await?;
    assert_eq!(addressed.address.context("address")?.alias(), name);
    s.room(&room)?.set_listed(true).await?;
    s.room(&room)?.set_history(History::Joined).await?;
    s.room(&room)?
        .set_permissions(Permissions::Moderators)
        .await?;
    let changed = |s: &mtrx_core::RoomSettings| {
        (s.listed, s.history, s.permissions)
            == (Some(true), History::Joined, Permissions::Moderators)
    };
    settled("changed", changed).await?;
    // Still so once synced (past the changes' 10 s echo), and read anew.
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(changed(&live.get()));
    let again = timeout("settings read", s.room(&room)?.settings()).await?;
    assert!(changed(&again.get()));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn browse_and_join_space_rooms() -> Result<()> {
    let (_, alice) = new_user("browse").await?;
    let (_, bob) = new_user("browse").await?;
    let s = &alice.session;
    let space = s
        .create_room(NewRoom {
            name: Some("Institute".into()),
            space: true,
            ..Default::default()
        })
        .await?;
    let open = s
        .create_room(NewRoom {
            name: Some("coffee".into()),
            parent: Some(space.clone()),
            ..Default::default()
        })
        .await?;
    let list = s.room_list().await?;
    wait_for("room in space", list.updates(), |state| {
        state.rooms.iter().any(|r| r.id == open) && state.graph.parents(&open).contains(&space)
    })
    .await?;
    s.room(&open)?.set_join_rule(JoinRule::SpaceMembers).await?;
    let asking = s
        .create_room(NewRoom {
            name: Some("thesis".into()),
            parent: Some(space.clone()),
            ..Default::default()
        })
        .await?;
    s.room(&asking)?.set_join_rule(JoinRule::Knock).await?;
    s.room(&space)?.invite(&bob.session.user_id()).await?;
    join_synced(&bob, &space, "Institute").await?;

    let b = &bob.session;
    let children = b.space_children(&space).await?;
    let coffee = children
        .iter()
        .find(|r| r.id == open)
        .context("coffee listed")?;
    assert_eq!(coffee.join_rule, JoinRule::SpaceMembers);
    assert_eq!(coffee.action(None), JoinAction::Join);
    assert_eq!(coffee.membership, None);
    assert_eq!(coffee.role, None);
    let thesis = children
        .iter()
        .find(|r| r.id == asking)
        .context("thesis listed")?;
    assert_eq!(thesis.join_rule, JoinRule::Knock);
    let bob_list = b.room_list().await?;
    let bob_lists = b.room_lists(&bob_list);
    b.knock(&asking.clone().into(), thesis.via.clone()).await?;
    // Asked at once. The room list lists rooms asked to join too: as asked,
    // in none of the lists.
    let asked =
        |lists: &Arc<mtrx_core::RoomLists>| lists.membership(&asking) == Some(Membership::Asked);
    let lists = timeout("asked", bob_lists.wait_for(asked)).await?;
    assert_eq!(thesis.action(lists.membership(&asking)), JoinAction::Asked);
    wait_for("listed as asked", bob_list.updates(), |state| {
        (state.rooms.iter()).any(|r| r.id == asking && r.membership == Membership::Asked)
    })
    .await?;
    let lists = bob_lists.get();
    assert!(asked(&lists) && lists.room(&asking).is_none());
    assert!(!coffee.via.is_empty());
    let preview = b.preview(&open.clone().into(), coffee.via.clone()).await?;
    assert_eq!(preview.name, "coffee");
    assert_eq!(preview.membership, None);

    b.join(<&mtrx_core::RoomOrAliasId>::from(&*open), &coffee.via)
        .await?;
    timeout("membership synced", async {
        loop {
            let children = b.space_children(&space).await?;
            let membership = |id| {
                children
                    .iter()
                    .find(|r| &r.id == id)
                    .and_then(|r| r.membership)
            };
            if membership(&open) == Some(Membership::Joined)
                && membership(&asking) == Some(Membership::Asked)
            {
                return anyhow::Ok(());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await??;

    // The admin may manage bob, who may manage no one.
    let bob_id = b.user_id();
    let found = timeout("bob in coffee", async {
        loop {
            let members = s.room(&open)?.members().await?;
            if let Some(bob) = members
                .into_iter()
                .find(|m| m.user.id == bob_id && m.membership == Membership::Joined)
            {
                return anyhow::Ok(bob);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await??;
    assert!(found.manage.remove && found.manage.ban);
    // Rooms are created at version 12: their creator is above all levels,
    // gives any and keeps theirs.
    assert_eq!(found.manage.up_to, Some(9007199254740991));
    let us = s.room(&open)?.members().await?;
    let us = us.iter().find(|m| m.user.id == s.user_id()).unwrap();
    assert_eq!((us.level, us.manage.up_to), (None, None));
    assert!(
        b.room(&open)?
            .members()
            .await?
            .iter()
            .all(|m| m.manage == Default::default())
    );
    s.room(&open)?
        .set_level(&bob_id, Role::Moderator.level(0))
        .await?;
    s.room(&open)?
        .remove(&bob_id, false, Some("tidying up"))
        .await?;
    // Our own server's directory: nothing published, but it answers.
    b.public_rooms(None, "", DirectoryKind::All, None).await?;
    Ok(())
}

/// The message of `entries` whose body is `body`.
fn find_message<'a>(entries: &'a [TimelineEntry], body: &str) -> Option<&'a mtrx_core::Event> {
    entries.iter().find_map(|e| match e {
        TimelineEntry::Event(ev) if matches!(&ev.content, EventContent::Message(m) if m.body == body) => {
            Some(ev)
        }
        _ => None,
    })
}

fn message(event: &mtrx_core::Event) -> &mtrx_core::Message {
    match &event.content {
        EventContent::Message(m) => m,
        _ => panic!("not a message"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn replies_reactions_edits_typing_receipts() -> Result<()> {
    let (_, alice) = new_user("talk").await?;
    let (_, bob) = new_user("talk").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("talk".into()),
            encrypted: true,
            invite: vec![bob.session.user_id()],
            ..Default::default()
        })
        .await?;
    join_synced(&bob, &room, "talk").await?;
    let alice_timeline = alice.session.timeline(&room).await?;
    wait_for("bob joined", alice_timeline.updates(), |entries| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob.session.user_id()))
    })
    .await?;
    let bob_timeline = bob.session.timeline(&room).await?;

    let question = timeout(
        "send",
        bob_timeline
            .send_markdown("Which dataset?", None)
            .await?
            .sent(),
    )
    .await??;
    wait_for("question arrives", alice_timeline.updates(), |e| {
        has_message(e, "Which dataset?")
    })
    .await?;

    // Reply.
    timeout(
        "reply",
        alice_timeline
            .send_markdown("The **new** one", Some(&question))
            .await?
            .sent(),
    )
    .await??;
    let entries = wait_for("bob sees the reply", bob_timeline.updates(), |e| {
        find_message(e, "The **new** one").is_some_and(|ev| {
            message(ev)
                .in_reply_to
                .as_ref()
                .is_some_and(|r| r.preview.is_some())
        })
    })
    .await?;
    let reply = message(find_message(&entries, "The **new** one").unwrap())
        .in_reply_to
        .clone()
        .unwrap();
    assert_eq!(reply.event_id, question);
    assert_eq!(reply.preview.as_deref(), Some("Which dataset?"));
    assert_eq!(reply.sender.map(|u| u.id), Some(bob.session.user_id()));
    assert_eq!(reply.kind, Some(mtrx_core::MessageKind::Text));

    // Reaction, seen as ours by alice and as someone else's by bob.
    let entries = alice_timeline.current();
    let question_key = find_message(&entries, "Which dataset?")
        .unwrap()
        .key
        .clone();
    alice_timeline.toggle_reaction(&question_key, "👍").await?;
    // With who reacted, named.
    let alice_id = alice.session.user_id();
    wait_for("bob sees the reaction", bob_timeline.updates(), |e| {
        find_message(e, "Which dataset?").is_some_and(|ev| {
            message(ev).reactions
                == [mtrx_core::Reaction {
                    key: "👍".into(),
                    count: 1,
                    own: false,
                    by: vec![mtrx_core::User {
                        id: alice_id.clone(),
                        name: Some(alice_id.localpart().to_owned()),
                        avatar: None,
                    }],
                }]
        })
    })
    .await?;
    alice_timeline.toggle_reaction(&question_key, "👍").await?;
    wait_for("reaction removed", bob_timeline.updates(), |e| {
        find_message(e, "Which dataset?").is_some_and(|ev| message(ev).reactions.is_empty())
    })
    .await?;

    // Edit and delete our own message.
    let entries = alice_timeline.current();
    let own = find_message(&entries, "The **new** one").unwrap();
    assert!(own.editable);
    assert!(!find_message(&entries, "Which dataset?").unwrap().editable);
    let own_key = own.key.clone();
    alice_timeline
        .edit_markdown(&own_key, "The *newest* one")
        .await?;
    wait_for("bob sees the edit", bob_timeline.updates(), |e| {
        find_message(e, "The *newest* one").is_some_and(|ev| message(ev).edited)
    })
    .await?;
    let entries = alice_timeline.current();
    let own_key = find_message(&entries, "The *newest* one")
        .unwrap()
        .key
        .clone();
    alice_timeline.redact(&own_key).await?;
    wait_for("bob sees it deleted", bob_timeline.updates(), |e| {
        !has_message(e, "The *newest* one")
            && e.iter().any(|x| matches!(x, TimelineEntry::Event(ev) if matches!(ev.content, EventContent::Redacted)))
    })
    .await?;

    // Typing.
    let typing = bob_timeline.typing_updates().updates();
    alice_timeline.typing(true).await?;
    wait_for("bob sees alice typing", typing, |names| names.len() == 1).await?;

    // Read receipts: bob read up to the latest event, shown with his name.
    bob_timeline.mark_read().await?;
    let bob_id = bob.session.user_id();
    wait_for("alice sees bob's receipt", alice_timeline.updates(), |e| {
        e.iter().any(|x| {
            matches!(x, TimelineEntry::Event(ev)
                if ev.read_by.iter().any(|r| r.id == bob_id && r.name.as_deref() == Some(bob_id.localpart())))
        })
    })
    .await?;
    Ok(())
}

/// The original of a reply far back in the room is fetched; one that
/// cannot be fetched shows as such.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn replies_to_unloaded_messages() -> Result<()> {
    let (name, alice) = new_user("quote").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("quote".into()),
            ..Default::default()
        })
        .await?;
    let timeline = alice.session.timeline(&room).await?;
    let send = |text: String, reply_to: Option<mtrx_core::OwnedEventId>| {
        let timeline = &timeline;
        async move {
            let pending = timeline.send_markdown(&text, reply_to.as_deref()).await?;
            anyhow::Ok(timeout("send", pending.sent()).await??)
        }
    };
    let original = send("Far back".into(), None).await?;
    for i in 0..60 {
        send(format!("Filler {i}"), None).await?;
    }
    send("Answer".into(), Some(original.clone())).await?;
    let missing: mtrx_core::OwnedEventId =
        format!("$missing:{}", alice.session.user_id().server_name())
            .try_into()
            .unwrap();
    send("Answer to nothing".into(), Some(missing)).await?;

    // A new device loads only the latest messages.
    let second = login(&name).await?;
    let list = second.session.room_list().await?;
    wait_for("room synced", list.updates(), |s| {
        s.rooms.iter().any(|r| r.id == room)
    })
    .await?;
    let timeline = second.session.timeline(&room).await?;
    let reply = |entries: &[TimelineEntry], body| {
        find_message(entries, body).and_then(|ev| message(ev).in_reply_to.clone())
    };
    // Back to the answer, not as far as the original.
    timeline.paginate_back(5).await?;
    let entries = wait_for("both quotes settled", timeline.updates(), |e| {
        reply(e, "Answer").is_some_and(|r| r.preview.is_some())
            && reply(e, "Answer to nothing").is_some_and(|r| r.failed)
    })
    .await?;
    assert!(!has_message(&entries, "Far back"));
    assert_eq!(
        reply(&entries, "Answer").unwrap().preview.as_deref(),
        Some("Far back")
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn members_and_notifications() -> Result<()> {
    let (_, alice) = new_user("notify").await?;
    let (_, bob) = new_user("notify").await?;
    let (_, carol) = new_user("notify").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("lab".into()),
            encrypted: true,
            invite: vec![bob.session.user_id(), carol.session.user_id()],
            ..Default::default()
        })
        .await?;
    join_synced(&bob, &room, "lab").await?;

    let members = alice.session.room(&room)?.members().await?;
    let role = |user: &Device| {
        members
            .iter()
            .find(|m| m.user.id == user.session.user_id())
            .map(|m| (m.role, m.membership))
    };
    let (joined, invited) = (Membership::Joined, Membership::Invited);
    assert_eq!(role(&alice), Some((mtrx_core::Role::Admin, joined)));
    assert_eq!(role(&bob), Some((mtrx_core::Role::Member, joined)));
    assert_eq!(role(&carol), Some((mtrx_core::Role::Member, invited)));
    assert_eq!(
        members.last().map(|m| m.user.id.clone()),
        Some(carol.session.user_id())
    );

    // Bob's message notifies alice (decrypted), not bob himself.
    let alice_timeline = alice.session.timeline(&room).await?;
    wait_for("bob joined", alice_timeline.updates(), |entries| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob.session.user_id()))
    })
    .await?;
    let notifications = alice.session.notifications();
    let bob_timeline = bob.session.timeline(&room).await?;
    timeout(
        "send",
        bob_timeline
            .send_markdown("Results are in", None)
            .await?
            .sent(),
    )
    .await??;
    let notification = wait_for("notified", notifications, |n| n.room_id == room).await?;
    assert_eq!(notification.body, "Results are in");
    assert_eq!(notification.room_name, "lab");
    assert!(!notification.highlight);

    // A mention (`m.mentions`) highlights it; a mention of someone else
    // does not, even with alice's name in the text.
    let alice_id = alice.session.user_id();
    for (text, highlight) in [
        (format!("Thanks {alice_id}!"), true),
        (
            format!(
                "{} has it, says {}",
                carol.session.user_id(),
                alice_id.localpart()
            ),
            false,
        ),
    ] {
        let notifications = alice.session.notifications();
        timeout(
            "send",
            bob_timeline.send_markdown(&text, None).await?.sent(),
        )
        .await??;
        let notification = wait_for("notified", notifications, |n| n.body == text).await?;
        assert_eq!(notification.highlight, highlight, "{text}");
    }

    // Bob reads up to carol's join: alice sees him on the message before
    // it, not on the join, which shows without readers.
    join_synced(&carol, &room, "lab").await?;
    let carol_id = carol.session.user_id();
    let is_carols_join = |ev: &mtrx_core::Event| {
        matches!(
            &ev.content,
            EventContent::Membership {
                user,
                change: MembershipChange::InvitationAccepted,
                ..
            } if *user == carol_id
        )
    };
    wait_for("bob sees carol join", bob_timeline.updates(), |e| {
        e.iter()
            .any(|x| matches!(x, TimelineEntry::Event(ev) if is_carols_join(ev)))
    })
    .await?;
    bob_timeline.mark_read().await?;
    let bob_id = bob.session.user_id();
    let last = format!(
        "{} has it, says {}",
        carol.session.user_id(),
        alice_id.localpart()
    );
    wait_for(
        "bob's receipt on his message",
        alice_timeline.updates(),
        |e| {
            let joined = e
                .iter()
                .any(|x| matches!(x, TimelineEntry::Event(ev) if is_carols_join(ev)));
            let on_message = e.iter().any(|x| {
                matches!(x, TimelineEntry::Event(ev)
                if matches!(&ev.content, EventContent::Message(m) if m.body == last)
                    && ev.read_by.iter().any(|r| r.id == bob_id))
            });
            joined && on_message
        },
    )
    .await?;
    let entries = alice_timeline.current();
    assert!(
        entries.iter().all(|x| match x {
            TimelineEntry::Event(ev) => !ev.is_state() || ev.read_by.is_empty(),
            _ => true,
        }),
        "no readers on state events"
    );
    Ok(())
}

async fn send_text(
    timeline: &mtrx_core::RoomTimeline,
    text: &str,
) -> Result<mtrx_core::OwnedEventId> {
    Ok(timeout("send", timeline.send_markdown(text, None).await?.sent()).await??)
}

/// Collect notifications until one came with each of `bodies`, and those
/// still on their way then (such as a second copy).
async fn collect_notifications(
    what: &str,
    notifications: impl Stream<Item = mtrx_core::Notification>,
    bodies: &[String],
) -> Result<Vec<mtrx_core::Notification>> {
    let mut notifications = std::pin::pin!(notifications);
    let mut got: Vec<mtrx_core::Notification> = Vec::new();
    timeout(what, async {
        while !bodies.iter().all(|b| got.iter().any(|n| &n.body == b)) {
            match notifications.next().await {
                Some(n) => got.push(n),
                None => break,
            }
        }
    })
    .await?;
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(n) = notifications.next().await {
            got.push(n);
        }
    })
    .await;
    Ok(got)
}

/// Bob is notified of messages in rooms whose messages he never loaded (he
/// opens no timeline), encrypted or not: live, after being offline while a
/// room got several messages, and for rooms beyond the room list's first
/// rooms. Once each, as the rooms' notify modes say, and not for his own.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn notifications_for_rooms_never_opened() -> Result<()> {
    let (_, alice) = new_user("unopened").await?;
    let (_, bob) = new_user("unopened").await?;
    alice.session.set_display_name("Alice Smith").await?;
    let bob_id = bob.session.user_id();
    let joined = |entries: &Vec<TimelineEntry>| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob_id))
    };

    // Mentions only: in the encrypted room a mention is told apart from
    // other messages only once decrypted.
    let mut rooms = Vec::new();
    for (name, encrypted) in [("secret", true), ("plain", false)] {
        let room = alice
            .session
            .create_room(NewRoom {
                name: Some(name.into()),
                encrypted,
                invite: vec![bob_id.clone()],
                ..Default::default()
            })
            .await?;
        join_synced(&bob, &room, name).await?;
        bob.session
            .room(&room)?
            .set_notify(NotifyMode::Mentions)
            .await?;
        let timeline = alice.session.timeline(&room).await?;
        wait_for("bob joined", timeline.updates(), joined).await?;
        rooms.push((name, room, timeline));
    }
    let direct = alice.session.direct_chat(&bob_id).await?;
    join_synced(&bob, &direct, "Alice Smith").await?;
    let direct_timeline = alice.session.timeline(&direct).await?;
    wait_for("bob joined", direct_timeline.updates(), joined).await?;

    // Live.
    for (name, room, timeline) in &rooms {
        let notifications = bob.session.notifications();
        let text = format!("{name}: over to you {bob_id}");
        send_text(timeline, &text).await?;
        let n = wait_for("notified of a mention", notifications, |n| n.body == text).await?;
        assert_eq!(&n.room_id, room);
        assert_eq!(n.room_name, *name);
        assert_eq!(n.sender.display_name(), "Alice Smith");
        assert!(n.highlight);
    }
    let notifications = bob.session.notifications();
    send_text(&direct_timeline, "Lunch?").await?;
    let n = wait_for("notified of a direct message", notifications, |n| {
        n.body == "Lunch?"
    })
    .await?;
    assert_eq!(n.room_id, direct);
    assert_eq!(n.sender.display_name(), "Alice Smith");
    assert!(n.direct);

    // More rooms than the room list syncs first (20).
    let mut others = Vec::new();
    for i in 0..22 {
        let room = alice
            .session
            .create_room(NewRoom {
                name: Some(format!("other {i}")),
                invite: vec![bob_id.clone()],
                ..Default::default()
            })
            .await?;
        bob.session
            .join(<&mtrx_core::RoomOrAliasId>::from(&*room), &[])
            .await?;
        others.push(room);
    }
    let bob_list = bob.session.room_list().await?;
    wait_for("bob in all rooms", bob_list.updates(), |s| {
        others.iter().all(|room| {
            (s.rooms.iter()).any(|r| &r.id == room && r.membership == Membership::Joined)
        })
    })
    .await?;

    // Offline while each room gets a mention and then other messages, and
    // the other rooms get newer ones.
    bob.session.stop_sync().await;
    let mentions: Vec<String> = rooms
        .iter()
        .map(|(name, ..)| format!("{name}: back to you {bob_id}"))
        .collect();
    for ((name, _, timeline), mention) in rooms.iter().zip(&mentions) {
        send_text(timeline, mention).await?;
        send_text(timeline, &format!("{name}: something else")).await?;
        send_text(timeline, &format!("{name}: and more")).await?;
    }
    for room in &others {
        send_text(&alice.session.timeline(room).await?, "news").await?;
    }
    let notifications = bob.session.notifications();
    bob.session.start_sync().await;
    let got =
        collect_notifications("notified after being offline", notifications, &mentions).await?;
    for ((name, room, _), mention) in rooms.iter().zip(&mentions) {
        let of_room: Vec<_> = got.iter().filter(|n| &n.room_id == room).collect();
        assert_eq!(of_room.len(), 1, "{name}: the mention, once: {of_room:?}");
        assert_eq!(&of_room[0].body, mention);
        assert_eq!(of_room[0].room_name, *name);
        assert_eq!(of_room[0].sender.display_name(), "Alice Smith");
    }

    // Not for his own messages.
    let (_, plain, alice_plain) = &rooms[1];
    let notifications = bob.session.notifications();
    send_text(
        &bob.session.timeline(plain).await?,
        &format!("note to self {bob_id}"),
    )
    .await?;
    send_text(alice_plain, &format!("last one {bob_id}")).await?;
    let n = wait_for("notified", notifications, |n| &n.room_id == plain).await?;
    assert!(n.body.starts_with("last one"), "{}", n.body);
    Ok(())
}

/// The file of the message of `entries` named `filename`.
fn find_media<'a>(entries: &'a [TimelineEntry], filename: &str) -> Option<&'a mtrx_core::Media> {
    entries.iter().find_map(|e| match e {
        TimelineEntry::Event(ev) => match &ev.content {
            EventContent::Message(m) => m.media.as_ref().filter(|m| m.filename == filename),
            _ => None,
        },
        _ => None,
    })
}

/// A plain and an encrypted file, downloaded by someone else: streamed with
/// rising progress, and decrypted; to a file, and to the cache.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn downloads() -> Result<()> {
    let (_, alice) = new_user("dl").await?;
    let (_, bob) = new_user("dl").await?;
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let dir = TempDir::new()?;
    for encrypted in [false, true] {
        let name = format!("downloads {encrypted}");
        let room = alice
            .session
            .create_room(NewRoom {
                name: Some(name.clone()),
                encrypted,
                invite: vec![bob.session.user_id()],
                ..Default::default()
            })
            .await?;
        join_synced(&bob, &room, &name).await?;
        let alice_timeline = alice.session.timeline(&room).await?;
        wait_for("bob joined", alice_timeline.updates(), |entries| {
            entries.iter().any(
                |e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob.session.user_id()),
            )
        })
        .await?;
        let attachment = Attachment {
            filename: "melt.bin".into(),
            mimetype: "application/octet-stream".into(),
            bytes: data.clone(),
            video: None,
        };
        let pending = alice_timeline
            .send("", vec![attachment], None, None, MediaQuality::Original)
            .await?;
        timeout("sent", pending.sent()).await??;

        let bob_timeline = bob.session.timeline(&room).await?;
        let entries = wait_for("bob sees the file", bob_timeline.updates(), |e| {
            find_media(e, "melt.bin").is_some()
        })
        .await?;
        let media = find_media(&entries, "melt.bin").unwrap().clone();
        let target = dir.path().join(format!("melt-{encrypted}.bin"));
        let id = bob
            .session
            .room(&room)?
            .download(&media, None, SaveTo::File(target.clone()));
        let downloads = bob.session.downloads();
        let seen = tokio::spawn({
            let mut updates = downloads.updates();
            async move {
                let mut received = Vec::new();
                while let Some(list) = updates.next().await {
                    match list.iter().find(|d| d.id == id).map(|d| &d.state) {
                        Some(DownloadState::Downloading { received: r, .. }) => received.push(*r),
                        _ => break,
                    }
                }
                received
            }
        });
        assert_eq!(
            timeout("downloaded", bob.session.finished(id)).await??,
            target
        );
        assert!(std::fs::read(&target)? == data, "encrypted: {encrypted}");
        let received = timeout("progress", seen).await??;
        assert!(received.is_sorted(), "{received:?}");
        let download = downloads.get().into_iter().find(|d| d.id == id).unwrap();
        assert_eq!(download.room_name, name);
        assert_eq!(download.size, Some(data.len() as u64));

        // To the cache: once.
        let room = bob.session.room(&room)?;
        let cached = room.download(&media, None, SaveTo::Cache);
        let path = timeout("cached", bob.session.finished(cached)).await??;
        assert!(path.starts_with(bob.session.profile().cache_dir()));
        assert!(path.ends_with("melt.bin"));
        assert!(std::fs::read(&path)? == data);
        assert_eq!(room.download(&media, None, SaveTo::Cache), cached);
    }
    Ok(())
}

/// A room of alice's that bob joined, and the file of each attachment
/// alice sent there, as bob's timeline shows it.
async fn shared_files(
    alice: &Device,
    bob: &Device,
    encrypted: bool,
    attachments: Vec<Attachment>,
) -> Result<(mtrx_core::OwnedRoomId, Vec<mtrx_core::Media>)> {
    let name = format!("audio {encrypted}");
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some(name.clone()),
            encrypted,
            invite: vec![bob.session.user_id()],
            ..Default::default()
        })
        .await?;
    join_synced(bob, &room, &name).await?;
    let alice_timeline = alice.session.timeline(&room).await?;
    wait_for("bob joined", alice_timeline.updates(), |entries| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob.session.user_id()))
    })
    .await?;
    let names: Vec<String> = attachments.iter().map(|a| a.filename.clone()).collect();
    for attachment in attachments {
        let pending = alice_timeline
            .send("", vec![attachment], None, None, MediaQuality::Original)
            .await?;
        timeout("sent", pending.sent()).await??;
    }
    let bob_timeline = bob.session.timeline(&room).await?;
    let entries = wait_for("bob sees the files", bob_timeline.updates(), |e| {
        names.iter().all(|name| find_media(e, name).is_some())
    })
    .await?;
    let files = (names.iter())
        .map(|name| find_media(&entries, name).unwrap().clone())
        .collect();
    Ok((room, files))
}

/// A message's audio for the player: encrypted Ogg Opus as WAV, with
/// progress, and fetched once for two calls at once; a plain MP3 as it
/// is; a file downloaded to the cache, without fetching it again.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn audio_files() -> Result<()> {
    let (_, alice) = new_user("audio").await?;
    let (_, bob) = new_user("audio").await?;
    let cache = bob.session.profile().cache_dir().join("audio");
    let attachment = |filename: &str, mimetype: &str, bytes: Vec<u8>| Attachment {
        filename: filename.into(),
        mimetype: mimetype.into(),
        bytes,
        video: None,
    };

    let voice = attachment(
        "Voice message.ogg",
        "audio/ogg",
        test_support::ogg_opus_sine(440.0, 3, 0),
    );
    let voice = shared_files(&alice, &bob, true, vec![voice])
        .await?
        .1
        .remove(0);
    let (one, two) = (
        std::sync::Mutex::new(Vec::new()),
        std::sync::Mutex::new(Vec::new()),
    );
    let (first, second) = timeout(
        "audio files",
        futures_util::future::join(
            bob.session
                .audio_file(&voice, |f| one.lock().unwrap().push(f)),
            bob.session
                .audio_file(&voice, |f| two.lock().unwrap().push(f)),
        ),
    )
    .await?;
    let wav = first?;
    assert_eq!(second?, wav);
    assert!(wav.starts_with(&cache), "{wav:?}");
    assert_eq!(wav.extension().unwrap(), "wav");
    assert_eq!(std::fs::metadata(&wav)?.len(), 44 + 3 * 48_000 * 2);
    let (one, two) = (one.into_inner().unwrap(), two.into_inner().unwrap());
    // One call fetched it; the other found it.
    let progress = if one.is_empty() { two } else { one };
    let fractions: Vec<f32> = progress.iter().flatten().copied().collect();
    assert!(fractions.is_sorted(), "{progress:?}");
    assert_eq!(fractions.last(), Some(&1.0), "{progress:?}");
    // Then it converted.
    assert_eq!(progress.last(), Some(&None), "{progress:?}");
    let files: Vec<_> = std::fs::read_dir(&cache)?.collect::<Result<_, _>>()?;
    assert_eq!(files.len(), 1, "{files:?}");

    let mp3 = b"ID3\x04\0\0\0\0\0\0".repeat(1000);
    let notes = b"\0\0\0\x18ftypM4A ".repeat(1000);
    let (room, files) = shared_files(
        &alice,
        &bob,
        false,
        vec![
            attachment("song.mp3", "audio/mpeg", mp3.clone()),
            attachment("notes.m4a", "audio/mp4", notes.clone()),
        ],
    )
    .await?;
    let progress = std::sync::Mutex::new(Vec::new());
    let song = timeout(
        "an MP3",
        bob.session
            .audio_file(&files[0], |f| progress.lock().unwrap().push(f)),
    )
    .await??;
    assert_eq!(song.extension().unwrap(), "mp3");
    assert!(std::fs::read(&song)? == mp3);
    assert_eq!(progress.into_inner().unwrap().last(), Some(&Some(1.0)));

    // Downloaded to the cache (as the phones do): that file, not fetched
    // again.
    let id = bob
        .session
        .room(&room)?
        .download(&files[1], None, SaveTo::Cache);
    let downloaded = timeout("downloaded", bob.session.finished(id)).await??;
    let progress = std::sync::Mutex::new(Vec::new());
    let notes_file = timeout(
        "a downloaded file",
        bob.session
            .audio_file(&files[1], |f| progress.lock().unwrap().push(f)),
    )
    .await??;
    assert_eq!(notes_file, downloaded);
    assert!(std::fs::read(&notes_file)? == notes);
    assert!(progress.into_inner().unwrap().is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn images_and_files() -> Result<()> {
    let (_, alice) = new_user("media").await?;
    let (_, bob) = new_user("media").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("media".into()),
            encrypted: true,
            invite: vec![bob.session.user_id()],
            ..Default::default()
        })
        .await?;
    join_synced(&bob, &room, "media").await?;
    let alice_timeline = alice.session.timeline(&room).await?;
    wait_for("bob joined", alice_timeline.updates(), |entries| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob.session.user_id()))
    })
    .await?;

    let small = test_png(48);
    let big = test_png(1200);
    let notes = b"basal melt: 0.1 m/yr\n".to_vec();
    let dir = TempDir::new()?;
    let notes_path = dir.path().join("notes.txt");
    std::fs::write(&notes_path, &notes)?;
    // The text, then each file as a message of its own, in order.
    let png = |name: &str, bytes: &Vec<u8>| Attachment {
        filename: name.into(),
        mimetype: "image/png".into(),
        bytes: bytes.clone(),
        video: None,
    };
    // Each upload reports its progress, and is gone once sent.
    let uploads = alice_timeline.uploads().await?;
    let reported = tokio::spawn({
        let mut uploads = uploads.updates();
        async move {
            let mut seen = false;
            while let Some(now) = uploads.next().await {
                seen |= now.iter().any(|u| u.total > 0);
                if seen && now.is_empty() {
                    break;
                }
            }
        }
    });
    let pending = alice_timeline
        .send(
            "Results:",
            vec![
                png("small.png", &small),
                png("big.png", &big),
                Attachment::read(&notes_path).await?,
            ],
            None,
            None,
            MediaQuality::Original,
        )
        .await?;
    timeout("all sent", pending.sent()).await??;
    timeout("uploads reported", reported).await??;

    let bob_timeline = bob.session.timeline(&room).await?;
    let entries = wait_for("bob sees the files", bob_timeline.updates(), |e| {
        ["small.png", "big.png", "notes.txt"]
            .iter()
            .all(|name| find_media(e, name).is_some())
    })
    .await?;
    let order: Vec<&str> = entries
        .iter()
        .filter_map(|e| match e {
            TimelineEntry::Event(ev) => match &ev.content {
                EventContent::Message(m) => Some(m.body.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(order, ["Results:", "small.png", "big.png", "notes.txt"]);
    let image = find_media(&entries, "small.png").unwrap();
    assert_eq!(image.kind, mtrx_core::MediaKind::Image);
    assert_eq!((image.width, image.height), (Some(48), Some(48)));
    assert_eq!(image.size, Some(small.len() as u64));
    assert_eq!(image.mimetype.as_deref(), Some("image/png"));
    let file = find_media(&entries, "notes.txt").unwrap();
    assert_eq!(file.kind, mtrx_core::MediaKind::File);
    assert_eq!(file.mimetype.as_deref(), Some("text/plain"));
    assert_eq!((file.width, file.height), (None, None));

    let s = &bob.session;
    assert_eq!(s.media_content(&image.source).await?, small);
    assert_eq!(s.media_preview(&image.source).await?, small);
    assert_eq!(s.media_content(&file.source).await?, notes);
    // The big image comes with a thumbnail.
    let big_media = find_media(&entries, "big.png").unwrap();
    assert_eq!(s.media_content(&big_media.source).await?, big);
    let preview = image::load_from_memory(&s.media_preview(&big_media.source).await?)?;
    assert_eq!((preview.width(), preview.height()), (600, 600));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn room_categories_and_tags() -> Result<()> {
    let (name, first) = new_user("categories").await?;
    let s = &first.session;
    let room = s
        .create_room(NewRoom {
            name: Some("ice".into()),
            ..Default::default()
        })
        .await?;
    let second = login(&name).await?;

    // A change shows at once, and reaches the other device.
    let mut id = String::new();
    s.change_room_categories(|c| {
        let layout = c.layout_mut(None);
        id = layout.add_category("Projects");
        layout.place(&room, Some(&id));
    })
    .await?;
    assert_eq!(
        s.room_categories()
            .home
            .category_of(&room)
            .map(|c| c.name.clone()),
        Some("Projects".into())
    );
    wait_for(
        "the other device sees the category",
        second.session.room_categories_updates().updates(),
        |c| {
            c.home
                .category(&id)
                .is_some_and(|c| c.rooms == [room.clone()])
        },
    )
    .await?;

    // So do room list colours.
    s.change_room_list_colours(|c| {
        c.home = Some("Teal".into());
        c.spaces.insert(room.clone(), "Rose".into());
    })
    .await?;
    assert_eq!(s.room_list_colours().home.as_deref(), Some("Teal"));
    wait_for(
        "the other device sees the colours",
        second.session.room_list_colours_updates().updates(),
        |c| {
            c.home.as_deref() == Some("Teal")
                && c.spaces.get(&room).map(String::as_str) == Some("Rose")
        },
    )
    .await?;

    // Tags show in the room list.
    let list = s.room_list().await?;
    list.wait_for(|s| s.loaded).await;
    s.room(&room)?
        .set_tag(mtrx_core::RoomTag::Favourite)
        .await?;
    let tag =
        |state: &mtrx_core::RoomListState| state.rooms.iter().find(|r| r.id == room).map(|r| r.tag);
    wait_for("favourite", list.updates(), |state| {
        tag(state) == Some(mtrx_core::RoomTag::Favourite)
    })
    .await?;
    s.room(&room)?
        .set_tag(mtrx_core::RoomTag::LowPriority)
        .await?;
    wait_for("low priority", list.updates(), |state| {
        tag(state) == Some(mtrx_core::RoomTag::LowPriority)
    })
    .await?;
    s.room(&room)?.set_tag(mtrx_core::RoomTag::None).await?;
    wait_for("untagged", list.updates(), |state| {
        tag(state) == Some(mtrx_core::RoomTag::None)
    })
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn timeline_shows_its_start() -> Result<()> {
    let (_, alice) = new_user("start").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("short".into()),
            ..Default::default()
        })
        .await?;
    let timeline = alice.session.timeline(&room).await?;
    timeout("paginate", async {
        while !timeline.paginate_back(20).await? {}
        anyhow::Ok(())
    })
    .await??;
    wait_for("start entry", timeline.updates(), |entries| {
        matches!(entries.first(), Some(TimelineEntry::Start))
    })
    .await?;
    Ok(())
}

/// A message far back is found by loading older events; one not in the
/// room is not, once its start is loaded.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn seeking_a_message_far_back() -> Result<()> {
    let (name, alice) = new_user("seek").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("seek".into()),
            ..Default::default()
        })
        .await?;
    let timeline = alice.session.timeline(&room).await?;
    let send = |text: String| {
        let timeline = &timeline;
        async move {
            let pending = timeline.send_markdown(&text, None).await?;
            anyhow::Ok(timeout("send", pending.sent()).await??)
        }
    };
    let far_back = send("Far back".into()).await?;
    for i in 0..80 {
        send(format!("Filler {i}")).await?;
    }

    // A new device loads only the latest messages.
    let second = login(&name).await?;
    let list = second.session.room_list().await?;
    wait_for("room synced", list.updates(), |s| {
        s.rooms.iter().any(|r| r.id == room)
    })
    .await?;
    let timeline = second.session.timeline(&room).await?;
    assert!(!has_message(&timeline.current(), "Far back"));
    let id = timeout("seek", timeline.seek(&far_back)).await??;
    let found = find_message(&timeline.current(), "Far back").map(|e| e.id.clone());
    assert_eq!(found.as_ref(), Some(&id));
    // There now: no loading.
    assert_eq!(timeout("item", timeline.item_of(&far_back)).await?, id);

    let missing: mtrx_core::OwnedEventId =
        format!("$missing:{}", second.session.user_id().server_name())
            .try_into()
            .unwrap();
    let not_found = timeout("seek missing", timeline.seek(&missing)).await?;
    assert!(
        matches!(not_found, Err(mtrx_core::Error::EventNotFound)),
        "{not_found:?}"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn contacts_and_user_info() -> Result<()> {
    let (_, alice) = new_user("people").await?;
    let (_, bob) = new_user("people").await?;
    let (_, carol) = new_user("people").await?;
    let s = &alice.session;
    let space = s
        .create_room(NewRoom {
            name: Some("lab".into()),
            space: true,
            invite: vec![bob.session.user_id()],
            ..Default::default()
        })
        .await?;
    let room = s
        .create_room(NewRoom {
            name: Some("ice".into()),
            parent: Some(space.clone()),
            invite: vec![bob.session.user_id(), carol.session.user_id()],
            ..Default::default()
        })
        .await?;
    join_synced(&bob, &space, "lab").await?;
    join_synced(&bob, &room, "ice").await?;
    join_synced(&carol, &room, "ice").await?;

    let (bob_id, carol_id) = (bob.session.user_id(), carol.session.user_id());
    let contacts = timeout("contacts", async {
        loop {
            let contacts = s.contacts().await?;
            let ids: Vec<_> = contacts.iter().map(|c| c.user.id.clone()).collect();
            if ids.contains(&bob_id) && ids.contains(&carol_id) {
                return anyhow::Ok(contacts);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await??;
    // Bob shares the space too, so he comes first.
    assert_eq!(contacts[0].user.id, bob_id);
    assert_eq!(contacts[0].spaces, std::slice::from_ref(&space));
    assert!(!contacts.iter().any(|c| c.user.id == s.user_id()));

    let info = s.user_info(&bob_id).await?;
    assert_eq!(info.user.name.as_deref(), Some(bob_id.localpart()));
    assert!(info.shared.contains(&space) && info.shared.contains(&room));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn notes_to_self() -> Result<()> {
    let (_, alice) = new_user("notes").await?;
    let s = &alice.session;
    assert_eq!(s.notes_room(), None);
    let notes = s.direct_chat(&s.user_id()).await?;
    let list = s.room_list().await?;
    let state = wait_for("notes listed as a direct chat", list.updates(), |state| {
        state.rooms.iter().any(|r| {
            r.id == notes
                && r.kind == RoomKind::Direct
                && r.direct_user.as_ref().map(|u| &u.id) == Some(&s.user_id())
        })
    })
    .await?;
    assert_eq!(
        state
            .rooms
            .iter()
            .find(|r| r.id == notes)
            .map(|r| r.name.as_str()),
        Some("Notes")
    );
    // Found again rather than created twice.
    assert_eq!(s.direct_chat(&s.user_id()).await?, notes);
    assert_eq!(s.notes_room(), Some(notes.clone()));

    let timeline = s.timeline(&notes).await?;
    timeout(
        "send",
        timeline.send_markdown("buy milk", None).await?.sent(),
    )
    .await??;
    wait_for("note", timeline.updates(), |e| has_message(e, "buy milk")).await?;
    timeout(
        "second note",
        timeline
            .send_markdown("- check *ice* data", None)
            .await?
            .sent(),
    )
    .await??;
    let entries = wait_for("both notes", timeline.updates(), |e| {
        has_message(e, "- check *ice* data")
    })
    .await?;
    let exported = mtrx_core::notes_markdown(&entries, None);
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    assert!(exported.starts_with(&format!("## {today} ")), "{exported}");
    assert!(exported.contains("\n\nbuy milk\n\n## "), "{exported}");
    assert!(exported.ends_with("\n\n- check *ice* data\n"), "{exported}");
    let tomorrow = chrono::Local::now().date_naive().succ_opt().unwrap();
    assert_eq!(mtrx_core::notes_markdown(&entries, Some(tomorrow)), "");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn room_settings() -> Result<()> {
    let (_, alice) = new_user("settings").await?;
    let s = &alice.session;
    assert_eq!(s.connection(), Connection::Online);
    let room = s
        .create_room(NewRoom {
            name: Some("settings".into()),
            ..Default::default()
        })
        .await?;
    let list = s.room_list().await?;
    // Its state (name, permissions) comes with sync.
    wait_for("room synced", list.updates(), |state| {
        state
            .rooms
            .iter()
            .any(|r| r.id == room && r.name == "settings")
    })
    .await?;
    let live = timeout("settings read", s.room(&room)?.settings()).await?;
    let settings = live.get();
    let rights = settings.rights;
    assert!(rights.rename && rights.change_topic && rights.change_picture && rights.invite);
    // The room list's are the same.
    wait_for_rights("the list's rights", s, &room, |r| *r == rights).await?;
    assert_eq!(settings.notify, NotifyMode::All);

    // Each change shows at once, and waits for the one before to be
    // confirmed by sync: well before its 10 s limit.
    for mode in [NotifyMode::Mute, NotifyMode::Mentions, NotifyMode::All] {
        let started = std::time::Instant::now();
        s.room(&room)?.set_notify(mode).await?;
        assert!(started.elapsed() < Duration::from_secs(5), "not confirmed");
        wait_for("the mode", live.updates(), |s| s.notify == mode).await?;
    }

    // Who can join: anyone, the space's members, invited people. Space
    // members only for a room in a space.
    assert!(settings.rights.change_join_rule);
    assert_eq!(settings.join_rule, JoinRule::Invite);
    assert_eq!(
        settings.join_rule_choices,
        [JoinRule::Invite, JoinRule::Knock, JoinRule::Public]
    );
    s.room(&room)?.set_join_rule(JoinRule::Public).await?;
    let has_rule = |state: &mtrx_core::RoomListState, rule| {
        (state.rooms.iter()).any(|r| r.id == room && r.join_rule == rule)
    };
    wait_for("public", list.updates(), |state| {
        has_rule(state, JoinRule::Public)
    })
    .await?;
    let space = s
        .create_room(NewRoom {
            name: Some("settings space".into()),
            space: true,
            ..Default::default()
        })
        .await?;
    s.room(&space)?.add_child(&room).await?;
    wait_for("in the space", list.updates(), |state| {
        state.rooms.iter().any(|r| r.id == room) && state.graph.parents(&room).contains(&space)
    })
    .await?;
    s.room(&room)?.set_join_rule(JoinRule::SpaceMembers).await?;
    wait_for("space members", list.updates(), |state| {
        has_rule(state, JoinRule::SpaceMembers)
    })
    .await?;
    let settings = wait_for("space members offered", live.updates(), |s| {
        s.join_rule == JoinRule::SpaceMembers
    })
    .await?;
    assert_eq!(settings.join_rule_choices.len(), 4);
    s.room(&room)?.set_join_rule(JoinRule::Invite).await?;
    wait_for("invite only", list.updates(), |state| {
        has_rule(state, JoinRule::Invite)
    })
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn signed_out_elsewhere() -> Result<()> {
    let name = unique_name("ended");
    register(&name).await?;
    let dir = TempDir::new()?;
    let profile = || Profile::new("p", dir.path(), SecretStore::File);
    let session = Session::login(profile()?, &homeserver(), &name, PASSWORD).await?;
    session.start_sync().await;
    // Restoring in a second process works alongside (tokens are shared).
    drop(Session::restore(profile()?).await?);

    test_support::log_out_everywhere(&name)
        .await
        .map_err(anyhow::Error::msg)?;
    wait_for("signed out", session.connection_updates().updates(), |c| {
        *c == Connection::SignedOut
    })
    .await?;
    assert_eq!(session.connection(), Connection::SignedOut);
    session.reconnect().await;
    assert!(
        !test_support::syncing(&session),
        "signed out, sync stays stopped"
    );

    session.forget().await?;
    assert!(matches!(
        Session::restore(profile()?).await,
        Err(mtrx_core::Error::NotLoggedIn(_))
    ));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn reconnect_leaves_working_sync_alone() -> Result<()> {
    let (_, alice) = new_user("online").await?;
    let session = &alice.session;
    // Online once a room created here comes back through sync.
    let room = session.create_room(NewRoom::default()).await?;
    let list = session.room_list().await?;
    wait_for("synced", list.updates(), |s| {
        s.rooms.iter().any(|r| r.id == room)
    })
    .await?;
    assert_eq!(session.connection(), Connection::Online);

    let mut changes = std::pin::pin!(session.connection_updates().updates());
    changes.next().await; // the current one
    session.reconnect().await;
    assert!(test_support::syncing(session));
    assert_eq!(session.connection(), Connection::Online);
    assert!(
        tokio::time::timeout(Duration::from_secs(2), changes.next())
            .await
            .is_err(),
        "online, reconnecting changes nothing"
    );

    // Stopped (the app in the background), it stays stopped.
    session.stop_sync().await;
    session.reconnect().await;
    assert!(!test_support::syncing(session));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn unsent_messages_come_back_as_drafts() -> Result<()> {
    let (_, alice) = new_user("alice").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("unsent".into()),
            ..Default::default()
        })
        .await?;
    let timeline = alice.session.timeline(&room).await?;
    let first = timeline.send_markdown("first", None).await?;
    let first = timeout("first sent", first.sent()).await??;
    // The server refuses events over 64 KiB, whatever we try.
    let too_long = "x".repeat(70_000);
    let failed = |entries: &Vec<TimelineEntry>| {
        find_message(entries, &too_long)
            .is_some_and(|ev| matches!(ev.send_state, mtrx_core::SendState::Failed(_)))
    };
    let pending = timeline.send_markdown(&too_long, None).await?;
    assert!(timeout("refused", pending.sent()).await?.is_err());
    let entries = wait_for("shown as failed", timeline.updates(), failed).await?;
    let key = find_message(&entries, &too_long).unwrap().key.clone();

    // Queued behind it, it waits: taken back, its Markdown and reply come
    // back, and it is gone.
    let reply = "**queued** reply";
    timeline.send_markdown(reply, Some(&first)).await?;
    let entries = wait_for("queued", timeline.updates(), |entries| {
        find_message(entries, reply).is_some()
    })
    .await?;
    let queued = find_message(&entries, reply).unwrap();
    assert_eq!(queued.send_state, mtrx_core::SendState::Sending);
    let draft = timeline.unsend(&queued.key).await?;
    assert_eq!(
        draft,
        Some(Draft {
            text: reply.into(),
            reply_to: Some(first.clone()),
        })
    );
    wait_for("its echo gone", timeline.updates(), |entries| {
        find_message(entries, reply).is_none()
    })
    .await?;

    // Sent again: sending, then failed again.
    let mut updates = std::pin::pin!(timeline.updates());
    timeline.retry(&key).await?;
    wait_for("sending again", &mut updates, |entries| {
        find_message(entries, &too_long)
            .is_some_and(|ev| ev.send_state == mtrx_core::SendState::Sending)
    })
    .await?;
    wait_for("failed again", &mut updates, failed).await?;

    // What is queued after it waits for it; once it is taken back, it is
    // sent.
    let later = timeline.send_markdown("after the long one", None).await?;
    let draft = timeline.unsend(&key).await?;
    assert_eq!(draft.map(|d| d.text), Some(too_long.clone()));
    timeout("sent after unsending", later.sent()).await??;
    let entries = timeline.current();
    assert!(find_message(&entries, &too_long).is_none());
    // A sent message is no longer a local echo.
    let sent = find_message(&entries, "after the long one").unwrap();
    assert!(timeline.retry(&sent.key).await.is_err());
    assert!(timeline.unsend(&sent.key).await.is_err());
    Ok(())
}

/// Long enough for a watcher's next read of a user (once a minute).
const PRESENCE_TIMEOUT: Duration = Duration::from_secs(100);

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn presence_between_users() -> Result<()> {
    let (_, alice) = new_user("presence").await?;
    let (_, bob) = new_user("presence").await?;
    let (_, carol) = new_user("presence").await?;
    let alice_id = alice.session.user_id();
    // Synapse shows presence to those who share a room.
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("here".into()),
            invite: vec![bob.session.user_id()],
            ..Default::default()
        })
        .await?;
    join_synced(&bob, &room, "here").await?;

    alice
        .session
        .set_presence(PresenceState::Online, Some("In a meeting"))
        .await?;
    let seen = bob.session.presence(&alice_id).await?;
    assert_eq!(seen.state, PresenceState::Online);
    assert_eq!(seen.status_message.as_deref(), Some("In a meeting"));
    assert!(seen.currently_active);
    let last_active = seen.last_active.context("last active")?;
    let ago = SystemTime::now()
        .duration_since(last_active)
        .unwrap_or_default();
    assert!(ago < TIMEOUT, "{ago:?}");

    let watcher = bob.session.watch_presence([alice_id.clone()]);
    let mut updates = std::pin::pin!(watcher.updates());
    let (user, first) = timeout("the first presence", updates.next())
        .await?
        .context("ended")??;
    assert_eq!(
        (user, first.state),
        (alice_id.clone(), PresenceState::Online)
    );

    // Read again a minute later: the server kept Alice's presence (it
    // drops one not refreshed for 30 s), so the change is to unavailable,
    // not offline.
    alice
        .session
        .set_presence(PresenceState::Unavailable, None)
        .await?;
    let changed = tokio::time::timeout(PRESENCE_TIMEOUT, async {
        while let Some(update) = updates.next().await {
            let (_, presence) = update?;
            if presence.state != PresenceState::Online {
                return Ok(presence);
            }
        }
        bail!("the watcher ended")
    })
    .await
    .context("timed out: the change to unavailable")??;
    assert_eq!(changed.state, PresenceState::Unavailable);
    assert_eq!(changed.status_message, None);

    alice
        .session
        .set_presence(PresenceState::Offline, None)
        .await?;
    let seen = bob.session.presence(&alice_id).await?;
    assert_eq!(seen.state, PresenceState::Offline);

    // Ours from the app's activity: online in the foreground, offline in
    // the background.
    let own = alice.session.own_presence();
    own.activity(Activity::Foreground).await?;
    let seen = bob.session.presence(&alice_id).await?;
    assert_eq!(seen.state, PresenceState::Online);
    own.activity(Activity::Background).await?;
    let seen = bob.session.presence(&alice_id).await?;
    assert_eq!(seen.state, PresenceState::Offline);

    // Synapse refuses the presence of someone Bob shares no room with,
    // while it answers his own: that user's error, not a server without
    // presence.
    match bob.session.presence(&carol.session.user_id()).await {
        Err(mtrx_core::Error::PresenceUnavailable(answer)) => {
            bail!("a stranger's presence read as unavailable: {answer}")
        }
        Err(e) => assert!(e.to_string().contains("M_FORBIDDEN"), "{e}"),
        Ok(presence) => bail!("a stranger's presence: {presence:?}"),
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn someone_elses_public_room_is_public() -> Result<()> {
    let (_, bob) = new_user("host").await?;
    let (alice_name, alice) = new_user("guest").await?;
    let room = bob
        .session
        .create_room(NewRoom {
            name: Some("open to all".into()),
            ..Default::default()
        })
        .await?;
    bob.session
        .room(&room)?
        .set_join_rule(JoinRule::Public)
        .await?;
    let public = async |what: &str, device: &Device| -> Result<()> {
        let list = device.session.room_list().await?;
        wait_for(what, list.updates(), |state| {
            (state.rooms.iter()).any(|r| r.id == room && r.join_rule == JoinRule::Public)
        })
        .await?;
        Ok(())
    };
    public("public for its creator", &bob).await?;
    alice
        .session
        .join(<&mtrx_core::RoomOrAliasId>::from(&*room), &[])
        .await?;
    public("public once joined", &alice).await?;
    // And on a device that first sees it already joined.
    let other = login(&alice_name).await?;
    public("public on another device", &other).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn drafts_are_kept_per_room_across_restarts() -> Result<()> {
    let (_, alice) = new_user("drafts").await?;
    let s = &alice.session;
    let room = s.create_room(NewRoom::default()).await?;
    let other = s.create_room(NewRoom::default()).await?;
    let mut with_drafts = Box::pin(s.rooms_with_drafts_updates().updates());
    assert!(with_drafts.next().await.unwrap().is_empty());
    assert_eq!(s.room(&room)?.draft().await?, None);

    let reply_to = answered_event();
    let draft = Draft {
        text: "half a thought".into(),
        reply_to: Some(reply_to),
    };
    s.room(&room)?.save_draft(&draft).await?;
    assert_eq!(s.room(&room)?.draft().await?, Some(draft.clone()));
    assert_eq!(s.room(&other)?.draft().await?, None, "per room");
    assert_eq!(
        with_drafts.next().await.unwrap(),
        std::collections::BTreeSet::from([room.clone()])
    );

    // Kept on the device: back after a restart, and listed.
    let Device { session, _dir: dir } = alice;
    drop(session);
    let s = Arc::new(Session::restore(Profile::new("test", dir.path(), SecretStore::File)?).await?);
    assert_eq!(s.room(&room)?.draft().await?, Some(draft));
    let mut with_drafts = Box::pin(s.rooms_with_drafts_updates().updates());
    assert_eq!(
        with_drafts.next().await.unwrap(),
        std::collections::BTreeSet::from([room.clone()])
    );

    // Sending (an empty draft) clears it.
    s.room(&room)?.save_draft(&Draft::default()).await?;
    assert_eq!(s.room(&room)?.draft().await?, None);
    assert!(with_drafts.next().await.unwrap().is_empty());

    // Kept by a keeper, as the composer changes.
    let keeper = s.draft_keeper(&other);
    assert_eq!(keeper.restore().await, None);
    let elsewhere = Draft {
        text: "elsewhere".into(),
        reply_to: None,
    };
    keeper.changed(elsewhere.clone());
    keeper.flush().await;
    assert_eq!(s.room(&other)?.draft().await?, Some(elsewhere.clone()));
    assert_eq!(
        with_drafts.next().await.unwrap(),
        std::collections::BTreeSet::from([other.clone()])
    );
    assert_eq!(s.draft_keeper(&other).restore().await, Some(elsewhere));
    Ok(())
}

/// The actions the row of the message `event` offers; none without a row.
fn actions(rows: &[mtrx_core::Row], event: &mtrx_core::OwnedEventId) -> Vec<MessageAction> {
    (rows.iter())
        .find_map(|row| match row {
            mtrx_core::Row::Message(m) if m.event.event_id.as_ref() == Some(event) => {
                Some(m.actions.clone())
            }
            _ => None,
        })
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn changes_show_before_sync_brings_them() -> Result<()> {
    let (_, alice) = new_user("echoes").await?;
    let s = &alice.session;
    let list = s.room_list().await?;
    let mut lists = std::pin::pin!(s.room_lists(&list).updates());
    // A room made is coming until listed.
    let room = s
        .create_room(NewRoom {
            name: Some("echoes".into()),
            ..Default::default()
        })
        .await?;
    wait_for("listed, no longer coming", &mut lists, |l| {
        l.room(&room).is_some() && l.joining.is_empty()
    })
    .await?;
    let timeline = s.timeline(&room).await?;
    let plan = timeout(
        "send",
        timeline.send_markdown("The plan", None).await?.sent(),
    )
    .await??;
    wait_for("Pin offered", timeline.rows().updates(), |rows| {
        actions(rows, &plan).contains(&MessageAction::Pin)
    })
    .await?;

    // Without sync, the room list and the rows show our changes at once.
    s.stop_sync().await;
    s.room(&room)?.set_topic("About.").await?;
    s.room(&room)?
        .set_tag(mtrx_core::RoomTag::Favourite)
        .await?;
    s.room(&room)?.set_pinned(&plan, true).await?;
    wait_for("the changes listed", &mut lists, |l| {
        l.room(&room).is_some_and(|r| {
            r.topic.text == "About."
                && r.tag == mtrx_core::RoomTag::Favourite
                && r.pinned == [plan.clone()]
        })
    })
    .await?;
    wait_for("Unpin offered", timeline.rows().updates(), |rows| {
        actions(rows, &plan).contains(&MessageAction::Unpin)
    })
    .await?;
    // So does our reaction, added and taken away: matrix-sdk-ui's own.
    let key = find_message(&timeline.current(), "The plan")
        .unwrap()
        .key
        .clone();
    let reacted = |entries: &Vec<TimelineEntry>| {
        find_message(entries, "The plan")
            .is_some_and(|ev| (message(ev).reactions.iter()).any(|r| r.own && r.key == "👍"))
    };
    timeline.toggle_reaction(&key, "👍").await?;
    wait_for("our reaction", timeline.updates(), reacted).await?;
    timeline.toggle_reaction(&key, "👍").await?;
    wait_for("taken away", timeline.updates(), |e| !reacted(e)).await?;

    // Synced, as shown.
    s.start_sync().await;
    wait_for("synced", list.updates(), |state| {
        (state.rooms.iter())
            .any(|r| r.id == room && r.topic.text == "About." && r.pinned == [plan.clone()])
    })
    .await?;
    Ok(())
}

fn answered_event() -> mtrx_core::OwnedEventId {
    "$answered:example.org".try_into().unwrap()
}

/// Wait for export `id` to end; how it ended.
async fn export_ended(session: &Session, id: mtrx_core::ExportId) -> Result<mtrx_core::Export> {
    let exports = session.exports();
    let list = timeout(
        "export ended",
        exports.wait_for(|list| list.iter().any(|e| e.id == id && !e.is_running())),
    )
    .await?;
    list.into_iter()
        .find(|e| e.id == id)
        .context("export listed")
}

fn read(path: &std::path::Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

/// A space with a subspace, an unencrypted and an encrypted room and one
/// we left: exported as HTML and JSON, with the edit, reaction, reply,
/// decrypted message and file in place, and the index's tree.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn export_a_space() -> Result<()> {
    let (_, alice) = new_user("export").await?;
    let (_, bob) = new_user("export").await?;
    let s = &alice.session;
    let new = |name: &str, space: bool, encrypted: bool, invite: bool| NewRoom {
        name: Some(name.into()),
        space,
        encrypted,
        invite: if invite {
            vec![bob.session.user_id()]
        } else {
            Vec::new()
        },
        ..Default::default()
    };
    let space = s.create_room(new("Ice sheets", true, false, false)).await?;
    let field = s.create_room(new("Field", true, false, false)).await?;
    let lab = s.create_room(new("Lab chat", false, false, true)).await?;
    let trip = s.create_room(new("Field trip", false, true, true)).await?;
    let old = s.create_room(new("Old room", false, false, false)).await?;
    s.room(&space)?.add_child(&lab).await?;
    s.room(&space)?.add_child(&field).await?;
    s.room(&space)?.add_child(&old).await?;
    s.room(&field)?.add_child(&trip).await?;
    s.room(&old)?.leave().await?;
    join_synced(&bob, &lab, "Lab chat").await?;
    join_synced(&bob, &trip, "Field trip").await?;

    // Lab chat: a question, a reply, an edit, a reaction and a file.
    let lab_timeline = s.timeline(&lab).await?;
    let bob_lab = bob.session.timeline(&lab).await?;
    let question = send_text(&lab_timeline, "Which dataset?").await?;
    send_text(&lab_timeline, "Draft plan").await?;
    wait_for("bob sees the question", bob_lab.updates(), |e| {
        has_message(e, "Which dataset?")
    })
    .await?;
    let reply = bob_lab
        .send_markdown("The **new** one", Some(&question))
        .await?;
    timeout("reply", reply.sent()).await??;
    let entries = wait_for("the draft", lab_timeline.updates(), |e| {
        has_message(e, "Draft plan") && has_message(e, "The **new** one")
    })
    .await?;
    let draft = find_message(&entries, "Draft plan").unwrap().key.clone();
    lab_timeline.edit_markdown(&draft, "Final plan").await?;
    let answer = find_message(&entries, "The **new** one")
        .unwrap()
        .key
        .clone();
    lab_timeline.toggle_reaction(&answer, "👍").await?;
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let attachment = Attachment {
        filename: "melt.bin".into(),
        mimetype: "application/octet-stream".into(),
        bytes: data.clone(),
        video: None,
    };
    timeout(
        "file sent",
        lab_timeline
            .send("", vec![attachment], None, None, MediaQuality::Original)
            .await?
            .sent(),
    )
    .await??;
    wait_for("edited and reacted", lab_timeline.updates(), |e| {
        find_message(e, "Final plan").is_some_and(|ev| message(ev).edited)
            && find_message(e, "The **new** one")
                .is_some_and(|ev| !message(ev).reactions.is_empty())
    })
    .await?;

    // Field trip: bob's encrypted message, which alice decrypts.
    let trip_timeline = s.timeline(&trip).await?;
    wait_for("bob joined the trip", trip_timeline.updates(), |entries| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob.session.user_id()))
    })
    .await?;
    let bob_trip = bob.session.timeline(&trip).await?;
    send_text(&bob_trip, "Crevasse at km 12").await?;
    wait_for("alice decrypts", trip_timeline.updates(), |e| {
        has_message(e, "Crevasse at km 12")
    })
    .await?;

    let list = s.room_list().await?;
    wait_for("the tree", list.updates(), |state| {
        state.graph.children(&space).len() == 3 && !state.graph.children(&field).is_empty()
    })
    .await?;

    let dir = TempDir::new()?;
    let request = |format| ExportRequest {
        of: ExportOf::Space {
            space: space.clone(),
            rooms: vec![lab.clone(), trip.clone()],
        },
        format,
        range: ExportRange::All,
        files: ExportFiles::default(),
        to: SaveTo::File(dir.path().to_owned()),
    };

    let id = s.export(request(ExportFormat::Html))?;
    let export = export_ended(s, id).await?;
    let ExportState::Done(summary) = &export.state else {
        bail!("not done: {:?}", export.state)
    };
    assert_eq!(summary.rooms, 2);
    assert_eq!(summary.files, 1);
    assert_eq!(summary.undecryptable, 0);
    let folder = &export.folder;
    let folder_name = folder.file_name().unwrap().to_string_lossy();
    assert!(
        folder_name.starts_with("Mtrx – Ice sheets – "),
        "{folder_name}"
    );
    assert!(folder.join("style.css").exists());
    assert!(!folder.join(".spool").exists());
    let index = read(&export.index)?;
    assert!(
        index.contains("<a href=\"Lab%20chat/messages.html\">Lab chat</a>"),
        "{index}"
    );
    assert!(index.contains(">Field</li>"), "{index}");
    assert!(index.contains("<a href=\"Field%20trip/messages.html\">Field trip</a>"));
    assert!(
        index.contains("<span class=\"count\">Not joined</span>"),
        "{index}"
    );
    let page = read(&folder.join("Lab chat").join("messages.html"))?;
    assert!(
        page.contains("Final plan") && !page.contains("Draft plan"),
        "{page}"
    );
    assert!(page.contains("(edited)"));
    assert!(page.contains("The <strong>new</strong> one"), "{page}");
    assert!(page.contains("👍 1"), "{page}");
    assert!(page.contains("Which dataset?</blockquote>"), "{page}");
    let files: Vec<_> = std::fs::read_dir(folder.join("Lab chat").join("files"))?
        .collect::<std::io::Result<_>>()?;
    assert_eq!(files.len(), 1);
    let saved = files[0].path();
    assert!(saved.to_string_lossy().ends_with(" melt.bin"), "{saved:?}");
    assert!(std::fs::read(&saved)? == data);
    let trip_page = read(&folder.join("Field trip").join("messages.html"))?;
    assert!(trip_page.contains("Crevasse at km 12"), "{trip_page}");

    let id = s.export(request(ExportFormat::Json))?;
    let export = export_ended(s, id).await?;
    assert!(
        matches!(export.state, ExportState::Done(_)),
        "{:?}",
        export.state
    );
    assert_ne!(&export.folder, folder, "a folder of its own");
    let index: serde_json::Value = serde_json::from_str(&read(&export.index)?)?;
    assert_eq!(index["state"], "done");
    let lab_json: serde_json::Value = serde_json::from_str(&read(
        &export.folder.join("Lab chat").join("messages.json"),
    )?)?;
    assert_eq!(lab_json["room_id"], lab.as_str());
    assert_eq!(lab_json["status"], "complete");
    let messages = lab_json["messages"].as_array().context("messages")?;
    let bodies: Vec<&str> = (messages.iter())
        .filter_map(|m| m["content"]["body"].as_str())
        .collect();
    // As sent: the original and its edit.
    assert!(bodies.contains(&"Draft plan"), "{bodies:?}");
    assert!(
        (messages.iter()).any(|m| m["content"]["m.relates_to"]["rel_type"] == "m.replace"),
        "the edit"
    );
    assert_eq!(lab_json["files"].as_object().map(|f| f.len()), Some(1));
    let trip_json = read(&export.folder.join("Field trip").join("messages.json"))?;
    assert!(trip_json.contains("Crevasse at km 12"), "decrypted");
    Ok(())
}

/// Post an encrypted event of a session no device has, as `user` (with
/// a token of its own): no one can decrypt it.
async fn send_undecryptable(user: &str, room: &mtrx_core::OwnedRoomId) -> Result<()> {
    let http = reqwest::Client::new();
    let login = serde_json::json!({
        "type": "m.login.password",
        "identifier": { "type": "m.id.user", "user": user },
        "password": PASSWORD,
    });
    let response: serde_json::Value = (http
        .post(format!("{}/_matrix/client/v3/login", homeserver())))
    .json(&login)
    .send()
    .await?
    .json()
    .await?;
    let token = response["access_token"].as_str().context("a token")?;
    let content = serde_json::json!({
        "algorithm": "m.megolm.v1.aes-sha2",
        "ciphertext": "AwgAEhA2bm90IGEgcmVhbCBtZXNzYWdl",
        "sender_key": "fake+sender+key+00000000000000000000000000",
        "device_id": "NOBODY",
        "session_id": "a+session+no+one+has+00000000000000000000000",
    });
    let url = format!(
        "{}/_matrix/client/v3/rooms/{room}/send/m.room.encrypted/{}",
        homeserver(),
        unique_name("txn")
    );
    let sent = http
        .put(url)
        .bearer_auth(token)
        .json(&content)
        .send()
        .await?;
    if !sent.status().is_success() {
        bail!("sending failed: {}", sent.text().await?);
    }
    Ok(())
}

/// An event no device can decrypt is marked and counted. The limits keep
/// the newest messages.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn export_limits_and_undecryptable_messages() -> Result<()> {
    let (name, bob) = new_user("exportutd").await?;
    let room = bob
        .session
        .create_room(NewRoom {
            name: Some("vault".into()),
            encrypted: true,
            ..Default::default()
        })
        .await?;
    let timeline = bob.session.timeline(&room).await?;
    send_text(&timeline, "First").await?;
    send_undecryptable(&name, &room).await?;
    let since = SystemTime::now();
    send_text(&timeline, "Last").await?;

    let dir = TempDir::new()?;
    let export = |range| {
        let session = &bob.session;
        let id = session.export(ExportRequest {
            of: ExportOf::Room(room.clone()),
            format: ExportFormat::PlainText,
            range,
            files: ExportFiles::default(),
            to: SaveTo::File(dir.path().to_owned()),
        });
        async move {
            let export = export_ended(session, id?).await?;
            let text = read(&export.folder.join("vault").join("messages.txt"))?;
            anyhow::Ok((export, text))
        }
    };
    let (all, text) = export(ExportRange::All).await?;
    let ExportState::Done(summary) = &all.state else {
        bail!("not done: {:?}", all.state)
    };
    assert_eq!(summary.undecryptable, 1, "{text}");
    assert!(text.contains("[Unable to decrypt this message"), "{text}");
    assert!(
        text.contains(": First") && text.contains(": Last"),
        "{text}"
    );
    assert!(read(&all.index)?.contains("vault (vault/messages.txt): 3 messages"));

    let (_, text) = export(ExportRange::Last(1)).await?;
    assert!(
        text.contains(": Last") && !text.contains("Unable to decrypt") && !text.contains(": First"),
        "{text}"
    );
    let (_, text) = export(ExportRange::Since(since)).await?;
    assert!(
        text.contains(": Last") && !text.contains("Unable to decrypt") && !text.contains(": First"),
        "{text}"
    );
    Ok(())
}

/// A cancelled export keeps what it wrote: valid files, the open room
/// ending where it stopped, and the index saying so.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn cancelling_an_export_keeps_what_was_written() -> Result<()> {
    let (_, alice) = new_user("exportcancel").await?;
    let s = &alice.session;
    let space = s
        .create_room(NewRoom {
            name: Some("Notes".into()),
            space: true,
            ..Default::default()
        })
        .await?;
    let mut rooms = Vec::new();
    for name in ["one", "two"] {
        let room = s
            .create_room(NewRoom {
                name: Some(name.into()),
                ..Default::default()
            })
            .await?;
        s.room(&space)?.add_child(&room).await?;
        let timeline = s.timeline(&room).await?;
        for n in 0..3 {
            send_text(&timeline, &format!("{name} {n}")).await?;
        }
        rooms.push(room);
    }
    let dir = TempDir::new()?;
    let id = s.export(ExportRequest {
        of: ExportOf::Space {
            space: space.clone(),
            rooms: rooms.clone(),
        },
        format: ExportFormat::Json,
        range: ExportRange::All,
        files: ExportFiles::default(),
        to: SaveTo::File(dir.path().to_owned()),
    })?;
    // The folder is there at once, while it runs.
    let running = s.exports().get();
    let started = running.iter().find(|e| e.id == id).context("listed")?;
    assert!(started.is_running());
    assert!(started.folder.exists());
    s.cancel_export(id);
    let export = export_ended(s, id).await?;
    assert!(
        matches!(export.state, ExportState::Cancelled(_)),
        "{:?}",
        export.state
    );
    assert!(!export.folder.to_string_lossy().ends_with(".part"));
    assert!(!export.folder.join(".spool").exists());
    let index: serde_json::Value = serde_json::from_str(&read(&export.index)?)?;
    assert_eq!(index["state"], "cancelled");
    for name in ["one", "two"] {
        let path = export.folder.join(name).join("messages.json");
        if path.exists() {
            let room: serde_json::Value = serde_json::from_str(&read(&path)?)?;
            assert!(
                room["status"] == "stopped" || room["status"] == "complete",
                "{room}"
            );
        }
    }
    s.remove_export(id);
    assert!(s.exports().get().iter().all(|e| e.id != id));
    assert!(export.folder.exists(), "the folder stays");
    Ok(())
}

/// Our disappearing messages go once the others read them, or at the
/// latest at their limit; others see the marker.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn disappearing_messages() -> Result<()> {
    let (_, alice) = new_user("gone").await?;
    let (_, bob) = new_user("gone").await?;
    let room = alice
        .session
        .create_room(NewRoom {
            name: Some("gone".into()),
            encrypted: true,
            invite: vec![bob.session.user_id()],
            ..Default::default()
        })
        .await?;
    join_synced(&bob, &room, "gone").await?;
    let alice_timeline = alice.session.timeline(&room).await?;
    wait_for("bob joined", alice_timeline.updates(), |entries| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == bob.session.user_id()))
    })
    .await?;
    let bob_timeline = bob.session.timeline(&room).await?;
    alice.session.start_timers();
    let secs = Duration::from_secs;

    // Gone 2 s after bob read it, not before.
    let after_read = Disappear {
        after_read: secs(2),
        at_most: secs(3600),
    };
    let pending = (alice_timeline)
        .send(
            "Read me once",
            Vec::new(),
            None,
            Some(after_read),
            MediaQuality::Original,
        )
        .await?;
    timeout("send", pending.sent()).await??;
    let listed = wait_for(
        "listed as sent",
        alice.session.disappearing_updates().updates(),
        |list| list.iter().any(|d| d.event_id().is_some()),
    )
    .await?;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].disappear, after_read);
    let entries = wait_for("bob sees it", bob_timeline.updates(), |e| {
        has_message(e, "Read me once")
    })
    .await?;
    let seen = find_message(&entries, "Read me once").unwrap();
    assert_eq!(seen.disappear, Some(after_read), "marked");
    tokio::time::sleep(secs(3)).await;
    assert!(has_message(&bob_timeline.current(), "Read me once"));
    bob_timeline.mark_read().await?;
    wait_for("gone after read", bob_timeline.updates(), |e| {
        !has_message(e, "Read me once")
    })
    .await?;
    wait_for(
        "no longer listed",
        alice.session.disappearing_updates().updates(),
        |list| list.is_empty(),
    )
    .await?;

    // Never read: gone at its limit.
    let limited = Disappear {
        after_read: secs(3600),
        at_most: secs(3),
    };
    let pending = (alice_timeline)
        .send(
            "Unread",
            Vec::new(),
            None,
            Some(limited),
            MediaQuality::Original,
        )
        .await?;
    timeout("send", pending.sent()).await??;
    wait_for("bob sees it", bob_timeline.updates(), |e| {
        has_message(e, "Unread")
    })
    .await?;
    wait_for("gone at its limit", bob_timeline.updates(), |e| {
        !has_message(e, "Unread")
    })
    .await?;

    // The room's mode and the limit, kept as account data.
    let handle = alice.session.room(&room)?;
    handle.set_disappearing_mode(Some(secs(300))).await?;
    assert_eq!(handle.disappearing_mode(), Some(secs(300)), "shown at once");
    handle.set_disappearing_mode(None).await?;
    // Synced back, also after the first change's echo.
    wait_for(
        "mode off",
        alice.session.disappearing_modes_updates().updates(),
        |modes| !modes.contains_key(&room),
    )
    .await?;
    tokio::time::sleep(secs(2)).await;
    assert_eq!(handle.disappearing_mode(), None, "stays off");
    alice.session.set_disappearing_limit(secs(6 * 3600)).await?;
    assert_eq!(alice.session.disappearing_limit().at_most, secs(6 * 3600));
    Ok(())
}

/// Until `done` says so, asked every 200 ms.
async fn eventually<F: Future<Output = bool>>(
    what: &str,
    mut done: impl FnMut() -> F,
) -> Result<()> {
    timeout(what, async {
        while !done().await {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn timed_mutes() -> Result<()> {
    let (name, a) = new_user("mute").await?;
    let b = login(&name).await?;
    let new_room = |name: &str| NewRoom {
        name: Some(name.into()),
        ..Default::default()
    };
    let room = a.session.create_room(new_room("muted")).await?;
    let follows = a.session.create_room(new_room("default")).await?;
    let list = a.session.room_list().await?;
    wait_for("rooms synced", list.updates(), |state| {
        [&room, &follows]
            .iter()
            .all(|id| state.rooms.iter().any(|r| &r.id == *id))
    })
    .await?;
    let b_list = b.session.room_list().await?;
    wait_for("rooms synced on b", b_list.updates(), |state| {
        state.rooms.iter().any(|r| r.id == room)
    })
    .await?;
    let handle = a.session.room(&room)?;
    let live = timeout("settings read", handle.settings()).await?;
    handle.set_notify(NotifyMode::Mentions).await?;
    let secs = Duration::from_secs;

    // Muted until a few seconds ahead, with both devices' timers running:
    // the rule and the record at once.
    a.session.start_timers();
    b.session.start_timers();
    let until = SystemTime::now() + secs(4);
    handle.mute_until_for_test(until).await?;
    let shown = live.get();
    assert_eq!(shown.notify, NotifyMode::Mute);
    assert!(shown.muted_until.is_some());
    assert!(
        shown.notify_title.starts_with("Muted until "),
        "{}",
        shown.notify_title
    );
    assert!(
        shown.notify_explanation.ends_with(", then mentions only."),
        "{}",
        shown.notify_explanation
    );
    assert_eq!(shown.notify_choices.len(), 6);
    let (own, record) = handle.own_notify_for_test().await;
    assert_eq!(own, Some(NotifyMode::Mute));
    assert_eq!(record.map(|r| r.before), Some(Some(NotifyMode::Mentions)));
    let lists = a.session.room_lists(&list);
    wait_for("muted in the room list", lists.updates(), |lists| {
        lists.muted.get(&room).is_some_and(|end| end.is_some())
    })
    .await?;

    // Once due, Mentions again and no record, on both devices.
    let b_handle = b.session.room(&room)?;
    for handle in [&handle, &b_handle] {
        eventually("unmuted with its mode", || async move {
            handle.own_notify_for_test().await == (Some(NotifyMode::Mentions), None)
        })
        .await?;
    }
    wait_for("settings unmuted", live.updates(), |s| {
        s.notify == NotifyMode::Mentions && s.muted_until.is_none()
    })
    .await?;
    wait_for("not muted in the room list", lists.updates(), |lists| {
        !lists.muted.contains_key(&room)
    })
    .await?;

    // A room following the default follows it again, with no rule of its
    // own.
    let default = &a.session.room(&follows)?;
    assert_eq!(default.own_notify_for_test().await, (None, None));
    default
        .mute_until_for_test(SystemTime::now() + secs(3))
        .await?;
    assert_eq!(
        default.own_notify_for_test().await.0,
        Some(NotifyMode::Mute)
    );
    eventually("following the default again", || async move {
        default.own_notify_for_test().await == (None, None)
    })
    .await?;

    // Due while no timer ran: a new session ends it after its first sync.
    a.session.stop_timers();
    b.session.stop_timers();
    handle
        .mute_until_for_test(SystemTime::now() + secs(1))
        .await?;
    tokio::time::sleep(secs(3)).await;
    assert_eq!(handle.own_notify_for_test().await.0, Some(NotifyMode::Mute));
    let c = login(&name).await?;
    let c_list = c.session.room_list().await?;
    wait_for("rooms synced on c", c_list.updates(), |state| {
        state.rooms.iter().any(|r| r.id == room)
    })
    .await?;
    c.session.start_timers();
    let c_handle = &c.session.room(&room)?;
    eventually("unmuted by the new session", || async move {
        c_handle.own_notify_for_test().await == (Some(NotifyMode::Mentions), None)
    })
    .await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn a_pause_holds_back_notifications() -> Result<()> {
    let (name, a) = new_user("quiet").await?;
    let b = login(&name).await?;
    let (_, bob) = new_user("quiet-bob").await?;
    let alice_id = a.session.user_id();
    let room = bob
        .session
        .create_room(NewRoom {
            name: Some("quiet".into()),
            invite: vec![alice_id.clone()],
            ..Default::default()
        })
        .await?;
    join_synced(&a, &room, "quiet").await?;
    a.session.room(&room)?.set_notify(NotifyMode::All).await?;
    let joined = |state: &mtrx_core::RoomListState| {
        (state.rooms.iter()).any(|r| r.id == room && r.membership == Membership::Joined)
    };
    wait_for(
        "joined on b",
        b.session.room_list().await?.updates(),
        joined,
    )
    .await?;
    let timeline = bob.session.timeline(&room).await?;
    wait_for("alice joined", timeline.updates(), |entries| {
        entries
            .iter()
            .any(|e| matches!(e, TimelineEntry::Event(ev) if ev.sender.id == alice_id))
    })
    .await?;
    // A third device, which stops syncing once paused.
    let c = login(&name).await?;
    let quiet_on = |device: &Device, on: bool| {
        let updates = device.session.quiet_updates().updates();
        wait_for("the pause", updates, move |q| {
            (q.status != QuietStatus::On) == on
        })
    };

    // Paused on A: B holds back Bob's message, and a mention once mentions
    // get through.
    a.session
        .pause_notifications(PauseFor::UntilResumed)
        .await?;
    assert_ne!(a.session.quiet().status, QuietStatus::On, "shown at once");
    quiet_on(&b, true).await?;
    quiet_on(&c, true).await?;
    c.session.stop_sync().await;
    let mut notifications = std::pin::pin!(b.session.notifications());
    let held = send_text(&timeline, "while paused").await?;
    a.session.set_mentions_through(true).await?;
    wait_for(
        "mentions through on b",
        b.session.quiet_updates().updates(),
        |q| q.quiet.mentions_through,
    )
    .await?;
    send_text(&timeline, &format!("over to you {alice_id}")).await?;
    let first = wait_for("the mention", &mut notifications, |_| true).await?;
    assert!(first.body.starts_with("over to you"), "{}", first.body);
    assert!(first.highlight);

    // The push path: nothing while paused, from the store.
    let fetched = timeout(
        "b's fetch",
        Notification::fetch(b.session.profile(), &room, &held),
    )
    .await??;
    assert_eq!(fetched, None);

    // Resumed: messages notify again, pushed ones too.
    a.session.resume_notifications().await?;
    quiet_on(&b, false).await?;
    let fetched = timeout(
        "b's fetch",
        Notification::fetch(b.session.profile(), &room, &held),
    )
    .await??;
    assert!(fetched.is_some_and(|n| n.body == "while paused"));
    // C didn't sync the resume: its fetch asks the server, and its store
    // catches up.
    let c_profile = c.session.profile();
    let fetched = timeout("c's fetch", Notification::fetch(c_profile, &room, &held)).await??;
    assert!(fetched.is_some_and(|n| n.body == "while paused"));
    let stored = Notification::stored_quiet_for_test(c_profile, &room);
    let stored = timeout("c's store", stored).await??;
    assert_eq!(stored.status(SystemTime::now()), QuietStatus::On);
    send_text(&timeline, "after the pause").await?;
    let next = wait_for("a message", &mut notifications, |_| true).await?;
    assert_eq!(next.body, "after the pause", "not the one held back");

    // Paused again on A: C, still not syncing and its store saying on,
    // holds back a push all the same.
    a.session.pause_notifications(PauseFor::Hour).await?;
    let again = send_text(&timeline, "paused again").await?;
    let fetched = timeout("c's fetch", Notification::fetch(c_profile, &room, &again)).await??;
    assert_eq!(fetched, None);
    let stored = Notification::stored_quiet_for_test(c_profile, &room);
    let stored = timeout("c's store", stored).await??;
    assert!(matches!(
        stored.status(SystemTime::now()),
        QuietStatus::Paused { until: Some(_) }
    ));
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs local Synapse (testserver/run.sh)"]
async fn blocking_and_reporting() -> Result<()> {
    let (name, a) = new_user("block").await?;
    let b = login(&name).await?;
    let (_, bob) = new_user("block-bob").await?;
    let (alice_id, bob_id) = (a.session.user_id(), bob.session.user_id());
    let room = bob
        .session
        .create_room(NewRoom {
            name: Some("block".into()),
            invite: vec![alice_id.clone()],
            ..Default::default()
        })
        .await?;
    let invited = |state: &mtrx_core::RoomListState| {
        (state.rooms.iter()).any(|r| r.id == room && r.membership == Membership::Invited)
    };
    wait_for(
        "the invite",
        a.session.room_list().await?.updates(),
        invited,
    )
    .await?;
    // The SDK says "invited" just before it has stored the invite's members.
    let invite = a.session.room(&room)?;
    let inviter = timeout("the inviter", async {
        loop {
            if let Some(user) = invite.inviter().await {
                return user;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await?;
    assert_eq!(inviter.id, bob_id);
    join_synced(&a, &room, "block").await?;
    assert_eq!(a.session.room(&room)?.inviter().await, None);

    let theirs = bob.session.timeline(&room).await?;
    let sent = send_text(&theirs, "buy now").await?;
    let timeline = a.session.timeline(&room).await?;
    let shown = |entries: &Vec<TimelineEntry>| has_message(entries, "buy now");
    wait_for("Bob's message", timeline.updates(), shown).await?;
    wait_for("Report offered", timeline.rows().updates(), |rows| {
        actions(rows, &sent).contains(&MessageAction::Report)
    })
    .await?;
    a.session
        .report_message(room.clone(), sent.clone(), "Spam")
        .await?;
    a.session.report_user(bob_id.clone(), "Spam").await?;

    // Blocked on A: shown at once, on B too, and Bob's message goes.
    assert!(a.session.ignore_user(&alice_id).await.is_err());
    a.session.ignore_user(&bob_id).await?;
    assert!(a.session.ignored_users().0.contains(&bob_id));
    wait_for(
        "blocked on b",
        b.session.ignored_users_updates().updates(),
        |ignored| ignored.0.contains(&bob_id),
    )
    .await?;
    wait_for("Bob's message gone", timeline.updates(), |e| !shown(e)).await?;

    a.session.unignore_user(&bob_id).await?;
    wait_for(
        "unblocked on b",
        b.session.ignored_users_updates().updates(),
        |ignored| ignored.0.is_empty(),
    )
    .await?;
    Ok(())
}
