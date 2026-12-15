# Infrastructure

The cloud side of Tape, in OpenTofu, on AWS account `896983942468`, region
`eu-west-3` (Paris).

| Stack | What it holds |
|---|---|
| `bootstrap/` | The `tape-tofu-state-896983942468` bucket that holds every stack's state |
| `ingest/` | Public endpoints the apps send data to: bug reports and telemetry |

## Credentials

`infra/.env` holds `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and
`AWS_REGION`. Git ignores it. Load it before running `aws` or `tofu`:

```sh
set -a; . infra/.env; set +a
```

## Applying

Stacks are applied by hand from the repository root:

```sh
tofu -chdir=infra/ingest init
tofu -chdir=infra/ingest plan
tofu -chdir=infra/ingest apply
```

`bootstrap/` was applied once with local state, which then moved into the
bucket it created. It only needs applying again to change the bucket.

## Bug reports

An app POSTs a JSON report to the function URL (`tofu -chdir=infra/ingest
output bug_report_url`). The `tape-bug-report` Lambda checks it and files it
as a **confidential** issue labelled `bug-report` in `timete_OS/tape`. The
request format and responses are described at the top of
`ingest/bug-report/index.mjs`.

The function files issues with the GitLab project access token
`tape-bug-report` (Reporter role, `api` scope). It is stored in the SSM
parameter `/tape/bug-report/gitlab-token`. OpenTofu only creates the
parameter, so the token never enters the state. **The token expires on
2027-12-13.** To replace it, create a new one on the project (Settings →
Access tokens), then:

```sh
aws ssm put-parameter --name /tape/bug-report/gitlab-token --type SecureString \
  --overwrite --value "file://path/to/token-file"
```

Running instances pick the new token up when the old one is refused.

The URL is public and has no rate limit. The account's Lambda concurrency in
eu-west-3 (10) bounds how fast it can be called. If spam arrives, put
CloudFront and WAF in front, or require a header the apps send.

## Telemetry

Tape POSTs a ping to the function URL (`tofu -chdir=infra/ingest output
telemetry_url`) when the first library of a launch opens (`"kind":
"startup"`); the desktop app sends one again each day it stays open
(`"daily"`), the mobile app does not (the system stops it often enough). It
holds the version and system, the time zone and language, the hardware
(device model, processor, cores, memory, disk space, screen scale or
density; on desktop also the graphics card), on desktop whether the
previous run quit normally (startup only), a random install id, a hash of
the library id, and the library's counts (tracks, bytes, operations,
devices, automatically downloaded tags).
The full list is at the top of `ingest/telemetry/index.mjs`. The core
builds and sends it (`crates/app/src/telemetry.rs`); each app adds what
only it knows (`tape_app::TelemetryClient`).

Only builds compiled with `TAPE_SEND_TELEMETRY` set send it
(`crates/app/build.rs`): CI sets it for the Linux and macOS builds it
publishes, and `apps/mobile/eas.json` for the production builds. A desktop
build without a release tag reports its version as `dev`; the mobile app
reports its version and build, e.g. `1.0.0 (42)`. The user turns it off in
Settings (desktop: Help; mobile: Usage statistics), where "Show what is
sent" shows the ping.

The `tape-telemetry` Lambda checks the ping and stores it as one JSON object
in the bucket `tape-telemetry-896983942468`, at
`pings/day=YYYY-MM-DD/<ms>-<uuid>.json`, with the server's `received_at`. It
may only add objects under `pings/`; the sender's IP is neither stored nor
logged.

One object per ping is simple but makes many small files; batching them
(Firehose, or a daily merge) can come later. To read them, sync the bucket
and query it with DuckDB (`union_by_name`: older pings lack newer fields):

```sh
aws s3 sync s3://tape-telemetry-896983942468/pings pings
duckdb -c "select * from read_json_auto('pings/*/*.json', hive_partitioning = true, union_by_name = true)"
```

## Cost

At expected volume everything is within the AWS free tier: Lambda (1M requests
a month), CloudWatch Logs (5 GB, 14-day retention), SSM standard parameters
(free). The state bucket holds a few kilobytes. Each telemetry ping is one S3
PUT ($0.005 per 1,000) and about 400 bytes stored.
