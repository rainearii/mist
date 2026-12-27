# Reporting a security problem

Please report it privately: on the GitHub page of this repository open
**Security → Report a vulnerability**. Do not open a public issue for it.

Useful to include:

- the build number (`mist --portable-status` prints it) and your system
- what an attacker controls: the game server, a package, a map, a link
- the steps or a small recording that shows it

Remove passwords and private chat from logs and recordings first.

Only the newest release gets fixes.

## What counts

A game server, a downloaded map or a web page should never be able to run
programs, read your files or see your password. If one can, that is a security
problem.

Packages and scripts are different. They run Lua with access to your files, as
in Mudlet, so install only the ones you trust. A way for a package to run before
you confirm it is still a security problem.

The [login and recording review](docs/security-audit.md) describes the current
protections.
