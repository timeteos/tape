# Architecture decision records

Each file records one decision: the context it was made in, the decision
itself, the alternatives that were rejected, and the consequences the code must
respect.

Records are not rewritten when the code changes. When a decision is revised, a
new record supersedes the old one and both are kept.

| # | Title | Status |
|---|-------|--------|
| [0001](0001-sql-tables-are-the-read-model.md) | SQL tables are the read model, the operation log is the replicated truth | Accepted |
| [0002](0002-crate-layout.md) | Crate layout and dependency rules | Accepted |
| [0003](0003-device-storage.md) | One storage per device, shared by all its libraries | Accepted |
| [0004](0004-network-and-pairing.md) | Network and pairing | Accepted |
| [0005](0005-downloads.md) | Downloading files from other devices | Superseded by 0006 (if accepted) |
| [0006](0006-platform-downloader.md) | Downloads through a platform downloader, into the device storage | Proposed |

## Template

```markdown
# NNNN. Title

- Status: Proposed | Accepted | Superseded by NNNN
- Date: YYYY-MM-DD

## Context
## Decision
## Alternatives considered
## Consequences
```
