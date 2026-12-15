# Telemetry: an app POSTs a ping at startup to the function URL, and the
# function stores it as one JSON object in the telemetry bucket. The request
# format is documented at the top of telemetry/index.mjs.

data "aws_caller_identity" "current" {}

resource "aws_s3_bucket" "telemetry" {
  bucket = "tape-telemetry-${data.aws_caller_identity.current.account_id}"
}

resource "aws_s3_bucket_public_access_block" "telemetry" {
  bucket = aws_s3_bucket.telemetry.id

  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}

resource "aws_cloudwatch_log_group" "telemetry" {
  name              = "/aws/lambda/tape-telemetry"
  retention_in_days = local.log_retention_days
}

resource "aws_iam_role" "telemetry" {
  name               = "tape-telemetry"
  assume_role_policy = data.aws_iam_policy_document.lambda_trust.json
}

resource "aws_iam_role_policy_attachment" "telemetry_logs" {
  role       = aws_iam_role.telemetry.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole"
}

# It may only add pings: not read, list or delete them.
data "aws_iam_policy_document" "telemetry" {
  statement {
    actions   = ["s3:PutObject"]
    resources = ["${aws_s3_bucket.telemetry.arn}/pings/*"]
  }
}

resource "aws_iam_role_policy" "telemetry" {
  name   = "write-pings"
  role   = aws_iam_role.telemetry.id
  policy = data.aws_iam_policy_document.telemetry.json
}

data "archive_file" "telemetry" {
  type        = "zip"
  source_dir  = "${path.module}/telemetry"
  output_path = "${path.module}/.build/telemetry.zip"
}

resource "aws_lambda_function" "telemetry" {
  function_name    = "tape-telemetry"
  role             = aws_iam_role.telemetry.arn
  runtime          = "nodejs24.x"
  handler          = "index.handler"
  architectures    = ["arm64"]
  memory_size      = 128
  timeout          = 10
  filename         = data.archive_file.telemetry.output_path
  source_code_hash = data.archive_file.telemetry.output_base64sha256

  # Public, like the bug-report URL: the account's Lambda concurrency (10)
  # bounds a flood.

  logging_config {
    log_format = "Text"
    log_group  = aws_cloudwatch_log_group.telemetry.name
  }

  environment {
    variables = {
      BUCKET = aws_s3_bucket.telemetry.id
    }
  }

  depends_on = [aws_iam_role_policy_attachment.telemetry_logs]
}

resource "aws_lambda_function_url" "telemetry" {
  function_name      = aws_lambda_function.telemetry.function_name
  authorization_type = "NONE"
}

# Public URLs need both permissions since October 2025.
resource "aws_lambda_permission" "telemetry_url" {
  statement_id           = "PublicFunctionUrl"
  action                 = "lambda:InvokeFunctionUrl"
  function_name          = aws_lambda_function.telemetry.function_name
  principal              = "*"
  function_url_auth_type = "NONE"
}

resource "aws_lambda_permission" "telemetry_invoke" {
  statement_id  = "PublicFunctionUrlInvoke"
  action        = "lambda:InvokeFunction"
  function_name = aws_lambda_function.telemetry.function_name
  principal     = "*"
}

output "telemetry_url" {
  description = "Where apps POST their startup ping"
  value       = aws_lambda_function_url.telemetry.function_url
}

output "telemetry_bucket" {
  description = "Where the pings are stored"
  value       = aws_s3_bucket.telemetry.id
}
