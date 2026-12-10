# Changelog

Changes to the Jenkins plugin (`plugins/jenkins/`). A release moves entries below into Mannie's changelog under **Jenkins**.

## Unreleased

### Fixed

- Rewrite nullable `mode` enum schemas on `jenkins_read_build_log` and `jenkins_stop_build` to strict `anyOf` branches with `{"type": "null"}` so strict tool providers accept them.
