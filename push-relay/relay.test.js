// node --test push-relay
import assert from "node:assert/strict";
import { generateKeyPairSync, verify } from "node:crypto";
import { test } from "node:test";
import { handle, payloadOf, providerToken } from "./relay.js";

const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
const pem = privateKey.export({ type: "pkcs8", format: "pem" });
const env = {
  APNS_KEY: pem,
  APNS_KEY_ID: "KEY1234567\n",
  APNS_SANDBOX_KEY: pem,
  APNS_SANDBOX_KEY_ID: "SANDBOX123",
  APNS_TEAM_ID: "E94YRF6PT3",
};
const token = "ab".repeat(32);
const now = Date.UTC(2026, 11, 29, 10, 10);
const device = { app_id: "org.mathesislab.mtrx", pushkey: token };
const message = { event_id: "$e", room_id: "!r:x", counts: { unread: 2 }, prio: "high" };

/** Posts `notification`; APNs answers as `apns` says. */
async function post(notification, apns = () => new Response(null, { status: 200 })) {
  const sent = [];
  const request = new Request("https://relay/_matrix/push/v1/notify", {
    method: "POST",
    body: typeof notification === "string" ? notification : JSON.stringify({ notification }),
  });
  const send = async (url, init) => {
    sent.push({ url, ...init });
    return apns(url);
  };
  const response = await handle(request, env, { send, now });
  return { status: response.status, body: await response.json(), sent };
}

const refusal = (status, reason) => () => new Response(JSON.stringify({ reason }), { status });

test("a message goes to Apple, its IDs only", async () => {
  const { status, body, sent } = await post({ ...message, content: { body: "secret" }, devices: [device] });
  assert.equal(status, 200);
  assert.deepEqual(body, { rejected: [] });
  assert.equal(sent[0].url, `https://api.push.apple.com/3/device/${token}`);
  assert.equal(sent[0].headers["apns-topic"], "org.mathesislab.mtrx");
  assert.equal(sent[0].headers["apns-priority"], "10");
  assert.equal(sent[0].headers["apns-collapse-id"], "$e");
  assert.deepEqual(JSON.parse(sent[0].body), {
    aps: { alert: { body: "New message" }, sound: "default", "mutable-content": 1, badge: 2 },
    event_id: "$e",
    room_id: "!r:x",
  });
});

test("a build from Xcode goes to the sandbox, with its key, for the same app", async () => {
  const { sent } = await post({ ...message, devices: [{ ...device, app_id: "org.mathesislab.mtrx.dev" }] });
  assert.ok(sent[0].url.startsWith("https://api.sandbox.push.apple.com/"));
  const [header] = sent[0].headers.authorization.replace("bearer ", "").split(".");
  assert.equal(JSON.parse(Buffer.from(header, "base64url")).kid, "SANDBOX123");
  assert.equal(sent[0].headers["apns-topic"], "org.mathesislab.mtrx");
});

test("without an event only the count changes", () => {
  assert.deepEqual(payloadOf({ counts: { unread: 0 } }), { aps: { badge: 0 } });
});

test("dead tokens, other apps and what is no token are rejected", async () => {
  for (const apns of [refusal(410, "Unregistered"), refusal(400, "BadDeviceToken")]) {
    const { status, body } = await post({ ...message, devices: [device] }, apns);
    assert.equal(status, 200);
    assert.deepEqual(body, { rejected: [token] });
  }
  for (const other of [{ ...device, app_id: "im.other" }, { ...device, app_id: "toString" }, { ...device, pushkey: "../x" }]) {
    const { body, sent } = await post({ ...message, devices: [other] });
    assert.deepEqual(body, { rejected: [other.pushkey] });
    assert.equal(sent.length, 0);
  }
});

test("the homeserver tries again when Apple can't take it", async () => {
  const unreachable = () => {
    throw new Error("unreachable");
  };
  for (const apns of [refusal(503, "ServiceUnavailable"), refusal(403, "InvalidProviderToken"), unreachable]) {
    assert.equal((await post({ ...message, devices: [device] }, apns)).status, 502);
  }
});

test("bad requests", async () => {
  assert.equal((await post("no json")).status, 400);
  assert.equal((await post("null")).status, 400);
  assert.equal((await post({ ...message })).status, 400);
  assert.equal((await post("x".repeat(70_000))).status, 413);
  assert.equal((await handle(new Request("https://relay/"), env)).status, 404);
});

test("the provider token is signed by the key and kept for half an hour", async () => {
  const seconds = now / 1000;
  const issue = (at) => providerToken(pem, env.APNS_KEY_ID, env.APNS_TEAM_ID, at);
  const jwt = await issue(seconds);
  const [header, claims, signature] = jwt.split(".");
  const read = (part) => JSON.parse(Buffer.from(part, "base64url"));
  assert.deepEqual(read(header), { alg: "ES256", kid: "KEY1234567" });
  assert.deepEqual(read(claims), { iss: "E94YRF6PT3", iat: Date.UTC(2026, 11, 29, 10, 0) / 1000 });
  const key = { key: publicKey, dsaEncoding: "ieee-p1363" };
  assert.ok(verify("sha256", Buffer.from(`${header}.${claims}`), key, Buffer.from(signature, "base64url")));
  assert.equal(await issue(seconds + 19 * 60), jwt);
  assert.notEqual(await issue(seconds + 21 * 60), jwt);
});
