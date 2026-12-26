# Security and local access

PowerChord can change cooling, power settings and display modes. Run the desktop app as a regular user. Use [simulation](docs/GUIDE.md) to reproduce problems without hardware writes.

## Who may change what

The system daemon runs as root. Any local user can connect to its socket, and every request is checked:

| Caller | Settings | Snapshot |
| --- | --- | --- |
| Root, or the user the daemon runs as | All | Full |
| User with an active local session: has a seat, is not remote, not a login screen | All | Full. May stop only processes running entirely as themselves |
| Everybody else: SSH, background, switched away | None | Sensor values without process names, reasons or warnings |

- The answer comes from logind or elogind. If it fails or takes too long, the request is refused.
- Without logind, members of a `powerchord` group may change settings. PowerChord never creates that group.
- The same rules apply to both D-Bus names. Profile holds end when their owner disconnects or is no longer entitled.
- The system configuration must be a regular file owned by root that nobody else can write. Otherwise the daemon starts with defaults, says so and leaves the file alone.
- Clients refuse a daemon that runs neither as root nor as themselves.

The [service unit](packaging/systemd/powerchordd.service) lists its sandbox settings and why some are absent. The process still runs as root with access to `/sys`, so treat a flaw in it as a flaw in a root service.

## What has not been established

The access rules are covered by tests with a private D-Bus and a simulated logind, and by code review. Nobody has done a penetration test. The sandbox has not been exercised on a running system with the NVIDIA driver.

## Reporting a vulnerability

If GitHub offers **Report a vulnerability** in the repository's Security tab, use it for private disclosure. Otherwise, open a public issue requesting a private contact channel without sharing sensitive details. Include the affected commit, backend, privilege level and impact in the private report. Redact secrets, serial numbers, process lists and personal paths.
