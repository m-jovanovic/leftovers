# Security

Leftovers reads repositories, processes and Docker on your machine, and can run commands that remove things. These problems matter most:

- a scan that changes something or runs code from a repository
- a cleanup that runs a command other than the one shown
- a name, path or branch that gets into a command or a hand-off prompt in a way it should not

## Reporting

Please do not open a public issue. Use [Report a vulnerability](https://github.com/m-jovanovic/leftovers/security/advisories/new), which only the maintainer can see. Say how to reproduce it, on which system, and at which version or commit.

If that page does not let you report, open an issue that only asks for a private way to reach the maintainer, without any details.

## Supported versions

This is an early version. Fixes go to `main` and into the next [release](https://github.com/m-jovanovic/leftovers/releases).
