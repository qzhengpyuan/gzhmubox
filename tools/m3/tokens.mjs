
import { writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

// 依赖只在生成时用，不进项目：先 npm i @material/material-color-utilities@0.3.0 到任意临时目录，
// 再 M3_PKG=<该目录>/node_modules/@material/material-color-utilities/index.js node tools/m3/tokens.mjs
const PKG = process.env.M3_PKG || "/tmp/m3gen/node_modules/@material/material-color-utilities/index.js";
const { Hct, argbFromHex, hexFromArgb, MaterialDynamicColors, SchemeMonochrome, SchemeTonalSpot, SchemeVibrant } = await import(pathToFileURL(PKG).href);

const VARIANTS = { mono: SchemeMonochrome, tonal: SchemeTonalSpot, vibrant: SchemeVibrant };

const THEMES = [
  { key: "dark",       seed: "#9aa0a6", mode: "dark",  variant: "mono",    label: "黑色（中性灰阶）" },
  { key: "paper",      seed: "#0969da", mode: "light", variant: "tonal",   label: "白色" },
  { key: "ink",        seed: "#6fb39d", mode: "dark",  variant: "tonal",   label: "墨黑" },
  { key: "sepia",      seed: "#8a6a3b", mode: "light", variant: "tonal",   label: "泛黄" },
  { key: "forest",     seed: "#2e5734", mode: "light", variant: "tonal",   label: "松绿" },
  { key: "night-blue", seed: "#3f74c9", mode: "dark",  variant: "vibrant", label: "夜蓝" },
];

const ROLES = [
  "primary", "onPrimary", "primaryContainer", "onPrimaryContainer", "inversePrimary",
  "secondary", "onSecondary", "secondaryContainer", "onSecondaryContainer",
  "tertiary", "onTertiary", "tertiaryContainer", "onTertiaryContainer",
  "error", "onError", "errorContainer", "onErrorContainer",
  "surface", "onSurface", "surfaceVariant", "onSurfaceVariant",
  "surfaceDim", "surfaceBright", "surfaceTint",
  "surfaceContainerLowest", "surfaceContainerLow", "surfaceContainer",
  "surfaceContainerHigh", "surfaceContainerHighest",
  "outline", "outlineVariant", "inverseSurface", "inverseOnSurface",
  "shadow", "scrim",
];

const kebab = (s) => s.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());

const lines = [];
lines.push("/* Material 3 颜色角色：由 tools/m3/tokens.mjs 用 @material/material-color-utilities 生成。");
lines.push("   六个主题 = 六个种子色各自的 M3 scheme；改配色改脚本里的 THEMES 再重跑，不要手改本文件。 */");
lines.push("");
lines.push(":root {");
lines.push("  --md-ref-palette-none: transparent;");
lines.push("}");
let missing = [];

for (const t of THEMES) {
  const Ctor = VARIANTS[t.variant];
  const scheme = new Ctor(Hct.fromInt(argbFromHex(t.seed)), t.mode === "dark", 0);
  lines.push("");
  lines.push("/* " + t.label + " · 种子 " + t.seed + " · " + t.mode + " · " + t.variant + " */");
  lines.push('html[data-theme="' + t.key + '"] {');
  lines.push("  color-scheme: " + t.mode + ";");
  for (const role of ROLES) {
    const dc = MaterialDynamicColors[role];
    if (!dc) { missing.push(t.key + ":" + role); continue; }
    lines.push("  --md-" + kebab(role) + ": " + hexFromArgb(dc.getArgb(scheme)) + ";");
  }
  lines.push("}");
}

writeFileSync(process.argv[2] || "/mnt/E/code/gzhmubox/ui/m3-tokens.css", lines.join("\n") + "\n");
console.log("wrote", lines.length, "lines", missing.length ? "missing: " + missing.join(",") : "");
