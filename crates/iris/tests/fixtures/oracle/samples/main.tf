# The bucket
terraform {
  required_version = ">= 1.5"
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 5.0"
    }
  }
}

variable "region" {
  type    = string
  default = "eu-west-1"
}

locals {
  name = "orbit-${var.region}"
  tags = { owner = "ada", count = 3 }
}

resource "aws_s3_bucket" "data" {
  bucket = local.name
  count  = var.enabled ? 1 : 0
  tags   = local.tags
}

output "bucket" {
  value = aws_s3_bucket.data[0].id
}
