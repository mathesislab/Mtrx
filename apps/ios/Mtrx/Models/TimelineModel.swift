import Combine
import Foundation
import MtrxFFI

/// A room's timeline while it is shown: its rows, loading older messages,
/// sending (with photos, videos and files; to disappear, if so chosen) and
/// its uploads, replying, editing and acting on messages, who types, and
/// marking it read.
@MainActor
final class TimelineModel: ObservableObject {
    /// Older messages loaded per request.
    static let page: UInt16 = 40
    /// How long a message gone to stays marked.
    static let highlightTime: UInt64 = 2_000_000_000
    /// Scrolled up less than this (points), the timeline counts as at the
    /// bottom.
    static let bottomTolerance: CGFloat = 40

    let roomId: String
    /// The other person of a direct chat (not the Notes to self), whose
    /// picture and name the header shows, opening their info sheet.
    let person: User?
    @Published private(set) var rows: [TimelineRow] = []
    /// Not opened yet.
    @Published private(set) var opening = true
    /// Back-pagination reached the room's beginning.
    @Published private(set) var reachedStart = false
    @Published private(set) var loadingOlder = false
    /// The composer's text; kept for the room on this device, with the
    /// message it answers (`DraftKeeper`).
    @Published var draft = "" {
        didSet {
            if draft != oldValue {
                setTyping(!draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                drafts.changed(draft: keptDraft)
            }
        }
    }
    /// What sending the draft does instead of sending a new message.
    @Published private(set) var compose: Compose? {
        didSet { drafts.changed(draft: keptDraft) }
    }
    /// Photos, videos and files picked to send with the next message (not
    /// an edit), in the order picked: each a copy in the cache once
    /// prepared (`Outgoing`).
    @Published private(set) var picked: [PickedFile] = []
    /// The files uploading for messages sent here, for their bubbles.
    let uploads = UploadsModel()
    /// What is sent from now on (replies too, not edits) disappears this
    /// long after everyone has read it; nil: it doesn't. The room's mode
    /// until one is chosen in the composer, which holds while the room is
    /// open.
    @Published private(set) var disappearAfterRead: TimeInterval?
    /// The names of the others typing.
    @Published private(set) var typing: [String] = []
    /// Looking for a quoted message in older events.
    @Published private(set) var seeking = false
    /// The row gone to, marked for a moment.
    @Published private(set) var highlighted: String?
    /// The row to scroll to: a new value for each request.
    @Published private(set) var scrollTarget: ScrollTarget?
    /// The newest message is in view; else a button leads back to it.
    @Published private(set) var atBottom = true
    /// The timeline moves under the user's finger, or still from its swipe.
    private var scrollingByHand = false
    /// The other person's info sheet, while open (direct chats).
    @Published var personInfo: PersonInfoModel?
    @Published var error: String?

    private let session: Session
    private let room: RoomSummary
    /// This device's: how photos and videos are sent (`MediaSetting`).
    private let defaults: UserDefaults
    private var timeline: Timeline?
    /// Its rows' subscription, loads and requests.
    private let work = Work()
    /// Who types, while the room is on screen.
    private let typingWork = Work()
    private var watchingTyping = false
    /// The top of the list (the oldest row) is on screen.
    private var topVisible = false
    private var visible = false
    /// The newest item when the room was last marked read.
    private var readUpTo: String?
    /// The draft before an edit took the field; back after it.
    private var savedDraft: String?
    /// The last `setTyping` call: each waits for the one before.
    private var typingCall: Task<Void, Never>?
    /// The row of the message gone to, found in older events: scrolled to
    /// once it is among the rows.
    private var revealing: String?
    /// Keeps the draft on this device, saved once typing stops.
    private let drafts: DraftKeeper
    /// The message the draft left in the room answers (its event ID), until
    /// it is answered or another reply or edit starts.
    private var restoringReply: String?
    /// That message's row, found by the library: answered once it is
    /// among the rows.
    private var replyRow: String?
    /// How long after read was chosen in the composer: the room's mode no
    /// longer applies.
    private var choseDisappear = false
    /// The picked files being prepared, by their card.
    private var preparing: [UUID: Task<Void, Never>] = [:]

    init(session: Session, room: RoomSummary, defaults: UserDefaults = .standard) {
        self.session = session
        self.room = room
        self.defaults = defaults
        drafts = session.draftKeeper(roomId: room.id)
        roomId = room.id
        person = room.person(ours: session.userId())
    }

    /// Open the timeline, with the draft left in the room unless something
    /// was written meanwhile: its text, and the reply once its message is
    /// in the timeline. Then follow the room's disappearing mode.
    func open() async {
        guard timeline == nil else { return }
        // Before the timeline: bringing it back is not typing.
        if let left = await drafts.restore(), draft.isEmpty, compose == nil {
            restoringReply = left.replyTo
            draft = left.text
        }
        do {
            let timeline = try await session.timeline(roomId: roomId)
            self.timeline = timeline
            let feed = Feed<[TimelineRow]>()
            work.follow(timeline.subscribeRows(listener: feed), feed) { [weak self] rows in
                self?.apply(rows)
            }
            uploads.follow(timeline)
            let room = try session.room(roomId: roomId)
            let modes = Feed<TimeInterval?>()
            work.follow(room.subscribeDisappearingMode(listener: modes), modes) { [weak self] mode in
                self?.applyDisappearingMode(mode)
            }
            if let eventId = restoringReply {
                waitForReply(eventId, in: timeline)
            }
            opening = false
            watchTyping()
            if topVisible {
                await loadOlder()?.value
            }
        } catch {
            opening = false
            self.error = errorMessage(error)
        }
    }

    func apply(_ rows: [TimelineRow]) {
        self.rows = rows
        if rows.contains(where: { $0.content == .start }) {
            reachedStart = true
        }
        answerReply()
        if let row = revealing, show(row) {
            revealing = nil
        }
        markRead()
    }

    /// The timeline is on screen (or not): mark it read and show who types
    /// while it is; leaving it, we stop typing and the draft is saved.
    func setVisible(_ visible: Bool) {
        self.visible = visible
        if visible {
            watchTyping()
        } else {
            typingWork.cancelAll()
            watchingTyping = false
            typing = []
            setTyping(false)
            let drafts = self.drafts
            Task { await drafts.flush() }
        }
        markRead()
    }

    /// The oldest row is on screen (or not): load older ones while it is.
    @discardableResult
    func setTopVisible(_ visible: Bool) -> Task<Void, Never>? {
        topVisible = visible
        return visible ? loadOlder() : nil
    }

    /// Load older messages until the top of the list is off screen or the
    /// room's start is reached.
    @discardableResult
    func loadOlder() -> Task<Void, Never>? {
        guard let timeline, !loadingOlder, !reachedStart else { return nil }
        loadingOlder = true
        return work.load("older") { [weak self] in
            do {
                while self?.wantsOlder == true {
                    if try await timeline.paginateBack(events: Self.page) {
                        self?.reachedStart = true
                    }
                }
            } catch {
                self?.error = errorMessage(error)
            }
            self?.loadingOlder = false
        }
    }

    /// The top of the list is on screen, the room's start not reached.
    private var wantsOlder: Bool {
        topVisible && !reachedStart && !Task.isCancelled
    }

    /// The timeline is scrolled `distance` points up from its bottom
    /// (negative: pulled past it).
    func scrolled(distanceFromBottom distance: CGFloat) {
        setAtBottom(distance <= Self.bottomTolerance)
    }

    /// The user began to scroll the timeline, or it came to rest (from
    /// iOS 18).
    func setScrollingByHand(_ scrolling: Bool) {
        scrollingByHand = scrolling
    }

    /// A new message is scrolled to: the newest was in view, and the user
    /// is not scrolling. The start of a swipe up is still at the bottom, and
    /// must not be undone.
    var followsNewest: Bool {
        atBottom && !scrollingByHand
    }

    /// Before iOS 18 (no scroll geometry): the end of the timeline is drawn
    /// (on screen or near it), or no longer.
    func setBottomDrawn(_ drawn: Bool) {
        guard #unavailable(iOS 18) else { return }
        setAtBottom(drawn)
    }

    private func setAtBottom(_ atBottom: Bool) {
        if atBottom != self.atBottom {
            self.atBottom = atBottom
        }
    }

    /// The button to the newest message shows: scrolled up, once open.
    var showsScrollToBottom: Bool {
        !atBottom && !opening
    }

    /// A direct chat's header was tapped: the other person's info sheet,
    /// with the chat's name and picture until their profile's arrive.
    func showPersonInfo() {
        guard let person else { return }
        showPerson(userId: person.userId, name: room.name, avatarUrl: room.avatarUrl)
    }

    /// A mention was tapped: the person's info sheet, with the name it
    /// shows until their profile's arrives.
    func showPerson(userId: String, name: String, avatarUrl: String? = nil) {
        guard personInfo == nil else { return }
        let info = PersonInfoModel(session: session, userId: userId, name: name, avatarUrl: avatarUrl)
        info.load()
        personInfo = info
    }

    // MARK: Composing

    /// Send the draft: a new message with the picked files (text first,
    /// then each file), a reply, or an edit, as `compose` says. It shows in
    /// the timeline at once, and is sent in the background; the files'
    /// copies go once the library has read them.
    @discardableResult
    func send() -> Task<Void, Never>? {
        guard let timeline, canSend else { return nil }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let compose = self.compose
        let files = compose.isEdit ? [] : picked.compactMap(\.file)
        // Its message not found: sent as a new one.
        restoringReply = nil
        // After an edit, the draft from before it is back.
        endCompose()
        if !compose.isEdit {
            draft = ""
            picked = []
        }
        let drafts = self.drafts
        Task { await drafts.flush() }
        let left = draft
        let afterRead = disappearAfterRead
        let quality = MediaSetting.quality(in: defaults)
        return work.request {
            switch compose {
            case nil, .reply:
                try await timeline.send(
                    text: text, files: files, replyTo: compose?.target.itemId, disappearAfterRead: afterRead,
                    quality: quality)
                files.forEach(Outgoing.delete)
            case .edit(let target):
                try await timeline.edit(itemId: target.itemId, text: text)
            }
        } failed: { message in
            // Back as it was, unless something else was begun meanwhile.
            if self.compose == nil && self.draft == left {
                if compose.isEdit {
                    self.savedDraft = left
                }
                self.draft = text
                self.compose = compose
            }
            self.picked = files.map { PickedFile(file: $0) } + self.picked
            self.error = message
        }
    }

    /// Send can go: there is text, or there are files picked, all prepared
    /// (an edit needs its text, and sends no files).
    var canSend: Bool {
        let hasText = !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if compose.isEdit {
            return hasText
        }
        return (hasText || !picked.isEmpty) && picked.allSatisfy { $0.file != nil }
    }

    /// Prepare `items` (`Outgoing.prepare`) to wait above the field until
    /// sent, a card each in the order picked; a video being converted
    /// shows how far, one that fails says why. Returns the preparing, to
    /// wait for.
    @discardableResult
    func attach(_ items: [Picked]) -> Task<Void, Never> {
        let quality = MediaSetting.quality(in: defaults)
        let session = self.session
        let tasks = items.map { item -> Task<Void, Never> in
            let card = PickedFile()
            picked.append(card)
            let id = card.id
            // A video's conversion, reported from its queue.
            let progress = Feed<Double>()
            Task { @MainActor [weak self] in
                for await fraction in progress.stream {
                    self?.converting(id, fraction)
                }
            }
            let task = Task { [weak self] in
                defer { progress.finish() }
                do {
                    let file = try await Outgoing.prepare(item, quality: quality, session: session) {
                        progress.send($0)
                    }
                    guard let self else {
                        Outgoing.delete(file)
                        return
                    }
                    prepared(card.id, file)
                } catch {
                    self?.failedToPrepare(card.id, error)
                }
            }
            preparing[card.id] = task
            return task
        }
        return Task {
            for task in tasks {
                await task.value
            }
        }
    }

    /// Take a picked file away (its ✕): it is not sent, and its copy goes.
    func detach(_ id: UUID) {
        preparing.removeValue(forKey: id)?.cancel()
        guard let at = picked.firstIndex(where: { $0.id == id }) else { return }
        if let file = picked.remove(at: at).file {
            Outgoing.delete(file)
        }
    }

    private func converting(_ id: UUID, _ fraction: Double) {
        guard let at = picked.firstIndex(where: { $0.id == id }), picked[at].file == nil else { return }
        picked[at].progress = fraction
    }

    private func prepared(_ id: UUID, _ file: FileToSend) {
        preparing[id] = nil
        guard let at = picked.firstIndex(where: { $0.id == id }) else {
            // Taken away meanwhile.
            Outgoing.delete(file)
            return
        }
        picked[at].file = file
    }

    private func failedToPrepare(_ id: UUID, _ error: Error) {
        preparing[id] = nil
        picked.removeAll { $0.id == id }
        if let message = errorMessage(error) {
            self.error = message
        }
    }

    /// Answer row `itemId`'s message with the next one sent.
    func startReply(to itemId: String) {
        guard let row = messageRow(itemId) else { return }
        if case .edit = compose {
            endCompose()
        }
        restoringReply = nil
        compose = .reply(ComposeTarget(itemId: itemId, row: row))
    }

    /// Change row `itemId`'s message (ours): the field holds its text as we
    /// wrote it.
    func startEdit(_ itemId: String) {
        guard let row = messageRow(itemId), let message = row.message else { return }
        if case .edit = compose {} else {
            savedDraft = draft
        }
        restoringReply = nil
        compose = .edit(ComposeTarget(itemId: itemId, row: row))
        draft = message.rawBody.isEmpty ? message.body : message.rawBody
    }

    /// Stop replying or editing; after an edit, the draft from before is
    /// back.
    func cancelCompose() {
        endCompose()
    }

    private func endCompose() {
        if case .edit = compose {
            draft = savedDraft ?? ""
            savedDraft = nil
        }
        compose = nil
    }

    /// What is sent from now on disappears `afterRead` after everyone has
    /// read it (nil: it doesn't), whatever the room's mode, until the room
    /// closes.
    func chooseDisappear(_ afterRead: TimeInterval?) {
        choseDisappear = true
        disappearAfterRead = afterRead
    }

    /// The room's mode, now or changed (also on our other devices): what is
    /// sent follows it, unless chosen in the composer.
    private func applyDisappearingMode(_ afterRead: TimeInterval?) {
        if !choseDisappear {
            disappearAfterRead = afterRead
        }
    }

    // MARK: Drafts

    /// The draft as kept: during an edit, the one from before it (an edit
    /// is not a draft).
    private var keptDraft: Draft {
        switch compose {
        case .edit: return Draft(text: savedDraft ?? "", replyTo: nil)
        case .reply(let target): return Draft(text: draft, replyTo: target.eventId)
        case nil: return Draft(text: draft, replyTo: restoringReply)
        }
    }

    /// Answer the restored draft's message once the library has it (it
    /// loads nothing for it).
    private func waitForReply(_ eventId: String, in timeline: Timeline) {
        work.load("reply") { [weak self] in
            guard let row = try? await timeline.itemOf(eventId: eventId),
                let self, restoringReply == eventId
            else { return }
            replyRow = row
            answerReply()
        }
    }

    /// Reply to the restored draft's message, once its row is among the
    /// rows, unless another reply or edit started.
    private func answerReply() {
        guard let itemId = replyRow, let message = messageRow(itemId) else { return }
        replyRow = nil
        guard restoringReply != nil, compose == nil else { return }
        restoringReply = nil
        compose = .reply(ComposeTarget(itemId: itemId, row: message))
    }

    /// The app leaves the foreground: the draft is saved, in the time iOS
    /// grants, before it may end the app.
    func leftForeground() {
        let background = BackgroundTask(name: "Save the draft")
        let drafts = self.drafts
        Task {
            await drafts.flush()
            background.end()
        }
    }

    /// Tell the others whether we type (the library sends at most a notice
    /// every few seconds).
    private func setTyping(_ typing: Bool) {
        guard let timeline else { return }
        let previous = typingCall
        typingCall = Task {
            await previous?.value
            try? await timeline.setTyping(typing: typing)
        }
    }

    private func watchTyping() {
        guard visible, !watchingTyping, let timeline else { return }
        watchingTyping = true
        let feed = Feed<[String]>()
        typingWork.follow(timeline.subscribeTyping(listener: feed), feed) { [weak self] names in
            self?.typing = names
        }
    }

    /// One line saying who types, or nil if nobody does.
    static func typingLine(_ names: [String]) -> String? {
        switch names.count {
        case 0: return nil
        case 1: return "\(names[0]) is typing…"
        case 2: return "\(names[0]) and \(names[1]) are typing…"
        case 3: return "\(names[0]), \(names[1]) and \(names[2]) are typing…"
        default: return "\(names[0]), \(names[1]) and \(names.count - 2) others are typing…"
        }
    }

    // MARK: Acting on messages

    /// Add our reaction `key` to row `itemId`'s message, or remove it: the
    /// library's rows show it at once.
    @discardableResult
    func react(_ itemId: String, key: String) -> Task<Void, Never>? {
        guard let timeline else { return nil }
        return work.request({ try await timeline.react(itemId: itemId, key: key) }, failed: failed)
    }

    /// Pin row `itemId`'s message (`pin`), or unpin it.
    @discardableResult
    func setPinned(_ itemId: String, pin: Bool) -> Task<Void, Never>? {
        guard let eventId = messageRow(itemId)?.event.eventId else { return nil }
        let (session, roomId) = (self.session, self.roomId)
        return work.request(
            { try await session.room(roomId: roomId).setPinned(eventId: eventId, pin: pin) }, failed: failed)
    }

    /// Delete row `itemId`'s message (ours) for everyone.
    @discardableResult
    func delete(_ itemId: String) -> Task<Void, Never>? {
        guard let timeline else { return nil }
        return work.request({ try await timeline.delete(itemId: itemId) }, failed: failed)
    }

    /// Send row `itemId`'s refused message again.
    @discardableResult
    func retry(_ itemId: String) -> Task<Void, Never>? {
        guard let timeline else { return nil }
        return work.request({ try await timeline.retry(itemId: itemId) }, failed: failed)
    }

    /// Take row `itemId`'s message, not sent yet, out of the send queue:
    /// its text comes back in the composer (`putBack`).
    @discardableResult
    func unsend(_ itemId: String) -> Task<Void, Never>? {
        guard let timeline else { return nil }
        return work.request(
            {
                if let unsent = try await timeline.unsend(itemId: itemId) {
                    self.putBack(unsent)
                }
            }, failed: failed)
    }

    /// A request failed: say why.
    private func failed(_ message: String) {
        error = message
    }

    /// Put `unsent`'s text in the composer: after what is written and a
    /// blank line, or as is in an empty one, then answering its message
    /// unless another is answered. During an edit, in the draft that comes
    /// back after it.
    private func putBack(_ unsent: Draft) {
        if case .edit = compose {
            savedDraft = Self.appending(unsent.text, to: savedDraft ?? "")
            return
        }
        let empty = draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        draft = Self.appending(unsent.text, to: draft)
        guard empty, compose == nil, restoringReply == nil, let replyTo = unsent.replyTo, let timeline else {
            return
        }
        restoringReply = replyTo
        drafts.changed(draft: keptDraft)
        waitForReply(replyTo, in: timeline)
    }

    /// `text` after `written` and a blank line; as is if nothing is written.
    static func appending(_ text: String, to written: String) -> String {
        var written = written
        while let last = written.last, last.isWhitespace {
            written.removeLast()
        }
        return written.isEmpty ? text : written + "\n\n" + text
    }

    func messageRow(_ itemId: String) -> MessageRow? {
        rows.first { $0.id == itemId }?.messageRow
    }

    /// The row of the message with `eventId`, if loaded.
    private func eventRow(_ eventId: String) -> TimelineRow? {
        rows.first { row in row.messageRow?.event.eventId == eventId }
    }

    // MARK: Going to a quoted message

    /// Scroll to the message with `eventId` and mark it, once the library
    /// loaded the older events it is in. A second call is ignored while
    /// one is under way. Returns the search, if one starts.
    @discardableResult
    func goTo(eventId: String) -> Task<Void, Never>? {
        guard let timeline else { return nil }
        if let row = eventRow(eventId) {
            show(row.id)
            return nil
        }
        guard !seeking else { return nil }
        seeking = true
        return work.load("seek") { [weak self] in
            do {
                let row = try await timeline.seek(eventId: eventId)
                // The rows may not have it yet.
                if let self, !show(row) {
                    revealing = row
                }
            } catch {
                self?.error = errorMessage(error)
            }
            self?.seeking = false
        }
    }

    /// Scroll to row `rowId` and mark it, if it is there.
    @discardableResult
    private func show(_ rowId: String) -> Bool {
        guard rows.contains(where: { $0.id == rowId }) else { return false }
        scrollTarget = ScrollTarget(rowId: rowId, serial: (scrollTarget?.serial ?? 0) + 1)
        highlighted = rowId
        Task {
            try? await Task.sleep(nanoseconds: Self.highlightTime)
            if highlighted == rowId {
                highlighted = nil
            }
        }
        return true
    }

    private func markRead() {
        guard visible, let timeline, let newest = rows.last?.id, newest != readUpTo else { return }
        readUpTo = newest
        Task {
            try? await timeline.markRead()
        }
    }
}

extension TimelineModel {
    /// Replying to a message, or editing one of ours.
    enum Compose: Equatable {
        case reply(ComposeTarget)
        case edit(ComposeTarget)

        var target: ComposeTarget {
            switch self {
            case .reply(let target), .edit(let target): return target
            }
        }
    }

    struct ScrollTarget: Equatable {
        let rowId: String
        let serial: Int
    }
}

extension Optional where Wrapped == TimelineModel.Compose {
    /// An edit is under way.
    var isEdit: Bool {
        if case .edit = self { return true }
        return false
    }
}

/// The message replied to or edited, as the composer's bar shows it.
struct ComposeTarget: Equatable {
    let itemId: String
    /// Its event ID, kept with a draft that answers it.
    let eventId: String?
    let sender: String
    /// Its first line.
    let preview: String

    init(itemId: String, eventId: String? = nil, sender: String, preview: String) {
        self.itemId = itemId
        self.eventId = eventId
        self.sender = sender
        self.preview = preview
    }

    init(itemId: String, row: MessageRow) {
        self.init(
            itemId: itemId, eventId: row.event.eventId, sender: row.event.sender.displayName,
            preview: row.message?.summary ?? "")
    }
}

extension Message {
    /// Its first line, or for a file its kind and name.
    var summary: String {
        let line = body.split(separator: "\n", maxSplits: 1).first.map(String.init) ?? ""
        guard media != nil, let label = kind.fileLabel else { return line }
        return line.isEmpty ? label : "\(label): \(line)"
    }
}
