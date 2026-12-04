#!/bin/bash
# 广医信息盒 —— 启动脚本
#
# 桌面会话下直接跟随当前会话（Wayland 就走 Wayland，X11 就走 X11）；
# 只有在没有 Wayland 的环境（Xvfb/虚拟屏、纯 X11 会话）才强制 X11。
export GTK_A11Y=none
if [ -n "${WAYLAND_DISPLAY:-}" ] && [ "${XDG_SESSION_TYPE:-}" = "wayland" ]; then
  :
else
  export GDK_BACKEND=x11
  export WEBKIT_DISABLE_COMPOSITING_MODE=1
  unset WAYLAND_DISPLAY
fi
DIR="$(cd "$(dirname "$0")" && pwd)"
BIN=""
if [ -x "$DIR/target/release/gzhmubox" ]; then
  BIN="$DIR/target/release/gzhmubox"
elif [ -x "$DIR/target/debug/gzhmubox" ]; then
  BIN="$DIR/target/debug/gzhmubox"
else
  echo "还没编译：先在 $DIR 执行 cargo build --release" >&2
  exit 1
fi

# 单实例插件是全局锁：若已有实例在“另一块屏”上跑，新进程只会把参数转过去然后退出，
# 用户这边看起来就是“双击没反应”。提前说清楚，别让人猜。
for pid in $(pgrep -f "^${BIN//./\\.}( |$)" 2>/dev/null); do
  [ "$pid" = "$$" ] && continue
  other_display=$(tr '\0' '\n' < "/proc/$pid/environ" 2>/dev/null | sed -n 's/^DISPLAY=//p')
  if [ -n "${DISPLAY:-}" ] && [ -n "$other_display" ] && [ "$other_display" != "$DISPLAY" ]; then
    echo "gzhmubox 已在另一个显示器上运行：PID $pid（DISPLAY=$other_display）。" >&2
    echo "请在那边退出，或执行 kill $pid 后再启动。" >&2
    exit 2
  fi
done

exec "$BIN" "$@"
