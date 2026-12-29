# Push relay

Apple takes notifications for Mtrx only with the app's key, which can't be
in the app. This Cloudflare Worker holds it: a Matrix push gateway that
passes a homeserver's pushes on to Apple. It sees event and room IDs, unread
counts and device tokens, never messages, and stores nothing.

- Pushers use the gateway `https://<worker>/_matrix/push/v1/notify`, the APNs
  token in hexadecimal as `pushkey`, and `app_id` `org.mathesislab.mtrx`
  (`org.mathesislab.mtrx.dev` for builds from Xcode, whose tokens belong to
  Apple's sandbox).
- Test: `node --test` in this folder. No packages needed.

Set up once, and after changing the key, in this folder:

```
npx wrangler login
npx wrangler deploy
npx wrangler secret put APNS_KEY < AuthKey_XXXXXXXXXX.p8
npx wrangler secret put APNS_KEY_ID
```

This is the key made for Apple's production service. Do the same with the
sandbox's key for `APNS_SANDBOX_KEY` and `APNS_SANDBOX_KEY_ID`.

Deploy a change with `npx wrangler deploy`. The free plan covers 100,000
requests a day.
