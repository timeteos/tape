// Stores the ping a Tape app sends at startup as one JSON object in S3.
//
// Request: POST with a JSON object.
//   kind                required, "startup" (a library opened at launch) or "daily"
//   install_id          required, string: a random UUID the device drew for telemetry
//   library             required, string: 16 hex digits, a hash of the library's id
//   tracks, local_tracks, library_bytes, local_bytes, operations, devices, libraries,
//   auto_download_tags  required, integers >= 0
//   auto_download_library  required, boolean: the device keeps the whole library
//   disk_bytes, disk_free_bytes  optional, integers >= 0: the disk the files go to
//   app_version         required, string, e.g. "v2026.12.14-45" or "dev"
//   platform            required, string: "linux", "macos", "windows", "ios", "android"
//   os_version          optional, string
//   timezone            optional, string: IANA name, e.g. "Europe/Paris"
//   utc_offset_minutes  optional, integer
//   locale              optional, string, e.g. "fr-FR"
//   previous_run_clean  optional, boolean: the previous run quit normally
//   device_model        optional, string: e.g. "samsung SM-G960F", "iPhone15,2", "Mac14,2"
//   cpu                 optional, string: the processor or chip, e.g. "Samsung Exynos 9810"
//   cpu_cores, memory_bytes  optional, integers >= 0
//   gpu, gpu_driver     optional, strings
//   gpu_software        optional, boolean: the GPU is emulated on the processor
//   display_scale       optional, number: the window's scale factor, or the screen's density
// Optional fields may be null; they are stored as null when absent.
// Any other field is refused. The body is at most 4 KiB.
//
// Responses: 204 stored; 400 invalid ping; 405 not a POST; 413 too large;
// 502 could not be stored. Error bodies are {"error": "..."}.
//
// Each ping is stored at pings/day=YYYY-MM-DD/<ms>-<uuid>.json, as the
// object sent plus received_at (the server's time, ISO 8601). The sender's IP
// is neither stored nor logged.

import { randomUUID } from "node:crypto";
import { PutObjectCommand, S3Client } from "@aws-sdk/client-s3";

const MAX_BODY_BYTES = 4 * 1024;

const text = (maxLength, required = true, pattern = undefined) => ({
  kind: "string",
  required,
  maxLength,
  pattern,
});
const count = (required = true) => ({ kind: "count", required });
const flag = (required = true) => ({ kind: "flag", required });

const FIELDS = {
  kind: text(8, true, /^(startup|daily)$/),
  install_id: text(36, true, /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/),
  library: text(16, true, /^[0-9a-f]{16}$/),
  tracks: count(),
  local_tracks: count(),
  library_bytes: count(),
  local_bytes: count(),
  operations: count(),
  devices: count(),
  libraries: count(),
  auto_download_library: flag(),
  auto_download_tags: count(),
  disk_bytes: count(false),
  disk_free_bytes: count(false),
  app_version: text(64),
  platform: text(64),
  os_version: text(128, false),
  timezone: text(64, false),
  utc_offset_minutes: { kind: "offset", required: false },
  locale: text(64, false),
  previous_run_clean: flag(false),
  device_model: text(128, false),
  cpu: text(128, false),
  cpu_cores: count(false),
  memory_bytes: count(false),
  gpu: text(128, false),
  gpu_driver: text(128, false),
  gpu_software: flag(false),
  display_scale: { kind: "scale", required: false },
};

const s3 = new S3Client({});

export async function handler(event) {
  if (event.requestContext?.http?.method !== "POST") {
    return reply(405, "use POST");
  }

  const body = Buffer.from(event.body ?? "", event.isBase64Encoded ? "base64" : "utf8");
  if (body.length > MAX_BODY_BYTES) {
    return reply(413, `the ping is larger than ${MAX_BODY_BYTES} bytes`);
  }

  let ping;
  try {
    ping = parsePing(body.toString("utf8"));
  } catch (error) {
    return reply(400, error.message);
  }

  const received = new Date();
  const receivedAt = received.toISOString();
  const key = `pings/day=${receivedAt.slice(0, 10)}/${received.getTime()}-${randomUUID()}.json`;
  try {
    await s3.send(
      new PutObjectCommand({
        Bucket: process.env.BUCKET,
        Key: key,
        ContentType: "application/json",
        Body: `${JSON.stringify({ received_at: receivedAt, ...ping })}\n`,
      }),
    );
  } catch (error) {
    console.error(`could not store the ping: ${error.message}`);
    return reply(502, "could not store the ping");
  }
  return { statusCode: 204 };
}

function parsePing(body) {
  let value;
  try {
    value = JSON.parse(body);
  } catch {
    throw new Error("the body is not JSON");
  }
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new Error("the body is not a JSON object");
  }

  for (const name of Object.keys(value)) {
    if (!(name in FIELDS)) throw new Error(`unknown field "${name}"`);
  }

  // Every field, in FIELDS' order, so that stored rows line up.
  const ping = {};
  for (const [name, field] of Object.entries(FIELDS)) {
    const given = value[name];
    if (given === undefined || given === null || given === "") {
      if (field.required) throw new Error(`"${name}" is missing`);
      ping[name] = null;
      continue;
    }
    ping[name] = check(name, field, given);
  }
  return ping;
}

function check(name, field, value) {
  switch (field.kind) {
    case "string": {
      if (typeof value !== "string") throw new Error(`"${name}" is not a string`);
      const trimmed = value.trim();
      // In characters, as the apps count them: not UTF-16 code units.
      if ([...trimmed].length > field.maxLength) {
        throw new Error(`"${name}" is longer than ${field.maxLength} characters`);
      }
      if (field.pattern && !field.pattern.test(trimmed)) {
        throw new Error(`"${name}" is not in the expected form`);
      }
      return trimmed;
    }
    case "count":
      if (!Number.isSafeInteger(value) || value < 0) {
        throw new Error(`"${name}" is not a whole number of 0 or more`);
      }
      return value;
    case "flag":
      if (typeof value !== "boolean") throw new Error(`"${name}" is not true or false`);
      return value;
    case "scale":
      if (typeof value !== "number" || !(value > 0 && value <= 16)) {
        throw new Error(`"${name}" is not a scale between 0 and 16`);
      }
      return value;
    case "offset":
      if (!Number.isSafeInteger(value) || Math.abs(value) > 24 * 60) {
        throw new Error(`"${name}" is not a number of minutes within a day`);
      }
      return value;
  }
}

function reply(statusCode, error) {
  return {
    statusCode,
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ error }),
  };
}
