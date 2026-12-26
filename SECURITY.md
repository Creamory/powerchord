# Security and local access

PowerChord can change cooling, power settings and display modes. Run the desktop app as a regular user. Use [simulation](docs/GUIDE.md) to reproduce problems without hardware writes.

The [daemon](crates/powerchordd/src/main.rs) accepts local Unix socket connections. When run as root, it sets socket permissions to 0666. Its peer policy permits changes from root, the daemon owner and local UIDs of 1000 or higher except 65534. This can include accounts outside the active desktop session. Review access before using a privileged daemon on a shared host.

## Reporting a vulnerability

If GitHub offers **Report a vulnerability** in the repository's Security tab, use it for private disclosure. Otherwise, open a public issue requesting a private contact channel without sharing sensitive details. Include the affected commit, backend, privilege level and impact in the private report. Redact secrets, serial numbers, process lists and personal paths.
