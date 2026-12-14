# Infrastructure

The cloud side of Tape, in OpenTofu, on AWS account `896983942468`, region
`eu-west-3` (Paris).

| Stack | What it holds |
|---|---|
| `bootstrap/` | The `tape-tofu-state-896983942468` bucket that holds every stack's state |
| `ingest/` | Public endpoints the apps send data to: bug reports for now |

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

## Cost

At expected volume everything is within the AWS free tier: Lambda (1M requests
a month), CloudWatch Logs (5 GB, 14-day retention), SSM standard parameters
(free). The state bucket holds a few kilobytes.
