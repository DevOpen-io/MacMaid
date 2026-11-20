#!/bin/sh
set -eu

fail() { printf '%s\n' "$*" >&2; exit 1; }
info() { printf '%s\n' "$*"; }

[ "$(id -u)" -ne 0 ] || fail "Do not uninstall MacMaid with sudo/root."

APP="$HOME/Applications/MacMaid.app"

if command -v brew >/dev/null 2>&1; then
  if brew list --cask macmaid >/dev/null 2>&1; then
    info "MacMaid is managed by Homebrew. Use: brew uninstall --cask macmaid"
    exit 0
  fi
fi

if [ -d "$APP" ]; then
  rm -rf "$APP"
  info "Removed $APP"
else
  info "MacMaid.app was not found in ~/Applications."
fi

if [ "${1:-}" = "--purge-data" ]; then
  printf '%s' "Remove MacMaid preferences, whitelist and operation history? [y/N]: "
  read -r answer
  case "$answer" in
    y|Y|yes|YES)
      rm -rf "$HOME/.config/macmaid" "$HOME/Library/Logs/MacMaid"
      info "Removed MacMaid user data."
      ;;
    *)
      info "User data preserved."
      ;;
  esac
fi

info "MacMaid removed."
