# Embedded HanniBomb battery engine

This directory is installed under `module/battery_engine/` as an internal component
of the existing HanniBomb Magisk module. It is not a standalone Magisk module and
contains no separate installer identity.

The original QSC-derived decision engine provides Auto-Cut, current limiting,
hardware/OPLUS bypass detection, temperature safeguards, and charging-node restore
logic. HanniBomb supplies the module lifecycle, persistent configuration, and
Compose configuration screen.

Configuration lives in `/data/adb/.config/hannibomb/battery/config/`; runtime state
and logs live in `/data/adb/hannibomb/battery/data/`. Only the charging decision
loop and the required helper scripts are started by HanniBomb. The original QSC
standalone service and installer are not included.

See `docs/SOURCE_NOTICE_BATTERY_ENGINE.md` in the target HanniBomb checkout for
source attribution and the permission record.

`module.prop` inside this directory is internal engine metadata only. Because it is nested under `module/battery_engine/`, Magisk/KernelSU/APatch do not register it as a separate module. HanniBomb remains the sole installed module.
