// Mtrx's push relay: a Matrix push gateway for the iPhone app, as a
// Cloudflare Worker. The user's homeserver posts here; we post to Apple
// (APNs), with the app's key. Only event and room IDs, unread counts and
// device tokens pass through; nothing is stored or logged.
// https://spec.matrix.org/latest/push-gateway-api/

const PATH = "/_matrix/push/v1/notify";
const TOPIC = "org.mathesislab.mtrx";
/** The pusher's `app_id`: APNs' host for it, and the secrets with the key
 * Apple takes there. Builds from Xcode get sandbox tokens. */
const SERVICES = {
  [TOPIC]: { host: "https://api.push.apple.com", key: "APNS_KEY", keyId: "APNS_KEY_ID" },
  [`${TOPIC}.dev`]: {
    host: "https://api.sandbox.push.apple.com",
    key: "APNS_SANDBOX_KEY",
    keyId: "APNS_SANDBOX_KEY_ID",
  },
};
/** APNs' reasons for a token that will never work again. */
const GONE = new Set(["BadDeviceToken", "DeviceTokenNotForTopic", "Unregistered", "ExpiredToken"]);
const MAX_BODY = 64 * 1024;
const MAX_DEVICES = 20;
/** How long APNs keeps a push for a phone that is off, in seconds. */
const KEEP = 24 * 3600;
/** Apple wants a new provider token at most every 20 minutes, at least every hour. */
const TOKEN_PERIOD = 30 * 60;

export default {
  fetch: (request, env) => handle(request, env),
};

export async function handle(request, env, { send = fetch, now = Date.now() } = {}) {
  if (new URL(request.url).pathname !== PATH) return error(404, "M_UNRECOGNIZED", "Not found");
  if (request.method !== "POST") return error(405, "M_UNRECOGNIZED", "Use POST");
  const text = await request.text();
  if (text.length > MAX_BODY) return error(413, "M_TOO_LARGE", "Too large");
  let notification;
  try {
    notification = JSON.parse(text).notification;
  } catch {
    return error(400, "M_NOT_JSON", "Not JSON");
  }
  const devices = notification?.devices;
  if (!Array.isArray(devices) || devices.length > MAX_DEVICES) {
    return error(400, "M_BAD_JSON", "No devices, or too many");
  }

  const seconds = Math.floor(now / 1000);
  const payload = JSON.stringify(payloadOf(notification));
  const outcomes = await Promise.all(
    devices.map((device) => push(device, notification, payload, env, send, seconds)),
  );
  // The homeserver sends it all again: `apns-collapse-id` keeps those that
  // arrived from showing twice.
  if (outcomes.includes("retry")) return error(502, "M_UNKNOWN", "APNs did not take it");
  const rejected = devices.filter((_, i) => outcomes[i] === "rejected").map((d) => d?.pushkey);
  return json(200, { rejected: rejected.filter((key) => typeof key === "string") });
}

/** What the phone gets. With an event, its notification extension fetches
 * the message and writes the text; "New message" shows if it can't.
 * Without one, only the unread count changed. */
export function payloadOf({ event_id, room_id, counts }) {
  const unread = Number.isInteger(counts?.unread) ? { badge: counts.unread } : {};
  if (typeof event_id !== "string" || typeof room_id !== "string") return { aps: unread };
  return {
    aps: { alert: { body: "New message" }, sound: "default", "mutable-content": 1, ...unread },
    event_id,
    room_id,
  };
}

/** "sent", "rejected" (the homeserver forgets the token) or "retry". */
async function push(device, notification, payload, env, send, seconds) {
  const service = Object.hasOwn(SERVICES, device?.app_id ?? "") ? SERVICES[device.app_id] : null;
  // Hexadecimal, as the app writes it: nothing else gets into the URL.
  if (!service || !/^[0-9a-f]{64,200}$/i.test(device.pushkey)) return "rejected";
  const event = notification.event_id;
  const headers = {
    authorization: `bearer ${await providerToken(env[service.key], env[service.keyId], env.APNS_TEAM_ID, seconds)}`,
    "apns-topic": TOPIC,
    "apns-push-type": "alert",
    "apns-priority": event && notification.prio !== "low" ? "10" : "5",
    "apns-expiration": String(seconds + KEEP),
  };
  if (typeof event === "string" && /^[\x21-\x7e]{1,64}$/.test(event)) headers["apns-collapse-id"] = event;
  let response;
  try {
    response = await send(`${service.host}/3/device/${device.pushkey}`, { method: "POST", headers, body: payload });
  } catch {
    return "retry";
  }
  if (response.ok) return "sent";
  const { reason } = await response.json().catch(() => ({}));
  if (response.status === 410 || GONE.has(reason)) return "rejected";
  // The reason only (such as InvalidProviderToken): no IDs or tokens.
  console.error(`APNs: ${response.status} ${reason ?? ""}`);
  return "retry";
}

/** The last token of each key, by key ID. */
const issued = new Map();

/** The JWT that shows APNs we own the app. Every instance of the Worker
 * issues it at the same half hours, so Apple sees no more than one time. */
export async function providerToken(pem, keyId, teamId, seconds) {
  const iat = Math.floor(seconds / TOKEN_PERIOD) * TOKEN_PERIOD;
  const last = issued.get(keyId);
  if (last?.iat === iat && last.pem === pem) return last.token;
  const der = pem.replace(/-----[^-]+-----|\s/g, "");
  const key = await crypto.subtle.importKey(
    "pkcs8",
    Uint8Array.from(atob(der), (c) => c.charCodeAt(0)),
    { name: "ECDSA", namedCurve: "P-256" },
    false,
    ["sign"],
  );
  const part = (value) => base64url(new TextEncoder().encode(JSON.stringify(value)));
  const claims = `${part({ alg: "ES256", kid: keyId.trim() })}.${part({ iss: teamId, iat })}`;
  const signature = await crypto.subtle.sign(
    { name: "ECDSA", hash: "SHA-256" },
    key,
    new TextEncoder().encode(claims),
  );
  const token = `${claims}.${base64url(new Uint8Array(signature))}`;
  issued.set(keyId, { iat, pem, token });
  return token;
}

function base64url(bytes) {
  return btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function json(status, body) {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

function error(status, errcode, message) {
  return json(status, { errcode, error: message });
}
