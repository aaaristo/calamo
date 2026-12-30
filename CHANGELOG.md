# Changelog

All notable changes to this project are documented in this file.

## [Unreleased]

## [0.0.1](https://github.com/aaaristo/calamo/releases/tag/v0.0.1) - 2026-12-30

First release. The service was tested on Cloudflare and AWS, not yet on Azure and Google Cloud.

### Added

- PDFs from Typst templates and JSON, inside a Rondine app
- a private service for other apps: wait for a PDF, or have it saved in a bucket in the background
- links to saved PDFs, which are deleted after 7 days unless you choose otherwise
- large fonts, such as Japanese, that are loaded when a document needs them, and the command `calamo-fonts` to list them
- an error instead of a PDF with missing characters
