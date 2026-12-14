# Bug reports: an app POSTs a report to the function URL, and the function
# files it as a confidential issue in the GitLab project. The request format
# is documented at the top of bug-report/index.mjs.
#
# The GitLab token lives in SSM Parameter Store and is read by the function at
# run time, so it never enters the OpenTofu state. This stack creates the
# parameter with a placeholder; its value is set out of band (infra/README.md).

resource "aws_ssm_parameter" "gitlab_token" {
  name        = "/tape/bug-report/gitlab-token"
  description = "GitLab token the bug-report function files issues with"
  type        = "SecureString"
  value       = "unset"

  lifecycle {
    ignore_changes = [value]
  }
}

resource "aws_cloudwatch_log_group" "bug_report" {
  name              = "/aws/lambda/tape-bug-report"
  retention_in_days = local.log_retention_days
}

resource "aws_iam_role" "bug_report" {
  name               = "tape-bug-report"
  assume_role_policy = data.aws_iam_policy_document.lambda_trust.json
}

resource "aws_iam_role_policy_attachment" "bug_report_logs" {
  role       = aws_iam_role.bug_report.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"
}

# The parameter is encrypted with the AWS managed aws/ssm key, whose key policy
# already lets SSM decrypt for any principal of the account.
data "aws_iam_policy_document" "bug_report" {
  statement {
    actions   = ["ssm:GetParameter"]
    resources = [aws_ssm_parameter.gitlab_token.arn]
  }
}

resource "aws_iam_role_policy" "bug_report" {
  name   = "read-gitlab-token"
  role   = aws_iam_role.bug_report.id
  policy = data.aws_iam_policy_document.bug_report.json
}

data "archive_file" "bug_report" {
  type        = "zip"
  source_dir  = "${path.module}/bug-report"
  output_path = "${path.module}/.build/bug-report.zip"
}

resource "aws_lambda_function" "bug_report" {
  function_name    = "tape-bug-report"
  role             = aws_iam_role.bug_report.arn
  runtime          = "nodejs24.x"
  handler          = "index.handler"
  architectures    = ["arm64"]
  memory_size      = 128
  timeout          = 10
  filename         = data.archive_file.bug_report.output_path
  source_code_hash = data.archive_file.bug_report.output_base64sha256

  # The URL is public. No reserved concurrency caps it: the account's Lambda
  # limit in eu-west-3 is 10, the minimum AWS keeps unreserved. That limit
  # already bounds a flood. Raise the quota before reserving any.

  logging_config {
    log_format = "Text"
    log_group  = aws_cloudwatch_log_group.bug_report.name
  }

  environment {
    variables = {
      GITLAB_PROJECT_ID      = local.gitlab_project_id
      GITLAB_TOKEN_PARAMETER = aws_ssm_parameter.gitlab_token.name
    }
  }

  depends_on = [aws_iam_role_policy_attachment.bug_report_logs]
}

resource "aws_lambda_function_url" "bug_report" {
  function_name      = aws_lambda_function.bug_report.function_name
  authorization_type = "NONE"
}

# Public URLs need both permissions since October 2025.
resource "aws_lambda_permission" "bug_report_url" {
  statement_id           = "PublicFunctionUrl"
  action                 = "lambda:InvokeFunctionUrl"
  function_name          = aws_lambda_function.bug_report.function_name
  principal              = "*"
  function_url_auth_type = "NONE"
}

resource "aws_lambda_permission" "bug_report_invoke" {
  statement_id  = "PublicFunctionUrlInvoke"
  action        = "lambda:InvokeFunction"
  function_name = aws_lambda_function.bug_report.function_name
  principal     = "*"
}

output "bug_report_url" {
  description = "Where apps POST bug reports"
  value       = aws_lambda_function_url.bug_report.function_url
}
