'use strict';

const byId = id => document.getElementById(id);
const log = byId('log');
const run = byId('run');
const progress = byId('progress');
const lines = [];
const save = byId('save');
let report;
let profileConfig = null;
let lastFingerprintAudit = null;
let lastGeoState = { permission: 'unknown', expected: null, actual: null, match: null, message: null };
let lastWebRtcState = { mode: null, api: false, stunChecked: false, rawIps: [], candidates: [] };
let lastMediaState = {
  virtualMedia: false,
  devices: { videoinput: 0, audioinput: 0, audiooutput: 0, labels: [] },
  camera: { permission: 'unknown', status: null, settings: null, fps: null },
  microphone: { permission: 'unknown', status: null, settings: null, peakDb: null }
};
let geoWatchId = null;

function includeProfileEnabled() {
  return Boolean(byId('export-include-profile')?.checked);
}

function setExportButtonsDisabled(disabled) {
  for (const id of ['save', 'export-json', 'export-json-top', 'export-html', 'export-html-top']) {
    const el = byId(id);
    if (el) el.disabled = disabled;
  }
}

function reportTimestamp() {
  const d = new Date();
  const pad = n => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}_${pad(d.getHours())}-${pad(d.getMinutes())}-${pad(d.getSeconds())}`;
}

function escapeHtml(value) {
  return String(value ?? '—')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function buildFullReport(includeProfile) {
  const basicChecks = report?.checks || [];
  const leakChecks = lastFingerprintAudit?.checks || [];
  const leakIssues = leakChecks.filter(c => c.level !== 'ok').length;
  const leakBad = leakChecks.some(c => c.level === 'bad');
  const emu = profileConfig?.emulation || {};
  const data = {
    schemaVersion: 2,
    generatedAt: new Date().toISOString(),
    started: report?.started || null,
    elapsedMs: report?.elapsedMs ?? null,
    timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    ...(includeProfile && profileConfig?.profile ? { profile: profileConfig.profile } : {}),
    summary: {
      basicPassed: basicChecks.filter(c => c.ok).length,
      basicTotal: basicChecks.length,
      leakIssues,
      leakStatus: leakBad ? 'leak' : leakIssues ? 'warn' : 'ok'
    },
    leakChecks,
    fingerprint: lastFingerprintAudit ? {
      checkedAt: lastFingerprintAudit.checkedAt,
      navigator: lastFingerprintAudit.navigator,
      screen: lastFingerprintAudit.screen,
      timezone: lastFingerprintAudit.timezone,
      canvas: lastFingerprintAudit.canvas,
      audio: lastFingerprintAudit.audio,
      webgl: lastFingerprintAudit.webgl
    } : null,
    webrtc: lastWebRtcState,
    geolocation: lastGeoState,
    media: lastMediaState,
    emulation: {
      targetBrowser: emu.targetBrowser || null,
      cpuArchitecture: emu.cpuArchitecture || null,
      cpuCores: emu.cpuCores ?? null,
      ramGb: emu.ramGb ?? null,
      gpuRenderer: emu.gpuRenderer || null,
      deviceName: emu.deviceName || null,
      timezone: emu.timezone || null,
      webrtcMode: emu.webrtcMode || null,
      canvasNoise: Boolean(emu.canvasNoise),
      audioNoise: Boolean(emu.audioNoise),
      disableWebgpu: Boolean(emu.disableWebgpu)
    },
    pageState: {
      language: byId('page-language')?.textContent || navigator.language,
      dnt: byId('page-dnt')?.textContent || null,
      zoom: byId('page-zoom')?.textContent || null,
      cookies: byId('page-cookies')?.textContent || null,
      online: byId('page-online')?.textContent || null
    },
    basicChecks,
    log: [...lines]
  };
  return data;
}

function buildHtmlReport(data) {
  const pill = (level, text) => {
    const cls = level === 'ok' ? 'ok' : level === 'bad' || level === 'leak' ? 'bad' : 'warn';
    return `<span class="pill ${cls}">${escapeHtml(text)}</span>`;
  };
  const kvRows = entries => entries
    .map(([k, v]) => `<tr><th>${escapeHtml(k)}</th><td>${escapeHtml(v)}</td></tr>`)
    .join('');
  const fp = data.fingerprint || {};
  const nav = fp.navigator || {};
  const scr = fp.screen || {};
  const gl = fp.webgl || {};
  const geo = data.geolocation || {};
  const rtc = data.webrtc || {};
  const media = data.media || {};
  const emu = data.emulation || {};
  const page = data.pageState || {};
  const overallText = data.summary.leakStatus === 'ok'
    ? 'Защита активна · утечек не обнаружено'
    : `Обнаружены расхождения: ${data.summary.leakIssues}`;
  const leakHtml = (data.leakChecks || []).map(c =>
    `<tr><td><strong>${escapeHtml(c.name)}</strong></td><td>${pill(c.level, c.status)}</td><td>${escapeHtml(c.detail)}</td></tr>`
  ).join('') || '<tr><td colspan="3">Аудит ещё не выполнялся</td></tr>';
  const basicHtml = (data.basicChecks || []).map(c =>
    `<tr><td><strong>${escapeHtml(c.label)}</strong></td><td>${pill(c.ok ? 'ok' : 'bad', c.ok ? 'Пройдено' : 'Ошибка')}</td><td>${escapeHtml(c.reason || 'OK')}</td></tr>`
  ).join('') || '<tr><td colspan="3">Нет данных</td></tr>';
  const rtcList = (rtc.candidates || []).length
    ? `<ul>${rtc.candidates.map(c => `<li>${escapeHtml(c)}</li>`).join('')}</ul>`
    : '<p class="muted">Кандидаты отсутствуют (чисто)</p>';
  const logText = escapeHtml((data.log || []).join('\n') || 'Журнал пуст');
  const title = data.profile ? `${escapeHtml(data.profile)} · Отчёт диагностики Hutr` : 'Отчёт диагностики Hutr';
  return `<!doctype html>
<html lang="ru">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>${title}</title>
<style>
:root{--bg:#070b11;--panel:#0c141e;--line:#1f333f;--ink:#dae3ef;--muted:#8ea3b8;--accent:#3cc7d0;--ok:#5ee3b3;--warn:#f5c06b;--bad:#ff7c93}
*{box-sizing:border-box}
body{margin:0;padding:28px 18px 48px;background:var(--bg);color:var(--ink);font:14px/1.55 "Segoe UI",system-ui,sans-serif}
.wrap{max-width:1040px;margin:0 auto;display:grid;gap:16px}
header{display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:12px;padding:18px 22px;background:var(--panel);border:1px solid var(--line);border-radius:12px}
h1{margin:0;font-size:22px;letter-spacing:-.02em}
h2{margin:0 0 12px;font-size:16px;color:var(--accent)}
.muted{color:var(--muted);font-size:12.5px;margin:4px 0 0}
section{background:var(--panel);border:1px solid var(--line);border-radius:12px;padding:18px 22px;overflow-x:auto}
table{width:100%;border-collapse:collapse}
th,td{text-align:left;padding:8px 10px;border-bottom:1px solid var(--line);vertical-align:top;overflow-wrap:anywhere}
tr:last-child th,tr:last-child td{border-bottom:0}
th{width:230px;color:var(--muted);font-weight:550;font-size:13px}
.pill{display:inline-block;padding:2px 9px;border-radius:999px;font-size:12px;font-weight:600;border:1px solid var(--line)}
.pill.ok{color:var(--ok);border-color:#5ee3b366}
.pill.warn{color:var(--warn);border-color:#f5c06b66}
.pill.bad{color:var(--bad);border-color:#ff7c9366}
pre{margin:0;padding:12px;background:#05080d;border:1px solid var(--line);border-radius:8px;color:var(--muted);font:12px/1.6 Consolas,monospace;white-space:pre-wrap;overflow-wrap:anywhere}
ul{margin:8px 0 0;padding-left:18px;font:12px/1.55 Consolas,monospace;color:var(--muted)}
</style>
</head>
<body>
<div class="wrap">
<header>
  <div>
    <h1>${title}</h1>
    <p class="muted">Создан: ${escapeHtml(data.generatedAt)} · Часовой пояс: ${escapeHtml(data.timeZone)} · Проверки: ${data.summary.basicPassed}/${data.summary.basicTotal} · Время: ${escapeHtml(data.elapsedMs)} мс</p>
  </div>
  ${pill(data.summary.leakStatus, overallText)}
</header>
<section>
  <h2>Сводка утечек</h2>
  <table><tbody>${leakHtml}</tbody></table>
</section>
<section>
  <h2>Отпечатки (Canvas · Audio · WebGL · Navigator)</h2>
  <table><tbody>${kvRows([
    ['Canvas SHA-256', fp.canvas?.sha256],
    ['Canvas шум', fp.canvas?.noise ? 'ВКЛ' : 'ВЫКЛ'],
    ['Audio SHA-256', fp.audio?.sha256],
    ['Audio сумма', fp.audio?.sum],
    ['Audio шум', fp.audio?.noise ? 'ВКЛ' : 'ВЫКЛ'],
    ['WebGL Vendor', gl.vendor],
    ['WebGL Renderer', gl.renderer],
    ['WebGL Version', gl.version],
    ['WebGL Limits', gl.limits],
    ['WebGL SHA-256', gl.hash],
    ['WebGPU', gl.webgpu],
    ['User-Agent', nav.userAgent],
    ['Platform / Vendor', `${nav.platform || '—'} · ${nav.vendor || '—'}`],
    ['WebDriver', String(nav.webdriver)],
    ['Client Hints', nav.userAgentData],
    ['Экран / Viewport / DPR', `${scr.width || '—'}×${scr.height || '—'} / ${(scr.viewport || []).join('×')} / DPR ${scr.dpr ?? '—'}`],
    ['CPU / RAM / Touch', `${nav.hardwareConcurrency ?? '—'} ядер / ${nav.deviceMemory ?? '—'} ГБ / Touch ${nav.maxTouchPoints ?? 0}`],
    ['Timezone', `${fp.timezone?.tz || '—'} (${fp.timezone?.offset || '—'})`],
    ['Языки', `${nav.language || '—'} · ${(nav.languages || []).join(', ')}`]
  ])}</tbody></table>
</section>
<section>
  <h2>WebRTC и сеть</h2>
  <table><tbody>${kvRows([
    ['Режим профиля', rtc.mode],
    ['RTCPeerConnection', rtc.api ? 'Доступен' : 'Отключён'],
    ['Проверка STUN', rtc.stunChecked ? 'Выполнялась' : 'Только локально'],
    ['Утечка IP', (rtc.rawIps || []).length ? rtc.rawIps.join(', ') : 'Нет (чисто)']
  ])}</tbody></table>
  ${rtcList}
</section>
<section>
  <h2>Геолокация</h2>
  <table><tbody>${kvRows([
    ['Разрешение', geo.permission],
    ['Ожидаемые (профиль)', Array.isArray(geo.expected) ? geo.expected.join(', ') : 'Не заданы (системные)'],
    ['Фактические', geo.actual ? `${geo.actual.latitude}, ${geo.actual.longitude} (±${geo.actual.accuracy} м)` : 'Не запрашивались'],
    ['Совпадение', geo.match],
    ['Сообщение', geo.message]
  ])}</tbody></table>
</section>
<section>
  <h2>Медиаустройства</h2>
  <table><tbody>${kvRows([
    ['Виртуальные медиа', media.virtualMedia ? 'ВКЛ' : 'ВЫКЛ'],
    ['Количество устройств', `Камер: ${media.devices?.videoinput ?? 0} · Микрофонов: ${media.devices?.audioinput ?? 0} · Выходов: ${media.devices?.audiooutput ?? 0}`],
    ['Имена устройств', (media.devices?.labels || []).join(', ') || 'Скрыты или отсутствуют'],
    ['Камера', `${media.camera?.permission || 'unknown'} · ${media.camera?.status || 'не проверялась'}${media.camera?.fps ? ' · ' + media.camera.fps : ''}`],
    ['Микрофон', `${media.microphone?.permission || 'unknown'} · ${media.microphone?.status || 'не проверялся'}${media.microphone?.peakDb ? ' · пик ' + media.microphone.peakDb : ''}`]
  ])}</tbody></table>
</section>
<section>
  <h2>Эмуляция профиля и состояние вкладки</h2>
  <table><tbody>${kvRows([
    ['Целевой браузер', emu.targetBrowser],
    ['CPU / Ядра / RAM', `${emu.cpuArchitecture || '—'} / ${emu.cpuCores ?? '—'} / ${emu.ramGb ?? '—'} ГБ`],
    ['GPU', emu.gpuRenderer],
    ['Устройство', emu.deviceName],
    ['Язык / DNT / Масштаб', `${page.language || '—'} / ${page.dnt || '—'} / ${page.zoom || '—'}`],
    ['Cookie / Сеть', `${page.cookies || '—'} / ${page.online || '—'}`]
  ])}</tbody></table>
</section>
<section>
  <h2>Базовые проверки вкладки</h2>
  <table><tbody>${basicHtml}</tbody></table>
</section>
<section>
  <h2>Журнал</h2>
  <pre>${logText}</pre>
</section>
</div>
</body>
</html>`;
}

function downloadFile(filename, content, mime) {
  const link = document.createElement('a');
  link.href = URL.createObjectURL(new Blob([content], { type: mime }));
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

function showExportStatus(text) {
  const el = byId('copy-status');
  if (!el) return;
  el.textContent = text;
  setTimeout(() => { if (el.textContent === text) el.textContent = ''; }, 2600);
}

async function ensureAuditReady() {
  if (!lastFingerprintAudit) await runLeakAudit(false);
}

async function exportJsonReport() {
  await ensureAuditReady();
  const payload = buildFullReport(includeProfileEnabled());
  const filename = `hutr-diagnostics-${reportTimestamp()}.json`;
  downloadFile(filename, JSON.stringify(payload, null, 2), 'application/json;charset=utf-8');
  note('Экспорт отчёта JSON · ' + filename);
  showExportStatus('Сохранён ' + filename);
}

async function exportHtmlReport() {
  await ensureAuditReady();
  const payload = buildFullReport(includeProfileEnabled());
  const filename = `hutr-diagnostics-${reportTimestamp()}.html`;
  downloadFile(filename, buildHtmlReport(payload), 'text/html;charset=utf-8');
  note('Экспорт отчёта HTML · ' + filename);
  showExportStatus('Сохранён ' + filename);
}

async function sha256Hex(input) {
  const bytes = typeof input === 'string' ? new TextEncoder().encode(input) : input;
  if (!crypto?.subtle?.digest) return 'недоступен';
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(digest)).map(b => b.toString(16).padStart(2, '0')).join('');
}

function setBadge(el, level, text) {
  if (!el) return;
  el.className = 'leak-badge ' + (level === 'ok' ? 'leak-ok' : level === 'bad' ? 'leak-bad' : level === 'warn' ? 'leak-warn' : '');
  el.textContent = text;
}

function drawCanvasFingerprint() {
  const canvas = byId('fp-canvas');
  if (!canvas) return '';
  const ctx = canvas.getContext('2d');
  if (!ctx) return '';
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  const grad = ctx.createLinearGradient(0, 0, canvas.width, canvas.height);
  grad.addColorStop(0, '#14141c');
  grad.addColorStop(0.5, '#3b3b54');
  grad.addColorStop(1, '#09090d');
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = 'rgba(220, 220, 240, 0.25)';
  ctx.beginPath();
  ctx.arc(46, 32, 22, 0, Math.PI * 2);
  ctx.fill();
  ctx.fillStyle = '#f2f2f7';
  ctx.font = '600 15px Arial, sans-serif';
  ctx.fillText('Hutr · FP 0123456789', 14, 28);
  ctx.fillStyle = '#9ee6c0';
  ctx.font = '13px monospace';
  ctx.fillText('ΔΩ Привет 日本語 🔒', 14, 50);
  try {
    return canvas.toDataURL('image/png');
  } catch {
    return '';
  }
}

async function computeAudioFingerprint() {
  const AudioCtx = window.OfflineAudioContext || window.webkitOfflineAudioContext;
  if (!AudioCtx) return { sum: null, hash: 'недоступен' };
  try {
    const ctx = new AudioCtx(1, 4410, 44100);
    const osc = ctx.createOscillator();
    osc.type = 'triangle';
    osc.frequency.value = 10000;
    const comp = ctx.createDynamicsCompressor();
    comp.threshold.value = -50;
    comp.knee.value = 40;
    comp.ratio.value = 12;
    comp.attack.value = 0;
    comp.release.value = 0.25;
    osc.connect(comp);
    comp.connect(ctx.destination);
    osc.start(0);
    const buffer = await ctx.startRendering();
    const samples = buffer.getChannelData(0);
    let sum = 0;
    for (let i = 0; i < samples.length; i++) sum += Math.abs(samples[i]);
    const raw = Array.from(samples.slice(0, 512)).map(v => v.toFixed(6)).join(',');
    return { sum: sum.toFixed(6), hash: await sha256Hex(raw) };
  } catch {
    return { sum: null, hash: 'ошибка' };
  }
}

async function probeWebGL() {
  const result = {
    vendor: '—',
    renderer: '—',
    version: '—',
    limits: '—',
    hash: '—',
    webgpu: navigator.gpu ? 'доступен' : 'отключён'
  };
  try {
    const canvas = document.createElement('canvas');
    const gl = canvas.getContext('webgl') || canvas.getContext('experimental-webgl');
    if (!gl) {
      result.version = 'WebGL отключён';
      result.hash = 'disabled';
      return result;
    }
    const ext = gl.getExtension('WEBGL_debug_renderer_info');
    result.vendor = ext ? gl.getParameter(ext.UNMASKED_VENDOR_WEBGL) : gl.getParameter(gl.VENDOR);
    result.renderer = ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
    result.version = gl.getParameter(gl.VERSION) + ' / ' + gl.getParameter(gl.SHADING_LANGUAGE_VERSION);
    const maxTex = gl.getParameter(gl.MAX_TEXTURE_SIZE);
    const exts = gl.getSupportedExtensions() || [];
    result.limits = maxTex + ' px / ' + exts.length + ' ext';
    result.hash = await sha256Hex([result.vendor, result.renderer, result.version, maxTex, exts.join(',')].join('|'));
  } catch {
    result.version = 'ошибка WebGL';
  }
  return result;
}

async function gatherWebRtc(useStun) {
  const stateEl = byId('webrtc-state');
  const apiEl = byId('webrtc-api');
  const leakEl = byId('webrtc-leak');
  const listEl = byId('webrtc-candidates');
  const modeEl = byId('webrtc-mode');
  const mode = profileConfig?.emulation?.webrtcMode || 'не задан';
  if (modeEl) modeEl.textContent = mode;
  if (!window.RTCPeerConnection) {
    if (apiEl) apiEl.textContent = 'Отключён';
    if (leakEl) leakEl.textContent = 'Нет';
    if (listEl) listEl.replaceChildren();
    if (stateEl) stateEl.textContent = 'WebRTC API отключён в этой вкладке.';
    lastWebRtcState = { mode, api: false, stunChecked: Boolean(useStun), rawIps: [], candidates: [] };
    return { candidates: [], rawIps: [], api: false };
  }
  if (apiEl) apiEl.textContent = 'Доступен';
  if (stateEl) stateEl.textContent = useStun ? 'Опрос STUN…' : 'Сбор локальных ICE-кандидатов…';
  const candidates = [];
  const rawIps = [];
  await new Promise(resolve => {
    let pc;
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      try { pc?.close(); } catch {}
      resolve();
    };
    const timer = setTimeout(finish, useStun ? 3500 : 1200);
    try {
      pc = new RTCPeerConnection({ iceServers: useStun ? [{ urls: 'stun:stun.cloudflare.com:3478' }] : [] });
      pc.createDataChannel('hutr');
      pc.onicecandidate = ev => {
        if (!ev.candidate) {
          clearTimeout(timer);
          finish();
          return;
        }
        const cand = ev.candidate.candidate;
        if (!candidates.includes(cand)) candidates.push(cand);
        const matches = cand.match(/\b(\d{1,3}(?:\.\d{1,3}){3})\b/g) || [];
        for (const ip of matches) {
          if (ip !== '0.0.0.0' && !rawIps.includes(ip)) rawIps.push(ip);
        }
      };
      pc.createOffer().then(o => pc.setLocalDescription(o)).catch(() => { clearTimeout(timer); finish(); });
    } catch {
      clearTimeout(timer);
      finish();
    }
  });
  if (listEl) {
    listEl.replaceChildren();
    for (const c of candidates) {
      const item = document.createElement('li');
      item.textContent = c;
      listEl.append(item);
    }
  }
  const hasLeak = rawIps.length > 0;
  if (leakEl) leakEl.textContent = hasLeak ? rawIps.join(', ') : 'Нет (чисто)';
  if (stateEl) {
    stateEl.textContent = hasLeak
      ? 'Обнаружены IP-кандидаты: ' + rawIps.join(', ')
      : candidates.length
        ? 'Найдены только скрытые/mDNS-кандидаты (' + candidates.length + ').'
        : 'Кандидаты WebRTC не выданы.';
  }
  lastWebRtcState = { mode, api: true, stunChecked: Boolean(useStun), rawIps: [...rawIps], candidates: [...candidates] };
  return { candidates, rawIps, api: true };
}

async function refreshMediaInventory() {
  const el = byId('media-devices-summary');
  const badge = byId('virtual-media-badge');
  const virtualOn = Boolean(profileConfig?.virtualMedia);
  lastMediaState.virtualMedia = virtualOn;
  setBadge(badge, virtualOn ? 'ok' : 'neutral', virtualOn ? 'Виртуальные медиа: ВКЛ' : 'Виртуальные медиа: ВЫКЛ');
  if (!navigator.mediaDevices?.enumerateDevices) {
    if (el) el.textContent = 'enumerateDevices недоступен в этом контексте.';
    return;
  }
  try {
    const devs = await navigator.mediaDevices.enumerateDevices();
    const v = devs.filter(d => d.kind === 'videoinput');
    const a = devs.filter(d => d.kind === 'audioinput');
    const o = devs.filter(d => d.kind === 'audiooutput');
    const names = [...v, ...a].map(d => d.label).filter(Boolean);
    lastMediaState.devices = { videoinput: v.length, audioinput: a.length, audiooutput: o.length, labels: names };
    const labelPart = names.length ? ' · Имена: ' + names.join(', ') : ' · Имена скрыты до разрешения';
    if (el) el.textContent = `Камер: ${v.length} · Микрофонов: ${a.length} · Выходов аудио: ${o.length}${labelPart}`;
  } catch {
    if (el) el.textContent = 'Не удалось перечислить устройства.';
  }
}

function updateGeoExpected() {
  const coords = profileConfig?.emulation?.coordinates;
  lastGeoState.expected = Array.isArray(coords) && coords.length === 2 ? [...coords] : null;
  const el = byId('geo-expected');
  if (el) el.textContent = Array.isArray(coords) && coords.length === 2 ? `${coords[0]}, ${coords[1]}` : 'Не заданы (системные)';
}

async function watchGeoPermission() {
  const permEl = byId('geo-permission');
  if (!permEl) return;
  try {
    const p = await navigator.permissions.query({ name: 'geolocation' });
    const render = () => {
      lastGeoState.permission = p.state;
      permEl.dataset.state = p.state;
      permEl.textContent = ({
        granted: 'Chromium · доступ разрешён',
        denied: 'Chromium · доступ заблокирован',
        prompt: 'Chromium · требуется разрешение'
      })[p.state] || p.state;
      if (p.state === 'denied') setBadge(byId('geo-match'), 'ok', 'Заблокировано');
    };
    p.onchange = render;
    render();
  } catch {
    permEl.textContent = 'Статус разрешения неизвестен';
  }
}

function showGeoPosition(pos) {
  const { latitude, longitude, accuracy, altitude, speed } = pos.coords;
  byId('geo-lat').textContent = latitude.toFixed(6);
  byId('geo-lon').textContent = longitude.toFixed(6);
  byId('geo-acc').textContent = Math.round(accuracy) + ' м';
  byId('geo-extra').textContent = (altitude != null ? Math.round(altitude) + ' м' : '—') + ' / ' + (speed != null ? speed.toFixed(1) + ' м/с' : '—');
  lastGeoState.actual = {
    latitude: Number(latitude.toFixed(6)),
    longitude: Number(longitude.toFixed(6)),
    accuracy: Math.round(accuracy),
    altitude: altitude != null ? Math.round(altitude) : null,
    speed: speed != null ? Number(speed.toFixed(1)) : null
  };
  const expected = profileConfig?.emulation?.coordinates;
  if (Array.isArray(expected) && expected.length === 2) {
    const dLat = Math.abs(latitude - expected[0]);
    const dLon = Math.abs(longitude - expected[1]);
    if (dLat < 0.01 && dLon < 0.01) {
      lastGeoState.match = 'match';
      lastGeoState.message = 'Координаты совпадают с настройками профиля.';
      setBadge(byId('geo-match'), 'ok', 'Совпадает с подменой');
      byId('geo-state').textContent = lastGeoState.message;
    } else {
      lastGeoState.match = 'mismatch';
      lastGeoState.message = 'Полученные координаты отличаются от заданных в профиле!';
      setBadge(byId('geo-match'), 'bad', 'Расхождение');
      byId('geo-state').textContent = lastGeoState.message;
    }
  } else {
    lastGeoState.match = 'system';
    lastGeoState.message = 'Получены системные/текущие координаты.';
    setBadge(byId('geo-match'), 'warn', 'Без подмены');
    byId('geo-state').textContent = lastGeoState.message;
  }
}

function showGeoError(err) {
  if (err.code === 1) {
    lastGeoState.match = 'denied';
    lastGeoState.message = 'Геолокация заблокирована разрешением или политикой профиля.';
    setBadge(byId('geo-match'), 'ok', 'Доступ запрещён');
    byId('geo-state').textContent = lastGeoState.message;
  } else if (err.code === 2) {
    lastGeoState.match = 'unavailable';
    lastGeoState.message = 'Позиция недоступна.';
    setBadge(byId('geo-match'), 'warn', 'Недоступна');
    byId('geo-state').textContent = lastGeoState.message;
  } else {
    lastGeoState.match = 'timeout';
    lastGeoState.message = 'Запрос геолокации превысил тайм-аут.';
    setBadge(byId('geo-match'), 'warn', 'Тайм-аут');
    byId('geo-state').textContent = lastGeoState.message;
  }
}

async function runLeakAudit(useStun = false) {
  const emu = profileConfig?.emulation || {};
  const targetBrowser = emu.targetBrowser || '';
  const dataUrl = drawCanvasFingerprint();
  const canvasHash = dataUrl ? await sha256Hex(dataUrl) : 'недоступен';
  byId('fp-canvas-hash').textContent = 'SHA-256: ' + canvasHash;
  setBadge(byId('fp-canvas-noise'), emu.canvasNoise ? 'ok' : 'neutral', emu.canvasNoise ? 'Шум ВКЛ' : 'Оригинал');

  const audio = await computeAudioFingerprint();
  byId('fp-audio-sum').textContent = 'Сумма: ' + (audio.sum ?? '—');
  byId('fp-audio-hash').textContent = 'SHA-256: ' + audio.hash;
  setBadge(byId('fp-audio-noise'), emu.audioNoise ? 'ok' : 'neutral', emu.audioNoise ? 'Шум ВКЛ' : 'Оригинал');

  const gl = await probeWebGL();
  byId('fp-webgl-vendor').textContent = gl.vendor;
  byId('fp-webgl-renderer').textContent = gl.renderer;
  byId('fp-webgl-version').textContent = gl.version;
  byId('fp-webgl-limits').textContent = gl.limits;
  byId('fp-webgl-hash').textContent = 'SHA-256: ' + gl.hash;
  const gpuOk = !emu.disableWebgpu || !navigator.gpu;
  setBadge(byId('fp-webgpu'), gpuOk ? 'ok' : 'bad', 'WebGPU: ' + gl.webgpu);

  const uad = navigator.userAgentData;
  let uachText = 'undefined';
  if (uad) {
    try {
      const hi = await uad.getHighEntropyValues(['architecture', 'bitness', 'platformVersion']);
      uachText = `${(uad.brands || []).map(b => b.brand + '/' + b.version).join(', ')} · ${uad.platform} ${hi.platformVersion || ''} · ${hi.architecture || ''}/${hi.bitness || ''}`;
    } catch {
      uachText = `${uad.platform || 'present'}`;
    }
  }
  const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const offsetMin = -new Date().getTimezoneOffset();
  const offsetStr = 'UTC' + (offsetMin >= 0 ? '+' : '') + (offsetMin / 60);

  byId('fp-ua').textContent = navigator.userAgent;
  byId('fp-platform').textContent = `${navigator.platform} · ${navigator.vendor || '—'}`;
  byId('fp-webdriver').textContent = String(navigator.webdriver);
  byId('fp-uach').textContent = uachText;
  byId('fp-screen').textContent = `${screen.width}×${screen.height} / ${innerWidth}×${innerHeight} / DPR ${devicePixelRatio} / ${screen.colorDepth}bit`;
  byId('fp-hw').textContent = `${navigator.hardwareConcurrency ?? '—'} ядер / ${navigator.deviceMemory ?? '—'} ГБ / Touch ${navigator.maxTouchPoints ?? 0}`;
  byId('fp-tz').textContent = `${tz} (${offsetStr})`;
  byId('fp-langs').textContent = `${navigator.language} · ${(navigator.languages || []).join(', ')}`;

  const rtc = await gatherWebRtc(useStun);
  await refreshMediaInventory();
  updateGeoExpected();

  const expectsNoUach = targetBrowser === 'safari' || targetBrowser === 'firefox';
  const uachLevel = expectsNoUach ? (uad ? 'bad' : 'ok') : 'ok';
  const uachDetail = expectsNoUach
    ? (uad ? 'Утечка: UA-CH виден для ' + targetBrowser : 'Скрыт (как в ' + targetBrowser + ')')
    : (uad ? 'Поддерживается' : 'Скрыт');

  const tzLevel = emu.timezone ? (tz === emu.timezone ? 'ok' : 'bad') : 'ok';
  const tzDetail = emu.timezone ? (tz === emu.timezone ? tz : `Ожидался ${emu.timezone}, получен ${tz}`) : `${tz} (системный)`;

  const gpuLevel = !gpuOk ? 'bad' : (emu.gpuRenderer ? (String(gl.renderer).includes(emu.gpuRenderer) ? 'ok' : 'warn') : 'ok');
  const gpuDetail = !gpuOk ? 'WebGPU доступен вопреки настройке' : gl.renderer;

  const uaMismatch = emu.userAgent && navigator.userAgent !== emu.userAgent;
  const checks = [
    {
      name: 'Automation / WebDriver',
      level: navigator.webdriver ? 'bad' : 'ok',
      status: navigator.webdriver ? 'Утечка' : 'Скрыт',
      detail: `navigator.webdriver = ${navigator.webdriver}`
    },
    {
      name: 'User-Agent & Platform',
      level: uaMismatch ? 'warn' : 'ok',
      status: uaMismatch ? 'Расхождение' : 'OK',
      detail: `${navigator.platform} · ${navigator.userAgent.slice(0, 56)}…`
    },
    {
      name: 'Client Hints (UA-CH)',
      level: uachLevel,
      status: uachLevel === 'ok' ? 'OK' : 'Утечка',
      detail: uachDetail
    },
    {
      name: 'WebRTC IP Leak',
      level: rtc.rawIps.length ? 'warn' : 'ok',
      status: rtc.rawIps.length ? 'IP найден' : 'Чисто',
      detail: rtc.rawIps.length ? rtc.rawIps.join(', ') : 'Сырые IP не раскрыты'
    },
    {
      name: 'WebGL / WebGPU',
      level: gpuLevel,
      status: gpuLevel === 'ok' ? 'OK' : gpuLevel === 'bad' ? 'Утечка' : 'Проверить',
      detail: gpuDetail
    },
    {
      name: 'Timezone & Locale',
      level: tzLevel,
      status: tzLevel === 'ok' ? 'OK' : 'Расхождение',
      detail: tzDetail
    }
  ];

  const container = byId('leak-checks');
  container.replaceChildren();
  let issues = 0;
  for (const item of checks) {
    if (item.level !== 'ok') issues++;
    const tile = document.createElement('div');
    tile.className = 'leak-tile';
    const top = document.createElement('div');
    top.className = 'leak-tile-top';
    const title = document.createElement('strong');
    title.textContent = item.name;
    const st = document.createElement('span');
    st.className = 'state ' + (item.level === 'ok' ? 'leak-ok' : item.level === 'bad' ? 'leak-bad' : 'leak-warn');
    st.textContent = item.status;
    top.append(title, st);
    const det = document.createElement('small');
    det.textContent = item.detail;
    tile.append(top, det);
    container.append(tile);
  }
  const hasBad = checks.some(c => c.level === 'bad');
  setBadge(
    byId('leak-banner'),
    hasBad ? 'bad' : issues ? 'warn' : 'ok',
    issues === 0 ? 'Защита активна · утечек не обнаружено' : `Обнаружены расхождения: ${issues}`
  );

  lastFingerprintAudit = {
    checkedAt: new Date().toISOString(),
    navigator: {
      userAgent: navigator.userAgent,
      platform: navigator.platform,
      vendor: navigator.vendor,
      webdriver: navigator.webdriver,
      userAgentData: uachText,
      language: navigator.language,
      languages: navigator.languages,
      hardwareConcurrency: navigator.hardwareConcurrency,
      deviceMemory: navigator.deviceMemory,
      maxTouchPoints: navigator.maxTouchPoints
    },
    screen: { width: screen.width, height: screen.height, viewport: [innerWidth, innerHeight], dpr: devicePixelRatio, colorDepth: screen.colorDepth },
    timezone: { tz, offset: offsetStr },
    canvas: { sha256: canvasHash, noise: Boolean(emu.canvasNoise) },
    audio: { sha256: audio.hash, sum: audio.sum, noise: Boolean(emu.audioNoise) },
    webgl: gl,
    webrtc: { mode: emu.webrtcMode || null, rawIps: rtc.rawIps, candidateCount: rtc.candidates.length },
    checks
  };
}

function requestResult(request) {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function checkDatabase() {
  const name = 'hutr-check-' + crypto.randomUUID();
  const open = indexedDB.open(name, 1);
  open.onupgradeneeded = () => open.result.createObjectStore('check');
  const db = await requestResult(open);
  try {
    const transaction = db.transaction('check', 'readwrite');
    const written = new Promise((resolve, reject) => {
      transaction.oncomplete = resolve;
      transaction.onabort = reject;
    });
    transaction.objectStore('check').put({value: 'Тест'}, 1);
    await written;
    const record = await requestResult(db.transaction('check').objectStore('check').get(1));
    if (record?.value !== 'Тест') throw new Error();
  } finally {
    db.close();
    await requestResult(indexedDB.deleteDatabase(name));
  }
  return 'Временная база прочитана и удалена';
}

async function bounded(check) {
  let timer;
  try {
    return await Promise.race([
      new Promise((_, reject) => { timer = setTimeout(() => reject(new DOMException('', 'TimeoutError')), 5000); }),
      check()
    ]);
  } finally {
    clearTimeout(timer);
  }
}

function note(text) {
  lines.push(new Date().toLocaleTimeString('ru-RU') + '   ' + text);
  if (lines.length > 100) lines.shift();
  log.textContent = lines.join('\n');
  log.scrollTop = log.scrollHeight;
}

function checkStorage(storage) {
  const key = 'hutr-check-' + crypto.randomUUID();
  try {
    storage.setItem(key, 'Тест');
    if (storage.getItem(key) !== 'Тест') throw new Error();
  } finally {
    storage.removeItem(key);
  }
  if (storage.getItem(key) !== null) throw new Error();
  return 'Временная запись прочитана и удалена';
}

async function showPageState() {
  byId('page-language').textContent = navigator.language;
  byId('page-dnt').textContent = ({'1':'Включён', '0':'Выключен'})[navigator.doNotTrack] || 'Не задан';
  byId('page-cookies').textContent = navigator.cookieEnabled ? 'Включены' : 'Выключены';
  byId('page-online').textContent = navigator.onLine ? 'В сети' : 'Не в сети';
  try {
    const tab = await chrome.tabs.getCurrent();
    const zoom = await chrome.tabs.getZoom(tab.id);
    byId('page-zoom').textContent = Math.round(zoom * 100) + ' %';
  } catch {
    byId('page-zoom').textContent = 'Недоступен';
  }
}
for (const event of ['online','offline','languagechange','focus']) window.addEventListener(event, showPageState);
chrome.tabs?.onZoomChange?.addListener(showPageState);

function showLink(policy) {
  const before = byId('link-before');
  const original = byId('original-url');
  const count = byId('link-count');
  const output = byId('clean-url');
  before.hidden = true;
  original.replaceChildren();
  count.textContent = '';
  let url;
  try {
    url = new URL(byId('sample-url').value.trim());
    if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password) throw new Error();
  } catch {
    output.textContent = 'Введите HTTP(S)-адрес без логина и пароля.';
    return;
  }
  if (!policy?.keys.length) {
    output.textContent = 'Очистка ссылок отключена в этом профиле.';
    return;
  }
  const cleaned = cleanedAddress(url.href, '', policy);
  if (cleaned === url.href) {
    output.textContent = 'Ссылка останется без изменений.';
    return;
  }
  const offset = url.href.indexOf('?');
  original.append(url.href.slice(0, offset + 1));
  let removed = 0;
  url.search.slice(1).split('&').forEach((raw, index) => {
    if (index) original.append('&');
    if (policy.keys.includes(new URLSearchParams(raw).keys().next().value)) {
      const mark = document.createElement('mark');
      mark.textContent = raw;
      original.append(mark);
      removed++;
    } else original.append(raw);
  });
  original.append(url.href.slice(offset + url.search.length));
  before.hidden = false;
  count.textContent = '→ Очищенная ссылка · удалено меток ' + removed;
  output.textContent = cleaned;
}

async function tests() {
  showPageState();
  run.disabled = true;
  setExportButtonsDisabled(true);
  report = {started: new Date().toLocaleString(), timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone, checks: []};
  const start = performance.now();
  byId('profile').textContent = 'Текущий профиль';
  byId('elapsed').textContent = '';
  byId('summary').textContent = 'Выполняются проверки…';
  byId('results').replaceChildren();
  note('Начало проверки');
  let config;
  const checks = [
    ['Профиль', 'Не удалось прочитать настройки расширения', async () => {
      const response = await fetch(chrome.runtime.getURL('profile.json'), {cache:'no-store'});
      if (!response.ok) throw new Error();
      const data = await response.json();
      if (typeof data.profile !== 'string' || !data.profile.trim()) throw new Error();
      byId('emu-cpu').textContent = data.emulation?.cpuArchitecture || '—';
      byId('emu-cores').textContent = data.emulation?.cpuCores || '—';
      byId('emu-ram').textContent = data.emulation?.ramGb || '—';
      byId('emu-gpu').textContent = data.emulation?.gpuRenderer || '—';
      byId('emu-device').textContent = data.emulation?.deviceName || '—';
      profileConfig = data;
      return data;
    }, data => {
      config = data;
      document.title = data.profile + ' · Диагностика';
      const checkLink = () => showLink(data.links);
      byId('sample-url').oninput = checkLink;
      byId('test-link').onclick = checkLink;
      checkLink();
      byId('profile').textContent = data.profile;
      return 'Настройки расширения загружены';
    }],
    ['Поисковик', 'Проверьте поисковик и шаблон поиска в профиле', () => {
      if (!config || typeof config.provider !== 'string' || !config.provider.trim()) throw new Error();
      const provider = chrome.runtime.getManifest().chrome_settings_overrides?.search_provider;
      if (config.template) {
        if (provider?.name !== config.provider || provider.search_url !== config.template || !provider.is_default) throw new Error();
        const sample = 'Тест + 1';
        const url = new URL(config.template.replace('{searchTerms}', encodeURIComponent(sample)));
        if (!['http:', 'https:'].includes(url.protocol) || !url.href.includes(encodeURIComponent(sample))) throw new Error();
      } else if (provider || config.provider !== 'Chromium' || typeof chrome.search?.query !== 'function') throw new Error();
      return config.provider + ' · без отправки запроса';
    }],
    ['Хранилище вкладки', 'Не удалось записать или прочитать данные вкладки', () => checkStorage(sessionStorage)],
    ['Локальное хранилище', 'Не удалось записать или прочитать локальные данные', () => checkStorage(localStorage)],
    ['IndexedDB', 'Не удалось создать, прочитать или удалить тестовую базу', checkDatabase],
    ['Кодировка текста', 'Текст изменился после перекодировки', () => {
      const sample = 'Тест UTF-8 ✓';
      if (new TextDecoder().decode(new TextEncoder().encode(sample)) !== sample) throw new Error();
      return 'Кириллица и специальные символы сохранены';
    }],
    ['Обмен данными', 'Не удалось скопировать структуру данных', () => {
      const original = {items: ['Hutr']};
      const copy = structuredClone(original);
      copy.items.push('Проверка');
      if (original.items.length !== 1 || copy.items[0] !== 'Hutr') throw new Error();
      return 'Копирование структурированных данных работает';
    }]
  ];
  let passed = 0;
  progress.max = checks.length;
  progress.value = 0;
  for (const [label, failure, check, format] of checks) {
    const row = document.createElement('li');
    const info = document.createElement('div');
    const title = document.createElement('strong');
    const detail = document.createElement('span');
    const status = document.createElement('span');
    title.textContent = label;
    detail.className = 'detail';
    info.append(title, detail);
    row.append(info, status);
    byId('results').append(row);
    try {
      const result = await bounded(check);
      detail.textContent = format ? format(result) : result;
      status.className = 'status pass';
      status.textContent = 'Пройдено';
      passed++;
    } catch (error) {
      status.className = 'status fail';
      status.textContent = 'Ошибка';
      detail.textContent = error?.name === 'TimeoutError' ? 'Проверка заняла больше 5 секунд' : failure;
    }
    const ok = status.classList.contains('pass');
    report.checks.push({label, ok, ...(!ok && {reason: detail.textContent})});
    note(label + ' · ' + (ok ? status.textContent : detail.textContent));
    progress.value++;
  }
  byId('summary').textContent = 'Пройдено ' + passed + ' из ' + checks.length;
  report.elapsedMs = Math.ceil(performance.now() - start);
  byId('elapsed').textContent = report.elapsedMs + ' мс';
  note(byId('summary').textContent);
  await runLeakAudit(false);
  run.disabled = false;
  setExportButtonsDisabled(false);
}

save.onclick = () => { exportJsonReport(); };
byId('export-json').onclick = () => { exportJsonReport(); };
byId('export-json-top').onclick = () => { exportJsonReport(); };
byId('export-html').onclick = () => { exportHtmlReport(); };
byId('export-html-top').onclick = () => { exportHtmlReport(); };

byId('clear').onclick = () => {
  lines.length = 0;
  log.textContent = '';
};
run.onclick = () => {
  if (!run.disabled) tests();
};
byId('refresh-leaks').onclick = () => runLeakAudit(false);
byId('check-stun').onclick = () => runLeakAudit(true);
byId('copy-fingerprint').onclick = async () => {
  await ensureAuditReady();
  try {
    await navigator.clipboard.writeText(JSON.stringify(buildFullReport(includeProfileEnabled()), null, 2));
    showExportStatus('Скопировано в буфер');
  } catch {
    showExportStatus('Не удалось скопировать');
  }
};
byId('check-geo').onclick = () => {
  if (!navigator.geolocation) {
    setBadge(byId('geo-match'), 'warn', 'Недоступно');
    byId('geo-state').textContent = 'Geolocation API недоступен.';
    return;
  }
  byId('geo-state').textContent = 'Запрос координат…';
  navigator.geolocation.getCurrentPosition(showGeoPosition, showGeoError, {
    enableHighAccuracy: true,
    timeout: 7000,
    maximumAge: 0
  });
};
byId('watch-geo').onclick = () => {
  const btn = byId('watch-geo');
  if (geoWatchId !== null) {
    navigator.geolocation?.clearWatch(geoWatchId);
    geoWatchId = null;
    btn.setAttribute('aria-pressed', 'false');
    btn.textContent = 'Следить';
    return;
  }
  if (!navigator.geolocation) return;
  geoWatchId = navigator.geolocation.watchPosition(showGeoPosition, showGeoError, {
    enableHighAccuracy: true,
    timeout: 7000,
    maximumAge: 0
  });
  btn.setAttribute('aria-pressed', 'true');
  btn.textContent = 'Стоп';
};
watchGeoPermission();
tests();

function watchFrames(preview) {
  const rate = byId('video-rate');
  let start, count, last, callback;
  const reset = () => {
    start = performance.now();
    count = last = 0;
    rate.classList.remove('warning');
    rate.textContent = document.hidden ? 'Вкладка скрыта' : 'Ждём кадр…';
  };
  reset();
  document.addEventListener('visibilitychange', reset);
  const frame = (_, data) => {
    if (!document.hidden) {
      count += last ? data.presentedFrames - last : 1;
      last = data.presentedFrames;
    }
    callback = preview.requestVideoFrameCallback(frame);
  };
  callback = preview.requestVideoFrameCallback(frame);
  const timer = setInterval(() => {
    if (document.hidden) return;
    const now = performance.now();
    const elapsed = now - start;
    if (elapsed < 1000 || (!count && elapsed < 2500)) return;
    rate.classList.toggle('warning', !count);
    rate.textContent = count ? (1000 * count / elapsed).toLocaleString('ru-RU', {maximumFractionDigits:1}) + ' кадр/с' : 'Нет новых кадров';
    lastMediaState.camera.fps = rate.textContent;
    start = now;
    count = 0;
  }, 250);
  return () => {
    document.removeEventListener('visibilitychange', reset);
    preview.cancelVideoFrameCallback(callback);
    clearInterval(timer);
  };
}

function watchSound(analyser) {
  const meter = byId('level');
  const peak = byId('audio-peak');
  const hint = byId('audio-hint');
  const samples = new Float32Array(analyser.fftSize);
  const graph = byId('peaks');
  const listen = byId('listen');
  const monitor = analyser.context.createGain();
  monitor.gain.value = 0.2;
  function setListening(enabled) {
    analyser.disconnect();
    monitor.disconnect();
    if (enabled) analyser.connect(monitor).connect(analyser.context.destination);
    listen.setAttribute('aria-pressed', String(enabled));
    listen.textContent = enabled ? 'Выключить звук' : 'Прослушать';
  }
  listen.onclick = () => setListening(listen.getAttribute('aria-pressed') !== 'true');
  const muteHidden = () => { if (document.hidden) setListening(false); };
  document.addEventListener('visibilitychange', muteHidden);
  const ctx = graph.getContext('2d');
  const colors = getComputedStyle(document.body);
  const levels = [];
  function draw(now, db) {
    levels.push({now, db});
    while (levels[0].now <= now - 10000) levels.shift();
    ctx.clearRect(0, 0, graph.width, graph.height);
    ctx.fillStyle = colors.getPropertyValue('--line');
    for (let i = 1; i < 4; i++) ctx.fillRect(0, graph.height * i / 4, graph.width, 1);
    for (const point of levels) {
      const height = Math.max(2, graph.height * (1 + point.db / 60));
      ctx.fillStyle = colors.getPropertyValue(point.db >= -1 ? '--fail' : '--accent');
      ctx.fillRect(graph.width * (1 - (now - point.now) / 10000) - 8, graph.height - height, 8, height);
    }
  }
  let frame, highest = 0, last = performance.now(), heard = last, hot = 0;
  hint.textContent = 'Произнесите несколько слов.';
  peak.textContent = 'Ждём звук…';
  peak.classList.remove('warning');
  const sample = now => {
    analyser.getFloatTimeDomainData(samples);
    for (const value of samples) highest = Math.max(highest, Math.abs(value));
    if (now - last >= 150) {
      const db = 20 * Math.log10(highest);
      if (db > -60) heard = now;
      if (db >= -1) hot = now + 1200;
      meter.value = Math.max(-60, Math.min(0, db));
      draw(now, meter.value);
      meter.classList.toggle('hot', now < hot);
      peak.classList.toggle('warning', now < hot || now - heard > 2000);
      peak.textContent = (db > -60 ? Math.round(db) : '≤ −60') + ' дБFS';
      lastMediaState.microphone.peakDb = peak.textContent;
      hint.textContent = now < hot ? 'Сигнал у предела. Уменьшите усиление микрофона.' :
        now - heard > 2000 ? 'Очень тихо. Проверьте микрофон и его громкость.' :
        heard === now ? 'Звук поступает' : 'Пауза';
      highest = 0;
      last = now;
    }
    frame = requestAnimationFrame(sample);
  };
  frame = requestAnimationFrame(sample);
  return () => {
    document.removeEventListener('visibilitychange', muteHidden);
    listen.onclick = null;
    setListening(false);
    cancelAnimationFrame(frame);
    ctx.clearRect(0, 0, graph.width, graph.height);
    levels.length = 0;
    meter.value = -60;
    meter.classList.remove('hot');
  };
}

function captureFailure(error, permission) {
  if (error.name === 'NotAllowedError') {
    if (/denied by system|system permission/i.test(error.message)) {
      return 'Доступ ограничен системой. Проверьте разрешения для приложений в настройках конфиденциальности ОС.';
    }
    if (permission === 'granted') {
      return 'Chromium дал разрешение, но устройство не открылось. Проверьте доступ для приложений в настройках ОС.';
    }
    if (permission === 'prompt') return 'Разрешение не получено. Повторите проверку и подтвердите запрос этой вкладки.';
    if (permission === 'denied') return 'Доступ запрещён для этой страницы. Проверьте настройки Chromium и системы.';
    return 'Доступ не получен. Проверьте разрешения этой вкладки и настройки системы.';
  }
  return ({
    OverconstrainedError:'Выбранное устройство недоступно. Укажите другой источник и повторите проверку.',
    NotFoundError:'Нет устройства. Проверьте подключение и выбор устройства в Chromium.',
    NotReadableError:'Устройство занято или недоступно. Закройте другие приложения, которые его используют.',
    NotSupportedError:'Захват недоступен в этом браузере.',
    AbortError:'Запуск прерван. Повторите проверку.',
    SecurityError:'Захват отключён для этой страницы.'
  })[error.name] || 'Не удалось открыть поток.';
}

function monitor(kind) {
  const video = kind === 'video';
  const label = video ? 'Камера' : 'Микрофон';
  const button = byId('check-' + kind);
  const initial = button.textContent;
  const state = byId(kind + '-state');
  const preview = byId('camera');
  const signal = byId(kind + '-signal');
  const permissionName = video ? 'camera' : 'microphone';
  const permissionInfo = byId(kind + '-permission');
  const settings = byId(kind + '-settings');
  const picker = byId(kind + '-input');
  let stream, context, unwatch, permission, generation = 0;
  let enumeration = 0;
  let running = false, accessProblem = false;
  settings.onclick = () => chrome.tabs.create({url:'chrome://settings/content/' + permissionName});

  function clearDevices() {
    enumeration++;
    navigator.mediaDevices?.removeEventListener?.('devicechange', refreshDevices);
    picker.replaceChildren();
    picker.hidden = true;
  }
  async function refreshDevices() {
    if (!stream && picker.hidden) return;
    const serial = ++enumeration;
    try {
      const devices = await navigator.mediaDevices.enumerateDevices();
      if (serial !== enumeration) return;
      const inputs = devices.filter(item => item.kind === kind + 'input' && item.deviceId);
      const current = stream?.getTracks()[0]?.getSettings().deviceId || picker.value;
      picker.replaceChildren(new Option('По умолчанию', ''));
      for (const [index, item] of inputs.entries()) {
        picker.add(new Option(item.label || label + ' ' + (index + 1), item.deviceId));
      }
      if (inputs.some(item => item.deviceId === current)) picker.value = current;
      picker.hidden = !inputs.length;
    } catch {
      if (serial === enumeration) clearDevices();
    }
  }
  picker.onchange = () => {
    if (!running) return;
    stop('Смена устройства');
    start();
  };

  function showPermission() {
    const value = permission?.state;
    lastMediaState[video ? 'camera' : 'microphone'].permission = value || 'unknown';
    permissionInfo.hidden = Boolean(stream) && value !== 'granted';
    permissionInfo.dataset.state = value || 'unknown';
    permissionInfo.textContent = ({
      granted:'Chromium · доступ разрешён',
      denied:'Chromium · доступ ограничен',
      prompt:'Chromium · требуется разрешение'
    })[value] || 'Статус разрешения неизвестен';
    settings.hidden = running || (!accessProblem && value !== 'denied');
  }
  async function watchPermission() {
    try {
      permission = await navigator.permissions.query({name:permissionName});
      permission.onchange = () => {
        if (permission.state !== 'granted') clearDevices();
        if (accessProblem && !running && permission.state !== 'denied') {
          state.textContent = 'Разрешение изменилось. Повторите проверку.';
          accessProblem = false;
        }
        showPermission();
      };
    } catch {}
    showPermission();
  }
  watchPermission();
  function stop(message) {
    generation++;
    enumeration++;
    picker.disabled = false;
    running = false;
    unwatch?.();
    unwatch = null;
    signal.hidden = true;
    stream?.getTracks().forEach(track => track.stop());
    stream = null;
    if (context) context.close().catch(() => {});
    context = null;
    if (video) {
      preview.srcObject = null;
      preview.hidden = true;
    }
    button.textContent = initial;
    state.textContent = message;
    showPermission();
    note(label + ' · ' + message);
  }
  button.onclick = () => running ? stop('Проверка остановлена') : start();
  async function start() {
    running = true;
    picker.disabled = true;
    accessProblem = false;
    showPermission();
    const token = ++generation;
    state.textContent = 'Ожидание разрешения…';
    button.textContent = 'Остановить';
    let source;
    try {
      if (!navigator.mediaDevices?.getUserMedia) throw new DOMException('', 'NotSupportedError');
      const selected = picker.value;
      source = await navigator.mediaDevices.getUserMedia({[kind]:selected ? {deviceId:{exact:selected}} : true});
    } catch (e) {
      if (token !== generation) return;
      if (e.name === 'NotAllowedError') clearDevices();
      if (e.name === 'OverconstrainedError') picker.value = '';
      accessProblem = true;
      return stop(captureFailure(e, permission?.state));
    }
    if (token !== generation) {
      source.getTracks().forEach(t => t.stop());
      return;
    }
    stream = source;
    showPermission();
    const track = source.getTracks().find(t => t.kind === kind);
    if (!track || track.readyState === 'ended') return stop('Устройство не передало активный поток.');
    navigator.mediaDevices.addEventListener?.('devicechange', refreshDevices);
    refreshDevices();
    state.textContent = video ? 'Запускаем предпросмотр…' : 'Запускаем индикатор звука…';
    try {
      const describe = () => {
        if (token !== generation) return;
        const info = track.getSettings();
        const parts = video
          ? [info.width && info.height && info.width + ' × ' + info.height, info.frameRate && Math.round(info.frameRate) + ' кадр/с']
          : [info.sampleRate && info.sampleRate + ' Гц', info.channelCount && 'Каналов · ' + info.channelCount];
        state.textContent = [track.muted ? 'Нет сигнала' : 'Включено', ...parts].filter(Boolean).join(' · ');
        const mediaTarget = lastMediaState[video ? 'camera' : 'microphone'];
        mediaTarget.status = state.textContent;
        mediaTarget.settings = info;
      };
      track.onended = () => { if (token === generation) stop('Поток завершён'); };
      track.onmute = track.onunmute = describe;
      if (video) {
        preview.muted = true;
        preview.srcObject = source;
        preview.hidden = false;
        await bounded(() => preview.play());
        if (token !== generation) return;
        unwatch = watchFrames(preview);
      } else {
        context = new AudioContext();
        const analyser = context.createAnalyser();
        context.createMediaStreamSource(stream).connect(analyser);
        await bounded(() => context.resume());
        if (token !== generation) return;
        unwatch = watchSound(analyser);
      }
      signal.hidden = false;
      picker.disabled = false;
      describe();
      note(label + ' · ' + state.textContent);
    } catch (e) {
      if (token !== generation) return;
      const step = video ? 'предпросмотр' : 'индикатор звука';
      const delay = e.name === 'TimeoutError' ? ' за 5 секунд' : '';
      stop(`Поток получен. Не удалось запустить ${step}${delay}. Повторите проверку.`);
    }
  }
  window.addEventListener('pagehide', () => {
    if (running) stop('Проверка остановлена');
    clearDevices();
  });
}
monitor('video');
monitor('audio');
