# App Store

What App Store Connect asks for, ready to paste, and what only the account
holder can do. The app is free, iPhone only, without in-app purchases.

## The listing

| Field | Text |
|---|---|
| Name (30) | Mtrx for Matrix |
| Subtitle (30) | Encrypted chat for teams |
| Bundle ID | `org.mathesislab.mtrx` |
| SKU | `mtrx-ios` |
| Category | Social Networking; second: Productivity |
| Price | Free |
| Countries | All but France and China mainland (see Encryption) |
| Copyright | 2026 Alexander Robinson |
| Support URL | https://mathesislab.github.io/Mtrx/support.html |
| Marketing URL | https://mathesislab.github.io/Mtrx/ |
| Privacy policy | https://mathesislab.github.io/Mtrx/privacy.html |
| Keywords (100) | `matrix,messenger,encrypted,secure,latex,math,team,research,science,open source,spaces,rooms` |

**Promotional text (170).** Native Matrix chat for groups that work together:
encrypted rooms, spaces for every project, typeset formulas and messages that
disappear once they are read.

**Description.**

> Mtrx is a fast, native client for Matrix, the open network for secure
> messaging. Use it with your institute's server, your own, or a public one
> such as matrix.org.
>
> MADE FOR GROUPS THAT WORK TOGETHER
> • Spaces keep each project's rooms together, with sections, favourites and
>   your own order
> • A room's calls and links are at its top, one tap away
> • LaTeX formulas are typeset, in messages and between words
> • Notes to self, always at hand
>
> PRIVATE
> • End-to-end encryption, with device verification and key backup
> • Messages that disappear a set time after everyone has read them
> • Notifications without message text on the way: your iPhone fetches and
>   decrypts each message itself
> • No ads, no tracking, no analytics
>
> COMPLETE
> • Replies, reactions, edits and pinned messages
> • Send photos, videos and files; play voice messages
> • Quiet hours and paused notifications, on all your devices
> • Block people and report messages
> • Light and dark
>
> OPEN
> Mtrx is free software under the GNU AGPL. The source code is at
> github.com/mathesislab/Mtrx. It is also available for Mac, Windows and
> Linux.
>
> You need a Matrix account. Mtrx is an independent app, not made by or
> affiliated with the Matrix.org Foundation or Element.

**What's new.** First version on the App Store.

## Pictures

Five, 1320 × 2868 pixels, for the 6.9-inch iPhone; the App Store scales them
for smaller ones. `StoreScreenshotTests` draws them. Start the iOS workflow by
hand and take the artifact `app-store-pictures`:

```
gh workflow run ios.yml --ref <branch>
```

## Privacy answers

"Do you or your third-party partners collect data from this app?" **No.** The
app talks to the server the user chooses, which is not ours. Our push relay
passes identifiers on and keeps none, and Apple does not count data that is
used only to serve a request at once. `Shared/PrivacyInfo.xcprivacy` says the
same, and why the app uses the system functions Apple wants explained.

## Encryption

The app uses encryption, only standard algorithms (Olm and Megolm: AES-256,
HMAC-SHA-256, Curve25519, Ed25519; TLS), not only the system's. The source
code is public. France asks for a declaration to ANSSI first, so the first
version is not offered there. Nor in China mainland, where end-to-end encrypted
messengers need a government security assessment.

## Age rating

Answer the questionnaire so: messaging and content by users **yes**, with
blocking and reporting; no unrestricted web access, no ads, no violence, sex,
gambling or medical content of the app's own.

## For the reviewer

Sign-in required: yes, with the demo account.

> Mtrx is a client for Matrix (matrix.org), an open messaging network. Users
> sign in with an account of a Matrix server they choose; the app creates no
> accounts, so account deletion is on the server.
>
> To sign in: enter the server "matrix.org", choose the password sign-in, and
> use the demo account above. A banner may ask to verify the device: enter the
> recovery key from the notes, or ignore it. The account is in a space with
> sample rooms.
>
> User-generated content (guideline 1.2):
> • Report a message: hold it, Report…. Reports go to the administrators of
>   the user's server, who can remove content and accounts there.
> • Block someone: tap their name or picture, Block…; or together with a
>   report. Their messages and invites disappear at once.
> • Decline an invite and block its sender in one step.
> • Filtering is done by the servers, which moderate their public rooms. The
>   app shows no public content by itself: users join rooms by invitation,
>   address or their server's directory.
> • Contact: mathesislab@pm.me, also on the support page linked in Settings.
>
> The notification service extension fetches and decrypts the message a push
> is about. Our server passes on identifiers only.
>
> The app is free software under the GNU AGPL, with an exception that allows
> app stores (LICENSE-APP-STORES.md in the source code).

## To do by the account holder

1. App Store Connect → Business: accept the free apps agreement, and say
   whether you are a trader (EU). A trader's address, phone and email are
   shown in the EU.
2. Make the app: name, bundle ID, SKU as above.
3. Make the demo account and put its password in the review information, not
   in this repository.
4. Fill in the listing, the privacy answers and the age rating; upload the
   pictures.
5. Upload the build (Xcode → Product → Archive → Distribute App), try it with
   TestFlight, then submit it.
6. Ask Apple for the notification filtering entitlement (`docs/mobile.md`,
   section 10).
