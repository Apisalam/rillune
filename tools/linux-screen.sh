# For the scripts beside it that look at the old full window (`--full`): where it is drawn.
# A screen of its own, so that nothing appears before whoever sits here and it runs where nobody
# does; HERE=1 shows it on this desktop instead. Muted, and away from the tray and the media keys.
# That window needs a Vulkan driver, for which Mesa's own (mesa-vulkan-drivers) is enough.
# It opens only in a library whose saved design is Columns; in any other the new window opens and
# these scripts wait in vain. verify-linux.sh and measure-linux.sh are the ones for the new window.
export RILLUNE_MUTE=1 RILLUNE_NO_SYSTEM=1
if [ -z "${HERE:-}" ] && [ -z "${RILLUNE_INSIDE:-}" ]; then
  command -v xvfb-run > /dev/null || { echo "xvfb-run is missing (the package xvfb); HERE=1 uses this desktop"; exit 1; }
  unset DISPLAY WAYLAND_DISPLAY XDG_SESSION_TYPE
  export RILLUNE_INSIDE=1
  exec xvfb-run -a -s "-screen 0 1920x1200x24 -nolisten tcp" bash "tools/${0##*/}" "$@"
fi
