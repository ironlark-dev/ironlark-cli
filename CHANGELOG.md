# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.4](https://github.com/ironlark-dev/ironlark-cli/compare/v0.1.3...v0.1.4) - 2026-12-29

### Fixed

- the first platform command works with no configuration file

### Other

- *(deps)* move ureq to 3.6.1 and keep ring for TLS
- *(deps)* bump the actions group across 1 directory with 3 updates

## [0.1.3](https://github.com/ironlark-dev/ironlark-cli/compare/v0.1.2...v0.1.3) - 2026-12-25

### Added

- an account, author tokens, publish and upload to the platform, and fetch into a mod folder through a cache
- a new mod names its hooks in its code, for ironlark 0.3

### Fixed

- the options schema is the one of ironlark 0.3.0

### Other

- give each crate its own release tag pattern

## [0.1.2](https://github.com/ironlark-dev/ironlark-cli/compare/v0.1.1...v0.1.2) - 2026-11-28

### Added

- *(release)* an Arch Linux package beside the deb, rpm and apk
- deb, rpm and apk in every release, and a Nix flake that builds from source
- the zsh completion also loads from a completion directory, as packages install it
- every help page leads on, man pages for every command, and completion set up in one line
- complete commands, options and their values in bash, zsh, fish, PowerShell and elvish

### Fixed

- *(update)* replace only the copy at the guided place, refuse another user's copy, and never lose the old copy silently
- a reader that closes the pipe early ends the output quietly

### Other

- the readme and help name only the channels a release carries, and say exactly where man looks
- *(release)* build the packages, publish nowhere yet
- *(update)* the retry after a cut-short lookup is tested through the code that computes it
- *(readme)* where the usage lives, and how each shell completes

## [0.1.1](https://github.com/ironlark-dev/ironlark-cli/compare/v0.1.0...v0.1.1) - 2026-11-28

### Fixed

- *(ci)* take release notes for the tagged version, and build only for build changes

### Other

- *(deps)* bump protox from 0.9.1 to 0.10.0 in the crates group
- release v0.1.0

## [0.1.0](https://github.com/ironlark-dev/ironlark-cli/releases/tag/v0.1.0) - 2026-11-28

### Added

- create, build and check mods, and update the tool itself

### Other

- audit dependencies, keep them current, and build only what changed
- start the repository
