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
    cmd_watched: { ok: true, data: rows.slice(0, 8) }
  };
  for (const [k, v] of Object.entries(window.__M3_DEMO__ || {})) data[k] = v;
  // 场景中途换一份返回（例如把会话改成未登录），invoke 每次都查 data，改完立刻生效
  window.__M3_SET__ = (k, v) => { data[k] = v; };
  window.__TAURI__ = {
    core: { invoke: (cmd) => Promise.resolve(data[cmd] === undefined ? { ok: false, error: "演示数据未提供", data: [] } : data[cmd]), convertFileSrc: (p) => p },
    event: { listen: () => Promise.resolve(() => {}) }
  };
  window.__DEMO__ = data;
})();