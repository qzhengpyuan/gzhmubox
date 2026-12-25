(function () {
  if (window.__TAURI__) return;
  const on = new Date("2026-12-10T19:20:00+08:00").getTime();
  const sites = ["广医官网", "教务处", "研究生院", "学生工作部", "图书馆", "发展规划处"];
  const titles = [
    "关于2026-2027学年第一学期期末考试安排的通知",
    "2026年秋季学期选课系统开放时间公告",
    "关于开展2026年国家奖学金评审工作的通知",
    "图书馆寒假开放时间调整通知",
    "关于做好2027届毕业生图像信息采集工作的通知",
    "校园网认证系统维护公告（12月12日 00:00-06:00）",
    "第十五届大学生科研创新训练计划立项名单公示",
    "关于调整番禺校区通勤班车发车时刻的通知",
    "2026年校园文化艺术节活动安排",
    "关于开展实验室安全专项检查的通知",
    "学生宿舍用电充值系统升级说明",
    "关于2027年推荐免试研究生工作的通知"
  ];
  const rows = titles.map((t, i) => ({
    url: "https://www.gzhmu.edu.cn/news/" + (1000 + i) + ".html",
    title: t,
    site_name: sites[i % sites.length],
    day: "2026-12-0" + (9 - (i % 9)) ,
    first_seen: on - i * 3600 * 1000,
    snip: i % 3 === 0 ? "请各学院按通知要求组织报名，材料于12月20日前报送教务处，逾期不再受理。" : "",
    hits: i % 4 === 0 ? ["考试", "通知"] : [],
    has_body: i % 5 !== 4
  }));
  const data = {
    cmd_query: { ok: true, data: rows },
    cmd_stats: { ok: true, data: { total: 1486, today: 12, watched: 37, body_have: 1103, body_total: 1486, sites: 12, fetched_at: "2026-12-10 19:12" } },
    cmd_sites: { ok: true, data: sites.map((s, i) => ["site" + i, s]) },
    cmd_kw_groups: { ok: true, data: [{ name: "教务", on: true, words: ["选课", "考试", "+成绩"] }, { name: "生活", on: true, words: ["电费", "食堂", "-广告"] }] },
    cmd_cred_list: { ok: true, data: [{ service: "edu", account: "202******8", saved: true }, { service: "net", account: "202******8", saved: true }] },
    cmd_edu_status: { ok: true, data: { session: true, cookie: true, mode: "direct" } },
    cmd_net_status: { ok: true, data: { online: true, ip: "10.20.33.88", ssid: "GZHMU-Dorm", balance: 23.4 } },
    cmd_watched: { ok: true, data: rows.slice(0, 8) },
    cmd_app_info: {
      ok: true,
      data: {
        version: "0.3.1",
        tauri: "2.12.5",
        platform: "linux",
        arch: "x86_64",
        android: false,
        channel: "auto",
        channel_resolved: "direct",
        data_dir: "/home/demo/.config/gzhmubox",
        log_dir: "/home/demo/.config/gzhmubox/logs",
        db_bytes: 5013504,
        cache_files: 16,
        cache_bytes: 162000,
        build_time: "2026-12-15 01:20"
      }
    },
    cmd_log_tail: {
      ok: true,
      data: {
        lines: [
          "2026-12-15 01:18:02 I 启动 gzhmubox 0.3.1 linux x86_64 数据目录 /home/demo/.config/gzhmubox 通道 auto",
          "2026-12-15 01:18:05 I edu 成绩请求 term=2026-2027-1 38ms ok",
          "2026-12-15 01:19:12 W sso 直连探测超时，本次改走 WebVPN",
          "2026-12-15 01:19:41 I edu 课表请求 term=2026-2027-1 124ms ok",
          "2026-12-15 01:20:03 I cmd_log_tail 读取 200 行 1ms ok"
        ],
        total: 240,
        file: "/home/demo/.config/gzhmubox/logs/app-2026-12-15.log"
      }
    },
    cmd_log_export: {
      ok: true,
      data: { path: "/home/demo/.config/gzhmubox/logs/export-20261215-012203.txt", bytes: 18240, lines: 240 }
    },
    cmd_log_clear: { ok: true, data: null },
    cmd_cache_stats: {
      ok: true,
      data: {
        total_bytes: 5175504,
        cache_bytes: 162000,
        db_bytes: 5013504,
        files: 16,
        items: [
          { name: "cache-grades-all.json", bytes: 42112 },
          { name: "cache-exam-2026-1.json", bytes: 33680 },
          { name: "cache-schedule-2026-1.json", bytes: 21480 }
        ]
      }
    },
    cmd_cache_clear: {
      ok: true,
      data: { total_bytes: 5013504, cache_bytes: 0, db_bytes: 5013504, files: 0, items: [] }
    },
    cmd_check_update: {
      ok: true,
      data: {
        current: "0.3.1",
        latest: "0.4.0",
        has_update: true,
        tag: "v0.4.0",
        name: "v0.4.0",
        page_url: "https://github.com/qzhengpyuan/gzhmubox/releases/tag/v0.4.0",
        notes: "1. 设置页新增日志、环境、数据、更新、通道、关于\n2. 日志可复制与导出，排查问题时直接贴给 agent",
        published_at: "2026-12-14T10:00:00Z"
      }
    },
    cmd_channel_mode_get: { ok: true, data: "auto" }
  };
  for (const [k, v] of Object.entries(window.__M3_DEMO__ || {})) data[k] = v;
  // 场景中途换一份返回（例如把会话改成未登录），invoke 每次都查 data，改完立刻生效
  window.__M3_SET__ = (k, v) => { data[k] = v; };
  // 通道切换要回显用户选的那一项，桩里按参数改一份返回值；其余命令仍按 key 取数据。
  const reply = (cmd, args) => {
    if (cmd === "cmd_channel_mode_set") {
      const m = String((args && args.mode) || "auto");
      if (!["auto", "direct", "vpn"].includes(m)) return { ok: false, error: "通道取值不对：" + m };
      data.cmd_channel_mode_get = m;
      data.cmd_app_info = { ...data.cmd_app_info, channel: m, channel_resolved: m === "vpn" ? "vpn" : "direct" };
      return { ok: true, data: m };
    }
    if (cmd === "cmd_net_status") {
      const phase = localStorage.getItem("gzhmubox.demoNetPhase") || "online";
      const base = (data.cmd_net_status && data.cmd_net_status.data) || {};
      if (phase === "unauthed") {
        return { ok: true, data: { ...base, online: false, phase: "unauthed", message: "在校园网，但还没认证，点「登录」" } };
      }
      return { ok: true, data: { ...base, online: true, phase: "online" } };
    }
    if (cmd === "cmd_net_load") return { ok: true, data: { account: "2024142085", password: "demo", remember: true } };
    if (cmd === "cmd_net_auto_get") return { ok: true, data: localStorage.getItem("gzhmubox.netAuto") === "1" };
    if (cmd === "cmd_net_auto_set") return { ok: true, data: !!(args && args.on) };
    if (cmd === "cmd_net_login") {
      localStorage.setItem("gzhmubox.demoNetPhase", "online");
      return { ok: true, data: "登录成功" };
    }
    return data[cmd] === undefined ? { ok: false, error: "演示数据未提供", data: [] } : data[cmd];
  };
  window.__TAURI__ = {
    core: { invoke: (cmd, args) => Promise.resolve(reply(cmd, args)), convertFileSrc: (p) => p },
    event: { listen: () => Promise.resolve(() => {}) }
  };
  window.__DEMO__ = data;
})();
