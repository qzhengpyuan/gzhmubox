#!/usr/bin/env bash
# 从 icons/app-icon.svg 重新生成桌面与 Android 全套图标。
# 改图标只改 SVG，然后跑本脚本，不要手改 gen/android 里的 PNG。
set -euo pipefail
cd "$(dirname "$0")/.."

for bin in inkscape cargo; do
  command -v "$bin" >/dev/null || { echo "缺少 $bin" >&2; exit 1; }
done

SVG=icons/app-icon.svg
SVG_ROUND=icons/app-icon-round.svg
SVG_FG=icons/app-icon-fg.svg
RES=gen/android/app/src/main/res

# 1024 桌面主图；cargo tauri icon 会生成 icons/*.png|ico|icns 和 Android legacy mipmap
rm -f /tmp/gzhmubox-icon-1024.png
inkscape "$SVG" -o /tmp/gzhmubox-icon-1024.png -w 1024 -h 1024
cp /tmp/gzhmubox-icon-1024.png icons/icon.png
cargo tauri icon icons/icon.png

# 覆盖 Tauri 默认图标：legacy 每密度、圆角/圆形、自适应前景
gen_legacy() { # $1 svg  $2 dir  $3 px
  inkscape "$1" -o "$RES/mipmap-$2/ic_launcher.png" -w "$3" -h "$3"
}
gen_round() { # $1 dir  $2 px
  inkscape "$SVG_ROUND" -o "$RES/mipmap-$1/ic_launcher_round.png" -w "$2" -h "$2"
}
gen_fg() { # $1 dir  $2 px
  inkscape "$SVG_FG" -o "$RES/mipmap-$1/ic_launcher_foreground.png" -w "$2" -h "$2"
}

gen_legacy "$SVG" mdpi 48;      gen_round mdpi 48;      gen_fg mdpi 108
gen_legacy "$SVG" hdpi 72;      gen_round hdpi 72;      gen_fg hdpi 162
gen_legacy "$SVG" xhdpi 96;     gen_round xhdpi 96;     gen_fg xhdpi 216
gen_legacy "$SVG" xxhdpi 144;   gen_round xxhdpi 144;   gen_fg xxhdpi 324
gen_legacy "$SVG" xxxhdpi 192;  gen_round xxxhdpi 192;  gen_fg xxxhdpi 432

# Tauri 生成的默认分层（机器人/绿色网格）不再使用，删掉避免误读
rm -f "$RES/drawable/ic_launcher_background.xml" "$RES/drawable-v24/ic_launcher_foreground.xml"

# 自适应图标：API 26+ 走这里，前景 108dp 安全区内 60%
mkdir -p "$RES/mipmap-anydpi-v26"
for name in ic_launcher ic_launcher_round; do
  cat > "$RES/mipmap-anydpi-v26/$name.xml" <<'XML'
<?xml version="1.0" encoding="utf-8"?>
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
    <monochrome android:drawable="@mipmap/ic_launcher_foreground" />
</adaptive-icon>
XML
done

# 自适应背景色（与 icons/app-icon.svg 的底色保持一致）。
# Tauri 会生成 values/ic_launcher_background.xml，直接改它；colors.xml 里同名色会重复编译。
cat > "$RES/values/ic_launcher_background.xml" <<'XML'
<?xml version="1.0" encoding="utf-8"?>
<resources>
  <color name="ic_launcher_background">#12203A</color>
</resources>
XML
sed -i '/<color name="ic_launcher_background">/d' "$RES/values/colors.xml"

rm -f /tmp/gzhmubox-icon-1024.png
echo "图标已生成：icons/icon.png + gen/android .../res/mipmap-*"
