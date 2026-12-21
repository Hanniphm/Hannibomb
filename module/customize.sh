#!/system/bin/sh
# hannibomb - Module Customization / Installer Script

MODPATH="${MODPATH:-/data/adb/modules/hannibomb}"
MODULE_CONFIG="${MODULE_CONFIG:-/data/adb/.config/hannibomb}"
LOG_DIR="${LOG_DIR:-/data/adb/hannibomb}"

validate_arch() {
  case "$ARCH" in
    arm64)
      SOURCE_ARCH="aarch64"
      ;;
    *)
      ui_print "! Unsupported architecture: $ARCH (arm64-v8a / 64-bit ARM only)"
      abort
      ;;
  esac
}

validate_android_sdk() {
  local sdk
  sdk=$(getprop ro.build.version.sdk 2>/dev/null)
  case "$sdk" in
    ''|*[!0-9]*)
      ui_print "! Failed to read Android SDK level (Android 13 / API 33+ required)"
      abort
      ;;
  esac
  if [ "$sdk" -lt 33 ]; then
    ui_print "! Unsupported Android version: SDK $sdk (Android 13 / API 33+ required)"
    abort
  fi
}

print_banner() {
    ui_print
    ui_print " #  #   ##   #  #  #  #  ####  ###    ##   #   #  ### "
    ui_print " #  #  #  #  ## #  ## #   ##   #  #  #  #  ## ##  #  #"
    ui_print " ####  ####  # ##  # ##   ##   ###   #  #  # # #  ### "
    ui_print " #  #  #  #  #  #  #  #   ##   #  #  #  #  #   #  #  #"
    ui_print " #  #  #  #  #  #  #  #  ####  ###    ##   #   #  ### "
    ui_print
  ui_print "- Device: $(getprop ro.product.model) ($ARCH)"
  ui_print "- Android: $(getprop ro.build.version.release) (SDK $(getprop ro.build.version.sdk))"
}

extract_payload() {
  ui_print "- Extracting files..."
  if ! unzip -oq "$ZIPFILE" -d "$MODPATH" 2>/dev/null; then
    if command -v busybox >/dev/null 2>&1; then
      busybox unzip -oq "$ZIPFILE" -d "$MODPATH" || abort "! Extraction failed"
    else
      abort "! Extraction failed"
    fi
  fi
}

verify_sha256() {
  local target_file="$1"
  local expected_hash="$2"
  local actual_hash=""

  if command -v sha256sum >/dev/null 2>&1; then
    actual_hash=$(sha256sum "$target_file" | cut -d' ' -f1)
  elif command -v shasum >/dev/null 2>&1; then
    actual_hash=$(shasum -a 256 "$target_file" | cut -d' ' -f1)
  else
    ui_print "! sha256 tool unavailable, skipping checksum"
    return 0
  fi

  if [ "$actual_hash" != "$expected_hash" ]; then
    ui_print ""
    ui_print "! CHECKSUM MISMATCH: $(basename "$target_file")"
    ui_print "  Expected: ${expected_hash:0:16}..."
    ui_print "  Actual:   ${actual_hash:0:16}..."
    ui_print ""
    ui_print "The module file is corrupted or incomplete."
    ui_print "Download again from: https://github.com/Hanniphm/Hannibomb/releases"
    ui_print ""
    abort "! Installation aborted (integrity check failed)"
  fi
}

verify_binaries() {
  ui_print "- Verifying binary integrity..."
  local checksums_file="$LIBS_DIR/checksums.sha256"
  local daemon_sha="$LIBS_DIR/hannibomb.sha256"

  if [ -f "$checksums_file" ]; then
    local expected_daemon_sha expected_cli_sha
    expected_daemon_sha=$(grep "hannibomb$" "$checksums_file" | cut -d' ' -f1)
    [ -n "$expected_daemon_sha" ] && verify_sha256 "$DAEMON_SRC" "$expected_daemon_sha"

    if [ -f "$CLI_SRC" ]; then
      expected_cli_sha=$(grep "hannibombctl$" "$checksums_file" | cut -d' ' -f1)
      [ -n "$expected_cli_sha" ] && verify_sha256 "$CLI_SRC" "$expected_cli_sha"
    fi
    ui_print "  SHA256 checksums verified"
  elif [ -f "$daemon_sha" ]; then
    local expected_daemon_sha
    expected_daemon_sha=$(cut -d' ' -f1 "$daemon_sha")
    [ -n "$expected_daemon_sha" ] && verify_sha256 "$DAEMON_SRC" "$expected_daemon_sha"
    ui_print "  SHA256 checksum verified"
  fi
}

deploy_binaries() {
  mkdir -p "$MODPATH/system/bin" "$MODPATH/system/etc/hannibomb"
  cp -f "$DAEMON_SRC" "$MODPATH/system/bin/hannibomb"
  chmod 0755 "$MODPATH/system/bin/hannibomb"

  HAS_CLI=false
  if [ -f "$CLI_SRC" ]; then
    cp -f "$CLI_SRC" "$MODPATH/system/bin/hannibombctl"
    chmod 0755 "$MODPATH/system/bin/hannibombctl"
    HAS_CLI=true
  fi
}

install_manager_app() {
  if [ -f "$USER_APP_SRC" ] && command -v pm >/dev/null 2>&1; then
    ui_print "- Installing hannibomb Manager..."
    pm install -r -d -g "$USER_APP_SRC" >/dev/null 2>&1 || ui_print "! Manager install skipped"
  fi
}

migrate_legacy_auriya() {
  local legacy_module="/data/adb/modules/auriya"
  local legacy_config="/data/adb/.config/auriya"
  local legacy_logs="/data/adb/auriya"

  if [ ! -d "$legacy_module" ] && [ ! -d "$legacy_config" ] && [ ! -d "$legacy_logs" ]; then
    return 0
  fi

  ui_print "- Migrating legacy module data to hannibomb..."
  mkdir -p "$MODULE_CONFIG" "$LOG_DIR"

  # Stop the old daemon before switching its socket and filesystem paths.
  local old_pids
  old_pids=$(pidof auriya 2>/dev/null || true)
  if [ -n "$old_pids" ]; then
    kill -TERM $old_pids 2>/dev/null || true
    sleep 2
    kill -KILL $old_pids 2>/dev/null || true
  fi
  rm -f /dev/socket/auriya.sock

  # Preserve module configuration without overwriting settings already created
  # under the new identity.
  for cfg in settings.toml gamelist.toml blacklist.toml color_display.conf; do
    if [ -f "$legacy_config/$cfg" ] && [ ! -f "$MODULE_CONFIG/$cfg" ]; then
      cp -p "$legacy_config/$cfg" "$MODULE_CONFIG/$cfg" || abort "! Failed to migrate $cfg"
    fi
  done
  if [ -d "$legacy_logs" ]; then
    for old_log in daemon.log crash.log boot_error.log; do
      if [ -f "$legacy_logs/$old_log" ] && [ ! -f "$LOG_DIR/$old_log" ]; then
        cp -p "$legacy_logs/$old_log" "$LOG_DIR/$old_log" 2>/dev/null || true
      fi
    done
  fi

  # Ask the module manager to retire the old identity. Its installed removal
  # script owns cleanup of the old directories and the old Android package.
  if [ -d "$legacy_module" ]; then
    touch "$legacy_module/remove"
  fi
}

migrate_legacy_manager_data() {
  local old_data="/data/user/0/dev.auriya.app"
  local new_data="/data/user/0/dev.hannibomb.app"
  local owner

  [ -d "$old_data" ] || old_data="/data/data/dev.auriya.app"
  [ -d "$new_data" ] || new_data="/data/data/dev.hannibomb.app"
  [ -d "$old_data" ] && [ -d "$new_data" ] || return 0

  owner=$(stat -c '%u:%g' "$new_data" 2>/dev/null)
  case "$owner" in
    *[!0-9:]*|:*|*:) ui_print "! Could not determine hannibomb app-data owner; app preferences were not migrated"; return 0 ;;
  esac

  ui_print "- Preserving legacy manager preferences..."
  # Copy only user data, never APK code, cache, or compiled artifacts. Existing
  # hannibomb files win so a prior migration can be safely re-run.
  for data_dir in shared_prefs databases files no_backup; do
    local src_dir="$old_data/$data_dir"
    local dst_dir="$new_data/$data_dir"
    [ -d "$src_dir" ] || continue
    mkdir -p "$dst_dir"
    find "$src_dir" -type f 2>/dev/null | while IFS= read -r src_file; do
      relative="${src_file#"$src_dir"/}"
      dst_file="$dst_dir/$relative"
      if [ ! -e "$dst_file" ]; then
        mkdir -p "$(dirname "$dst_file")"
        cp -p "$src_file" "$dst_file" 2>/dev/null || true
      fi
    done
    chown -R "$owner" "$dst_dir" 2>/dev/null || true
    restorecon -RF "$dst_dir" 2>/dev/null || true
  done
}

setup_configs() {
  mkdir -p "$MODULE_CONFIG" "$LOG_DIR"
  chmod 0755 "$MODULE_CONFIG" "$LOG_DIR"

  local config_src="$MODPATH"
  if [ -d "$MODPATH/config" ]; then
    config_src="$MODPATH/config"
  elif [ -d "$MODPATH/toml" ]; then
    config_src="$MODPATH/toml"
  fi

  for cfg in settings.toml gamelist.toml blacklist.toml; do
    if [ ! -f "$MODULE_CONFIG/$cfg" ] && [ -f "$config_src/$cfg" ]; then
      mv "$config_src/$cfg" "$MODULE_CONFIG/$cfg"
    fi
  done

  rm -rf "$MODPATH/config" "$MODPATH/toml"
  rm -f "$MODPATH/settings.toml" "$MODPATH/gamelist.toml" "$MODPATH/blacklist.toml"
}

setup_symlinks() {
  local perm_modpath="/data/adb/modules/hannibomb"
  for bin_dir in /data/adb/ksu/bin /data/adb/ap/bin; do
    if [ -d "$bin_dir" ]; then
      ln -sf "$perm_modpath/system/bin/hannibomb" "$bin_dir/hannibomb"
      [ "$HAS_CLI" = true ] && ln -sf "$perm_modpath/system/bin/hannibombctl" "$bin_dir/hannibombctl"
    fi
  done
}

set_permissions_and_sepolicy() {
  set_perm_recursive "$MODPATH" 0 0 0755 0644
  set_perm "$MODPATH/service.sh" 0 0 0755
  [ -f "$MODPATH/bin/battery_control.sh" ] && set_perm "$MODPATH/bin/battery_control.sh" 0 0 0755
  [ -f "$MODPATH/battery_engine/service.sh" ] && set_perm "$MODPATH/battery_engine/service.sh" 0 0 0755
  [ -f "$MODPATH/battery_engine/uninstall.sh" ] && set_perm "$MODPATH/battery_engine/uninstall.sh" 0 0 0755
  [ -d "$MODPATH/battery_engine/bin" ] && set_perm_recursive "$MODPATH/battery_engine/bin" 0 0 0755 0644
  [ -d "$MODPATH/battery_engine/bin" ] && find "$MODPATH/battery_engine/bin" -maxdepth 1 -type f -name '*.sh' -exec chmod 0755 {} \; 2>/dev/null || true
  [ -d "$MODPATH/battery_engine/bin/lib" ] && find "$MODPATH/battery_engine/bin/lib" -type f -name '*.sh' -exec chmod 0644 {} \; 2>/dev/null || true
  [ -d "$MODPATH/battery_engine/config" ] && set_perm_recursive "$MODPATH/battery_engine/config" 0 0 0755 0644
  set_perm "$MODPATH/system/bin/hannibomb" 0 0 0755
  [ "$HAS_CLI" = true ] && set_perm "$MODPATH/system/bin/hannibombctl" 0 0 0755
  [ -f "$MODPATH/action.sh" ] && set_perm "$MODPATH/action.sh" 0 0 0755
  [ -f "$MODPATH/uninstall.sh" ] && set_perm "$MODPATH/uninstall.sh" 0 0 0755
  mkdir -p "$MODULE_CONFIG" "$LOG_DIR"
  chown 0:0 "$MODULE_CONFIG" "$LOG_DIR" 2>/dev/null || true
  chmod 0755 "$MODULE_CONFIG" "$LOG_DIR" 2>/dev/null || true

  local rule_file="$MODPATH/sepolicy.rule"
  if [ -f "$rule_file" ]; then
    if [ -x /data/adb/ksu/bin/ksud ]; then
      /data/adb/ksu/bin/ksud sepolicy apply "$rule_file" >/dev/null 2>&1 || true
    elif [ -x /data/adb/ksud ]; then
      /data/adb/ksud sepolicy apply "$rule_file" >/dev/null 2>&1 || true
    elif command -v ksud >/dev/null 2>&1; then
      ksud sepolicy apply "$rule_file" >/dev/null 2>&1 || true
    elif command -v magiskpolicy >/dev/null 2>&1; then
      magiskpolicy --live --apply "$rule_file" >/dev/null 2>&1 || true
    elif [ -x /data/adb/ap/bin/magiskpolicy ]; then
      /data/adb/ap/bin/magiskpolicy --live --apply "$rule_file" >/dev/null 2>&1 || true
    elif [ -x /data/adb/magisk/magiskpolicy ]; then
      /data/adb/magisk/magiskpolicy --live --apply "$rule_file" >/dev/null 2>&1 || true
    fi
  fi
}

# Install the battery controller as part of HanniBomb (single module only).
setup_battery_engine() {
  local engine_dir="$MODPATH/battery_engine"
  local cfg_dir="/data/adb/.config/hannibomb/battery/config"
  local data_dir="/data/adb/hannibomb/battery/data"
  local old_qsc="/data/adb/modules/QSC_Battery"
  local old_pid=""
  local cfg

  [ -d "$engine_dir/bin" ] || abort "! Internal battery engine payload is missing"
  mkdir -p "$cfg_dir" "$data_dir" || abort "! Cannot create HanniBomb battery directories"
  chmod 0755 "$cfg_dir" "$data_dir" 2>/dev/null || true

  # Preserve the working QSC user configuration, but not its running state or
  # stale lock/stop latches. The QSC module is removed after a successful copy.
  if [ -d "$old_qsc" ]; then
    ui_print "- Migrating charging configuration from the installed QSC module..."
    old_pid="$(cat "$old_qsc/data/service_pid" 2>/dev/null | tr -d ' \r\n')"
    case "$old_pid" in
      ''|*[!0-9]*) ;;
      *)
        kill -TERM "$old_pid" 2>/dev/null || true
        for _ in 1 2 3 4 5; do
          kill -0 "$old_pid" 2>/dev/null || break
          sleep 1
        done
        kill -KILL "$old_pid" 2>/dev/null || true
        ;;
    esac
    # Restore any old hardware bypass/charge-switch snapshots before removing
    # the old module. The copied config can then be reapplied by HanniBomb's
    # own service on the next boot if those options were enabled.
    if [ -f "$old_qsc/bin/common.sh" ]; then
      # Force the legacy engine to read its own config/data directories while
      # restoring the hardware state it previously owned.
      MODDIR="$old_qsc"
      QSC_CONFIG_DIR="$old_qsc/config"
      QSC_DATA_DIR="$old_qsc/data"
      QSC_ASSET_DIR="$old_qsc/assets"
      export MODDIR QSC_CONFIG_DIR QSC_DATA_DIR QSC_ASSET_DIR
      . "$old_qsc/bin/common.sh" >/dev/null 2>&1 || true
      type qsc_bypass_hw_off >/dev/null 2>&1 && qsc_bypass_hw_off >/dev/null 2>&1 || true
      type qsc_bypass_oplus_off >/dev/null 2>&1 && qsc_bypass_oplus_off >/dev/null 2>&1 || true
      if [ -f "$old_qsc/data/power_switch" ]; then
        type qsc_restore_switches_from_list >/dev/null 2>&1 && qsc_restore_switches_from_list >/dev/null 2>&1 || true
        type qsc_restore_mca_charge >/dev/null 2>&1 && qsc_restore_mca_charge >/dev/null 2>&1 || true
      fi
      unset MODDIR QSC_CONFIG_DIR QSC_DATA_DIR QSC_ASSET_DIR
      unset BINDIR LIBDIR CONFDIR DATADIR ASSETDIR CONF POWER_CONF NOTIFY_CONF CURRENT_CONF
    fi
    # Copy user configuration BEFORE invoking QSC's own cleanup, so migration
    # remains safe even if a future QSC uninstaller removes module-local config.
    for cfg in config.conf current.json power.conf notify.conf; do
      if [ -f "$old_qsc/config/$cfg" ] && [ ! -f "$cfg_dir/$cfg" ]; then
        cp -p "$old_qsc/config/$cfg" "$cfg_dir/$cfg" || abort "! Failed to migrate QSC $cfg"
      fi
    done
    # current.json is optional in some QSC installs where the current-control
    # component was not selected. HanniBomb supplies its own safe default below.
    [ -f "$cfg_dir/config.conf" ] || abort "! Charging configuration migration failed"
    # Reuse the original idempotent cleanup for QSC's auxiliary workers and its
    # external hot-update artifacts. No QSC app/module service remains active.
    [ -f "$old_qsc/uninstall.sh" ] && sh "$old_qsc/uninstall.sh" >/dev/null 2>&1 || true
  # The HanniBomb UI replaces QSC's manager-description worker; the embedded
  # shell loop does not depend on a separate QSC native daemon.
  MODDIR="$engine_dir" QSC_CONFIG_DIR="$cfg_dir" QSC_DATA_DIR="$data_dir" QSC_ASSET_DIR="$engine_dir/assets" \
    sh "$engine_dir/bin/qsc.sh" config set description_enable 0 >/dev/null 2>&1 || true
  MODDIR="$engine_dir" QSC_CONFIG_DIR="$cfg_dir" QSC_DATA_DIR="$data_dir" QSC_ASSET_DIR="$engine_dir/assets" \
    sh "$engine_dir/bin/qsc.sh" config set native_daemon 0 >/dev/null 2>&1 || true
    # Do not copy old data/power_switch or service locks: HanniBomb starts with
    # a fresh worker state after the old QSC process and latches are restored.
    touch "$old_qsc/remove" || abort "! Could not schedule old QSC module removal"
    ui_print "- Existing QSC configuration migrated; old QSC module marked for removal on reboot."
  fi

  for cfg in config.conf current.json power.conf notify.conf; do
    if [ ! -f "$cfg_dir/$cfg" ] && [ -f "$engine_dir/config/$cfg" ]; then
      cp -p "$engine_dir/config/$cfg" "$cfg_dir/$cfg" || abort "! Failed to install default battery config: $cfg"
    fi
  done
  [ -f "$cfg_dir/config.conf" ] && [ -f "$cfg_dir/current.json" ] || abort "! Internal battery configuration is incomplete"

  mkdir -p "$MODPATH/bin"
  chmod 0755 "$MODPATH/bin/battery_control.sh" "$engine_dir/service.sh" "$engine_dir/uninstall.sh" 2>/dev/null || true
  find "$engine_dir/bin" -type f -name '*.sh' -exec chmod 0755 {} \; 2>/dev/null || true
  find "$engine_dir/bin/lib" -type f -name '*.sh' -exec chmod 0644 {} \; 2>/dev/null || true
  chmod 0755 "$engine_dir/bin/qsc.sh" "$engine_dir/bin/qsc_switch.sh" \
    "$engine_dir/bin/list_switch.sh" "$engine_dir/bin/list_current.sh" \
    "$engine_dir/bin/detect_device.sh" "$engine_dir/bin/qsc_status.sh" 2>/dev/null || true
  ui_print "- HanniBomb internal Auto-Cut / Bypass / Charging Speed Control installed."
}

# Main Installer Entry Point
validate_arch
validate_android_sdk
print_banner
extract_payload

LIBS_DIR="$MODPATH/libs/$SOURCE_ARCH"
DAEMON_SRC="$LIBS_DIR/hannibomb"
CLI_SRC="$LIBS_DIR/hannibombctl"
USER_APP_SRC="$MODPATH/libs/app/hannibomb-app.apk"

[ ! -f "$DAEMON_SRC" ] && abort "! Daemon binary not found for $SOURCE_ARCH"

verify_binaries
deploy_binaries
migrate_legacy_auriya
install_manager_app
migrate_legacy_manager_data
setup_configs
setup_battery_engine
setup_symlinks
set_permissions_and_sepolicy
rm -rf "$MODPATH/libs"

ui_print "- Installation complete"
