
// 从本机 ~/.config/gzhmubox 的缓存里拼一份演示数据，供 tools/preview 截图用。
// 落点固定 /tmp/gz-demo.json（含本人成绩与学籍，不提交、不外传）。
import { readFileSync, writeFileSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const DIR = join(homedir(), ".config/gzhmubox");
const inner = (name) => {
  const j = JSON.parse(readFileSync(join(DIR, name), "utf8"));
  return j && typeof j === "object" && "data" in j ? j.data : j;
};

const map = {};
// 后端薄壳两种形状：{ok,data:<payload>} 与 {ok,data:{data:<payload>,cached,cached_at}}
const flat = (cmd, name) => { try { map[cmd] = { ok: true, data: inner(name) }; } catch (_) {} };
const nested = (cmd, name) => {
  try {
    const payload = inner(name);
    map[cmd] = { ok: true, data: { data: payload && payload.data !== undefined ? payload.data : payload, cached: true, cached_at: "2026-12-10 16:00" } };
  } catch (_) {}
};

nested("cmd_edu_grades", "cache-grades-all.json");
nested("cmd_edu_profile", "cache-profile-all.json");
nested("cmd_edu_exams", "cache-exams-2026-2027-1.json");
flat("cmd_edu_personal", "cache-personal-all.json");
flat("cmd_edu_timetable", "cache-schedule-2026-2027-1.json");
flat("cmd_edu_progress", "cache-progress-2026-2027-1.json");
for (const f of readdirSync(DIR)) if (f.startsWith("cache-xk-")) flat("cmd_xk_list", f);

writeFileSync("/tmp/gz-demo.json", JSON.stringify(map));
console.log("demo cmds:", Object.keys(map).join(","));
