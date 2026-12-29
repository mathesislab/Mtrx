import Foundation
import MtrxFFI

/// What the app and its notification extension share: the account's data and
/// secrets.
enum AppGroup {
    /// Also the Keychain access group of the secrets.
    static let id = "group.org.mathesislab.mtrx"

    /// The library, on the shared data and secrets; one per process.
    static func library() -> Mtrx {
        let files = FileManager.default
        guard let container = files.containerURL(forSecurityApplicationGroupIdentifier: id) else {
            fatalError("Not signed for the app group \(id)")
        }
        var data = container.appendingPathComponent("Library/Application Support/Mtrx", isDirectory: true)
        let cache = container.appendingPathComponent("Library/Caches/Mtrx", isDirectory: true)
        for folder in [data, cache] {
            // Readable once the phone was unlocked after starting, as the
            // secrets are: notifications come while it is locked.
            try? files.createDirectory(
                at: folder, withIntermediateDirectories: true,
                attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
        }
        // The store is encrypted with a passphrase that stays on this device
        // (in the Keychain): a backup restored elsewhere could not open it.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? data.setResourceValues(values)
        return Mtrx(dataDir: data.path, cacheDir: cache.path, secrets: KeychainSecrets())
    }
}
