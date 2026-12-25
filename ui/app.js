// 广医信息盒 —— 前端逻辑
// 通过 window.__TAURI__ 调后端（withGlobalTauri 打开后才有）

// 全局错误兜底：任何未捕获异常都显示到状态栏，否则在虚拟屏上看不到 console
window.addEventListener("error", (e) => {
  const el = document.getElementById("st-left");
  if (el) el.textContent = "JS 错误：" + (e.message || e.error);
});
window.addEventListener("unhandledrejection", (e) => {
  const el = document.getElementById("st-left");
  if (el) el.textContent = "未处理异常：" + (e.reason && (e.reason.message || e.reason));
});

const invoke = (cmd, args = {}) => {
  if (!window.__TAURI__) throw new Error("Tauri API 未注入（withGlobalTauri 没开？）");
  return window.__TAURI__.core.invoke(cmd, args);
};
const listen = (evt, cb) => {
  try {
    return window.__TAURI__.event.listen(evt, cb).catch(() => null);
  } catch (_) {
    return Promise.resolve(null);
  }
};
const IS_ANDROID = /Android/i.test(navigator.userAgent);

const state = {
  selUrl: null,
  tab: "watch",      // 消息区当前视图：watch | all
  sec: "msg",        // 当前大区：msg | svc | net
  portalReady: false,
  footL: "就绪",
  footR: "",
  rows: [],
  detailUrl: "",
  busy: 0,
};

const $ = (id) => document.getElementById(id);
const el = {
  q: $("q"), days: $("days"), site: $("site"),
  btnRefresh: $("btn-refresh"), scope: $("scope"),
  rows: $("rows"), empty: $("empty"), listwrap: $("listwrap"),
  kws: $("kws"),
  detail: $("detail"), dTitle: $("d-title"), dBody: $("d-body"),
  stLeft: $("st-left"), stRight: $("st-right"),
  progress: $("progress"), bar: $("bar"),
  bWatch: $("b-watch"),
  btnCloseDetail: $("btn-close-detail"),
  btnBackDetail: $("btn-back-detail"),
  msgpane: $("msgpane"),
  dAttach: $("d-attach"),
  dAttachList: $("d-attach-list"),
  btnOpenWeb: $("btn-open-web"),
  btnSaveKw: $("btn-save-kw"),
  btnResetKw: $("btn-reset-kw"),
  btnAddKw: $("btn-add-kw-group"),
  kwGroups: $("kw-groups"),
  btnSettings: $("btn-settings"),
  tbTitle: $("tb-title"),
  secHome: $("sec-home"),
  secMsg: $("sec-msg"), secSvc: $("sec-svc"), secNet: $("sec-net"),
  secCard: $("sec-card"),
  secSettings: $("sec-settings"),
};

// ---------- 工具 ----------
function busy(on, text) {
  if (on) {
    state.busy++;
    el.progress.hidden = false;
    if (text) setStatus(text);
  } else {
    state.busy = Math.max(0, state.busy - 1);
    if (state.busy === 0) el.progress.hidden = true;
  }
  const disable = state.busy > 0;
  el.btnRefresh.disabled = disable;
}

// 状态栏：抓取进度优先显示，加载消息不覆盖抓取提示
// 底部状态栏是消息区的信息（条数 / 库内统计），别的区不显示它
function setStatus(text, kind = "info") {
  if (state.fetching && kind === "load") return;   // 抓取中，加载消息让位
  state.footL = text;
  if (state.sec === "msg") el.stLeft.textContent = text;
}

function applyFoot() {
  const on = state.sec === "msg";
  el.stLeft.textContent = on ? (state.footL || "就绪") : "";
  el.stRight.textContent = on ? (state.footR || "") : "";
}

function esc(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;").replace(/</g, "&lt;")
    .replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&#39;");
}

// ---------- 区头统一的「状态胶囊 / 更新时间」----------
// 四个区的区头共用一个形状：胶囊显示状态，灰字显示这次数据是什么时候拿的。
function setPill(id, state, text) {
  const box = $(id);
  if (!box) return;
  box.classList.remove("ok", "warn", "bad");
  if (state) box.classList.add(state);
  const t = box.querySelector(".txt");
  if (t) t.textContent = text; else box.textContent = text;
}

function stampNow(id, note) {
  const box = $(id);
  if (!box) return;
  const d = new Date();
  const hm = String(d.getHours()).padStart(2, "0") + ":" + String(d.getMinutes()).padStart(2, "0");
  box.textContent = "更新于 " + hm + (note ? " · " + note : "");
}

// 三态块：加载中 / 空 / 出错（带重试）。出错必须能一键重试，不靠用户自己猜刷新按钮在哪。
function paneState(kind, text, onRetry) {
  const cls = kind === "bad" ? "panestate bad" : "panestate";
  const btn = onRetry ? ' <button class="mini js-retry">重试</button>' : "";
  return { html: `<div class="${cls}"><span>${esc(text)}</span>${btn}</div>`, bind(box) {
    if (!onRetry) return;
    const b = box.querySelector(".js-retry");
    if (b) b.addEventListener("click", onRetry, { once: true });
  } };
}
function showPaneState(box, kind, text, onRetry) {
  if (!box) return;
  const s = paneState(kind, text, onRetry);
  box.innerHTML = s.html;
  s.bind(box);
}

// 把标题里命中的关键词标成橙色（真正只改关键字）
function highlight(title, hits) {
  let html = esc(title);
  if (!hits || !hits.length) return html;
  // 长词优先，避免「重修」被「修」抢先匹配
  const words = [...hits]
    .map((h) => h.replace(/^[+-]/, "").trim())
    .filter(Boolean)
    .sort((a, b) => b.length - a.length);
  for (const w of words) {
    const safe = w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    html = html.replace(new RegExp(`(${safe})`, "gi"), "<mark class='hl'>$1</mark>");
  }
  return html;
}

function dayOf(it) { return it.day || "—"; }


// ---------- 表格列：按视图重建，列宽可拖 ----------
// 表头与表体永远同源，避免固定布局下表头/表体错位。
const COL = {
  day:   { label: "日期",     def: 110 },
  site:  { label: "来源",     def: 170 },
  title: { label: "标题",     def: 0 },     // 0 表示自动吃掉剩余宽度
  snip:  { label: "正文命中", def: 0 },
  hit:   { label: "命中词",   def: 110 },
};
const COLW_KEY = "gzhmubox.colw";
let colWidths = {};       // { 列名: 像素 }
let lastLayout = "";      // 上一次的列组合，变了才重建表头

function loadColWidths() {
  try {
    const saved = JSON.parse(localStorage.getItem(COLW_KEY) || "null");
    if (saved && typeof saved === "object") colWidths = saved;
  } catch (_) { colWidths = {}; }
}

function saveColWidths() {
  try { localStorage.setItem(COLW_KEY, JSON.stringify(colWidths)); } catch (_) {}
}

function wantedCols(hasSnip) {
  if (state.tab === "watch") return ["day", "site", "title", "hit"];
  if (hasSnip) return ["day", "site", "title", "snip"];
  return ["day", "site", "title"];
}

function widthOf(name) {
  const w = colWidths[name];
  return w && w > 0 ? w : COL[name].def;
}

// 重建 colgroup 与表头
function buildHead(cols) {
  const table = document.querySelector("table.grid");
  let cg = table.querySelector("colgroup");
  if (!cg) {
    cg = document.createElement("colgroup");
    table.insertBefore(cg, table.firstChild);
  }
  cg.innerHTML = cols.map((n) => {
    const w = widthOf(n);
    return `<col data-col="${n}"${w ? ` style="width:${w}px"` : ""}>`;
  }).join("");

  const thead = table.querySelector("thead");
  thead.innerHTML = `<tr>${cols.map((n) =>
    `<th class="c-${n}">${COL[n].label}<span class="rsz" data-col="${n}"></span></th>`
  ).join("")}</tr>`;

  bindResizers();
}

function bindResizers() {
  for (const h of document.querySelectorAll("table.grid th .rsz")) {
    h.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      const name = h.dataset.col;
      const th = h.closest("th");
      const startX = ev.clientX;
      const startW = th.getBoundingClientRect().width;
      const tableW = document.querySelector("table.grid").getBoundingClientRect().width;
      h.classList.add("dragging");
      document.body.classList.add("resizing");

      const move = (e) => {
        let w = startW + (e.clientX - startX);
        const min = 48;
        const cap = name === "title" ? tableW : tableW * 0.6;
        w = Math.max(min, Math.min(cap, w));
        colWidths[name] = Math.round(w);
        const col = document.querySelector(`col[data-col="${name}"]`);
        if (col) col.style.width = colWidths[name] + "px";
      };
      const up = () => {
        h.classList.remove("dragging");
        document.body.classList.remove("resizing");
        window.removeEventListener("mousemove", move);
        window.removeEventListener("mouseup", up);
        saveColWidths();
      };
      window.addEventListener("mousemove", move);
      window.addEventListener("mouseup", up);
    });
    // 双击分隔条恢复该列默认宽度
    h.addEventListener("dblclick", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      const name = h.dataset.col;
      delete colWidths[name];
      saveColWidths();
      const col = document.querySelector(`col[data-col="${name}"]`);
      if (col) col.style.width = widthOf(name) ? widthOf(name) + "px" : "";
    });
  }
}

// ---------- 渲染 ----------
function render() {
  const rows = state.rows;
  const hasSnip = rows.some((it) => (it.snip || "").length > 0);
  const cols = wantedCols(hasSnip);
  const layout = cols.join(",");
  if (layout !== lastLayout) {
    buildHead(cols);
    lastLayout = layout;
  }

  el.rows.innerHTML = "";
  if (!rows.length) {
    el.empty.hidden = false;
    el.empty.textContent = emptyText();
    return;
  }
  el.empty.hidden = true;

  const cell = {
    day: (it) => `<td class="day">${esc(dayOf(it))}</td>`,
    site: (it) => `<td class="site" title="${esc(it.site_name)}">${esc(it.site_name)}</td>`,
    title: (it) =>
      `<td class="title" title="${esc(it.title)}">` +
      `<span class="bodymark ${it.has_body ? "has" : "none"}" title="${it.has_body ? "已有正文，可全文检索" : "还没抓正文，点开时会自动抓"}">${it.has_body ? "●" : "○"}</span>` +
      `${highlight(it.title, it.hits)}</td>`,
    snip: (it) => `<td class="snip">${esc(it.snip || "")}</td>`,
    hit: (it) =>
      `<td class="hits">${(it.hits || [])
        .map((h) => `<span class="kw">${esc(h.replace(/^[+-]/, ""))}</span>`)
        .join("")}</td>`,
  };

  const frag = document.createDocumentFragment();
  for (const it of rows) {
    const tr = document.createElement("tr");
    tr.dataset.url = it.url;
    tr.dataset.title = it.title;
    tr.innerHTML = cols.map((n) => cell[n](it)).join("");
    // 单击就打开正文：桌面出右侧栏，手机出整页。按住 Ctrl/Cmd 点仍交给浏览器；
    // 再点同一条收起，跟常见的侧栏详情一个手感。
    tr.addEventListener("click", (e) => {
      if (e.ctrlKey || e.metaKey) { openInBrowser(it.url); return; }
      if (!el.detail.hidden && state.detailUrl === it.url) { closeDetail(); return; }
      showDetail(it);
    });
    tr.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      openInBrowser(it.url);
    });
    frag.appendChild(tr);
  }
  el.rows.appendChild(frag);
}

function emptyText() {
  if (state.tab === "watch") return "没有条目命中你的订阅词，点左下角齿轮可以修改订阅词。";
  if (state.tab === "all") return el.q.value.trim() ? "没有符合条件的条目。" : "还没有数据，点「刷新」抓一次。";
  return "没有符合条件的条目。";
}

function hintRow(text) {
  el.rows.innerHTML = `<tr class="hint"><td colspan="5">${esc(text)}</td></tr>`;
  el.empty.hidden = true;
}

// ---------- 数据加载 ----------
async function loadTab() {
  busy(true, "正在加载…");
  state.loading = true;
  try {
    let resp;
    const days = Number(el.days.value) || 0;
    if (state.tab === "watch") {
      resp = await invoke("cmd_watched", { days, limit: 800 });
    } else {
      resp = await invoke("cmd_query", {
        site: el.site.value, days, text: el.q.value.trim(), limit: 3000,
        scope: el.scope.value,
      });
    }
    if (!resp.ok) { setStatus("加载失败：" + resp.error); return; }
    state.rows = resp.data;
    render();
    updateTabs();
    setStatus(`${labelOfTab()} ${state.rows.length} 条`);
    const st = await invoke("cmd_stats");
    updateStatus(st);
  } finally {
    state.loading = false;
    busy(false);
    if (!state.fetching) {
      // 加载完了把状态栏还给正常信息
      setStatus(`${labelOfTab()} ${state.rows.length} 条`);
    }
  }
}

function updateTabs() {
  if (el.bWatch) el.bWatch.textContent = state.tab === "watch" ? state.rows.length : "";
}

function updateStatus(resp) {
  if (!resp || !resp.ok) return;
  const s = resp.data;
  state.footR =
    `库内 ${s.total} 条 · 今日 ${s.today} · 订阅命中 ${s.watched} · ` +
    `正文 ${s.body_have}/${s.body_total} · ${s.sites} 个站点 · 上次抓取 ${s.fetched_at}`;
  if (state.sec === "msg") el.stRight.textContent = state.footR;
}

function labelOfTab() {
  return { watch: "我的订阅", all: "广医信息" }[state.tab] || "";
}

function todayStr() {
  const d = new Date();
  return `${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

// ---------- 正文详情 ----------
async function showDetail(it) {
  state.detailUrl = it.url;
  el.detail.hidden = false;
  el.dTitle.textContent = it.title;
  el.dBody.innerHTML = `<span class="loading">正在加载正文…</span>`;
  markSelected(it.url);
  loadAttachments(it.url);
  if (!it.has_body) el.dBody.innerHTML = `<span class="loading">本地没有正文，正在抓取…</span>`;
  const resp = await invoke("cmd_body", { url: it.url });
  if (state.detailUrl !== it.url) return; // 用户已经切到别的条目
  if (resp.ok && resp.data && resp.data.trim()) {
    el.dBody.textContent = resp.data;
    // 刚抓到正文：把这一行的标记改成实心，不用整页重载
    if (!it.has_body) {
      it.has_body = true;
      const tr = el.rows.querySelector(`tr[data-url="${CSS.escape(it.url)}"]`);
      const mark = tr && tr.querySelector(".bodymark");
      if (mark) {
        mark.textContent = "●";
        mark.className = "bodymark has";
        mark.title = "已有正文，可全文检索";
      }
    }
  } else {
    el.dBody.innerHTML =
      `<span class="loading">没能取到正文（站点可能维护中，或该页没有正文）。` +
      `可点「浏览器打开」查看原页。</span>`;
  }
}


// ---------- 附件 ----------
// 桌面没有 Android 那套剪贴板插件依赖，用 navigator.clipboard 兜底再退 execCommand。
async function copyText(text) {
  try {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch (_) { /* 落到下面 */ }
  const ta = document.createElement("textarea");
  ta.value = text;
  document.body.appendChild(ta);
  ta.select();
  const okCopy = document.execCommand("copy");
  ta.remove();
  return okCopy;
}
async function loadAttachments(url) {
  el.dAttach.hidden = true;
  el.dAttachList.innerHTML = "";
  const resp = await invoke("cmd_attachments", { url }).catch(() => null);
  if (state.detailUrl !== url) return;
  if (!resp || !resp.ok || !resp.data.length) return;

  el.dAttach.hidden = false;
  // 顶部一条工具栏：学校每个附件都要单独过验证码中转页，做不了真·后端批量下载，
  // 所以这里给「全部交给浏览器」和「复制全部链接」两件能真省事的事。
  if (resp.data.length > 1) {
    const bar = document.createElement("div");
    bar.className = "dattach-bar";
    bar.innerHTML =
      `<span class="hint">${resp.data.length} 个附件</span>` +
      `<button class="mini" data-act="copy">复制全部链接</button>` +
      `<button class="mini" data-act="all">全部浏览器打开</button>`;
    bar.querySelector('[data-act="copy"]').addEventListener("click", () => {
      copyText(resp.data.map((a) => a.url).join("\n"));
      setStatus(`已复制 ${resp.data.length} 个附件链接`);
    });
    bar.querySelector('[data-act="all"]').addEventListener("click", () => {
      for (const a of resp.data) openInBrowser(a.url);
      setStatus(`已在浏览器打开 ${resp.data.length} 个附件，每个都要输一次 4 位验证码`);
    });
    el.dAttachList.appendChild(bar);
  }
  for (const att of resp.data) {
    const row = document.createElement("div");
    row.className = "dattach-item";
    row.innerHTML =
      `<span class="fname" title="${esc(att.name)}">${esc(att.name)}</span>` +
      `<button class="mini">浏览器打开</button>`;
    // 学校附件下载走验证码中转页（/system/_content/download.jsp），
    // 后端硬下只会拿到验证码 HTML，所以一律交给浏览器，由用户输入 4 位验证码。
    row.querySelector("button").addEventListener("click", () => {
      openInBrowser(att.url);
      setStatus("已用浏览器打开，输入 4 位验证码即可下载");
    });
    // 点文件名也一样
    row.querySelector(".fname").addEventListener("click", () => openInBrowser(att.url));
    el.dAttachList.appendChild(row);
  }
}

function markSelected(url) {
  for (const tr of el.rows.querySelectorAll("tr")) {
    tr.classList.toggle("selected", tr.dataset.url === url);
  }
}

function closeDetail() {
  el.detail.hidden = true;
  el.dAttach.hidden = true;
  el.dAttachList.innerHTML = "";
  state.detailUrl = "";
  for (const tr of el.rows.querySelectorAll("tr")) tr.classList.remove("selected");
}

function openInBrowser(url) {
  invoke("cmd_open_url", { url });
}

// ---------- 订阅管理 ----------
// 分组在服务端存 keywords.json 的 groups；界面是一组一个块（名称 + 开关 + 词列表）。
const DEFAULT_KW_GROUPS = [{ name: "默认", on: true, words: ["推免", "保研", "奖学金", "选课", "重修", "考试", "招聘"] }];

function kwGroupEl(g) {
  const box = document.createElement("div");
  box.className = "kwgroup" + (g.on ? "" : " off");
  box.innerHTML =
    `<div class="kwgroup-head">` +
    `<input type="text" class="kw-name" value="${esc(g.name || "未分组")}" spellcheck="false">` +
    `<label><input type="checkbox" class="kw-on"${g.on ? " checked" : ""}>启用</label>` +
    `<button class="mini kw-del" title="删除这一组">删除</button>` +
    `</div>` +
    `<textarea class="kw-words" spellcheck="false"></textarea>`;
  box.querySelector(".kw-words").value = (g.words || []).join("\n");
  box.querySelector(".kw-on").addEventListener("change", (e) => {
    box.classList.toggle("off", !e.target.checked);
  });
  box.querySelector(".kw-del").addEventListener("click", () => box.remove());
  return box;
}

function renderKwGroups(groups) {
  el.kwGroups.innerHTML = "";
  (groups && groups.length ? groups : DEFAULT_KW_GROUPS).forEach((g) => el.kwGroups.appendChild(kwGroupEl(g)));
}

async function showKeywords() {
  const resp = await invoke("cmd_kw_groups");
  renderKwGroups(resp.ok ? resp.data : []);
}

function collectKwGroups() {
  return [...el.kwGroups.querySelectorAll(".kwgroup")].map((box) => ({
    name: box.querySelector(".kw-name").value.trim() || "未分组",
    on: box.querySelector(".kw-on").checked,
    words: box.querySelector(".kw-words").value.split("\n").map((w) => w.trim()).filter(Boolean),
  })).filter((g) => g.words.length > 0);
}

async function saveKeywords() {
  const groups = collectKwGroups();
  const words = groups.filter((g) => g.on).reduce((n, g) => n + g.words.length, 0);
  const resp = await invoke("cmd_set_kw_groups", { groups });
  if (resp.ok) {
    setStatus(`已保存 ${words} 个启用的订阅词（${groups.length} 组）`);
    state.tab = "watch";
    setActiveTab("watch");
    setSection("msg");
    loadTab();
  } else {
    setStatus("保存失败：" + resp.error);
  }
}

// ---------- 学业汇总（原个人区，现并入服务区成绩页） ----------
const ME = {
  sum: $("me-sum"), note: $("me-note"), terms: $("me-terms"), fails: $("me-fails"),
  loading: null,
};

function meEmpty(box, text) {
  box.innerHTML = `<div class="hint">${esc(text)}</div>`;
}

function meTable(box, head, rows) {
  if (!rows.length) { meEmpty(box, "没有数据"); return; }
  box.innerHTML =
    `<table class="edugrid"><thead><tr>${head.map((h) => `<th>${esc(h)}</th>`).join("")}</tr></thead>` +
    `<tbody>${rows.map((r) => `<tr>${r.map((c) => `<td>${esc(String(c))}</td>`).join("")}</tr>`).join("")}</tbody></table>`;
}

/// 个人区数据只加载一次：加载中再点（例如切到周网格）复用同一个 Promise。
function meLoad() {
  if (!ME.sum) return Promise.resolve();
  if (ME.loading) return ME.loading;
  ME.loading = meLoadOnce().finally(() => { ME.loading = null; });
  return ME.loading;
}

async function meLoadOnce() {
  meEmpty(ME.sum, "读取中…");
  const r = await invoke("cmd_edu_personal").catch((e) => ({ ok: false, error: String(e) }));
  if (!r.ok) {
    const msg = r.error || "读取失败";
    if (eduVpnExpired(msg)) eduMarkVpnExpired(msg);
    meEmpty(ME.sum, msg);
    meEmpty(ME.terms, "—"); meEmpty(ME.fails, "—");
    return;
  }
  const d = r.data || {};
  const s = d.summary || {};
  if (!s.count) {
    meEmpty(ME.sum, "成绩里还没有已通过的课");
  } else {
    ME.sum.innerHTML =
      `<div class="cardline sp"><span>已修 <b>${s.count}</b> 门　总学分 <b>${fmtNum(s.credits)}</b></span>` +
      `<span>平均成绩 <b>${fmtTrunc(s.avg_score)}</b></span></div>` +
      `<div class="cardline sp"><span>平均学分绩点 <b>${fmtTrunc(s.gpa)}</b></span></div>`;
  }
  const sc = d.school || {};
  ME.note.textContent = "";
  const ts = d.terms || [];
  meTable(ME.terms, ["学期", "门数", "学分", "加权绩点", "平均分", "未算绩点"], ts.map((t) =>
    [t.term, t.count, fmtNum(t.credits), fmtTrunc(t.gpa_weighted), fmtTrunc(t.avg_score), t.gpa_missing || 0]));
  const fs = d.fails || [];
  meTable(ME.fails, ["学期", "课程", "成绩", "学分", "补重学期"],
    fs.map((g) => [g.term, g.name, g.score, g.credit, g.retake_term]));
}


/// 成绩与绩点按学校页面的习惯截两位小数：81.6983 → 81.69（四舍五入会变成 81.70）。
function fmtTrunc(v) {
  const n = Number(v);
  if (!Number.isFinite(n)) return "-";
  return (Math.floor(n * 100) / 100).toFixed(2);
}

function fmtNum(v) {
  if (v === null || v === undefined || v === "") return "-";
  const n = Number(v);
  if (!Number.isFinite(n)) return String(v);
  return Number.isInteger(n) ? String(n) : n.toFixed(2);
}



// ---------- 可折叠区（登录 / 凭证按登录状态默认收起） ----------
const FOLDS = {};
function foldSetup(id, open) {
  const card = $(id);
  if (!card) return null;
  const head = card.querySelector(".fold-head");
  const body = card.querySelector(".fold-body");
  if (!head || !body) return null;
  const apply = (v) => {
    card.classList.toggle("collapsed", !v);
    head.setAttribute("aria-expanded", v ? "true" : "false");
    body.hidden = !v;
  };
  apply(!!open);
  head.addEventListener("click", () => apply(card.classList.contains("collapsed")));
  const api = { set: apply, open: () => apply(true), close: () => apply(false) };
  FOLDS[id] = api;
  return api;
}


// ---------- 密码框的明文开关 ----------
const PW_EYE = '<svg viewBox="0 -960 960 960" aria-hidden="true"><path d="M480.12-330q70.88 0 120.38-49.62t49.5-120.5q0-70.88-49.62-120.38T479.88-670Q409-670 359.5-620.38T310-499.88q0 70.88 49.62 120.38t120.5 49.5Zm-.36-58q-46.76 0-79.26-32.74-32.5-32.73-32.5-79.5 0-46.76 32.74-79.26 32.73-32.5 79.5-32.5 46.76 0 79.26 32.74 32.5 32.73 32.5 79.5 0 46.76-32.74 79.26-32.73 32.5-79.5 32.5Zm.24 188q-146 0-264-83T40-500q58-134 176-217t264-83q146 0 264 83t176 217q-58 134-176 217t-264 83Zm0-300Zm-.17 240Q601-260 702.5-325.5 804-391 857-500q-53-109-154.33-174.5Q601.34-740 480.17-740T257.5-674.5Q156-609 102-500q54 109 155.33 174.5Q358.66-260 479.83-260Z"/></svg>';
const PW_EYE_OFF = '<svg viewBox="0 -960 960 960" aria-hidden="true"><path d="m629-419-44-44q26-71-27-118t-115-24l-44-44q17-11 38-16t43-5q71 0 120.5 49.5T650-500q0 22-5.5 43.5T629-419Zm129 129-40-40q49-36 85.5-80.5T857-500q-50-111-150-175.5T490-740q-42 0-86 8t-69 19l-46-47q35-16 89.5-28T485-800q143 0 261.5 81.5T920-500q-26 64-67 117t-95 93Zm58 226L648-229q-35 14-79 21.5t-89 7.5q-146 0-265-81.5T40-500q20-52 55.5-101.5T182-696L56-822l42-43 757 757-39 44ZM223-654q-37 27-71.5 71T102-500q51 111 153.5 175.5T488-260q33 0 65-4t48-12l-64-64q-11 5-27 7.5t-30 2.5q-70 0-120-49t-50-121q0-15 2.5-30t7.5-27l-97-97Zm305 142Zm-116 58Z"/></svg>';
function initPasswordToggles() {
  for (const inp of document.querySelectorAll('input[type="password"]')) {
    if (inp.parentElement && inp.parentElement.classList.contains("pwwrap")) continue;
    const wrap = document.createElement("span");
    wrap.className = "pwwrap";
    inp.parentNode.insertBefore(wrap, inp);
    wrap.appendChild(inp);
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "pw-toggle";
    btn.setAttribute("aria-label", "显示密码");
    btn.setAttribute("aria-pressed", "false");
    btn.innerHTML = PW_EYE;
    wrap.appendChild(btn);
    btn.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      const show = inp.type === "password";
      inp.type = show ? "text" : "password";
      btn.setAttribute("aria-pressed", show ? "true" : "false");
      btn.setAttribute("aria-label", show ? "隐藏密码" : "显示密码");
      btn.innerHTML = show ? PW_EYE_OFF : PW_EYE;
      inp.focus();
      const n = inp.value.length;
      try { inp.setSelectionRange(n, n); } catch (_) {}
    });
  }
}
initPasswordToggles();

// ---------- 设置页：已保存的账号 ----------
let credFoldSaved = null;
async function credRender() {
  const box = $("cred-list");
  if (!box) return;
  const r = await invoke("cmd_cred_list").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) { showPaneState(box, "bad", (r && r.error) || "读取失败", credRender); return; }
  const list = r.data || [];
  box.innerHTML = list.map((c) => {
    const acc = c.saved
      ? `<span class="cacc">${esc(c.account)}</span><button class="mini js-cred-clear" data-service="${esc(c.service)}">清除</button>`
      : '<span class="cacc none">未保存</span>';
    return `<div class="credrow"><span class="clabel">${esc(c.label)}</span>${acc}</div>`;
  }).join("");
  const saved = list.filter((c) => c.saved).length;
  const note = $("cred-note");
  if (note) note.textContent = saved ? saved + " 个已保存" : "未保存";
  const fold = FOLDS["cred-group"] || foldSetup("cred-group", true);
  if (fold && credFoldSaved !== saved) {
    credFoldSaved = saved;
    fold.set(saved === 0);
  }
  for (const b of box.querySelectorAll(".js-cred-clear")) {
    b.addEventListener("click", async () => {
      const resp = await invoke("cmd_cred_clear", { service: b.dataset.service }).catch((e) => ({ ok: false, error: String(e) }));
      if (!resp || !resp.ok) { box.insertAdjacentHTML("afterbegin", `<div class="hint" style="color:var(--bad)">${esc((resp && resp.error) || "清除失败")}</div>`); return; }
      credRender();
    });
  }
}

if ($("btn-cred-clear-all")) {
  $("btn-cred-clear-all").addEventListener("click", async () => {
    const r = await invoke("cmd_cred_clear_all").catch((e) => ({ ok: false, error: String(e) }));
    if (!r || !r.ok) return;
    credRender();
  });
}

// ---------- 侧边栏与大区切换 ----------
// ================= 首页（校园公开信息） =================
// 全部来自学校对外站点与本地新闻库，不需要登录、不碰教务会话。
const HOME = {
  tab: "today",
  loaded: false, busy: false,
  lib: null, libErr: "",
  phones: [], phonesErr: "", transit: [], transitErr: "",
  cal: null, calErr: "", maps: [], slotErr: "",
  slots: null, phoneQ: "",
  news: [], newsErr: "",
  mapData: {}, mapsLoaded: false, mapErr: "",
  sites: [], sitesErr: "", siteQ: "",
  power: null, net: null,
  netPhase: "", netSsid: "", netIp: "",
};

/// 学期按学校口径推：8 月起是 Y-(Y+1)-1，2–7 月是 (Y-1)-Y-2
function homeTermOf(d = new Date()) {
  const y = d.getFullYear(), m = d.getMonth() + 1;
  return m >= 8 ? `${y}-${y + 1}-1` : `${y - 1}-${y}-2`;
}

/// 课次的 week 字段是「2-9,11-14」这种范围串，摊成周次数组
function homeWeeks(str) {
  const out = new Set();
  for (const part of String(str || "").split(/[,，、\s]+/)) {
    if (!part) continue;
    const m = part.match(/^(\d+)\s*[-~—]\s*(\d+)$/);
    if (m) {
      for (let i = Number(m[1]); i <= Number(m[2]); i++) out.add(i);
      continue;
    }
    if (/^\d+$/.test(part)) out.add(Number(part));
  }
  return [...out];
}

function homeNowMin() {
  const d = new Date();
  return d.getHours() * 60 + d.getMinutes();
}

/// 「8:30～21:45」「8:30～12:00 14:00～21:45」这类写法，判断现在是否在区间内
function homeInRanges(text, nowMin) {
  const re = /(\d{1,2})[:：](\d{2})\s*[～~—-]\s*(\d{1,2})[:：](\d{2})/g;
  let m;
  while ((m = re.exec(String(text || "")))) {
    const a = Number(m[1]) * 60 + Number(m[2]);
    const b = Number(m[3]) * 60 + Number(m[4]);
    if (nowMin >= a && nowMin <= b) return true;
  }
  return false;
}

function homeWeekInfo() {
  const all = HOME.slots || [];
  let total = 0;
  for (const s of all) for (const w of homeWeeks(s.week)) if (w > total) total = w;
  const w1 = all.length ? firstMonday(all) : "";
  return { total, w1, week: total && w1 ? defaultWeek(total, w1) : 0 };
}

/// 首页两个页签：今天（临时信息：今天的课 + 最新通知）/ 校园（长期信息：图书馆、地图、交通、校历、电话）。
/// 文字数据一次全取，切页签只是显隐；地图大图第一次进「校园」才载（3.8 MB base64，别拖慢启动）。
function homeShowTab(tab) {
  const tabs = ["today", "school"];
  if (!tabs.includes(tab)) tab = "today";
  HOME.tab = tab;
  try { localStorage.setItem("homeTab", tab); } catch (e) {}
  const nav = $("home-tabs");
  if (nav) nav.querySelectorAll(".acc-tab").forEach((b) => b.classList.toggle("active", b.dataset.htab === tab));
  for (const t of tabs) {
    const el = $("home-pane-" + t);
    if (el) el.hidden = t !== tab;
  }
  if (tab === "school") homeLoadMaps();
}

/// 地图内嵌预览按需取：两张合起来 ~3.8 MB base64，只在第一次进校园页签时拉。
function homeLoadMaps() {
  if (HOME.mapsLoaded || !HOME.maps.length) return;
  HOME.mapsLoaded = true;
  Promise.all(HOME.maps.map(([key]) =>
    invoke("cmd_campus_map", { key })
      .then((r) => { if (r.ok) HOME.mapData[key] = r.data.data; else HOME.mapErr = r.error || "地图没读到"; })
      .catch((e) => { HOME.mapErr = String(e); })))
    .then(() => homeRenderMaps());
}

function homeEnter() {
  homeShowTab(HOME.tab || "today");
  if (!HOME.loaded) homeLoad(false);
}

function homeLoad(force) {
  if (HOME.busy) return Promise.resolve();
  HOME.busy = true;
  setPill("home-pill", "warn", "读取中");
  const F = { force: !!force };
  // 校园公开信息里有些要现抓，校外/网络差时可能一直不回；单项超时就先放掉，别让整页卡在「读取中」。
  const inv = (cmd, args, ms = 7000) => Promise.race([
    invoke(cmd, args),
    new Promise((_, rej) => setTimeout(() => rej(new Error("读取超时")), ms)),
  ]);
  const jobs = [
    inv("cmd_query", { site: "", days: 0, text: "", limit: 6, scope: "title" })
      .then((r) => { if (r.ok) HOME.news = (r.data || []).slice(0, 6); else HOME.newsErr = r.error || "通知没读到"; })
      .catch((e) => { HOME.newsErr = String(e); }),
    inv("cmd_campus_lib", F).then((r) => { if (r.ok) HOME.lib = r.data; else HOME.libErr = r.error || "图书馆没读到"; }).catch((e) => { HOME.libErr = String(e); }),
    inv("cmd_campus_phones", F).then((r) => { if (r.ok) HOME.phones = r.data.data || []; else HOME.phonesErr = r.error || "电话没读到"; }).catch((e) => { HOME.phonesErr = String(e); }),
    inv("cmd_campus_transit", F).then((r) => { if (r.ok) HOME.transit = r.data.data || []; else HOME.transitErr = r.error || "交通指引没读到"; }).catch((e) => { HOME.transitErr = String(e); }),
    inv("cmd_campus_maps").then((r) => { if (r.ok) HOME.maps = r.data || []; }).catch(() => {}),
    inv("cmd_campus_sites").then((r) => { if (r.ok) HOME.sites = r.data || []; else HOME.sitesErr = r.error || "站点清单没读到"; }).catch((e) => { HOME.sitesErr = String(e); }),
    inv("cmd_campus_calendar", { term: homeTermOf(), force: !!force }).then((r) => { if (r.ok) HOME.cal = r.data; else HOME.calErr = r.error || "校历没读到"; }).catch((e) => { HOME.calErr = String(e); }),
    inv("cmd_edu_timetable", { term: homeTermOf() }).then((r) => { if (r.ok) { HOME.slots = r.data.slots || []; HOME.slotErr = ""; } else HOME.slotErr = r.error || "没读到课表"; }).catch((e) => { HOME.slotErr = String(e); }),
    // 电费只读本地配置与历史，不发网络请求：余额低就在今日条上直接提醒
    inv("cmd_power_status").then((r) => { if (r.ok) HOME.power = r.data; }).catch(() => {}),
    // 校园网也只读本机快照（net-history.json，查一次校园网卡记一条），首页不开网络请求
    inv("cmd_net_history").then((r) => { if (r.ok) HOME.net = (r.data || []).slice(-1)[0] || null; }).catch(() => {}),
  ];
  return Promise.all(jobs).then(() => {
    HOME.busy = false;
    HOME.loaded = true;
    homeRender();
    const bad = [HOME.newsErr, HOME.libErr, HOME.phonesErr, HOME.transitErr, HOME.calErr].filter(Boolean);
    setPill("home-pill", bad.length ? "warn" : "ok", bad.length ? `${bad.length} 项没读到` : "已更新");
    stampNow("home-stamp");
    homeLoadPhase();
  });
}

function homeRender() {
  homeRenderToday();
  homeRenderTomorrow();
  homeRenderNews();
  homeRenderSites();
  homeRenderLib();
  homeRenderMaps();
  homeRenderTransit();
  homeRenderCal();
  homeRenderPhones();
}

function hm2min(t) {
  const m = /^(\d{1,2}):(\d{2})$/.exec(String(t || ""));
  return m ? Number(m[1]) * 60 + Number(m[2]) : -1;
}

function fmtLeft(min) {
  if (min < 1) return "不到 1 分钟";
  if (min < 60) return `${min} 分钟`;
  const h = Math.floor(min / 60), r = min % 60;
  return r ? `${h} 小时 ${r} 分` : `${h} 小时`;
}

/// 今天这一串课的实时状态：正在上 / 下一节 / 都上完了
function homeNowHtml() {
  const rows = HOME.todayRows || [];
  if (!rows.length) return "";
  const now = homeNowMin();
  const cur = rows.find((r) => now >= r.s && now < r.e);
  if (cur) {
    return `<span class="nowtag on">正在上</span><b>${esc(cur.start)}</b> ${esc(cur.course)}` +
      ` <em>${esc(cur.span)} · ${esc(cur.start)}–${esc(cur.end)} · 还有 ${fmtLeft(cur.e - now)}下课</em>`;
  }
  const next = rows.find((r) => now < r.s);
  if (next) {
    return `<span class="nowtag">下一节</span><b>${esc(next.start)}</b> ${esc(next.course)}` +
      ` <em>${esc(next.span)}${next.place ? " · " + esc(next.place) : ""} · 还有 ${fmtLeft(next.s - now)}</em>`;
  }
  const last = rows[rows.length - 1];
  return `<span class="nowtag done">今天上完了</span><em>${esc(last.course)} ${esc(last.end)} 下课，共 ${rows.length} 门</em>`;
}

/// 某天某个周次的课，按起始节排序
function homeDayRows(wd, week) {
  return (HOME.slots || [])
    .filter((s) => Number(s.weekday) === wd && homeWeeks(s.week).includes(week))
    .sort((a, b) => Number(a.period_from) - Number(b.period_from));
}

/// 一条课：左边起止时刻，右边课程 + 节次/场地/教师 + 教务给的备注
function homeCourseHtml(s) {
  const from = Number(s.period_from), to = Number(s.period_to) || from;
  const start = periodStart(from), end = periodEnd(to) || start;
  const span = from === to ? `第${from}节` : `第${from}-${to}节`;
  const bits = [span, s.place, s.teacher].filter(Boolean).map(esc).join(" · ");
  return `<div class="hcourse"><b>${esc(start)}<i>${esc(end)}</i></b>` +
    `<div class="hcbody"><span>${esc(s.course)}</span><em>${bits}</em>` +
    (s.content ? `<em class="hcx">${esc(s.content)}</em>` : "") + `</div></div>`;
}

function homeWeekdayOf(d) {
  return ((d.getDay() + 6) % 7) + 1;
}

/// 明天上什么（预习用）。跨周要自己算：明天星期数 ≤ 今天就说明进了下一周。
function homeRenderTomorrow() {
  const box = $("home-tmr");
  if (!box) return;
  const t = new Date();
  t.setDate(t.getDate() + 1);
  const wd2 = homeWeekdayOf(t);
  const wd1 = homeWeekdayOf(new Date());
  const lbl = `${t.getMonth() + 1}月${t.getDate()}日 星期${"一二三四五六日"[wd2 - 1]}`;
  const { week, total } = homeWeekInfo();
  if (!HOME.slots) {
    $("home-tmr-when").textContent = lbl;
    box.innerHTML = '<div class="hint">—</div>';
    return;
  }
  if (!week) {
    $("home-tmr-when").textContent = lbl;
    box.innerHTML = '<div class="hint">还没读到周次</div>';
    return;
  }
  const w2 = week + (wd2 <= wd1 ? 1 : 0);
  if (total && w2 > total) {
    $("home-tmr-when").textContent = `${lbl} · 学期已结束`;
    box.innerHTML = '<div class="hint">明天不在本学期内。</div>';
    return;
  }
  $("home-tmr-when").textContent = `${lbl} · 第 ${w2} 周`;
  const rows = homeDayRows(wd2, w2);
  box.innerHTML = rows.length
    ? rows.map(homeCourseHtml).join("")
    : '<div class="hint">明天没有课。</div>';
}

/// 今日条上的电费一行：用 power-history.json 最后一天的余额（不发请求），低于阈值或不足 3 天就标红
function homePowerHtml() {
  const st = HOME.power;
  if (!st) return "";
  const h = (st.history || []).filter((p) => p && p.date && isFinite(Number(p.balance)));
  if (!h.length) return "";
  const cfg = st.config || {};
  const last = h[h.length - 1];
  const bal = Number(last.balance);
  const thr = Number(cfg.low_threshold || 10);
  const days = powerDays(h, bal);
  const low = bal <= thr || (days != null && days < 3);
  const bits = ["余额截至 " + last.date.slice(5)];
  if (days != null) bits.push("预计 " + days.toFixed(1) + " 天");
  return '<div class="hpower' + (low ? " low" : "") + '" id="home-power" title="点开「校园卡」看余额趋势与账单">' +
    '<span class="hplabel">宿舍电费</span><b>' + esc(powerMoney(bal)) + "</b>" +
    "<em>" + esc(bits.join(" · ")) + "</em>" +
    (low ? '<span class="hplow">该充了</span>' : "") + "</div>";
}

/// 今日条上的校园网一行：读 net-history.json 最后一条（不联网），余额 ≤0 或剩余流量 ≤1GB 标红
function homeNetHtml() {
  const p = HOME.net;
  if (!p) return "";
  const bal = Number(p.balance) || 0;
  const avail = Number(p.avail_gb) || 0;
  const used = Number(p.used_gb) || 0;
  const low = bal <= 0 || avail <= 1;
  const bits = ["剩余 " + avail.toFixed(2) + " GB", "已用 " + used.toFixed(2) + " GB", "截至 " + String(p.date || "").slice(5)];
  return '<div class="hpower' + (low ? " low" : "") + '" id="home-net" title="点开「校园网」查最新余额与流量">' +
    '<span class="hplabel">校园网</span><b>' + esc(powerMoney(bal)) + "</b>" +
    "<em>" + esc(bits.join(" · ")) + "</em>" +
    (low ? '<span class="hplow">' + (bal <= 0 ? "余额不足" : "流量快用完") + "</span>" : "") + "</div>";
}

/// 校园网三态（在线 / 未认证 / 不在校园网）：要现场探网关，2.5 秒才回，所以放在渲染之后单独补
function homeLoadPhase() {
  invoke("cmd_net_status", { account: "" }).then((r) => {
    if (!r || !r.ok) return;
    const d = r.data || {};
    HOME.netPhase = d.phase || "";
    HOME.netSsid = d.ssid || "";
    HOME.netIp = d.ip || "";
    homeRenderPhase();
  }).catch(() => {});
}

function homePhaseHtml() {
  const ph = HOME.netPhase;
  if (!ph) return "";
  const map = { online: ["在线", "ok"], unauthed: ["未认证", "warn"], off_campus: ["不在校园网", "muted"] };
  const hit = map[ph] || [ph, "muted"];
  const bits = [];
  if (HOME.netIp) bits.push("本机 " + HOME.netIp);
  if (HOME.netSsid) bits.push("WiFi「" + HOME.netSsid + "」");
  return '<div class="hpower hpphase" id="home-netphase" title="点开「校园网」登录或看设备">' +
    '<span class="hplabel">校园网状态</span><b class="ph-' + hit[1] + '">' + esc(hit[0]) + "</b>" +
    (bits.length ? "<em>" + esc(bits.join(" · ")) + "</em>" : "") + "</div>";
}

function homeRenderPhase() {
  const box = $("home-today");
  if (!box) return;
  const old = $("home-netphase");
  if (old) old.outerHTML = homePhaseHtml();
  else if (HOME.netPhase) box.insertAdjacentHTML("beforeend", homePhaseHtml());
  homeBindCards();
}

function homeBindCards() {
  const pw = $("home-power");
  if (pw) pw.onclick = () => setSection("card");
  const nw = $("home-net");
  if (nw) nw.onclick = () => setSection("net");
  const ph = $("home-netphase");
  if (ph) ph.onclick = () => setSection("net");
}

function homeRenderToday() {
  const d = new Date();
  const wd = homeWeekdayOf(d);
  $("home-date").textContent = `${d.getMonth() + 1}月${d.getDate()}日 星期${"一二三四五六日"[wd - 1]}`;
  const box = $("home-today");
  const { week, total } = homeWeekInfo();
  $("home-week").textContent = week ? `第 ${week} 周 / 共 ${total} 周` : "";
  if (!HOME.slots) {
    HOME.todayRows = [];
    showPaneState(box, "empty", HOME.slotErr ? "课表读取失败" : "—");
    box.insertAdjacentHTML("beforeend", homePowerHtml() + homeNetHtml());
    homeBindCards();
    return;
  }
  const rows = homeDayRows(wd, week);
  if (!rows.length) {
    HOME.todayRows = [];
    box.innerHTML = '<div class="hint">今天没有课。整学期课表在「教务 → 课表」。</div>' + homePowerHtml() + homeNetHtml();
    homeBindCards();
    return;
  }
  HOME.todayRows = rows.map((s) => {
    const from = Number(s.period_from), to = Number(s.period_to) || from;
    const start = periodStart(from), end = periodEnd(to) || start;
    return {
      course: s.course, place: s.place || "",
      span: from === to ? `第${from}节` : `第${from}-${to}节`,
      start, end, s: hm2min(start), e: hm2min(end),
    };
  });
  box.innerHTML = `<div class="hnow" id="home-now">${homeNowHtml()}</div>` + rows.map(homeCourseHtml).join("") + homePowerHtml() + homeNetHtml();
  homeBindCards();
}

// 状态条每 25 秒自己刷新一次（正在上 → 下一节 → 上完了），切到别的区就跳过
setInterval(() => {
  if (state.sec !== "home") return;
  const now = $("home-now");
  if (now) now.innerHTML = homeNowHtml();
}, 25000);

/// 最新通知：直接读消息库（cmd_query 按 day DESC、first_seen DESC），点一条用系统浏览器打开原文
function homeRenderNews() {
  const box = $("home-news");
  if (!box) return;
  if (HOME.newsErr && !HOME.news.length) {
    showPaneState(box, "bad", HOME.newsErr, () => { HOME.newsErr = ""; homeLoad(true); });
    return;
  }
  if (!HOME.news.length) {
    box.className = "hint";
    box.innerHTML = "消息库还没有内容，去「消息 → 广医信息」点一次刷新抓取。";
    return;
  }
  box.className = "newslist";
  box.innerHTML = HOME.news.map((it) => `<div class="newsrow" data-url="${esc(it.url)}" title="${esc(it.title)}">` +
    `<span class="newsday">${esc(dayOf(it))}</span><span class="newstitle">${esc(it.title)}</span>` +
    `<em>${esc(it.site_name || "")}</em></div>`).join("");
  for (const row of box.querySelectorAll("[data-url]")) {
    row.addEventListener("click", () => openInBrowser(row.dataset.url));
  }
}

/// 学校各类网站，按分组铺开（分组与清单见 src/links.rs；比消息区爬虫的站点表宽）
function homeRenderSites() {
  const box = $("home-sites");
  if (!box) return;
  if (HOME.sitesErr && !HOME.sites.length) {
    showPaneState(box, "bad", HOME.sitesErr, () => { HOME.sitesErr = ""; homeLoad(true); });
    return;
  }
  if (!HOME.sites.length) {
    box.className = "hint";
    box.textContent = "站点清单没读到";
    return;
  }
  const q = String(HOME.siteQ || "").trim().toLowerCase();
  const hit = (s) => !q || String(s.name).toLowerCase().includes(q) || String(s.url).toLowerCase().includes(q);
  // 分组顺序按后端给的数组顺序走（links.rs 里排好了）
  const order = [];
  const by = new Map();
  for (const s of HOME.sites) {
    const g = s.group || "其它";
    if (!by.has(g)) { by.set(g, []); order.push(g); }
    by.get(g).push(s);
  }
  const parts = [];
  let total = 0;
  for (const g of order) {
    const items = by.get(g).filter(hit);
    if (!items.length) continue;
    total += items.length;
    parts.push(`<div class="sitegroup"><div class="sitegrouph">${esc(g)}<i>${items.length}</i></div><div class="sitelist">`
      + items.map((s) => `<button class="sitechip" data-url="${esc(s.url)}" title="${esc(s.url)}">${esc(s.name)}</button>`).join("")
      + `</div></div>`);
  }
  if (!total) {
    box.className = "hint";
    box.textContent = `没有匹配「${HOME.siteQ}」的网站`;
    return;
  }
  box.className = "sitegroups";
  box.innerHTML = parts.join("");
  for (const b of box.querySelectorAll(".sitechip")) {
    b.addEventListener("click", () => openInBrowser(b.dataset.url));
  }
}

function homeRenderLib() {
  const box = $("home-lib");
  const c = HOME.lib;
  if (!c || !c.data || !c.data.length) {
    showPaneState(box, "bad", HOME.libErr || "图书馆开放时间没读到", () => { HOME.libErr = ""; homeLoad(true); });
    return;
  }
  $("home-lib-when").textContent = c.cached ? `缓存 · ${c.cached_at}` : "实时";
  const wd = ((new Date().getDay() + 6) % 7) + 1;
  const nowMin = homeNowMin();
  const isWeek = wd <= 5;
  box.className = "";
  const sum = { open: 0, total: 0, campus: [] };
  const body = c.data.map((g) => {
    const name = String(g.campus || "");
    const tag = name.includes("番禺") ? "番禺" : name.includes("越秀") ? "越秀" : name;
    const stat = { open: 0, total: 0 };
    const rows = g.rows.map((r) => {
      const text = isWeek ? r.weekday : r.weekend;
      const open = homeInRanges(text, nowMin);
      stat.total++;
      if (open) stat.open++;
      return `<div class="librow"><span class="liba">${esc(r.floor)} ${esc(r.area)}</span>` +
        `<span class="libt">${esc(text)}</span><span class="dot ${open ? "ok" : "warn"}" title="${open ? "现在开放" : "现在不在开放时段"}"></span></div>`;
    }).join("");
    sum.open += stat.open;
    sum.total += stat.total;
    sum.campus.push(`${tag} ${stat.open}/${stat.total}`);
    return `<div class="libblock"><div class="hint libcap">${esc(g.campus)} · 现在开放 <b>${stat.open}</b>/${stat.total} 项${isWeek ? "（工作日）" : "（周末）"}</div>${rows}</div>`;
  }).join("");
  const campusTxt = sum.campus.map(esc).join(" · ");
  const head = sum.open
    ? `现在开放 <b>${sum.open}</b> 项 / 共 ${sum.total} 项（${campusTxt}）`
    : `现在都闭馆（${sum.total} 项，${campusTxt}）`;
  box.innerHTML = `<div class="libsum">${head}</div>` + body;
}

function homeRenderMaps() {
  const box = $("home-maps");
  if (!HOME.maps.length) {
    box.innerHTML = '<div class="hint">地图列表没读到</div>';
    return;
  }
  if (!HOME.mapsLoaded) {
    if (HOME.tab === "school") {
      // 已经在校园页签：直接拉，别让人再点一次
      box.innerHTML = '<div class="hint">正在载入地图…</div>';
      homeLoadMaps();
      return;
    }
    // 还在「今天」页：先给入口，别为了不看的图拉 3.8 MB
    box.innerHTML = '<button class="mini mapbtn" id="home-maps-load">载入地图预览</button>' +
      '<span class="hint">两张图合起来约 3.8 MB，点一下再下</span>';
    $("home-maps-load").addEventListener("click", () => homeLoadMaps());
    return;
  }
  // 内嵌预览：图直接摆出来，点图放大（3D 版带编号图例）
  box.innerHTML = "";
  const grid = document.createElement("div");
  grid.className = "mapthumbs";
  for (const [key, title] of HOME.maps) {
    const d = HOME.mapData[key];
    const fig = document.createElement("figure");
    fig.className = "mapfig";
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "mapbox";
    btn.removeAttribute("title");
    if (d && d.image) {
      const img = document.createElement("img");
      img.className = "mapthumb";
      img.alt = title;
      img.src = d.image;
      btn.appendChild(img);
    } else {
      btn.className = "mapbox loading";
      btn.textContent = HOME.mapErr || "正在载入…";
    }
    btn.addEventListener("click", () => homeOpenMap(key, title));
    const cap = document.createElement("figcaption");
    cap.textContent = title;
    fig.appendChild(btn);
    fig.appendChild(cap);
    grid.appendChild(fig);
  }
  box.appendChild(grid);
}

function homeRenderTransit() {
  const box = $("home-transit");
  if (!HOME.transit.length) {
    showPaneState(box, "bad", HOME.transitErr || "交通指引没读到", () => { HOME.transitErr = ""; homeLoad(true); });
    return;
  }
  box.className = "transitlist";
  box.innerHTML = HOME.transit.map((t) =>
    `<div class="tritem"><div class="trititle">${esc(t.campus)}</div><p>${esc(t.body)}</p></div>`).join("");
}

function homeRenderCal() {
  const box = $("home-cal");
  const c = HOME.cal;
  if (!c || !c.data || !c.data.image) {
    showPaneState(box, "bad", HOME.calErr || "校历图没读到", () => { HOME.calErr = ""; homeLoad(true); });
    return;
  }
  $("home-cal-term").textContent = `${c.data.term} 学期`;
  box.className = "";
  box.innerHTML = `<img class="calimg" id="home-cal-img" alt="${esc(c.data.term)} 校历">`;
  const img = $("home-cal-img");
  img.src = c.data.image;
  img.addEventListener("click", () => showImageOverlay(`${c.data.term} 学期校历`, c.data.image, "点「适应窗口」临时缩小，滚动看整周"));
}

function homeRenderPhones() {
  const box = $("home-phones");
  if (HOME.phonesErr && !HOME.phones.length) {
    showPaneState(box, "bad", HOME.phonesErr, () => { HOME.phonesErr = ""; homeLoad(true); });
    return;
  }
  const q = HOME.phoneQ.trim();
  const list = HOME.phones.filter((p) => !q || p.dept.includes(q) || String(p.number).includes(q));
  box.className = "phonelist";
  box.innerHTML = list.length
    ? list.map((p) => `<div class="phonerow"><span>${esc(p.dept)}</span><b>${esc(p.number)}</b></div>`).join("")
    : '<div class="hint">没有匹配的部门</div>';
}

async function homeOpenMap(key, title) {
  const cached = HOME.mapData[key];
  if (cached && cached.image) {
    showMapOverlay(key, title, `${cached.width}×${cached.height} · ${(cached.bytes / 1048576).toFixed(1)} MB · 番禺校区`,
      cached.image, cached.width, cached.height);
    return;
  }
  showImageOverlay(title, "", "正在下载…");
  try {
    const r = await invoke("cmd_campus_map", { key });
    if (!r.ok) {
      showImageOverlay(title, "", r.error || "地图没读到");
      return;
    }
    const d = r.data.data;
    showMapOverlay(key, title, `${d.width}×${d.height} · ${(d.bytes / 1048576).toFixed(1)} MB · 番禺校区`,
      d.image, d.width, d.height);
  } catch (e) {
    showImageOverlay(title, "", String(e));
  }
}

/// 3D 鸟瞰图上的 1–31 编号点位（像素坐标取自图上的红色编号圆，图像 5905×3740）。
/// 图例原文：23 与 24 两个编号都指实验动物中心，所以两行名字相同。
const MAP_LEGEND = [
  [1, "南山广场", "Nanshan Square", 2231, 2020],
  [2, "厚德楼", "Houde Building", 2518, 2143],
  [3, "行政楼", "Administration Building", 2994, 1870],
  [4, "礼堂", "Auditorium", 3273, 1680],
  [5, "紫荆山", "Zijing Hill", 3000, 1594],
  [6, "紫荆亭", "Zijing Pavilion", 3045, 1486],
  [7, "医务室", "Medical Clinic", 3571, 1506],
  [8, "立心苑", "Lixin Building", 3369, 1209],
  [9, "立德苑", "Lide Building", 3721, 1038],
  [10, "沐阳湖", "Muyang Lake", 3356, 848],
  [11, "沐阳桥", "Muyang Bridge", 3222, 901],
  [12, "食堂", "Canteen", 2758, 1101],
  [13, "图书馆", "Library", 2714, 1387],
  [14, "凤铃桥", "Fengling Bridge", 2427, 1361],
  [15, "学生活动中心", "Student Activity Center", 2134, 1224],
  [16, "紫霞湖", "Zixia Lake", 2372, 1599],
  [17, "凤凰桥", "Fenghuang Bridge", 2056, 1463],
  [18, "紫霞亭", "Zixia Pavilion", 2032, 1376],
  [19, "博学楼", "Boxue Building", 1688, 1701],
  [20, "体育馆", "Gymnasium", 1012, 1486],
  [21, "田径场", "Athletic Field", 808, 1326],
  [22, "解剖楼", "Anatomy Building", 1256, 1256],
  [23, "实验动物中心", "Experimental Animal Center", 1394, 1202],
  [24, "实验动物中心", "Experimental Animal Center", 1884, 667],
  [25, "科技大楼", "Science and Technology Building", 1938, 484],
  [26, "映月湖", "Yingyue Lake", 2253, 816],
  [27, "映月桥", "Yingyue Bridge", 2323, 736],
  [28, "青春广场", "Youth Square", 2769, 713],
  [29, "立信苑", "Lixin Building", 2863, 564],
  [30, "学术交流中心", "Academic Exchange Center", 2279, 371],
  [31, "博贤苑", "Boxian Building", 2374, 287],
];

/// 图片/地图查看层：默认适应窗口，可切「原始大小」；地图多一列编号图例，点条目或点图上的圆点互相高亮。
function overlayEl() {
  let ov = $("img-overlay");
  if (ov) return ov;
  ov = document.createElement("div");
  ov.id = "img-overlay";
  ov.className = "overlay fit";
  ov.hidden = true;
  ov.innerHTML = '<div class="ovbar"><span id="ov-title" class="ovtitle"></span><span class="hint" id="ov-note"></span>' +
    '<span class="ovsp"></span><button class="mini" id="ov-toggle" hidden>图例</button>' +
    '<button class="mini" id="ov-fit">适应窗口</button><button class="mini" id="ov-close">关闭</button></div>' +
    '<div class="ovwrap"><aside class="ovside" id="ov-side" hidden>' +
    '<div class="ovside-head"><span>楼栋图例</span><span class="ovsp"></span><button class="mini" id="ov-side-close">收起</button></div>' +
    '<input id="ov-q" type="text" class="ovq" placeholder="搜楼名或编号" autocomplete="off"><div id="ov-list" class="ovlist"></div></aside>' +
    '<div class="ovbody" id="ov-body"><div class="ovcanvas" id="ov-canvas"><img id="ov-img" alt="">' +
    '<div class="ovdots" id="ov-dots"></div></div></div></div>';
  document.body.appendChild(ov);
  const close = () => { ov.hidden = true; $("ov-img").src = ""; };
  const setLegend = (open) => {
    const side = $("ov-side"), btn = $("ov-toggle");
    if (!side || side.hidden) return;
    side.classList.toggle("open", open);
    if (btn) btn.textContent = open ? "收起图例" : "图例";
  };
  $("ov-close").addEventListener("click", close);
  $("ov-side-close").addEventListener("click", () => setLegend(false));
  $("ov-toggle").addEventListener("click", () => {
    const side = $("ov-side");
    setLegend(!(side && side.classList.contains("open")));
  });
  $("ov-fit").addEventListener("click", () => {
    ov.classList.toggle("fit");
    const fit = ov.classList.contains("fit");
    $("ov-fit").textContent = fit ? "适应窗口" : "原始大小";
    if (fit) ovFitReset();
  });
  ov.addEventListener("click", (e) => { if (e.target === ov) close(); });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape") ov.hidden = true; });
  return ov;
}

/// 清掉放大时写的行内尺寸，回到「适应窗口」
function ovFitReset() {
  const img = $("ov-img");
  if (!img) return;
  img.style.maxWidth = "";
  img.style.maxHeight = "";
  img.style.width = "";
  img.style.height = "";
  const canvas = $("ov-canvas");
  if (canvas) canvas.style.width = "";
  const body = $("ov-body");
  if (body) { body.scrollLeft = 0; body.scrollTop = 0; }
}

/// 把地图放大到视口宽度的 2.4 倍，并把该点位滚到视口中心（适应窗口时整图太小，圈出来也看不见）
function ovZoomTo(spot) {
  const ov = $("img-overlay"), img = $("ov-img"), body = $("ov-body"), canvas = $("ov-canvas");
  if (!ov || !img || !body || !canvas || !img.naturalWidth) return;
  const W0 = Number(ov.dataset.w) || img.naturalWidth;
  const H0 = Number(ov.dataset.h) || img.naturalHeight;
  const base = body.clientWidth || window.innerWidth;
  const w = Math.min(img.naturalWidth, Math.max(900, Math.round(base * 2.4)));
  const h = w * (H0 / W0);
  ov.classList.remove("fit");
  $("ov-fit").textContent = "原始大小";
  img.style.maxWidth = "none";
  img.style.maxHeight = "none";
  img.style.width = `${w}px`;
  img.style.height = `${h}px`;
  canvas.style.width = `${w}px`;
  body.scrollLeft = (spot[3] / W0) * w - body.clientWidth / 2;
  body.scrollTop = (spot[4] / H0) * h - body.clientHeight / 2;
}

function ovSelect(n, fromDot) {
  const ov = $("img-overlay");
  if (!ov) return;
  for (const d of ov.querySelectorAll(".ovdot")) d.classList.toggle("sel", Number(d.dataset.n) === n);
  for (const r of ov.querySelectorAll(".ovrow")) r.classList.toggle("sel", Number(r.dataset.n) === n);
  const spot = MAP_LEGEND.find((s) => s[0] === n);
  if (spot) $("ov-note").textContent = `${n} ${spot[1]} · ${spot[2]}`;
  if (spot && !fromDot) ovZoomTo(spot);
  if (!fromDot && window.innerWidth <= 760) {
    const side = $("ov-side");
    if (side) side.classList.remove("open");
    const btn = $("ov-toggle");
    if (btn) btn.textContent = "图例";
  }
  const row = ov.querySelector(`.ovrow[data-n="${n}"]`);
  if (fromDot && row) row.scrollIntoView({ block: "nearest" });
}

function showImageOverlay(title, src, note) {
  const ov = overlayEl();
  ovFitReset();
  ov.dataset.w = "";
  ov.dataset.h = "";
  ov.classList.add("fit");
  $("ov-fit").textContent = "适应窗口";
  $("ov-side").hidden = true;
  $("ov-side").classList.remove("open");
  $("ov-toggle").hidden = true;
  $("ov-dots").innerHTML = "";
  $("ov-list").innerHTML = "";
  $("ov-title").textContent = title || "";
  $("ov-note").textContent = note || "";
  $("ov-img").src = src || "";
  ov.hidden = false;
}

function showMapOverlay(key, title, note, src, w, h) {
  const ov = overlayEl();
  ovFitReset();
  ov.classList.add("fit");
  ov.dataset.w = String(w || 0);
  ov.dataset.h = String(h || 0);
  $("ov-fit").textContent = "适应窗口";
  $("ov-title").textContent = title || "";
  $("ov-note").textContent = note || "";
  $("ov-img").src = src || "";
  const spots = key === "xydt1" ? MAP_LEGEND : [];
  const dots = $("ov-dots"), list = $("ov-list"), side = $("ov-side");
  dots.innerHTML = "";
  list.innerHTML = "";
  side.hidden = !spots.length;
  side.classList.toggle("open", !!spots.length && window.innerWidth > 760);
  $("ov-toggle").hidden = !spots.length;
  $("ov-toggle").textContent = side.classList.contains("open") ? "收起图例" : "图例";
  ov.hidden = false;
  if (!spots.length) return;
  const W = w || 5905, H = h || 3740;
  for (const [n, zh, en, x, y] of spots) {
    const d = document.createElement("button");
    d.className = "ovdot";
    d.dataset.n = n;
    d.style.left = (x / W * 100).toFixed(3) + "%";
    d.style.top = (y / H * 100).toFixed(3) + "%";
    d.title = `${n} ${zh} ${en}`;
    d.addEventListener("click", () => ovSelect(n, true));
    dots.appendChild(d);
  }
  const render = (q) => {
    const kw = q.toLowerCase();
    const rows = spots.filter(([n, zh, en]) => !kw || zh.includes(q) || en.toLowerCase().includes(kw) || String(n) === q);
    list.innerHTML = rows.length
      ? rows.map(([n, zh, en]) => `<div class="ovrow" data-n="${n}"><b>${n}</b><span>${esc(zh)}</span><em>${esc(en)}</em></div>`).join("")
      : '<div class="hint">没有匹配的编号或楼名</div>';
    for (const r of list.querySelectorAll("[data-n]")) r.addEventListener("click", () => ovSelect(Number(r.dataset.n), false));
  };
  render("");
  const q = $("ov-q");
  q.value = "";
  q.oninput = () => render(q.value.trim());
}

const SEC_TITLE = { home: "首页", msg: "消息", svc: "教务", card: "校园卡", net: "校园网", settings: "设置" };

function setSection(name) {
  state.sec = name;
  for (const a of document.querySelectorAll("#tb-actions .seacts")) {
    a.classList.toggle("on", a.dataset.sec === name);
  }
  for (const b of document.querySelectorAll(".sb-item")) {
    b.classList.toggle("active", b.dataset.sec === name);
  }
  el.secHome.hidden = name !== "home";
  el.msgpane.hidden = name !== "msg";
  el.secMsg.hidden = name !== "msg";
  el.secSvc.hidden = name !== "svc";
  el.secCard.hidden = name !== "card";
  el.secNet.hidden = name !== "net";

  el.secSettings.hidden = name !== "settings";
  if (name === "settings") settingsEnter();
  el.tbTitle.textContent = SEC_TITLE[name] || "";
  el.btnSettings.classList.toggle("active", name === "settings");
  // 设置页不是消息区，正文面板收起
  if (name !== "msg") closeDetail();
  if (name === "svc") {
    // 未登录也要进 eduLoad：课表缓存是独立的，eduLoad 自己会按“没登录但先取缓存”处理。
    if (typeof eduLoad === "function") eduLoad(eduActiveTab());
    // 校外：进入服务区就把 WebVPN 的资源清单拉下来自己渲染；校内直接读门户
    invoke("cmd_net_status", { account: "" }).then((r) => {
      if (r.ok && r.data && r.data.phase === "off_campus") {
        if (portalCard) portalCard.hidden = true;
        loadVpnGroups().catch(() => {});
      } else {
        if (vpnGroups) vpnGroups.hidden = true;
        loadPortal().catch(() => {});
      }
    }).catch(() => {});
  }
  if (name === "home") homeEnter();
  if (name === "card") cardEnter();
  // 校园网与自助服务账号已经并成一页：进页面一起刷新网络状态与账号块
  if (name === "net") netEnter();
  applyFoot();
}

document.querySelectorAll(".sb-item").forEach((b) => {
  b.addEventListener("click", () => setSection(b.dataset.sec));
});

// ---------- 消息区的两个视图 ----------
function setView(name) {
  state.tab = name;
  for (const v of document.querySelectorAll(".view")) {
    v.classList.toggle("active", v.dataset.view === name);
  }
  closeDetail();
}

document.querySelectorAll(".view").forEach((v) => {
  v.addEventListener("click", () => {
    setView(v.dataset.view);
    loadTab();
  });
});

// ---------- 设置页 ----------
// 进设置前记住来源：从「账号」进来就回「账号」，其余区沿用原来回消息区的行为
el.btnSettings.addEventListener("click", () => {
  if (state.sec === "settings") {
    setSection(state.retSec || "msg");
    state.retSec = "msg";
    return;
  }
  state.retSec = state.sec === "acc" ? "acc" : "msg";
  setSection("settings");
});

// ---------- 主题 ----------
const THEME_KEY = "gzhmubox.theme";

const THEMES = ["dark", "paper", "ink", "sepia", "forest", "night-blue"];

// 旧版存过 light（白）/ mono（灰阶），这两套已删：light 并到 paper，mono 回退默认。
const THEME_ALIAS = { light: "paper", mono: "dark" };

// 跟随系统：深色用「黑色」，浅色用「白色」；只影响 auto 这一种选择。
const sysDark = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;

function resolveTheme(name) {
  if (name === "auto") return sysDark && sysDark.matches ? "dark" : "paper";
  return THEMES.includes(name) ? name : "dark";
}

function applyTheme(name) {
  const want = THEME_ALIAS[name] || name;
  const choice = want === "auto" || THEMES.includes(want) ? want : "dark";
  const t = resolveTheme(choice);
  document.documentElement.setAttribute("data-theme", t);
  document.documentElement.setAttribute("data-theme-choice", choice);
  try { localStorage.setItem(THEME_KEY, choice); } catch (_) {}
  markThemeButtons();
}

function currentTheme() {
  return document.documentElement.getAttribute("data-theme") || "dark";
}

// 用户选的那一项（可能是 auto），用来给按钮打选中态和判断要不要跟随系统变化。
function currentThemeChoice() {
  return document.documentElement.getAttribute("data-theme-choice") || currentTheme();
}

function markThemeButtons() {
  const cur = currentThemeChoice();
  for (const b of document.querySelectorAll(".themeopt")) {
    b.classList.toggle("active", b.dataset.theme === cur);
  }
}

function initTheme() {
  let saved = null;
  try { saved = localStorage.getItem(THEME_KEY); } catch (_) {}
  applyTheme(saved || "dark");
}

if (sysDark) {
  const onSysChange = () => { if (currentThemeChoice() === "auto") applyTheme("auto"); };
  if (sysDark.addEventListener) sysDark.addEventListener("change", onSysChange);
  else if (sysDark.addListener) sysDark.addListener(onSysChange);
}

for (const b of document.querySelectorAll(".themeopt")) {
  b.addEventListener("click", () => applyTheme(b.dataset.theme));
}

// ---------- 设置页：日志 / 环境 / 数据 / 更新 / 通道 / 关于 ----------
// 失败有两条路：Resp.ok=false，或 invoke 直接 reject；两条都要落到对应区域。
const REPO_URL = "https://github.com/qzhengpyuan/gzhmubox";
const LICENSE_URL = REPO_URL + "/blob/main/LICENSE";
const AUTO_UPDATE_KEY = "autoUpdateCheck";
const CHANNEL_LABEL = { auto: "自动", direct: "仅直连", vpn: "仅 WebVPN" };
const ROUTE_LABEL = { direct: "直连", vpn: "WebVPN" };

const DIAG = { info: null, log: "", channel: "auto" };

let appInfoTask = null;
let updateBusy = false;

function callCmd(cmd, args) {
  try {
    return Promise.resolve(invoke(cmd, args)).catch((e) => ({ ok: false, error: String(e) }));
  } catch (e) {
    return Promise.resolve({ ok: false, error: String(e) });
  }
}

// 环境与关于两组共用一次 cmd_app_info，失败后下次调用重新取。
function appInfo(force) {
  if (force) appInfoTask = null;
  if (!appInfoTask) {
    appInfoTask = callCmd("cmd_app_info").then((r) => {
      if (!r.ok) appInfoTask = null;
      else DIAG.info = r.data || {};
      return r;
    });
  }
  return appInfoTask;
}

function fmtBytes(n) {
  const b = Number(n) || 0;
  if (b < 1024) return b + " B";
  if (b < 1048576) return (b / 1024).toFixed(1) + " KB";
  return (b / 1048576).toFixed(1) + " MB";
}

function setMsg(id, text, bad) {
  const box = $(id);
  if (!box) return;
  box.textContent = text || "";
  box.classList.toggle("bad", !!bad);
}

function infoRows(box, rows) {
  if (!box) return;
  box.innerHTML = rows.map(([k, v]) =>
    `<div class="inforow"><span class="k">${esc(k)}</span><span class="v">${esc(v)}</span></div>`).join("");
}

function addNote(boxId, text, bad) {
  const box = $(boxId);
  if (!box) return;
  const old = box.querySelector(".setnote");
  if (old) old.remove();
  const note = document.createElement("div");
  note.className = "setnote" + (bad ? " bad" : "");
  note.textContent = text;
  box.appendChild(note);
}

function autoUpdateOn() {
  try { return localStorage.getItem(AUTO_UPDATE_KEY) === "1"; } catch (_) { return false; }
}

function setAutoUpdate(on) {
  try { localStorage.setItem(AUTO_UPDATE_KEY, on ? "1" : ""); } catch (_) {}
}

function envRender(d) {
  d = d || {};
  const box = $("env-info");
  if (!box) return;
  const channel = CHANNEL_LABEL[d.channel] || d.channel || "-";
  const route = ROUTE_LABEL[d.channel_resolved] || d.channel_resolved || "";
  const platform = [d.platform, d.arch].filter(Boolean).join(" ") + (d.android ? " Android" : "");
  // Android 上系统不让打开应用私有目录，两个「打开目录」按钮留在这里只会报错，直接收起来。
  const openLog = $("btn-log-open");
  if (openLog) openLog.hidden = !!d.android;
  const openData = $("btn-open-data");
  if (openData) openData.hidden = !!d.android;
  infoRows(box, [
    ["版本", d.version || "-"],
    ["平台", platform || "-"],
    ["通道", route ? channel + " / " + route : channel],
    ["数据目录", d.data_dir || "-"],
    ["数据库", fmtBytes(d.db_bytes)],
    ["缓存", fmtBytes(d.cache_bytes) + "，" + (d.cache_files || 0) + " 个文件"],
  ]);
}

async function aboutRender() {
  const box = $("about-info");
  if (!box) return;
  const r = await appInfo();
  if (!r.ok) { showPaneState(box, "bad", r.error || "读取版本信息失败", aboutRender); return; }
  const d = DIAG.info || r.data || {};
  infoRows(box, [
    ["版本", d.version || "-"],
    ["构建时间", d.build_time || "-"],
    ["许可证", "MIT"],
    ["仓库", REPO_URL],
    ["问题反馈", REPO_URL + "/issues"],
  ]);
}

function logRender(d) {
  const lines = (d && d.lines) || [];
  DIAG.log = lines.join("\n");
  const view = $("log-view");
  if (view) {
    view.textContent = DIAG.log || "暂无日志";
    view.scrollTop = view.scrollHeight;
  }
  const total = (d && d.total) || 0;
  const file = (d && d.file) || "";
  setMsg("log-meta", `显示 ${lines.length} 行，共 ${total} 行` + (file ? "，文件 " + file : ""), false);
}

function logFail(text) {
  DIAG.log = "";
  const view = $("log-view");
  if (view) view.textContent = "";
  setMsg("log-meta", text, true);
}

async function diagLoad(force) {
  const info = appInfo(!!force);
  const tail = callCmd("cmd_log_tail", { limit: 200 });
  const [ri, rt] = await Promise.all([info, tail]);
  if (ri.ok) envRender(DIAG.info || ri.data || {});
  else showPaneState($("env-info"), "bad", ri.error || "读取环境信息失败", () => diagLoad(true));
  if (rt.ok) logRender(rt.data || {});
  else logFail(rt.error || "读取日志失败");
}

async function logCopy() {
  if (!DIAG.log) { setMsg("log-meta", "没有可复制的日志", true); return; }
  const done = await copyText(DIAG.log);
  setMsg("log-meta", done ? `已复制 ${DIAG.log.split("\n").length} 行` : "复制失败：剪贴板不可用", !done);
}

async function logExport() {
  setMsg("log-meta", "正在导出…", false);
  const r = await callCmd("cmd_log_export");
  if (!r.ok) { setMsg("log-meta", r.error || "导出日志失败", true); return; }
  const d = r.data || {};
  const size = d.bytes ? "，" + fmtBytes(d.bytes) : "";
  const tail = DIAG.info && DIAG.info.android ? "（导出后可直接用「复制」发出去）" : "";
  setMsg("log-meta", `已导出 ${d.lines || 0} 行${size}，路径 ${d.path || ""}${tail}`, false);
}

async function logClear() {
  const r = await callCmd("cmd_log_clear");
  if (!r.ok) { setMsg("log-meta", r.error || "清空日志失败", true); return; }
  logRender({ lines: [], total: 0, file: "" });
  setMsg("log-meta", "日志已清空", false);
}

async function logOpen() {
  const dir = (DIAG.info && DIAG.info.log_dir) || "";
  if (!dir) { setMsg("log-meta", "还没读到日志目录，先刷新", true); return; }
  const r = await callCmd("cmd_open_path", { path: dir });
  if (r.ok) { setMsg("log-meta", "已打开 " + dir, false); return; }
  setMsg("log-meta", (r.error || "打不开日志目录") + "，路径 " + dir, true);
}

// 通道切换与清缓存会改环境组的通道、缓存两行，重取一次 app_info。
function envRefresh() {
  appInfo(true).then((r) => { if (r.ok) envRender(DIAG.info || r.data || {}); });
}

function cacheFill(d, note) {
  const box = $("cache-info");
  if (!box) return;
  const s = d || {};
  const items = s.items || [];
  const rows = [];
  if (note) rows.push(["状态", note]);
  rows.push(
    ["总占用", fmtBytes(s.total_bytes)],
    ["缓存", fmtBytes(s.cache_bytes)],
    ["数据库", fmtBytes(s.db_bytes)],
    ["文件数", String(s.files || 0)],
  );
  infoRows(box, rows);
  const list = document.createElement("div");
  list.className = "fillist";
  for (const it of items.slice(0, 6)) {
    const row = document.createElement("div");
    row.className = "filrow";
    const name = document.createElement("span");
    name.className = "fname";
    name.textContent = it.name || "-";
    const size = document.createElement("span");
    size.className = "fsize";
    size.textContent = fmtBytes(it.bytes);
    row.appendChild(name);
    row.appendChild(size);
    list.appendChild(row);
  }
  if (items.length > 6) {
    const more = document.createElement("span");
    more.className = "filmore";
    more.textContent = "其余 " + (items.length - 6) + " 个文件";
    list.appendChild(more);
  }
  box.appendChild(list);
}

async function cacheRender() {
  const box = $("cache-info");
  if (box) showPaneState(box, "", "读取中…", null);
  const r = await callCmd("cmd_cache_stats");
  if (!r.ok) { showPaneState(box, "bad", r.error || "读取缓存信息失败", cacheRender); return; }
  cacheFill(r.data || {});
}

async function cacheClear() {
  const box = $("cache-info");
  const r = await callCmd("cmd_cache_clear");
  if (!r.ok) { showPaneState(box, "bad", r.error || "清理缓存失败", cacheClear); return; }
  cacheFill(r.data || {}, "已清理缓存");
  envRefresh();
}

async function openDir() {
  const info = DIAG.info || {};
  const path = info.data_dir || "";
  if (!path) { addNote("cache-info", "还没读到目录，先刷新", true); return; }
  const r = await callCmd("cmd_open_path", { path });
  if (r.ok) return;
  addNote("cache-info", (r.error || "打不开目录") + "，路径 " + path, true);
}

async function checkUpdate() {
  if (updateBusy) return;
  updateBusy = true;
  const btn = $("btn-check-update");
  if (btn) btn.disabled = true;
  setMsg("update-msg", "正在检查…", false);
  const r = await callCmd("cmd_check_update");
  if (btn) btn.disabled = false;
  updateBusy = false;
  if (!r.ok) { setMsg("update-msg", r.error || "检查更新失败", true); return; }
  const d = r.data || {};
  if (!d.has_update) {
    setMsg("update-msg", ("已是最新版 " + (d.current || "")).trim(), false);
    return;
  }
  const box = $("update-msg");
  if (!box) return;
  box.textContent = "";
  box.classList.remove("bad");
  box.appendChild(document.createTextNode(`发现新版本 ${d.latest || ""}，当前 ${d.current || ""} `));
  const open = document.createElement("button");
  open.className = "mini";
  open.textContent = "打开发布页";
  open.addEventListener("click", () => {
    const url = d.page_url || REPO_URL + "/releases";
    callCmd("cmd_open_url", { url }).then((x) => {
      if (!x.ok) addNote("update-msg", (x.error || "打不开链接") + "，地址 " + url, true);
    });
  });
  box.appendChild(open);
}

async function channelLoad() {
  const r = await callCmd("cmd_channel_mode_get");
  if (!r.ok) { setMsg("channel-msg", r.error || "读取通道失败", true); return; }
  const mode = CHANNEL_LABEL[r.data] ? r.data : "auto";
  DIAG.channel = mode;
  const sel = $("set-channel");
  if (sel) sel.value = mode;
  setMsg("channel-msg", "当前：" + CHANNEL_LABEL[mode], false);
}

async function channelSet() {
  const sel = $("set-channel");
  if (!sel) return;
  const mode = sel.value;
  setMsg("channel-msg", "正在切换…", false);
  const r = await callCmd("cmd_channel_mode_set", { mode });
  if (!r.ok) {
    setMsg("channel-msg", r.error || "切换通道失败", true);
    sel.value = DIAG.channel;
    return;
  }
  DIAG.channel = CHANNEL_LABEL[r.data] ? r.data : mode;
  sel.value = DIAG.channel;
  setMsg("channel-msg", "当前：" + CHANNEL_LABEL[DIAG.channel], false);
  envRefresh();
}

function openUrl(url, boxId) {
  callCmd("cmd_open_url", { url }).then((r) => {
    if (!r.ok) addNote(boxId, (r.error || "打不开链接") + "，地址 " + url, true);
  });
}

function settingsEnter() {
  credRender();
  showKeywords();
  markThemeButtons();
  aboutRender();
  diagLoad();
  channelLoad();
  cacheRender();
}

function initSettings() {
  const on = (id, fn) => { const b = $(id); if (b) b.addEventListener("click", fn); };
  on("btn-log-refresh", () => diagLoad(true));
  on("btn-log-copy", logCopy);
  on("btn-log-export", logExport);
  on("btn-log-clear", logClear);
  on("btn-log-open", logOpen);
  on("btn-cache-clear", cacheClear);
  on("btn-open-data", openDir);
  on("btn-check-update", checkUpdate);
  on("btn-open-repo", () => openUrl(REPO_URL, "about-info"));
  on("btn-open-issues", () => openUrl(REPO_URL + "/issues", "about-info"));
  on("btn-open-license", () => openUrl(LICENSE_URL, "about-info"));

  const ch = $("set-channel");
  if (ch) ch.addEventListener("change", channelSet);

  const auto = $("set-auto-update");
  if (auto) {
    auto.checked = autoUpdateOn();
    auto.addEventListener("change", () => setAutoUpdate(auto.checked));
  }
  if (autoUpdateOn()) setTimeout(checkUpdate, 2000);
}

// ---------- 事件绑定 ----------
function setActiveTab(name) {
  setView(name);
}


// 切换搜索范围立刻重查（不用再点一次搜索）
el.scope.addEventListener("change", () => { if (el.q.value.trim()) doSearch(); });

el.btnRefresh.addEventListener("click", async () => {
  state.fetching = true;
  busy(true, "正在抓取各站点（站点维护时会等超时，最长约 40 秒）…");
  try {
    const resp = await invoke("cmd_refresh");
    if (resp.ok) {
      const d = resp.data;
      let msg = `抓取完成：本次 ${d.fetched} 条，新增 ${d.fresh} 条，库内共 ${d.total} 条`;
      if (d.maintenance.length) {
        msg += ` ｜ ${d.maintenance.length} 个站点维护中：${d.maintenance.join("、")}`;
      }
      if (d.errors.length) {
        msg += ` ｜ ${d.errors.length} 个地址失败`;
      }
      setStatus(msg);
    } else {
      setStatus("抓取失败：" + resp.error);
    }
    state.fetching = false;   // 先解除，下面的 loadTab 才不会跳过状态栏还原
    await loadTab();
  } finally {
    state.fetching = false;
    busy(false);
  }
});




listen("body-progress", (e) => {
  const [done, total] = e.payload;
  const pct = total ? Math.round((done / total) * 100) : 0;
  setStatus(`正在抓取正文 ${done}/${total}（${pct}%）…`);
});

function doSearch() {
  loadTab();
}

let searchTimer = null;
el.q.addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    loadTab();
  }, 450);
});

el.q.addEventListener("keydown", (e) => {
  if (e.key === "Enter") doSearch();
  if (e.key === "Escape") { el.q.value = ""; loadTab(); }
});

el.days.addEventListener("change", loadTab);
el.site.addEventListener("change", loadTab);

el.btnCloseDetail.addEventListener("click", closeDetail);
// 点列表的空白处也收起右侧详情；点表头或行不动（行有自己的开关逻辑）。
const msgLists = document.querySelector("#sec-msg .lists");
if (msgLists) msgLists.addEventListener("click", (e) => {
  if (el.detail.hidden) return;
  if (e.target.closest("tr") || e.target.closest("thead")) return;
  closeDetail();
});
if (el.btnBackDetail) el.btnBackDetail.addEventListener("click", closeDetail);
el.btnOpenWeb.addEventListener("click", () => {
  if (state.detailUrl) openInBrowser(state.detailUrl);
});

el.btnSaveKw.addEventListener("click", () => saveKeywords());
el.btnAddKw.addEventListener("click", () => {
  el.kwGroups.appendChild(kwGroupEl({ name: "新分组", on: true, words: [] }));
  const boxes = el.kwGroups.querySelectorAll(".kwgroup");
  const last = boxes[boxes.length - 1];
  if (last) last.querySelector(".kw-name").select();
});

el.btnResetKw.addEventListener("click", () => renderKwGroups(DEFAULT_KW_GROUPS));

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !el.detail.hidden) closeDetail();
});

// ---------- 启动 ----------
async function boot() {
  // 站点下拉（失败不影响主流程）
  try {
    const sites = await invoke("cmd_sites");
    if (sites && sites.ok) {
      for (const [key, name] of sites.data) {
        const o = document.createElement("option");
        o.value = key; o.textContent = name;
        el.site.appendChild(o);
      }
    }
  } catch (e) {
    console.error("cmd_sites 失败", e);
  }
  await bootRest();
}

async function bootRest() {
  // 先渲染库里的数据（秒开），再后台抓一次
  setView("watch");
  await loadTab();
  setTimeout(async () => {
    try { await el.btnRefresh.click(); } catch (_) {}
  }, 400);
}

// ---------- 校园门户登录 ----------
// 设计：验证码和密码都由用户在弹出的窗口里自己填，程序只做三件事：
//   ① 打开门户窗口 ② 检测是否登录成功 ③ 读磁盘上保存的登录态
// cookie 由 WebKitGTK 自己持久化到 ~/.local/share/cn.gzmu.gzhmubox/cookies，
// 所以登录过一次之后，下次启动程序仍然认得。

// 抓门户页面上的功能入口与用户信息，显示在状态栏


// ---------- 服务区：门户登录状态 +（登录后的）WebVPN 资源清单 ----------
// 门户的 8 个业务系统入口原来靠 WebView 里抓页面拿地址，WebView 方案撤掉后
// 统一由 cmd_webvpn_groups 返回的资源清单替代：点一条就是它的加密地址。

// ---------- 统一身份认证（自己发请求登录，不经过 WebView） ----------
const SSO = {
  form: $("sso-form"),
  account: $("sso-account"), password: $("sso-password"), captcha: $("sso-captcha"),
  img: $("sso-capimg"), remember: $("sso-remember"), msg: $("sso-msg"),
  msg2: $("sso-msg2"),
};

function ssoMsg(t) { if (SSO.msg) SSO.msg.textContent = t || ""; }
function ssoMsg2(t) { if (SSO.msg2) SSO.msg2.textContent = t || ""; }

// "login" = 第一段统一身份认证；"vpn" = 第二段 WebVPN 代理授权
SSO.mode = "login";

async function ssoRefreshCaptcha(quiet = false) {
  const cmd = SSO.mode === "vpn" ? "cmd_sso_begin_vpn" : "cmd_sso_begin";
  if (!quiet) ssoMsg(SSO.mode === "vpn" ? "正在取 WebVPN 授权验证码…" : "正在取验证码…");
  const r = await invoke(cmd).catch((e) => ({ ok: false, error: String(e) }));
  if (r && r.ok) {
    SSO.img.src = "data:image/png;base64," + r.data.captcha;
    SSO.captcha.value = "";
    SSO.route = SSO.mode === "vpn" ? "WebVPN 授权" : r.data.mode === "webvpn" ? "校外 WebVPN" : "校园网直连";
    if (!quiet) ssoMsg("验证码已刷新 · " + SSO.route);
    SSO.captcha.focus();
    return true;
  }
  if (!quiet) ssoMsg((r && r.error) || "取验证码失败");
  return false;
}

async function ssoSaved() {
  const r = await invoke("cmd_sso_saved").catch(() => null);
  if (!r || !r.ok) return;
  if (r.data.account) SSO.account.value = r.data.account;
  if (r.data.password) SSO.password.value = r.data.password;
  SSO.remember.checked = !!r.data.remember;
}

async function ssoSubmit() {
  const account = SSO.account.value.trim();
  const password = SSO.password.value;
  const captcha = SSO.captcha.value.trim();
  if (!account || !password || !captcha) { ssoMsg("账号、密码、验证码都要填"); return; }
  const stage2 = SSO.mode === "vpn";
  ssoMsg(stage2 ? "正在做 WebVPN 授权…" : "正在登录…");
  const cmd = stage2 ? "cmd_sso_login_vpn" : "cmd_sso_login";
  const r = await invoke(cmd, {
    account, password, captcha, remember: SSO.remember.checked,
  }).catch((e) => ({ ok: false, error: String(e) }));
  if (r && r.ok) {
    if (!stage2 && r.data.need_stage2) {
      // 第一段过了，WebVPN 还要再授权一次：换那张验证码，接着在这里填
      SSO.mode = "vpn";
      SSO.img.src = "data:image/png;base64," + r.data.captcha;
      SSO.captcha.value = "";
      ssoMsg(r.data.message || "WebVPN 还要再授权一次：再填一次验证码");
      SSO.captcha.focus();
      eduStatus();
      return;
    }
    SSO.mode = "login";
    ssoMsg(r.data.message || "登录完成");
    SUBS.sso = true;
    // 课表缓存（ EDU.courses ）登录前可能已经用离线数据填过；不清掉的话
    // eduReset 之后 eduLoad 的 kb 分支会看到 courses 非空直接返回，网格是空的，
    // 用户得手动点刷新才重建。登录成功时强制重新拉一次课表。
    EDU.courses = [];
    eduStatus();
    eduReset();
  } else {
    const msg = (r && r.error) || (stage2 ? "授权失败" : "登录失败");
    const fresh = await ssoRefreshCaptcha(true);
    ssoMsg(fresh ? msg + "（验证码已换，可重试）" : msg + "；验证码也刷新失败");
  }
}

if (SSO.img) {
  $("btn-sso-refresh").addEventListener("click", ssoRefreshCaptcha);
  SSO.img.addEventListener("click", ssoRefreshCaptcha);
  $("btn-sso-submit").addEventListener("click", ssoSubmit);
  SSO.captcha.addEventListener("keydown", (e) => { if (e.key === "Enter") ssoSubmit(); });
  $("btn-sso-out").addEventListener("click", async () => {
    await invoke("cmd_sso_logout").catch(() => {});
    SSO.mode = "login";
    ssoMsg("已清除本地会话");
    eduStatus();
    eduReset();
  });
  ssoSaved();
  // 已登录就别一进页面就取验证码：取验证码会清空 cookie 罐（含 TGC），
  // 把本来还能用的教务/门户会话一起清掉。
  (async () => {
    const on = await eduStatus();
    if (on) {
      if (EDU.vpnBlocked) {
        // eduStatus 已经把徽标设成“需重新授权”，这里不能再覆盖成“已登录教务”；
        // 也不用自动取验证码（会清 cookie 罐），让用户自己点「换一张」。
        SSO.mode = "login";
        ssoMsg("WebVPN 授权已过期：点「换一张」取验证码，再登录一次");
      } else {
        ssoMsg("已登录教务");
      }
      eduLoad(eduActiveTab());
    } else {
      ssoRefreshCaptcha();
    }
  })();
}

// ---------- 校园卡：一卡通余额 + 宿舍电费（常工控电） ----------
const POWER = {
  bal: $("power-bal"), sub: $("power-sub"), when: $("power-when"),
  chart: $("power-chart"), hint: $("power-hint"),
  sno: $("power-sno"), area: $("power-area"), building: $("power-building"),
  room: $("power-room"), cfgMsg: $("power-cfg-msg"),
};
const IDENT = {
  bal: $("ident-bal"), sub: $("ident-sub"), when: $("ident-when"), info: $("ident-info"),
};
const AREA_NAME = { 1: "番禺校区", 2: "越秀校区" };

function powerMoney(v) { return "¥" + Number(v).toFixed(2); }

function powerDays(h, bal) {
  if (!h || h.length < 2) return null;
  const t = h.slice(-8);
  const days = t.length - 1;
  const spent = t[0].balance - bal;
  if (spent <= 0 || days <= 0) return null;
  return bal / (spent / days);
}

/// 余额趋势：本机每天一条快照。x 轴按真实日期排，每个点都画出来（悬停看日期与余额），充值点标红
function powerTrend(h) {
  if (!POWER.chart) return;
  const t = (h || [])
    .filter((p) => p && /^\d{4}-\d{2}-\d{2}$/.test(String(p.date || "")) && isFinite(Number(p.balance)))
    .slice(-30);
  POWER.hist = t;
  if (t.length < 2) {
    POWER.chart.innerHTML = "";
    POWER.chart.hidden = true;
    return;
  }
  POWER.chart.hidden = false;
  const W = Math.max(260, Math.round(POWER.chart.clientWidth || 320));
  const H = 92, padL = 34, padR = 12, padT = 10, padB = 22;
  const ts = t.map((p) => Date.parse(p.date + "T00:00:00"));
  const t0 = ts[0], t1 = ts[ts.length - 1];
  const span = t1 > t0 ? t1 - t0 : 1;
  const vals = t.map((p) => Number(p.balance));
  let lo = Math.min(...vals), hi = Math.max(...vals);
  if (hi - lo < 1) { const mid = (hi + lo) / 2; lo = mid - 0.5; hi = mid + 0.5; }
  const x = (i) => padL + ((ts[i] - t0) * (W - padL - padR)) / span;
  const y = (v) => padT + ((hi - v) * (H - padT - padB)) / (hi - lo);
  const pts = t.map((p, i) => x(i).toFixed(1) + "," + y(vals[i]).toFixed(1));
  let spent = 0, spentDays = 0;
  for (let i = 1; i < t.length; i++) {
    if (vals[i] < vals[i - 1]) {
      spent += vals[i - 1] - vals[i];
      spentDays += (ts[i] - ts[i - 1]) / 86400000;
    }
  }
  const daily = spentDays > 0 ? spent / spentDays : 0;
  const ups = [];
  for (let i = 1; i < t.length; i++) if (vals[i] > vals[i - 1] + 0.01) ups.push(i);
  const dots = t.map((p, i) => {
    const up = ups.includes(i);
    return '<circle class="' + (up ? "trc" : "trdot") + '" cx="' + x(i).toFixed(1) + '" cy="' + y(vals[i]).toFixed(1) +
      '" r="' + (up ? 3 : 2.1) + '"><title>' + esc(p.date + " · " + powerMoney(vals[i]) + (up ? " · 充值" : "")) + "</title></circle>";
  }).join("");
  const labels = [];
  labels.push('<text class="trlab" x="' + padL + '" y="' + (H - 6) + '" text-anchor="start">' + esc(t[0].date.slice(5)) + "</text>");
  let lastRight = padL + 24;
  for (let i = 1; i < t.length - 1; i++) {
    const lx = x(i);
    if (lx - lastRight >= 12 && (W - padR) - lx >= 24) {
      labels.push('<text class="trlab" x="' + lx.toFixed(1) + '" y="' + (H - 6) + '" text-anchor="middle">' + esc(t[i].date.slice(5)) + "</text>");
      lastRight = lx + 24;
    }
  }
  labels.push('<text class="trlab" x="' + (W - padR) + '" y="' + (H - 6) + '" text-anchor="end">' + esc(t[t.length - 1].date.slice(5)) + "</text>");
  POWER.chart.innerHTML =
    '<svg viewBox="0 0 ' + W + " " + H + '" role="img" aria-label="余额趋势">' +
    '<path class="trarea" d="M' + x(0).toFixed(1) + "," + (H - padB) + " L" + pts.join(" L") + " L" + x(t.length - 1).toFixed(1) + "," + (H - padB) + ' Z"></path>' +
    '<polyline class="trline" points="' + pts.join(" ") + '"></polyline>' +
    dots +
    '<text class="trlab" x="2" y="' + (y(hi) + 4).toFixed(1) + '">' + hi.toFixed(0) + "</text>" +
    '<text class="trlab" x="2" y="' + (y(lo) + 4).toFixed(1) + '">' + lo.toFixed(0) + "</text>" +
    labels.join("") +
    "</svg>" +
    '<div class="trnote">近 ' + t.length + " 条快照（" + esc(t[0].date) + " ~ " + esc(t[t.length - 1].date) + "） · " +
    (daily > 0 ? "日均 " + powerMoney(daily) : "余额没有净减少") +
    (ups.length ? " · 充值 " + ups.length + " 次" : "") + "</div>";
}

async function powerStatus() {
  if (!POWER.bal) return;
  const r = await invoke("cmd_power_status").catch(() => null);
  if (!r || !r.ok) return;
  const d = r.data || {};
  POWER.cfg = d.config || {};
  if (POWER.cfg.area) POWER.area.value = POWER.cfg.area;
  if (POWER.cfg.sno) POWER.sno.value = POWER.cfg.sno;
  if (POWER.cfg.room) POWER.room.value = POWER.cfg.room;
  // 配置里的楼栋先占一个选项：楼栋清单还没拉回来（或拉失败）时，下拉框也不会是空的
  const bid = String(POWER.cfg.buildingid || "");
  if (bid && ![...POWER.building.options].some((o) => o.value === bid)) {
    const o = document.createElement("option");
    o.value = bid;
    o.textContent = POWER.cfg.building || bid;
    POWER.building.appendChild(o);
    POWER.building.value = bid;
  }
  powerTrend(d.history || []);
  recheckLow();
  if (POWER.cfg.room) {
    POWER.when.textContent = (POWER.cfg.areaname || AREA_NAME[POWER.cfg.area] || "") + " " + (POWER.cfg.building || "（没选楼栋）") + " " + POWER.cfg.room;
  }
}

async function powerBuildings(keep) {
  const area = POWER.area.value;
  POWER.cfgMsg.textContent = "正在拉楼栋…";
  const r = await invoke("cmd_power_buildings", { area }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    POWER.cfgMsg.textContent = (r && r.error) || "拉楼栋失败";
    return;
  }
  // 楼号按数字排：接口顺序是「1#、15栋、2#…」这种乱序，25 栋翻起来费劲
  const bidNum = (s) => { const m = String(s || "").match(/^\s*(\d+)/); return m ? Number(m[1]) : 9999; };
  const list = (r.data || []).slice().sort((a, b) => bidNum(a.building) - bidNum(b.building) || String(a.building).localeCompare(String(b.building)));
  POWER.building.innerHTML = "";
  for (const b of list) {
    const o = document.createElement("option");
    o.value = b.buildingid;
    o.textContent = b.building;
    POWER.building.appendChild(o);
  }
  // 优先用调用方给的、其次用已保存的楼栋；都不在清单里就停在第一栋，等用户自己选
  const want = String(keep || (POWER.cfg && POWER.cfg.buildingid) || "");
  if (want && [...POWER.building.options].some((o) => o.value === want)) POWER.building.value = want;
  POWER.cfgMsg.textContent = "";
  // 旧配置里的楼栋是空串（曾把空下拉框存进去，之后每次查询都回 60037）：自动补第一栋并写回
  if (!want && list.length) {
    POWER.cfgMsg.textContent = "已自动选「" + POWER.building.options[0].text + "」，核对房间号后点保存";
    await powerSave(true);
  }
}

async function powerSave(silent) {
  const area = POWER.area.value;
  const opt = POWER.building.options[POWER.building.selectedIndex];
  if (!opt || !POWER.building.value) { POWER.cfgMsg.textContent = "楼栋还没选：先在「楼栋」里选一栋"; return false; }
  const cfg = {
    area,
    areaname: AREA_NAME[area] || "",
    building: opt.text,
    buildingid: POWER.building.value,
    room: POWER.room.value.trim(),
    sno: POWER.sno.value.trim(),
  };
  if (!cfg.room) { POWER.cfgMsg.textContent = "房间号不能空"; return false; }
  const r = await invoke("cmd_power_save", { cfg }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) { POWER.cfgMsg.textContent = (r && r.error) || "保存失败"; return false; }
  POWER.cfg = Object.assign({}, POWER.cfg, cfg);
  if (!silent) {
    POWER.cfgMsg.textContent = "已保存";
    powerRefresh(true);
  }
  return true;
}

async function powerRefresh(quiet, repaired) {
  if (!POWER.bal) return;
  if (!quiet) POWER.sub.textContent = "正在查…";
  const r = await invoke("cmd_power_refresh").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    const msg = (r && r.error) || "查询失败";
    // 楼栋被清空过：自动补选第一栋、写回配置，再查一次（只补一次，避免来回打接口）
    if (!repaired && /楼栋/.test(msg) && POWER.building.options.length) {
      POWER.building.selectedIndex = 0;
      if (await powerSave(true)) return powerRefresh(quiet, true);
    }
    setPill("card-state", "bad", "查询失败");
    stampNow("card-stamp");
    POWER.sub.textContent = msg;
    POWER.hint.textContent = IS_ANDROID
      ? "没读到微信会话：在微信里打开「广州医科大电子校园卡」看一眼电费，等约半分钟再刷新。"
      : "会话失效时，先在微信里打开「广州医科大电子校园卡」看一眼电费，再回来点刷新。";
    return;
  }
  const d = r.data;
  setPill("card-state", "ok", "已刷新");
  stampNow("card-stamp", timeAgo(Date.now()));
  POWER.bal.textContent = powerMoney(d.balance);
  POWER.last = d.balance;
  markLow(POWER.bal, POWER.last, lowThr());
  POWER.sub.textContent = d.source + " · " + new Date(d.at).toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
  const st = await invoke("cmd_power_status").catch(() => null);
  if (st && st.ok && st.data.config) POWER.cfg = st.data.config;
  const hist = st && st.ok ? (st.data.history || []) : [];
  powerTrend(hist);
  const days = powerDays(hist, d.balance);
  if (days == null) {
    POWER.hint.textContent = "每刷新一次记一天，攒够两天就能算还能用几天。";
  } else if (days < 5) {
    POWER.hint.textContent = "按最近消耗约 " + days.toFixed(1) + " 天用完，该充了。";
  } else {
    POWER.hint.textContent = "按最近消耗约 " + days.toFixed(1) + " 天用完。";
  }
}

/// 一卡通卡片状态：卡名 / 挂失 / 冻结 / 有效期。接口原值是 0/1，认不出的值原样写出来，不猜
function cardStateLine(d) {
  const bits = [];
  if (d.cardname) bits.push(esc(d.cardname));
  if (d.lostflag === "1") bits.push('<b class="cardwarn">已挂失</b>');
  else if (d.lostflag === "0") bits.push("未挂失");
  else if (d.lostflag) bits.push("挂失标志 " + esc(d.lostflag));
  if (d.freezeflag === "1") bits.push('<b class="cardwarn">已冻结</b>');
  else if (d.freezeflag && d.freezeflag !== "0") bits.push("冻结标志 " + esc(d.freezeflag));
  const e = String(d.expdate || "");
  if (/^\d{8}$/.test(e)) bits.push("有效期 " + e.slice(0, 4) + "-" + e.slice(4, 6) + "-" + e.slice(6));
  return bits.join(" · ");
}

async function cardRefresh() {
  if (!IDENT.bal) return;
  const r = await invoke("cmd_power_card").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    IDENT.when.textContent = "查询失败";
    IDENT.sub.textContent = (r && r.error) || "";
    return;
  }
  const d = r.data;
  IDENT.bal.textContent = powerMoney(d.balance);
  IDENT.last = d.balance;
  markLow(IDENT.bal, IDENT.last, lowThr());
  IDENT.sub.textContent = "卡内余额";
  IDENT.when.textContent = new Date().toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
  IDENT.info.innerHTML = esc(d.name + " · 学号 " + d.sno + " · 卡号 " + d.cardno) +
    (cardStateLine(d) ? "<br>" + cardStateLine(d) : "");
  if (d.sno && !POWER.sno.value) POWER.sno.value = d.sno;
  const mon = await invoke("cmd_power_month").catch(() => null);
  const mEl = $("ident-month");
  if (mEl) {
    if (mon && mon.ok && mon.data && mon.data.count > 0) {
      mEl.textContent = "本月一卡通支出 " + powerMoney(Math.abs(mon.data.amount)) + "（" + mon.data.count + " 笔）";
    } else {
      mEl.textContent = mon && mon.ok ? "本月一卡通还没有支出" : "";
    }
  }
}

const NETFEE = {
  bal: $("net-bal"), sub: $("net-sub"), info: $("net-info"), when: $("net-when"),
};
const BILL = { list: $("bill-list"), when: $("bill-when") };

const SECURE = {
  pwd: $("secure-pwd"), npwd: $("secure-new"), msg: $("secure-msg"),
};

function lowThr() {
  const v = Number((POWER.cfg || {}).low_threshold);
  return v > 0 ? v : 10;
}

function recheckLow() {
  markLow(POWER.bal, POWER.last, lowThr());
  markLow(IDENT.bal, IDENT.last, lowThr());
  markLow(NETFEE.bal, NETFEE.last, lowThr());
}

function markLow(el, bal, thr) {
  if (!el) return;
  const low = Number(bal) < Number(thr || 10);
  el.classList.toggle("low", low);
}

function timeAgo(ts) {
  const d = new Date(ts);
  return d.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
}

function esc(x) {
  return String(x == null ? "" : x).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
}

function fmtStamp(v) {
  const t = String(v || "");
  if (t.length < 14) return t;
  return t.slice(0, 4) + "-" + t.slice(4, 6) + "-" + t.slice(6, 8) + " " + t.slice(8, 10) + ":" + t.slice(10, 12);
}

async function netfeeRefresh() {
  if (!NETFEE.bal) return;
  NETFEE.when.textContent = "正在查…";
  const sno = POWER.sno ? POWER.sno.value.trim() : "";
  const r = await invoke("cmd_power_net", { sno }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    NETFEE.when.textContent = "查询失败";
    NETFEE.bal.textContent = "—";
    NETFEE.info.textContent = (r && r.error) || "";
    return;
  }
  const d = r.data;
  NETFEE.bal.textContent = powerMoney(d.balance);
  NETFEE.last = d.balance;
  markLow(NETFEE.bal, NETFEE.last, lowThr());
  NETFEE.sub.textContent = "账户 " + d.account;
  NETFEE.when.textContent = "刚刚";
  const parts = [];
  if (d.message) parts.push(d.message);
  if (d.start) parts.push("开通 " + fmtStamp(d.start));
  if (d.status_time) parts.push("状态更新 " + fmtStamp(d.status_time));
  NETFEE.info.textContent = parts.join(" · ");
}

async function billRefresh() {
  if (!BILL.list) return;
  const now = new Date();
  const start = new Date(now.getTime() - 30 * 86400000);
  const ymd = (d) => d.getFullYear() + String(d.getMonth() + 1).padStart(2, "0") + String(d.getDate()).padStart(2, "0");
  BILL.when.textContent = "正在查…";
  const r = await invoke("cmd_power_bills", { start: ymd(start), end: ymd(now) })
    .catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    BILL.when.textContent = "查询失败";
    BILL.list.innerHTML = '<div class="hint">' + esc((r && r.error) || "") + "</div>";
    return;
  }
  const list = r.data || [];
  BILL.when.textContent = list.length + " 条（近 30 天）";
  if (!list.length) {
    BILL.list.innerHTML = '<div class="hint">近 30 天没有流水</div>';
    return;
  }
  BILL.list.innerHTML = list.map((b) => {
    const neg = Number(b.amount) < 0;
    return (
      '<div class="billrow">' +
      '<span class="btime">' + esc(fmtStamp(b.time)) + "</span>" +
      '<span class="bname">' + esc(b.name) + "</span>" +
      '<span class="bamt' + (neg ? " out" : "") + '">' + (neg ? "" : "+") + Number(b.amount).toFixed(2) + "</span>" +
      // 余额不逐行印：它是"查这一下时"的余额，九行同一个数，上面余额卡里已经有了
      "</div>"
    );
  }).join("");
}

async function identRefresh() {
  if (!IDENT.bal) return;
  const r = await invoke("cmd_power_identity").catch(() => null);
  if (!r || !r.ok) return;
  const d = r.data;
  const dept = String(d.dept || "").split("\\").filter(Boolean).join(" / ");
  IDENT.info.textContent = [d.name, "学号 " + d.sno, dept, d.phone].filter(Boolean).join(" · ");
}

const SESSION = { info: $("session-info"), when: $("session-when") };

function sessionText(d) {
  if (!d) return "检测失败";
  if (!d.wechat && !d.alive) {
    return IS_ANDROID
      ? "没连上微信：点「连接微信」会自动读取；已 root 的设备会请求一次 root 权限。"
      : "没检测到微信进程。先打开微信、进小程序看一次电费。";
  }
  if (d.alive) {
    const t = d.saved_at ? new Date(d.saved_at) : null;
    const hm = t ? t.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" }) : "";
    return "已连接" + (d.tail ? " · 末 8 位 " + d.tail : "") + (hm ? " · 于 " + hm + " 获取" : "");
  }
  if (d.cached) return "缓存里的会话已失效，点「连接微信」重新取一条。";
  return "还没有会话，点「连接微信」。";
}

async function sessionRefresh() {
  if (!SESSION.info) return;
  const r = await invoke("cmd_power_session").catch(() => null);
  if (!r || !r.ok) {
    SESSION.info.textContent = "检测失败：" + ((r && r.error) || "");
    return;
  }
  const d = r.data || {};
  SESSION.info.textContent = sessionText(d) + (d.note ? "（" + d.note + "）" : "");
  SESSION.when.textContent = d.alive ? "有效" : d.cached ? "失效" : "未连接";
}

async function sessionConnect() {
  if (!SESSION.info) return;
  SESSION.info.textContent = "正在从微信里取会话…";
  const r = await invoke("cmd_power_connect").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    SESSION.info.textContent = (r && r.error) || "连接失败";
    SESSION.when.textContent = "失败";
    return;
  }
  SESSION.info.textContent = sessionText(r.data) + (r.data && r.data.note ? "（" + r.data.note + "）" : "");
  SESSION.when.textContent = "有效";
  powerRefresh(true);
  cardRefresh().then(() => {
    netfeeRefresh();
    identRefresh();
  });
  billRefresh();
}

function cardEnter() {
  if (!POWER.bal) return;
  // 先把配置与楼栋落定再查余额：楼栋为空时查询会直接报「还没选楼栋」，顺序反了会白报一次错
  powerStatus()
    .then(() => powerBuildings(POWER.cfg && POWER.cfg.buildingid))
    .then(() => powerRefresh(true));
  cardRefresh().then(() => {
    netfeeRefresh();
    identRefresh();
    sessionRefresh();
  });

  billRefresh();
}

if (POWER.bal) {
  $("btn-power-refresh").addEventListener("click", () => powerRefresh(false));
  if ($("btn-session-connect")) $("btn-session-connect").addEventListener("click", sessionConnect);
  const helpBtn = $("btn-session-help"), helpOv = $("session-help");
  if (helpBtn && helpOv) {
    if (IS_ANDROID) helpBtn.hidden = false;
    const closeHelp = () => { helpOv.hidden = true; };
    helpBtn.addEventListener("click", () => { helpOv.hidden = false; });
    $("btn-session-help-close").addEventListener("click", closeHelp);
    helpOv.addEventListener("click", (e) => { if (e.target === helpOv) closeHelp(); });
    document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeHelp(); });
    const helpMsg = $("help-link-msg");
    helpOv.querySelectorAll("[data-help-url]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const url = btn.dataset.helpUrl;
        if (helpMsg) helpMsg.textContent = "";
        callCmd("cmd_open_url", { url }).then((r) => {
          if (!r.ok && helpMsg) helpMsg.textContent = (r.error || "打不开链接") + "，地址 " + url;
        });
      });
    });
  }
  $("btn-card-refresh").addEventListener("click", () => {
    powerRefresh(false); cardRefresh().then(() => { netfeeRefresh(); identRefresh(); }); billRefresh();
  });
  $("btn-power-save").addEventListener("click", powerSave);
  POWER.area.addEventListener("change", () => powerBuildings(null));
  $("btn-sec-check").addEventListener("click", () => secureAction("check", "校验密码", false));
  $("btn-sec-lost").addEventListener("click", () => secureAction("lost", "挂失", true));
  $("btn-sec-unlost").addEventListener("click", () => secureAction("unlost", "解挂", true));
  $("btn-sec-pwd").addEventListener("click", () => secureAction("pwd", "修改密码", true));
}

// ---------- 服务区：教务（成绩 / 考试 / 学籍 / 教学进度） ----------
const SUBS = { sso: false };
const EDU = {
  tabs: $("edu-tabs"), state: $("edu-state"),
  termEl: $("edu-term"), kbList: $("edu-kb-list"), kbHint: $("edu-kb-hint"),
  kbDetail: $("edu-kb-detail"),
  cj: $("edu-cj"), ks: $("edu-ks"), xj: $("edu-xj"), xk: $("edu-xk"),
  grid: $("edu-kb-grid"), weekEl: $("edu-week"), viewEl: $("edu-kb-view"),
  weekRow: $("edu-week-row"),
  view: "grid", week: 0, slots: new Map(), gridSlots: [], gridTerm: "",
  tab: "kb",
  terms: [], current: "", courses: [], loaded: {},
  // 考试与成绩各自记住用户选的学期（成绩是全量列表，本地过滤，不发请求）。
  ksTerm: "", cjTerm: "",
  // 校外 WebVPN 授权过期：cookie 还在但票不能用了，不能再显示“已登录”。
  vpnBlocked: false,
};

/// 校外 WebVPN 授权过期时统一处理：徽标说实话、把登录方式切回第一段，
/// 并提示用户自己点「换一张」取验证码。这里绝不自动取验证码——取验证码会清空
/// cookie 罐（连 TGC 一起清掉），把本来还能靠第二段救回来的会话彻底废掉。
function eduVpnExpired(text) {
  return typeof text === "string" && text.includes("WebVPN 授权已过期");
}

function eduMarkVpnExpired(text) {
  EDU.vpnBlocked = true;
  setPill("edu-state", "bad", "需重新授权");
  SSO.mode = "login";
  ssoMsg(text || "WebVPN 授权已过期：点「换一张」取验证码，再登录一次");
}

async function eduStatus() {
  // 不能只看本地 cookie：校外时 cookie 里的 WebVPN 票可能已经废了，
  // 后端会真探一次（4 秒上限），这里按探测结果决定“已登录 / 需重新授权”。
  const r = await invoke("cmd_edu_status").catch(() => null);
  const d = (r && r.ok && r.data) || {};
  const on = !!d.session;
  // 有 cookie 但探测失败 = 会话过期（校外 WebVPN 旧票、校内过期 TGC 都算）。
  EDU.vpnBlocked = !on && !!d.cookie;
  if (!on && EDU.vpnBlocked) {
    setPill("edu-state", "bad", "需重新授权");
  } else if (!on) {
    setPill("edu-state", "warn", "未登录");
  } else {
    setPill("edu-state", "ok", "已登录");
  }
  ssoMsg2(on ? "已登录" : EDU.vpnBlocked ? "需重新授权" : "未登录");
  ssoFoldSync(on, EDU.vpnBlocked);
  return on;
}

// 认证卡跟着会话状态收放；只在状态翻转时动，免得抢用户手动展开的操作
let ssoFoldWant = null;
function ssoFoldSync(loggedIn, blocked) {
  const want = !!loggedIn && !blocked;
  if (ssoFoldWant === want) return;
  ssoFoldWant = want;
  const fold = FOLDS["sso-card"] || foldSetup("sso-card", true);
  if (fold) fold.set(!want);
}

function eduReset() {
  EDU.loaded = {};
  if (EDU.termEl) EDU.termEl.innerHTML = "";
  EDU.current = "";
  EDU.ksTerm = ""; EDU.cjTerm = "";
  if (EDU.kbList) EDU.kbList.innerHTML = "";
  if (EDU.kbDetail) { EDU.kbDetail.hidden = true; EDU.kbDetail.innerHTML = ""; }
  XK.batch = ""; XK.data = null; XK.busy = false; XK.err = "";
  XKP.plan = null; XKP.filter = ""; XKP.note = "";
  if (XKP.timer) { clearInterval(XKP.timer); XKP.timer = 0; }
  for (const el of [EDU.ks, EDU.xk, EDU.xj]) if (el) el.innerHTML = "";
  for (const id of ["edu-cj-list", "me-sum", "me-terms", "me-fails"]) { const e = $(id); if (e) e.innerHTML = ""; }
  if (EDU.grid) EDU.grid.innerHTML = "";
  EDU.gridSlots = [];
  EDU.gridTerm = "";
  EDU.week = 0;
  eduLoad(eduActiveTab());
}

function eduActiveTab() {
  const on = EDU.tabs && EDU.tabs.querySelector(".acc-tab.active");
  return (on && on.dataset.etab) || "kb";
}

function eduTable(head, rows, cls, rawCol, extraClass) {
  const th = head.map((h) => `<th>${esc(h)}</th>`).join("");
  const body = rows.length
    ? rows.map((r) => `<tr>${r.map((c, i) => `<td class="${cls && cls[i] ? cls[i] : ""}">` +
        (c == null ? "" : (i === rawCol ? String(c) : esc(String(c)))) + `</td>`).join("")}</tr>`).join("")
    : `<tr class="hint"><td colspan="${head.length}">没有数据</td></tr>`;
  return `<table class="grid edugrid${extraClass ? " " + extraClass : ""}"><thead><tr>${th}</tr></thead><tbody>${body}</tbody></table>`;
}

/// 课表读不出来时把话说在网格位置上（清单视图此时是 hidden 的）。
function eduKbEmpty(text, onRetry) {
  if (EDU.kbList) {
    showPaneState(EDU.kbList, "bad", text, onRetry);
  }
  if (EDU.grid) EDU.grid.innerHTML = `<div class="hint">${esc(text)}</div>`;
  if (EDU.weekRow) EDU.weekRow.hidden = true;
  if (EDU.kbHint) EDU.kbHint.textContent = "";
  if (EDU.kbDetail) { EDU.kbDetail.hidden = true; EDU.kbDetail.innerHTML = ""; }
}

/// 课程清单读不到时的学期猜测：8 月到次年 1 月是第一学期，2 到 7 月是第二学期。
/// 只用于让本地课表缓存还能按学期取出来，不替代学校的学期列表。
function guessTerm() {
  const d = new Date();
  const y = d.getFullYear();
  const m = d.getMonth() + 1;
  if (m >= 8) return `${y}-${y + 1}-1`;
  if (m >= 2) return `${y - 1}-${y}-2`;
  return `${y - 1}-${y}-1`;
}

/// 把学期放进下拉框并选中；列表里没有就补一条，避免选不中导致课表请求拿不到 term。
function setEduTerm(t) {
  if (!t || !EDU.termEl) return;
  if (![...EDU.termEl.options].some((o) => o.value === t)) {
    const o = document.createElement("option");
    o.value = t; o.textContent = t;
    EDU.termEl.appendChild(o);
  }
  EDU.termEl.value = t;
}

async function eduLoadKb(term) {
  if (!EDU.kbList) return;
  EDU.kbList.innerHTML = '<div class="hint">读取教学进度…</div>';
  if (EDU.kbHint) EDU.kbHint.textContent = "";
  // 教学进度只用来补课程清单；网络卡住时不能拖着课表缓存一起不显示。
  const r = await Promise.race([
    invoke("cmd_edu_progress", { term: term || "" }).catch((e) => ({ ok: false, error: String(e) })),
    new Promise((resolve) => setTimeout(() => resolve({ ok: false, error: "教学进度读取超时" }), 3500)),
  ]);
  const d = (r && r.ok && r.data) || {};
  if (r && r.ok) {
    // 后端读不到时会回本地缓存；把"这是哪天抓的"说出来，别让人以为是实时数据
    if (d.cached && EDU.kbHint) {
      EDU.kbHint.textContent = `离线缓存 · ${d.cached_at || "上次"} · 学校维护或断网时用`;
    }
    EDU.terms = d.terms || [];
    EDU.courses = d.courses || [];
    if (EDU.termEl && EDU.terms.length) {
      if (EDU.termEl.options.length !== EDU.terms.length) {
        EDU.termEl.innerHTML = EDU.terms.map((t) => `<option${t === d.current ? " selected" : ""}>${esc(t)}</option>`).join("");
      } else {
        EDU.termEl.value = d.current || "";
      }
    }
  } else {
    // 进度/课程清单失败不等于没有课表：课表缓存是独立的一份，照常按学期取。
    if (EDU.kbHint) EDU.kbHint.textContent = (r && r.error) || "读取失败";
  }
  const t = String(term || d.current || EDU.current || (EDU.termEl && EDU.termEl.value) || guessTerm()).trim();
  if (!t) {
    eduKbEmpty((r && r.error) || "没有可用的学期", () => eduLoadKb(term));
    return;
  }
  EDU.current = t;
  setEduTerm(t);
  // 不清 gridSlots：没拿到新数据时保留上一次的课表；
  // buildWeekGrid 用 gridTerm 判断学期是否换了，换了才重新请求。
  // 课程清单为空时只影响左侧清单，不能挡住周课表；课表请求本身会读本地缓存。
  if (EDU.courses.length) eduRenderList();
  else if (EDU.kbList) EDU.kbList.innerHTML = '<div class="hint">课程清单没读到，先看下面的课表</div>';
  if (EDU.view === "grid") eduBuildGrid();
}

/// 周课表：取课次 → 周次切换 → 网格（服务区与个人区共用一套实现）。
const PERIOD_START = ["08:30", "09:15", "10:05", "10:50", "11:35", "12:20", "13:00",
  "14:00", "14:45", "15:35", "16:20", "17:05", "17:45", "18:30", "19:15", "20:00"];
const WEEKDAY_CN = "一二三四五六日";

/// 第 n 节的上课时刻（与后端 src/ics.rs 的 PERIODS 同源：教务处作息时间表）。
function periodStart(p) { return PERIOD_START[Number(p) - 1] || ""; }

/// 第 n 节的下课时刻：每节 40 分钟，取该节开始 + 40 分钟（作息表逐节验证过）。
function periodEnd(p) {
  const start = periodStart(p);
  if (!start) return "";
  const [h, m] = start.split(":").map(Number);
  const t = h * 60 + m + 40;
  return `${String(Math.floor(t / 60)).padStart(2, "0")}:${String(t % 60).padStart(2, "0")}`;
}

/// 课程名 → 稳定色相，同一门课每次都是同一个颜色。
function eduHue(name) {
  let h = 0;
  for (const ch of name) h = (h * 31 + ch.codePointAt(0)) % 360;
  return h;
}

/// ISO 日期加减天数，只按日历算，不碰时区。
function dayShift(iso, n) {
  const d = new Date(iso + "T00:00:00Z");
  d.setUTCDate(d.getUTCDate() + Number(n));
  return d.toISOString().slice(0, 10);
}

/// 本地「今天」：toISOString 是 UTC，东八区凌晨会算成昨天。
function isoToday() {
  const d = new Date();
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/// 第 1 周周一的日期：拿任一「有日期 + 有周次 + 有星期」的课次反推，不必另存校历。
function firstMonday(all) {
  for (const s of all) {
    const w = Number(s.week);
    const d = Number(s.weekday);
    if (!s.date || !w || !d) continue;
    return dayShift(s.date, -((w - 1) * 7 + (d - 1)));
  }
  return "";
}

/// 默认看哪一周：包含今天的那一周；假期里就是离今天最近的那一周。
function defaultWeek(total, w1) {
  if (!w1) return 1;
  const days = Math.round((new Date(isoToday() + "T00:00:00Z") - new Date(w1 + "T00:00:00Z")) / 86400000);
  return Math.min(total, Math.max(1, Math.floor(days / 7) + 1));
}

/// 表格 HTML（周课表详情、课程清单共用）。
function kbTableHtml(head, rows) {
  if (!rows.length) return '<div class="hint">没有数据</div>';
  return `<table class="grid edugrid"><thead><tr>${head.map((h) => `<th>${esc(h)}</th>`).join("")}</tr></thead>` +
    `<tbody>${rows.map((r) => `<tr>${r.map((c) => `<td>${esc(String(c == null ? "" : c))}</td>`).join("")}</tr>`).join("")}</tbody></table>`;
}

/// 这门课每周固定在哪几天、第几节（课程清单的「上课时间」列）。
function courseWhen(slots) {
  const seen = new Map();
  for (const s of slots) {
    const d = Number(s.weekday);
    const f = Number(s.period_from);
    const t = Number(s.period_to) || f;
    if (!d || !f) continue;
    const k = `${d}-${f}-${t}`;
    if (!seen.has(k)) seen.set(k, [d, f, t]);
  }
  return [...seen.values()]
    .sort((a, b) => a[0] - b[0] || a[1] - b[1])
    .map(([d, f, t]) => `周${WEEKDAY_CN[d - 1]} ${f}-${t} 节`);
}

/// 课程清单：课程 + 上课时间 + 场地 + 教师 + 学时。时间用已取到的课次聚合，不再发请求。
function courseListHtml(courses, all) {
  const by = new Map();
  for (const s of all) {
    if (!by.has(s.course)) by.set(s.course, []);
    by.get(s.course).push(s);
  }
  const rows = courses.map((c) => {
    const slots = by.get(c.name) || [];
    const places = [...new Set(slots.map((s) => s.place).filter(Boolean))];
    const weeks = [...new Set(slots.map((s) => Number(s.week)).filter(Boolean))];
    return [c.name, courseWhen(slots).join("；") || "—", places.join("、") || "—",
      weekRangeLabel(weeks) || "—", c.teachers, c.hours];
  });
  return kbTableHtml(["课程", "上课时间", "场地", "周次", "教师", "学时"], rows);
}

/// 课程详情：这门课整学期的每一次上课。
function courseDetailHtml(name, all) {
  const slots = all.filter((s) => s.course === name).sort((a, b) =>
    String(a.date || "").localeCompare(String(b.date || "")) ||
    (Number(a.period_from) || 0) - (Number(b.period_from) || 0));
  const rows = slots.map((s) => [
    s.week ? `第 ${s.week} 周` : "", s.date || "",
    s.weekday ? `周${WEEKDAY_CN[Number(s.weekday) - 1]}` : "",
    s.period_from ? `${s.period_from}-${s.period_to} 节` : (s.code || ""),
    s.place, s.teacher, s.content,
  ]);
  return `<div class="cardline sp"><span>${esc(name)}</span>` +
    `<button class="mini" data-kb-close>收起</button></div>` +
    kbTableHtml(["周次", "日期", "星期", "节次", "场地", "教师", "内容"], rows);
}

function bindDetailClose(box) {
  const b = box.querySelector("[data-kb-close]");
  if (b) b.addEventListener("click", () => { box.hidden = true; box.innerHTML = ""; });
}

/// 周次数组压成「2-7,9,11-12周」这样的标签。
function weekRangeLabel(weeks) {
  const list = [...new Set(weeks.filter(Boolean))].sort((a, b) => a - b);
  if (!list.length) return "";
  const out = [];
  let start = list[0];
  let prev = list[0];
  for (let i = 1; i < list.length; i += 1) {
    const w = list[i];
    if (w === prev + 1) { prev = w; continue; }
    out.push(start === prev ? String(start) : `${start}-${prev}`);
    start = w;
    prev = w;
  }
  out.push(start === prev ? String(start) : `${start}-${prev}`);
  return `${out.join(",")}周`;
}

/// 把课次合并成「课表格子」：同一门课、同一天、同一节、同一场地算一个块，
/// 块上记住它整学期在哪些周上（教务系统一格一门课、靠周次标注区分，我们照这个来）。
function buildBlocks(all) {
  const map = new Map();
  const free = [];
  for (const s of all) {
    const d = Number(s.weekday);
    const f = Number(s.period_from);
    const t = Number(s.period_to) || f;
    const w = Number(s.week);
    if (!d || !f) { free.push(s); continue; }
    const key = [s.course, d, f, t, s.place || ""].join("|");
    let b = map.get(key);
    if (!b) {
      b = {
        course: s.course, weekday: d, from: f, to: t,
        place: s.place || "", teacher: s.teacher || "", weeks: new Set(),
      };
      map.set(key, b);
    }
    if (w) b.weeks.add(w);
  }
  const blocks = [...map.values()];
  for (const b of blocks) b.weekLabel = weekRangeLabel([...b.weeks]);
  return { blocks, free };
}

/// 同一天撞时间的块分列摆放：贪心染色 + 每块按「与它相交的块占到几列」定宽度，
/// 这样两门课压在同一格时都能看见，而不是后画的把前面的盖住。
function assignLanes(blocks) {
  const byDay = new Map();
  for (const b of blocks) {
    if (!byDay.has(b.weekday)) byDay.set(b.weekday, []);
    byDay.get(b.weekday).push(b);
  }
  for (const list of byDay.values()) {
    list.sort((a, b) => a.from - b.from || a.to - b.to || a.course.localeCompare(b.course));
    const laneEnd = [];
    for (const b of list) {
      let lane = laneEnd.findIndex((end) => end < b.from);
      if (lane < 0) { lane = laneEnd.length; laneEnd.push(0); }
      laneEnd[lane] = b.to;
      b.lane = lane;
      b.group = list.filter((o) => o.from <= b.to && o.to >= b.from);
    }
    for (const b of list) b.lanes = Math.max(...b.group.map((o) => o.lane)) + 1;
  }
}

/// 没有固定时间的课（「自行安排」「科研设计」这类）：按课程合并，带周次与场地。
function freeGroups(free) {
  const map = new Map();
  for (const s of free) {
    let g = map.get(s.course);
    if (!g) { g = { course: s.course, weeks: new Set(), places: new Set() }; map.set(s.course, g); }
    const w = Number(s.week);
    if (w) g.weeks.add(w);
    if (s.place) g.places.add(s.place);
    else if (s.content) g.places.add(s.content);
  }
  return [...map.values()].map((g) => {
    const weeks = [...g.weeks].sort((a, b) => a - b);
    return { course: g.course, weeks, label: weekRangeLabel(weeks), places: [...g.places] };
  });
}

/// 周网格：opts = { grid, hint, weekEl, weekRow, onlyEl, courses, term, cache, state,
///   empty, detail, onList, onPick }
async function buildWeekGrid(opts) {
  const { grid, courses, term, cache, state } = opts;
  if (!grid) return;
  const say = (t) => { if (opts.hint) opts.hint.textContent = t; };
  if (!term) {
    if (opts.weekRow) opts.weekRow.hidden = true;
    if (opts.detail) opts.detail.hidden = true;
    grid.innerHTML = `<div class="hint">${esc(opts.empty || "先选一个有课表的学期")}</div>`;
    return;
  }
  if (!state.gridSlots.length || state.gridTerm !== term) {
    // 一次请求拿整学期：后端把「教学进度」的逐条明细和「学期理论课表」的格子合并好了。
    // 理论课表是超集（教学进度查不到上课安排的课，如抗体工程综合实验，只在它那里有），
    // 所以不再逐门课发请求（17 门 × 200ms 既慢又会撞上学校对连续查询回空列表）。
    say("正在读取整学期课表…");
    // 两个区（服务区/个人区）共用同一份 term 结果：缓存里放 Promise 去重，谁先建谁发请求。
    let pending = cache && cache.get(`sched|${term}`);
    if (!pending) {
      pending = invoke("cmd_edu_timetable", { term }).catch((e) => ({ ok: false, error: String(e) }));
      if (cache) cache.set(`sched|${term}`, pending);
    }
    const r = await pending;
    if (r && !r.ok && cache) cache.delete(`sched|${term}`);
    const got = r && r.ok && r.data && Array.isArray(r.data.slots) ? r.data.slots : [];
    const prevTerm = state.gridTerm;
    // 只有真拿到非空课表才覆盖旧数据；空结果/失败都保留上一次的缓存供继续查看。
    if (got.length) {
      state.gridSlots = got;
      state.gridTerm = term;
      state.theoryNote = r.data.theoryError || "";
      if (r.data.cached) {
        state.theoryNote = `离线缓存 · ${r.data.cachedAt || r.data.cached_at || "上次"} · 学校维护或断网时用`;
      }
    } else if (state.gridSlots.length) {
      const why = (r && r.error) || "这次没读到课表";
      state.theoryNote = prevTerm && prevTerm !== term
        ? `${term} 没读到，下面显示的是 ${prevTerm} 的缓存 · ${why}`
        : `${why} · 显示的是上次缓存`;
    } else {
      state.gridSlots = [];
      state.gridTerm = term;
      state.theoryNote = (r && r.error) || "课表没读到";
    }
    if (opts.onList) opts.onList();
  }
  const all = state.gridSlots;
  if (!all.length) {
    if (opts.weekRow) opts.weekRow.hidden = true;
    const note = state.theoryNote || "这个学期还没有排课数据";
    say(note);
    grid.innerHTML = `<div class="hint">${esc(note)}</div>`;
    return;
  }
  const total = Math.max(...all.map((s) => Number(s.week) || 0));
  const w1 = firstMonday(all);
  if (opts.weekRow) opts.weekRow.hidden = false;
  if (opts.weekEl && total > 0) {
    if (opts.weekEl.dataset.total !== String(total)) {
      opts.weekEl.dataset.total = String(total);
      opts.weekEl.innerHTML = Array.from({ length: total }, (_, i) => `<option value="${i + 1}">第 ${i + 1} 周</option>`).join("");
      state.week = 0;
    }
    if (!state.week || state.week < 1 || state.week > total) state.week = defaultWeek(total, w1);
    opts.weekEl.value = String(state.week);
  }
  const week = state.week || 1;
  const only = !!(opts.onlyEl && opts.onlyEl.checked);
  const { blocks, free } = buildBlocks(all);
  const active = (b) => !b.weeks.size || b.weeks.has(week);
  const activeBlocks = blocks.filter(active);
  const shown = only ? activeBlocks : blocks;
  // 分列按「这次真正画出来的块」算：只看本周时格子只被本周的课占，宽度不会被挤成四列
  assignLanes(shown);

  // 这一周的日期从第 1 周周一推，没课的周也有日期可看
  const mon = w1 ? dayShift(w1, (week - 1) * 7) : "";
  const today = isoToday();
  const todayCol = mon && today >= mon && today <= dayShift(mon, 6)
    ? Math.round((new Date(today + "T00:00:00Z") - new Date(mon + "T00:00:00Z")) / 86400000) + 1 : 0;

  let maxP = 12;
  for (const s of all) maxP = Math.max(maxP, Number(s.period_to) || 0);

  let cells = '<div class="kbhd">节次</div>';
  for (let d = 1; d <= 7; d += 1) {
    const date = mon ? dayShift(mon, d - 1).slice(5) : "";
    cells += `<div class="kbhd">周${WEEKDAY_CN[d - 1]}${date ? `<span>${date}</span>` : ""}</div>`;
  }
  for (let p = 1; p <= maxP; p += 1) {
    cells += `<div class="kbperiod" style="grid-row:${p + 1}"><b>${p}</b><span>${periodStart(p)}</span></div>`;
    for (let d = 1; d <= 7; d += 1) {
      cells += `<div class="kbday${d === todayCol ? " today" : ""}" style="grid-row:${p + 1};grid-column:${d + 1}"></div>`;
    }
  }
  for (const b of shown) {
    const span = Math.max(1, b.to - b.from + 1);
    const on = active(b);
    const width = 100 / (b.lanes || 1);
    // 两门课压在同一格时各占一半宽，都在同一行里并排显示（而不是后画的盖住先画的）
    const geom = b.lanes > 1
      ? `width:calc(${width}% - 2px);margin-left:${width * (b.lane || 0)}%` : "width:100%";
    cells += `<div class="kbblock${on ? "" : " off"}" data-kb-course="${esc(b.course)}" ` +
      `style="grid-row:${b.from + 1} / span ${span};grid-column:${b.weekday + 1};--h:${eduHue(b.course)};${geom}" ` +
      `title="${esc(`${b.course}｜${b.place}｜${b.teacher}｜${b.weekLabel}`)}">` +
      `<b>${esc(b.course)}</b>` +
      (b.place ? `<span>${esc(b.place)}</span>` : "") +
      (b.weekLabel ? `<span class="kw">${esc(b.weekLabel)}</span>` : "") +
      "</div>";
  }

  // 没有固定时间的课、「其它周才有」的课、「教务没给安排」的课都单独列出来，不让它们静默消失
  const placedCourses = new Set(blocks.map((b) => b.course));
  const freeAll = freeGroups(free).filter((g) => !placedCourses.has(g.course));
  const freeShown = only ? freeAll.filter((g) => !g.weeks.length || g.weeks.includes(week)) : freeAll;
  const activeNow = new Set(activeBlocks.map((b) => b.course));
  const others = only
    ? [...new Set(blocks.map((b) => b.course))].filter((n) => !activeNow.has(n)).map((name) => {
        const mine = blocks.filter((b) => b.course === name);
        const weeks = [...new Set(mine.flatMap((b) => [...b.weeks]))];
        const places = [...new Set(mine.map((b) => b.place).filter(Boolean))];
        return { course: name, label: weekRangeLabel(weeks), places };
      })
    : [];
  const withoutAny = courses.filter((c) => !all.some((s) => s.course === c.name));
  const chip = (course, label, extra) =>
    `<span class="kbchip" data-kb-course="${esc(course)}" title="${esc(course + (extra ? "｜" + extra : "") + (label ? "｜" + label : ""))}">${esc(course)}${label ? `<i>${esc(label)}</i>` : ""}</span>`;
  if (freeShown.length) {
    cells += `<div class="kbfree"><span class="kblabel">没有固定时间</span>` +
      freeShown.map((g) => chip(g.course, g.label, g.places.join("、"))).join("") + "</div>";
  }
  if (others.length) {
    cells += `<div class="kbfree"><span class="kblabel">其它周的课</span>` +
      others.map((g) => chip(g.course, g.label, g.places.join("、"))).join("") + "</div>";
  }
  if (withoutAny.length) {
    cells += `<div class="kbfree"><span class="kblabel">教务没给上课安排</span>` +
      withoutAny.map((c) => chip(c.name, "", "")).join("") + "</div>";
  }
  grid.className = "kbgrid";
  grid.innerHTML = cells;
  grid.querySelectorAll("[data-kb-course]").forEach((el) => {
    el.addEventListener("click", () => { if (opts.onPick) opts.onPick(el.dataset.kbCourse); });
  });

  const range = mon ? `${mon.slice(5)} ~ ${dayShift(mon, 6).slice(5)}` : "";
  const thisWeek = new Set([
    ...activeBlocks.map((b) => b.course),
    ...freeShown.filter((g) => !g.weeks.length || g.weeks.includes(week)).map((g) => g.course),
  ]);
  const wholeTerm = new Set([...blocks.map((b) => b.course), ...freeAll.map((g) => g.course), ...withoutAny.map((c) => c.name)]);
  say(`第 ${week} 周${range ? ` · ${range}` : ""} · 本周 ${thisWeek.size} 门课` +
    (only ? `（整学期 ${wholeTerm.size} 门，其它周的在格子下面列出）` : `（整学期 ${wholeTerm.size} 门，灰块是其它周的课）`) +
    (state.theoryNote ? ` · ${state.theoryNote}` : ""));
}

/// 周次翻页：按钮和下拉共用 state.week，改完让调用方重画。
function shiftWeek(opts, n) {
  const { state, weekEl } = opts;
  const total = Number((weekEl && weekEl.dataset.total) || 0);
  const cur = state.week || 1;
  const next = total ? Math.min(total, Math.max(1, cur + n)) : cur + n;
  if (next === cur) return;
  state.week = next;
  if (weekEl) weekEl.value = String(next);
  opts.rebuild();
}

/// 导出整学期课表为 .ics：后端逐门课拉上课安排，再弹保存对话框。
async function exportIcs(term, show) {
  if (!term) { show("先读取课表再导出"); return; }
  show("正在读取上课安排并生成 .ics…");
  const r = await invoke("cmd_edu_ics", { term }).catch((e) => ({ ok: false, error: String(e) }));
  show(r && r.ok ? r.data : ((r && r.error) || "导出失败"));
}

/// 服务区课表：课次快照存在 EDU.gridSlots，缓存与个人区共用 EDU.slots。
function eduBuildGrid() {
  return buildWeekGrid({
    grid: EDU.grid, hint: EDU.kbHint, weekEl: EDU.weekEl, weekRow: EDU.weekRow, onlyEl: $("edu-kb-only"),
    courses: EDU.courses, term: EDU.current, cache: EDU.slots, state: EDU,
    detail: EDU.kbDetail, onList: eduRenderList, onPick: eduShowDetail,
  });
}

/// 课程清单：含上课时间与场地，数据取自已加载的课次，切视图不再发请求。
function eduRenderList() {
  if (!EDU.kbList) return;
  if (!EDU.courses.length) { EDU.kbList.innerHTML = '<div class="hint">先选一个有课表的学期</div>'; return; }
  EDU.kbList.innerHTML = courseListHtml(EDU.courses, EDU.gridSlots);
  EDU.kbList.querySelectorAll("tbody tr").forEach((tr, i) => {
    tr.style.cursor = "pointer";
    tr.addEventListener("click", () => eduShowDetail(EDU.courses[i] && EDU.courses[i].name));
  });
}

function eduShowDetail(name) {
  if (!EDU.kbDetail || !name) return;
  EDU.kbDetail.hidden = false;
  EDU.kbDetail.innerHTML = courseDetailHtml(name, EDU.gridSlots);
  bindDetailClose(EDU.kbDetail);
}

/// 视图切换：周课表（默认）/ 课程清单。
function eduKbView(v) {
  if (!EDU.viewEl) return;
  EDU.view = v;
  EDU.viewEl.querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.v === v));
  if (EDU.kbList) EDU.kbList.hidden = v !== "list";
  if (EDU.grid) EDU.grid.hidden = v !== "grid";
  if (EDU.weekRow) EDU.weekRow.hidden = v !== "grid";
  if (EDU.kbDetail) { EDU.kbDetail.hidden = true; EDU.kbDetail.innerHTML = ""; }
  if (v === "list") eduRenderList();
  else eduBuildGrid();
}

/// 学分进度：应修 / 已修都来自培养方案「培养方案及完成情况」，按平台画进度条。
async function eduLoadPlan() {
  const box = $("me-plan");
  if (!box) return;
  const r = await invoke("cmd_edu_plan").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    box.innerHTML = `<div class="hint">${esc((r && r.error) || "读取失败")}</div>`;
    return;
  }
  const wrap = r.data || {};
  const p = wrap.data || {};
  const items = p.items || [];
  if (!items.length) {
    box.innerHTML = '<div class="hint">培养方案里没有学分要求</div>';
    return;
  }
  const one = (v) => (Math.round((v || 0) * 10) / 10).toFixed(1).replace(/\.0$/, "");
  const row = (name, done, req, sum) => {
    const pct = req > 0 ? Math.min(100, (done / req) * 100) : 0;
    return `<div class="pgrow${sum ? " sum" : ""}"><span class="pgname">${esc(name)}</span>` +
      `<div class="pgbar"><i style="width:${pct.toFixed(1)}%"></i></div>` +
      `<span class="pgnum">${one(done)} / ${one(req)} <em>${pct.toFixed(1)}%</em></span></div>`;
  };
  const note = $("me-plan-note");
  if (note) note.textContent = wrap.cached ? `离线缓存 · ${wrap.cached_at || "上次"}` : "";
  box.innerHTML = items.map((it) => row(it.name, it.done, it.required, false)).join("") +
    row("合计", p.done, p.required, true);
}

async function eduLoadCj() {
  if (!EDU.cj) return;
  const box = $("edu-cj-list") || EDU.cj;
  showPaneState(box, "load", "读取成绩…");
  // 学业汇总/分学期/挂科与成绩同源，进成绩页一起读（meLoad 自带去重）。
  meLoad();
  const r = await invoke("cmd_edu_grades").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    const msg = (r && r.error) || "读取失败";
    if (eduVpnExpired(msg)) eduMarkVpnExpired(msg);
    showPaneState(box, "bad", msg, () => eduLoadCj());
    return;
  }
  const wrap = r.data || {};
  const list = wrap.data || [];
  const cacheNote = wrap.cached ? ` · 离线缓存 ${esc(wrap.cached_at || "")}` : "";
  if (!list.length) { showPaneState(box, "empty", "还没有成绩", () => eduLoadCj()); return; }
  // 学期筛选：成绩接口一次给全部学期，本地按学期过滤，不再多发请求。
  const terms = Array.from(new Set(list.map((g) => g.term).filter(Boolean)));
  const drawn = () => {
    const pick = EDU.cjTerm || "";
    const rows = list.filter((g) => !pick || g.term === pick).map((g) => {
      return [g.term, g.name, g.score, g.credit, g.gpa, g.exam_way];
    });
    let sum = 0, n = 0, credit = 0, gpaSum = 0, gpaN = 0;
    for (const g of list.filter((x) => !pick || x.term === pick)) {
      const sc = parseFloat(g.score), cr = parseFloat(g.credit), gp = parseFloat(g.gpa);
      if (!isNaN(sc)) { sum += sc; n += 1; }
      if (!isNaN(cr)) credit += cr;
      if (!isNaN(gp) && gp > 0) { gpaSum += gp; gpaN += 1; }
    }
    const avg = n ? (sum / n).toFixed(2) : "-";
    const gpa = gpaN ? (gpaSum / gpaN).toFixed(2) : "-";
    const opts = ['<option value="">全部学期</option>']
      .concat(terms.map((t) => `<option value="${esc(t)}"${t === pick ? " selected" : ""}>${esc(t)}</option>`))
      .join("");
    box.innerHTML =
      `<div class="cardline sp"><select id="edu-cj-term">${opts}</select>` +
      `<span class="hint">${esc(pick || "全部学期")} · ${rows.length} 门 · 平均分 ${avg} · 学分 ${credit.toFixed(1)} · 平均绩点 ${gpa}${cacheNote}</span></div>` +
      eduTable(["学期", "课程", "成绩", "学分", "绩点", "考核"], rows, ["day", "title"]);
    const sel = $("edu-cj-term");
    if (sel) sel.addEventListener("change", () => { EDU.cjTerm = sel.value; drawn(); });
  };
  drawn();
  EDU.loaded.cj = true;
}

async function eduLoadKs(term) {
  if (!EDU.ks) return;
  showPaneState(EDU.ks, "load", "读取考试安排…");
  if (term) EDU.ksTerm = term;
  const r = await invoke("cmd_edu_exams", { term: EDU.ksTerm || "" }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    const msg = (r && r.error) || "读取失败";
    if (eduVpnExpired(msg)) eduMarkVpnExpired(msg);
    showPaneState(EDU.ks, "bad", msg, () => eduLoadKs(EDU.ksTerm));
    return;
  }
  const wrap = r.data || {};
  const d = wrap.data || {};
  const cacheNote = wrap.cached ? ` · 离线缓存 ${esc(wrap.cached_at || "")}` : "";
  const list = d.items || [];
  const cur = d.term || "";
  EDU.ksTerm = cur;
  const terms = (d.terms || []).slice();
  if (cur && !terms.includes(cur)) terms.unshift(cur);
  const opts = terms.map((t) => `<option value="${esc(t)}"${t === cur ? " selected" : ""}>${esc(t)}</option>`).join("");
  const head =
    `<div class="cardline sp">` +
    (terms.length ? `<select id="edu-ks-term">${opts}</select>` : `<span>${esc(cur)} 学期</span>`) +
    `<span class="hint">共 ${list.length} 场${cacheNote}</span></div>`;
  const body = list.length
    ? eduTable(
        ["考试时间", "课程", "考场", "座位", "场次"],
        list.map((e) => [e.time, e.name, e.room, e.seat, e.session]),
        ["day", "title"], undefined, "examgrid",
      )
    : `<div class="hint">${esc(cur ? cur + " 学期没有考试安排" : "当前没有考试安排")}</div>`;
  EDU.ks.innerHTML = head + body;
  const sel = $("edu-ks-term");
  if (sel) sel.addEventListener("change", () => eduLoadKs(sel.value));
  EDU.loaded.ks = true;
}
// ---------- 教务：选课 ----------
// 列表只读；选课 / 退课都是点一次发一次请求，按钮在结果回来前锁住，避免连点。
const XK = {
  batch: "",
  data: null,
  busy: false,
  busyNote: "",
  err: "",
  q: { kw: "", teacher: "", week: "", kind: "", no_full: false, no_conflict: false, no_limit: false, page: 1, size: 10 },
};

// 抢课计划：导入的课程表 + 学校时段 + 两个开关。默认不轮询、不自动提交。
const XKP = { plan: null, filter: "", timer: 0, busy: false, note: "", open: null };

function xkNote(d) {
  return d.batch_name || "";
}

function xkRow(r) {
  const picked = ((XK.data && XK.data.chosen) || []).indexOf(r.id) >= 0;
  const meta = [r.credit && r.credit + " 学分", r.hours && r.hours + " 学时", r.teacher, r.dept]
    .filter(Boolean).join(" · ");
  const where = [r.time, r.campus, r.place].filter(Boolean).join(" · ");
  const who = [r.major, r.classes].filter(Boolean).join(" · ");
  const extra = (r.extra || []).filter(function (e) { return e[1] && ["操作", "序号"].indexOf(e[0]) < 0; })
    .map(function (e) { return esc(e[0]) + " " + esc(e[1]); }).join(" · ");
  const rest = (r.rest || []).join(" · ");
  const left = String(r.left == null ? "" : r.left).trim();
  const full = !picked && left !== "" && Number(left) === 0;
  const btn = r.id
    ? (full
      ? '<button class="mini" disabled>已满</button>'
      : '<button class="mini ' + (picked ? "" : "primary") + ' js-xk-act" data-id="' + esc(r.id) + '" data-pick="'
        + (picked ? "0" : "1") + '"' + (XK.busy ? " disabled" : "") + ">" + (picked ? "退课" : "选课") + "</button>")
    : '<span class="hint">' + (picked ? "已选" : "要从学校页面选") + "</span>";
  return '<div class="xkrow' + (picked ? " picked" : "") + '">'
    + '<div class="xkname">' + esc(r.name || r.code || "未命名课程")
    + (picked ? ' <span class="xkon">已选</span>' : "") + "</div>"
    + (meta ? '<div class="xkmeta">' + esc(meta) + "</div>" : "")
    + (where ? '<div class="xkmeta">' + esc(where) + "</div>" : "")
    + (who ? '<div class="xkmeta">' + esc(who) + "</div>" : "")
    + (extra ? '<div class="xkmeta">' + extra + "</div>" : "")
    + (rest ? '<div class="xkmeta">' + esc(rest) + "</div>" : "")
    + '<div class="xkact">' + btn + "</div></div>";
}

function xkpKey(c) {
  const s = String((c && c.code) || "").trim() || String((c && c.name) || "").trim();
  return s.toUpperCase();
}

function xkpName(k) {
  const p = XKP.plan;
  if (!p) return k;
  const hit = (p.courses || []).find(function (c) { return xkpKey(c) === k; });
  if (!hit) return k;
  return hit.name + (hit.teacher ? " · " + hit.teacher : "");
}

// 后端存的窗口是「2026-12-07 13:00 ~ 2026-12-08 21:00」，这里只用来算倒计时。
function xkpSpan(s) {
  const m = /^(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2}) ~ (\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})$/.exec(String(s || "").trim());
  if (!m) return null;
  return {
    from: new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5]),
    to: new Date(+m[6], +m[7] - 1, +m[8], +m[9], +m[10]),
  };
}

function xkpStatus() {
  const p = XKP.plan;
  if (!p) return "读取中…";
  if (p.running) return "运行中";
  if (p.done) return "上一轮已完成";
  if (!(p.windows || []).length) return "还没设时段";
  const now = new Date();
  const list = (p.windows || []).map(xkpSpan).filter(Boolean).sort(function (a, b) { return a.from - b.from; });
  for (const s of list) {
    if (now >= s.from && now < s.to) return "现在就在开放时段内";
  }
  const next = list.find(function (s) { return s.from > now; });
  if (!next) return "已没有可用的开放时段";
  const mins = Math.round((next.from - now) / 60000);
  const ask = mins >= 120 ? Math.round(mins / 60) + " 小时" : mins + " 分钟";
  return "距下一个开放时段还有 " + ask;
}

function xkpDateTime(v) {
  if (!v) return "";
  const d = new Date(v);
  if (isNaN(d.getTime())) return String(v);
  const p2 = function (n) { return String(n).padStart(2, "0"); };
  return (d.getMonth() + 1) + "-" + p2(d.getDate()) + " " + p2(d.getHours()) + ":" + p2(d.getMinutes());
}

function xkpCoursesHTML() {
  const p = XKP.plan;
  const all = p.courses || [];
  if (!all.length) return "";
  const q = XKP.filter.trim().toLowerCase();
  const hit = q ? all.filter(function (c) {
    return [c.name, c.code, c.teacher, c.dept].join(" ").toLowerCase().indexOf(q) >= 0;
  }) : all;
  const show = hit.slice(0, 200);
  const targets = p.targets || [];
  const rows = show.map(function (c) {
    const k = xkpKey(c);
    const on = targets.indexOf(k) >= 0;
    const meta = [c.code, c.credit && c.credit + " 学分", c.teacher, c.time, c.campus]
      .filter(Boolean).join(" · ");
    return '<label class="xkpick' + (on ? " on" : "") + '">'
      + '<input type="checkbox" class="js-xkp-c" data-k="' + esc(k) + '"' + (on ? " checked" : "") + ">"
      + '<span class="xkpickname">' + esc(c.name || k) + "</span>"
      + '<span class="xkpickmeta">' + esc(meta) + "</span></label>";
  }).join("");
  const more = hit.length > show.length
    ? '<div class="hint">还有 ' + (hit.length - show.length) + " 门没显示，用上面的搜索缩小范围</div>"
    : "";
  return '<div class="xkp-courses"><div class="cardline sp"><span>课程表 ' + all.length + " 门</span>"
    + '<input type="text" class="xkfilter" id="xkp-q" placeholder="搜课程名 / 编号" value="' + esc(XKP.filter) + '"></div>'
    + '<div class="xkpicklist">' + (rows || '<div class="hint">没有匹配的课</div>') + "</div>" + more + "</div>";
}

function xkpHTML() {
  const p = XKP.plan;
  if (!p) return '<div class="card xkplan"><div class="hint">读取抢课计划…</div></div>';
  const targets = p.targets || [];
  const chips = targets.map(function (k) {
    return '<span class="xkchip" data-k="' + esc(k) + '">' + esc(xkpName(k))
      + '<b class="js-xkp-del" data-k="' + esc(k) + '" title="移出目标">×</b></span>';
  }).join("");
  const picked = targets.length
    ? '<div class="xkchips">' + chips + "</div>"
    : '<div class="hint">还没勾目标课程：先导入课程表，再在下面勾上要抢的课</div>';
  const log = (p.log || []).slice(-8).reverse()
    .map(function (s) { return '<div class="xklogrow">' + esc(s) + "</div>"; }).join("");
  const state = xkpStatus();
  const running = p.running;
  const note = XKP.note ? '<div class="hint xkpnote">' + esc(XKP.note) + "</div>" : "";
  const brief = [state, targets.length + " 门目标", (p.windows || []).length + " 段时段"].join(" · ");
  // 常态收起来：抢课是选课前后的临时活儿，不该常年占着选课页签的地方。
  const open = XKP.open === null ? running : XKP.open;
  return '<details class="card xkplan" id="xkp-fold"' + (open ? " open" : "") + ">"
    + '<summary class="xkp-sum"><span>抢课计划</span><span class="hint" id="xkp-state">' + esc(brief) + "</span></summary>"
    + '<div class="xkptools">'
    + '<button class="mini" id="btn-xkp-import">导入课程表</button>'
    + '<button class="mini" id="btn-xkp-peek"' + (XKP.busy ? " disabled" : "") + ">立即查一轮</button>"
    + '<button class="mini' + (running ? "" : " primary") + '" id="btn-xkp-start"' + (running || XKP.busy ? " disabled" : "") + ">开始抢课</button>"
    + '<button class="mini" id="btn-xkp-stop"' + (running ? "" : " disabled") + ">停止</button>"
    + "</div>"
    + '<div class="xkfield"><span>目标课程</span>' + picked + "</div>"
    + '<div class="xkfield"><span>选课开放时间</span>'
    + '<textarea id="xkp-windows" rows="3" placeholder="一行一段：年-月-日 时:分 ~ 年-月-日 时:分">'
    + esc((p.windows || []).join("\n")) + "</textarea></div>"
    + '<div class="xkfield"><span>每天不开放的时间</span>'
    + '<textarea id="xkp-blackouts" rows="2" placeholder="一行一段：每天 时:分-时:分（没有就留空）">'
    + esc((p.blackouts || []).join("\n")) + "</textarea></div>"
    + '<div class="xkfield"><span>什么时候开始</span>'
    + '<input id="xkp-start-at" type="text" placeholder="留空 = 用最早的一段开放时间" value="' + esc(p.start || "") + '"></div>'
    + '<details class="xkp-import"><summary>从教务处通知里取时间</summary>'
    + '<textarea id="xkp-notice" rows="4" placeholder="把选课通知的正文贴进来，只读时段，不联网"></textarea>'
    + '<button class="mini" id="btn-xkp-notice">读出时段</button></details>'
    + '<label class="xkp-switch"><input type="checkbox" id="xkp-poll"' + (p.poll ? " checked" : "") + ">"
    + '<span>到点没放出来就隔几秒再查一次</span></label>'
    + '<div class="hint">关着只查一轮就停；打开后会一直重试，注意学校那边可能有访问频率限制。</div>'
    + '<label class="xkp-switch"><input type="checkbox" id="xkp-auto"' + (p.auto_submit ? " checked" : "") + ">"
    + '<span>看到目标课就自动提交</span></label>'
    + '<div class="hint">关着只提示「已放出」；打开后由程序替你点选课，提交结果以学校页面为准。选课提交不需要验证码，验证码只在登录时用；会话半夜过期会停下来等你重登。</div>'
    + '<label class="xkp-switch"><input type="checkbox" id="xkp-auto-start"' + (p.auto_start ? " checked" : "") + ">"
    + '<span>应用重启后接着跑</span></label>'
    + '<div class="xkptools"><button class="mini" id="btn-xkp-save">保存计划</button>'
    + '<span class="hint" id="xkp-at">' + esc(p.last_at ? "上次 " + p.last_at : "") + "</span></div>"
    + (p.last_msg ? '<div class="xkplast">' + esc(p.last_msg) + "</div>" : "")
    + (log ? '<div class="xklog">' + log + "</div>" : "")
    + note
    + (p.done && !running
      ? '<div class="hint">上一轮已经抢完。新学期换了课表就先重新导入一次，挑好目标再点「开始抢课」，会按新的一轮从头跑。</div>'
      : "")
    + xkpCoursesHTML()
    + "</details>";
}

// 学校对时段外的提交只回 success:false 不给原因，能不能选要在这儿说清楚。
function appState(d) {
  if (!d) return "";
  if (d.can_submit) {
    return '<div class="xkstate ok">现在可以选课<span class="hint">' + esc(d.window || "") + "</span></div>";
  }
  if (!d.submit_hint) return "";
  return '<div class="xkstate warn">' + esc(d.submit_hint) + "</div>";
}

function xkLoadBar() {
  return '<div class="xkload"><span class="xkdot"></span>' + esc(XK.busyNote || "正在读取列表…")
    + '<span class="hint">学校的选课接口一般要两三秒</span></div>';
}

function xkPickedHTML(d) {
  const mine = d.picked || [];
  if (!mine.length) {
    return '<div class="card xklistcard"><div class="cardline sp xkhead"><span>已选上的课 · 0 门</span></div>'
      + '<div class="hint">学校这次没返回已选记录（选课结果页此刻是空表），以教务系统里的「选课结果」为准</div></div>';
  }
  return '<div class="card xklistcard"><div class="cardline sp xkhead"><span>已选上的课 · ' + mine.length + " 门</span></div>"
    + '<div class="xklist">' + mine.map(xkRow).join("") + "</div></div>";
}

function xkPagerHTML(d) {
  const size = d.size || XK.q.size || 10;
  const total = d.total || 0;
  const pages = Math.max(1, Math.ceil(total / size));
  const page = Math.min(d.page || 1, pages);
  const btn = function (p, text, off) {
    const dead = off || XK.busy;
    return '<button class="mini js-xk-page" data-page="' + p + '"' + (dead ? " disabled" : "") + ">" + text + "</button>";
  };
  return '<div class="xkpager">'
    + btn(page - 1, "上一页", page <= 1)
    + '<span class="hint">第 ' + page + " / " + pages + " 页 · 共 " + total + " 门</span>"
    + btn(page + 1, "下一页", page >= pages)
    + "</div>";
}

function xkListHTML() {
  const d = XK.data;
  const q = XK.q;
  const panel = function () {
    const week = ["不限", "周一", "周二", "周三", "周四", "周五", "周六", "周日"]
      .map(function (w, i) {
        const v = i === 0 ? "" : String(i);
        return '<option value="' + v + '"' + (String(q.week) === v ? " selected" : "") + ">" + w + "</option>";
      }).join("");
    const sizes = [10, 20, 50].map(function (n) {
      return '<option value="' + n + '"' + (Number(q.size) === n ? " selected" : "") + ">" + n + " 条/页</option>";
    }).join("");
    const box = function (id, label, on) {
      return '<label class="xkchk"><input type="checkbox" id="' + id + '"' + (on ? " checked" : "") + ">" + label + "</label>";
    };
    return '<div class="xksearch">'
      + '<input id="xk-q-name" type="text" placeholder="课程名或编号" value="' + esc(q.kw) + '">'
      + '<input id="xk-q-teacher" type="text" placeholder="上课教师" value="' + esc(q.teacher) + '">'
      + '<select id="xk-q-week">' + week + "</select>"
      + '<input id="xk-q-kind" type="text" placeholder="通选类别" value="' + esc(q.kind) + '">'
      + '<select id="xk-q-size">' + sizes + "</select>"
      + '<button class="mini primary" id="btn-xk-search">查询</button>'
      + '<button class="mini" id="btn-xk-clear">重置</button>'
      + "</div>"
      + '<div class="xkflags">'
      + box("xk-f-full", "屏蔽已满", q.no_full)
      + box("xk-f-ct", "屏蔽冲突", q.no_conflict)
      + box("xk-f-limit", "屏蔽限选", q.no_limit)
      + "</div>";
  };
  if (!d) {
    return '<div class="card xklistcard"><div class="cardline sp"><span>学校选课列表</span>'
      + '<button class="mini" id="btn-xk-refresh">刷新列表</button></div>'
      + panel()
      + '<div class="hint">' + esc(XK.err || "还没读取，点上面刷新") + "</div></div>";
  }
  const items = d.items || [];
  const chosen = d.chosen || [];
  const cached = d.__cached ? ' <span class="hint">· 本地快照 ' + esc(d.__at || "") + "</span>" : "";
  return '<div class="card xklistcard"><div class="cardline sp xkhead"><span>可选课程 ' + (d.total || 0)
    + " 门 · 已选 " + chosen.length + " 门" + cached + "</span>"
    + '<button class="mini" id="btn-xk-refresh"' + (XK.busy ? " disabled" : "") + ">"
    + (XK.busy ? "读取中…" : "刷新列表") + "</button></div>"
    + appState(d)
    + panel()
    + (XK.busy ? xkLoadBar() : "")
    + (d.total ? xkPagerHTML(d) : "")
    + (xkNote(d) ? '<div class="hint xknote">' + esc(xkNote(d)) + "</div>" : "")
    + (items.length
      ? '<div class="xklist">' + items.map(xkRow).join("") + "</div>" + xkPagerHTML(d)
      : '<div class="hint">' + (XK.err || d.note || "没有匹配的课，换个条件再试") + "</div>")
    + "</div>"
    + xkPickedHTML(d);
}

function xkDraw() {
  const box = EDU.xk;
  if (!box) return;
  xkpRead();
  box.innerHTML = '<div id="xk-plan-box">' + xkpHTML() + "</div>"
    + xkListHTML()
    + '<div class="xkmsg" id="xk-msg"></div>';
  xkBind();
}

// skipRead：内容是从后端 / 解析结果来的，别拿 DOM 里的旧值盖回去。
function xkpRender(skipRead) {
  const box = $("xk-plan-box");
  if (!box) return;
  if (!skipRead) xkpRead();
  box.innerHTML = xkpHTML();
  xkBind();
}

function xkBind() {
  const on = function (id, ev, fn) { const e = $(id); if (e) e.addEventListener(ev, fn); };
  on("btn-xk-refresh", "click", function () { xkLoad(XK.batch, true); });
  on("btn-xk-search", "click", function () { xkApply(); });
  on("btn-xk-clear", "click", function () {
    XK.q = { kw: "", teacher: "", week: "", kind: "", no_full: false, no_conflict: false, no_limit: false, page: 1, size: XK.q.size || 10 };
    xkLoad(XK.batch, true);
  });
  ["xk-q-name", "xk-q-teacher", "xk-q-kind"].forEach(function (id) {
    const e = $(id);
    if (e) e.addEventListener("keydown", function (ev) { if (ev.key === "Enter") xkApply(); });
  });
  // 过滤项一改就重查：这些条件都在学校那边生效，本地没有全量数据可筛。
  ["xk-f-full", "xk-f-ct", "xk-f-limit"].forEach(function (id) {
    const e = $(id);
    if (e) e.addEventListener("change", function () { xkApply(); });
  });
  on("xk-q-week", "change", function () { xkApply(); });
  on("xk-q-size", "change", function () { XK.q.size = Number($("xk-q-size").value) || 10; XK.q.page = 1; xkLoad(XK.batch, true); });
  const box = EDU.xk;
  if (box) box.querySelectorAll(".js-xk-page").forEach(function (b) {
    b.addEventListener("click", function () {
      const n = Number(b.dataset.page);
      if (n >= 1) { XK.q.page = n; xkLoad(XK.batch, true); }
    });
  });
  const stage = EDU.xk;
  if (stage) stage.querySelectorAll(".js-xk-act").forEach(function (b) {
    b.addEventListener("click", function () { xkSubmit(b.dataset.id, b.dataset.pick === "1"); });
  });
  const fold = $("xkp-fold");
  if (fold) fold.addEventListener("toggle", function () { XKP.open = fold.open; });
  on("btn-xkp-import", "click", function () { xkpImport(); });
  on("btn-xkp-peek", "click", function () { xkpPeek(); });
  on("btn-xkp-start", "click", function () { xkpStart(); });
  on("btn-xkp-stop", "click", function () { xkpStop(); });
  on("btn-xkp-save", "click", function () { xkpSave(); });
  on("btn-xkp-notice", "click", function () { xkpNotice(); });
  on("xkp-poll", "change", function () { xkpRender(); });
  const q = $("xkp-q");
  if (q) {
    q.addEventListener("input", function () { XKP.filter = q.value; xkpRender(); });
    q.addEventListener("keydown", function (ev) { if (ev.key === "Enter") xkpRender(); });
  }
  const auto = $("xkp-auto");
  if (auto) auto.addEventListener("change", function () {
    if (auto.checked && !confirm("打开后程序会在看到目标课时替你提交选课。确定要开吗？")) {
      auto.checked = false;
      return;
    }
    xkpRender();
  });
  if (box) box.querySelectorAll(".js-xkp-del").forEach(function (b) {
    b.addEventListener("click", function () {
      const p = XKP.plan;
      if (!p) return;
      p.targets = (p.targets || []).filter(function (k) { return k !== b.dataset.k; });
      xkpRender();
    });
  });
  if (box) box.querySelectorAll(".js-xkp-c").forEach(function (b) {
    b.addEventListener("change", function () {
      const p = XKP.plan;
      if (!p) return;
      const k = b.dataset.k;
      const set = (p.targets || []).filter(function (x) { return x !== k; });
      if (b.checked) set.push(k);
      p.targets = set;
      xkpRender();
    });
  });
}

// 把输入框里的内容收进计划对象：重画前先收，用户正在写的东西不会丢。
function xkpRead() {
  const p = XKP.plan;
  if (!p) return;
  const val = function (id) { const e = $(id); return e ? e.value : null; };
  const lines = function (id) {
    const v = val(id);
    if (v === null) return null;
    return v.split("\n").map(function (s) { return s.trim(); }).filter(Boolean);
  };
  const w = lines("xkp-windows");
  if (w) p.windows = w;
  const b = lines("xkp-blackouts");
  if (b) p.blackouts = b;
  const s = val("xkp-start-at");
  if (s !== null) p.start = s.trim();
  const pol = $("xkp-poll");
  if (pol) p.poll = pol.checked;
  const aut = $("xkp-auto");
  if (aut) p.auto_submit = aut.checked;
  const as = $("xkp-auto-start");
  if (as) p.auto_start = as.checked;
}

async function xkpLoad() {
  const r = await invoke("cmd_xk_plan").catch(function (e) { return { ok: false, error: String(e) }; });
  if (!r || !r.ok) return;
  XKP.plan = r.data;
  xkpRender(true);
  if (XKP.plan && XKP.plan.running) xkpPoll(true);
}

function xkpPoll(on) {
  if (XKP.timer) { clearInterval(XKP.timer); XKP.timer = 0; }
  if (!on) return;
  XKP.timer = setInterval(async function () {
    const r = await invoke("cmd_xk_plan").catch(function () { return null; });
    if (!r || !r.ok) return;
    const before = JSON.stringify(XKP.plan);
    XKP.plan = r.data;
    if (JSON.stringify(r.data) !== before) xkpRender();
    if (!r.data.running) xkpPoll(false);
  }, 2000);
}

async function xkpSave() {
  const p = XKP.plan;
  if (!p) return;
  xkpRead();
  XKP.busy = true;
  const r = await invoke("cmd_xk_plan_save", { plan: p }).catch(function (e) { return { ok: false, error: String(e) }; });
  XKP.busy = false;
  if (!r || !r.ok) {
    XKP.note = (r && r.error) || "保存失败";
    xkpRender();
    return;
  }
  const lost = (p.windows || []).length - ((r.data.windows || []).length);
  XKP.plan = r.data;
  XKP.note = lost > 0 ? "有 " + lost + " 段时间读不出来，已跳过（格式：2026-12-07 13:00 ~ 2026-12-08 21:00）" : "计划已保存";
  xkpRender(true);
}

async function xkpImport() {
  XKP.busy = true;
  XKP.note = "选好文件后读课程表…";
  xkpRender();
  const r = await invoke("cmd_xk_import").catch(function (e) { return { ok: false, error: String(e) }; });
  XKP.busy = false;
  if (!r || !r.ok) {
    XKP.note = (r && r.error) || "导入失败";
    xkpRender();
    return;
  }
  if (!r.data) {
    XKP.note = "";
    xkpRender();
    return;
  }
  const p = XKP.plan || {};
  XKP.plan = p;
  p.courses = r.data.courses || [];
  p.source = r.data.source || "";
  p.targets = (p.targets || []).filter(function (k) {
    return p.courses.some(function (c) { return xkpKey(c) === k; });
  });
  XKP.note = "读到 " + (r.data.sheet || "表") + " 里的 " + p.courses.length + " 门课，勾上要抢的课再保存";
  xkpRender(true);
}

async function xkpNotice() {
  const t = $("xkp-notice");
  if (!t || !t.value.trim()) {
    XKP.note = "先把通知正文贴进文本框";
    xkpRender();
    return;
  }
  const r = await invoke("cmd_xk_notice", { text: t.value }).catch(function (e) { return { ok: false, error: String(e) }; });
  if (!r || !r.ok) {
    XKP.note = (r && r.error) || "没读出来";
    xkpRender();
    return;
  }
  const got = r.data || {};
  const p = XKP.plan;
  if (!p) return;
  p.windows = (got.windows || []).slice();
  p.blackouts = (got.blackouts || []).slice();
  XKP.note = "读到 " + p.windows.length + " 段开放时间、" + p.blackouts.length + " 段关闭时间，核对后再保存";
  xkpRender(true);
}

async function xkpPeek() {
  if (XKP.busy) return;
  XKP.busy = true;
  XKP.note = "正在查一轮…";
  xkpRender();
  const r = await invoke("cmd_xk_plan_peek").catch(function (e) { return { ok: false, error: String(e) }; });
  XKP.busy = false;
  if (!r || !r.ok) {
    XKP.note = (r && r.error) || "没查成";
  } else {
    const list = r.data || [];
    XKP.note = list.length
      ? list.map(function (a) { return a.msg; }).join("；")
      : "这一轮没有结果";
  }
  await xkpLoad();
}

async function xkpStart() {
  const p = XKP.plan;
  if (!p) return;
  xkpRead();
  if (!(p.targets || []).length) {
    XKP.note = "先勾上要抢的课";
    xkpRender();
    return;
  }
  if (!(p.windows || []).length) {
    XKP.note = "先填选课开放时间（或从通知里读）";
    xkpRender();
    return;
  }
  const auto = $("xkp-auto") && $("xkp-auto").checked;
  let tip = auto
    ? "开始后程序会在开放时段里反复查列表，看到目标课就自动提交。继续吗？"
    : "开始后程序会在开放时段里查列表，看到目标课只提示、不提交（自动提交没开）。继续吗？";
  if (!confirm(tip)) return;
  if (auto && !confirm("再确认一次：自动提交会在你不在电脑前时也替你提交选课。真的打开吗？")) return;
  await xkpSave();
  const r = await invoke("cmd_xk_plan_start").catch(function (e) { return { ok: false, error: String(e) }; });
  if (!r || !r.ok) {
    XKP.note = (r && r.error) || "启动失败";
    xkpRender();
    return;
  }
  XKP.note = "已开始，日志在下面滚动";
  await xkpLoad();
  xkpPoll(true);
}

async function xkpStop() {
  const r = await invoke("cmd_xk_plan_stop").catch(function (e) { return { ok: false, error: String(e) }; });
  XKP.note = r && r.ok ? "已停止" : ((r && r.error) || "停止失败");
  await xkpLoad();
  xkpPoll(false);
}

async function xkLoad(batch, force) {
  const box = EDU.xk;
  if (!box) return;
  if (!XK.data) { XK.err = "读取选课列表…"; xkDraw(); }
  const args = { batch: batch || XK.batch || "", query: Object.assign({}, XK.q), force: !!force };
  XK.busy = true;
  XK.busyNote = XK.data ? "正在读取第 " + (XK.q.page || 1) + " 页…" : "正在读取选课列表…";
  xkDraw();
  const r = await invoke("cmd_xk_list", args).catch(function (e) { return { ok: false, error: String(e) }; });
  XK.busy = false;
  if (!r || !r.ok) {
    const msg = (r && r.error) || "读取失败";
    if (eduVpnExpired(msg)) eduMarkVpnExpired(msg);
    XK.err = msg;
    xkDraw();
    return;
  }
  const wrap = r.data || {};
  const d = wrap.data || {};
  if (!d.batch) {
    XK.data = null;
    XK.err = "当前没有开放的选课轮次，等学校开放后点刷新";
    xkDraw();
    return;
  }
  XK.batch = d.batch;
  d.__cached = !!wrap.cached;
  d.__at = wrap.cached_at || "";
  // 页码与每页条数以后端回的为准：请求越界时那边会纠正。
  if (d.page) XK.q.page = d.page;
  if (d.size) XK.q.size = d.size;
  XK.data = d;
  XK.err = "";
  xkDraw();
  EDU.loaded.xk = true;
  if (wrap.cached) {
    const m = $("xk-msg");
    if (m) m.textContent = "正在显示本地快照，学校那边可能已经变了，提交前先刷新";
  }
}

// 条件都发给学校那边过滤与分页：一轮一百多门，本地只有当前页，筛不了。
function xkApply() {
  const v = function (id) { const e = $(id); return e ? e.value.trim() : ""; };
  const flagged = function (id) { const e = $(id); return !!(e && e.checked); };
  XK.q.kw = v("xk-q-name");
  XK.q.teacher = v("xk-q-teacher");
  XK.q.week = v("xk-q-week");
  XK.q.kind = v("xk-q-kind");
  XK.q.no_full = flagged("xk-f-full");
  XK.q.no_conflict = flagged("xk-f-ct");
  XK.q.no_limit = flagged("xk-f-limit");
  XK.q.page = 1;
  xkLoad(XK.batch, true);
}

async function xkSubmit(id, pick) {
  if (!XK.data || XK.busy) return;
  // 已选的课不一定还在可选列表里，两边都找一遍，确认框里才不会是串数字 id。
  const row = (XK.data.items || []).concat(XK.data.picked || []).find(function (r) { return r.id === id; });
  const name = (row && (row.name || row.code)) || id;
  const text = pick
    ? "选上「" + name + "」？提交后以学校那边为准。"
    : "退掉「" + name + "」？提交后以学校那边为准。";
  if (!confirm(text)) return;
  XK.busy = true;
  xkDraw();
  const msg = function () { return $("xk-msg"); };
  if (msg()) msg().textContent = pick ? "提交选课…" : "提交退课…";
  // 退选走单独的命令：学校那边退课挂在选课结果页上，不等选课轮次开不开。
  // catch 要接在 Promise 上，不能接在 await 之后的结果上（那样拿到的是字符串，没有 .catch）。
  const r = await (pick
    ? invoke("cmd_xk_submit", { batch: XK.batch, ids: [id], pick: true })
    : invoke("cmd_xk_drop", { ids: [id] }))
    .catch(function (e) { return { ok: false, error: String(e) }; });
  XK.busy = false;
  const out = r && r.ok ? String(r.data || "") : ((r && r.error) || "提交失败");
  // 提交后重读一次列表：成功与否以页面上的「已选」为准，不看回话措辞。
  await xkLoad(XK.batch, true);
  const m = msg();
  if (m) {
    m.textContent = r && r.ok ? out : (pick ? "没选上：" : "没退成：") + out;
    m.className = "xkmsg" + (r && r.ok ? "" : " bad");
  }
  EDU.loaded.kb = false;
}

// 学籍值：普通字段是一段文字；家庭成员 / 学习简历 / 学籍异动 / 处分这些是子表，
// 后端返回 head(表头) + rows(数据行)，按小表格画，不能拼成一行看不出列。
function xjValue(kv) {
  if (kv.head && kv.head.length) {
    const cols = kv.head;
    let t = `<table class="xjtbl"><thead><tr>` +
      cols.map((h) => `<th>${esc(h)}</th>`).join("") + `</tr></thead><tbody>`;
    if (kv.rows && kv.rows.length) {
      t += kv.rows.map((r) => `<tr>` +
        cols.map((_, i) => `<td>${r[i] ? esc(r[i]) : '<span class="hint">—</span>'}</td>`).join("") + `</tr>`).join("");
    } else {
      t += `<tr><td colspan="${cols.length}" class="hint">无记录</td></tr>`;
    }
    return t + `</tbody></table>`;
  }
  return kv.v ? esc(kv.v) : '<span class="hint">—</span>';
}

async function eduLoadXj() {
  if (!EDU.xj) return;
  showPaneState(EDU.xj, "load", "读取学籍…");
  const r = await invoke("cmd_edu_profile").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    const msg = (r && r.error) || "读取失败";
    if (eduVpnExpired(msg)) eduMarkVpnExpired(msg);
    showPaneState(EDU.xj, "bad", msg, () => eduLoadXj());
    return;
  }
  const wrap = r.data || {};
  const list = wrap.data || [];
  if (!list.length) { showPaneState(EDU.xj, "empty", "没有学籍数据", () => eduLoadXj()); return; }
  const cacheNote = wrap.cached
    ? `<div class="hint">离线缓存 · ${esc(wrap.cached_at || "")}（学校维护或断网时看到的是上一次的数据）</div>`
    : "";
  EDU.xj.innerHTML = cacheNote + `<table class="grid edugrid xjgrid"><tbody>` +
    list.map((kv) => `<tr><th>${esc(kv.k)}</th><td>${xjValue(kv)}</td></tr>`).join("") + `</tbody></table>`;
  EDU.loaded.xj = true;
}

async function eduLoad(tab) {
  const on = await eduStatus();
  if (!on) {
    // 课表可能已经有本地缓存；没登录也先按学期取一次，缓存能显示就先显示。
    if (tab === "kb") { await eduLoadKb(""); return; }
    const tip = '<div class="hint">先登录</div>';
    if (tab === "cj") {
      const box = $("edu-cj-list");
      if (box) box.innerHTML = tip;
      for (const id of ["me-sum", "me-terms", "me-fails"]) { const e = $(id); if (e) e.innerHTML = ''; }
    }
    if (tab === "ks" && EDU.ks) EDU.ks.innerHTML = tip;
    // 抢课计划不靠登录：导入课程表、填时段都在没登录时也能做。
    if (tab === "xk") { XK.data = null; XK.err = "先登录才能读学校这一轮的选课列表"; await xkpLoad(); xkDraw(); }
    if (tab === "xj" && EDU.xj) EDU.xj.innerHTML = tip;
    if (tab === "kb" && EDU.kbList) EDU.kbList.innerHTML = tip;
    return;
  }
  stampNow("edu-stamp");
  if (tab === "kb") {
    if (EDU.courses.length) {
      // 课程清单在、但网格被 eduReset 清空过（登录/退出都会清）时，
      // 这里直接按现有学期重建，否则只剩一个空网格，得手动刷新才出来。
      if (EDU.view === "grid" && !EDU.gridSlots.length) eduBuildGrid();
      EDU.loaded.kb = true;
      return;
    }
    await eduLoadKb("");
    return;
  }
  if (tab === "xk") {
    // 计划读的是本地文件，进页签就重读一次；学校那边的列表读过就复用。
    await xkpLoad();
    if (EDU.loaded.xk && XK.data) return;
    return xkLoad(XK.batch, false);
  }
  // 页签切回已读过的页不重发请求（用户抱怨每次换页都重新拉一遍）；要最新数据按右上 ↻。
  if (EDU.loaded[tab]) return;
  if (tab === "cj") return eduLoadCj();
  if (tab === "ks") return eduLoadKs();
  if (tab === "xj") return eduLoadXj();
}

function eduShowTab(tab) {
  EDU.tab = tab;
  if (EDU.tabs) EDU.tabs.querySelectorAll(".acc-tab").forEach((b) => b.classList.toggle("active", b.dataset.etab === tab));
  for (const [k, el] of [["kb", $("edu-kb")], ["cj", EDU.cj], ["ks", EDU.ks], ["xk", EDU.xk], ["xj", EDU.xj]]) {
    if (el) el.hidden = k !== tab;
  }
  eduLoad(tab);
}

if (EDU.tabs) {
  EDU.tabs.querySelectorAll(".acc-tab").forEach((b) => {
    b.addEventListener("click", () => eduShowTab(b.dataset.etab));
  });
  if (EDU.termEl) EDU.termEl.addEventListener("change", () => {
    // 切学期只清课程清单，课表先留着；新学期的请求失败时至少还能看到旧的。
    EDU.courses = []; EDU.slots.clear(); EDU.week = 0;
    eduLoadKb(EDU.termEl.value);
  });
  if (EDU.viewEl) {
    EDU.viewEl.querySelectorAll("button").forEach((b) => {
      b.addEventListener("click", () => eduKbView(b.dataset.v));
    });
  }
  if (EDU.weekEl) EDU.weekEl.addEventListener("change", () => {
    EDU.week = Number(EDU.weekEl.value) || 0;
    eduBuildGrid();
  });
  const eduNav = (id, n) => {
    const el = $(id);
    if (el) el.addEventListener("click", () => shiftWeek({ state: EDU, weekEl: EDU.weekEl, rebuild: eduBuildGrid }, n));
  };
  if ($("edu-kb-only")) $("edu-kb-only").addEventListener("change", () => eduBuildGrid());
  eduNav("edu-week-prev", -1);
  eduNav("edu-week-next", 1);
  if ($("edu-week-now")) {
    $("edu-week-now").addEventListener("click", () => {
      const total = Number((EDU.weekEl && EDU.weekEl.dataset.total) || 0);
      EDU.week = defaultWeek(total, firstMonday(EDU.gridSlots));
      eduBuildGrid();
    });
  }
  try { const t = localStorage.getItem("homeTab"); if (t) HOME.tab = t; } catch (e) {}
  const homeTabs = $("home-tabs");
  if (homeTabs) {
    homeTabs.querySelectorAll(".acc-tab").forEach((b) => {
      b.addEventListener("click", () => homeShowTab(b.dataset.htab));
    });
  }
  $("btn-home-refresh").addEventListener("click", () => { HOME.loaded = false; homeLoad(true); });
  $("home-phone-q").addEventListener("input", (e) => { HOME.phoneQ = e.target.value; homeRenderPhones(); });
  $("home-site-q").addEventListener("input", (e) => { HOME.siteQ = e.target.value; homeRenderSites(); });
  $("btn-edu-refresh").addEventListener("click", () => {
    EDU.loaded = {};
    EDU.courses = [];
    // 刷新是“重新取”，不是“先清空”：请求回来之前旧课表照常显示。
    EDU.gridTerm = "";
    // 选课页签绕过本地快照：这里点的刷新就是要学校那边的最新状态。
    if (EDU.tab === "xk") return xkLoad(XK.batch, true);
    eduLoad(EDU.tab);
  });
  if ($("btn-edu-ics")) {
    $("btn-edu-ics").addEventListener("click", () => {
      const term = EDU.current || (EDU.termEl && EDU.termEl.value) || "";
      exportIcs(term, (t) => { if (EDU.kbHint) EDU.kbHint.textContent = t; });
    });
  }
}

// ---------- 门户（统一服务门户）----------
const portalCard = $("portal-card");

/// 校外打开校内地址要转 WebVPN 加密形式；校内直连。
async function openCampusLink(url, name) {
  const st = await invoke("cmd_net_status", { account: "" }).catch(() => null);
  const off = st && st.ok && st.data && st.data.phase === "off_campus";
  let target = url;
  if (off) {
    const rr = await invoke("cmd_webvpn_url", { target: url }).catch((e) => ({ ok: false, error: String(e) }));
    if (!rr.ok) { setStatus(rr.error); return; }
    target = rr.data;
  }
  const op = await invoke("cmd_open_url", { url: target }).catch((e) => ({ ok: false, error: String(e) }));
  setStatus(op && op.ok ? `已在浏览器打开「${name}」` : `打不开浏览器，地址：${target}`);
}

function renderPortal(d) {
  if (!portalCard) return;
  if (!d) { portalCard.hidden = true; return; }
  portalCard.hidden = false;
  const info = d.info || {};
  const unread = (d.unread || []).filter((u) => u.count > 0);
  const train = d.train || [];
  const links = d.links || [];
  const items = d.items || [];
  const chip = (e) => `<span class="pchip" data-link="${esc(e.link)}" data-name="${esc(e.name)}">${esc(e.name)}</span>`;
  portalCard.innerHTML =
    `<div class="phead"><b>门户</b><span class="hint">${esc(info.name || "")}　${esc(info.account || "")}　${esc(info.usertype || "")}</span></div>` +
    `<div class="punread">未读：${unread.length ? unread.map((u) => `${esc(u.label)} ${u.count}`).join("　") : "全部已读"}</div>` +
    (items.length
      ? `<div class="pgroup"><span class="gname">待办（${items.length}）</span></div>` +
        items.map((it) => `<div class="cardline sp"><span>${esc(it.kind)}　${esc(it.title)}</span><span class="hint">${esc(it.at)}</span></div>`).join("")
      : "") +
    (train.length ? `<div class="pgroup"><span class="gname">业务直通车（${train.length}）</span>${train.map(chip).join("")}</div>` : "") +
    (links.length ? `<div class="pgroup"><span class="gname">常用链接（${links.length}）</span>${links.map(chip).join("")}</div>` : "");
  portalCard.querySelectorAll(".pchip[data-link]").forEach((c) => {
    c.addEventListener("click", () => openCampusLink(c.dataset.link, c.dataset.name));
  });
}

async function loadPortal() {
  if (!portalCard) return;
  portalCard.hidden = false;
  portalCard.innerHTML = '<div class="hint">读取门户…</div>';
  const r = await invoke("cmd_portal_overview").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    portalCard.innerHTML = `<div class="hint">门户：${esc((r && r.error) || "读取失败")}</div>`;
    return;
  }
  renderPortal(r.data);
}

// ---------- 校外：WebVPN 资源清单 ----------
const vpnGroups = $("vpn-groups");
let vpnAsked = false;

function renderVpnGroups(groups, from) {
  if (!vpnGroups) return;
  if (!groups || !groups.length) { vpnGroups.hidden = true; return; }
  vpnGroups.hidden = false;
  vpnGroups.innerHTML =
    `<div class="vpnhead">WebVPN 资源 <span class="dim">${from === "cache" ? "（上次的清单）" : ""}</span></div>` +
    groups.map((g) => `
      <div class="vpngroup">
        <div class="vpnname">${esc(g.name)}</div>
        <div class="apps">${g.items.map((it) => `
          <div class="appcard" data-target="${esc(it.url)}" title="${esc(it.url)}">
            <div class="ic">${esc(it.name.slice(0, 1))}</div><span>${esc(it.name)}</span>
          </div>`).join("")}</div>
      </div>`).join("");
  vpnGroups.querySelectorAll(".appcard[data-target]").forEach((c) => {
    c.addEventListener("click", async () => {
      const t = c.dataset.target;
      if (!t) { setStatus("这条资源没给地址，打不开"); return; }
      // 交给你自己的浏览器打开：地址是 WebVPN 的加密形式，浏览器里第一次要登一次
      const rr = await invoke("cmd_webvpn_url", { target: t });
      if (!rr.ok) { setStatus(rr.error); return; }
      const op = await invoke("cmd_open_url", { url: rr.data }).catch((e) => ({ ok: false, error: String(e) }));
      setStatus(op && op.ok
        ? `已在浏览器打开「${c.textContent.trim()}」`
        : `打不开浏览器，地址：${rr.data}`);
    });
  });
}

async function loadVpnGroups() {
  if (!vpnGroups) return;
  const r = await invoke("cmd_webvpn_groups");
  if (!r.ok) { vpnGroups.hidden = true; return; }
  renderVpnGroups((r.data && r.data.groups) || [], r.data && r.data.from);
}

// ---------- 校园网区 ----------
const NET = {
  account: $("net-account"), password: $("net-password"),
  remember: $("net-remember"), dot: $("net-dot"), state: $("net-state"),
  devices: $("net-devices"), usage: $("net-usage"), records: $("net-records"),
};

async function netLoadSaved() {
  const r = await invoke("cmd_net_load").catch(() => null);
  if (r && r.ok && r.data) {
    if (r.data.account) NET.account.value = r.data.account;
    if (r.data.password) NET.password.value = r.data.password;
    NET.remember.checked = !!r.data.remember;
  }
}

async function netCheck() {
  NET.dot.className = "dot";
  NET.state.textContent = "检测中…";
  const r = await invoke("cmd_net_status", { account: NET.account.value.trim() })
    .catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    NET.dot.className = "dot warn";
    NET.state.textContent = "检测失败：" + ((r && r.error) || "未知错误");
    return null;
  }
  const d = r.data || {};
  NET.dot.className = "dot " + (d.online ? "ok" : "warn");
  stampNow("net-stamp");
  if (d.online) {
    // 窄屏顶部栏放不下账号+IP，只留账号，IP 交给悬停提示
    const narrow = window.matchMedia("(max-width: 760px)").matches;
    NET.state.textContent = `已联网${d.account ? " · " + d.account : ""}${!narrow && d.ip ? " · " + d.ip : ""}`;
    NET.state.title = d.ip ? "本机 " + d.ip : "";
  } else {
    // 三态：不在校园网 / 在校园网未认证 / 其它（网关异常）
    NET.state.textContent = d.message || "未联网或未登录校园网";
  }
  netFoldSync(!!d.online);
  return d;
}

// 认证卡跟着联网状态收放；只在状态翻转时动，免得抢用户手动展开的操作
let netFoldOnline = null;
function netFoldSync(online) {
  const note = $("net-login-note");
  if (note) note.textContent = online ? "已认证" : "未认证";
  if (netFoldOnline === online) return;
  netFoldOnline = online;
  const fold = FOLDS["net-login-card"] || foldSetup("net-login-card", true);
  if (fold) fold.set(!online);
}

async function netLogin() {
  const account = NET.account.value.trim();
  const password = NET.password.value;
  if (!account || !password) { setStatus("先填学号和密码"); return; }
  setStatus("正在登录校园网…");
  const r = await invoke("cmd_net_login", {
    account, password, remember: NET.remember.checked,
  }).catch((e) => ({ ok: false, error: String(e) }));
  setStatus(r.ok ? "校园网登录成功" : "登录失败：" + r.error);
  if (r.ok) {
    netAutoPaused = false;
    netAutoLastFail = false;
    netRefreshAll();
  } else {
    netAutoLastFail = true;
    netAutoLastAt = Date.now();
  }
}

async function netLogout() {
  const r = await invoke("cmd_net_logout").catch((e) => ({ ok: false, error: String(e) }));
  netAutoPaused = true;
  setStatus(r.ok ? "已断开校园网" : "断开失败：" + r.error);
  setTimeout(netCheck, 800);
}

// 渲染：流量与余额
function renderUsage(u) {
  if (!u) { NET.usage.innerHTML = '<div class="hint">没有数据</div>'; return; }
  const pct = Math.max(0, Math.min(100, Number(u.progress) || 0));
  NET.usage.innerHTML =
    `<div class="cardline sp"><span>${esc(u.name || "")} <span class="mac">${esc(u.account || "")}</span>` +
    `${u.state ? ' <b class="tag">' + esc(u.state) + "</b>" : ""}</span>` +
    `<span class="hint">余额 ${esc(u.balance || "-")}</span></div>` +
    `<div class="cardline sp"><span>已用 ${esc(u.use_flow || "-")}</span>` +
    `<span class="hint">剩余 ${esc(u.available_flow || "-")}</span></div>` +
    `<div class="flowbar"><i style="width:${pct}%"></i></div>` +
    `<div id="net-trend" class="trend"></div>`;
  renderTrend();
}

// 用量趋势：登录自助服务用月度账单（真实历史，近 12 个月）；否则退回本机快照
const TREND = { bills: null, billsAt: 0, loading: null, seq: 0 };
const TREND_TTL = 10 * 60 * 1000;

async function trendBills() {
  if (TREND.bills && Date.now() - TREND.billsAt < TREND_TTL) return TREND.bills;
  if (TREND.loading) return TREND.loading;
  const p = (async () => {
    const r = await invoke("cmd_self_bills_all").catch(() => null);
    if (!r || !r.ok) return null;
    const rows = ((r.data && r.data.rows) || [])
      .filter((x) => x && /^\d{4}-\d{2}-\d{2}$/.test(String(x.start || "")) && isFinite(Number(x.flow_mb)))
      .slice()
      .sort((a, b) => String(a.start).localeCompare(String(b.start)));
    TREND.bills = rows;
    TREND.billsAt = Date.now();
    return rows;
  })();
  TREND.loading = p;
  try { return await p; } finally { if (TREND.loading === p) TREND.loading = null; }
}

// x 轴按真实日期等比排布，每个点带悬停说明；pts[i].brk 表示从这里断开（计费周期重置）
function trendSpark(pts, opts) {
  const W = Math.max(240, Math.round(opts.width || 600));
  const H = 44, padL = 4, padR = 4, padT = 10, padB = 10;
  const ts = pts.map((p) => Date.parse(p.date + "T00:00:00"));
  const t0 = ts[0], t1 = ts[ts.length - 1];
  const span = t1 > t0 ? t1 - t0 : 1;
  const xs = ts.map((t) => padL + ((t - t0) * (W - padL - padR)) / span);
  const vs = pts.map((p) => p.value);
  let lo = Math.min(...vs), hi = Math.max(...vs);
  if (hi - lo < 1e-6) { const d = Math.abs(hi) > 1e-6 ? Math.abs(hi) * 0.2 : 1; lo -= d; hi += d; }
  const y = (v) => padT + ((hi - v) * (H - padT - padB)) / (hi - lo);
  const segs = [];
  let cur = [0];
  for (let i = 1; i < pts.length; i++) {
    if (pts[i].brk) { segs.push(cur); cur = [i]; } else cur.push(i);
  }
  segs.push(cur);
  const lines = segs.filter((s) => s.length > 1)
    .map((s) => '<polyline points="' + s.map((i) => xs[i].toFixed(1) + "," + y(vs[i]).toFixed(1)).join(" ") + '"></polyline>').join("");
  const dots = pts.map((p, i) =>
    '<circle class="sdot" cx="' + xs[i].toFixed(1) + '" cy="' + y(vs[i]).toFixed(1) + '" r="2.2"><title>' + esc(p.title || p.date) + "</title></circle>"
  ).join("");
  return '<div class="cardline sp"><span class="hint">' + esc(opts.left) + "</span>" +
    '<span class="hint">' + esc(opts.peak) + "</span></div>" +
    '<svg viewBox="0 0 ' + W + " " + H + '" class="spark" role="img" aria-label="' + esc(opts.aria || "用量趋势") + '">' +
    lines + dots + "</svg>" +
    '<div class="cardline sp"><span class="hint">' + esc(opts.right[0]) + '</span><span class="hint">' + esc(opts.right[1]) + "</span></div>" +
    (opts.note ? '<div class="hint">' + esc(opts.note) + "</div>" : "");
}

async function renderTrend() {
  const box = $("net-trend");
  if (!box) return;
  const seq = ++TREND.seq;
  const stale = () => !box.isConnected || box.dataset.seq !== String(seq);
  box.dataset.seq = String(seq);

  const drawLocal = async (note) => {
    const r = await invoke("cmd_net_history").catch(() => null);
    if (stale()) return;
    const all = (r && r.ok ? r.data : []).slice(-30)
      .filter((p) => p && /^\d{4}-\d{2}-\d{2}$/.test(String(p.date || "")) && isFinite(Number(p.used_gb)));
    if (all.length < 2) {
      box.innerHTML = '<div class="hint">用量趋势：再查几天就有曲线了（每天一条快照）</div>';
      return;
    }
    const pts = all.map((p, i) => {
      const v = Number(p.used_gb) || 0;
      return {
        date: p.date,
        value: v,
        brk: i > 0 && v < (Number(all[i - 1].used_gb) || 0) - 0.05,
        title: p.date + " 已用 " + v.toFixed(2) + " GB",
      };
    });
    const peak = Math.max(...pts.map((p) => p.value));
    box.innerHTML = trendSpark(pts, {
      width: box.clientWidth || 600,
      left: "本机用量快照（" + pts.length + " 天）",
      peak: peak.toFixed(2) + " GB 峰值",
      right: [String(all[0].date).slice(5), String(all[all.length - 1].date).slice(5)],
      aria: "本机用量趋势",
      note,
    });
  };

  if (ACC.logged) {
    let rows = TREND.bills;
    if (!rows || Date.now() - TREND.billsAt >= TREND_TTL) {
      box.innerHTML = '<div class="hint">正在读取月度账单…</div>';
      rows = await trendBills().catch(() => null);
      if (stale()) return;
    }
    if (rows && rows.length >= 2) {
      const use = rows.slice(-12);
      const pts = use.map((x) => {
        const gb = Number(x.flow_mb) / 1024;
        const month = String(x.start).slice(0, 7);
        return {
          date: x.start,
          value: gb,
          title: month + " 用量 " + gb.toFixed(2) + " GB · " + (Number(x.money) || 0).toFixed(2) + " 元",
        };
      });
      const peak = Math.max(...pts.map((p) => p.value));
      box.innerHTML = trendSpark(pts, {
        width: box.clientWidth || 600,
        left: "月度用量（近 " + use.length + " 个月）",
        peak: peak.toFixed(2) + " GB 峰值",
        right: [String(use[0].start).slice(0, 7), String(use[use.length - 1].start).slice(0, 7)],
        aria: "月度流量趋势",
      });
      return;
    }
    await drawLocal("月度账单暂不可用，显示本机快照");
    return;
  }
  await drawLocal("登录自助服务后可看近 12 个月月度用量");
}

// 渲染：在线设备（本机那行给「断开」）
function renderDevices(list) {
  list = list || [];
  if (!list.length) { NET.devices.innerHTML = '<div class="hint">没有在线设备</div>'; return; }
  NET.devices.innerHTML = list.map((d) =>
    `<div class="cardline sp devrow"><span>${esc(d.ip || d.label || "")}` +
    ` <span class="mac">${esc(d.mac || "")}</span>` +
    `${d.is_owner ? ' <b class="tag">本机</b>' : ""}</span>` +
    `<span class="hint">${esc(d.detail || "")}</span>` +
    `${d.is_owner ? '<button class="mini" data-own="1">断开</button>' : ""}</div>`).join("");
  NET.devices.querySelectorAll("button[data-own]").forEach((b) => {
    b.addEventListener("click", netLogout);
  });
}

// 渲染：上线记录
function renderRecords(list) {
  list = list || [];
  if (!list.length) { NET.records.innerHTML = '<div class="hint">还没有记录</div>'; return; }
  NET.records.innerHTML = list.map((x) =>
    `<div class="cardline sp devrow"><span>${esc(x.login_time || "")}</span>` +
    `<span class="hint">${esc(x.login_ip || "")} <span class="mac">${esc(x.mac || "")}</span></span></div>`).join("");
}

// 内网：直接打网关
async function netUsage() {
  const account = NET.account.value.trim();
  if (!account) { NET.usage.innerHTML = '<div class="hint">先填学号</div>'; return; }
  NET.usage.innerHTML = '<div class="hint">查询中…</div>';
  const r = await invoke("cmd_net_usage", { account }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r.ok) { NET.usage.innerHTML = `<div class="hint">${esc(r.error)}</div>`; return; }
  renderUsage(r.data);
}

async function netDevices() {
  const account = NET.account.value.trim();
  if (!account) { NET.devices.innerHTML = '<div class="hint">先填学号</div>'; return; }
  NET.devices.innerHTML = '<div class="hint">查询中…</div>';
  const r = await invoke("cmd_net_devices", { account }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r.ok) { NET.devices.innerHTML = `<div class="hint">${esc(r.error)}</div>`; return; }
  renderDevices(r.data);
}

async function netRecords() {
  const account = NET.account.value.trim();
  if (!account) { NET.records.innerHTML = '<div class="hint">先填学号</div>'; return; }
  NET.records.innerHTML = '<div class="hint">查询中…</div>';
  const r = await invoke("cmd_net_records", { account }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r.ok) { NET.records.innerHTML = `<div class="hint">${esc(r.error)}</div>`; return; }
  renderRecords(r.data);
}

// WebVPN 窗口状态

// 在校园网内不准开 WebVPN：学校内网访问 webvpn 会被挡

// 卡片按三态开关：只有 off_campus 才允许走 WebVPN

// 校外：改走 WebVPN 窗口里的会话
async function netViaVpn() {
  const account = NET.account.value.trim();
  if (!account) { setStatus("先填学号"); return; }
  NET.usage.innerHTML = '<div class="hint">经 WebVPN 查询中…</div>';
  NET.devices.innerHTML = '<div class="hint">经 WebVPN 查询中…</div>';
  NET.records.innerHTML = '<div class="hint">经 WebVPN 查询中…</div>';
  const r = await invoke("cmd_net_vpn_refresh", { account }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r.ok) {
    const msg = `<div class="hint">${esc(r.error)}</div>`;
    NET.usage.innerHTML = msg;
    NET.devices.innerHTML = msg;
    NET.records.innerHTML = msg;
    return;
  }
  renderUsage(r.data.info);
  renderDevices(r.data.devices);
  renderRecords(r.data.records);
}

// 「刷新」一次把状态、流量、设备、记录全拉一遍（页面上不再单独放查询按钮）

// 网络体检：把「为什么连不上」摊开给人看，而不是只报一句失败
async function netDiag() {
  const box = $("net-diag");
  if (!box) return;
  box.innerHTML = '<div class="hint">检测中…</div>';
  const r = await invoke("cmd_net_diag").catch((e) => ({ ok: false, error: String(e) }));
  const when = $("net-diag-when");
  if (when) when.textContent = "已检测 " + new Date().toLocaleTimeString("zh-CN", { hour12: false });
  if (!r || !r.ok) {
    box.innerHTML = `<div class="hint bad">${esc((r && r.error) || "检测失败")}</div>`;
    return;
  }
  const d = r.data || {};
  const row = (k, v, bad) =>
    `<div class="cardline sp"><span>${esc(k)}</span><span class="${bad ? "bad" : "hint"}">${esc(v || "-")}</span></div>`;
  const inCampus = d.campus_iface && d.route_dev === d.campus_iface;
  box.innerHTML =
    row("域名解析", (d.system_ip || "-") + (d.is_private ? "（校内地址）" : "（公网地址）"), false) +
    row("当前出口", (d.route_via ? d.route_via + " via " : "") + (d.route_dev || "-") + (inCampus ? "（校园网）" : ""), false) +
    row("校园网卡", d.campus_iface ? d.campus_iface + (d.campus_ip ? " " + d.campus_ip : "") : "不可达", !d.campus_iface) +
    row("认证网关", d.gateway_ok ? "可达" : "不可达", !d.gateway_ok) +
    row("公网入口", d.public_ip || "解析失败", !d.public_ip) +
    row("自助服务直连", d.self_ok ? d.self_ms + " 毫秒" : "不通", !d.self_ok) +
    `<div class="hint" style="margin-top:6px">${esc(d.hint || "")}</div>`;
}

// 进「校园网」一次要拉两摊：网络本身（状态/流量/设备/记录）与自助服务账号块。
async function netEnter() {
  // 先按当前页签把该藏的面板藏掉：数据是异步的，等它回来再切会看到两块内容一起闪出来
  accSwitchTab(ACC.tab, false);
  netRefreshAll();
  accEnter();
}

async function netRefreshAll() {
  netDiag();
  const d = await netCheck();
  const phase = d && d.phase;
  if (phase === "off_campus") {
    // 不在校园网 → 走 WebVPN（没登录会直接报错，文案会提示先登录）
    netViaVpn();
    // 顺手把 WebVPN 的资源清单拉下来自己渲染（它自己的首页在 WebKit 里画不出来）
    loadVpnGroups().catch(() => {});
    return;
  }
  if (vpnGroups) vpnGroups.hidden = true;
  if (phase === "unauthed") netAutoTick();
  netUsage();
  netDevices();
  netRecords();
}

$("btn-net-refresh").addEventListener("click", () => {
  TREND.billsAt = 0;
  netRefreshAll();
  if (ACC && ACC.logged !== undefined) accRefresh();
});
$("btn-net-diag").addEventListener("click", netDiag);

// 网络会变：切走校园网/接上校园网都可能发生在窗口开着的时候。
// 只要停在校园网区，回窗口焦点或每分钟自动重测一次，卡片跟着三态自动切。
window.addEventListener("focus", () => { if (state.sec === "net") netRefreshAll(); });
setInterval(() => {
  if (state.sec === "net" && document.visibilityState === "visible") netRefreshAll();
}, 60000);
$("btn-net-login").addEventListener("click", netLogin);

// 掉线自动重登：开关存 localStorage；启动、回到前台、进校园网区都立即试一次，之后每 30 秒看一次
const NET_AUTO_KEY = "gzhmubox.netAuto";
const NET_AUTO_EVERY_MS = 30 * 1000;
const NET_AUTO_FAIL_GAP_MS = 60 * 1000;
$("net-auto").checked = localStorage.getItem(NET_AUTO_KEY) === "1";
let netAutoBusy = false;
let netAutoLastAt = 0;
let netAutoLastFail = false;
let netAutoPaused = false;

$("net-auto").addEventListener("change", () => {
  const on = $("net-auto").checked;
  localStorage.setItem(NET_AUTO_KEY, on ? "1" : "0");
  invoke("cmd_net_auto_set", { on }).catch(() => {});
  if (!on) return;
  netAutoPaused = false;
  const account = NET.account.value.trim();
  const password = NET.password.value;
  if (account && password && !NET.remember.checked) {
    NET.remember.checked = true;
    invoke("cmd_net_save", { account, password, remember: true }).catch(() => {});
  }
  netAutoTick(true);
});

async function netAutoTick(force = false) {
  if (netAutoBusy || localStorage.getItem(NET_AUTO_KEY) !== "1" || netAutoPaused) return false;
  const now = Date.now();
  if (!force) {
    if (now - netAutoLastAt < 15 * 1000) return false;
    if (netAutoLastFail && now - netAutoLastAt < NET_AUTO_FAIL_GAP_MS) return false;
  }
  netAutoBusy = true;
  netAutoLastAt = now;
  try {
    const st = await invoke("cmd_net_status", { account: "" }).catch(() => null);
    const d = st && st.ok && st.data;
    if (!d || d.phase !== "unauthed") {
      netAutoLastFail = false;
      return false;
    }
    const saved = await invoke("cmd_net_load").catch(() => null);
    const account = ((saved && saved.ok && saved.data && saved.data.account) || NET.account.value || "").trim();
    const password = (saved && saved.ok && saved.data && saved.data.password) || NET.password.value || "";
    if (!account || !password) return false;
    const r = await invoke("cmd_net_login", { account, password, remember: true }).catch(() => null);
    netAutoLastFail = !(r && r.ok);
    if (r && r.ok) {
      if (state.sec === "net") setStatus("校园网自动重登成功");
      netRefreshAll();
    }
    return !!(r && r.ok);
  } finally {
    netAutoBusy = false;
  }
}
setInterval(() => { if (document.visibilityState === "visible") netAutoTick(); }, NET_AUTO_EVERY_MS);
document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") netAutoTick(); });
window.addEventListener("focus", () => netAutoTick());
setTimeout(() => netAutoTick(), 1000);
listen("net-changed", () => {
  if (state.sec === "net") netRefreshAll();
});

async function netAutoSync() {
  let on = localStorage.getItem(NET_AUTO_KEY) === "1";
  if (localStorage.getItem(NET_AUTO_KEY) === null) {
    const r = await invoke("cmd_net_auto_get").catch(() => null);
    if (r && r.ok) {
      on = !!r.data;
      localStorage.setItem(NET_AUTO_KEY, on ? "1" : "0");
      $("net-auto").checked = on;
    }
  }
  invoke("cmd_net_auto_set", { on }).catch(() => {});
}

// 启动时查一次：上次登录过没有
netAutoSync();

initTheme();
loadColWidths();
setSection("home");
setView("watch");
netLoadSaved();
initSettings();
boot();

// ================= 账号区（学校用户自助服务系统） =================
// 全部命令按 /tmp/pm/contract.md：cmd_self_*，参数 camelCase，返回 Resp<T>。
// 只读数据走自助服务；破坏性操作一律先 confirm 并写清后果。

const ACC = {
  // 校园网区第一格默认就是校园网自己（登录卡 + 网关/流量/设备），自助服务页签要点才切
  tab: "net",
  status: null,
  logged: false,
  loaded: {},            // 各页签是否已加载
  last: "",              // 上次刷新时间 HH:MM:SS
  usage: { offset: 0, limit: 20, total: 0, rows: [] },
  pay: { offset: 0, limit: 20, total: 0 },
  bills: { rows: [], label: "", summary: null },
  plans: [],
  rec: { offset: 0, limit: 10, total: 0, rows: [] },
  emailPending: "",       // 已发信但还没点链接的地址
  emailResendAt: 0,       // 上次重发时间，60 秒内不再发
};

// ---------- 小工具 ----------
function fmtMin(m) {
  const n = Math.round(Number(m) || 0);
  if (n <= 0) return "0 分";
  const h = Math.floor(n / 60), r = n % 60;
  return h ? `${h} 小时 ${r} 分` : `${r} 分`;
}

function fmtMB(mb) {
  const n = Number(mb) || 0;
  return n >= 1024 ? `${(n / 1024).toFixed(2)} GB` : `${n.toFixed(1)} MB`;
}

function fmtYuan(y) {
  return `${(Number(y) || 0).toFixed(2)} 元`;
}

function fmtDT(s) {
  return s ? String(s) : "—";
}

// 消息容器：ok / bad 只加类，不覆盖原有类（.hint / .accmsg）
function accMsg(id, text, kind) {
  const n = $(id);
  if (!n) return;
  n.textContent = text || "";
  n.classList.remove("ok", "bad");
  if (kind === "ok" || kind === "bad") n.classList.add(kind);
  n.hidden = !text;
}

// 后端 captcha_png 可能是整串 data URL，也可能只是 base64
function accCapSrc(v) {
  const s = String(v || "");
  if (!s) return "";
  return s.startsWith("data:") ? s : `data:image/png;base64,${s}`;
}

function accDateStr(d) {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

// 顶栏：会话状态 + 上次刷新时间
function accStampSession(ok, text) {
  const dot = $("acc-sdot"), lab = $("acc-session");
  if (dot) dot.className = "dot " + (ok ? "ok" : "warn");
  if (lab) lab.textContent = text || (ok ? "已登录" : "未登录");
}

function accStampLast(note) {
  const d = new Date();
  const p = (n) => String(n).padStart(2, "0");
  ACC.last = `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
  const n = $("acc-last");
  if (n) n.textContent = `上次刷新 ${ACC.last}` + (note ? ` · ${note}` : "");
}

// ---------- CSV 导出 ----------
// 前端拼文本，后端弹原生保存对话框写盘（WebKitGTK 里 a[download] 不可靠）。
function csvCell(v) {
  const s = v === null || v === undefined ? "" : String(v);
  return /[",\r\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
}

function csvText(header, rows) {
  const lines = [header.map(csvCell).join(",")];
  for (const r of rows) lines.push(r.map(csvCell).join(","));
  // 带 BOM，Excel 打开中文不乱码
  return "\ufeff" + lines.join("\r\n") + "\r\n";
}

async function accSaveCsv(filename, header, rows, msgId) {
  if (!rows.length) { accMsg(msgId, "没有可导出的数据", "bad"); return; }
  const text = csvText(header, rows);
  if (IS_ANDROID) {
    const okCopy = await copyText(text);
    accMsg(msgId, okCopy ? "已复制 CSV 到剪贴板" : "复制失败，请重试", okCopy ? "ok" : "bad");
    return;
  }
  accMsg(msgId, "正在导出…");
  const r = await invoke("cmd_export_csv", { filename, csv: text })
    .catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) { accMsg(msgId, "导出失败：" + ((r && r.error) || "未知错误"), "bad"); return; }
  accMsg(msgId, r.data || "已导出", "ok");
}

// MAC 规整：去掉冒号/横线/空格，统一小写，便于子串过滤
function macKey(s) {
  return String(s || "").toLowerCase().replace(/[^0-9a-z]/g, "");
}

function accUsageFiltered() {
  const q = macKey($("acc-u-mac") && $("acc-u-mac").value);
  const rows = ACC.usage.rows || [];
  return q ? rows.filter((x) => macKey(x.mac).includes(q)) : rows;
}

// ---------- 登录 ----------
function accFillLoginFromNet() {
  const a = $("acc-account"), p = $("acc-password");
  if (!a || !p) return;
  // 与校园网同一套账号：没填过就借用「校园网」区已加载的保存值
  if (!a.value) a.value = ((NET && NET.account && NET.account.value) || "").trim();
  if (!p.value) p.value = (NET && NET.password && NET.password.value) || "";
}

async function accRefreshCaptcha(which) {
  const ex = which === "ex";
  const img = ex ? $("acc-ex-capimg") : $("acc-capimg");
  const input = ex ? $("acc-ex-captcha") : $("acc-captcha");
  const msgId = ex ? "acc-ex-msg" : "acc-login-msg";
  const r = await invoke("cmd_self_captcha").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg(msgId, "取验证码失败：" + ((r && r.error) || "未知错误"), "bad");
    return;
  }
  if (img) {
    img.src = accCapSrc(r.data);
    img.hidden = false;
  }
  if (input) input.value = "";
}

async function accLogin() {
  const account = $("acc-account").value.trim();
  const password = $("acc-password").value;
  const captcha = $("acc-captcha").value.trim();
  if (!account || !password) {
    accMsg("acc-login-msg", "学号和密码都要填", "bad");
    return;
  }
  const btn = $("btn-acc-login");
  btn.disabled = true;
  accMsg("acc-login-msg", "正在登录自助服务…");
  try {
    const r = await invoke("cmd_self_login", {
      account, password, captcha: captcha || null,
    }).catch((e) => ({ ok: false, error: String(e) }));
    if (!r || !r.ok) {
      accMsg("acc-login-msg", "登录失败：" + ((r && r.error) || "未知错误"), "bad");
      accRefreshCaptcha("login");
      return;
    }
    const d = r.data || {};
    if (d.ok) {
      ACC.logged = true;
      ACC.loaded = {};
      $("acc-login").hidden = true;
      const ok = await accStatus();
      if (ok) {
        accMsg("acc-login-msg", "");
        accSwitchTab(ACC.tab, true);
      }
      return;
    }
    // 还要验证码 / 验证码错误：换图后再填
    if (d.captcha_png) {
      $("acc-capimg").src = accCapSrc(d.captcha_png);
      $("acc-capimg").hidden = false;
    } else {
      accRefreshCaptcha("login");
    }
    $("acc-captcha").value = "";
    accMsg("acc-login-msg", d.message || (d.need_captcha ? "请输入验证码" : "登录失败"), "bad");
    $("acc-captcha").focus();
  } finally {
    btn.disabled = false;
  }
}

// ---------- 状态 ----------
async function accStatus() {
  const r = await invoke("cmd_self_status").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    ACC.status = null;
    ACC.logged = false;
    accStampSession(false, "未登录");
    accStampLast("读取失败");
    $("acc-login").hidden = ACC.tab === "net";
    $("acc-o-state").textContent = "未登录";
    $("acc-o-account").textContent = "";
    $("acc-o-grid").innerHTML = '<div class="hint">读取账号状态失败，登录后重试。</div>';
    accFillLoginFromNet();
    // 先换验证码（失败会自己写提示），再把「读取状态失败」盖回状态行，
    // 免得两条错误互相顶掉
    await accRefreshCaptcha("login");
    accMsg("acc-login-msg", "读取账号状态失败：" + ((r && r.error) || "未知错误"), "bad");
    return false;
  }
  const s = r.data || {};
  ACC.status = s;
  ACC.logged = !!s.logged_in;
  $("acc-login").hidden = ACC.logged || ACC.tab === "net";
  if (!ACC.logged) {
    accStampSession(false, "未登录");
    accStampLast("需要登录");
    $("acc-o-state").textContent = "未登录";
    $("acc-o-account").textContent = "";
    $("acc-o-grid").innerHTML = '<div class="hint">登录后显示账号状态、本月用量与余额。</div>';
    accMsg("acc-login-msg", "");
    accFillLoginFromNet();
    accRefreshCaptcha("login");
    if ($("net-trend")) renderTrend();
    return false;
  }
  accMsg("acc-login-msg", "");
  accStampSession(true, s.account ? `已登录 · ${s.account}` : "已登录");
  accStampLast("已同步");
  accRenderOverview(s);
  if ($("net-trend")) renderTrend();
  return true;
}

function accRenderOverview(s) {
  if (s.email) ACC.emailPending = "";
  $("acc-o-state").textContent = s.state || "未知";
  $("acc-o-account").textContent = s.account ? `账号 ${s.account}` : "";
  $("acc-dot").className = "dot " + (s.logged_in ? "ok" : "warn");

  const items = [
    ["姓名", s.user_name || "—"],
    ["账号状态", s.state || "—"],
    ["当前套餐", s.plan_name || "—"],
    ["计费方式", s.bill_style || "—"],
    ["下次结算", s.next_bill_date || "—"],
    ["本月时长", fmtMin(s.month_minutes)],
    ["本月流量", fmtMB(s.month_flow_mb)],
    ["账号余额", fmtYuan(s.balance_yuan)],
    ["绑定邮箱", s.email || (ACC.emailPending ? "未绑定（待验证 " + ACC.emailPending + "）" : "未绑定")],
    ["密保问题", s.question_state || (s.has_password_question ? "已设置" : "未知")],
  ];
  $("acc-o-grid").innerHTML = items.map(([k, v]) =>
    `<div class="accitem"><div class="k">${esc(k)}</div><div class="v">${esc(v)}</div></div>`
  ).join("");
  accMailPending();
}

/// 待验证邮箱下面挂「重发 / 改绑」。站点只有 /email/sendEmail 一个入口（绑定邮箱页只有一个
/// 「发送邮件」按钮，表单字段 csrftoken + email），没有撤销接口，所以「撤销」做不了；
/// 改绑 = 换一个地址重新走同一套「发信 → 点链接」流程。
function accMailPending() {
  if (!ACC.emailPending) return;
  for (const c of document.querySelectorAll("#acc-o-grid .accitem")) {
    if (c.querySelector(".k").textContent !== "绑定邮箱") continue;
    c.querySelector(".v").innerHTML = "未绑定（待验证 " + esc(ACC.emailPending) + "）" +
      '<span class="accmailbtns">' +
      '<button class="mini" data-mail="resend" title="再发一封验证邮件到这个地址">重发</button>' +
      '<button class="mini" data-mail="change" title="换一个邮箱地址重新绑定">改绑</button></span>' +
      '<span class="accmailnote"></span>';
  }
}

async function accMailAction(kind) {
  if (kind === "change") {
    ACC.emailPending = "";
    await accStatus();
    // 邮箱输入框在「设备与安全」那一组（account）里，先切过去再聚焦，否则 focus 落在隐藏元素上无效
    accSwitchTab("account", false);
    // 设备与安全那格是懒加载的，异步渲染会把刚聚焦的 input 换掉，所以再补一次聚焦
    const focusEmail = () => {
      const inp = $("acc-email");
      if (inp) { inp.scrollIntoView({ block: "center" }); inp.focus(); }
    };
    focusEmail();
    setTimeout(focusEmail, 800);
    return;
  }
  const email = ACC.emailPending;
  if (!email) return;
  const note = document.querySelector("#acc-o-grid .accmailnote");
  if (ACC.emailResendAt && Date.now() - ACC.emailResendAt < 60000) {
    if (note) note.textContent = "刚发过，60 秒后再重发";
    return;
  }
  if (note) note.textContent = "正在重发…";
  const r = await invoke("cmd_self_bind_email", { email }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    if (note) note.textContent = "重发失败：" + ((r && r.error) || "未知错误");
    return;
  }
  ACC.emailResendAt = Date.now();
  if (note) note.textContent = r.data || "验证邮件已重发";
}
/// 写操作之后把受影响的页签缓存打掉，下次切过去重新拉（概览另外走 accStatus 回读）
function accInvalidate(...names) {
  for (const n of names) delete ACC.loaded[n];
}

// ---------- 页签切换与懒加载 ----------
// 账号页只留三个页签：内容少的块并进同一页上下排，不各占一个页签。
const ACC_GROUPS = {
  overview: ["overview", "usage"],
  bill: ["bill", "record"],
  account: ["device", "security", "service"],
};

// 页签用事件委托绑定：初始化是异步的（要先读凭据/网络状态），早绑会晚一拍，用户点了没反应
document.addEventListener("click", (e) => {
  const mb = e.target.closest && e.target.closest("#acc-o-grid [data-mail]");
  if (mb) { accMailAction(mb.dataset.mail); return; }
  const b = e.target.closest && e.target.closest("#net-tabs .acc-tab");
  if (b) accSwitchTab(b.dataset.atab, false);
});

function accSwitchTab(name, force) {
  // 校园网区一个页签条管两块：第一格是校园网自己（网关/认证/体检/流量/设备/记录），其余三格是自助服务账号。
  const isNet = name === "net";
  if (!isNet && !ACC_GROUPS[name]) name = "overview";
  ACC.tab = name;
  // 自助服务登录卡不属于校园网页签；异步 accStatus 也不能把它塞回来
  $("acc-login").hidden = isNet || ACC.logged;
  // 只动校园网那一条页签条：教务区也复用 .acc-tab，全局选择器会把它的选中态一起清掉
  for (const b of document.querySelectorAll("#net-tabs .acc-tab")) {
    b.classList.toggle("active", b.dataset.atab === name);
  }
  const pane = $("net-pane");
  if (pane) pane.hidden = !isNet;
  const want = isNet ? [] : ACC_GROUPS[name].map((k) => "acc-" + k);
  for (const p of document.querySelectorAll("#sec-net .accpanel")) {
    if (p.id === "net-pane") continue;
    p.hidden = !want.includes(p.id);
  }
  if (isNet || !ACC.logged) return;
  for (const k of ACC_GROUPS[name]) accEnsureTab(k, force);
}

function accEnsureTab(name, force) {
  if (!ACC.logged) return;
  if (!force && ACC.loaded[name]) return;
  ACC.loaded[name] = true;
  if (name === "overview") {
    if (ACC.status) accRenderOverview(ACC.status);
    else accStatus();
  } else if (name === "usage") {
    accLoadUsage(0);
  } else if (name === "bill") {
    accLoadBill();
  } else if (name === "device") {
    accLoadDevices();
  } else if (name === "security") {
    accPrepSecurity();
  } else if (name === "service") {
    accPrepService();
  } else if (name === "record") {
    accLoadRecords();
  }
}

async function accEnter() {
  // 直接进「账号」区时校园网区可能从没打开过，NET 里的保存值还是空的，
  // 先补拉一次，再回填登录卡（两边是同一套账号密码）。
  if (NET && NET.account && !NET.account.value) {
    try {
      await netLoadSaved();
    } catch (e) {
      /* 读不到就让用户自己填 */
    }
  }
  accFillLoginFromNet();
  const ok = await accStatus();
  if (ok) accSwitchTab(ACC.tab, false);
}

async function accRefresh() {
  const btn = $("btn-acc-refresh");
  if (btn) btn.disabled = true;
  try {
    TREND.billsAt = 0;
    const ok = await accStatus();
    if (ok) {
      ACC.loaded = {};
      ACC.plansLoaded = false;
      ACC.capExLoaded = false;
      accEnsureTab(ACC.tab, true);
    }
  } finally {
    btn.disabled = false;
  }
}

// ---------- 用量 ----------
async function accLoadUsage(offset) {
  if (!ACC.logged) { accMsg("acc-u-msg", "先登录自助服务", "bad"); return; }
  const start = $("acc-u-start").value;
  const end = $("acc-u-end").value;
  if (!start || !end) { accMsg("acc-u-msg", "先选起止日期", "bad"); return; }
  if (start > end) { accMsg("acc-u-msg", "起始日期不能晚于截止日期", "bad"); return; }

  ACC.usage.offset = Math.max(0, Number(offset) || 0);
  accMsg("acc-u-msg", "正在查询…");
  $("acc-u-rows").innerHTML = `<tr class="hint"><td colspan="9">正在查询上网记录…</td></tr>`;
  $("acc-u-pager").innerHTML = "";

  const r = await invoke("cmd_self_online_log", {
    start, end, offset: ACC.usage.offset, limit: ACC.usage.limit,
  }).catch((e) => ({ ok: false, error: String(e) }));

  if (!r || !r.ok) {
    ACC.usage.rows = [];
    $("acc-u-rows").innerHTML = `<tr class="hint"><td colspan="9">查询失败：${esc((r && r.error) || "未知错误")}</td></tr>`;
    accMsg("acc-u-msg", "查询失败", "bad");
    return;
  }

  const d = r.data || { total: 0, rows: [] };
  ACC.usage.total = Number(d.total) || 0;
  ACC.usage.rows = d.rows || [];
  accStampLast();
  accRenderUsage();
  accPager($("acc-u-pager"), ACC.usage, (off) => accLoadUsage(off));
}

// 用量表渲染：MAC 过滤只作用于「当前页」（站点接口没有 MAC 查询参数）
function accRenderUsage() {
  const all = ACC.usage.rows || [];
  const q = macKey($("acc-u-mac") && $("acc-u-mac").value);
  const rows = accUsageFiltered();
  if (!all.length) {
    accMsg("acc-u-msg", ACC.usage.total ? `共 ${ACC.usage.total} 条` : "没有记录", "ok");
    $("acc-u-rows").innerHTML = `<tr class="hint"><td colspan="9">这个日期范围内没有上网记录。</td></tr>`;
    return;
  }
  accMsg("acc-u-msg",
    q ? `共 ${ACC.usage.total} 条 · 本页 ${all.length} 条中 ${rows.length} 条匹配 MAC`
      : `共 ${ACC.usage.total} 条 · 本页 ${all.length} 条`,
    "ok");
  if (!rows.length) {
    $("acc-u-rows").innerHTML = `<tr class="hint"><td colspan="9">本页没有匹配该 MAC 的记录；站点接口不支持按 MAC 查询，只在当前页过滤。</td></tr>`;
    return;
  }
  $("acc-u-rows").innerHTML = rows.map((x) => `<tr>
    <td>${esc(fmtDT(x.login_at))}</td>
    <td>${esc(fmtDT(x.logout_at))}</td>
    <td>${esc(fmtMin(x.minutes))}</td>
    <td>${esc(fmtMB(x.flow_mb))}</td>
    <td>${esc(fmtMB(x.up_mb))}</td>
    <td>${esc(fmtMB(x.down_mb))}</td>
    <td class="mono">${esc(x.mac || "—")}</td>
    <td class="mono">${esc(x.nas_ip || "—")}</td>
    <td>${esc(fmtYuan(x.money))}</td>
  </tr>`).join("");
}

// 导出全部页：每页 200 条，最多 2000 条，避免把站点拖垮
async function accExportUsage() {
  if (!ACC.logged) { accMsg("acc-u-msg", "先登录自助服务", "bad"); return; }
  const start = $("acc-u-start").value;
  const end = $("acc-u-end").value;
  if (!start || !end) { accMsg("acc-u-msg", "先选起止日期", "bad"); return; }
  if (start > end) { accMsg("acc-u-msg", "起始日期不能晚于截止日期", "bad"); return; }

  const limit = 200, cap = 2000;
  let offset = 0, all = [], total = 0;
  accMsg("acc-u-msg", "正在逐页拉取…");
  while (all.length < cap) {
    const r = await invoke("cmd_self_online_log", { start, end, offset, limit })
      .catch((e) => ({ ok: false, error: String(e) }));
    if (!r || !r.ok) {
      accMsg("acc-u-msg", `导出失败（已取 ${all.length} 条）：${(r && r.error) || "未知错误"}`, "bad");
      return;
    }
    const d = r.data || {};
    total = Number(d.total) || 0;
    const rows = d.rows || [];
    all = all.concat(rows);
    offset += rows.length;
    if (!rows.length || all.length >= total) break;
  }
  if (all.length > cap) all = all.slice(0, cap);
  const q = macKey($("acc-u-mac") && $("acc-u-mac").value);
  const list = q ? all.filter((x) => macKey(x.mac).includes(q)) : all;
  const header = ["登录时间", "下线时间", "时长(分钟)", "流量(MB)", "上行(MB)", "下行(MB)", "MAC", "NAS", "金额(元)"];
  const rows = list.map((x) => [x.login_at, x.logout_at, x.minutes, x.flow_mb, x.up_mb, x.down_mb, x.mac, x.nas_ip, x.money]);
  await accSaveCsv(`上网记录_${start}_${end}.csv`, header, rows, "acc-u-msg");
}

// 分页条：上一页 / 下一页 + 页码，与消息区的表格滚动放在同一套容器里
function accPager(box, pg, go) {
  if (!box) return;
  const total = Number(pg.total) || 0;
  const limit = Number(pg.limit) || 20;
  const pages = Math.max(1, Math.ceil(total / limit));
  const page = Math.min(pages, Math.floor((Number(pg.offset) || 0) / limit) + 1);

  box.innerHTML = "";
  const prev = document.createElement("button");
  const next = document.createElement("button");
  const label = document.createElement("span");
  prev.className = "mini";
  next.className = "mini";
  prev.textContent = "上一页";
  next.textContent = "下一页";
  label.className = "pg-label";
  label.textContent = `第 ${page} / ${pages} 页 · 共 ${total} 条`;
  prev.disabled = page <= 1;
  next.disabled = page >= pages;
  prev.addEventListener("click", () => go((page - 2) * limit));
  next.addEventListener("click", () => go(page * limit));
  box.append(prev, next, label);
}

// ---------- 账单 ----------
async function accLoadBill() {
  if (!ACC.logged) { accMsg("acc-b-msg", "先登录自助服务", "bad"); return; }
  // 0 = 全部年份（后端逐年拉 2019..今年 再合并）
  const year = Number($("acc-b-year").value) || 0;
  const all = year === 0;
  const label = all ? "全部年份" : `${year} 年`;
  accMsg("acc-b-msg", "正在查询…");
  $("acc-b-sum").innerHTML = "";
  $("acc-b-rows").innerHTML = `<tr class="hint"><td colspan="6">正在查询账单…</td></tr>`;
  $("acc-p-rows").innerHTML = `<tr class="hint"><td colspan="4">正在查询充值明细…</td></tr>`;
  $("acc-p-pager").innerHTML = "";

  const rb = await invoke(all ? "cmd_self_bills_all" : "cmd_self_bills", all ? {} : { year })
    .catch((e) => ({ ok: false, error: String(e) }));
  if (!rb || !rb.ok) {
    $("acc-b-rows").innerHTML = `<tr class="hint"><td colspan="6">账单查询失败：${esc((rb && rb.error) || "未知错误")}</td></tr>`;
    accMsg("acc-b-msg", "账单查询失败", "bad");
  } else {
    const d = rb.data || {};
    const s = d.summary || {};
    $("acc-b-sum").innerHTML = [
      ["使用时长", fmtMin(s.use_time_min)],
      ["使用流量", fmtMB(s.use_flow_mb)],
      ["使用金额", fmtYuan(s.use_money)],
      ["基础费用", fmtYuan(s.base_money)],
    ].map(([k, v]) =>
      `<div class="accstat"><div class="k">${esc(k)}</div><div class="v">${esc(v)}</div></div>`
    ).join("");

    const rows = d.rows || [];
    ACC.bills = { rows, label, summary: s };
    if (rows.length) {
      $("acc-b-rows").innerHTML = rows.map((x) => `<tr>
        <td>${esc(fmtDT(x.start))}</td>
        <td>${esc(fmtDT(x.end))}</td>
        <td>${esc(x.plan || "—")}</td>
        <td>${esc(fmtYuan(x.money))}</td>
        <td>${esc(fmtMin(x.minutes))}</td>
        <td>${esc(fmtMB(x.flow_mb))}</td>
      </tr>`).join("");
    } else {
      $("acc-b-rows").innerHTML = `<tr class="hint"><td colspan="6">${all ? "这些年份" : "这一年"}没有账单记录。</td></tr>`;
    }
    const failed = d.years_failed || [];
    const note = failed.length ? ` · ${failed.length} 年查询失败（${failed[0]}）` : "";
    accMsg("acc-b-msg", `${label} · 账单 ${rows.length} 条${note}`, failed.length ? "bad" : "ok");
  }
  accStampLast();
  accLoadPayments(0);
}

async function accExportBills() {
  if (!ACC.logged) { accMsg("acc-b-msg", "先登录自助服务", "bad"); return; }
  const b = ACC.bills || { rows: [], label: "" };
  if (!b.rows || !b.rows.length) { accMsg("acc-b-msg", "先查询账单再导出", "bad"); return; }
  const header = ["开始", "结束", "套餐", "金额(元)", "时长(分钟)", "流量(MB)"];
  const rows = b.rows.map((x) => [x.start, x.end, x.plan, x.money, x.minutes, x.flow_mb]);
  await accSaveCsv(`账单_${b.label || "导出"}.csv`, header, rows, "acc-b-msg");
}

async function accExportPayments() {
  if (!ACC.logged) { accMsg("acc-p-msg", "先登录自助服务", "bad"); return; }
  const limit = 200, cap = 2000;
  let offset = 0, all = [], total = 0;
  accMsg("acc-p-msg", "正在逐页拉取…");
  while (all.length < cap) {
    const r = await invoke("cmd_self_payments", { offset, limit })
      .catch((e) => ({ ok: false, error: String(e) }));
    if (!r || !r.ok) {
      accMsg("acc-p-msg", `导出失败（已取 ${all.length} 条）：${(r && r.error) || "未知错误"}`, "bad");
      return;
    }
    const d = r.data || {};
    total = Number(d.total) || 0;
    const rows = d.rows || [];
    all = all.concat(rows);
    offset += rows.length;
    if (!rows.length || all.length >= total) break;
  }
  if (all.length > cap) all = all.slice(0, cap);
  const header = ["时间", "金额(元)", "方式", "说明"];
  const rows = all.map((x) => [x.at, x.amount, x.way, x.note]);
  await accSaveCsv("充值明细.csv", header, rows, "acc-p-msg");
}

async function accLoadPayments(offset) {
  if (!ACC.logged) return;
  ACC.pay.offset = Math.max(0, Number(offset) || 0);
  $("acc-p-rows").innerHTML = `<tr class="hint"><td colspan="4">正在查询充值明细…</td></tr>`;
  $("acc-p-pager").innerHTML = "";

  const r = await invoke("cmd_self_payments", {
    offset: ACC.pay.offset, limit: ACC.pay.limit,
  }).catch((e) => ({ ok: false, error: String(e) }));

  if (!r || !r.ok) {
    $("acc-p-rows").innerHTML = `<tr class="hint"><td colspan="4">充值明细查询失败：${esc((r && r.error) || "未知错误")}</td></tr>`;
    accMsg("acc-p-msg", "充值明细查询失败", "bad");
    return;
  }

  const d = r.data || { total: 0, rows: [] };
  ACC.pay.total = Number(d.total) || 0;
  const rows = d.rows || [];
  const sum = rows.reduce((a, x) => a + (Number(x.amount) || 0), 0);
  accMsg("acc-p-msg",
    ACC.pay.total ? `共 ${ACC.pay.total} 笔 · 本页合计 ${fmtYuan(sum)}` : "没有充值记录",
    "ok");

  if (!rows.length) {
    $("acc-p-rows").innerHTML = `<tr class="hint"><td colspan="4">没有充值记录。</td></tr>`;
    return;
  }
  $("acc-p-rows").innerHTML = rows.map((x) => `<tr>
    <td>${esc(fmtDT(x.at))}</td>
    <td>${esc(fmtYuan(x.amount))}</td>
    <td>${esc(x.way || "—")}</td>
    <td>${esc(x.note || "—")}</td>
  </tr>`).join("");

  accPager($("acc-p-pager"), ACC.pay, (off) => accLoadPayments(off));
}

// ---------- 设备 ----------
// ---------- 记录：业务办理流水 ----------

function accRecRange(days) {
  const end = new Date();
  const start = new Date(end.getTime() - (days - 1) * 86400000);
  const iso = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  if ($("acc-r-start")) $("acc-r-start").value = iso(start);
  if ($("acc-r-end")) $("acc-r-end").value = iso(end);
}

async function accLoadRecords(reset) {
  if (!ACC.logged) { accMsg("acc-r-msg", "先登录自助服务", "bad"); return; }
  if (reset !== false) ACC.rec.offset = ACC.rec.offset || 0;
  const start = ($("acc-r-start") && $("acc-r-start").value) || "";
  const end = ($("acc-r-end") && $("acc-r-end").value) || "";
  if (!start || !end) { accMsg("acc-r-msg", "先选起止日期", "bad"); return; }
  accMsg("acc-r-msg", "");
  $("acc-r-rows").innerHTML = `<tr class="hint"><td colspan="3">正在查询办理记录…</td></tr>`;

  const r = await invoke("cmd_self_operator_log", {
    start, end, offset: ACC.rec.offset, limit: ACC.rec.limit,
  }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    $("acc-r-rows").innerHTML = `<tr class="hint"><td colspan="3">查询失败：${esc((r && r.error) || "未知错误")}</td></tr>`;
    return;
  }
  const d = r.data || {};
  const rows = d.rows || [];
  ACC.rec.total = Number(d.total) || 0;
  ACC.rec.rows = rows;
  accRecPageLabel();

  if (!rows.length) {
    $("acc-r-rows").innerHTML = `<tr class="hint"><td colspan="3">这段时间没有办理记录。</td></tr>`;
    return;
  }
  $("acc-r-rows").innerHTML = rows.map((x) => `<tr>
    <td class="mono">${esc(x.time || "—")}</td>
    <td>${esc(x.action || "—")}</td>
    <td class="dim">${esc(x.note || "—")}</td>
  </tr>`).join("");
}

function accRecPageLabel() {
  const n = $("acc-r-page");
  if (!n) return;
  const pages = Math.max(1, Math.ceil(ACC.rec.total / ACC.rec.limit));
  const cur = Math.floor(ACC.rec.offset / ACC.rec.limit) + 1;
  n.textContent = `第 ${cur} / ${pages} 页 · 共 ${ACC.rec.total} 条`;
}

async function accExportRecords() {
  const start = ($("acc-r-start") && $("acc-r-start").value) || "";
  const end = ($("acc-r-end") && $("acc-r-end").value) || "";
  if (!start || !end) { accMsg("acc-r-msg", "先选起止日期", "bad"); return; }
  accMsg("acc-r-msg", "正在读取全部记录…");
  const rows = [];
  for (let off = 0; off < 500; off += 100) {
    const r = await invoke("cmd_self_operator_log", { start, end, offset: off, limit: 100 })
      .catch((e) => ({ ok: false, error: String(e) }));
    if (!r || !r.ok) { accMsg("acc-r-msg", "导出失败：" + ((r && r.error) || "未知错误"), "bad"); return; }
    const part = (r.data && r.data.rows) || [];
    for (const x of part) rows.push([x.time || "", x.action || "", x.note || ""]);
    if (part.length < 100) break;
  }
  await accSaveCsv("业务办理记录.csv", ["办理时间", "业务", "备注"], rows, "acc-r-msg");
}

async function accLoadDevices() {
  if (!ACC.logged) { accMsg("acc-d-msg", "先登录自助服务", "bad"); return; }
  accMsg("acc-d-msg", "");
  $("acc-d-rows").innerHTML = `<tr class="hint"><td colspan="5">正在查询已绑定设备…</td></tr>`;

  const r = await invoke("cmd_self_devices").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    $("acc-d-rows").innerHTML = `<tr class="hint"><td colspan="5">设备查询失败：${esc((r && r.error) || "未知错误")}</td></tr>`;
    return;
  }
  const list = r.data || [];
  if (!list.length) {
    $("acc-d-rows").innerHTML = `<tr class="hint"><td colspan="5">没有已绑定的设备。</td></tr>`;
    return;
  }
  $("acc-d-rows").innerHTML = list.map((d) => `<tr>
    <td class="mono">${esc(d.mac || "—")}</td>
    <td>${esc(d.comment || "—")}</td>
    <td>${esc(fmtDT(d.bind_at))}</td>
    <td class="mono">${esc(d.ip || "—")}</td>
    <td><button class="mini" data-mac="${esc(d.mac || "")}">解绑</button></td>
  </tr>`).join("");

  $("acc-d-rows").querySelectorAll("button[data-mac]").forEach((b) => {
    b.addEventListener("click", () => accUnbind(b.dataset.mac, b));
  });
}

async function accUnbind(mac, btn) {
  if (!mac) return;
  if (!confirm(`该设备下次上网要重新绑定，确认解绑 ${mac} ？`)) return;
  btn.disabled = true;
  const r = await invoke("cmd_self_unbind", { mac }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-d-msg", "解绑失败：" + ((r && r.error) || "未知错误"), "bad");
    btn.disabled = false;
    return;
  }
  accMsg("acc-d-msg", r.data || "已解绑", "ok");
  accLoadDevices();
}

// ---------- 安全 ----------
const ACC_QUESTIONS = [
  "我的出生地",
  "我的小学名称",
  "我的母亲姓名",
  "我的父亲姓名",
  "我最喜欢的书",
  "我的第一份工作",
  "我的宠物名字",
  "我最喜欢的老师",
];

function accBuildQuestions() {
  const box = $("acc-q-list");
  if (!box || box.dataset.built) return;
  box.dataset.built = "1";
  const opts = ["请选择问题", ...ACC_QUESTIONS]
    .map((q, i) => `<option value="${i ? esc(q) : ""}">${esc(q)}</option>`)
    .join("");
  box.innerHTML = [0, 1, 2].map((i) => `
    <div class="accq-row">
      <select class="qsel" data-i="${i}" aria-label="密保问题 ${i + 1}">${opts}</select>
      <input class="qans" data-i="${i}" type="text" autocomplete="off" placeholder="答案">
    </div>`).join("");
}

function accPrepSecurity() {
  if (ACC.status && ACC.status.email && !$("acc-email").value) {
    $("acc-email").value = ACC.status.email;
  }
}

async function accChangePassword() {
  const oldP = $("acc-pw-old").value;
  const newP = $("acc-pw-new").value;
  const cf = $("acc-pw-confirm").value;
  if (!oldP || !newP || !cf) { accMsg("acc-pw-msg", "三个密码都要填", "bad"); return; }
  if (newP !== cf) { accMsg("acc-pw-msg", "两次输入的新密码不一致", "bad"); return; }
  if (!confirm("改完校园网登录密码可能一起变，应用里保存的密码会失效。确认修改密码 ？")) return;

  accMsg("acc-pw-msg", "正在提交…");
  const r = await invoke("cmd_self_change_password", {
    oldPassword: oldP, newPassword: newP, confirm: cf,
  }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-pw-msg", "修改失败：" + ((r && r.error) || "未知错误"), "bad");
    return;
  }
  accMsg("acc-pw-msg", r.data || "密码已修改", "ok");
  $("acc-pw-old").value = "";
  $("acc-pw-new").value = "";
  $("acc-pw-confirm").value = "";
}

async function accSetQuestion() {
  const pw = $("acc-q-pw").value;
  if (!pw) { accMsg("acc-q-msg", "先填当前密码", "bad"); return; }
  const qs = [...document.querySelectorAll("#acc-q-list .qsel")].map((s) => s.value);
  const as = [...document.querySelectorAll("#acc-q-list .qans")].map((i) => i.value.trim());
  if (qs.some((q) => !q) || as.some((a) => !a)) {
    accMsg("acc-q-msg", "三组问题和答案都要填", "bad");
    return;
  }
  if (new Set(qs).size !== 3) { accMsg("acc-q-msg", "三个问题不能重复", "bad"); return; }
  if (!confirm("保存后会覆盖原有的密保问题，请记牢答案。确认保存 ？")) return;

  accMsg("acc-q-msg", "正在提交…");
  const questions = qs.map((q, i) => [q, as[i]]);
  const r = await invoke("cmd_self_set_question", { password: pw, questions })
    .catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-q-msg", "保存失败：" + ((r && r.error) || "未知错误"), "bad");
    return;
  }
  accMsg("acc-q-msg", r.data || "密保已保存", "ok");
  $("acc-q-pw").value = "";
  // 回读一次，概览里的「密保问题」立刻从 未设置/未知 变成 已设置
  await accStatus();
}

async function accBindEmail() {
  const email = $("acc-email").value.trim();
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) {
    accMsg("acc-email-msg", "填一个完整的邮箱地址", "bad");
    return;
  }
  if (!confirm(`学校会往 ${email} 发一封验证邮件，点邮件里的链接后绑定才生效。确认发送 ？`)) return;

  accMsg("acc-email-msg", "正在提交…");
  const r = await invoke("cmd_self_bind_email", { email }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-email-msg", "提交失败：" + ((r && r.error) || "未知错误"), "bad");
    return;
  }
  // 邮件里的链接点了才算绑上：回读到的仍是旧值，先把待验证的地址记下来，概览里标出来
  ACC.emailPending = email;
  await accStatus();
  accMsg("acc-email-msg", (r.data || "验证邮件已发送") + "（" + email + "，点邮件里的链接后才生效）", "ok");
  $("acc-email").value = "";
}

// ---------- 办理 ----------
function accPrepService() {
  if (!ACC.capExLoaded) {
    ACC.capExLoaded = true;
    accRefreshCaptcha("ex");
  }
  if (!ACC.plansLoaded) {
    ACC.plansLoaded = true;
    accLoadPlans();
  }
}

// 套餐列表从 /service/exchange 的套餐卡解析，不写死 serid
async function accLoadPlans() {
  const sel = $("acc-ex-plan");
  if (!sel) return;
  const r = await invoke("cmd_self_plans").catch((e) => ({ ok: false, error: String(e) }));
  const hint = (r && r.error) || "未知错误";
  if (!r || !r.ok) {
    ACC.plans = [];
    sel.disabled = true;
    sel.innerHTML = `<option value="">（未能读取套餐：${esc(hint)}）</option>`;
    accMsg("acc-ex-msg", "换购套餐列表读取失败：" + hint, "bad");
    return;
  }
  const list = r.data || [];
  ACC.plans = list;
  if (!list.length) {
    sel.disabled = true;
    sel.innerHTML = `<option value="">（站点没有返回套餐）</option>`;
    return;
  }
  sel.disabled = false;
  sel.innerHTML = list.map((p) => {
    const bits = [p.name || `套餐 ${p.serid}`];
    if (p.price_yuan) bits.push(`${p.price_yuan.toFixed(2)} 元`);
    if (p.flow_mb) bits.push(p.flow_mb >= 1024 ? `${(p.flow_mb / 1024).toFixed(2)} GB` : `${p.flow_mb.toFixed(0)} MB`);
    return `<option value="${esc(p.serid)}">${esc(bits.join(" · "))}</option>`;
  }).join("");
  accMsg("acc-ex-msg", `套餐 ${list.length} 个（解析自换购页）`, "ok");
}

async function accStop() {
  const flag = Number($("acc-stop-mode").value) || 1;
  const date = $("acc-stop-date").value || null;
  const text = flag === 1
    ? "立即报停会当场断网并停止计费。确认报停 ？"
    : "预约报停会在本计费周期结束后断网并停止计费。确认预约 ？";
  if (!confirm(text)) return;

  accMsg("acc-stop-msg", "正在提交…");
  const r = await invoke("cmd_self_stop", { flag, date }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-stop-msg", "报停失败：" + ((r && r.error) || "未知错误"), "bad");
    return;
  }
  accMsg("acc-stop-msg", r.data || "已提交报停", "ok");
  accInvalidate("device", "usage", "bill", "record");
  accStatus();
}

async function accReopen() {
  const flag = Number($("acc-reopen-mode").value) || 1;
  const date = $("acc-reopen-date").value || null;
  const text = flag === 1
    ? "复通后账号立即恢复上网，按当前套餐继续计费。确认复通 ？"
    : "预约复通会在指定周期恢复上网并继续计费。确认预约 ？";
  if (!confirm(text)) return;

  accMsg("acc-reopen-msg", "正在提交…");
  const r = await invoke("cmd_self_reopen", { flag, date }).catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-reopen-msg", "复通失败：" + ((r && r.error) || "未知错误"), "bad");
    return;
  }
  accMsg("acc-reopen-msg", r.data || "已提交复通", "ok");
  accInvalidate("device", "usage", "bill", "record");
  accStatus();
}

async function accUndoStop() {
  if (!confirm("撤销报停后账号继续正常计费，不会断网。确认撤销 ？")) return;
  accMsg("acc-stop-msg", "正在提交…");
  const r = await invoke("cmd_self_undo_stop").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-stop-msg", "撤销失败：" + ((r && r.error) || "未知错误"), "bad");
    return;
  }
  accMsg("acc-stop-msg", r.data || "已撤销报停", "ok");
  accInvalidate("device", "usage", "bill", "record");
  accStatus();
}

async function accUndoReopen() {
  if (!confirm("撤销复通会取消刚才的复通申请。确认撤销 ？")) return;
  accMsg("acc-reopen-msg", "正在提交…");
  const r = await invoke("cmd_self_undo_reopen").catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-reopen-msg", "撤销失败：" + ((r && r.error) || "未知错误"), "bad");
    return;
  }
  accMsg("acc-reopen-msg", r.data || "已撤销复通", "ok");
  accInvalidate("device", "usage", "bill", "record");
  accStatus();
}

async function accExchange() {
  const sel = $("acc-ex-plan");
  // 后端 serid 是 String，这里必须原样传字符串
  const serid = sel ? String(sel.value || "") : "";
  if (!serid) {
    accMsg("acc-ex-msg", "先选一个套餐（套餐列表没读到时不能换购）", "bad");
    return;
  }
  const captcha = $("acc-ex-captcha").value.trim();
  if (!captcha) { accMsg("acc-ex-msg", "先填验证码", "bad"); return; }
  const plan = (ACC.plans || []).find((p) => String(p.serid) === serid);
  const name = plan ? plan.name : `套餐 ${serid}`;
  const cost = plan && plan.price_yuan ? `从余额扣 ${plan.price_yuan.toFixed(2)} 元，` : "从余额扣费，";
  if (!confirm(`${cost}立即生效，不可退。确认换购「${name}」？`)) return;

  accMsg("acc-ex-msg", "正在提交…");
  const r = await invoke("cmd_self_exchange", { serid, captcha })
    .catch((e) => ({ ok: false, error: String(e) }));
  if (!r || !r.ok) {
    accMsg("acc-ex-msg", "换购失败：" + ((r && r.error) || "未知错误"), "bad");
    accRefreshCaptcha("ex");
    return;
  }
  const d = r.data || {};
  if (d.ok) {
    accMsg("acc-ex-msg", d.message || "换购成功", "ok");
    accInvalidate("usage", "bill", "record");
    accStatus();
    return;
  }
  if (d.captcha_png) {
    $("acc-ex-capimg").src = accCapSrc(d.captcha_png);
    $("acc-ex-capimg").hidden = false;
  } else {
    accRefreshCaptcha("ex");
  }
  $("acc-ex-captcha").value = "";
  accMsg("acc-ex-msg", d.message || (d.need_captcha ? "验证码不正确，再填一次" : "换购失败"), "bad");
  $("acc-ex-captcha").focus();
}

// ---------- 初始化 ----------
function accBuildYears() {
  const sel = $("acc-b-year");
  if (!sel || sel.options.length) return;
  const y = new Date().getFullYear();
  const years = [0, 1, 2, 3, 4, 5, 6, 7].map((i) => y - i);
  sel.innerHTML = `<option value="0">全部年份</option>` +
    years.map((v) => `<option value="${v}">${v} 年</option>`).join("");
  sel.value = String(y);
}

function accDefaultRange() {
  const end = new Date();
  const start = new Date();
  start.setDate(start.getDate() - 30);
  $("acc-u-start").value = accDateStr(start);
  $("acc-u-end").value = accDateStr(end);
}

function accToggleDate(selId, dateId) {
  const sel = $(selId), d = $(dateId);
  if (!sel || !d) return;
  const sync = () => {
    // flag=2 是预约，才用得到日期；立即办理（flag=1）时日期没有意义
    d.disabled = Number(sel.value) !== 2;
    if (d.disabled) d.value = "";
  };
  sel.addEventListener("change", sync);
  sync();
}

function initAcc() {
  if (!$("btn-acc-login")) return;

  accBuildYears();
  accBuildQuestions();
  accDefaultRange();
  accToggleDate("acc-stop-mode", "acc-stop-date");
  accToggleDate("acc-reopen-mode", "acc-reopen-date");




  // 登录
  $("btn-acc-login").addEventListener("click", accLogin);
  $("btn-acc-cap").addEventListener("click", () => accRefreshCaptcha("login"));
  $("acc-capimg").addEventListener("click", () => accRefreshCaptcha("login"));
  $("acc-captcha").addEventListener("keydown", (e) => { if (e.key === "Enter") accLogin(); });
  $("btn-acc-relogin").addEventListener("click", () => {
    $("acc-login").hidden = false;
    accFillLoginFromNet();
    accRefreshCaptcha("login");
    accMsg("acc-login-msg", "填学号和密码重新登录自助服务。");
    $("acc-account").focus();
  });

  // 用量
  $("btn-acc-u-q").addEventListener("click", () => accLoadUsage(0));
  $("btn-acc-u-30").addEventListener("click", () => {
    accDefaultRange();
    accLoadUsage(0);
  });
  $("acc-u-start").addEventListener("change", () => accLoadUsage(0));
  $("acc-u-end").addEventListener("change", () => accLoadUsage(0));
  $("acc-u-mac").addEventListener("input", accRenderUsage);
  $("btn-acc-u-export").addEventListener("click", accExportUsage);

  // 账单
  $("btn-acc-b-q").addEventListener("click", accLoadBill);
  $("acc-b-year").addEventListener("change", accLoadBill);
  $("btn-acc-b-export").addEventListener("click", accExportBills);
  $("btn-acc-p-export").addEventListener("click", accExportPayments);

  // 设备
  $("btn-acc-d-q").addEventListener("click", accLoadDevices);

  // 记录页
  if ($("btn-acc-r-q")) $("btn-acc-r-q").addEventListener("click", () => { ACC.rec.offset = 0; accLoadRecords(); });
  if ($("btn-acc-r-7")) $("btn-acc-r-7").addEventListener("click", () => { accRecRange(7); ACC.rec.offset = 0; accLoadRecords(); });
  if ($("btn-acc-r-30")) $("btn-acc-r-30").addEventListener("click", () => { accRecRange(30); ACC.rec.offset = 0; accLoadRecords(); });
  if ($("btn-acc-r-prev")) $("btn-acc-r-prev").addEventListener("click", () => {
    ACC.rec.offset = Math.max(0, ACC.rec.offset - ACC.rec.limit); accLoadRecords();
  });
  if ($("btn-acc-r-next")) $("btn-acc-r-next").addEventListener("click", () => {
    if (ACC.rec.offset + ACC.rec.limit < ACC.rec.total) { ACC.rec.offset += ACC.rec.limit; accLoadRecords(); }
  });
  if ($("btn-acc-r-export")) $("btn-acc-r-export").addEventListener("click", accExportRecords);
  accRecRange(30);

  // 安全
  $("btn-acc-pw").addEventListener("click", accChangePassword);
  $("btn-acc-q").addEventListener("click", accSetQuestion);
  $("btn-acc-email").addEventListener("click", accBindEmail);

  // 办理
  $("btn-acc-stop").addEventListener("click", accStop);
  $("btn-acc-undo-stop").addEventListener("click", accUndoStop);
  $("btn-acc-reopen").addEventListener("click", accReopen);
  $("btn-acc-undo-reopen").addEventListener("click", accUndoReopen);
  $("btn-acc-exchange").addEventListener("click", accExchange);
  $("btn-acc-ex-cap").addEventListener("click", () => accRefreshCaptcha("ex"));
  $("acc-ex-capimg").addEventListener("click", () => accRefreshCaptcha("ex"));
}

let chartResizeTimer = 0;
window.addEventListener("resize", () => {
  clearTimeout(chartResizeTimer);
  chartResizeTimer = setTimeout(() => {
    if (POWER.hist && POWER.hist.length >= 2 && POWER.chart && !POWER.chart.hidden) powerTrend(POWER.hist);
    if ($("net-trend")) renderTrend();
  }, 150);
});

initAcc();
