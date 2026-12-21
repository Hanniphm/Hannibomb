# Encore profile interface compatibility

HanniBomb publishes its active power state for cooperating add-on modules. The
interface follows Encore Tweaks' documented file contract:

- `current_profile`: `0` during initialization, `1` for Performance/Fast, `2`
  for the HanniBomb default Balance profile, and `3` for Powersave.
- `gameinfo`: `<package> <PID> <UID>` for an active whitelisted game, otherwise
  `NULL 0 0`.

HanniBomb's authoritative files live in
`/data/adb/.config/hannibomb/{current_profile,gameinfo}`. When Encore is not
installed or is disabled, HanniBomb also publishes the same contract under
`/data/adb/.config/encore/` so Encore-style add-ons can consume it. If the Encore
module is active, HanniBomb does not write Encore's canonical files: two daemons
must not race to own the same profile state.

The file format is based on Encore Tweaks' public add-on documentation:
https://github.com/Rem01Gaming/encore/blob/main/website/docs/guide/addon.md
