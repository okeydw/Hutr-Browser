'use strict';

const byId = id => document.getElementById(id);
const log = byId('log');
const run = byId('run');
const progress = byId('progress');
const lines = [];
const save = byId('save');
let report;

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
  save.disabled = true;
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
  run.disabled = false;
  save.disabled = false;
}

save.onclick = () => {
  const link = document.createElement('a');
  link.href = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], {type: 'application/json'}));
  link.download = 'hutr-diagnostics.json';
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
};

byId('clear').onclick = () => {
  lines.length = 0;
  log.textContent = '';
};
run.onclick = () => {
  if (!run.disabled) tests();
};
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
