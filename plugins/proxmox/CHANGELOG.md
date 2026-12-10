# Changelog of the proxmox plugin

Each change to the plugin adds one line under Unreleased, below its kind of change, such as `### Added`, `### Changed` or `### Fixed` of [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/). `task release:prepare` moves the lines into the release's section of [Mannie's changelog](../../CHANGELOG.md), under the plugin's name, and leaves this section empty.

## Unreleased

### Fixed

- Make all Proxmox tool schemas valid for strict tool mode by listing every property in `required`, typing optional fields as nullable (or `anyOf` with `null` for `button`), and removing strict-forbidden range and length keywords while keeping bounds in descriptions and Rust validation.
