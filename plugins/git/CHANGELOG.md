# Changelog of the git plugin

Each change to the plugin adds one line under Unreleased, below its kind of change, such as `### Added`, `### Changed` or `### Fixed` of [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/). `task release:prepare` moves the lines into the release's section of [Mannie's changelog](../../CHANGELOG.md), under the plugin's name, and leaves this section empty.

## Unreleased

### Fixed

- Rewrite nullable `enum` tool parameters (`git_log`, `git_reset`, `git_merge`, `git_resolve`, `git_fetch`) to strict `anyOf` branches with `{"type": "null"}` so strict tool providers accept them.
