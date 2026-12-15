# Public endpoints Tape apps send data to: bug reports (bug_reports.tf) and
# the startup telemetry ping (telemetry.tf).
#
# Applied by hand, see infra/README.md:
#   tofu -chdir=infra/ingest apply

terraform {
  required_version = ">= 1.10"

  backend "s3" {
    bucket       = "tape-tofu-state-896983942468"
    key          = "ingest.tfstate"
    region       = "eu-west-3"
    use_lockfile = true
  }

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
    archive = {
      source  = "hashicorp/archive"
      version = "~> 2.0"
    }
  }
}

provider "aws" {
  region = "eu-west-3"

  default_tags {
    tags = {
      project   = "tape"
      component = "ingest"
    }
  }
}

locals {
  # gitlab.com/timete_OS/tape, the same project the desktop updater reads.
  gitlab_project_id  = "81017727"
  log_retention_days = 14
}

data "aws_iam_policy_document" "lambda_trust" {
  statement {
    actions = ["sts:AssumeRole"]

    principals {
      type        = "Service"
      identifiers = ["lambda.amazonaws.com"]
    }
  }
}
