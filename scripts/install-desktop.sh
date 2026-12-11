#!/bin/bash
# 把桌面入口和图标装进当前用户目录。
# Wayland 没有“给窗口设图标”这回事：合成器按窗口 app_id 找同名 .desktop，
# 再从 Icon= 指定的图标名解析图案。直接跑 target/release/gzhmubox 时这两样都没有，
# 任务栏就只能画系统默认图标。
set -euo pipefail

DIR="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$DIR/target/release/gzhmubox"
if [ ! -x "$BIN" ]; then
  echo "先构建：cd $DIR && cargo build --release" >&2
  exit 1
fi

ICONS="$HOME/.local/share/icons/hicolor"
APPS="$HOME/.local/share/applications"
install -d "$APPS" "$ICONS/scalable/apps"
for pair in "32:32x32.png" "64:64x64.png" "128:128x128.png" "256:128x128@2x.png" "512:icon.png"; do
  size="${pair%%:*}"
  file="${pair#*:}"
  install -Dm644 "$DIR/icons/$file" "$ICONS/${size}x${size}/apps/gzhmubox.png"
done
install -Dm644 "$DIR/icons/app-icon.svg" "$ICONS/scalable/apps/gzhmubox.svg"

write_entry() {
  local path="$1" hidden="$2"
  cat > "$path" <<EOF
[Desktop Entry]
Type=Application
Name=广医box
GenericName=广医box
Comment=全校通知聚合、门户与校园网工具
Exec="$DIR/run.sh"
Icon=gzhmubox
Terminal=false
Categories=Utility;
StartupWMClass=gzhmubox
NoDisplay=$hidden
EOF
}

# 菜单里只留一个入口；另一份只是给合成器按 app_id 找图标用。
write_entry "$APPS/gzhmubox.desktop" false
write_entry "$APPS/cn.gzmu.gzhmubox.desktop" true

gtk-update-icon-cache -f -t "$ICONS" >/dev/null 2>&1 || true
update-desktop-database "$APPS" >/dev/null 2>&1 || true

echo "已安装：$APPS/gzhmubox.desktop"
echo "图标目录：$ICONS"
echo "重启 gzhmubox 后生效（已开着的窗口要关掉重开）。"
