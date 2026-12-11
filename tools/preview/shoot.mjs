
// 界面截图自检：把 ui/ 直接喂给 Chrome headless，用 __TAURI__ 桩顶掉后端，
// 按 scenarios.json 逐屏截 PNG 到 /tmp/gz-shots。只读 ui/，不启动 Tauri、不碰真实账号。
// 用法：node tools/preview/shoot.mjs
import { spawn } from "node:child_process";
import { mkdir, readFile, writeFile, rm } from "node:fs/promises";
import path from "node:path";

const ROOT = "/mnt/E/code/gzhmubox";
const PAGE = "file://" + ROOT + "/ui/index.html";
const OUT = process.env.OUT || "/tmp/gz-shots";
const PORT = Number(process.env.CDP_PORT || 9333);
const PROFILE = "/tmp/gz-cdp-prof";

class CDP {
  constructor(ws) {
    this.ws = ws; this.id = 0; this.pending = new Map(); this.errors = [];
    ws.onmessage = (ev) => {
      const msg = JSON.parse(ev.data);
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        msg.error ? reject(new Error(JSON.stringify(msg.error))) : resolve(msg.result);
      } else if (msg.method === "Runtime.exceptionThrown") {
        this.errors.push((msg.params.exceptionDetails.exception || {}).description || msg.params.exceptionDetails.text);
      } else if (msg.method === "Runtime.consoleAPICalled" && msg.params.type === "error") {
        this.errors.push(msg.params.args.map((a) => a.value ?? a.description ?? "").join(" "));
      }
    };
  }
  send(method, params = {}, sessionId) {
    const id = ++this.id;
    const body = { id, method, params };
    if (sessionId) body.sessionId = sessionId;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify(body));
    });
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitHttp(url, tries = 100) {
  for (let i = 0; i < tries; i++) {
    try {
      const r = await fetch(url);
      if (r.ok) return await r.json();
    } catch (_) {}
    await sleep(150);
  }
  throw new Error("chrome CDP 没起来");
}

const all = JSON.parse(await readFile(path.join(ROOT, "tools/preview/scenarios.json"), "utf8")).scenarios;
const scenarios = process.env.ONLY ? all.filter((s) => s.name.includes(process.env.ONLY)) : all;

const chrome = spawn("google-chrome", [
  "--headless=new", "--remote-debugging-port=" + PORT, "--user-data-dir=" + PROFILE,
  "--no-first-run", "--no-default-browser-check", "--disable-gpu", "--hide-scrollbars",
  "--force-device-scale-factor=1", "--allow-file-access-from-files", "--window-size=1440,900",
  "about:blank"
], { stdio: "ignore", detached: false });

let exitCode = 0;
try {
  const version = await waitHttp("http://127.0.0.1:" + PORT + "/json/version");
  const ws = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
  const cdp = new CDP(ws);
  const { targetId } = await cdp.send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await cdp.send("Target.attachToTarget", { targetId, flatten: true });
  const S = (m, p) => cdp.send(m, p, sessionId);

  await S("Page.enable");
  await S("Runtime.enable");
  const stubSrc = await readFile(path.join(ROOT, "tools/preview/stub.js"), "utf8");
  let demo = "{}";
  try { demo = await readFile("/tmp/gz-demo.json", "utf8"); } catch (_) {}
  // JSON 里的 U+2028/U+2029 在 JS 源码里是换行符，直接拼进去会 SyntaxError
  const LS = String.fromCharCode(0x2028), PS = String.fromCharCode(0x2029);
  const demoJs = demo.split(LS).join(String.fromCharCode(92) + "u2028").split(PS).join(String.fromCharCode(92) + "u2029");
  await S("Page.addScriptToEvaluateOnNewDocument", { source: "window.__M3_DEMO__ = " + demoJs + ";\n" + stubSrc });
  await mkdir(OUT, { recursive: true });

  for (const sc of scenarios) {
    if (process.env.ONLY) console.log("only:", process.env.ONLY);
    await S("Emulation.setDeviceMetricsOverride", {
      width: sc.width, height: sc.height, deviceScaleFactor: 1, mobile: !!sc.mobile,
    });
    if (sc.media) {
      await S("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: sc.media }] });
    }
    await S("Page.navigate", { url: PAGE });
    await sleep(sc.settle || 1200);
    if (sc.theme) {
      await S("Runtime.evaluate", { expression: 'document.documentElement.setAttribute("data-theme","' + sc.theme + '")' });
      await sleep(150);
    }
    for (const step of sc.steps || []) {
      const [kind, arg] = step;
      if (kind === "click") {
        await S("Runtime.evaluate", { expression: 'document.querySelector(' + JSON.stringify(arg) + ').click()' });
      } else if (kind === "wait") {
        await sleep(arg);
      } else if (kind === "eval") {
        await S("Runtime.evaluate", { expression: arg });
      } else if (kind === "evalq") {
        const res = await S("Runtime.evaluate", { expression: arg, returnByValue: true });
        console.log("EVAL", JSON.stringify(res.result && res.result.value).slice(0, 300));
      } else if (kind === "media") {
        await S("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: arg }] });
        await sleep(150);
      } else if (kind === "scroll") {
        await S("Runtime.evaluate", { expression: '(document.querySelector(' + JSON.stringify(arg) + ')||{}).scrollTop=' + (step[2] || 0) });
      }
    }
    await sleep(sc.after || 500);
    const shot = await S("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
    const file = path.join(OUT, sc.name + ".png");
    await writeFile(file, Buffer.from(shot.data, "base64"));
    console.log("shot", file);
  }
  if (cdp.errors.length) {
    console.log("--- console errors ---");
    for (const e of cdp.errors.slice(0, 12)) console.log(String(e).split("\n")[0]);
  }
} catch (e) {
  console.error("FAIL", e.message);
  exitCode = 1;
} finally {
  chrome.kill("SIGKILL");
}
process.exit(exitCode);
