// Files a bug report sent by a Tape app as a confidential GitLab issue.
//
// Request: POST with a JSON object of strings.
//   title        required, the user's summary, the issue's title
//   message      required, what the user wrote
//   app_version  required, e.g. "2026.12.14-45"
//   platform     required, e.g. "linux", "macos", "windows", "ios", "android"
//   os_version   optional
//   contact      optional, how to reach the user
//   log          optional, the end of the app log, sent only if the user agreed
// Any other field is refused. The body is at most 64 KiB.
//
// Responses: 204 filed; 400 invalid report; 405 not a POST; 413 too large;
// 502 GitLab refused the issue or could not be reached. Error bodies are
// {"error": "..."}.
//
// Every value comes from the client, so the issue shows each one as code:
// GitLab then neither notifies @mentions, links references nor loads images
// from it. The title is one line, and a zero-width space follows each
// character that starts a mention or a reference (@user, #1, !1, ~label…).

import { GetParameterCommand, SSMClient } from "@aws-sdk/client-ssm";

const MAX_BODY_BYTES = 64 * 1024;

const FIELDS = {
  title: { required: true, maxLength: 120 },
  message: { required: true, maxLength: 20_000 },
  app_version: { required: true, maxLength: 64 },
  platform: { required: true, maxLength: 64 },
  os_version: { required: false, maxLength: 128 },
  contact: { required: false, maxLength: 320 },
  log: { required: false, maxLength: 48 * 1024 },
};

const ssm = new SSMClient({});
let token; // Promise of the GitLab token, kept for the life of this instance.

export async function handler(event) {
  if (event.requestContext?.http?.method !== "POST") {
    return reply(405, "use POST");
  }

  const body = Buffer.from(event.body ?? "", event.isBase64Encoded ? "base64" : "utf8");
  if (body.length > MAX_BODY_BYTES) {
    return reply(413, `the report is larger than ${MAX_BODY_BYTES} bytes`);
  }

  let report;
  try {
    report = parseReport(body.toString("utf8"));
  } catch (error) {
    return reply(400, error.message);
  }

  try {
    await fileIssue(report);
  } catch (error) {
    // The report itself is not logged: it may hold personal data.
    console.error(`could not file the report: ${error.message}`);
    return reply(502, "could not file the report");
  }
  return { statusCode: 204 };
}

function parseReport(text) {
  let value;
  try {
    value = JSON.parse(text);
  } catch {
    throw new Error("the body is not JSON");
  }
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new Error("the body is not a JSON object");
  }

  for (const name of Object.keys(value)) {
    if (!(name in FIELDS)) throw new Error(`unknown field "${name}"`);
  }

  const report = {};
  for (const [name, { required, maxLength }] of Object.entries(FIELDS)) {
    const field = value[name];
    if (field !== undefined && typeof field !== "string") {
      throw new Error(`"${name}" is not a string`);
    }
    const text = field?.trim() ?? "";
    if (text === "") {
      if (required) throw new Error(`"${name}" is missing`);
      continue;
    }
    // In characters, as the apps count them: not UTF-16 code units.
    if ([...text].length > maxLength) {
      throw new Error(`"${name}" is longer than ${maxLength} characters`);
    }
    report[name] = text;
  }
  return report;
}

async function fileIssue(report) {
  const response = await fetch(
    `https://gitlab.com/api/v4/projects/${process.env.GITLAB_PROJECT_ID}/issues`,
    {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        "PRIVATE-TOKEN": await gitlabToken(),
      },
      body: JSON.stringify({
        title: issueTitle(report.title),
        description: describe(report),
        confidential: true,
        labels: "bug-report",
      }),
      signal: AbortSignal.timeout(8_000),
    },
  );
  if (response.status === 401) token = undefined; // Rotated: read it again next time.
  if (!response.ok) throw new Error(`GitLab answered ${response.status}`);
}

function gitlabToken() {
  token ??= ssm
    .send(
      new GetParameterCommand({
        Name: process.env.GITLAB_TOKEN_PARAMETER,
        WithDecryption: true,
      }),
    )
    .then((result) => result.Parameter.Value)
    .catch((error) => {
      token = undefined;
      throw error;
    });
  return token;
}

function describe(report) {
  const platform = report.os_version
    ? `${inline(report.platform)} (${inline(report.os_version)})`
    : inline(report.platform);
  const lines = [
    `- Version: ${inline(report.app_version)}`,
    `- Platform: ${platform}`,
    `- Contact: ${report.contact ? inline(report.contact) : "none given"}`,
    "",
    "### Message",
    "",
    block(report.message),
  ];
  if (report.log) lines.push("", "### Log", "", block(report.log));
  return lines.join("\n");
}

function issueTitle(text) {
  return text
    .replace(/[\p{Cc}\s]+/gu, " ")
    .replace(/[@#!~%$&]/g, "$&\u200B")
    .trim();
}

function inline(text) {
  return `\`${text.replace(/[`\r\n]/g, " ")}\``;
}

// A fence longer than any run of backticks in the text, so it cannot close early.
function block(text) {
  const longestRun = Math.max(0, ...(text.match(/`+/g) ?? []).map((run) => run.length));
  const fence = "`".repeat(Math.max(3, longestRun + 1));
  return `${fence}text\n${text}\n${fence}`;
}

function reply(statusCode, error) {
  return {
    statusCode,
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ error }),
  };
}
