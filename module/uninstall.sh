#!/system/bin/sh
# hannibomb - Clean Uninstallation Script

export PATH="/system/bin:/system/xbin:$PATH"

ui_status() {
  echo "$1"
}

kill_process() {
  local proc_name="$1"
  local pid
  pid=$(pidof "$proc_name" 2>/dev/null || true)
  [ -z "$pid" ] && return 0

  kill -TERM "$pid" 2>/dev/null || true
  for _ in 1 2 3 4 5; do
    pidof "$proc_name" >/dev/null 2>&1 || return 0
    sleep 1
  done
  kill -KILL "$pid" 2>/dev/null || true
}

uninstall_app() {
  local pkg="$1"
  pm list packages "$pkg" 2>/dev/null | grep -q "package:$pkg" || return 0
  ui_status "Removing $pkg..."
  am force-stop "$pkg" >/dev/null 2>&1 || true
  pm uninstall "$pkg" >/dev/null 2>&1 || pm uninstall --user 0 "$pkg" >/dev/null 2>&1 || cmd package uninstall "$pkg" >/dev/null 2>&1 || true
}

cleanup_module_data() {
  ui_status "Restoring internal battery charging state..."
  if [ -f /data/adb/modules/hannibomb/battery_engine/uninstall.sh ]; then
    HANNIBOMB_BATTERY_ENGINE_DIR="/data/adb/modules/hannibomb/battery_engine" \
    HANNIBOMB_MODULE_DIR="/data/adb/modules/hannibomb" \
    HANNIBOMB_BATTERY_CONFIG_DIR="/data/adb/.config/hannibomb/battery/config" \
    HANNIBOMB_BATTERY_DATA_DIR="/data/adb/hannibomb/battery/data" \
      sh /data/adb/modules/hannibomb/battery_engine/uninstall.sh >/dev/null 2>&1 || true
  fi
  ui_status "Cleaning up socket, configs, and telemetry logs..."
  # Restore the neutral SurfaceFlinger saturation before removing config.
  service call SurfaceFlinger 1022 f 1.0 >/dev/null 2>&1 || true
  rm -f /dev/socket/hannibomb.sock
  rm -rf /data/adb/.config/hannibomb
  rm -rf /data/adb/hannibomb
  if [ ! -d /data/adb/modules/encore ] || [ -f /data/adb/modules/encore/disable ] || [ -f /data/adb/modules/encore/remove ]; then
    mkdir -p /data/adb/.config/encore
    printf '0\n' > /data/adb/.config/encore/current_profile 2>/dev/null || true
    printf 'NULL 0 0\n' > /data/adb/.config/encore/gameinfo 2>/dev/null || true
    chmod 0644 /data/adb/.config/encore/current_profile /data/adb/.config/encore/gameinfo 2>/dev/null || true
  fi

  # Clean symlinks
  rm -f /data/adb/ksu/bin/hannibomb \
        /data/adb/ap/bin/hannibomb \
        /data/adb/ksu/bin/hannibombctl \
        /data/adb/ap/bin/hannibombctl

  # Clean temp files
  rm -f /data/local/tmp/hannibomb* 2>/dev/null || true
}

main() {
  ui_status "hannibomb uninstall started. Do not reboot."

  kill_process hannibomb

  am force-stop dev.hannibomb.app 2>/dev/null || true
  am force-stop dev.hannibomb.app.debug 2>/dev/null || true

  uninstall_app dev.hannibomb.app || true
  uninstall_app dev.hannibomb.app.debug || true

  cleanup_module_data

  for sec in 3 2 1; do
    ui_status "Finishing hannibomb uninstall: ${sec}s. Do not reboot."
    sleep 1
  done

  ui_status "hannibomb uninstall complete. Safe to reboot."
  exit 0
}

main "$@"
