<p align="center">
  <img src="doc/asset/logo.png" width="176" height="176" alt="hannibomb logo">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Kotlin-7F52FF?style=for-the-badge&logo=kotlin&logoColor=white&labelColor=222" alt="Kotlin">
  <img src="https://img.shields.io/badge/Android-13%2B-3DDC84?style=for-the-badge&logo=android&logoColor=white&labelColor=222" alt="Android 13+">
  <a href="https://github.com/Hanniphm/Hannibomb"><img src="https://img.shields.io/badge/Project-hannibomb-8A2BE2?style=for-the-badge&logo=github&logoColor=white&labelColor=222" alt="hannibomb project"></a>
  <a href="https://github.com/Hanniphm/Hannibomb/releases"><img src="https://img.shields.io/github/v/release/Hanniphm/Hannibomb?label=Release&style=for-the-badge&logo=github&logoColor=white&labelColor=222" alt="Latest Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/GPLv3-white?style=for-the-badge&logo=gnu&logoColor=white&label=License&labelColor=222" alt="License"></a>
</p>

## About hannibomb

An Android performance manager for rooted devices, with a native daemon, per-game profiles, telemetry, and a Compose-based control app.

Maintained by **hanni_phmm**.

> [!NOTE]
> This module is experimental. Features and tuning behavior may change between releases.

## Features

- System daemon for runtime tuning and profile management
- Per-game profiles for target FPS, refresh rates, and automated Do Not Disturb
- Telemetry and session recording for FPS, temperature, and battery metrics
- Compose manager app with an optional floating HUD overlay
- `hannibombctl` command-line utility for terminal monitoring and profile switching
- Root-backed network controls: Private DNS, latency diagnostics, kernel TCP congestion selection, IPv6 status, and native Wi-Fi XML backup/restore
- Integrated battery controls in the single HanniBomb module: automatic charge cutoff, bypass strategy, and charging-speed control

## Documentation

- [App Screenshots](doc/screenshots.md)
- [Command-Line Reference](doc/hannibombctl.md)

## Resources

- [Releases](https://github.com/Hanniphm/Hannibomb/releases)
- [Issue Tracker](https://github.com/Hanniphm/Hannibomb/issues)
- [Source Repository](https://github.com/Hanniphm/Hannibomb)

## Attribution

This edition is maintained by **hanni_phmm**. Original upstream copyright and license notices are preserved in [LICENSE](LICENSE). Selected network-control concepts and provider entries are adapted from PingPimp under MIT; details are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## License

hannibomb is open-source software licensed under [GPLv3](LICENSE).

## CPU scheduler tuning

WALT tuning is capability-gated and applies only when the running kernel exposes
`/proc/sys/walt` (commonly Qualcomm-derived kernels). It is not assumed to exist
on MediaTek, Exynos, Tensor, or Unisoc devices.

The optional Universal PELT Scheduler layer complements WALT by probing standard
Linux/Android interfaces at runtime: per-policy `schedutil` rate limits, top-app
`cpu.uclamp.min`, and legacy `schedtune` controls when present. The cgroup uclamp
interface is expressed as a percentage (for example, `12.5`), rather than the
0–1024 per-task scheduler scale. It captures original values to
`/data/adb/.config/hannibomb/universal_scheduler_backup.json` before writing,
maps performance/balance/powersave profiles to conservative values, skips missing
or unsupported kernel nodes, and restores captured values when disabled or when
the daemon shuts down cleanly. PELT and uclamp influence scheduler utilization
tracking and `schedutil` frequency selection; this is a portable,
capability-based fallback, not a promise that every OEM kernel exports every
control. See the [Linux utilization-clamping documentation](https://docs.kernel.org/scheduler/sched-util-clamp.html).
