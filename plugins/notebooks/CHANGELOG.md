# Changelog of the notebooks plugin

Each change to the plugin adds one line under Unreleased, below its kind of change, such as `### Added`, `### Changed` or `### Fixed` of [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/). `task release:prepare` moves the lines into the release's section of [Mannie's changelog](../../CHANGELOG.md), under the plugin's name, and leaves this section empty.

## Unreleased

### Added

- Surface skipped PDF pages on source rows, inside the source viewer, and in model outlines and tool results instead of omitting failed pages silently.
- Fall back to BM25 word search (with optional reranking) when no embedding profile is configured, including sources waiting for an embedding model.

### Fixed

- Handle `input_too_long` during indexing by bisecting embedding batches and sub-splitting oversized passages down to a 64-character floor with exact section offsets.
