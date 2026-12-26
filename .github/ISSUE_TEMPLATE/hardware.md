---
name: Hardware compatibility
about: Document a laptop model or a missing device capability
---

### Model and environment

Exact model, CPU, GPU, distribution, kernel, desktop and PowerChord commit.

### What did you observe?

| Control or sensor | Expected | Observed | Simulation or hardware |
| --- | --- | --- | --- |
| | | | |

### Notes

Mention loaded vendor modules if known. Read-only observations are useful. Please omit serial numbers, usernames and full process listings.

### Power and displays, when relevant

- AC or battery, firmware profile, CPU package limits and GPU limits separately.
  Include units, driver source, allowed range, requested value and readback.
  Mark unknown or read-only values. Omit any hardware writes just for this report.
- For each affected output, include connector, resolution, advertised rates,
  requested Hz and observed Hz before and after. Mention docking, VRR, scaling
  and whether another output changed. Keep fractional refresh rates intact.
- Remove serial numbers, raw EDID, machine IDs and personal information.
