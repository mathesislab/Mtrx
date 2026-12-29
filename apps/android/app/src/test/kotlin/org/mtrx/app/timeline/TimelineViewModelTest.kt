package org.mtrx.app.timeline

import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import java.io.File
import java.io.IOException
import java.time.Duration
import java.time.LocalDateTime
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.mtrx.app.testAudio
import org.mtrx.app.FakeSession
import org.mtrx.app.FakeTimeline
import org.mtrx.app.messageEvent
import org.mtrx.app.textEvent
import org.mtrx.app.user
import uniffi.mtrx.Download
import uniffi.mtrx.DownloadState
import uniffi.mtrx.Draft
import uniffi.mtrx.FileToSend
import uniffi.mtrx.Media
import uniffi.mtrx.MediaKind
import uniffi.mtrx.MediaQuality
import uniffi.mtrx.Message
import uniffi.mtrx.MessageKind
import uniffi.mtrx.MtrxException
import uniffi.mtrx.QuoteState
import uniffi.mtrx.ReplyQuote
import uniffi.mtrx.RowContent
import uniffi.mtrx.TimelineRow
import uniffi.mtrx.Upload
import uniffi.mtrx.User
import uniffi.mtrx.VideoPlan

@OptIn(ExperimentalCoroutinesApi::class)
class TimelineViewModelTest {
    private val timeline = FakeTimeline()
    private val session = FakeSession().apply { roomTimeline = timeline }

    @Before
    fun mainDispatcher() {
        Dispatchers.setMain(UnconfinedTestDispatcher())
    }

    @After
    fun resetMainDispatcher() {
        Dispatchers.resetMain()
    }

    private var reads = 0

    private val room = "!room:example.org"

    /** This phone's "Photos and videos". */
    private val quality = MutableStateFlow(MediaQuality.REDUCED)

    private fun viewModel() = TimelineViewModel(room, session, quality, onRead = { reads++ }, audio = session.testAudio())

    /** [roomId]'s model in [store]: clearing it leaves the room. */
    private fun open(roomId: String, store: ViewModelStore = ViewModelStore()): TimelineViewModel {
        val factory = viewModelFactory { initializer { TimelineViewModel(roomId, session, quality, onRead = {}, audio = session.testAudio()) } }
        return ViewModelProvider(store, factory)[TimelineViewModel::class.java]
    }

    @Test
    fun personInfoOpensOnceAndCloses() = runTest {
        session.profile = User(userId = "@bob:x", name = "Bob", avatarUrl = null, displayName = "Bob")
        val viewModel = viewModel()
        viewModel.showPersonInfo(PersonCard("@bob:x", "Bob", null))
        val model = viewModel.personInfo.value!!
        assertEquals("@bob:x", model.userId)
        assertEquals("Bob", model.profile.value?.name)
        // Tapped again while open: the same sheet.
        viewModel.showPersonInfo(PersonCard("@bob:x", "Bob", null))
        assertTrue(viewModel.personInfo.value === model)
        viewModel.closePersonInfo()
        assertNull(viewModel.personInfo.value)
    }

    @Test
    fun aFileDownloadsThenGoesToTheScreenAndAFailedOneGoesAgain() = runTest {
        val viewModel = viewModel()
        val requests = mutableListOf<FileRequest>()
        backgroundScope.launch(Dispatchers.Main) { viewModel.files.collect { requests += it } }
        val media = Media(
            kind = MediaKind.FILE, filename = "melt.pdf", size = 2000u, mimetype = "application/pdf",
            width = null, height = null, source = "source",
        )
        session.downloaded[1u] = "/cache/melt.pdf"
        viewModel.file(media, "\$1", FileUse.OPEN)
        assertEquals(listOf("download source"), session.downloadCalls)
        assertEquals(listOf(FileRequest("/cache/melt.pdf", media, FileUse.OPEN)), requests)

        // The newest download of each file, by its source.
        val failed = Download(
            id = 1u, fileName = "melt.pdf", kind = MediaKind.FILE, size = 2000u, source = "source",
            roomId = room, roomName = "Ice", eventId = "\$1", state = DownloadState.Failed("The file is damaged"),
            fraction = null, status = "Failed: The file is damaged",
        )
        val older = failed.copy(id = 0u, state = DownloadState.Cancelled)
        session.downloadsListener!!.onUpdate(listOf(failed, older))
        assertEquals(mapOf("source" to failed), viewModel.downloads.value)
        // Shared again: retried, not started anew; not passed on until done.
        session.downloaded.clear()
        viewModel.file(media, "\$1", FileUse.SHARE)
        assertEquals(listOf("download source", "retry 1"), session.downloadCalls)
        assertEquals(1, requests.size)
        viewModel.cancelDownload(1u)
        assertEquals("cancel 1", session.downloadCalls.last())
    }

    @Test
    fun updatesBecomeRows() = runTest {
        val viewModel = viewModel()
        timeline.listener!!.onUpdate(listOf(textEvent("1", "@alice:example.org", "hi")))
        assertEquals(listOf("1"), viewModel.rows.value.map { it.id })
    }

    @Test
    fun sendsTheDraftAndKeepsItOnFailure() = runTest {
        val viewModel = viewModel()
        assertFalse(viewModel.send())
        viewModel.onDraft("hello")
        assertTrue(viewModel.send())
        assertEquals(listOf("hello"), timeline.sent)
        assertEquals("", viewModel.draft.value)

        timeline.sendError = MtrxException.Other("offline")
        viewModel.onDraft("again")
        viewModel.send()
        assertEquals("again", viewModel.draft.value)
        assertEquals("offline", viewModel.error.value)
        // Kept again, as the send cleared it.
        assertEquals(Draft("again", null), session.drafts[room])
    }

    /** A copy in a temporary folder, as [prepareToSend] makes one. */
    private fun copy(name: String): FileToSend {
        val file = File.createTempFile("outgoing", ".${name.substringAfterLast('.')}")
        file.writeText("Ice core notes")
        return FileToSend(file.path, name)
    }

    @Test
    fun picksFilesAndSendsThemAloneOrWithTheTextThenTheirCopiesGo() = runTest {
        val viewModel = viewModel()
        val notes = copy("notes.txt")
        // Being prepared: a card, but nothing to send yet.
        val made = CompletableDeferred<FileToSend>()
        viewModel.attach { made.await() }
        assertEquals(listOf(null), viewModel.picked.value.map { it.file })
        assertFalse(viewModel.send())
        made.complete(notes)
        assertEquals(listOf(notes), viewModel.picked.value.map { it.file })

        assertTrue(viewModel.send())
        assertEquals(listOf(""), timeline.sent)
        assertEquals(listOf(listOf("notes.txt")), timeline.files)
        assertEquals(emptyList<PickedFile>(), viewModel.picked.value)
        assertFalse(File(notes.path).exists())

        // With text, as a reply: the text answers, the files follow it.
        show(textEvent("1", alice, "shall we?"))
        viewModel.startReply("1")
        viewModel.attach { copy("a.pdf") }
        viewModel.attach { copy("b.pdf") }
        viewModel.onDraft("here")
        assertTrue(viewModel.send())
        assertEquals(listOf("1" to "here"), timeline.replies)
        assertEquals(listOf("a.pdf", "b.pdf"), timeline.files.last())
    }

    @Test
    fun aFileTakenAwayIsNotSentAndFilesComeBackWhenSendingFails() = runTest {
        val viewModel = viewModel()
        viewModel.attach { copy("a.pdf") }
        viewModel.attach { copy("b.pdf") }
        val (a, b) = viewModel.picked.value
        viewModel.detach(a.id)
        assertEquals(listOf(b), viewModel.picked.value)
        assertFalse(File(a.file!!.path).exists())

        timeline.sendError = MtrxException.Other("a.pdf is too large")
        viewModel.send()
        assertEquals("a.pdf is too large", viewModel.error.value)
        assertEquals(listOf("b.pdf"), viewModel.picked.value.map { it.file?.filename })
        assertTrue(File(b.file!!.path).exists())

        // One that cannot be read says so, and goes.
        viewModel.attach { throw IOException("gone") }
        assertEquals(1, viewModel.picked.value.size)
        assertEquals("The file could not be added: gone", viewModel.error.value)
    }

    @Test
    fun anEditSendsNoFiles() = runTest {
        val viewModel = viewModel()
        show(ours)
        viewModel.attach { copy("a.pdf") }
        viewModel.startEdit("mine")
        viewModel.onDraft("mine, edited")
        assertTrue(viewModel.send())
        assertEquals(listOf("mine" to "mine, edited"), timeline.edits)
        assertEquals(emptyList<List<String>>(), timeline.files)
        assertEquals(1, viewModel.picked.value.size)
    }

    @Test
    fun picksAndSendsAsThisPhonesSettingSaysThen() = runTest {
        val viewModel = viewModel()
        val preparations = mutableListOf<Preparation>()
        viewModel.attach { preparation ->
            preparations += preparation
            copy("a.jpg")
        }
        viewModel.onDraft("reduced")
        assertTrue(viewModel.send())
        quality.value = MediaQuality.ORIGINAL
        viewModel.attach { preparation ->
            preparations += preparation
            copy("b.jpg")
        }
        viewModel.onDraft("as taken")
        assertTrue(viewModel.send())
        assertEquals(listOf(MediaQuality.REDUCED, MediaQuality.ORIGINAL), preparations.map { it.quality })
        assertEquals(listOf(MediaQuality.REDUCED, MediaQuality.ORIGINAL), timeline.qualities)
    }

    @Test
    fun aVideosConversionShowsOnItsCardAndOneTooLongSaysWhy() = runTest {
        val viewModel = viewModel()
        val made = CompletableDeferred<FileToSend>()
        viewModel.attach { preparation ->
            preparation.progress(0.4f)
            made.await()
        }
        assertEquals("Preparing… 40%", preparing(viewModel.picked.value.single().progress))
        made.complete(copy("clip.mp4"))
        assertEquals("clip.mp4", viewModel.picked.value.single().file?.filename)
        assertEquals("Preparing…", preparing(null))

        val tooLong = "Too long to send: the server takes at most 50.0 MB (about 10 minutes)"
        viewModel.attach { throw MtrxException.Other(tooLong) }
        assertEquals(1, viewModel.picked.value.size)
        assertEquals(tooLong, viewModel.error.value)
    }

    @Test
    fun aVideosPlanIsAskedForWithItsNumbersWhichGoToTheEncoders() = runTest {
        val plan = VideoPlan(1280u, 720u, 30f, 1_935_360u, 128_000u)
        session.plan = plan
        assertEquals(plan, planVideo(VideoSource(3840, 2160, 60f, 12_500, 80_000_000), session))
        assertEquals(listOf(listOf<Any>(3840u, 2160u, 60f, 12_500uL, 80_000_000uL)), session.planned)
        assertEquals(1_935_360, videoEncoderSettings(plan).bitrate)
        assertEquals(128_000, audioEncoderSettings(plan).bitrate)
    }

    @Test
    fun uploadsAreFollowedByRow() = runTest {
        val viewModel = viewModel()
        timeline.uploadsListener!!.onUpdate(listOf(Upload("f", 0.25f)))
        assertEquals(mapOf("f" to 0.25f), viewModel.uploads.value)
        timeline.uploadsListener!!.onUpdate(emptyList())
        assertEquals(emptyMap<String, Float>(), viewModel.uploads.value)
    }

    @Test
    fun photosAndVideosAreNamedFromTheDate() {
        val at = LocalDateTime.of(2026, 11, 18, 14, 3)
        assertEquals("Photo 2026-11-18 14.03.jpg", datedName(video = false, at, "JPEG"))
        assertEquals("Video 2026-11-18 14.03.mp4", datedName(video = true, at, ""))
    }

    @Test
    fun sendsDisappearingAsTheRoomsModeUntilOneIsChosen() = runTest {
        session.disappearingModes[room] = Duration.ofMinutes(5)
        val viewModel = viewModel()
        assertEquals(Duration.ofMinutes(5), viewModel.disappearAfterRead.value)
        // Changed on another device: followed.
        session.pushDisappearingMode(room, Duration.ofHours(1))
        assertEquals(Duration.ofHours(1), viewModel.disappearAfterRead.value)
        show(textEvent("1", alice, "shall we?"))
        viewModel.onDraft("hello")
        viewModel.send()
        viewModel.startReply("1")
        viewModel.onDraft("yes")
        viewModel.send()
        assertEquals(listOf("hello"), timeline.sent)
        assertEquals(listOf("1" to "yes"), timeline.replies)
        assertEquals(listOf(Duration.ofHours(1), Duration.ofHours(1)), timeline.disappearing)

        // Chosen here: it holds, whatever the room's mode becomes.
        viewModel.chooseDisappear(null)
        session.pushDisappearingMode(room, Duration.ofMinutes(1))
        assertNull(viewModel.disappearAfterRead.value)
        viewModel.onDraft("plain")
        viewModel.send()
        assertEquals(listOf(Duration.ofHours(1), Duration.ofHours(1), null), timeline.disappearing)
    }

    @Test
    fun aChoiceHoldsUntilTheRoomIsLeft() = runTest {
        session.disappearingModes[room] = Duration.ofMinutes(5)
        val store = ViewModelStore()
        open(room, store).chooseDisappear(Duration.ofDays(1))
        store.clear()
        // Its subscription ended with it; opened again, the room's mode.
        assertTrue(session.modeSubscriptions.single().third.cancelled)
        assertEquals(Duration.ofMinutes(5), open(room).disappearAfterRead.value)
    }

    @Test
    fun loadsOlderEventsUntilTheStart() = runTest {
        val viewModel = viewModel()
        viewModel.onNearTop(true)
        // The fake reaches the start with the first page.
        viewModel.onNearTop(true)
        assertEquals(1, timeline.pages)
    }

    @Test
    fun marksTheNewestMessageReadOnce() = runTest {
        val viewModel = viewModel()
        timeline.listener!!.onUpdate(listOf(textEvent("1", "@alice:example.org", "hi")))
        viewModel.markRead()
        viewModel.markRead()
        assertEquals(1, timeline.markedRead)
        // The room's notifications go once it is read.
        assertEquals(1, reads)
    }

    @Test
    fun aFailedMarkReadKeepsTheNotifications() = runTest {
        val viewModel = viewModel()
        timeline.markReadError = MtrxException.Other("offline")
        timeline.listener!!.onUpdate(listOf(textEvent("1", "@alice:example.org", "hi")))
        viewModel.markRead()
        assertEquals(0, reads)
    }

    private val alice = "@alice:example.org"
    private val me = "@me:example.org"

    /** Our message "**bold**", shown as "bold". */
    private val ours = messageEvent(
        "mine",
        me,
        Message(kind = MessageKind.TEXT, body = "bold", edited = false, media = null, rawBody = "**bold**"),
        own = true,
        editable = true,
    )

    private fun show(vararg rows: TimelineRow) = timeline.listener!!.onUpdate(rows.toList())

    @Test
    fun repliesFromTheComposer() = runTest {
        val viewModel = viewModel()
        show(textEvent("1", alice, "shall we?\nat noon"))
        viewModel.startReply("1")
        assertEquals(Composing.Replying("1", "alice", "shall we?", "\$1"), viewModel.composing.value)
        viewModel.onDraft("yes")
        assertTrue(viewModel.send())
        assertEquals(listOf("1" to "yes"), timeline.replies)
        assertEquals(emptyList<String>(), timeline.sent)
        assertNull(viewModel.composing.value)
        assertEquals("", viewModel.draft.value)

        // A refused reply comes back to the composer.
        timeline.sendError = MtrxException.Other("refused")
        viewModel.startReply("1")
        viewModel.onDraft("again")
        viewModel.send()
        assertEquals("refused", viewModel.error.value)
        assertEquals(Composing.Replying("1", "alice", "shall we?", "\$1"), viewModel.composing.value)
        assertEquals("again", viewModel.draft.value)

        viewModel.cancelComposing()
        assertNull(viewModel.composing.value)
        assertEquals("again", viewModel.draft.value)
    }

    @Test
    fun aMessageNotSentYetCannotBeAnswered() = runTest {
        val viewModel = viewModel()
        show(messageEvent("unsent", "@me:example.org", Message(kind = MessageKind.TEXT, body = "soon", edited = false, media = null), own = true, eventId = null))
        viewModel.startReply("unsent")
        assertNull(viewModel.composing.value)
    }

    @Test
    fun editsStartFromTheTextWeWroteAndGiveTheDraftBack() = runTest {
        val viewModel = viewModel()
        show(textEvent("1", alice, "hi"), ours)
        viewModel.onDraft("unsent")
        viewModel.startEdit("mine")
        assertEquals(Composing.Editing("mine", "**bold**", "unsent"), viewModel.composing.value)
        assertEquals("**bold**", viewModel.draft.value)

        // Cancelling gives back the draft.
        viewModel.cancelComposing()
        assertNull(viewModel.composing.value)
        assertEquals("unsent", viewModel.draft.value)

        // One of replying and editing at a time.
        viewModel.startEdit("mine")
        viewModel.startReply("1")
        assertEquals("unsent", viewModel.draft.value)
        assertTrue(viewModel.composing.value is Composing.Replying)
        viewModel.startEdit("mine")
        assertEquals("**bold**", viewModel.draft.value)
        assertEquals(Composing.Editing("mine", "**bold**", "unsent"), viewModel.composing.value)

        viewModel.onDraft("**bolder**")
        assertTrue(viewModel.send())
        assertEquals(listOf("mine" to "**bolder**"), timeline.edits)
        assertNull(viewModel.composing.value)
        assertEquals("unsent", viewModel.draft.value)

        // Unchanged: nothing to send.
        viewModel.startEdit("mine")
        assertTrue(viewModel.send())
        assertEquals(1, timeline.edits.size)
    }

    @Test
    fun actionsTakeTheRowId() = runTest {
        val viewModel = viewModel()
        show(ours)
        viewModel.react("mine", "👍")
        viewModel.delete("mine")
        viewModel.retry("mine")
        viewModel.unsend("mine")
        assertEquals(listOf("mine" to "👍"), timeline.reactions)
        assertEquals(listOf("mine"), timeline.deleted)
        assertEquals(listOf("mine"), timeline.retried)
        assertEquals(listOf("mine"), timeline.unsent)

        // A row gone meanwhile.
        timeline.actionError = MtrxException.InvalidInput("no message `mine` in the timeline")
        viewModel.react("mine", "👍")
        assertEquals(TimelineViewModel.GONE, viewModel.error.value)
    }

    @Test
    fun typingGoesBothWays() = runTest {
        val viewModel = viewModel()
        assertEquals(emptyList<String>(), viewModel.typing.value)
        timeline.typingListener!!.onUpdate(listOf("Anna", "Ben"))
        assertEquals(listOf("Anna", "Ben"), viewModel.typing.value)

        viewModel.onDraft("h")
        viewModel.onDraft("hi")
        viewModel.onDraft("")
        viewModel.onDraft("")
        assertEquals(listOf(true, true, false), timeline.typing)
        viewModel.onDraft("hello")
        viewModel.send()
        assertEquals(listOf(true, true, false, true, false), timeline.typing)
    }

    @Test
    fun leavingTheRoomStopsTypingButNotSending() = runTest {
        val store = ViewModelStore()
        val factory = viewModelFactory { initializer { TimelineViewModel("!room:example.org", session, quality, onRead = {}, audio = session.testAudio()) } }
        val viewModel = ViewModelProvider(store, factory)[TimelineViewModel::class.java]
        val gate = CompletableDeferred<Unit>()
        timeline.gate = gate
        viewModel.onDraft("hello")
        viewModel.onDraft("hello!")
        // Not sent: typing goes on.
        viewModel.onDraft("bye")
        viewModel.send()

        viewModel.onDraft("unsent")
        store.clear()
        assertEquals(Draft("unsent", null), session.drafts[room])
        assertTrue(timeline.typingSubscription.cancelled)
        assertEquals(false, timeline.typing.last())

        gate.complete(Unit)
        assertEquals(listOf("bye"), timeline.sent)
        assertTrue(timeline.closed)
    }

    private val original = textEvent("0", alice, "the original")

    private val reply = messageEvent(
        "1",
        alice,
        Message(
            kind = MessageKind.TEXT,
            body = "the reply",
            edited = false,
            media = null,
            replyTo = ReplyQuote("\$0", QuoteState.LOADED, user(alice), MessageKind.TEXT, "the original"),
        ),
    )

    private val start = TimelineRow("start", RowContent.Start)

    @Test
    fun goesToAnOriginalLoadedAlready() = runTest {
        val viewModel = viewModel()
        show(original, reply)
        viewModel.goToOriginal("\$0")
        assertEquals(emptyList<String>(), timeline.seeks)
        assertEquals("0", viewModel.highlighted.value)
        assertFalse(viewModel.seeking.value)
        // Marked for two seconds.
        advanceTimeBy(TimelineViewModel.HIGHLIGHT_MILLIS + 1)
        assertNull(viewModel.highlighted.value)
    }

    @Test
    fun theLibraryLoadsOlderEventsUntilTheOriginalIsThere() = runTest {
        val viewModel = viewModel()
        show(reply)
        timeline.found["\$0"] = "0"
        timeline.onSeek = { show(original, reply) }
        viewModel.goToOriginal("\$0")
        assertEquals(listOf("\$0"), timeline.seeks)
        assertEquals("0", viewModel.highlighted.value)
        assertFalse(viewModel.seeking.value)
        assertNull(viewModel.error.value)
    }

    @Test
    fun goesToTheOriginalFoundOnceTheRowsHaveIt() = runTest {
        val viewModel = viewModel()
        show(reply)
        timeline.found["\$0"] = "0"
        viewModel.goToOriginal("\$0")
        assertFalse(viewModel.seeking.value)
        assertNull(viewModel.highlighted.value)
        show(start, original, reply)
        assertEquals("0", viewModel.highlighted.value)
    }

    @Test
    fun saysWhenTheOriginalIsNotFound() = runTest {
        val viewModel = viewModel()
        show(start, reply)
        viewModel.goToOriginal("\$0")
        assertEquals("The original message was not found in the room's history", viewModel.error.value)
        assertNull(viewModel.highlighted.value)
        assertFalse(viewModel.seeking.value)
    }

    @Test
    fun theDraftStaysWithItsRoom() = runTest {
        val inA = ViewModelStore()
        open("!a:x", inA).onDraft("for A")
        inA.clear()
        assertEquals(Draft("for A", null), session.drafts["!a:x"])
        val inB = ViewModelStore()
        val b = open("!b:x", inB)
        assertEquals("", b.draft.value)
        b.onDraft("for B")
        inB.clear()
        assertEquals("for A", open("!a:x").draft.value)
        assertEquals("for B", open("!b:x").draft.value)
    }

    @Test
    fun eachChangeGoesToTheKeeperAndSendingClearsIt() = runTest {
        val viewModel = viewModel()
        viewModel.onDraft("h")
        viewModel.onDraft("hi")
        assertEquals(listOf("h", "hi"), session.keepers[room]!!.changes.map { it.text })
        // The app stops: saved at once.
        viewModel.keepDraft()
        assertEquals(listOf(room to Draft("hi", null)), session.draftSaves)

        viewModel.send()
        assertEquals(room to Draft("", null), session.draftSaves.last())
        assertNull(session.drafts[room])
    }

    @Test
    fun aReplyIsKeptWithTheMessageItAnswers() = runTest {
        val viewModel = viewModel()
        show(textEvent("1", alice, "shall we?"))
        viewModel.startReply("1")
        viewModel.onDraft("yes")
        viewModel.keepDraft()
        assertEquals(Draft("yes", "\$1"), session.drafts[room])
        viewModel.cancelComposing()
        viewModel.keepDraft()
        assertEquals(Draft("yes", null), session.drafts[room])
    }

    @Test
    fun aMessageTakenBackIsInAnEmptyComposerWithItsReply() = runTest {
        val viewModel = viewModel()
        show(textEvent("1", alice, "shall we?"))
        timeline.found["\$1"] = "1"
        timeline.unsentDraft = Draft("**yes**", "\$1")
        viewModel.unsend("u")
        assertEquals(listOf("u"), timeline.unsent)
        assertEquals("**yes**", viewModel.draft.value)
        assertEquals(Composing.Replying("1", "alice", "shall we?", "\$1"), viewModel.composing.value)
    }

    @Test
    fun aMessageTakenBackFollowsWhatIsWritten() = runTest {
        val viewModel = viewModel()
        show(textEvent("1", alice, "shall we?"))
        timeline.found["\$1"] = "1"
        viewModel.onDraft("half written \n")
        timeline.unsentDraft = Draft("yes", "\$1")
        viewModel.unsend("u")
        assertEquals("half written\n\nyes", viewModel.draft.value)
        assertNull(viewModel.composing.value)
        // A file: nothing comes back.
        timeline.unsentDraft = null
        viewModel.unsend("f")
        assertEquals("half written\n\nyes", viewModel.draft.value)
    }

    @Test
    fun aDraftComesBackAsAReplyOnceItsMessageIsThere() = runTest {
        session.drafts[room] = Draft("yes", "\$1")
        // The library finds it before the rows have it.
        timeline.found["\$1"] = "1"
        val viewModel = viewModel()
        assertEquals("yes", viewModel.draft.value)
        assertNull(viewModel.composing.value)
        show(textEvent("1", alice, "shall we?"))
        assertEquals(Composing.Replying("1", "alice", "shall we?", "\$1"), viewModel.composing.value)
        viewModel.send()
        assertEquals(listOf("1" to "yes"), timeline.replies)
        assertNull(session.drafts[room])
    }

    @Test
    fun withoutTheMessageItAnswersTheDraftComesBackAsText() = runTest {
        session.drafts[room] = Draft("yes", "\$gone")
        val viewModel = viewModel()
        show(textEvent("1", alice, "shall we?"))
        assertEquals("yes", viewModel.draft.value)
        assertNull(viewModel.composing.value)
        viewModel.send()
        assertEquals(listOf("yes"), timeline.sent)
    }

    @Test
    fun leavingDuringAnEditKeepsTheDraftFromBefore() = runTest {
        val store = ViewModelStore()
        val viewModel = open(room, store)
        show(ours)
        viewModel.onDraft("half")
        viewModel.startEdit("mine")
        viewModel.onDraft("mine, edited")
        viewModel.keepDraft()
        assertEquals(Draft("half", null), session.drafts[room])
        store.clear()
        assertEquals(Draft("half", null), session.drafts[room])
        val again = open(room)
        assertEquals("half", again.draft.value)
        assertNull(again.composing.value)
    }

    @Test
    fun aMessageIsPinned() = runTest {
        val viewModel = TimelineViewModel("!a:x", session, quality, onRead = {}, audio = session.testAudio())
        viewModel.setPinned("\$1", true)
        viewModel.setPinned("\$1", false)
        assertEquals(listOf("pin \$1", "unpin \$1"), session.roomCalls)
    }

    @Test
    fun aMessageIsReported() = runTest {
        val viewModel = TimelineViewModel("!a:x", session, quality, onRead = {}, audio = session.testAudio())
        viewModel.report("\$1", "Spam")
        assertEquals(listOf("report !a:x \$1: Spam"), session.roomCalls)
    }
}
